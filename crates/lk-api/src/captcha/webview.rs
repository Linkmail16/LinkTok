use super::{DevTools, Link, Place, allowed};
use crate::json::{self, Json};
use lk_lang::tr;
use parking_lot::Mutex;
use serde_json::{Value, json};
use std::cell::RefCell;
use std::collections::VecDeque;
use std::path::Path;
use std::result::Result;
use std::sync::Arc;
use std::sync::atomic::{AtomicIsize, Ordering};
use std::sync::mpsc::{Receiver, channel};
use std::thread::JoinHandle;
use tokio::sync::{mpsc::UnboundedSender, oneshot};
use webview2_com::Microsoft::Web::WebView2::Win32::*;
use webview2_com::*;
use windows::Win32::Foundation::*;
use windows::Win32::Graphics::Gdi::{CreateRoundRectRgn, CreateSolidBrush, SetWindowRgn};
use windows::Win32::System::Com::{COINIT_APARTMENTTHREADED, CoInitializeEx, CoUninitialize};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::System::Threading::*;
use windows::Win32::UI::HiDpi::{DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2, GetDpiForSystem, SetThreadDpiAwarenessContext};
use windows::Win32::UI::Input::KeyboardAndMouse::{GetFocus, SetFocus};
use windows::Win32::UI::WindowsAndMessaging::*;
use windows::core::{Interface, PCWSTR, PWSTR, w};

type Res<T> = windows::core::Result<T>;

const CLASS: PCWSTR = w!("LinkTokCaptcha");
const WAKE: u32 = WM_APP + 1;
const DARK: u8 = 0x16;
const SIZE: (i32, i32) = (480, 700);

pub fn installed() -> bool {
    if let Some(there) = lk_update::webview2::pretended() {
        return there;
    }
    let mut version = PWSTR::null();
    unsafe { GetAvailableCoreWebView2BrowserVersionString(None, &mut version) }.is_ok() && !take_pwstr(version).is_empty()
}

pub enum Order {
    Text(String),
    Place(Place),
    Close,
}

#[derive(Default)]
struct Shared {
    orders: Mutex<VecDeque<Order>>,
    window: AtomicIsize,
}

#[derive(Clone, Default)]
pub struct Remote(Arc<Shared>);
impl Remote {
    pub fn send(&self, order: Order) {
        self.0.orders.lock().push_back(order);
        let h = self.0.window.load(Ordering::SeqCst);
        if h != 0 {
            let _ = unsafe { PostMessageW(Some(HWND(h as _)), WAKE, WPARAM(0), LPARAM(0)) };
        }
    }

    fn next(&self) -> Option<Order> {
        self.0.orders.lock().pop_front()
    }
}

pub struct View {
    remote: Remote,
    thread: Option<JoinHandle<()>>,
}

impl View {
    pub fn start(profile: &Path, place: Option<Place>) -> (Self, Link, oneshot::Receiver<Result<(), String>>) {
        let remote = Remote::default();
        let (tab, mut queue) = DevTools::new();
        let (tx, incoming) = tokio::sync::mpsc::unbounded_channel();
        let (say, ready) = oneshot::channel();
        let to = remote.clone();
        tokio::spawn(async move {
            while let Some(text) = queue.recv().await {
                to.send(Order::Text(text));
            }
        });
        let (mine, profile) = (remote.clone(), profile.to_owned());
        let thread = std::thread::Builder::new().name("captcha".into()).spawn(move || run(&mine, &profile, place, tx, say)).ok();
        (Self { remote, thread }, Link { tab, incoming }, ready)
    }

    pub fn remote(&self) -> Remote {
        self.remote.clone()
    }

    pub async fn close(mut self) {
        self.remote.send(Order::Close);
        if let Some(t) = self.thread.take() {
            let _ = tokio::task::spawn_blocking(move || t.join()).await;
        }
    }
}

impl Drop for View {
    fn drop(&mut self) {
        self.remote.send(Order::Close);
    }
}

struct Web {
    remote: Remote,
    out: UnboundedSender<String>,
    parent: Option<HWND>,
    controller: Option<ICoreWebView2Controller>,
    page: Option<ICoreWebView2>,
    seen: RECT,
}
thread_local!(static WEB: RefCell<Option<Web>> = const { RefCell::new(None) });

fn with<T>(f: impl FnOnce(&mut Web) -> T) -> Option<T> {
    WEB.with(|w| w.try_borrow_mut().ok()?.as_mut().map(f))
}

fn controller() -> Option<ICoreWebView2Controller> {
    with(|w| w.controller.clone()).flatten()
}

