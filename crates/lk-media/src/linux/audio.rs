use super::{Library, Result, Tick, functions};
use parking_lot::Mutex;
use std::ffi::{CStr, CString, c_char, c_int, c_void};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, OnceLock};

const BUFFER_MS: u32 = 60;
const FRAME: usize = 8;

pub(crate) struct Output {
    way: Way,
    pub rate: u32,
    size: usize,
    pub written: u64,
    pub started: bool,
    gain: f32,
}

enum Way {
    Pulse(Stream),
    Alsa(Alsa),
}

impl Output {
    pub fn open(rate: u32, tick: &Arc<Tick>) -> Result<Self> {
        let want = std::env::var("LK_DEV_AUDIO").unwrap_or_default();
        if want == "nada" {
            return Err("sin sonido, por LK_DEV_AUDIO".into());
        }
        let size = (rate * BUFFER_MS / 1000) as usize;
        let way = match if want == "alsa" { Err("se pidió ALSA".into()) } else { Stream::open(rate, size, tick) } {
            Ok(s) => Way::Pulse(s),
            Err(e) => Way::Alsa(Alsa::open(rate).map_err(|a| format!("PulseAudio: {e}; ALSA: {a}"))?),
        };
        Ok(Self { way, rate, size, written: 0, started: false, gain: 0.0 })
    }

    pub fn patience(&self) -> i64 {
        if matches!(self.way, Way::Alsa(_)) { 10_000 } else { 1_000_000 }
    }

    pub fn moved(&mut self) -> bool {
        matches!(&self.way, Way::Pulse(s) if !s.alive())
    }

    pub fn ran_dry(&self, room: usize) -> bool {
        match &self.way {
            Way::Pulse(s) => s.listener().dry.swap(false, Ordering::Relaxed),
            Way::Alsa(_) => room >= self.size,
        }
    }

    pub fn room(&self) -> Result<usize> {
        match &self.way {
            Way::Pulse(s) => s.room(),
            Way::Alsa(a) => a.room().map(|n| n.min(self.size)),
        }
    }

    pub fn write(&mut self, data: &[[f32; 2]], volume: f32) -> Result<()> {
        if data.is_empty() {
            return Ok(());
        }
        let step = (volume - self.gain) / data.len() as f32;
        let mut loud = data.to_vec();
        for (i, s) in loud.iter_mut().enumerate() {
            let g = self.gain + step * (i + 1) as f32;
            *s = [s[0] * g, s[1] * g];
        }
        self.gain = volume;
        match &self.way {
            Way::Pulse(s) => s.write(&loud)?,
            Way::Alsa(a) => a.write(&loud)?,
        }
        self.written += data.len() as u64;
        Ok(())
    }

    pub fn played(&self) -> Result<f64> {
        let at = match &self.way {
            Way::Pulse(s) => s.played(self.rate)?,
            Way::Alsa(a) => self.written as f64 - a.delay()?,
        };
        Ok(at.clamp(0.0, self.written as f64))
    }

    pub fn start(&mut self) -> Result<()> {
        if !self.started {
            match &mut self.way {
                Way::Pulse(s) => s.cork(false),
                Way::Alsa(a) => a.start()?,
            }
            self.started = true;
        }
        Ok(())
    }

    pub fn stop(&mut self) {
        if self.started {
            match &mut self.way {
                Way::Pulse(s) => s.cork(true),
                Way::Alsa(a) => a.stop(),
            }
            self.started = false;
        }
    }

    pub fn reset(&mut self) -> Result<()> {
        self.stop();
        match &mut self.way {
            Way::Pulse(s) => s.flush()?,
            Way::Alsa(a) => a.clear()?,
        }
        self.written = 0;
        self.gain = 0.0;
        Ok(())
    }
}

type Ptr = *mut c_void;
type Notify = unsafe extern "C" fn(Ptr, Ptr);
type Request = unsafe extern "C" fn(Ptr, usize, Ptr);
type Success = unsafe extern "C" fn(Ptr, c_int, Ptr);

#[repr(C)]
struct Spec {
    format: c_int,
    rate: u32,
    channels: u8,
}

