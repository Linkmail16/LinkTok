use crate::bits::{nals, sei};
use crate::demux::{self, Demux, OpenError, Track, VideoCodec, VideoInfo};
use crate::frame::{Frame, Notes, VideoDecoder};
use crate::media::{Media, MediaInner, Wake};
use crate::os::{self, Alive, AudioDecoder, Output, Sound, Tick, Timer, View};
use crate::shot::{Shot, Want};
use crate::source::{ReadError, Source};
use crate::stretch::{Pcm, Piece, Stretch};
use crossbeam_channel::Sender;
use parking_lot::{Condvar, Mutex};
use std::cell::RefCell;
use std::collections::VecDeque;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

const AUDIO_AHEAD: i64 = 400_000;
const VIDEO_AHEAD: usize = 3;
const AUDIO_START: i64 = 120_000;
const AUDIO_RESUME: i64 = 350_000;
const NEAR: i64 = 3_000;
const REFILL: i64 = 2_000_000;

#[derive(Clone, Debug, PartialEq)]
pub enum Input {
    Url(String),
    File(PathBuf),
    Live(String),
}

#[derive(Clone)]
pub struct Options {
    pub audio: bool,
    pub loops: bool,
    pub volume: f32,
    pub speed: f32,
    pub play: bool,
    pub start_at: i64,
    pub wake: Option<Wake>,
}