fn run(remote: &Remote, profile: &Path, place: Option<Place>, out: UnboundedSender<String>, ready: oneshot::Sender<Result<(), String>>) {
    unsafe {
        SetThreadDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
        let com = CoInitializeEx(None, COINIT_APARTMENTTHREADED).is_ok();
        let mut process = None;
        match window(place) {
            Ok(h) => {
                let parent = place.map(|p| HWND(p.window as _));
                WEB.set(Some(Web { remote: remote.clone(), out, parent, controller: None, page: None, seen: RECT::default() }));
                remote.0.window.store(h.0 as isize, Ordering::SeqCst);
                let opened = open(h, profile, place);
                match opened {
                    Ok(pid) => {
                        process = OpenProcess(PROCESS_SYNCHRONIZE | PROCESS_TERMINATE, false, pid).ok();
                        let _ = ready.send(Ok(()));
                        orders(h);
                        let mut msg = MSG::default();
                        while GetMessageW(&mut msg, None, 0, 0).0 > 0 {
                            let _ = TranslateMessage(&msg);
                            DispatchMessageW(&msg);
                        }
                    }
                    Err(e) => _ = ready.send(Err(e.to_string())),
                }
                remote.0.window.store(0, Ordering::SeqCst);
                close(h);
            }
            Err(e) => _ = ready.send(Err(e.to_string())),
        }
        if com {
            CoUninitialize();
        }
        if let Some(p) = process {
            if WaitForSingleObject(p, 4000) != WAIT_OBJECT_0 {
                let _ = TerminateProcess(p, 0);
                WaitForSingleObject(p, 2000);
            }
            let _ = CloseHandle(p);
        }
    }
}

unsafe fn close(h: HWND) {
    unsafe {
        let _ = ShowWindow(h, SW_HIDE);
        let web = WEB.with(|w| w.borrow_mut().take());
        if let Some(web) = web {
            if let Some(p) = web.parent.filter(|_| GetFocus().is_invalid() || IsChild(h, GetFocus()).as_bool())
                && GetForegroundWindow() == GetAncestor(p, GA_ROOT)
            {
                let _ = SetFocus(Some(p));
            }
            if let Some(c) = &web.controller {
                let _ = c.Close();
            }
        }
        if IsWindow(Some(h)).as_bool() {
            let _ = DestroyWindow(h);
        }
    }
}

unsafe fn window(place: Option<Place>) -> Res<HWND> {
    unsafe {
        let me = GetModuleHandleW(None)?.into();
        RegisterClassExW(&WNDCLASSEXW {
            cbSize: size_of::<WNDCLASSEXW>() as u32,
            lpfnWndProc: Some(proc),
            hInstance: me,
            hIcon: LoadIconW(Some(me), PCWSTR(1 as _)).unwrap_or_default(),
            hCursor: LoadCursorW(None, IDC_ARROW)?,
            hbrBackground: CreateSolidBrush(COLORREF(u32::from_le_bytes([DARK, DARK, DARK, 0]))),
            lpszClassName: CLASS,
            ..Default::default()
        });
        if let Some(p) = place {
            let style = WS_CHILD | WS_CLIPCHILDREN | WS_CLIPSIBLINGS;
            let h = CreateWindowExW(
                WS_EX_NOPARENTNOTIFY,
                CLASS,
                None,
                style,
                p.x,
                p.y,
                p.w,
                p.h,
                Some(HWND(p.window as _)),
                None,
                Some(me),
                None,
            )?;
            round(h, p);
            return Ok(h);
        }
        let mut area = RECT::default();
        SystemParametersInfoW(SPI_GETWORKAREA, 0, Some((&raw mut area).cast()), Default::default())?;
        let scale = |n: i32| n * GetDpiForSystem() as i32 / 96;
        let (w, h) = (scale(SIZE.0), scale(SIZE.1).min(area.bottom - area.top));
        let (x, y) = ((area.left + area.right - w) / 2, (area.top + area.bottom - h) / 2);
        let title: Vec<u16> = tr!("Verificación de TikTok").encode_utf16().chain([0]).collect();
        let style = WS_OVERLAPPEDWINDOW | WS_CLIPCHILDREN;
        CreateWindowExW(Default::default(), CLASS, PCWSTR(title.as_ptr()), style, x, y, w, h, None, None, Some(me), None)
    }
}

unsafe fn round(h: HWND, p: Place) {
    let r = (13.0 * p.scale) as i32;
    unsafe { SetWindowRgn(h, Some(CreateRoundRectRgn(0, -r, p.w + 1, p.h + 1, 2 * r, 2 * r)), true) };
}

fn wait<T>(rx: &Receiver<Res<T>>) -> Res<T> {
    let mut msg = MSG::default();
    loop {
        if let Ok(r) = rx.try_recv() {
            return r;
        }
        unsafe {
            if GetMessageW(&mut msg, None, 0, 0).0 <= 0 {
                return Err(E_ABORT.into());
            }
            let _ = TranslateMessage(&msg);
            DispatchMessageW(&msg);
        }
    }
}

