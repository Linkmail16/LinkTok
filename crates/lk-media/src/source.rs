use crate::media::MediaInner;
use crate::meter::Meter;
use crate::mp4fix::{self, Head};
use crate::os;
use bytes::Bytes;
use parking_lot::{Condvar, Mutex};
use std::collections::VecDeque;
use std::fs::File;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

pub(crate) const FILE_MAX: u64 = 120 * 1024 * 1024;
const NETWORK_TIMEOUT: Duration = Duration::from_secs(10);
const WINDOW_AHEAD: u64 = 3 * 1024 * 1024;
const WINDOW_BEHIND: u64 = 1024 * 1024;
const BLOCK: usize = 64 * 1024;

#[derive(Clone, Debug, PartialEq)]
pub enum ReadError {
    Stopped,
    Http(u16),
    Net(String),
    Timeout,
    File(String),
}

pub(crate) enum Source {
    #[cfg(test)]
    Memory(Vec<u8>),
    File {
        file: File,
        len: u64,
    },
    Net(Net),
}

impl Source {
    pub fn open_file(path: &Path) -> Result<Self, ReadError> {
        let bad = |e: std::io::Error| ReadError::File(e.to_string());
        let file = File::open(path).map_err(bad)?;
        let len = file.metadata().map_err(bad)?.len();
        Ok(Source::File { file, len })
    }

    pub fn read_at(&self, at: u64, buf: &mut [u8], stop: &AtomicBool) -> Result<usize, ReadError> {
        match self {
            #[cfg(test)]
            Source::Memory(d) => {
                let from = d.get(at.min(d.len() as u64) as usize..).unwrap_or(&[]);
                let n = from.len().min(buf.len());
                buf[..n].copy_from_slice(&from[..n]);
                Ok(n)
            }
            Source::File { file, .. } => os::read_at(file, buf, at).map_err(|e| ReadError::File(e.to_string())),
            Source::Net(net) => net.read_at(at, buf, stop),
        }
    }

    pub fn read_exact(&self, at: u64, len: usize, stop: &AtomicBool) -> Result<Option<Vec<u8>>, ReadError> {
        if self.len().is_some_and(|n| at.checked_add(len as u64).is_none_or(|end| end > n)) {
            return Ok(None);
        }
        let mut out = vec![0; len];
        let mut done = 0;
        while done < len {
            match self.read_at(at + done as u64, &mut out[done..], stop)? {
                0 => return Ok(None),
                n => done += n,
            }
        }
        Ok(Some(out))
    }

    pub fn wait(&self, at: u64, len: u64, stop: &AtomicBool) -> Result<(), ReadError> {
        let Source::Net(net) = self else { return Ok(()) };
        let (mut at, end) = (at, at + len);
        while at < end {
            let ready = {
                let m = net.shared.m.lock();
                if m.disk.is_none() {
                    return Ok(());
                }
                m.covered(at)
            };
            at += ready;
            if ready == 0 && net.read_at(at, &mut [0], stop)? == 0 {
                break;
            }
        }
        Ok(())
    }

    pub fn len(&self) -> Option<u64> {
        match self {
            #[cfg(test)]
            Source::Memory(d) => Some(d.len() as u64),
            Source::File { len, .. } => Some(*len),
            Source::Net(net) => net.shared.m.lock().total,
        }
    }

    pub fn wake(&self) {
        if let Source::Net(net) = self {
            let _guard = net.shared.m.lock();
            net.shared.cv.notify_all();
        }
    }
}

#[derive(Clone)]
pub(crate) struct Net {
    shared: Arc<Shared>,
    _task: Arc<Task>,
}

struct Task {
    shared: Arc<Shared>,
    abort: tokio::task::AbortHandle,
}

impl Drop for Task {
    fn drop(&mut self) {
        self.abort.abort();
        if let Some(disk) = self.shared.m.lock().disk.take() {
            disk.close();
        }
    }
}

struct Shared {
    m: Mutex<State>,
    cv: Condvar,
    poke: tokio::sync::Notify,
}

struct Disk {
    file: File,
    path: PathBuf,
    have: Vec<(u64, u64)>,
    kept: bool,
}

impl Disk {
    fn close(self) {
        drop(self.file);
        if !self.kept {
            let _ = std::fs::remove_file(&self.path);
        }
    }
}

#[derive(Default)]
struct State {
    total: Option<u64>,
    kind: String,
    disk: Option<Disk>,
    window: VecDeque<Vec<u8>>,
    start: u64,
    window_len: u64,
    pos: u64,
    head: Vec<u8>,
    head_done: bool,
    waiting: Vec<u64>,
    last_read: u64,
    error: Option<ReadError>,
    ended: bool,
    live: bool,
}

