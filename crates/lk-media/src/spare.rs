use crate::hevc::Hardware;
use crate::mf::H264;
use parking_lot::Mutex;
use std::time::{Duration, Instant};

const KEEP: usize = 2;
const IDLE: Duration = Duration::from_secs(10);

struct Spare {
    hevc: Vec<Hardware>,
    h264: Vec<H264>,
    players: usize,
    last: Option<Instant>,
    waiting: bool,
}

static SPARE: Mutex<Spare> = Mutex::new(Spare { hevc: Vec::new(), h264: Vec::new(), players: 0, last: None, waiting: false });

impl Spare {
    fn rest(&mut self) {
        self.last = Some(Instant::now());
        if self.players == 0 && !self.waiting {
            let made = std::thread::Builder::new().name("limpieza".into()).stack_size(256 << 10).spawn(clean);
            self.waiting = made.is_ok();
        }
    }
}

fn clean() {
    crate::mf::init_thread();
    loop {
        let left = {
            let mut s = SPARE.lock();
            let left = IDLE.saturating_sub(s.last.map_or(IDLE, |t| t.elapsed()));
            if s.players > 0 || left.is_zero() {
                s.waiting = false;
                if s.players > 0 {
                    return;
                }
                let old = (std::mem::take(&mut s.hevc), std::mem::take(&mut s.h264));
                drop(s);
                drop_and_trim((!old.0.is_empty() || !old.1.is_empty()).then_some(old));
                return;
            }
            left
        };
        std::thread::sleep(left);
    }
}

pub(crate) struct Alive(());
impl Alive {
    pub fn new() -> Self {
        SPARE.lock().players += 1;
        Alive(())
    }
}

impl Drop for Alive {
    fn drop(&mut self) {
        let mut s = SPARE.lock();
        s.players -= 1;
        s.rest();
    }
}

fn drop_and_trim<T>(old: Option<T>) {
    if old.is_some() {
        drop(old);
        if let Some(gpu) = crate::gpu::Gpu::get() {
            gpu.trim();
        }
    }
}

fn keep<T>(item: T, list: impl FnOnce(&mut Spare) -> &mut Vec<T>) {
    let extra = {
        let mut s = SPARE.lock();
        s.rest();
        let list = list(&mut s);
        list.push(item);
        (list.len() > KEEP).then(|| list.remove(0))
    };
    drop_and_trim(extra);
}

pub(crate) fn keep_hevc(h: Hardware) {
    keep(h, |s| &mut s.hevc);
}

pub(crate) fn keep_h264(d: H264) {
    keep(d, |s| &mut s.h264);
}

pub(crate) fn take_hevc(fits: impl Fn(&Hardware) -> bool) -> Option<Hardware> {
    let mut s = SPARE.lock();
    let i = s.hevc.iter().position(fits)?;
    Some(s.hevc.remove(i))
}

pub(crate) fn take_h264(fits: impl Fn(&H264) -> u8) -> Option<H264> {
    let mut s = SPARE.lock();
    let i = (0..s.h264.len()).filter(|i| fits(&s.h264[*i]) > 0).max_by_key(|i| fits(&s.h264[*i]))?;
    Some(s.h264.remove(i))
}