impl Default for Options {
    fn default() -> Self {
        Self { audio: true, loops: false, volume: 1.0, speed: 1.0, play: true, start_at: 0, wake: None }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum PlaybackState {
    #[default]
    Stopped,
    Playing,
    Paused,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum MediaStatus {
    #[default]
    NoMedia,
    Loading,
    Loaded,
    Stalled,
    Buffering,
    Buffered,
    EndOfMedia,
    Invalid,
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

#[derive(Clone, Copy, Debug, Default)]
pub struct Stats {
    pub decoded: u64,
    pub shown: u64,
    pub dropped: u64,
    pub stalls: u32,
    pub underruns: u32,
    pub lag_us: i64,
    pub hardware: bool,
    pub hevc: bool,
}

#[derive(Default)]
struct State {
    playing: bool,
    stopped: bool,
    closed: bool,
    loops: bool,
    audio_wanted: bool,
    speed: f64,
    volume: f32,

    seek: Option<i64>,
    epoch: u32,
    opened: bool,
    status: MediaStatus,
    error: Option<PlayerError>,
    duration: i64,
    end: i64,
    through: i64,
    seekable: bool,
    has_video: bool,
    has_audio: bool,
    size: (u32, u32),

    pcm: Pcm,
    audio_done: bool,
    frames: VecDeque<Arc<Frame>>,
    video_done: bool,
    refill: bool,
    first: bool,

    due: VecDeque<Arc<Frame>>,
    has_frame: bool,
    clock: i64,
    clock_at: Option<Instant>,
    laps_before: u32,
    on_sei: Option<Sender<(i64, Vec<u8>)>>,
    want: Option<Want>,
    last_taken: Option<Instant>,
    stats: Stats,
}

impl State {
    fn now(&self) -> i64 {
        let t = self.clock_at.map_or(self.clock, |at| self.clock + (at.elapsed().as_secs_f64().min(0.1) * 1e6 * self.speed) as i64);
        if self.end > 0 { t.min(self.end) } else { t }
    }

    fn split(&self, t: i64) -> (u32, i64) {
        if self.duration == 0 {
            (0, t.max(0))
        } else if self.end > 0 && t >= self.end {
            ((self.end / self.duration - 1) as u32, self.duration)
        } else {
            ((t / self.duration) as u32, t % self.duration)
        }
    }

    fn again(&mut self, base: i64) -> bool {
        let next = base + self.duration;
        if self.duration == 0 || (self.end > 0 && next >= self.end) {
            return false;
        }
        if self.loops || self.through >= next {
            self.through = self.through.max(next);
            return true;
        }
        self.end = next;
        false
    }

    fn begin(&mut self, at: i64) {
        self.epoch = self.epoch.wrapping_add(1);
        self.laps_before += self.split(self.now()).0 + (self.status == MediaStatus::EndOfMedia) as u32;
        (self.end, self.through) = (0, 0);
        (self.clock, self.clock_at) = (at, None);
        self.pcm.clear();
        self.frames.clear();
        (self.audio_done, self.video_done) = (false, false);
        self.first = true;
        self.refill = false;
    }

    fn close_media(&mut self) {
        self.begin(0);
        self.due.clear();
        self.seek = None;
        self.opened = false;
        self.has_frame = false;
        self.error = None;
    }

    fn ahead(&self) -> i64 {
        self.pcm.time(self.pcm.end() as f64) - self.now()
    }
}

struct Shared {
    st: Mutex<State>,
    work: Condvar,
    interrupt: AtomicBool,
    source: Mutex<Option<Arc<Source>>>,
    sei: AtomicBool,
    tick: Arc<Tick>,
    wake: Wake,
}

impl Shared {
    fn poke(&self) {
        self.work.notify_all();
        self.tick.set();
    }

    fn interrupt(&self) {
        if let Some(s) = &*self.source.lock() {
            s.wake();
        }
        self.poke();
    }
}

pub struct Player {
    _alive: Alive,
    shared: Arc<Shared>,
    view: RefCell<View>,
    input: Input,
}

impl Media {
    pub fn player(&self, input: Input, options: Options) -> Player {
        let shared = Arc::new(Shared {
            st: Mutex::new(State {
                playing: options.play,
                loops: options.loops,
                audio_wanted: options.audio,
                speed: options.speed.clamp(0.25, 4.0) as f64,
                volume: options.volume.clamp(0.0, 1.0),
                status: MediaStatus::Loading,
                first: true,
                ..Default::default()
            }),
            work: Condvar::new(),
            interrupt: AtomicBool::new(false),
            source: Mutex::new(None),
            sei: AtomicBool::new(false),
            tick: Arc::new(Tick::new()),
            wake: options.wake.unwrap_or_else(|| self.0.wake.clone()),
        });
        let spawn = |name: &str, f: Box<dyn FnOnce() + Send>| {
            let made = std::thread::Builder::new().name(name.into()).stack_size(1 << 20).spawn(f);
            if let Err(e) = made {
                log::error!("no se pudo crear el hilo del reproductor: {e}");
            }
        };
        let (s, media, from) = (shared.clone(), self.0.clone(), input.clone());
        spawn("video", Box::new(move || Worker::new(s, media, from, options.start_at * 1000).run()));
        let s = shared.clone();
        spawn("sonido", Box::new(move || Pace::new(s).run()));
        Player { _alive: Alive::new(), shared, view: RefCell::default(), input }
    }
}

impl Player {
    pub fn input(&self) -> &Input {
        &self.input
    }

    pub fn play(&self) {
        {
            let mut st = self.shared.st.lock();
            if st.error.is_some() {
                st.close_media();
                st.status = MediaStatus::Loading;
            } else if st.status == MediaStatus::EndOfMedia {
                st.begin(0);
                st.seek = Some(0);
                st.status = MediaStatus::Buffering;
            }
            st.stopped = false;
            st.playing = true;
        }
        self.shared.poke();
    }

    pub fn pause(&self) {
        {
            let mut st = self.shared.st.lock();
            st.playing = false;
            let now = st.now();
            (st.clock, st.clock_at) = (now, None);
        }
        self.shared.poke();
    }

    pub fn toggle(&self) {
        if self.playing() { self.pause() } else { self.play() }
    }

    pub fn stop(&self) {
        {
            let mut st = self.shared.st.lock();
            st.close_media();
            st.playing = false;
            st.stopped = true;
            st.status = MediaStatus::NoMedia;
            self.shared.interrupt.store(true, Ordering::Relaxed);
        }
        self.shared.interrupt();
    }

    pub fn seek(&self, ms: i64) {
        {
            let mut st = self.shared.st.lock();
            if st.stopped || st.error.is_some() || (st.opened && !st.seekable) {
                return;
            }
            let at = if st.opened { (ms * 1000).clamp(0, (st.duration - 50_000).max(0)) } else { ms.max(0) * 1000 };
            st.begin(at);
            st.seek = Some(at);
            if st.status == MediaStatus::EndOfMedia {
                st.status = MediaStatus::Buffered;
            }
            self.shared.interrupt.store(true, Ordering::Relaxed);
        }
        self.shared.interrupt();
    }

    pub fn set_volume(&self, volume: f32) {
        self.shared.st.lock().volume = volume.clamp(0.0, 1.0);
    }

    pub fn set_speed(&self, speed: f32) {
        let mut st = self.shared.st.lock();
        let speed = speed.clamp(0.25, 4.0) as f64;
        if st.speed != speed {
            let now = st.now();
            if st.clock_at.is_some() {
                (st.clock, st.clock_at) = (now, Some(Instant::now()));
            }
            st.speed = speed;
        }
    }

    pub fn set_loops(&self, loops: bool) {
        self.shared.st.lock().loops = loops;
        self.shared.poke();
    }

    pub fn on_sei(&self, to: Option<Sender<(i64, Vec<u8>)>>) {
        let mut st = self.shared.st.lock();
        self.shared.sei.store(to.is_some(), Ordering::Relaxed);
        st.on_sei = to;
    }

    pub(crate) fn want(&self, want: Want) {
        self.shared.st.lock().want = Some(want);
    }

    pub fn state(&self) -> PlaybackState {
        let st = self.shared.st.lock();
        if st.stopped || st.status == MediaStatus::EndOfMedia || st.error.is_some() {
            PlaybackState::Stopped
        } else if st.playing {
            PlaybackState::Playing
        } else {
            PlaybackState::Paused
        }
    }

    pub fn playing(&self) -> bool {
        self.state() == PlaybackState::Playing
    }

    pub fn status(&self) -> MediaStatus {
        self.shared.st.lock().status
    }

    pub fn buffering(&self) -> bool {
        matches!(self.status(), MediaStatus::Loading | MediaStatus::Buffering | MediaStatus::Stalled)
    }

    pub fn error(&self) -> Option<PlayerError> {
        self.shared.st.lock().error.clone()
    }

    pub fn position(&self) -> i64 {
        let st = self.shared.st.lock();
        st.split(st.now()).1 / 1000
    }

    pub fn duration(&self) -> i64 {
        self.shared.st.lock().duration / 1000
    }

    pub fn seekable(&self) -> bool {
        self.shared.st.lock().seekable
    }

    pub fn laps(&self) -> u32 {
        let st = self.shared.st.lock();
        st.laps_before + st.split(st.now()).0 + (st.status == MediaStatus::EndOfMedia) as u32
    }

    pub fn has_video(&self) -> bool {
        self.shared.st.lock().has_video
    }

    pub fn has_audio(&self) -> bool {
        self.shared.st.lock().has_audio
    }

    pub fn has_frame(&self) -> bool {
        self.shared.st.lock().has_frame
    }

    pub fn size(&self) -> (u32, u32) {
        self.shared.st.lock().size
    }

    pub fn stats(&self) -> Stats {
        self.shared.st.lock().stats
    }

    pub fn texture(&self, gl: &Arc<glow::Context>) -> Option<Texture> {
        let (next, then) = {
            let mut st = self.shared.st.lock();
            let next = st.due.pop_front();
            if let Some(f) = &next
                && let Some(want) = st.want.take()
            {
                want(Shot(f.clone()));
            }
            st.last_taken = Some(Instant::now());
            let then = st.due.front().or(st.frames.front()).cloned();
            if let Some(f) = &next {
                st.stats.shown += 1;
                st.stats.lag_us = st.now() - f.pts;
                if !st.due.is_empty() {
                    drop(st);
                    (self.shared.wake)();
                }
            }
            (next, then)
        };
        if !self.shared.st.lock().has_frame {
            return None;
        }
        self.view.borrow_mut().update(gl, next.as_deref(), then.as_deref())
    }
}

impl Drop for Player {
    fn drop(&mut self) {
        {
            let mut st = self.shared.st.lock();
            st.closed = true;
            self.shared.interrupt.store(true, Ordering::Relaxed);
        }
        self.shared.interrupt();
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Texture {
    pub texture: glow::Texture,
    pub width: u32,
    pub height: u32,
}

struct Worker {
    shared: Arc<Shared>,
    media: Arc<MediaInner>,
    input: Input,
    start_at: i64,
    demux: Option<Box<dyn Demux>>,
    video: Option<Box<dyn VideoDecoder>>,
    audio: Option<AudioDecoder>,
    video_base: i64,
    audio_base: i64,
    from: i64,
    before: Option<Frame>,
    notes: Vec<(i64, Notes)>,
    epoch: u32,
    out: Vec<Frame>,
    sounds: Vec<Sound>,
}

enum Todo {
    Close,
    Open,
    Seek(i64),
    Refill,
    Audio,
    Video,
}

enum Fail {
    Read(ReadError),
    Format(String),
}

impl From<ReadError> for Fail {
    fn from(e: ReadError) -> Self {
        Fail::Read(e)
    }
}

fn explain(e: Fail) -> PlayerError {
    let (kind, message) = match e {
        Fail::Format(m) => (ErrorKind::Format, m),
        Fail::Read(ReadError::Http(code)) => {
            (if matches!(code, 401 | 403) { ErrorKind::AccessDenied } else { ErrorKind::Resource }, format!("El servidor respondió {code}"))
        }
        Fail::Read(ReadError::Net(m)) => (ErrorKind::Network, m),
        Fail::Read(ReadError::Timeout) => (ErrorKind::Network, "La red no responde".into()),
        Fail::Read(ReadError::File(m)) => (ErrorKind::Resource, m),
        Fail::Read(ReadError::Stopped) => (ErrorKind::Resource, String::new()),
    };
    PlayerError { kind, message }
}

pub(crate) fn open_input(media: &Arc<MediaInner>, input: &Input) -> Result<Arc<Source>, ReadError> {
    Ok(Arc::new(match input {
        Input::Url(u) => media.open_url(u, false)?,
        Input::Live(u) => media.open_url(u, true)?,
        Input::File(p) => Source::open_file(p)?,
    }))
}

impl Worker {
    fn new(shared: Arc<Shared>, media: Arc<MediaInner>, input: Input, start_at: i64) -> Self {
        Self {
            shared,
            media,
            input,
            start_at,
            demux: None,
            video: None,
            audio: None,
            video_base: 0,
            audio_base: 0,
            from: 0,
            before: None,
            notes: Vec::new(),
            epoch: 0,
            out: Vec::new(),
            sounds: Vec::new(),
        }
    }

    fn run(mut self) {
        os::init_thread();
        loop {
            let todo = self.wait();
            if matches!(todo, Todo::Close) {
                break;
            }
            let done = catch_unwind(AssertUnwindSafe(|| match todo {
                Todo::Close => Ok(()),
                Todo::Open => self.open(),
                Todo::Seek(at) => self.seek(at),
                Todo::Refill => self.refill(),
                Todo::Audio => self.read_audio(),
                Todo::Video => self.read_video(),
            }))
            .unwrap_or_else(|_| Err(Fail::Format("No se pudo reproducir".into())));
            match done {
                Ok(()) | Err(Fail::Read(ReadError::Stopped)) => {}
                Err(e) => self.fail(e),
            }
        }
        self.release();
    }

    fn release(&mut self) {
        self.before = None;
        self.out.clear();
        self.demux = None;
        self.video = None;
        self.audio = None;
        *self.shared.source.lock() = None;
    }

    fn fail(&mut self, e: Fail) {
        let error = explain(e);
        log::info!("reproductor: {}", error.message);
        self.release();
        let mut st = self.shared.st.lock();
        if st.closed || st.stopped {
            return;
        }
        if st.epoch != self.epoch {
            st.opened = false;
            return;
        }
        let now = st.now();
        (st.clock, st.clock_at) = (now, None);
        st.error = Some(error);
        st.status = MediaStatus::Invalid;
        st.playing = false;
        drop(st);
        self.shared.poke();
        (self.shared.wake)();
    }

    fn wait(&mut self) -> Todo {
        let mut st = self.shared.st.lock();
        loop {
            if st.closed {
                return Todo::Close;
            }
            if st.stopped || st.error.is_some() || !st.opened {
                if self.shared.source.lock().is_some() {
                    drop(st);
                    self.release();
                    st = self.shared.st.lock();
                    continue;
                }
                if !st.stopped && st.error.is_none() {
                    self.epoch = st.epoch;
                    self.shared.interrupt.store(false, Ordering::Relaxed);
                    st.status = MediaStatus::Loading;
                    return Todo::Open;
                }
            } else {
                if let Some(at) = st.seek.take() {
                    self.epoch = st.epoch;
                    self.shared.interrupt.store(false, Ordering::Relaxed);
                    return Todo::Seek(at);
                }
                if st.refill {
                    return Todo::Refill;
                }
                let ahead = st.ahead();
                let audio = self.audio.is_some() && !st.audio_done && ahead < AUDIO_AHEAD;
                let video = self.video.is_some() && !st.video_done && st.frames.len() < VIDEO_AHEAD;
                if audio && (!video || ahead < AUDIO_START) {
                    return Todo::Audio;
                }
                if video {
                    return Todo::Video;
                }
            }
            self.shared.work.wait(&mut st);
        }
    }

    fn open(&mut self) -> Result<(), Fail> {
        let source = open_input(&self.media, &self.input)?;
        *self.shared.source.lock() = Some(source.clone());
        let live = matches!(self.input, Input::Live(_));
        let mut demux = demux::open(source, live, &self.shared.interrupt).map_err(|e| match e {
            OpenError::Read(e) => Fail::Read(e),
            OpenError::Format(m) => Fail::Format(m),
        })?;
        let wanted = self.shared.st.lock().audio_wanted;
        let video = demux.video().map(os::video_decoder);
        let audio = demux.audio().filter(|_| wanted).map(AudioDecoder::new);
        let (video, video_error) = split(video);
        let (audio, audio_error) = split(audio);
        if video.is_none() && audio.is_none() {
            let why = video_error.or(audio_error).unwrap_or_else(|| "No hay nada que reproducir".into());
            return Err(Fail::Format(why));
        }
        if let Some(e) = video_error.or(audio_error) {
            log::warn!("reproductor: {e}");
        }
        (self.video, self.audio) = (video, audio);
        for (track, used) in [(Track::Video, self.video.is_some()), (Track::Audio, self.audio.is_some())] {
            if !used {
                demux.ignore(track);
            }
        }
        let duration = demux.duration();
        let mut at = std::mem::take(&mut self.start_at);
        if at > duration - 2_000_000 {
            at = 0;
        }
        {
            let mut st = self.shared.st.lock();
            if st.epoch != self.epoch && st.seek.is_none() {
                return Err(ReadError::Stopped.into());
            }
            if let Some(to) = st.seek.take() {
                at = to.clamp(0, (duration - 50_000).max(0));
            }
            self.epoch = st.epoch;
            self.shared.interrupt.store(false, Ordering::Relaxed);
            st.duration = duration;
            st.seekable = demux.seekable() && duration > 0;
            st.has_video = self.video.is_some();
            st.has_audio = self.audio.is_some();
            st.stats.hevc = demux.video().is_some_and(|v| v.codec == VideoCodec::Hevc);
            st.opened = true;
            (st.clock, st.clock_at) = (at, None);
            st.status = MediaStatus::Loaded;
        }
        self.demux = Some(demux);
        (self.shared.wake)();
        self.start(at)
    }

    fn seek(&mut self, at: i64) -> Result<(), Fail> {
        if let Some(v) = &mut self.video {
            v.flush();
        }
        if let Some(a) = &mut self.audio {
            a.flush();
        }
        self.start(at)
    }

    fn start(&mut self, at: i64) -> Result<(), Fail> {
        (self.video_base, self.audio_base, self.from, self.before) = (0, 0, at, None);
        self.notes.clear();
        if let Some(d) = self.demux.as_mut().filter(|_| at > 0 || self.epoch > 0) {
            for track in [Track::Video, Track::Audio] {
                d.seek(track, at, &self.shared.interrupt)?;
            }
        }
        let mut st = self.shared.st.lock();
        if st.epoch == self.epoch {
            st.pcm.clear();
            st.audio_done = self.audio.is_none();
            st.video_done = self.video.is_none();
        }
        drop(st);
        self.shared.poke();
        Ok(())
    }

    fn refill(&mut self) -> Result<(), Fail> {
        if let Some(d) = &self.demux {
            d.gather(REFILL, &self.shared.interrupt)?;
        }
        let mut st = self.shared.st.lock();
        st.refill &= st.epoch != self.epoch;
        Ok(())
    }

    fn read_audio(&mut self) -> Result<(), Fail> {
        let (Some(demux), Some(decoder)) = (&mut self.demux, &mut self.audio) else { return Ok(()) };
        let packet = demux.next(Track::Audio, &self.shared.interrupt)?;
        let ended = packet.is_none();
        let duration = demux.duration();
        let mut quiet = None;
        if let Some(p) = packet {
            if let Some(config) = p.config {
                match AudioDecoder::new(&demux::AudioCodec::Aac(config)) {
                    Ok(d) => *decoder = d,
                    Err(e) => log::warn!("reproductor: {e}"),
                }
            }
            if p.data.is_empty() {
                quiet = Some(p.pts);
            } else {
                decoder.send(&p.data, p.pts, &mut self.sounds).map_err(Fail::Format)?;
            }
        }
        let mut st = self.shared.st.lock();
        if st.epoch != self.epoch {
            self.sounds.clear();
            return Ok(());
        }
        let limit = if duration > 0 { self.audio_base + duration } else { i64::MAX / 4_000_000 };
        for mut s in self.sounds.drain(..) {
            if st.pcm.rate == 0 {
                st.pcm.rate = s.rate;
                st.pcm.restart(self.from);
            }
            let rate = st.pcm.rate;
            if s.rate != rate {
                s.data = resample(&s.data, s.rate, rate);
            }
            let (at, until) = (st.pcm.index(s.pts + self.audio_base), st.pcm.index(limit));
            st.pcm.push(at, &s.data, until);
        }
        if let Some(pts) = quiet {
            let at = st.pcm.index(pts);
            st.pcm.silence(at);
        }
        if ended && st.pcm.rate == 0 && !st.has_video {
            return Err(Fail::Format("No se pudo decodificar el sonido".into()));
        }
        if ended {
            if duration > 0 && st.pcm.rate > 0 {
                let at = st.pcm.index(limit);
                st.pcm.silence(at);
            }
            if st.pcm.rate > 0 && st.again(self.audio_base) {
                st.pcm.exact();
                drop(st);
                self.audio_base += duration;
                decoder.flush();
                demux.seek(Track::Audio, 0, &self.shared.interrupt)?;
            } else {
                st.audio_done = true;
                drop(st);
            }
        } else {
            drop(st);
        }
        self.shared.tick.set();
        Ok(())
    }

    fn read_video(&mut self) -> Result<(), Fail> {
        let (Some(demux), Some(decoder)) = (&mut self.demux, &mut self.video) else { return Ok(()) };
        let packet = demux.next(Track::Video, &self.shared.interrupt)?;
        let ended = packet.is_none();
        let base = self.video_base;
        match packet {
            Some(p) if p.data.is_empty() => {
                let mut st = self.shared.st.lock();
                if st.ahead() > AUDIO_START {
                    self.shared.work.wait_for(&mut st, Duration::from_millis(100));
                }
                return Ok(());
            }
            Some(p) => {
                if let Some(config) = &p.config {
                    decoder.set_config(config).map_err(Fail::Format)?;
                }
                if self.shared.sei.load(Ordering::Relaxed) {
                    let notes = read_notes(&p.data, demux.video());
                    if !notes.is_empty() {
                        self.notes.push((p.pts + base, notes));
                        let extra = self.notes.len().saturating_sub(300);
                        self.notes.drain(..extra);
                    }
                }
                decoder.send(&p.data, p.pts + base, p.key, &mut self.out).map_err(Fail::Format)?;
            }
            None => decoder.drain(&mut self.out).map_err(Fail::Format)?,
        }
        let duration = demux.duration();
        let mut st = self.shared.st.lock();
        if st.epoch != self.epoch {
            self.out.clear();
            self.before = None;
            return Ok(());
        }
        for mut f in self.out.drain(..) {
            st.stats.decoded += 1;
            if !self.notes.is_empty() {
                attach(&mut self.notes, &mut f);
            }
            st.stats.hardware = f.hardware;
            if f.pts <= self.from {
                self.before = Some(f);
                continue;
            }
            if let Some(mut b) = self.before.take() {
                b.pts = self.from;
                st.frames.push_back(Arc::new(b));
            }
            f.pts = f.pts.max(base);
            st.frames.push_back(Arc::new(f));
        }
        if ended && st.stats.decoded == 0 {
            if self.audio.is_none() || st.audio_done && st.pcm.rate == 0 {
                return Err(Fail::Format("No se pudo decodificar el video".into()));
            }
            (st.has_video, st.video_done) = (false, true);
            drop(st);
            self.video = None;
            demux.ignore(Track::Video);
            self.shared.poke();
            return Ok(());
        }
        if ended {
            if let Some(mut b) = self.before.take() {
                b.pts = self.from;
                st.frames.push_back(Arc::new(b));
            }
            if st.again(self.video_base) {
                drop(st);
                self.video_base += duration;
                demux.seek(Track::Video, 0, &self.shared.interrupt)?;
                self.from = self.video_base - 1;
            } else {
                st.video_done = true;
            }
        }
        self.shared.tick.set();
        Ok(())
    }
}

fn read_notes(data: &[u8], info: Option<&VideoInfo>) -> Notes {
    let mut out = Vec::new();
    let Some(info) = info else { return out };
    let (hevc, at) = if info.codec == VideoCodec::Hevc { (true, 21) } else { (false, 4) };
    let len_size = info.config.get(at).map_or(4, |b| (b & 3) as usize + 1);
    for nal in nals(data, len_size).filter(|n| !n.is_empty()) {
        match (hevc, nal[0] >> 1 & 63, nal[0] & 31) {
            (true, 39 | 40, _) => sei(nal, 2, &mut out),
            (false, _, 6) => sei(nal, 1, &mut out),
            _ => {}
        }
    }
    out
}

fn attach(waiting: &mut Vec<(i64, Notes)>, f: &mut Frame) {
    waiting.sort_by_key(|n| n.0);
    let n = waiting.partition_point(|n| n.0 <= f.pts);
    f.notes.extend(waiting.drain(..n).flat_map(|n| n.1));
}

fn split<T>(r: Option<Result<T, String>>) -> (Option<T>, Option<String>) {
    match r {
        Some(Ok(v)) => (Some(v), None),
        Some(Err(e)) => (None, Some(e)),
        None => (None, None),
    }
}

fn resample(v: &[f32], from: u32, to: u32) -> Vec<f32> {
    let v = v.as_chunks::<2>().0;
    if v.is_empty() {
        return Vec::new();
    }
    let n = v.len() as u64 * to as u64 / from as u64;
    (0..n)
        .flat_map(|i| {
            let p = i as f64 * from as f64 / to as f64;
            let (a, k) = (v[p as usize], (p.fract()) as f32);
            let b = v[(p as usize + 1).min(v.len() - 1)];
            [a[0] + (b[0] - a[0]) * k, a[1] + (b[1] - a[1]) * k]
        })
        .collect()
}

struct Pace {
    shared: Arc<Shared>,
    timer: Timer,
    out: Option<Output>,
    old: Option<Output>,
    retry: Option<Instant>,
    stretch: Stretch,
    pieces: VecDeque<(u64, Piece)>,
    epoch: u32,
    running: bool,
    started: bool,
    last_pts: i64,
    buf: Vec<[f32; 2]>,
    fresh: Vec<Piece>,
    wake: bool,
}

impl Pace {
    fn new(shared: Arc<Shared>) -> Self {
        Self {
            shared,
            timer: Timer::new(),
            out: None,
            old: None,
            retry: None,
            stretch: Stretch::new(),
            pieces: VecDeque::new(),
            epoch: 0,
            running: false,
            started: false,
            last_pts: 0,
            buf: Vec::new(),
            fresh: Vec::new(),
            wake: false,
        }
    }

    fn run(mut self) {
        os::init_thread();
        os::urgent_thread();
        while let Some(wait) = self.step() {
            self.old = None;
            self.settle();
            if std::mem::take(&mut self.wake) {
                (self.shared.wake)();
            }
            self.sleep(wait);
        }
    }

    fn settle(&mut self) {
        let Some(o) = &mut self.out else { return };
        if !self.running {
            o.stop();
        } else if let Err(e) = o.start() {
            log::info!("sin salida de sonido: {e}");
            (self.out, self.started, self.running) = (None, false, false);
            self.retry = Some(Instant::now());
        }
    }

    fn sleep(&self, wait: Option<i64>) {
        self.timer.wait(&self.shared.tick, self.out.as_ref().filter(|_| self.running), wait);
    }

    fn open_output(&mut self, rate: u32) {
        if self.out.as_ref().is_some_and(|o| o.rate == rate) || self.retry.is_some_and(|t| t.elapsed().as_secs() < 3) {
            return;
        }
        self.out = None;
        match Output::open(rate, &self.shared.tick) {
            Ok(o) => (self.out, self.retry) = (Some(o), None),
            Err(e) => {
                log::info!("sin salida de sonido: {e}");
                self.retry = Some(Instant::now());
            }
        }
    }

    fn restart(&mut self, at: i64, pcm: &Pcm) {
        self.stretch.restart(pcm.index(at));
        self.pieces.clear();
    }

    fn step(&mut self) -> Option<Option<i64>> {
        let shared = self.shared.clone();
        let moved = self.running
            && (self.out.as_mut().is_some_and(|o| o.moved())
                || self.out.is_none() && self.retry.is_some_and(|t| t.elapsed().as_secs() >= 3));
        let mut st = shared.st.lock();
        if st.closed {
            return None;
        }
        if moved && st.has_audio {
            let now = st.now();
            (st.clock, st.clock_at) = (now, None);
            (self.running, self.started, self.old) = (false, false, self.out.take());
        }
        if st.epoch != self.epoch {
            (self.epoch, self.running, self.started, self.last_pts) = (st.epoch, false, false, st.clock);
        }
        if !st.opened || st.error.is_some() || st.status == MediaStatus::EndOfMedia {
            self.running = false;
            return Some(None);
        }
        if st.first
            && let Some(f) = st.frames.pop_front()
        {
            st.first = false;
            self.last_pts = f.pts;
            show(&mut st, f);
            shared.work.notify_all();
            self.wake = true;
        }

        if !st.playing {
            if self.running {
                self.running = false;
                self.wake = true;
            }
            if st.status != MediaStatus::Loaded && self.ready(&st, AUDIO_START) {
                st.status = MediaStatus::Buffered;
            }
            return Some(None);
        }

        if !self.running {
            let enough = if st.status == MediaStatus::Stalled { AUDIO_RESUME } else { AUDIO_START };
            if !self.ready(&st, enough) {
                if !matches!(st.status, MediaStatus::Stalled | MediaStatus::Buffering) {
                    st.status = MediaStatus::Buffering;
                    self.wake = true;
                }
                return Some(None);
            }
            let mut fresh = false;
            if st.has_audio && st.pcm.rate > 0 {
                let rate = st.pcm.rate;
                if self.out.as_ref().is_none_or(|o| o.rate != rate) {
                    drop(st);
                    self.open_output(rate);
                    (fresh, self.started) = (true, false);
                    st = shared.st.lock();
                    if st.epoch != self.epoch || st.closed || !st.playing {
                        return Some(Some(500));
                    }
                }
            }
            if !self.started {
                if self.out.as_ref().is_some_and(|o| o.written > 0) {
                    drop(st);
                    if self.out.as_mut().is_some_and(|o| o.reset().is_err()) {
                        self.out = None;
                    }
                    return Some(Some(500));
                }
                self.restart(st.clock, &st.pcm);
                self.started = true;
            }
            if self.out.is_some() && self.feed(&mut st).is_err() {
                (self.old, self.started) = (self.out.take(), false);
                if !fresh {
                    return Some(Some(500));
                }
                self.retry = Some(Instant::now());
            }
            self.running = true;
            st.clock_at = Some(Instant::now());
            st.status = MediaStatus::Buffered;
            self.wake = true;
        } else if self.out.is_some() && self.feed(&mut st).is_err() {
            let now = st.now();
            (st.clock, st.clock_at) = (now, None);
            (self.old, self.started, self.running) = (self.out.take(), false, false);
            return Some(Some(100_000));
        }

        let now = self.time(&mut st);
        if st.end > 0 && now >= st.end - NEAR && st.audio_done && st.video_done && st.frames.is_empty() {
            (st.clock, st.clock_at) = (st.end, None);
            st.status = MediaStatus::EndOfMedia;
            st.playing = false;
            self.running = false;
            drop(st);
            self.wake = true;
            return Some(None);
        }
        let over = if st.has_audio { st.audio_done && st.ahead() <= NEAR } else { st.video_done && st.frames.is_empty() };
        if st.duration == 0 && over {
            (st.clock, st.clock_at, st.playing) = (now, None, false);
            st.status = MediaStatus::EndOfMedia;
            self.running = false;
            drop(st);
            self.wake = true;
            return Some(None);
        }
        let dry_audio = st.has_audio && !st.audio_done && st.ahead() <= NEAR;
        let dry_video = !st.has_audio && !st.video_done && st.frames.is_empty() && now > self.last_pts + 120_000;
        if dry_audio || dry_video {
            self.running = false;
            (st.clock, st.clock_at) = (now, None);
            st.status = MediaStatus::Stalled;
            st.stats.stalls += 1;
            st.refill = true;
            self.started = false;
            drop(st);
            shared.work.notify_all();
            self.wake = true;
            return Some(None);
        }

        let mut any = false;
        while st.frames.front().is_some_and(|f| f.pts <= now) {
            let Some(f) = st.frames.pop_front() else { break };
            self.last_pts = f.pts;
            show(&mut st, f);
            any = true;
        }
        let keep = st.pcm.index(now - 250_000).min(self.stretch.needs_from(st.pcm.rate));
        let keep = if self.out.is_some() { keep } else { st.pcm.index(now - 250_000) };
        st.pcm.forget(keep);
        let speed = st.speed;
        let next = st.frames.front().map(|f| ((f.pts - now) as f64 / speed) as i64);
        let hungry = any || (st.has_audio && !st.audio_done && st.ahead() < AUDIO_AHEAD);
        drop(st);
        if hungry {
            shared.work.notify_all();
        }
        if any {
            self.wake = true;
        }
        Some(Some(next.unwrap_or(20_000).min(if self.out.is_some() { 100_000 } else { 50_000 })))
    }

    fn ready(&self, st: &State, sound: i64) -> bool {
        let audio = !st.has_audio || st.audio_done || st.ahead() >= sound;
        let video = !st.has_video || st.video_done || !st.first && !st.frames.is_empty();
        st.seek.is_none() && !st.refill && audio && video
    }

    fn feed(&mut self, st: &mut State) -> os::Result<()> {
        let Some(o) = &mut self.out else { return Ok(()) };
        let room = o.room()?;
        if self.running && o.ran_dry(room) && st.ahead() > 0 {
            st.stats.underruns += 1;
        }
        self.buf.clear();
        self.fresh.clear();
        self.stretch.pull(&st.pcm, room, st.speed, st.audio_done, &mut self.buf, &mut self.fresh);
        let mut at = o.written;
        for p in self.fresh.drain(..) {
            self.pieces.push_back((at, p));
            at += p.frames as u64;
        }
        o.write(&self.buf, st.volume)
    }

    fn time(&mut self, st: &mut State) -> i64 {
        let heard = self.out.as_ref().and_then(|o| o.played().ok());
        let mut now = st.now();
        if let Some(played) = heard {
            while self.pieces.len() > 1 && self.pieces[1].0 as f64 <= played {
                self.pieces.pop_front();
            }
            if let Some((start, p)) = self.pieces.front() {
                let k = ((played - *start as f64) / p.frames as f64).clamp(0.0, 1.0);
                now = st.pcm.time(p.from + (p.to - p.from) * k);
            }
        }
        let now = now.max(st.clock);
        (st.clock, st.clock_at) = (now, Some(Instant::now()));
        now
    }
}

fn show(st: &mut State, f: Arc<Frame>) {
    if let Some(to) = &st.on_sei {
        let (_, at) = st.split(f.pts);
        for note in &f.notes {
            let _ = to.try_send((at / 1000, note.clone()));
        }
    }
    if st.due.len() >= 2 {
        st.due.pop_front();
        if st.last_taken.is_some_and(|t| t.elapsed().as_millis() < 500) {
            st.stats.dropped += 1;
        }
    }
    st.size = f.size();
    st.has_frame = true;
    st.due.push_back(f);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fallar_al_saltar() {
        let (tx, _) = crossbeam_channel::unbounded();
        let nothing: Wake = Arc::new(|| {});
        let media = Media::with_fetch(
            tx,
            nothing.clone(),
            Arc::new(|_, _, _| Box::pin(async { Err::<lk_net::Download, _>("sin red".into()) })),
            None,
        );
        let st = State { opened: true, playing: true, duration: 6_000_000, seekable: true, ..Default::default() };
        let shared = Arc::new(Shared {
            st: Mutex::new(st),
            work: Condvar::new(),
            interrupt: AtomicBool::new(false),
            source: Mutex::new(None),
            sei: AtomicBool::new(false),
            tick: Arc::new(Tick::new()),
            wake: nothing,
        });
        let input = Input::Url("https://prueba/v.mp4".into());
        let mut worker = Worker::new(shared.clone(), media.0.clone(), input.clone(), 0);
        let player = Player { _alive: Alive::new(), shared: shared.clone(), view: RefCell::default(), input };
        player.seek(3000);
        worker.fail(ReadError::Timeout.into());
        assert!(matches!(worker.wait(), Todo::Open));
        let to = shared.st.lock().seek;
        assert_eq!((to, player.error()), (Some(3_000_000), None));
        shared.st.lock().opened = true;
        worker.fail(ReadError::Timeout.into());
        assert_eq!(player.error().map(|e| e.kind), Some(ErrorKind::Network));
    }
}