impl State {
    fn next_gap(&self, from: u64) -> Option<(u64, Option<u64>)> {
        let (disk, total) = (self.disk.as_ref()?, self.total?);
        for start in [from, 0] {
            let mut at = start;
            for &(a, b) in &disk.have {
                if at < a {
                    return Some((at, Some(a)));
                }
                at = at.max(b);
            }
            if at < total {
                return Some((at, None));
            }
        }
        None
    }

    fn covered(&self, at: u64) -> u64 {
        self.disk.as_ref().and_then(|d| d.have.iter().find(|(a, b)| *a <= at && at < *b)).map_or(0, |(_, b)| b - at)
    }
}

fn add_range(have: &mut Vec<(u64, u64)>, a: u64, b: u64) {
    let i = have.partition_point(|r| r.1 < a);
    let (mut a, mut b) = (a, b);
    while i < have.len() && have[i].0 <= b {
        let r = have.remove(i);
        a = a.min(r.0);
        b = b.max(r.1);
    }
    have.insert(i, (a, b));
}

impl Net {
    pub fn open(media: &Arc<MediaInner>, url: &str, live: bool) -> Net {
        let shared =
            Arc::new(Shared { m: Mutex::new(State { live, ..Default::default() }), cv: Condvar::new(), poke: tokio::sync::Notify::new() });
        let fetch = Fetcher { media: media.clone(), url: url.to_owned(), shared: shared.clone(), metered: false };
        let abort = media.rt().spawn(fetch.run()).abort_handle();
        Net { _task: Arc::new(Task { shared: shared.clone(), abort }), shared }
    }

    pub fn downgrade(&self) -> WeakNet {
        WeakNet(Arc::downgrade(&self.shared), Arc::downgrade(&self._task))
    }

    pub fn healthy(&self) -> bool {
        self.shared.m.lock().error.is_none()
    }

    fn read_at(&self, at: u64, buf: &mut [u8], stop: &AtomicBool) -> Result<usize, ReadError> {
        let mut m = self.shared.m.lock();
        let since = Instant::now();
        let (mut mark, mut moved) = (m.pos, since);
        let mut asked = false;
        let result = loop {
            if stop.load(Ordering::Relaxed) {
                break Err(ReadError::Stopped);
            }
            if m.total.is_some_and(|t| at >= t) {
                break Ok(0);
            }
            let ready = m.covered(at);
            if ready > 0
                && let Some(disk) = &m.disk
            {
                let n = (buf.len() as u64).min(ready) as usize;
                match os::read_at(&disk.file, &mut buf[..n], at) {
                    Ok(n) if n > 0 => break Ok(n),
                    Ok(_) => break Err(ReadError::File("el archivo se cortó".into())),
                    Err(e) => break Err(ReadError::File(e.to_string())),
                }
            }
            if m.disk.is_none() && at >= m.start && at < m.start + m.window_len {
                let mut skip = at - m.start;
                let mut n = 0;
                for part in &m.window {
                    if skip >= part.len() as u64 {
                        skip -= part.len() as u64;
                        continue;
                    }
                    let from = &part[skip as usize..];
                    let k = from.len().min(buf.len() - n);
                    buf[n..n + k].copy_from_slice(&from[..k]);
                    n += k;
                    skip = 0;
                    if n == buf.len() {
                        break;
                    }
                }
                m.last_read = at + n as u64;
                self.shared.poke.notify_one();
                break Ok(n);
            }
            if let Some(e) = &m.error {
                break Err(e.clone());
            }
            if m.ended {
                break Ok(0);
            }
            if m.pos != mark {
                (mark, moved) = (m.pos, Instant::now());
            }
            if moved.elapsed() >= NETWORK_TIMEOUT {
                m.error = Some(ReadError::Timeout);
                break Err(ReadError::Timeout);
            }
            if !asked {
                asked = true;
                m.waiting.push(at);
                self.shared.poke.notify_one();
            }
            self.shared.cv.wait_for(&mut m, Duration::from_millis(200));
        };
        if asked && let Some(i) = m.waiting.iter().position(|w| *w == at) {
            m.waiting.swap_remove(i);
        }
        result
    }
}

pub(crate) struct WeakNet(std::sync::Weak<Shared>, std::sync::Weak<Task>);
impl WeakNet {
    pub fn upgrade(&self) -> Option<Net> {
        Some(Net { shared: self.0.upgrade()?, _task: self.1.upgrade()? })
    }
}