#[repr(C)]
struct Attr {
    max: u32,
    target: u32,
    before: u32,
    least: u32,
    fragment: u32,
}

#[repr(C)]
struct Timing {
    when: libc::timeval,
    synchronized: c_int,
    sink: u64,
    source: u64,
    transport: u64,
    playing: c_int,
    write_corrupt: c_int,
    write: i64,
}

functions! {
    struct Pulse {
        pa_threaded_mainloop_new: fn() -> Ptr,
        pa_threaded_mainloop_free: fn(Ptr),
        pa_threaded_mainloop_start: fn(Ptr) -> c_int,
        pa_threaded_mainloop_stop: fn(Ptr),
        pa_threaded_mainloop_lock: fn(Ptr),
        pa_threaded_mainloop_unlock: fn(Ptr),
        pa_threaded_mainloop_wait: fn(Ptr),
        pa_threaded_mainloop_signal: fn(Ptr, c_int),
        pa_threaded_mainloop_get_api: fn(Ptr) -> Ptr,
        pa_context_new: fn(Ptr, *const c_char) -> Ptr,
        pa_context_connect: fn(Ptr, *const c_char, c_int, *const c_void) -> c_int,
        pa_context_disconnect: fn(Ptr),
        pa_context_unref: fn(Ptr),
        pa_context_get_state: fn(Ptr) -> c_int,
        pa_context_errno: fn(Ptr) -> c_int,
        pa_context_set_state_callback: fn(Ptr, Option<Notify>, Ptr),
        pa_strerror: fn(c_int) -> *const c_char,
        pa_stream_new: fn(Ptr, *const c_char, *const Spec, *const c_void) -> Ptr,
        pa_stream_unref: fn(Ptr),
        pa_stream_connect_playback: fn(Ptr, *const c_char, *const Attr, c_int, *const c_void, Ptr) -> c_int,
        pa_stream_disconnect: fn(Ptr) -> c_int,
        pa_stream_get_state: fn(Ptr) -> c_int,
        pa_stream_set_state_callback: fn(Ptr, Option<Notify>, Ptr),
        pa_stream_set_write_callback: fn(Ptr, Option<Request>, Ptr),
        pa_stream_set_underflow_callback: fn(Ptr, Option<Notify>, Ptr),
        pa_stream_writable_size: fn(Ptr) -> usize,
        pa_stream_write: fn(Ptr, *const c_void, usize, *const c_void, i64, c_int) -> c_int,
        pa_stream_cork: fn(Ptr, c_int, Option<Success>, Ptr) -> Ptr,
        pa_stream_flush: fn(Ptr, Option<Success>, Ptr) -> Ptr,
        pa_stream_update_timing_info: fn(Ptr, Option<Success>, Ptr) -> Ptr,
        pa_stream_get_timing_info: fn(Ptr) -> *const Timing,
        pa_stream_get_time: fn(Ptr, *mut u64) -> c_int,
        pa_operation_get_state: fn(Ptr) -> c_int,
        pa_operation_unref: fn(Ptr),
    }
}

const CONTEXT_READY: c_int = 4;
const STREAM_READY: c_int = 2;

struct Server {
    pa: &'static Pulse,
    main: Ptr,
    context: Ptr,
}

unsafe impl Send for Server {}
unsafe impl Sync for Server {}

unsafe extern "C" fn awake(_: Ptr, main: Ptr) {
    if let Some(pa) = pulse() {
        unsafe { (pa.pa_threaded_mainloop_signal)(main, 0) };
    }
}

unsafe extern "C" fn done(_: Ptr, _: c_int, main: Ptr) {
    unsafe { awake(main, main) };
}

struct Listener {
    tick: Arc<Tick>,
    dry: AtomicBool,
}

unsafe extern "C" fn hungry(_: Ptr, _: usize, to: Ptr) {
    unsafe { (*to.cast::<Listener>()).tick.set() };
}

unsafe extern "C" fn ran_dry(_: Ptr, to: Ptr) {
    unsafe { (*to.cast::<Listener>()).dry.store(true, Ordering::Relaxed) };
}

fn pulse() -> Option<&'static Pulse> {
    static PULSE: OnceLock<Option<Pulse>> = OnceLock::new();
    PULSE.get_or_init(|| Pulse::load(Library::open(c"libpulse.so.0")?)).as_ref()
}

