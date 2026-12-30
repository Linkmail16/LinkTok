use crate::mp4fix::{self, Head};
use crate::source::{Net, ReadError, Source, WeakNet};
use crate::{meter, os};
use crossbeam_channel::Sender;
use lk_model::Quality;
use lk_net::Download;
use parking_lot::Mutex;
use std::collections::HashMap;
use std::io::{Read, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::time::{Duration, Instant, SystemTime};

const REFERER: &str = "https://www.tiktok.com/";
const DIR_PREFIX: &str = "LinkTok-videos-";

const PLAY: &str = "/aweme/v1/play/";

pub type Wake = Arc<dyn Fn() + Send + Sync>;
pub type Cookies = Arc<dyn Fn() -> String + Send + Sync>;
pub type Fetch = Arc<dyn Fn(String, Vec<(String, String)>, String) -> lk_net::BoxFuture<'static, lk_net::Result<Download>> + Send + Sync>;

#[derive(Clone, Debug, PartialEq)]
pub enum MediaEvent {
    DownloadProgress { key: String, fraction: f64 },
    DownloadFinished { key: String, paths: Vec<PathBuf>, error: String },
}

#[derive(Default)]
struct Cache {
    files: HashMap<String, (PathBuf, u64)>,
    order: Vec<String>,
    bytes: u64,
    active: HashMap<String, WeakNet>,
    first_use: HashMap<String, Instant>,
}

impl Cache {
    fn shrink(&mut self, limit: u64, keep: usize) {
        while self.bytes > limit && self.order.len() > keep {
            let old = self.order.remove(0);
            if let Some((path, size)) = self.files.remove(&old) {
                self.bytes -= size;
                let _ = std::fs::remove_file(path);
            }
        }
    }
}

pub(crate) struct MediaInner {
    pub meter: Mutex<meter::Meter>,
    cache: Mutex<Cache>,
    cookies: Mutex<Option<Cookies>>,
    pages: AtomicBool,
    dir: Option<PathBuf>,
    part_seq: AtomicU32,
    fetch: Fetch,
    rt: Option<tokio::runtime::Handle>,
    events: Sender<MediaEvent>,
    pub wake: Wake,
    pub slow_kbps: u64,
    expire: u64,
    no_cache: bool,
    europe: bool,
}

#[derive(Clone)]
pub struct Media(pub(crate) Arc<MediaInner>);

fn cache_key(url: &str) -> &str {
    url.split('#').next().unwrap_or(url)
}

fn env_number(name: &str) -> u64 {
    std::env::var(name).ok().and_then(|v| v.parse().ok()).unwrap_or(0)
}

impl Media {
    pub fn new(events: Sender<MediaEvent>, wake: Wake) -> Self {
        let _ = std::thread::Builder::new().name("gráfica".into()).stack_size(1 << 20).spawn(|| {
            let _ready = os::warm_up();
            std::thread::sleep(Duration::from_secs(5));
        });
        Self::with_fetch(
            events,
            wake,
            Arc::new(|url, headers, cookie| Box::pin(async move { lk_net::download(&url, &headers, &cookie).await })),
            None,
        )
    }

    #[doc(hidden)]
    pub fn with_fetch(events: Sender<MediaEvent>, wake: Wake, fetch: Fetch, rt: Option<tokio::runtime::Handle>) -> Self {
        Self(Arc::new(MediaInner {
            meter: Mutex::new(meter::Meter::new(meter::load_speed())),
            cache: Mutex::default(),
            cookies: Mutex::default(),
            pages: AtomicBool::new(false),
            dir: make_dir(),
            part_seq: AtomicU32::new(0),
            fetch,
            rt,
            events,
            wake,
            slow_kbps: env_number("LK_DEV_SLOW"),
            expire: env_number("LK_DEV_EXPIRE"),
            no_cache: std::env::var_os("LK_DEV_NOCACHE").is_some(),
            europe: std::env::var_os("LK_DEV_PAGE").is_some(),
        }))
    }

    pub fn set_cookies(&self, source: Cookies) {
        *self.0.cookies.lock() = Some(source);
    }

    pub fn cache_bytes(&self) -> u64 {
        self.0.cache.lock().bytes
    }

    pub fn trim_cache(&self) {
        self.0.cache.lock().shrink(lk_data::cache_limit(lk_data::Cache::Videos), 1);
    }

    pub fn clear_cache(&self) {
        self.0.cache.lock().shrink(0, 0);
    }

    pub fn is_cached(&self, url: &str) -> bool {
        self.0.cached(url).is_some()
    }

    pub fn speed_kbps(&self) -> f64 {
        self.0.meter.lock().kbps
    }

    pub fn note_slow(&self) {
        self.0.meter.lock().note_slow();
    }

    pub fn save_speed(&self) {
        self.0.save_speed();
    }

    pub fn hardware_hevc(&self) -> bool {
        os::hardware_hevc()
    }

    pub fn pick_variant<'a>(&self, list: &'a [Quality], quality: u32, below: Option<u32>) -> Option<&'a Quality> {
        pick(list, quality, below, self.speed_kbps(), self.hardware_hevc())
    }

    pub fn downloads_dir(&self) -> PathBuf {
        downloads_dir()
    }

    pub fn open_downloads_dir(&self) {
        let dir = downloads_dir();
        let _ = std::fs::create_dir_all(&dir);
        os::open_folder(&dir);
    }

    pub fn download(&self, key: &str, urls: Vec<String>, base_name: &str) {
        let (media, key, name) = (self.0.clone(), key.to_owned(), safe_name(base_name));
        self.0.rt().spawn(async move {
            let mut done = Vec::new();
            let result = media.save_all(&key, &urls, &name, &mut done).await;
            media.emit(MediaEvent::DownloadFinished { key, paths: done, error: result.err().unwrap_or_default() });
        });
    }
}