unsafe fn open(h: HWND, profile: &Path, place: Option<Place>) -> Res<u32> {
    let folder: Vec<u16> = profile.to_string_lossy().encode_utf16().chain([0]).collect();
    unsafe {
        let (tx, rx) = channel();
        let done = CreateCoreWebView2EnvironmentCompletedHandler::create(Box::new(move |r, env: Option<ICoreWebView2Environment>| {
            let _ = tx.send(r.and_then(|()| env.ok_or(E_POINTER.into())));
            Ok(())
        }));
        CreateCoreWebView2EnvironmentWithOptions(None, PCWSTR(folder.as_ptr()), None, &done)?;
        let env = wait(&rx)?;
        let (tx, rx) = channel();
        let done = CreateCoreWebView2ControllerCompletedHandler::create(Box::new(move |r, c: Option<ICoreWebView2Controller>| {
            let _ = tx.send(r.and_then(|()| c.ok_or(E_POINTER.into())));
            Ok(())
        }));
        env.CreateCoreWebView2Controller(h, &done)?;
        let controller = wait(&rx)?;
        let page = controller.CoreWebView2()?;
        with(|w| (w.controller, w.page) = (Some(controller.clone()), Some(page.clone())));

        let color = COREWEBVIEW2_COLOR { A: 255, R: DARK, G: DARK, B: DARK };
        controller.cast::<ICoreWebView2Controller2>()?.SetDefaultBackgroundColor(color)?;
        if let Some(p) = place {
            let c = controller.cast::<ICoreWebView2Controller3>()?;
            c.SetShouldDetectMonitorScaleChanges(false)?;
            c.SetRasterizationScale(p.scale)?;
        }
        settings(&page.Settings()?)?;
        guard(&page)?;
        fit(h);
        SetTimer(Some(h), 1, 500, None);
        let mut pid = 0;
        page.BrowserProcessId(&mut pid)?;
        Ok(pid)
    }
}

unsafe fn settings(s: &ICoreWebView2Settings) -> Res<()> {
    let agent: Vec<u16> = lk_net::USER_AGENT.encode_utf16().chain([0]).collect();
    unsafe {
        s.SetAreDefaultContextMenusEnabled(false)?;
        s.SetAreDevToolsEnabled(false)?;
        s.SetAreHostObjectsAllowed(false)?;
        s.SetIsWebMessageEnabled(false)?;
        s.SetIsStatusBarEnabled(false)?;
        s.SetIsZoomControlEnabled(false)?;
        s.cast::<ICoreWebView2Settings2>()?.SetUserAgent(PCWSTR(agent.as_ptr()))?;
        s.cast::<ICoreWebView2Settings3>()?.SetAreBrowserAcceleratorKeysEnabled(false)?;
        if let Ok(s) = s.cast::<ICoreWebView2Settings4>() {
            s.SetIsPasswordAutosaveEnabled(false)?;
            s.SetIsGeneralAutofillEnabled(false)?;
        }
        if let Ok(s) = s.cast::<ICoreWebView2Settings6>() {
            s.SetIsSwipeNavigationEnabled(false)?;
        }
    }
    Ok(())
}

unsafe fn guard(page: &ICoreWebView2) -> Res<()> {
    fn check(args: Option<ICoreWebView2NavigationStartingEventArgs>, main: bool) -> Res<()> {
        let Some(args) = args else { return Ok(()) };
        let mut url = PWSTR::null();
        unsafe {
            args.Uri(&mut url)?;
            if !allowed(&take_pwstr(url), main) { args.SetCancel(true) } else { Ok(()) }
        }
    }
    let mut token = 0;
    unsafe {
        page.add_NavigationStarting(&NavigationStartingEventHandler::create(Box::new(|_, a| check(a, true))), &mut token)?;
        page.add_FrameNavigationStarting(&NavigationStartingEventHandler::create(Box::new(|_, a| check(a, false))), &mut token)?;
        page.add_NewWindowRequested(
            &NewWindowRequestedEventHandler::create(Box::new(|_, a| a.map_or(Ok(()), |a| a.SetHandled(true)))),
            &mut token,
        )?;
        page.add_PermissionRequested(
            &PermissionRequestedEventHandler::create(Box::new(|_, a| a.map_or(Ok(()), |a| a.SetState(COREWEBVIEW2_PERMISSION_STATE_DENY)))),
            &mut token,
        )?;
        page.cast::<ICoreWebView2_4>()?.add_DownloadStarting(
            &DownloadStartingEventHandler::create(Box::new(|_, a| a.map_or(Ok(()), |a| a.SetCancel(true)))),
            &mut token,
        )?;
        page.add_ProcessFailed(
            &ProcessFailedEventHandler::create(Box::new(|_, a| {
                let mut kind = COREWEBVIEW2_PROCESS_FAILED_KIND::default();
                if let Some(a) = a {
                    a.ProcessFailedKind(&mut kind)?;
                }
                if matches!(
                    kind,
                    COREWEBVIEW2_PROCESS_FAILED_KIND_BROWSER_PROCESS_EXITED | COREWEBVIEW2_PROCESS_FAILED_KIND_RENDER_PROCESS_EXITED
                ) {
                    say(&json!({ "method": "Inspector.targetCrashed" }));
                }
                Ok(())
            })),
            &mut token,
        )
    }
}