struct Locked<'a>(&'a Server);
impl Drop for Locked<'_> {
    fn drop(&mut self) {
        unsafe { (self.0.pa.pa_threaded_mainloop_unlock)(self.0.main) };
    }
}

impl Server {
    fn get() -> Result<Arc<Server>> {
        static CURRENT: Mutex<Option<Arc<Server>>> = Mutex::new(None);
        let mut current = CURRENT.lock();
        if let Some(s) = current.as_ref().filter(|s| s.state() == CONTEXT_READY) {
            return Ok(s.clone());
        }
        *current = None;
        let made = Arc::new(Self::connect()?);
        *current = Some(made.clone());
        Ok(made)
    }

    fn connect() -> Result<Server> {
        let pa = pulse().ok_or("falta libpulse.so.0")?;
        unsafe {
            let main = (pa.pa_threaded_mainloop_new)();
            if main.is_null() {
                return Err("no se pudo empezar".into());
            }
            let context = (pa.pa_context_new)((pa.pa_threaded_mainloop_get_api)(main), c"LinkTok".as_ptr());
            let me = Server { pa, main, context };
            if context.is_null() {
                return Err("no se pudo empezar".into());
            }
            (pa.pa_context_set_state_callback)(context, Some(awake), main);
            if (pa.pa_context_connect)(context, std::ptr::null(), 0, std::ptr::null()) < 0 || (pa.pa_threaded_mainloop_start)(main) < 0 {
                return Err(me.why());
            }
            let failed = {
                let _lock = me.lock();
                while (pa.pa_context_get_state)(context) < CONTEXT_READY {
                    (pa.pa_threaded_mainloop_wait)(main);
                }
                (pa.pa_context_get_state)(context) != CONTEXT_READY
            };
            if failed { Err(me.why()) } else { Ok(me) }
        }
    }

    fn why(&self) -> String {
        unsafe { CStr::from_ptr((self.pa.pa_strerror)((self.pa.pa_context_errno)(self.context))) }.to_string_lossy().into_owned()
    }

    fn lock(&self) -> Locked<'_> {
        unsafe { (self.pa.pa_threaded_mainloop_lock)(self.main) };
        Locked(self)
    }

    fn state(&self) -> c_int {
        let _lock = self.lock();
        unsafe { (self.pa.pa_context_get_state)(self.context) }
    }

    fn finish(&self, op: Ptr) {
        if op.is_null() {
            return;
        }
        unsafe {
            while (self.pa.pa_operation_get_state)(op) == 0 && (self.pa.pa_context_get_state)(self.context) == CONTEXT_READY {
                (self.pa.pa_threaded_mainloop_wait)(self.main);
            }
            (self.pa.pa_operation_unref)(op);
        }
    }
}

impl Drop for Server {
    fn drop(&mut self) {
        unsafe {
            if !self.context.is_null() {
                let _lock = self.lock();
                (self.pa.pa_context_set_state_callback)(self.context, None, std::ptr::null_mut());
                (self.pa.pa_context_disconnect)(self.context);
                (self.pa.pa_context_unref)(self.context);
            }
            (self.pa.pa_threaded_mainloop_stop)(self.main);
            (self.pa.pa_threaded_mainloop_free)(self.main);
        }
    }
}

struct Stream {
    server: Arc<Server>,
    stream: Ptr,
    listener: *mut Listener,
    base: i64,
}

unsafe impl Send for Stream {}