struct Fetcher {
    media: Arc<MediaInner>,
    url: String,
    shared: Arc<Shared>,
    metered: bool,
}

impl Drop for Fetcher {
    fn drop(&mut self) {
        if self.metered {
            self.meter(|m, now| m.stop(now));
        }
    }
}

enum Next {
    Jump(u64),
    Broken(ReadError),
    Finished,
}

impl Fetcher {
    fn meter(&self, f: impl FnOnce(&mut Meter, Instant)) {
        f(&mut self.media.meter.lock(), Instant::now());
    }

    fn fail(&self, error: ReadError) {
        self.shared.m.lock().error = Some(error);
        self.shared.cv.notify_all();
    }

    async fn run(mut self) {
        if let Some(code) = self.media.expired(&self.url) {
            return self.fail(ReadError::Http(code));
        }
        let (mut at, mut tries, mut mark) = (0u64, 0, u64::MAX);
        loop {
            match self.stretch(at).await {
                Next::Finished => return self.finish(),
                Next::Jump(to) => at = to,
                Next::Broken(error) => {
                    let (pos, live) = {
                        let m = self.shared.m.lock();
                        (m.pos, m.live)
                    };
                    if pos != mark {
                        (tries, mark) = (0, pos);
                    }
                    tries += 1;
                    if live || tries > 2 || matches!(error, ReadError::Http(_) | ReadError::File(_)) {
                        return self.fail(error);
                    }
                    tokio::time::sleep(Duration::from_millis(300)).await;
                    at = pos;
                }
            }
        }
    }

    fn finish(&self) {
        let (path, kind, total) = {
            let mut m = self.shared.m.lock();
            m.ended = true;
            self.shared.cv.notify_all();
            let complete = m.next_gap(0).is_none();
            let Some(disk) = m.disk.as_ref().filter(|_| complete) else { return };
            (disk.path.clone(), m.kind.clone(), m.total.unwrap_or(0))
        };
        if self.media.keep_file(&self.url, &path, &kind, total)
            && let Some(disk) = &mut self.shared.m.lock().disk
        {
            disk.kept = true;
        }
    }

    async fn stretch(&mut self, at: u64) -> Next {
        let until = {
            let mut m = self.shared.m.lock();
            m.pos = at;
            m.head.clear();
            if m.disk.is_none() {
                m.window.clear();
                (m.start, m.window_len, m.last_read) = (at, 0, at);
            }
            m.next_gap(at).filter(|(a, _)| *a == at).and_then(|(_, b)| b)
        };
        let live = self.shared.m.lock().live;
        let range = match until {
            Some(b) => Some(format!("bytes={at}-{}", b - 1)),
            None if at > 0 => Some(format!("bytes={at}-")),
            None => None,
        };
        let mut reply = match self.media.request(&self.url, range).await {
            Ok(r) => r,
            Err(e) => return Next::Broken(ReadError::Net(e)),
        };
        if reply.status >= 400 {
            return Next::Broken(ReadError::Http(reply.status));
        }
        let header =
            |name: &str| reply.headers.iter().find(|(k, _)| k.eq_ignore_ascii_case(name)).map_or("", |(_, v)| v.as_str()).to_owned();
        let mut skip = if reply.status == 206 { 0 } else { at };
        {
            let mut m = self.shared.m.lock();
            if m.total.is_none() && !live {
                let length = header("content-length").parse::<u64>().ok();
                m.total = header("content-range").rsplit('/').next().and_then(|t| t.parse().ok()).or(length.filter(|n| *n > 0));
                m.kind = header("content-type");
                if m.kind.is_empty() {
                    m.kind = "video/mp4".into();
                }
                if let Some(total) = m.total.filter(|t| *t <= FILE_MAX) {
                    m.disk = self.media.part_file().and_then(|path| {
                        let file = os::part_file(&path, total).ok()?;
                        Some(Disk { file, path, have: Vec::new(), kept: false })
                    });
                }
            }
        }
        let slow = self.media.slow_kbps;
        loop {
            loop {
                let jump = {
                    let m = self.shared.m.lock();
                    if m.error.is_some() {
                        return Next::Broken(ReadError::Timeout);
                    }
                    let full = m.disk.is_none() && m.start + m.window_len > m.last_read + WINDOW_AHEAD && m.waiting.is_empty();
                    self.jump(&m).map(Some).unwrap_or(if full { None } else { Some(u64::MAX) })
                };
                match jump {
                    Some(u64::MAX) => break,
                    Some(to) => return Next::Jump(to),
                    None => self.shared.poke.notified().await,
                }
            }
            let part = tokio::select! {
                part = reply.chunks.recv() => part,
                _ = self.shared.poke.notified() => continue,
            };
            let mut part = match part {
                Some(Ok(p)) => p,
                Some(Err(e)) => return Next::Broken(ReadError::Net(e)),
                None => match self.ended(until) {
                    Some(next) => return next,
                    None => loop {
                        self.shared.poke.notified().await;
                        let m = self.shared.m.lock();
                        if let Some(to) = m.waiting.iter().copied().find(|w| *w < m.start || *w >= m.start + m.window_len) {
                            return Next::Jump(to);
                        }
                    },
                },
            };
            if skip > 0 {
                let n = skip.min(part.len() as u64);
                skip -= n;
                part = part.slice(n as usize..);
                if part.is_empty() {
                    continue;
                }
            }
            if self.shared.m.lock().disk.is_some() {
                if !self.metered {
                    self.metered = true;
                    self.meter(|m, now| m.start(now));
                } else {
                    self.meter(|m, now| m.add(part.len(), now));
                }
            }
            if let Some(ms) = (part.len() as u64 * 8).checked_div(slow) {
                tokio::time::sleep(Duration::from_millis(ms)).await;
            }
            if let Some(next) = self.store(part, until) {
                return next;
            }
        }
    }

