#[path = "captcha/browser.rs"]
mod browser;
#[cfg(unix)]
#[path = "captcha/webkit.rs"]
mod webkit;
#[cfg(windows)]
#[path = "captcha/webview.rs"]
mod webview;

use crate::json::{self, Json};
use crate::{Api, Wake, env_set};
use base64::Engine as _;
use base64::engine::general_purpose::STANDARD as B64;
use crossbeam_channel::Sender;
use image::RgbaImage;
use lk_lang::tr;
use parking_lot::{Mutex, MutexGuard};
use serde_json::{Value, json};
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicI64, AtomicUsize, Ordering};
use std::time::{Duration, Instant};
use tokio::sync::{mpsc, oneshot};
use tokio::time::sleep;

#[cfg(unix)]
pub use webkit::captcha_window;

const SDK: &str = "https://sf16-website-login.neutral.ttwstatic.com/obj/tiktok_web_login_static/goofy-captcha/1.0.0.135/sg/captcha.js";
const HOST_PAGE: &str = "https://www.tiktok.com/robots.txt";
const PAGE_SCRIPT: &str = include_str!("captcha.js");

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MouseAction {
    Press,
    Move,
    Release,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum CaptchaEvent {
    Changed,
    FrameChanged,
    Solved,
    Failed(String),
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Component {
    #[default]
    Fine,
    Missing {
        browser: bool,
    },
    Installing,
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Place {
    pub window: isize,
    pub x: i32,
    pub y: i32,
    pub w: i32,
    pub h: i32,
    pub scale: f64,
}

#[derive(Default)]
struct State {
    verify_data: String,
    status: String,
    busy: bool,
    embedded: bool,
    size: (i32, i32),
    dpr: f64,
    frame: Option<Arc<RgbaImage>>,
    frame_no: u64,
    turn: u64,
    tab: Option<Arc<DevTools>>,
    place: Place,
    native: bool,
    shown: bool,
    component: Component,
    no_component: bool,
    missing: bool,
    command: Option<String>,
    #[cfg(windows)]
    view: Option<webview::Remote>,
    stop: Option<oneshot::Sender<()>>,
}

struct Inner {
    api: Api,
    events: Sender<CaptchaEvent>,
    wake: Wake,
    state: Mutex<State>,
}

#[derive(Clone)]
pub struct Captcha(Arc<Inner>);

type Answer = (Value, Value);

struct DevTools {
    out: mpsc::UnboundedSender<String>,
    calls: Mutex<HashMap<i64, oneshot::Sender<Answer>>>,
    next: AtomicI64,
    session: Mutex<String>,
}

impl DevTools {
    fn new() -> (Arc<Self>, mpsc::UnboundedReceiver<String>) {
        let (out, queue) = mpsc::unbounded_channel();
        (Arc::new(Self { out, calls: Mutex::default(), next: AtomicI64::new(1), session: Mutex::default() }), queue)
    }

    fn post(&self, method: &str, params: Value, tab: bool) -> i64 {
        let id = self.next.fetch_add(1, Ordering::Relaxed);
        let mut msg = json!({ "id": id, "method": method, "params": params });
        let session = self.session.lock().clone();
        if tab && !session.is_empty() {
            msg["sessionId"] = session.into();
        }
        let _ = self.out.send(msg.to_string());
        id
    }

    async fn call(&self, method: &str, params: Value, tab: bool) -> Answer {
        let (tx, rx) = oneshot::channel();
        {
            let mut calls = self.calls.lock();
            calls.insert(self.post(method, params, tab), tx);
        }
        rx.await.unwrap_or_default()
    }

    async fn evaluate(&self, expression: &str) -> String {
        let (r, _) = self.call("Runtime.evaluate", json!({ "expression": expression, "returnByValue": true }), true).await;
        r.at("result").text("value")
    }
}

struct Link {
    tab: Arc<DevTools>,
    incoming: mpsc::UnboundedReceiver<String>,
}

enum Engine {
    Browser(Box<browser::Browser>),
    #[cfg(windows)]
    View(webview::View),
    #[cfg(unix)]
    Window(Box<tokio::process::Child>),
}

impl Engine {
    fn process(&mut self) -> Option<&mut tokio::process::Child> {
        match self {
            Self::Browser(b) => Some(&mut b.process),
            #[cfg(windows)]
            Self::View(_) => None,
            #[cfg(unix)]
            Self::Window(p) => Some(p),
        }
    }

    async fn closed(&mut self) -> bool {
        match self.process() {
            Some(p) => tokio::time::timeout(Duration::from_millis(800), p.wait()).await.is_ok(),
            None => true,
        }
    }

    async fn close(mut self, tab: Option<Arc<DevTools>>) {
        if let Some(tab) = tab {
            tab.post("Storage.clearCookies", json!({}), false);
            tab.post("Browser.close", json!({}), false);
        }

        #[cfg(windows)]
        if let Self::View(v) = self {
            return v.close().await;
        }
        if let Some(p) = self.process()
            && tokio::time::timeout(Duration::from_millis(1500), p.wait()).await.is_err()
        {
            let _ = p.kill().await;
        }
    }
}

fn lost() -> String {
    tr!("Se perdió la conexión con la ventana del captcha").into()
}

fn allowed(url: &str, main: bool) -> bool {
    const FRAMES: [&str; 14] = [
        "tiktok.com",
        "tiktokv.com",
        "tiktokv.us",
        "tiktokv.eu",
        "tiktokw.us",
        "tiktokw.eu",
        "tiktokcdn.com",
        "tiktokcdn-us.com",
        "tiktokcdn-eu.com",
        "ttwstatic.com",
        "ibytedtos.com",
        "byteoversea.com",
        "byteintl.com",
        "arkoselabs.com",
    ];
    if url == HOST_PAGE || url == "about:blank" {
        return true;
    }
    if main {
        return false;
    }
    let Some(rest) = url.strip_prefix("https://") else {
        return ["about:srcdoc", "blob:https://", "data:"].iter().any(|p| url.starts_with(p));
    };
    let host = rest.split(['/', '?', '#', '\\']).next().unwrap_or_default().to_ascii_lowercase();
    host != "www.tiktok.com"
        && !host.contains(['@', ':'])
        && FRAMES.iter().any(|d| host.strip_suffix(d).is_some_and(|h| h.is_empty() || h.ends_with('.')))
}

static OPEN: AtomicUsize = AtomicUsize::new(0);

pub fn captcha_closed(limit: Duration) -> bool {
    let end = Instant::now() + limit;
    while OPEN.load(Ordering::SeqCst) > 0 {
        if Instant::now() > end {
            return false;
        }
        std::thread::sleep(Duration::from_millis(20));
    }
    true
}

pub(crate) const PROFILES: &str = "captcha";

struct Profile(PathBuf);

impl Profile {
    fn new(turn: u64) -> Self {
        let all = lk_data::cache_dir().join(PROFILES);
        let old = std::fs::read_dir(&all).into_iter().flatten().flatten().map(|e| e.path());
        let mine = format!("{}-", std::process::id());
        old.filter(|p| !p.file_name().is_some_and(|n| n.to_string_lossy().starts_with(&mine))).for_each(|p| _ = std::fs::remove_dir_all(p));
        let dir = all.join(format!("{mine}{turn}"));
        let _ = lk_data::make_dir(&dir);
        OPEN.fetch_add(1, Ordering::SeqCst);
        Self(dir)
    }

    async fn erase(&self) {
        for _ in 0..20 {
            if std::fs::remove_dir_all(&self.0).is_ok() || !self.0.exists() {
                return;
            }
            sleep(Duration::from_millis(250)).await;
        }
        log::warn!("no se pudo borrar el perfil del captcha: se borra la próxima vez");
    }
}

impl Drop for Profile {
    fn drop(&mut self) {
        OPEN.fetch_sub(1, Ordering::SeqCst);
    }
}

impl Captcha {
    pub fn new(api: Api, events: Sender<CaptchaEvent>, wake: Wake) -> Self {
        Self(Arc::new(Inner { api, events, wake, state: Mutex::default() }))
    }

    fn state(&self) -> MutexGuard<'_, State> {
        self.0.state.lock()
    }

    fn emit(&self, event: CaptchaEvent) {
        let _ = self.0.events.send(event);
        (self.0.wake)();
    }

    pub fn pending(&self) -> bool {
        !self.state().verify_data.is_empty()
    }

    pub fn busy(&self) -> bool {
        self.state().busy
    }

    pub fn status(&self) -> String {
        self.state().status.clone()
    }

    pub fn embedded(&self) -> bool {
        self.state().embedded
    }

    pub fn native(&self) -> bool {
        let s = self.state();
        s.busy && s.embedded && s.native
    }

    pub fn shown(&self) -> bool {
        self.state().shown
    }

    pub fn component(&self) -> Component {
        self.state().component
    }

    pub fn missing(&self) -> bool {
        self.state().missing
    }

    pub fn command(&self) -> Option<String> {
        self.state().command.clone()
    }

    pub fn frame(&self) -> Option<Arc<RgbaImage>> {
        self.state().frame.clone()
    }

    pub fn frame_no(&self) -> u64 {
        self.state().frame_no
    }

    pub fn request(&self, verify_data: &str) {
        {
            let mut s = self.state();
            if verify_data.is_empty() || s.busy {
                return;
            }
            let first = s.verify_data.is_empty();
            s.verify_data = verify_data.into();
            if !first {
                return;
            }
            s.status.clear();
        }
        self.emit(CaptchaEvent::Changed);
    }

    pub fn dismiss(&self) {
        {
            let mut s = self.state();
            s.verify_data.clear();
            s.missing = false;
            s.component = Component::Fine;
            s.turn += 1;
        }
        if self.busy() {
            self.finish(false, "");
        }
        self.set_status("");
    }

    pub fn solve(&self) {
        self.open(false, (400, 560), 1.0);
    }

    pub fn solve_embedded(&self, w: i32, h: i32, dpr: f64) {
        {
            let mut s = self.state();
            if s.busy || s.verify_data.is_empty() || s.component == Component::Installing {
                return;
            }
            (s.size, s.dpr) = ((w.clamp(280, 1200), h.clamp(300, 1200)), dpr.clamp(1.0, 3.0));
        }
        if !self.offer() {
            self.open_embedded();
        }
    }

    fn open_embedded(&self) {
        let (size, dpr) = {
            let s = self.state();
            (s.size, s.dpr)
        };
        self.open(cfg!(windows), size, dpr);
    }

    pub fn place(&self, place: Place) {
        let mut s = self.state();
        if s.place != place {
            s.place = place;
            #[cfg(windows)]
            if let Some(v) = &s.view {
                v.send(webview::Order::Place(place));
            }
        }
    }

    #[cfg(windows)]
    fn offer(&self) -> bool {
        if webview::installed() {
            return false;
        }
        let browser = browser::find().is_some();
        {
            let mut s = self.state();
            if s.no_component && browser {
                return false;
            }
            (s.component, s.missing) = (Component::Missing { browser }, false);
        }
        self.emit(CaptchaEvent::Changed);
        true
    }

    #[cfg(unix)]
    fn offer(&self) -> bool {
        false
    }

    pub fn install_component(&self) {
        #[cfg(windows)]
        {
            let turn = {
                let mut s = self.state();
                if !matches!(s.component, Component::Missing { .. }) {
                    return;
                }
                s.component = Component::Installing;
                s.turn
            };
            self.emit(CaptchaEvent::Changed);
            let me = self.clone();
            lk_net::rt().spawn_blocking(move || {
                let r = lk_update::webview2::install(&mut |_| true);
                {
                    let mut s = me.state();
                    if s.turn != turn {
                        return;
                    }
                    s.component = Component::Fine;
                    s.no_component = r.is_err();
                }
                if let Err(e) = r {
                    log::warn!("no se pudo instalar WebView2: {e}");
                    if browser::find().is_none() {
                        let why = tr!("No se pudo instalar WebView2. Revisa tu conexión, o instala Edge o Chrome, y vuelve a intentarlo.");
                        me.state().missing = true;
                        return me.finish(false, why);
                    }
                }
                me.open_embedded();
            });
        }
    }

    pub fn use_browser(&self) {
        {
            let mut s = self.state();
            if s.component != (Component::Missing { browser: true }) {
                return;
            }
            (s.component, s.no_component) = (Component::Fine, true);
        }
        self.open_embedded();
    }

    pub fn reopen_in_window(&self) {
        if !self.pending() {
            return;
        }
        if self.busy() {
            self.finish(false, "");
        }
        self.set_status(tr!("Abriendo el captcha en una ventana…"));
        let me = self.clone();
        lk_net::rt().spawn(async move {
            for _ in 0..50 {
                sleep(Duration::from_millis(100)).await;
                if OPEN.load(Ordering::SeqCst) == 0 {
                    break;
                }
            }
            me.solve();
        });
    }

    pub fn mouse(&self, action: MouseAction, x: f64, y: f64, down: bool) {
        let Some(tab) = self.embedded_tab() else { return };
        let kind = match action {
            MouseAction::Press => "mousePressed",
            MouseAction::Release => "mouseReleased",
            MouseAction::Move => "mouseMoved",
        };
        let moving = action == MouseAction::Move;
        let button = if moving && !down { "none" } else { "left" };
        let mut p = json!({ "type": kind, "x": x, "y": y, "pointerType": "mouse", "button": button, "buttons": i32::from(down) });
        if !moving {
            p["clickCount"] = 1.into();
        }
        tab.post("Input.dispatchMouseEvent", p, true);
    }

    pub fn wheel(&self, x: f64, y: f64, dx: f64, dy: f64) {
        if let Some(tab) = self.embedded_tab() {
            let p = json!({ "type": "mouseWheel", "x": x, "y": y, "deltaX": dx, "deltaY": dy, "pointerType": "mouse" });
            tab.post("Input.dispatchMouseEvent", p, true);
        }
    }

    fn embedded_tab(&self) -> Option<Arc<DevTools>> {
        let s = self.state();
        s.tab.clone().filter(|_| s.busy && s.embedded)
    }

    fn set_status(&self, status: &str) {
        self.state().status = status.into();
        self.emit(CaptchaEvent::Changed);
    }

    fn set_status_of(&self, turn: u64, status: &str) -> bool {
        let alive = self.state().turn == turn;
        if alive {
            self.set_status(status);
        }
        alive
    }

    fn finish(&self, ok: bool, message: &str) {
        let (was_busy, had_frame) = {
            let mut s = self.state();
            s.turn += 1;
            s.tab = None;
            s.native = false;
            #[cfg(windows)]
            {
                s.view = None;
            }
            s.stop = None;
            let had_frame = s.frame.take().is_some();
            s.frame_no += u64::from(had_frame);
            if ok {
                s.verify_data.clear();
            }
            s.status = message.into();
            (std::mem::take(&mut s.busy), had_frame)
        };
        if had_frame {
            self.emit(CaptchaEvent::FrameChanged);
        }
        self.emit(CaptchaEvent::Changed);
        if ok {
            self.emit(CaptchaEvent::Solved);
        } else if was_busy || !message.is_empty() {
            self.emit(CaptchaEvent::Failed(message.into()));
        }
    }

    fn open(&self, embedded: bool, size: (i32, i32), dpr: f64) {
        let (turn, stop) = {
            let mut s = self.state();
            if s.busy || s.verify_data.is_empty() {
                return;
            }
            (s.embedded, s.size, s.dpr, s.busy) = (embedded, size, dpr, true);
            (s.frame, s.missing, s.native, s.shown) = (None, false, false, false);
            s.turn += 1;
            let (tx, rx) = oneshot::channel();
            s.stop = Some(tx);
            (s.turn, rx)
        };
        self.set_status(tr!("Abriendo el captcha…"));
        let me = self.clone();
        lk_net::rt().spawn(async move { me.run(turn, stop).await });
    }

    async fn run(&self, turn: u64, stop: oneshot::Receiver<()>) {
        let profile = Profile::new(turn);
        let (mut engine, mut tab) = (None, None);
        let result = tokio::select! {
            _ = stop => Err(String::new()),
            r = self.drive(turn, &profile.0, &mut engine, &mut tab) => r,
        };
        self.end(turn, result);
        if let Some(engine) = engine {
            engine.close(tab).await;
        }
        profile.erase().await;
    }

    fn end(&self, turn: u64, result: Result<(), String>) {
        if self.state().turn == turn {
            self.finish(result.is_ok(), &result.err().unwrap_or_default());
        }
    }

    async fn start(&self, turn: u64, profile: &Path, slot: &mut Option<Engine>) -> Result<Link, String> {
        #[cfg(windows)]
        {
            let (embedded, place) = {
                let s = self.state();
                (s.embedded, s.place)
            };
            if (!embedded || place.window != 0) && webview::installed() {
                let (view, link, ready) = webview::View::start(profile, embedded.then_some(place));
                {
                    let mut s = self.state();
                    if s.turn == turn {
                        (s.native, s.view) = (embedded, Some(view.remote()));
                        view.remote().send(webview::Order::Place(s.place));
                    }
                }
                *slot = Some(Engine::View(view));
                match tokio::time::timeout(Duration::from_secs(30), ready).await {
                    Ok(Ok(Ok(()))) => return Ok(link),
                    e => log::warn!("WebView2 no se abrió: {e:?}"),
                }
                self.state().native = false;
                if let Some(e) = slot.take() {
                    e.close(None).await;
                }
            }
        }

        #[cfg(unix)]
        if let Ok((child, mut link)) = webkit::start(profile) {
            *slot = Some(Engine::Window(Box::new(child)));
            if link.incoming.recv().await.is_some() {
                return Ok(link);
            }
            if let Some(e) = slot.take() {
                e.close(None).await;
            }
        }
        let found = tokio::task::spawn_blocking(browser::find).await.ok().flatten();
        let Some(exe) = found else { return Err(self.nothing(turn).await) };
        let arguments = browser::arguments(profile, &self.state());
        let started = browser::start(exe, arguments);
        *slot = Some(Engine::Browser(Box::new(started.map_err(|_| tr!("No se pudo abrir el navegador"))?)));
        browser::connect(profile).await
    }

    #[cfg(windows)]
    async fn nothing(&self, turn: u64) -> String {
        if webview::installed() {
            return tr!("Error al mostrar el captcha").into();
        }
        let mut s = self.state();
        if s.turn == turn {
            s.component = Component::Missing { browser: false };
        }
        String::new()
    }

    #[cfg(unix)]
    async fn nothing(&self, turn: u64) -> String {
        let command = tokio::task::spawn_blocking(webkit::install_command).await.ok().flatten();
        let mut s = self.state();
        if s.turn == turn {
            (s.missing, s.command) = (true, command);
        }
        tr!("Para resolver los captchas de TikTok hace falta WebKitGTK, o un navegador como Chromium o Chrome").into()
    }

    async fn drive(
        &self,
        turn: u64,
        profile: &Path,
        slot: &mut Option<Engine>,
        tab_slot: &mut Option<Arc<DevTools>>,
    ) -> Result<(), String> {
        let Link { tab, mut incoming } = self.start(turn, profile, slot).await?;
        *tab_slot = Some(tab.clone());
        let is_browser = matches!(slot, Some(Engine::Browser(_)));
        #[cfg(windows)]
        let mut pid = slot.as_mut().and_then(|e| e.process()).and_then(|p| p.id());
        let (me, reader) = (self.clone(), tab.clone());
        let read = async move {
            while let Some(text) = incoming.recv().await {
                let mut o = json::object(text.as_bytes());
                if o.has("id") {
                    let call = reader.calls.lock().remove(&o.big("id"));
                    if let Some(tx) = call {
                        let _ = tx.send((o["result"].take(), o["error"].take()));
                    }
                    continue;
                }
                match o.str_or("method", "") {
                    "Page.screencastFrame" => {
                        let p = o.at("params");
                        reader.post("Page.screencastFrameAck", json!({ "sessionId": p.int("sessionId") }), true);
                        let jpeg = B64.decode(p.str_or("data", "")).unwrap_or_default();
                        let _shown = me.show_frame(turn, &jpeg);
                        #[cfg(windows)]
                        if _shown && let Some(pid) = pid.take() {
                            browser::window::hide_from_taskbar(pid);
                        }
                    }
                    "Inspector.targetCrashed" => return true,
                    "LinkTok.closed" => return false,
                    _ => {}
                }
            }
            false
        };
        let crashed = tokio::select! {
            r = self.solve_in(turn, tab, is_browser) => return r,
            crashed = read => crashed,
        };
        let closed = match slot {
            Some(e) if !crashed => e.closed().await,
            _ => false,
        };
        Err(if closed { tr!("Se cerró la ventana del captcha sin resolverlo").into() } else { lost() })
    }

    fn show_frame(&self, turn: u64, jpeg: &[u8]) -> bool {
        let Ok(img) = image::load_from_memory_with_format(jpeg, image::ImageFormat::Jpeg) else { return false };
        {
            let mut s = self.state();
            if s.turn != turn {
                return false;
            }
            s.frame = Some(Arc::new(img.into_rgba8()));
            s.frame_no += 1;
        }
        self.emit(CaptchaEvent::FrameChanged);
        true
    }

    async fn solve_in(&self, turn: u64, tab: Arc<DevTools>, browser: bool) -> Result<(), String> {
        let web = self.0.api.web();
        let cookies: Vec<Value> = web
            .cookies()
            .iter()
            .map(|(k, v)| json!({ "name": k, "value": v, "domain": ".tiktok.com", "path": "/", "secure": true, "httpOnly": false, "sameSite": "None" }))
            .collect();
        tab.call("Storage.setCookies", json!({ "cookies": cookies }), false).await;
        if browser {
            let (targets, _) = tab.call("Target.getTargets", json!({}), false).await;
            let pages = || targets.list("targetInfos").iter().filter(|t| t.str_or("type", "") == "page");
            let page = pages().find(|t| t.str_or("url", "").starts_with("data:")).or_else(|| pages().next());
            let target = page.map(|t| t.text("targetId")).filter(|t| !t.is_empty()).ok_or(tr!("No se encontró la ventana del captcha"))?;
            let (r, e) = tab.call("Target.attachToTarget", json!({ "targetId": target, "flatten": true }), false).await;
            let session = r.text("sessionId");
            if session.is_empty() {
                return Err(e.str_or("message", tr!("No se pudo controlar la ventana")).into());
            }
            *tab.session.lock() = session;
        }
        let (embedded, size, dpr, verify_data) = {
            let mut s = self.state();
            if s.turn == turn {
                s.tab = Some(tab.clone());
            }
            (s.embedded, s.size, s.dpr, s.verify_data.clone())
        };

        self.set_status_of(turn, tr!("Cargando el captcha de TikTok…"));
        tab.post("Page.navigate", json!({ "url": HOST_PAGE }), true);
        let since = Instant::now();
        loop {
            if since.elapsed() > Duration::from_secs(90) {
                return Err(tr!("No se pudo cargar el captcha de TikTok").into());
            }
            sleep(Duration::from_millis(if browser { 800 } else { 200 })).await;
            let place = tab.evaluate("location.href + '|' + document.readyState").await;
            if place.starts_with("https://www.tiktok.com/") && place.ends_with("|complete") {
                break;
            }
        }
        self.set_status_of(turn, if embedded { tr!("Resuelve el captcha") } else { tr!("Resuelve el captcha en la ventana que se abrió") });
        let screen = json!({ "width": size.0, "height": size.1, "deviceScaleFactor": dpr, "mobile": false });
        let cast = embedded && browser;
        if cast {
            tab.post("Emulation.setDeviceMetricsOverride", screen.clone(), true);
        }
        tab.evaluate(&self.page_script(&verify_data, embedded)).await;
        if !browser && (embedded || !env_set("LK_CAPTCHA_DRYRUN") || env_set("LK_CAPTCHA_DRYRUN_HOLD")) {
            tab.post("LinkTok.show", json!({}), false);
            self.state().shown = true;
            (self.0.wake)();
        }
        if cast {
            sleep(Duration::from_millis(250)).await;
            tab.post("Page.stopScreencast", json!({}), true);
            tab.post("Emulation.setDeviceMetricsOverride", screen, true);
            tab.post("Emulation.setFocusEmulationEnabled", json!({ "enabled": true }), true);
            tab.post("Page.enable", json!({}), true);
            let max = |side: i32| (f64::from(side) * dpr) as i32;
            let cast = json!({ "format": "jpeg", "quality": 92, "everyNthFrame": 1, "maxWidth": max(size.0), "maxHeight": max(size.1) });
            tab.post("Page.startScreencast", cast, true);
        }

        loop {
            sleep(Duration::from_millis(800)).await;
            let st = json::object(tab.evaluate("JSON.stringify(window.__lk || null)").await.as_bytes());
            match st.str_or("state", "") {
                "ok" => break,
                "closed" => return Err(tr!("Se cerró el captcha sin resolverlo").into()),
                "error" => {
                    let why = st.text("msg");
                    return Err(if why.is_empty() { tr!("No se pudo cargar el captcha de TikTok").into() } else { why });
                }
                _ => {}
            }
        }
        let (r, _) = tab.call("Storage.getCookies", json!({}), false).await;
        let lines: Vec<String> =
            r.list("cookies").iter().filter(|c| c.str_or("domain", "").ends_with("tiktok.com")).map(set_cookie_line).collect();
        web.absorb_set_cookies(&lines);
        Ok(())
    }

    fn page_script(&self, verify_data: &str, embedded: bool) -> String {
        let web = self.0.api.web();
        let common = json!({
            "aid": 1988, "lang": lk_lang::server(), "did": web.device_id(), "iid": "0", "app_name": "", "ch": "web_text", "os_type": 2, "platform": "pc",
        });
        PAGE_SCRIPT
            .replace("__SDK__", &json!(SDK).to_string())
            .replace("__VERIFY__", &json::object(verify_data.as_bytes()).to_string())
            .replace("__COMMON__", &common.to_string())
            .replace("__FP__", &json!(web.verify_fp()).to_string())
            .replace("__TITLE__", &json!(tr!("Verificación de TikTok")).to_string())
            .replace(
                "__INTRO__",
                &json!(tr!("TikTok pide comprobar que eres una persona. Resuelve el captcha y esta ventana se cerrará sola.")).to_string(),
            )
            .replace("__EMBEDDED__", &embedded.to_string())
            .replace("__DRY__", &env_set("LK_CAPTCHA_DRYRUN").to_string())
            .replace("__HOLD__", &env_set("LK_CAPTCHA_DRYRUN_HOLD").to_string())
    }
}

fn set_cookie_line(c: &Value) -> String {
    let mut line =
        format!("{}={}; Domain={}; Path={}", c.str_or("name", ""), c.str_or("value", ""), c.str_or("domain", ""), c.str_or("path", "/"));
    let expires = c.num("expires");
    if !c.flag("session") && expires > 0 {
        line += &format!("; Max-Age={}", (expires - crate::now_ms() / 1000).max(0));
    }
    line
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn solo_abre_lo_del_captcha() {
        for u in [HOST_PAGE, "about:blank"] {
            assert!(allowed(u, true) && allowed(u, false), "{u}");
        }
        let frames = ["https://verification-sg.tiktok.com/captcha?a=b", "https://client-api.arkoselabs.com/fc/", "about:srcdoc"];
        let never = [
            "https://www.tiktok.com/@alguien",
            "https://eviltiktok.com/",
            "https://tiktok.com.evil.com/",
            "https://a@evil.com/tiktok.com",
            "https://www.tiktok.com@evil.com/",
            "https://evil.com\\.tiktok.com/",
            "http://www.tiktok.com/robots.txt",
            "file:///C:/Windows/win.ini",
            "ms-settings:about",
            "javascript:alert(1)",
        ];
        assert!(frames.iter().all(|u| allowed(u, false)) && !never.iter().any(|u| allowed(u, false)));
        assert!(!frames.iter().chain(&never).chain(&["https://www.tiktok.com/"]).any(|u| allowed(u, true)));
    }

    #[test]
    fn la_pagina_lleva_todos_sus_datos() {
        let (tx, _) = crossbeam_channel::unbounded();
        let dir = std::env::temp_dir().join("lk-captcha-prueba");
        let api = Api::with(tx, Arc::new(|| ()), crate::Config { session_dir: dir, prefs: crate::Prefs::memory(), ..Default::default() });
        let (tx, _rx) = crossbeam_channel::unbounded();
        let c = Captcha::new(api, tx, Arc::new(|| ()));
        for embedded in [true, false] {
            let script = c.page_script("{}", embedded);
            for mark in ["__SDK__", "__VERIFY__", "__COMMON__", "__FP__", "__EMBEDDED__", "__DRY__", "__HOLD__", "__TITLE__", "__INTRO__"] {
                assert!(!script.contains(mark), "{mark}");
            }
        }
    }
}