fn say(message: &Value) {
    with(|w| _ = w.out.send(message.to_string()));
}

fn fit(h: HWND) {
    let mut r = RECT::default();
    unsafe {
        let _ = GetClientRect(h, &mut r);
        if let Some(c) = controller() {
            let _ = c.SetBounds(r);
        }
    }
}

fn orders(h: HWND) {
    let ready = controller().is_some();
    if !ready {
        let close = with(|w| w.remote.0.orders.lock().iter().any(|o| matches!(o, Order::Close))).unwrap_or(false);
        if close {
            unsafe { PostQuitMessage(0) };
        }
        return;
    }
    while let Some(order) = with(|w| w.remote.next()).flatten() {
        unsafe {
            match order {
                Order::Text(text) => message(h, &text),
                Order::Place(p) if with(|w| w.parent.is_some()) == Some(true) => {
                    let _ = SetWindowPos(h, Some(HWND_TOP), p.x, p.y, p.w, p.h, SWP_NOACTIVATE);
                    round(h, p);
                    if let Some(c) = controller().and_then(|c| c.cast::<ICoreWebView2Controller3>().ok()) {
                        let _ = c.SetRasterizationScale(p.scale);
                    }
                }
                Order::Place(_) => {}
                Order::Close => PostQuitMessage(0),
            }
        }
    }
}

unsafe fn message(h: HWND, text: &str) {
    let m = json::object(text.as_bytes());
    let method = m.text("method");
    unsafe {
        match method.as_str() {
            "LinkTok.show" => {
                if with(|w| w.parent.is_some()) == Some(true) {
                    let _ = ShowWindow(h, SW_SHOWNA);
                } else {
                    let _ = ShowWindow(h, SW_SHOWNORMAL);
                    let _ = SetForegroundWindow(h);
                }
                if let Some(c) = controller() {
                    let _ = c.SetIsVisible(true);
                }
            }
            "Browser.close" => {}
            _ => {
                let Some(page) = with(|w| w.page.clone()).flatten() else { return };
                let id = m.big("id");
                let answer = CallDevToolsProtocolMethodCompletedHandler::create(Box::new(move |r, result| {
                    say(&match r {
                        Ok(()) => json!({ "id": id, "result": json::object(result.as_bytes()) }),
                        Err(e) => json!({ "id": id, "error": { "message": e.message() } }),
                    });
                    Ok(())
                }));
                let wide = |s: &str| s.encode_utf16().chain([0]).collect::<Vec<u16>>();
                let (name, params) = (wide(&method), wide(&m["params"].to_string()));
                if let Err(e) = page.CallDevToolsProtocolMethod(PCWSTR(name.as_ptr()), PCWSTR(params.as_ptr()), &answer) {
                    say(&json!({ "id": id, "error": { "message": e.message() } }));
                }
            }
        }
    }
}

unsafe extern "system" fn proc(h: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    unsafe {
        match msg {
            WAKE => orders(h),
            WM_SIZE => fit(h),
            WM_TIMER => {
                let mut now = RECT::default();
                let _ = GetWindowRect(h, &mut now);
                if with(|w| std::mem::replace(&mut w.seen, now)) != Some(now)
                    && let Some(c) = controller()
                {
                    let _ = c.NotifyParentWindowPositionChanged();
                }
            }
            WM_DPICHANGED => {
                let r = *(lp.0 as *const RECT);
                let _ = SetWindowPos(h, None, r.left, r.top, r.right - r.left, r.bottom - r.top, SWP_NOZORDER | SWP_NOACTIVATE);
            }
            WM_SETFOCUS => {
                if let Some(c) = controller() {
                    let _ = c.MoveFocus(COREWEBVIEW2_MOVE_FOCUS_REASON_PROGRAMMATIC);
                }
            }
            WM_CLOSE | WM_DESTROY => {
                if with(|w| w.out.send(json!({ "method": "LinkTok.closed" }).to_string())).is_some() {
                    let _ = ShowWindow(h, SW_HIDE);
                    PostQuitMessage(0);
                }
            }
            _ => return DefWindowProcW(h, msg, wp, lp),
        }
    }
    LRESULT(0)
}