    fn ended(&self, until: Option<u64>) -> Option<Next> {
        let mut m = self.shared.m.lock();
        let Some(total) = m.total else {
            m.ended = true;
            self.shared.cv.notify_all();
            return Some(Next::Finished);
        };
        if m.pos < total && until.is_none_or(|b| m.pos < b) {
            return Some(Next::Broken(ReadError::Net("se cortó la conexión".into())));
        }
        m.disk.as_ref()?;
        Some(m.next_gap(m.pos).map_or(Next::Finished, |(a, _)| Next::Jump(a)))
    }

    fn jump(&self, m: &State) -> Option<u64> {
        let ahead = ((self.media.meter.lock().kbps * 1000.0 / 8.0 / 2.0) as u64).clamp(16 * 1024, 4 * 1024 * 1024);
        let from = if m.disk.is_some() { m.pos - m.head.len() as u64 } else { m.start };
        let near = |w: u64| w >= from && w <= m.pos + ahead;
        let far: Vec<u64> = m.waiting.iter().copied().filter(|w| m.covered(*w) == 0 && !near(*w)).collect();
        if m.live || m.total.is_none() || far.is_empty() || m.waiting.iter().any(|w| near(*w) && m.covered(*w) == 0) {
            return None;
        }
        Some(far[0])
    }