pub(crate) fn pick(list: &[Quality], quality: u32, below: Option<u32>, speed: f64, hevc: bool) -> Option<&Quality> {
    let usable: Vec<&Quality> = list.iter().filter(|v| !v.hevc || hevc).collect();
    if quality > 0 {
        let Some(top) = list.iter().find(|v| v.p <= quality) else { return list.last() };
        return usable.into_iter().find(|v| v.p == top.p).or(Some(top));
    }
    let usable = if usable.is_empty() { list.iter().collect() } else { usable };
    let mut light: Option<&Quality> = None;
    for v in &usable {
        if below.is_some_and(|b| b > 0 && v.kbps >= b) {
            continue;
        }
        if v.kbps as f64 * 1.4 <= speed {
            return Some(v);
        }
        if light.is_none_or(|l| v.kbps < l.kbps) {
            light = Some(v);
        }
    }
    light.or(if below.is_some_and(|b| b > 0) { None } else { usable.last().copied() })
}

fn make_dir() -> Option<PathBuf> {
    let base = os::temp_dir();
    let _ = std::fs::create_dir_all(&base);
    for entry in std::fs::read_dir(&base).into_iter().flatten().flatten() {
        let old = |t: SystemTime| t.elapsed().is_ok_and(|d| d > Duration::from_secs(2 * 86400));
        if entry.file_name().to_string_lossy().starts_with(DIR_PREFIX)
            && entry.metadata().is_ok_and(|m| m.is_dir() && m.modified().is_ok_and(old))
        {
            let _ = std::fs::remove_dir_all(entry.path());
        }
    }
    let seed = SystemTime::now().duration_since(SystemTime::UNIX_EPOCH).map_or(0, |d| d.subsec_nanos());
    (0..100).find_map(|i| {
        let dir = base.join(format!("{DIR_PREFIX}{:06x}", (seed ^ std::process::id()).wrapping_add(i) & 0xff_ffff));
        std::fs::create_dir(&dir).ok().map(|_| dir)
    })
}

fn safe_name(base: &str) -> String {
    let name: String = base.chars().map(|c| if r#"\/:*?"<>|"#.contains(c) || (c as u32) < 0x20 { '_' } else { c }).take(120).collect();
    if name.trim().is_empty() { "video".into() } else { name }
}

fn downloads_dir() -> PathBuf {
    let base = os::downloads();
    let dir = base.join("LinkTok Downloads");
    let old = base.join("LKTikTok Downloads");
    if !dir.exists() && old.exists() {
        let _ = std::fs::rename(old, &dir);
    }
    dir
}

fn extension(key: &str, kind: &str, head: &[u8], many: bool) -> &'static str {
    if key.starts_with("snd:") {
        let frame = head.len() > 1 && head[0] == 0xff && head[1] & 0xe0 == 0xe0;
        let adts = frame && head[1] & 0x06 == 0;
        return if head.get(4..8) == Some(b"ftyp") {
            "m4a"
        } else if adts {
            "aac"
        } else if head.starts_with(b"ID3") || frame {
            "mp3"
        } else {
            "m4a"
        };
    }
    let kind = kind.to_lowercase();
    let named = [("mp4", "mp4"), ("jpeg", "jpg"), ("jpg", "jpg"), ("png", "png"), ("webp", "webp"), ("heic", "heic"), ("gif", "gif")];
    if let Some((_, ext)) = named.iter().find(|(k, _)| kind.contains(k)) {
        ext
    } else if kind.starts_with("video/") {
        "mp4"
    } else if kind.starts_with("audio/") {
        "m4a"
    } else if many {
        "jpg"
    } else {
        "mp4"
    }
}