impl Stream {
    fn open(rate: u32, size: usize, tick: &Arc<Tick>) -> Result<Self> {
        let server = Server::get()?;
        let pa = server.pa;
        let spec = Spec { format: 5, rate, channels: 2 };
        let me = unsafe {
            let lock = server.lock();
            let stream = (pa.pa_stream_new)(server.context, c"Video".as_ptr(), &spec, std::ptr::null());
            if stream.is_null() {
                return Err(server.why());
            }
            drop(lock);
            Stream {
                server,
                stream,
                listener: Box::into_raw(Box::new(Listener { tick: tick.clone(), dry: AtomicBool::new(false) })),
                base: 0,
            }
        };
        unsafe {
            let _lock = me.server.lock();
            (pa.pa_stream_set_state_callback)(me.stream, Some(awake), me.server.main);
            (pa.pa_stream_set_write_callback)(me.stream, Some(hungry), me.listener.cast());
            (pa.pa_stream_set_underflow_callback)(me.stream, Some(ran_dry), me.listener.cast());
            let target = (size * FRAME) as u32;
            let attr = Attr { max: u32::MAX, target, before: 0, least: target / 4, fragment: u32::MAX };
            const FLAGS: c_int = 0x1 | 0x2 | 0x8 | 0x2000;
            let device = std::env::var("LK_DEV_AUDIO").ok().and_then(|d| CString::new(d).ok());
            let device = device.as_ref().map_or(std::ptr::null(), |d| d.as_ptr());
            if (pa.pa_stream_connect_playback)(me.stream, device, &attr, FLAGS, std::ptr::null(), std::ptr::null_mut()) < 0 {
                return Err(me.server.why());
            }
            while (pa.pa_stream_get_state)(me.stream) < STREAM_READY {
                (pa.pa_threaded_mainloop_wait)(me.server.main);
            }
            if (pa.pa_stream_get_state)(me.stream) != STREAM_READY {
                return Err(me.server.why());
            }
        }
        Ok(me)
    }

    fn listener(&self) -> &Listener {
        unsafe { &*self.listener }
    }

    fn alive(&self) -> bool {
        let _lock = self.server.lock();
        unsafe { (self.server.pa.pa_stream_get_state)(self.stream) == STREAM_READY }
    }

    fn room(&self) -> Result<usize> {
        let _lock = self.server.lock();
        match unsafe { (self.server.pa.pa_stream_writable_size)(self.stream) } {
            usize::MAX => Err(self.server.why()),
            n => Ok(n / FRAME),
        }
    }

    fn write(&self, data: &[[f32; 2]]) -> Result<()> {
        let _lock = self.server.lock();
        let e = unsafe { (self.server.pa.pa_stream_write)(self.stream, data.as_ptr().cast(), size_of_val(data), std::ptr::null(), 0, 0) };
        if e < 0 { Err(self.server.why()) } else { Ok(()) }
    }

    fn played(&self, rate: u32) -> Result<f64> {
        let _lock = self.server.lock();
        let mut us = 0;
        if unsafe { (self.server.pa.pa_stream_get_time)(self.stream, &mut us) } < 0 {
            return if unsafe { (self.server.pa.pa_stream_get_state)(self.stream) } == STREAM_READY {
                Ok(0.0)
            } else {
                Err(self.server.why())
            };
        }
        Ok(us as f64 * rate as f64 / 1e6 - self.base as f64 / FRAME as f64)
    }

    fn cork(&self, on: bool) {
        let _lock = self.server.lock();
        unsafe {
            let op = (self.server.pa.pa_stream_cork)(self.stream, on as c_int, None, std::ptr::null_mut());
            if !op.is_null() {
                (self.server.pa.pa_operation_unref)(op);
            }
        }
    }

    fn flush(&mut self) -> Result<()> {
        let (pa, main) = (self.server.pa, self.server.main);
        let _lock = self.server.lock();
        unsafe {
            self.server.finish((pa.pa_stream_flush)(self.stream, Some(done), main));
            self.server.finish((pa.pa_stream_update_timing_info)(self.stream, Some(done), main));
            let info = (pa.pa_stream_get_timing_info)(self.stream);
            if info.is_null() {
                return Err(self.server.why());
            }
            self.base = (*info).write;
        }
        Ok(())
    }
}

impl Drop for Stream {
    fn drop(&mut self) {
        let pa = self.server.pa;
        unsafe {
            {
                let _lock = self.server.lock();
                (pa.pa_stream_set_state_callback)(self.stream, None, std::ptr::null_mut());
                (pa.pa_stream_set_write_callback)(self.stream, None, std::ptr::null_mut());
                (pa.pa_stream_set_underflow_callback)(self.stream, None, std::ptr::null_mut());
                (pa.pa_stream_disconnect)(self.stream);
                (pa.pa_stream_unref)(self.stream);
            }
            drop(Box::from_raw(self.listener));
        }
    }
}

