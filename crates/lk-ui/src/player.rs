use crate::clients::{Event, Wake};
use crossbeam_channel::Sender;
use eframe::glow;
use egui::{Color32, Painter, Rect, TextureId, Vec2, vec2};
use lk_model::Quality;
use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::path::PathBuf;
use std::rc::{Rc, Weak};
use std::sync::Arc;

#[derive(Clone, Debug, PartialEq)]
pub enum MediaEvent {
    DownloadProgress { key: String, fraction: f64 },
    DownloadFinished { key: String, paths: Vec<PathBuf>, error: String },
}

#[derive(Clone, Debug, PartialEq)]
pub enum Input {
    Url(String),
    File(PathBuf),
    Live(String),
}

#[derive(Clone, Debug, PartialEq)]
pub struct Options {
    pub audio: bool,
    pub loops: bool,
    pub volume: f32,
    pub speed: f32,
    pub play: bool,
    pub start_at: i64,
}

impl Default for Options {
    fn default() -> Self {
        Self { audio: true, loops: false, volume: 1.0, speed: 1.0, play: true, start_at: 0 }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ErrorKind {
    Resource,
    Format,
    Network,
    AccessDenied,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PlayerError {
    pub kind: ErrorKind,
    pub message: String,
}

pub type Cookies = Arc<dyn Fn() -> String + Send + Sync>;

pub type Look = Box<dyn FnOnce(usize) -> Option<(usize, usize, Vec<u8>)> + Send>;

pub trait Playback {
    fn play(&self);
    fn pause(&self);
    fn stop(&self);
    fn seek(&self, ms: i64);
    fn set_volume(&self, volume: f32);
    fn set_speed(&self, speed: f32);
    fn set_loops(&self, loops: bool);
    fn playing(&self) -> bool;
    fn buffering(&self) -> bool;
    fn ended(&self) -> bool;
    fn error(&self) -> Option<PlayerError>;
    fn position(&self) -> i64;
    fn duration(&self) -> i64;
    fn seekable(&self) -> bool;
    fn laps(&self) -> u32;
    fn size(&self) -> (u32, u32);
    fn on_sei(&self, _to: Sender<(i64, Vec<u8>)>) {}
    fn look(&self, _to: Sender<Look>) {}
    fn texture(&self, gl: &Arc<glow::Context>) -> Option<(glow::Texture, u32, u32)>;
    fn report(&self) -> String;
}

pub trait Engine {
    fn player(&self, input: Input, options: Options) -> Box<dyn Playback>;
    fn set_cookies(&self, source: Cookies);
    fn is_cached(&self, url: &str) -> bool;
    fn note_slow(&self);
    fn pick_variant<'a>(&self, list: &'a [Quality], quality: u32, below: Option<u32>) -> Option<&'a Quality>;
    fn download(&self, key: &str, urls: Vec<String>, base_name: &str);
    fn open_downloads_dir(&self);
    fn downloads_dir(&self) -> PathBuf;
    fn save_speed(&self);
    fn cache_bytes(&self) -> u64 {
        0
    }

    fn trim_cache(&self) {}
    fn clear_cache(&self) {}
}

struct Shared {
    engine: Box<dyn Engine>,
    gl: RefCell<Option<Arc<glow::Context>>>,
    ids: RefCell<HashMap<glow::Texture, TextureId>>,
    waiting: RefCell<Vec<glow::Texture>>,
    open: RefCell<Vec<Weak<dyn Playback>>>,
    retired: RefCell<Vec<Rc<dyn Playback>>>,
    wake: Wake,
}

#[derive(Clone)]
pub struct Media(Rc<Shared>);

impl Media {
    pub fn new(events: Sender<Event>, wake: Wake) -> Self {
        let wake_up = wake.clone();
        #[cfg(feature = "media")]
        let engine = real::engine(events, wake);
        #[cfg(not(feature = "media"))]
        let engine: Box<dyn Engine> = Box::new(Nothing { events, wake });
        Self(Rc::new(Shared {
            engine,
            gl: RefCell::default(),
            ids: RefCell::default(),
            waiting: RefCell::default(),
            open: RefCell::default(),
            retired: RefCell::default(),
            wake: wake_up,
        }))
    }

    pub fn player(&self, input: Input, options: Options) -> Player {
        let inner: Rc<dyn Playback> = self.0.engine.player(input, options).into();
        let mut open = self.0.open.borrow_mut();
        open.retain(|p| p.strong_count() > 0);
        open.push(Rc::downgrade(&inner));
        Player { inner, media: self.clone(), last: Cell::new((u64::MAX, None)) }
    }

    pub fn pick_variant<'a>(&self, list: &'a [Quality], quality: i32, below: Option<u32>) -> Option<&'a Quality> {
        self.0.engine.pick_variant(list, quality.max(0) as u32, below)
    }