fn is_tiktok(url: &str) -> bool {
    let Some(rest) = url.strip_prefix("https://") else { return false };
    let host = rest.split(['/', '?', '#']).next().unwrap_or("");
    let host = host.split(':').next().unwrap_or("");
    host == "tiktok.com" || host.ends_with(".tiktok.com")
}

fn absolute(base: &str, to: &str) -> String {
    let origin = || base.splitn(4, '/').take(3).collect::<Vec<_>>().join("/");
    if to.contains("://") {
        to.to_owned()
    } else if let Some(rest) = to.strip_prefix("//") {
        format!("{}//{rest}", base.split("//").next().unwrap_or("https:"))
    } else if to.starts_with('/') {
        origin() + to
    } else {
        let path = base.split(['?', '#']).next().unwrap_or(base);
        format!("{}/{to}", path.rsplit_once('/').map_or(path, |(a, _)| a))
    }
}

impl MediaInner {
    fn save_speed(&self) {
        let m = self.meter.lock();
        if m.measured {
            meter::save_speed(m.kbps);
        }
    }

    pub fn rt(&self) -> tokio::runtime::Handle {
        self.rt.clone().unwrap_or_else(|| lk_net::rt().handle().clone())
    }

    fn emit(&self, event: MediaEvent) {
        let _ = self.events.send(event);
        (self.wake)();
    }

    fn cached(&self, url: &str) -> Option<PathBuf> {
        let c = self.cache.lock();
        c.files.get(cache_key(url)).map(|(p, _)| p.clone()).filter(|p| p.exists())
    }

    pub fn open_url(self: &Arc<Self>, url: &str, live: bool) -> Result<Source, ReadError> {
        if live {
            return Ok(Source::Net(Net::open(self, url, true)));
        }
        let key = cache_key(url);
        if !self.no_cache
            && let Some(path) = self.cached(key)
        {
            let source = Source::open_file(&path)?;
            let mut c = self.cache.lock();
            c.order.retain(|k| k != key);
            c.order.push(key.to_owned());
            return Ok(source);
        }
        let mut c = self.cache.lock();
        if let Some(net) = c.active.get(key).and_then(WeakNet::upgrade).filter(Net::healthy) {
            return Ok(Source::Net(net));
        }
        c.active.retain(|_, net| net.upgrade().is_some());
        let net = Net::open(self, key, false);
        c.active.insert(key.to_owned(), net.downgrade());
        Ok(Source::Net(net))
    }

    pub fn expired(&self, url: &str) -> Option<u16> {
        if self.expire == 0 {
            return None;
        }
        let mut c = self.cache.lock();
        let first = *c.first_use.entry(url.to_owned()).or_insert_with(Instant::now);
        (first.elapsed().as_secs() > self.expire).then_some(403)
    }

    pub fn part_file(&self) -> Option<PathBuf> {
        Some(self.dir.as_ref()?.join(format!("{}.part", self.part_seq.fetch_add(1, Ordering::Relaxed) + 1)))
    }

    pub fn keep_file(&self, url: &str, part: &Path, _kind: &str, size: u64) -> bool {
        let mut c = self.cache.lock();
        let key = cache_key(url);
        if self.no_cache || c.files.contains_key(key) {
            return false;
        }
        let path = part.with_extension("mp4");
        if std::fs::rename(part, &path).is_err() {
            return false;
        }
        c.files.insert(key.to_owned(), (path, size));
        c.order.push(key.to_owned());
        c.bytes += size;
        c.shrink(lk_data::cache_limit(lk_data::Cache::Videos), 1);
        true
    }

    pub async fn request(&self, url: &str, range: Option<String>) -> lk_net::Result<Download> {
        let mut headers = vec![
            ("Referer".to_owned(), REFERER.to_owned()),
            ("User-Agent".to_owned(), lk_net::USER_AGENT.to_owned()),
            ("sec-fetch-dest".to_owned(), "video".to_owned()),
            ("sec-fetch-mode".to_owned(), "no-cors".to_owned()),
            ("sec-fetch-site".to_owned(), "cross-site".to_owned()),
        ];
        if let Some(range) = range {
            headers.push(("Range".into(), range));
        }
        self.open_any(url, headers).await
    }

