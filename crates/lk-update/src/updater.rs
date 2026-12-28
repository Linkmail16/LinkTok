use crate::http::Client;
use crate::install::{self, Installed, Memory};
use crate::release::{self, Release};
use crate::system::System;
use crate::{Error, VERSION, Version, download, test_var};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{Receiver, RecvTimeoutError, Sender, channel};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

#[derive(Clone, Debug, Default, PartialEq)]
pub struct News {
    pub version: String,
    pub date: String,
    pub notes: String,
    pub size: u64,
    pub page: String,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Why {
    NotOurs,
    ReadOnly,
}

#[derive(Clone, Debug, PartialEq)]
pub enum State {
    Off,
    Idle,
    Checking,
    UpToDate,
    Available(News),
    Downloading { news: News, done: u64, total: u64 },
    Ready(News),
    Manual(News, Why),
    Error(Error),
}

pub struct Options {
    pub version: String,
    pub enabled: bool,
    pub auto_download: bool,
    pub lang: String,
    pub first: Duration,
    pub every: Duration,
}

impl Default for Options {
    fn default() -> Self {
        Self {
            version: VERSION.into(),
            enabled: true,
            auto_download: true,
            lang: "es".into(),
            first: Duration::from_secs(3),
            every: Duration::from_secs(600),
        }
    }
}

enum Ask {
    Check,
    Download,
    Enabled(bool),
    Lang(String),
}

struct Shared {
    state: Mutex<State>,
    wake: Box<dyn Fn() + Send + Sync>,
}

impl Shared {
    fn set(&self, s: State) {
        {
            let mut now = self.state.lock().unwrap();
            if *now == s {
                return;
            }
            *now = s;
        }
        (self.wake)();
    }
}

#[derive(Clone)]
pub struct Updater {
    shared: Arc<Shared>,
    ask: Sender<Ask>,
    failed: Option<String>,
}

impl Updater {
    pub fn start(options: Options, wake: impl Fn() + Send + Sync + 'static) -> Self {
        let shared = Arc::new(Shared { state: Mutex::new(if options.enabled { State::Idle } else { State::Off }), wake: Box::new(wake) });
        let (ask, asked) = channel();
        let home = install::home();
        let failed = home.as_ref().and_then(|(dir, _)| {
            let mut m = Memory::read(dir);
            let f = m.failed.take()?;
            m.write(dir);
            Some(f)
        });
        let w = Worker { shared: shared.clone(), options, home, news: None };
        let _ = std::thread::Builder::new().name("actualizaciones".into()).spawn(move || w.run(asked));
        Self { shared, ask, failed }
    }

    pub fn state(&self) -> State {
        self.shared.state.lock().unwrap().clone()
    }

    pub fn failed(&self) -> Option<&str> {
        self.failed.as_deref()
    }

    pub fn check_now(&self) {
        let _ = self.ask.send(Ask::Check);
    }

    pub fn download_now(&self) {
        let _ = self.ask.send(Ask::Download);
    }

    pub fn set_enabled(&self, on: bool) {
        let _ = self.ask.send(Ask::Enabled(on));
    }

    pub fn set_lang(&self, lang: &str) {
        let _ = self.ask.send(Ask::Lang(lang.into()));
    }

    pub fn update_now(&self) -> bool {
        static LEAVING: AtomicBool = AtomicBool::new(false);
        if LEAVING.load(Ordering::Relaxed) {
            return true;
        }
        let ok = matches!(self.state(), State::Ready(_)) && install::relaunch().inspect_err(|e| log::warn!("reiniciar: {e}")).is_ok();
        LEAVING.store(ok, Ordering::Relaxed);
        ok
    }
}

struct Worker {
    shared: Arc<Shared>,
    options: Options,
    home: Option<(PathBuf, Installed)>,
    news: Option<Release>,
}

impl Worker {
    fn run(mut self, asked: Receiver<Ask>) {
        let secs = |k, d| test_var(k).and_then(|s| s.parse().ok()).map_or(d, Duration::from_secs);
        let every = secs("CADA", self.options.every);
        let mut next = Instant::now() + secs("PRIMERA", self.options.first);
        loop {
            match asked.recv_timeout(next.saturating_duration_since(Instant::now())) {
                Ok(Ask::Check) => self.check(self.options.auto_download),
                Ok(Ask::Download) => self.check(true),
                Ok(Ask::Enabled(on)) => {
                    if on == self.options.enabled {
                        continue;
                    }
                    self.options.enabled = on;
                    if on {
                        self.shared.set(State::Idle);
                        next = Instant::now();
                    } else {
                        self.shared.set(State::Off);
                    }
                    continue;
                }
                Ok(Ask::Lang(l)) => {
                    self.options.lang = l;
                    self.relabel();
                    continue;
                }
                Err(RecvTimeoutError::Timeout) if self.options.enabled => self.check(self.options.auto_download),
                Err(RecvTimeoutError::Timeout) => {}
                Err(RecvTimeoutError::Disconnected) => return,
            }
            next = Instant::now() + every;
        }
    }