    pub fn is_cached(&self, url: &str) -> bool {
        self.0.engine.is_cached(url)
    }

    pub fn note_slow(&self) {
        self.0.engine.note_slow();
    }

    pub fn download(&self, key: &str, urls: Vec<String>, base_name: &str) {
        self.0.engine.download(key, urls, base_name);
    }

    pub fn open_downloads_dir(&self) {
        self.0.engine.open_downloads_dir();
    }

    pub fn downloads_dir(&self) -> PathBuf {
        self.0.engine.downloads_dir()
    }

    pub(crate) fn report(&self) -> Vec<String> {
        self.0.open.borrow().iter().filter_map(|p| Some(p.upgrade()?.report())).collect()
    }

    pub(crate) fn set_cookies(&self, source: Cookies) {
        self.0.engine.set_cookies(source);
    }

    pub(crate) fn save_speed(&self) {
        self.0.engine.save_speed();
    }

    pub(crate) fn cache_bytes(&self) -> u64 {
        self.0.engine.cache_bytes()
    }

    pub(crate) fn trim_cache(&self) {
        self.0.engine.trim_cache();
    }

    pub(crate) fn clear_cache(&self) {
        self.0.engine.clear_cache();
    }

    pub(crate) fn attach(&self, frame: &mut eframe::Frame) {
        self.0.retired.take();
        if self.0.gl.borrow().is_none() {
            *self.0.gl.borrow_mut() = frame.gl().cloned();
        }
        for t in self.0.waiting.borrow_mut().drain(..) {
            self.0.ids.borrow_mut().entry(t).or_insert_with(|| frame.register_native_glow_texture(t));
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct VideoFrame {
    pub texture: TextureId,
    pub size: Vec2,
}

pub struct Player {
    inner: Rc<dyn Playback>,
    media: Media,
    last: Cell<(u64, Option<VideoFrame>)>,
}

impl Drop for Player {
    fn drop(&mut self) {
        self.inner.stop();
        let shared = &self.media.0;
        if self.last.get().1.is_some() {
            shared.retired.borrow_mut().push(self.inner.clone());
            (shared.wake)();
        }
    }
}

impl std::ops::Deref for Player {
    type Target = dyn Playback;
    fn deref(&self) -> &Self::Target {
        &*self.inner
    }
}

impl Player {
    #[cfg(test)]
    pub(crate) fn fake(inner: Rc<dyn Playback>, media: Media) -> Self {
        Self { inner, media, last: Cell::default() }
    }

    pub fn frame(&self, ctx: &egui::Context) -> Option<VideoFrame> {
        let now = ctx.cumulative_frame_nr();
        let (seen, last) = self.last.get();
        if seen == now {
            return last;
        }
        let shared = &self.media.0;
        let next = shared.gl.borrow().as_ref().and_then(|gl| self.inner.texture(gl)).and_then(|(t, w, h)| {
            if let Some(id) = shared.ids.borrow().get(&t) {
                return Some(VideoFrame { texture: *id, size: vec2(w as f32, h as f32) });
            }
            shared.waiting.borrow_mut().push(t);
            ctx.request_repaint();
            None
        });
        self.last.set((now, next));
        next
    }

    pub fn paint(&self, p: &Painter, rect: Rect, radius: f32) -> Option<Rect> {
        let f = self.frame(p.ctx())?;
        let k = (rect.width() / f.size.x).min(rect.height() / f.size.y);
        let r = Rect::from_center_size(rect.center(), f.size * k);
        crate::paint::image(p, r, radius, f.texture, f.size, Color32::WHITE);
        Some(r)
    }
}

#[cfg(not(feature = "media"))]
struct Nothing {
    events: Sender<Event>,
    wake: Wake,
}

#[cfg(not(feature = "media"))]
impl Engine for Nothing {
    fn player(&self, _: Input, _: Options) -> Box<dyn Playback> {
        Box::new(Silence)
    }

    fn set_cookies(&self, _: Cookies) {}
    fn is_cached(&self, _: &str) -> bool {
        false
    }

    fn note_slow(&self) {}
    fn pick_variant<'a>(&self, list: &'a [Quality], quality: u32, _: Option<u32>) -> Option<&'a Quality> {
        list.iter().find(|q| quality == 0 || q.p <= quality).or(list.last())
    }

    fn download(&self, key: &str, _: Vec<String>, _: &str) {
        let error = "sin reproductor".to_owned();
        let _ = self.events.send(Event::Media(MediaEvent::DownloadFinished { key: key.into(), paths: Vec::new(), error }));
        (self.wake)();
    }

    fn open_downloads_dir(&self) {}
    fn downloads_dir(&self) -> PathBuf {
        std::env::temp_dir().join("LinkTok Downloads")
    }

    fn save_speed(&self) {}
}

#[cfg(not(feature = "media"))]
struct Silence;
#[cfg(not(feature = "media"))]
impl Playback for Silence {
    fn play(&self) {}
    fn pause(&self) {}
    fn stop(&self) {}
    fn seek(&self, _: i64) {}
    fn set_volume(&self, _: f32) {}
    fn set_speed(&self, _: f32) {}
    fn set_loops(&self, _: bool) {}
    fn playing(&self) -> bool {
        false
    }