    async fn open_any(&self, url: &str, headers: Vec<(String, String)>) -> lk_net::Result<Download> {
        let mut urls = lk_net::spare::others(url);
        let first = if self.pages.load(Ordering::Relaxed) && url.contains(PLAY) { urls.len() } else { 0 };
        urls.insert(first, url.to_owned());
        let mut refused = None;
        for u in urls {
            let mut reply = self.follow(&u, headers.clone()).await?;
            let kind = reply.headers.iter().find(|(k, _)| k.eq_ignore_ascii_case("content-type")).map_or("", |(_, v)| v.as_str());
            let page = kind.to_ascii_lowercase().starts_with("text/html") || self.europe && u.contains(PLAY);
            if u.contains(PLAY) && reply.status < 400 {
                self.pages.store(page, Ordering::Relaxed);
            }
            if !page && reply.status < 400 {
                return Ok(reply);
            }
            log::info!("dirección sin video: {} {}", reply.status, u.split('?').next().unwrap_or_default());
            reply.status = reply.status.max(403);
            refused = Some(reply);
        }
        refused.ok_or_else(|| "No hay dirección".into())
    }

    fn cookies(&self) -> String {
        let source = self.cookies.lock().clone();
        source.map(|f| f()).unwrap_or_default()
    }

    async fn follow(&self, url: &str, headers: Vec<(String, String)>) -> lk_net::Result<Download> {
        let mut url = url.to_owned();
        for _ in 0..10 {
            let cookie = if is_tiktok(&url) { self.cookies() } else { String::new() };
            let reply = (self.fetch)(url.clone(), headers.clone(), cookie).await?;
            let to = reply.headers.iter().find(|(k, _)| k.eq_ignore_ascii_case("location")).map(|(_, v)| v.clone());
            match to {
                Some(to) if matches!(reply.status, 301 | 302 | 303 | 307 | 308) => url = absolute(&url, &to),
                _ => return Ok(reply),
            }
        }
        Err("Demasiadas redirecciones".into())
    }

    async fn save_all(&self, key: &str, urls: &[String], name: &str, done: &mut Vec<PathBuf>) -> Result<(), String> {
        if urls.is_empty() {
            return Err("No hay nada para descargar".into());
        }
        let dir = downloads_dir();
        std::fs::create_dir_all(&dir).map_err(|_| format!("No se pudo crear la carpeta {}", dir.display()))?;
        for (i, url) in urls.iter().enumerate() {
            let stem = if urls.len() > 1 { format!("{name}_{}", i + 1) } else { name.to_owned() };
            let part = dir.join(format!("{stem}.{}.part", self.part_seq.fetch_add(1, Ordering::Relaxed) + 1));
            let saved = self.save(key, url, &part, i, urls.len()).await;
            match saved {
                Ok(ext) => {
                    let path = dir.join(format!("{stem}.{ext}"));
                    let _ = std::fs::remove_file(&path);
                    if std::fs::rename(&part, &path).is_err() {
                        let _ = std::fs::remove_file(&part);
                        return Err(format!("No se pudo escribir en {}", dir.display()));
                    }
                    done.push(path);
                }
                Err(e) => {
                    let _ = std::fs::remove_file(&part);
                    return Err(e);
                }
            }
        }
        Ok(())
    }