    fn check(&mut self, download: bool) {
        let before = self.shared.state.lock().unwrap().clone();
        if !matches!(before, State::Ready(_)) {
            self.shared.set(State::Checking);
        }
        match self.step(download) {
            Ok(s) => self.shared.set(s),
            Err(e) => {
                log::warn!("actualizaciones: {e}");
                let ready = self.home.as_ref().and_then(|h| install::ready(&h.0)).map(|i| i.version);
                self.shared.set(after_error(before, ready.as_deref(), e));
            }
        }
    }

    fn step(&mut self, download: bool) -> Result<State, Error> {
        let client = Client::new();
        let dir = self.home.as_ref().map(|h| h.0.clone());
        if let Some(d) = &dir {
            install::tidy(d);
        }
        let have = self.home.as_ref().map_or(&self.options.version, |h| &h.1.version).clone();
        let mut memory = dir.as_deref().map(Memory::read).unwrap_or_default();
        let before = memory.seen.clone();
        let found = release::latest(&client, &mut memory.seen, Some(&have), &have)?;
        if let Some(d) = dir.as_deref().filter(|_| memory.seen != before) {
            memory.write(d);
        }
        let Some(r) = found else {
            self.news = None;
            return Ok(State::UpToDate);
        };
        let version = r.manifest.version.clone();
        if memory.bad.contains(&version) {
            log::info!("la {version} no arranca en este equipo: se espera a la siguiente");
            return Ok(State::UpToDate);
        }
        let why = match &dir {
            None => Some(Why::NotOurs),
            Some(d) => writable(d).is_err().then_some(Why::ReadOnly),
        };
        let package = System::here().pick(&r.manifest).cloned();
        let mut news = self.describe(&r);
        news.size = package.as_ref().map_or(0, |p| p.size);
        let url = package.as_ref().map(|p| r.url(p)).unwrap_or_default();
        self.news = Some(r);
        let Some(dir) = dir.filter(|_| why.is_none()) else {
            return Ok(State::Manual(news, why.unwrap_or(Why::NotOurs)));
        };
        let package = package?;
        if install::ready(&dir).is_some_and(|i| Version::parse(&i.version) == Version::parse(&version)) {
            return Ok(State::Ready(news));
        }
        if !download {
            return Ok(State::Available(news));
        }
        let to = dir.join(install::WORK).join("descarga");
        for e in std::fs::read_dir(&to).into_iter().flatten().flatten() {
            if !e.file_name().to_string_lossy().starts_with(&package.file) {
                let _ = std::fs::remove_file(e.path());
            }
        }
        if download::free_space(&dir).is_some_and(|f| f < package.size + package.unpacked) {
            return Err(Error::NoSpace(package.size + package.unpacked));
        }
        let mut last = u64::MAX;
        let file = download::package(&client, &url, &package, &to, |done, total| {
            let percent = done * 100 / total.max(1);
            if percent != last {
                last = percent;
                self.shared.set(State::Downloading { news: news.clone(), done, total });
            }
            true
        })?;
        let new = install::stage(&dir, &file, package.unpacked, &mut |_| true)?;
        let _ = std::fs::remove_dir_all(&to);
        if new.version != version {
            let _ = install::unstage(&dir);
            return Err(Error::Corrupt(format!("el paquete dice ser la {}", new.version)));
        }
        Ok(State::Ready(news))
    }

    fn describe(&self, r: &Release) -> News {
        let m = &r.manifest;
        News { version: m.version.clone(), date: m.date.clone(), notes: m.notes(&self.options.lang).into(), size: 0, page: release::page() }
    }

    fn relabel(&mut self) {
        let Some(r) = &self.news else { return };
        let notes = self.describe(r).notes;
        let mut s = self.shared.state.lock().unwrap().clone();
        if let State::Available(n) | State::Ready(n) | State::Manual(n, _) = &mut s {
            n.notes = notes;
        }
        self.shared.set(s);
    }
}

fn after_error(before: State, ready: Option<&str>, e: Error) -> State {
    match before {
        State::Ready(n) if ready == Some(n.version.as_str()) => State::Ready(n),
        _ => State::Error(e),
    }
}

fn writable(dir: &std::path::Path) -> std::io::Result<()> {
    let p = dir.join(".lk-prueba");
    std::fs::write(&p, b"")?;
    std::fs::remove_file(p)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_failed_check_does_not_hide_what_is_ready() {
        let ready = State::Ready(News { version: "1.2.0".into(), ..Default::default() });
        let offline = || Error::Offline("sin red".into());
        assert_eq!(after_error(ready.clone(), Some("1.2.0"), offline()), ready);
        assert_eq!(after_error(ready, None, offline()), State::Error(offline()));
        assert_eq!(after_error(State::UpToDate, None, offline()), State::Error(offline()));
    }
}