    fn buffering(&self) -> bool {
        true
    }

    fn ended(&self) -> bool {
        false
    }

    fn error(&self) -> Option<PlayerError> {
        None
    }

    fn position(&self) -> i64 {
        0
    }

    fn duration(&self) -> i64 {
        0
    }

    fn seekable(&self) -> bool {
        false
    }

    fn laps(&self) -> u32 {
        0
    }

    fn size(&self) -> (u32, u32) {
        (0, 0)
    }

    fn texture(&self, _: &Arc<glow::Context>) -> Option<(glow::Texture, u32, u32)> {
        None
    }

    fn report(&self) -> String {
        "sin reproductor".into()
    }
}

#[cfg(feature = "media")]
mod real {
    use super::*;
    use lk_media as m;

    struct Real(m::Media);

    pub fn engine(events: Sender<Event>, wake: Wake) -> Box<dyn Engine> {
        let (tx, rx) = crossbeam_channel::unbounded();
        let pass = move || {
            for e in rx.try_iter() {
                let e = match e {
                    m::MediaEvent::DownloadProgress { key, fraction } => MediaEvent::DownloadProgress { key, fraction },
                    m::MediaEvent::DownloadFinished { key, paths, error } => MediaEvent::DownloadFinished { key, paths, error },
                };
                let _ = events.send(Event::Media(e));
            }
            wake();
        };
        Box::new(Real(m::Media::new(tx, Arc::new(pass))))
    }

    impl Engine for Real {
        fn player(&self, input: Input, o: Options) -> Box<dyn Playback> {
            let input = match input {
                Input::Url(u) => m::Input::Url(u),
                Input::File(f) => m::Input::File(f),
                Input::Live(u) => m::Input::Live(u),
            };
            let options = m::Options {
                audio: o.audio,
                loops: o.loops,
                volume: o.volume,
                speed: o.speed,
                play: o.play,
                start_at: o.start_at,
                wake: None,
            };
            Box::new(self.0.player(input, options))
        }

        fn set_cookies(&self, source: Cookies) {
            self.0.set_cookies(source);
        }