    async fn save(&self, key: &str, url: &str, part: &Path, index: usize, n: usize) -> Result<&'static str, String> {
        let unwritable = |_| format!("No se pudo escribir en {}", downloads_dir().display());
        let mut file = std::fs::File::options().read(true).write(true).create(true).truncate(true).open(part).map_err(unwritable)?;
        let headers = vec![("Referer".to_owned(), REFERER.to_owned()), ("User-Agent".to_owned(), lk_net::USER_AGENT.to_owned())];
        let mut reply = self.open_any(url, headers).await?;
        let header =
            |name: &str| reply.headers.iter().find(|(k, _)| k.eq_ignore_ascii_case(name)).map_or("", |(_, v)| v.as_str()).to_owned();
        let (total, kind) = (header("content-length").parse::<u64>().unwrap_or(0), header("content-type"));
        let (mut got, mut told) = (0u64, Instant::now());
        while let Some(chunk) = reply.chunks.recv().await {
            let chunk = chunk?;
            file.write_all(&chunk).map_err(unwritable)?;
            got += chunk.len() as u64;
            if total > 0 && (told.elapsed() >= Duration::from_millis(80) || got == total) {
                told = Instant::now();
                self.emit(MediaEvent::DownloadProgress {
                    key: key.to_owned(),
                    fraction: (index as f64 + got as f64 / total as f64) / n as f64,
                });
            }
        }
        if reply.status >= 400 || got == 0 {
            return Err(format!("El servidor respondió {}", reply.status));
        }
        if got < total {
            return Err("Se cortó la conexión".into());
        }
        let mut head = Vec::new();
        file.seek(SeekFrom::Start(0)).map_err(unwritable)?;
        Read::by_ref(&mut file).take(8 * 1024 * 1024).read_to_end(&mut head).map_err(unwritable)?;
        let ext = extension(key, &kind, &head, n > 1);
        if let Head::Size(size) = mp4fix::head_size(&head)
            && mp4fix::fix(&mut head[..size])
        {
            file.seek(SeekFrom::Start(0)).and_then(|_| file.write_all(&head[..size])).map_err(unwritable)?;
        }
        Ok(ext)
    }
}

impl Drop for MediaInner {
    fn drop(&mut self) {
        self.save_speed();
        if let Some(dir) = &self.dir {
            let _ = std::fs::remove_dir_all(dir);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn q(p: u32, kbps: u32, hevc: bool) -> Quality {
        Quality { p, kbps, hevc, url: format!("{p}{kbps}{hevc}") }
    }

    #[test]
    fn calidad() {
        let list = [q(1080, 3000, true), q(720, 1700, true), q(576, 2900, false), q(576, 1300, true), q(576, 1100, false)];
        let auto = |speed, hevc, below| pick(&list, 0, below, speed, hevc).map(|v| (v.p, v.kbps));
        assert_eq!(auto(10_000.0, true, None), Some((1080, 3000)));
        assert_eq!(auto(4199.0, true, None), Some((720, 1700)));
        assert_eq!(auto(10_000.0, false, None), Some((576, 2900)));
        assert_eq!(auto(500.0, true, None), Some((576, 1100)));
        assert_eq!(auto(10_000.0, true, Some(1300)), Some((576, 1100)));
        assert_eq!(auto(10_000.0, true, Some(1100)), None);
        let hand = |p, hevc| pick(&list, p, None, 1.0, hevc).map(|v| (v.p, v.kbps, v.hevc));
        assert_eq!(hand(1080, true), Some((1080, 3000, true)));
        assert_eq!(hand(720, false), Some((720, 1700, true)));
        assert_eq!(hand(576, true), Some((576, 2900, false)));
        assert_eq!(hand(360, true), Some((576, 1100, false)));
        assert_eq!(pick(&[], 0, None, 1.0, true), None);
        assert_eq!(pick(&list[..2], 0, None, 9000.0, false).map(|v| v.p), Some(1080));
    }

    #[test]
    fn nombres() {
        assert_eq!(safe_name("a/b:c*d?\"<>|\n- e"), "a_b_c_d______- e");
        assert_eq!(safe_name("  "), "video");
        assert_eq!(safe_name(&"x".repeat(200)).len(), 120);
        assert_eq!(extension("vid:1", "video/mp4", b"", false), "mp4");
        assert_eq!(extension("img:1", "image/jpeg", b"", true), "jpg");
        assert_eq!(extension("img:1", "", b"", true), "jpg");
        assert_eq!(extension("snd:1", "video/mp4", b"ID3\x04", false), "mp3");
        assert_eq!(extension("snd:1", "audio/mpeg", b"\xff\xf1\x50", false), "aac");
        assert_eq!(extension("snd:1", "audio/mpeg", b"\0\0\0\x20ftypM4A ", false), "m4a");
    }

    #[test]
    fn direcciones() {
        assert!(is_tiktok("https://v16-webapp-prime.tiktok.com/video/x?a=1"));
        assert!(!is_tiktok("https://tiktok.com.malo.net/"));
        assert!(!is_tiktok("http://www.tiktok.com/"));
        assert_eq!(absolute("https://a.b/c/d?e", "/f"), "https://a.b/f");
        assert_eq!(absolute("https://a.b/c/d?e", "g"), "https://a.b/c/g");
        assert_eq!(absolute("https://a.b/c", "//h.i/j"), "https://h.i/j");
        assert_eq!(cache_key("https://a/b#12"), "https://a/b");
    }
}