functions! {
    struct Sound {
        snd_pcm_open: fn(*mut Ptr, *const c_char, c_int, c_int) -> c_int,
        snd_pcm_close: fn(Ptr) -> c_int,
        snd_pcm_set_params: fn(Ptr, c_int, c_int, u32, u32, c_int, u32) -> c_int,
        snd_pcm_avail_update: fn(Ptr) -> i64,
        snd_pcm_writei: fn(Ptr, *const c_void, u64) -> i64,
        snd_pcm_delay: fn(Ptr, *mut i64) -> c_int,
        snd_pcm_start: fn(Ptr) -> c_int,
        snd_pcm_pause: fn(Ptr, c_int) -> c_int,
        snd_pcm_drop: fn(Ptr) -> c_int,
        snd_pcm_prepare: fn(Ptr) -> c_int,
        snd_strerror: fn(c_int) -> *const c_char,
        snd_lib_error_set_handler: fn(*const c_void) -> c_int,
    }
}

struct Alsa {
    snd: &'static Sound,
    pcm: Ptr,
    paused: bool,
}

unsafe impl Send for Alsa {}

unsafe extern "C" fn quiet(_: *const c_char) {}

impl Alsa {
    fn open(rate: u32) -> Result<Self> {
        static SOUND: OnceLock<Option<Sound>> = OnceLock::new();
        let snd = SOUND.get_or_init(|| Sound::load(Library::open(c"libasound.so.2")?)).as_ref().ok_or("falta libasound.so.2")?;
        unsafe {
            (snd.snd_lib_error_set_handler)(quiet as *const c_void);
            let mut pcm = std::ptr::null_mut();
            const NONBLOCK: c_int = 1;
            let e = (snd.snd_pcm_open)(&mut pcm, c"default".as_ptr(), 0, NONBLOCK);
            let me = Alsa { snd, pcm, paused: false };
            me.check(e as i64)?;
            me.check((snd.snd_pcm_set_params)(pcm, 14, 3, 2, rate, 1, BUFFER_MS * 1000) as i64)?;
            Ok(me)
        }
    }

    fn check(&self, e: i64) -> Result<i64> {
        if e >= 0 {
            return Ok(e);
        }
        Err(unsafe { CStr::from_ptr((self.snd.snd_strerror)(e as c_int)) }.to_string_lossy().into_owned())
    }

    fn room(&self) -> Result<usize> {
        self.check(unsafe { (self.snd.snd_pcm_avail_update)(self.pcm) }).map(|n| n as usize)
    }

    fn write(&self, data: &[[f32; 2]]) -> Result<()> {
        let n = self.check(unsafe { (self.snd.snd_pcm_writei)(self.pcm, data.as_ptr().cast(), data.len() as u64) })?;
        if n < data.len() as i64 { Err("no cupo".into()) } else { Ok(()) }
    }

    fn delay(&self) -> Result<f64> {
        let mut n = 0;
        self.check(unsafe { (self.snd.snd_pcm_delay)(self.pcm, &mut n) } as i64)?;
        Ok(n.max(0) as f64)
    }

    fn start(&mut self) -> Result<()> {
        let e = unsafe { if self.paused { (self.snd.snd_pcm_pause)(self.pcm, 0) } else { (self.snd.snd_pcm_start)(self.pcm) } };
        self.paused = false;
        if e == -libc::EBADFD { Ok(()) } else { self.check(e as i64).map(|_| ()) }
    }

    fn stop(&mut self) {
        self.paused = unsafe { (self.snd.snd_pcm_pause)(self.pcm, 1) } >= 0;
        if !self.paused {
            let _ = self.clear();
        }
    }

    fn clear(&mut self) -> Result<()> {
        self.paused = false;
        unsafe {
            (self.snd.snd_pcm_drop)(self.pcm);
            self.check((self.snd.snd_pcm_prepare)(self.pcm) as i64).map(|_| ())
        }
    }
}

impl Drop for Alsa {
    fn drop(&mut self) {
        if !self.pcm.is_null() {
            unsafe { (self.snd.snd_pcm_close)(self.pcm) };
        }
    }
}