        fn is_cached(&self, url: &str) -> bool {
            self.0.is_cached(url)
        }

        fn note_slow(&self) {
            self.0.note_slow();
        }

        fn pick_variant<'a>(&self, list: &'a [Quality], quality: u32, below: Option<u32>) -> Option<&'a Quality> {
            self.0.pick_variant(list, quality, below)
        }

        fn download(&self, key: &str, urls: Vec<String>, base_name: &str) {
            self.0.download(key, urls, base_name);
        }

        fn open_downloads_dir(&self) {
            self.0.open_downloads_dir();
        }

        fn downloads_dir(&self) -> PathBuf {
            self.0.downloads_dir()
        }

        fn save_speed(&self) {
            self.0.save_speed();
        }

        fn cache_bytes(&self) -> u64 {
            self.0.cache_bytes()
        }

        fn trim_cache(&self) {
            self.0.trim_cache();
        }

        fn clear_cache(&self) {
            self.0.clear_cache();
        }
    }

    impl Playback for m::Player {
        fn play(&self) {
            m::Player::play(self);
        }

        fn pause(&self) {
            m::Player::pause(self);
        }

        fn stop(&self) {
            m::Player::stop(self);
        }

        fn seek(&self, ms: i64) {
            m::Player::seek(self, ms);
        }

        fn set_volume(&self, volume: f32) {
            m::Player::set_volume(self, volume);
        }

        fn set_speed(&self, speed: f32) {
            m::Player::set_speed(self, speed);
        }

        fn set_loops(&self, loops: bool) {
            m::Player::set_loops(self, loops);
        }

        fn playing(&self) -> bool {
            m::Player::playing(self)
        }

        fn buffering(&self) -> bool {
            m::Player::buffering(self)
        }

        fn ended(&self) -> bool {
            self.status() == m::MediaStatus::EndOfMedia
        }

        fn error(&self) -> Option<PlayerError> {
            let e = m::Player::error(self)?;
            let kind = match e.kind {
                m::ErrorKind::Resource => ErrorKind::Resource,
                m::ErrorKind::Format => ErrorKind::Format,
                m::ErrorKind::Network => ErrorKind::Network,
                m::ErrorKind::AccessDenied => ErrorKind::AccessDenied,
            };
            Some(PlayerError { kind, message: e.message })
        }

        fn position(&self) -> i64 {
            m::Player::position(self)
        }

        fn duration(&self) -> i64 {
            m::Player::duration(self)
        }

        fn seekable(&self) -> bool {
            m::Player::seekable(self)
        }

        fn laps(&self) -> u32 {
            m::Player::laps(self)
        }

        fn size(&self) -> (u32, u32) {
            m::Player::size(self)
        }

        fn on_sei(&self, to: Sender<(i64, Vec<u8>)>) {
            m::Player::on_sei(self, Some(to));
        }

        fn look(&self, to: Sender<Look>) {
            m::Player::shot(self, move |shot| {
                let _ = to.try_send(Box::new(move |short| shot.picture(short).inspect_err(|e| log::warn!("sin cuadro: {e}")).ok()));
            });
        }

        fn texture(&self, gl: &Arc<glow::Context>) -> Option<(glow::Texture, u32, u32)> {
            m::Player::texture(self, gl).map(|t| (t.texture, t.width, t.height))
        }

        fn report(&self) -> String {
            let ((w, h), s) = (m::Player::size(self), m::Player::stats(self));
            format!(
                "{:?} {w}x{h} en {} de {} ms, sonido {}, {} vistos de {} ({} tarde, {} µs), {} cortes, {} esperas, hevc {}, gráfica {}{}",
                m::Player::state(self),
                m::Player::position(self),
                m::Player::duration(self),
                m::Player::has_audio(self),
                s.shown,
                s.decoded,
                s.dropped,
                s.lag_us,
                s.underruns,
                s.stalls,
                s.hevc,
                s.hardware,
                m::Player::error(self).map_or(String::new(), |e| format!(", error {}", e.message))
            )
        }
    }
}