    fn store(&self, mut part: Bytes, until: Option<u64>) -> Option<Next> {
        let mut guard = self.shared.m.lock();
        let m = &mut *guard;
        let got = part.len() as u64;
        let Some(disk) = &mut m.disk else {
            m.pos += got;
            m.window_len += got;
            match m.window.back_mut().filter(|b| b.len() + part.len() <= BLOCK) {
                Some(block) => block.extend_from_slice(&part),
                None => {
                    let mut block = Vec::with_capacity(part.len().max(BLOCK));
                    block.extend_from_slice(&part);
                    m.window.push_back(block);
                }
            }
            let behind = if m.live { 0 } else { WINDOW_BEHIND };
            while let Some(first) = m.window.front().map(|p| p.len() as u64) {
                if m.start + first + behind > m.last_read || m.waiting.iter().any(|w| *w < m.start + first && *w >= m.start) {
                    break;
                }
                m.start += first;
                m.window_len -= first;
                m.window.pop_front();
            }
            self.shared.cv.notify_all();
            return None;
        };
        let mut at = m.pos;
        m.pos += got;
        if !m.head_done && at == m.head.len() as u64 {
            m.head.extend_from_slice(&part);
            let size = mp4fix::head_size(&m.head);
            let all = m.total.is_some_and(|t| m.head.len() as u64 >= t);
            if size == Head::Partial && !all && m.head.len() < 8 * 1024 * 1024 {
                return None;
            }
            m.head_done = true;
            let mut head = std::mem::take(&mut m.head);
            if let Head::Size(n) = size {
                mp4fix::fix(&mut head[..n]);
            }
            at = 0;
            part = head.into();
        }
        let mut done = 0;
        let failed = loop {
            if done == part.len() {
                break None;
            }
            match os::write_at(&disk.file, &part[done..], at + done as u64) {
                Ok(n) if n > 0 => done += n,
                Ok(_) => break Some("no se pudo escribir en el disco".to_owned()),
                Err(e) => break Some(e.to_string()),
            }
        };
        if let Some(e) = failed {
            log::warn!("video sin copia en el disco: {e}");
            if let Some(disk) = m.disk.take() {
                disk.close();
            }
            return Some(Next::Jump(m.waiting.first().copied().unwrap_or(at)));
        }
        add_range(&mut disk.have, at, at + part.len() as u64);
        self.shared.cv.notify_all();
        if until.is_some_and(|b| m.pos >= b) || m.total.is_some_and(|t| m.pos >= t) {
            return Some(m.next_gap(m.pos).map_or(Next::Finished, |(a, _)| Next::Jump(a)));
        }
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tramos() {
        let mut have = Vec::new();
        add_range(&mut have, 10, 20);
        add_range(&mut have, 30, 40);
        add_range(&mut have, 0, 5);
        assert_eq!(have, [(0, 5), (10, 20), (30, 40)]);
        add_range(&mut have, 5, 10);
        assert_eq!(have, [(0, 20), (30, 40)]);
        add_range(&mut have, 15, 45);
        assert_eq!(have, [(0, 45)]);
    }

    fn media(body: &'static [u8]) -> (Arc<MediaInner>, tokio::runtime::Runtime) {
        let rt = tokio::runtime::Builder::new_multi_thread().worker_threads(2).enable_all().build().unwrap();
        let fetch: crate::Fetch = Arc::new(move |_, headers, _| {
            Box::pin(async move {
                let range = headers.iter().find(|h| h.0 == "Range").map(|h| h.1.clone());
                let from: usize = range.as_ref().and_then(|r| r.trim_start_matches("bytes=").split('-').next()?.parse().ok()).unwrap_or(0);
                let (tx, chunks) = tokio::sync::mpsc::channel(1);
                tx.try_send(Ok(Bytes::from_static(&body[from..]))).unwrap();
                let headers = vec![("content-length".to_owned(), (body.len() - from).to_string())];
                Ok(lk_net::Download { status: if range.is_some() { 206 } else { 200 }, headers, chunks })
            })
        });
        unsafe { std::env::set_var("LK_DEV_NOSAVE", "1") };
        let (tx, _) = crossbeam_channel::unbounded();
        (crate::Media::with_fetch(tx, Arc::new(|| {}), fetch, Some(rt.handle().clone())).0, rt)
    }

    #[test]
    fn abrir_mientras_termina() {
        let (media, _rt) = media(b"0123456789abcdef");
        let (done, ended) = std::sync::mpsc::channel();
        std::thread::spawn(move || {
            for i in 0..3000 {
                let url = format!("https://prueba/{i}.mp4");
                std::thread::scope(|s| {
                    for _ in 0..3 {
                        s.spawn(|| (0..20).for_each(|_| drop(media.open_url(&url, false).unwrap())));
                    }
                });
            }
            done.send(()).unwrap();
        });
        ended.recv_timeout(Duration::from_secs(60)).expect("se quedó esperando");
    }

    #[test]
    fn disco_lleno() {
        const BODY: &[u8] = &[7; 300_000];
        let (media, _rt) = media(BODY);
        let path = media.part_file().unwrap();
        std::fs::write(&path, b"").unwrap();
        let disk = Disk { file: File::open(&path).unwrap(), path: path.clone(), have: Vec::new(), kept: false };
        let state = State { total: Some(BODY.len() as u64), disk: Some(disk), head_done: true, ..Default::default() };
        let shared = Arc::new(Shared { m: Mutex::new(state), cv: Condvar::new(), poke: tokio::sync::Notify::new() });
        let fetch = Fetcher { media: media.clone(), url: "https://prueba/v.mp4".into(), shared: shared.clone(), metered: false };
        let abort = media.rt().spawn(fetch.run()).abort_handle();
        let source = Source::Net(Net { _task: Arc::new(Task { shared: shared.clone(), abort }), shared });
        let stop = AtomicBool::new(false);
        assert_eq!(source.read_exact(0, BODY.len(), &stop).unwrap().as_deref(), Some(BODY));
        assert_eq!(source.read_exact(10, 1000, &stop).unwrap().as_deref(), Some(&BODY[..1000]));
        assert!(!path.exists());
    }

    #[test]
    fn tamanos_disparatados() {
        let source = Source::Memory(vec![1; 20]);
        let stop = AtomicBool::new(false);
        assert_eq!(source.read_exact(15, 5, &stop), Ok(Some(vec![1; 5])));
        for (at, len) in [(15, 6), (u64::MAX - 2, 8), (0, isize::MAX as usize)] {
            assert_eq!(source.read_exact(at, len, &stop), Ok(None));
        }
    }
}
