use crate::decode::{Anim, Fit, decode, is_heif};
use bytes::{Bytes, BytesMut};
use egui::{Color32, Context, Painter, Rect, TextureHandle, TextureOptions, Vec2, vec2};
use lk_net::BoxFuture;
use parking_lot::{Condvar, Mutex};
use std::collections::HashMap;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant, SystemTime};

const KEEP: Duration = Duration::from_secs(8);
const RETRY: Duration = Duration::from_secs(20);
const DOWNLOADS: usize = 8;
const DECODERS: usize = 2;
const MAX_BYTES: usize = 24 << 20;
const CHECK_EVERY: u64 = 20 << 20;

pub type Source = Arc<dyn Fn(String) -> BoxFuture<'static, lk_net::Result<Bytes>> + Send + Sync>;

pub type CookieSource = Arc<dyn Fn() -> String + Send + Sync>;

#[derive(Clone)]
pub enum Img {
    Loading,
    Failed,
    Ready(Ready),
}

#[derive(Clone)]
pub struct Ready {
    pub texture: TextureHandle,
    pub natural: Vec2,
    pub pixels: Option<Arc<egui::ColorImage>>,
}

type Key = (Arc<str>, Fit);

enum State {
    Loading,
    Failed(Instant),
    Ready(Ready),
}

struct Entry {
    state: State,
    used: Instant,
    frame: u64,
    anim: Option<Playing>,
}

struct Playing {
    source: Option<Anim>,
    ready: Option<egui::ColorImage>,
    ready_delay: Duration,
    until: Instant,
}

enum Work {
    Decode(Key, Bytes),
    Next(Key, Anim),
}

#[derive(Default)]
struct Queue {
    work: Vec<Work>,
    threads: usize,
    idle: usize,
}

#[derive(Default)]
struct Store {
    entries: HashMap<Key, Entry>,
    waiting: Vec<Key>,
    downloads: usize,
    frame: u64,
    cookies: Option<CookieSource>,
    sources: Vec<(String, Source)>,
}

struct Inner {
    ctx: Context,
    store: Mutex<Store>,
    queue: Mutex<Queue>,
    bell: Condvar,
    dir: Option<PathBuf>,
}

#[derive(Clone)]
pub struct Images(Arc<Inner>);

impl Images {
    pub fn new(ctx: &Context, dir: Option<PathBuf>) -> Self {
        if let Some(d) = dir.clone() {
            std::thread::spawn(move || prune(&d, lk_data::cache_limit(lk_data::Cache::Images)));
        }
        Self(Arc::new(Inner { ctx: ctx.clone(), store: Mutex::default(), queue: Mutex::default(), bell: Condvar::new(), dir }))
    }

    pub fn default_dir() -> Option<PathBuf> {
        Some(lk_data::cache_dir().join("imagenes"))
    }

    pub fn disk_bytes(&self) -> u64 {
        self.0.dir.as_deref().map_or(0, lk_data::folder_bytes)
    }

    pub fn trim_disk(&self) {
        if let Some(d) = self.0.dir.clone() {
            std::thread::spawn(move || prune(&d, lk_data::cache_limit(lk_data::Cache::Images)));
        }
    }

    pub fn clear_disk(&self) {
        if let Some(d) = &self.0.dir {
            lk_data::empty_folder(d);
        }
    }

    pub fn retry(&self) {
        self.0.store.lock().entries.retain(|_, e| !matches!(e.state, State::Failed(_)));
        self.0.ctx.request_repaint();
    }

    pub fn forget(&self) -> bool {
        let mut s = self.0.store.lock();
        s.entries.clear();
        s.waiting.clear();
        drop(s);
        let files = self.0.dir.iter().flat_map(|d| std::fs::read_dir(d).into_iter().flatten().flatten());
        files.filter(|f| std::fs::remove_file(f.path()).is_err()).count() == 0
    }

    pub fn set_cookies(&self, source: CookieSource) {
        self.0.store.lock().cookies = Some(source);
    }

    pub fn register(&self, prefix: &str, source: Source) {
        let mut s = self.0.store.lock();
        s.sources.retain(|(p, _)| p != prefix);
        s.sources.push((prefix.into(), source));
    }

    pub fn cover(&self, url: &str, size: Vec2) -> Img {
        let ppp = self.0.ctx.pixels_per_point();
        let px = |v: f32| step(v * ppp);
        self.get(url, Fit::Cover(px(size.x), px(size.y)))
    }

    pub fn get(&self, url: &str, fit: Fit) -> Img {
        if url.is_empty() {
            return Img::Failed;
        }
        let now = Instant::now();
        let mut s = self.0.store.lock();
        let frame = s.frame;
        let key: Key = (url.into(), fit);
        let mut next = None;
        let img = match s.entries.get_mut(&key) {
            Some(e) => {
                (e.used, e.frame) = (now, frame);
                if let State::Failed(at) = e.state
                    && now - at > RETRY
                {
                    e.state = State::Loading;
                    s.waiting.push(key.clone());
                    Img::Loading
                } else {
                    if let (Some(a), State::Ready(r)) = (&mut e.anim, &mut e.state) {
                        if now >= a.until
                            && let Some(image) = a.ready.take()
                        {
                            r.texture.set(image, TextureOptions::LINEAR);
                            a.until = now + a.ready_delay;
                        }
                        if a.ready.is_none() {
                            next = a.source.take();
                        }
                        self.0.ctx.request_repaint_after(a.until.saturating_duration_since(now).max(Duration::from_millis(5)));
                    }
                    match &e.state {
                        State::Ready(r) => Img::Ready(r.clone()),
                        State::Failed(_) => Img::Failed,
                        State::Loading => Img::Loading,
                    }
                }
            }
            None => {
                s.entries.insert(key.clone(), Entry { state: State::Loading, used: now, frame, anim: None });
                s.waiting.push(key.clone());
                Img::Loading
            }
        };
        self.pump(&mut s);
        drop(s);
        if let Some(anim) = next {
            self.work(Work::Next(key, anim));
        }
        img
    }

    pub fn paint(&self, p: &Painter, url: &str, rect: Rect, radius: f32) -> bool {
        self.paint_tinted(p, url, rect, radius, Color32::WHITE)
    }

    pub fn paint_tinted(&self, p: &Painter, url: &str, rect: Rect, radius: f32, tint: Color32) -> bool {
        let Img::Ready(r) = self.cover(url, rect.size()) else { return false };
        crate::paint::image(p, rect, radius, r.texture.id(), r.texture.size_vec2(), tint);
        true
    }

    pub fn usage(&self) -> (usize, usize) {
        let s = self.0.store.lock();
        let ready = s.entries.values().filter_map(|e| if let State::Ready(r) = &e.state { Some(r.texture.size()) } else { None });
        ready.fold((0, 0), |(n, b), [w, h]| (n + 1, b + w * h * 4))
    }

    pub(crate) fn end_frame(&self) {
        let now = Instant::now();
        let mut s = self.0.store.lock();
        let frame = s.frame;
        s.frame += 1;
        let mut soon = None;
        s.entries.retain(|_, e| {
            if frame <= e.frame + 1 {
                return true;
            }
            let age = now - e.used;
            let left = if matches!(e.state, State::Loading) { return true } else { KEEP.saturating_sub(age) };
            if !left.is_zero() {
                soon = Some(soon.unwrap_or(left).min(left));
            }
            !left.is_zero()
        });
        if s.entries.capacity() > 256 && s.entries.len() * 4 < s.entries.capacity() {
            s.entries.shrink_to_fit();
        }
        self.pump(&mut s);
        drop(s);
        if let Some(left) = soon {
            self.0.ctx.request_repaint_after(left + Duration::from_millis(50));
        }
    }

    fn pump(&self, s: &mut Store) {
        while s.downloads < DOWNLOADS {
            let Some(key) = s.waiting.pop() else { return };
            if s.entries.get(&key).is_none_or(|e| s.frame > e.frame + 2) {
                s.entries.remove(&key);
                continue;
            }
            s.downloads += 1;
            let url = key.0.to_string();
            let source = s.sources.iter().find(|(p, _)| url.starts_with(p.as_str())).map(|(_, f)| f.clone());
            let cookies = s.cookies.clone().filter(|_| needs_cookies(&url));
            let me = self.clone();
            lk_net::rt().spawn(async move {
                let bytes = match source {
                    Some(f) => f(url).await,
                    None => {
                        let cookies = cookies.map_or_else(String::new, |f| f());
                        fetch(&url, &cookies, me.0.dir.as_deref()).await
                    }
                };
                let failed = bytes.is_err();
                match bytes {
                    Ok(b) => me.work(Work::Decode(key, b)),
                    Err(e) => {
                        log::debug!("imagen: {e}");
                        me.failed(&key);
                    }
                }
                let mut s = me.0.store.lock();
                s.downloads -= 1;
                me.pump(&mut s);
                drop(s);
                if failed {
                    me.0.ctx.request_repaint();
                }
            });
        }
    }

    fn failed(&self, key: &Key) {
        if let Some(e) = self.0.store.lock().entries.get_mut(key) {
            e.state = State::Failed(Instant::now());
        }
    }

    fn work(&self, w: Work) {
        let mut q = self.0.queue.lock();
        q.work.push(w);
        if q.idle == 0 && q.threads < DECODERS {
            q.threads += 1;
            let me = self.clone();
            if std::thread::Builder::new().name("imagenes".into()).spawn(move || me.decoder()).is_err() {
                q.threads -= 1;
            }
        }
        self.0.bell.notify_one();
    }

    fn decoder(&self) {
        loop {
            let work = {
                let mut q = self.0.queue.lock();
                loop {
                    if let Some(w) = q.work.pop() {
                        break w;
                    }
                    q.idle += 1;
                    let late = self.0.bell.wait_for(&mut q, Duration::from_secs(10)).timed_out();
                    q.idle -= 1;
                    if late && q.work.is_empty() {
                        q.threads -= 1;
                        return;
                    }
                }
            };
            let (Work::Decode(key, _) | Work::Next(key, _)) = &work;
            let key = key.clone();
            if catch_unwind(AssertUnwindSafe(|| self.run(work))).is_err() {
                self.broken(&key);
            }
        }
    }

    fn run(&self, work: Work) {
        match work {
            Work::Decode(key, bytes) => self.first(key, &bytes),
            Work::Next(key, mut anim) => {
                let image = anim.next_frame();
                let mut s = self.0.store.lock();
                let Some(e) = s.entries.get_mut(&key) else { return };
                if image.is_none() {
                    e.anim = None;
                } else if let Some(a) = &mut e.anim {
                    (a.ready, a.ready_delay, a.source) = (image, anim.delay, Some(anim));
                }
            }
        }
    }

    fn broken(&self, key: &Key) {
        if let Some(e) = self.0.store.lock().entries.get_mut(key) {
            e.anim = None;
            if matches!(e.state, State::Loading) {
                e.state = State::Failed(Instant::now());
            }
        }
        self.0.ctx.request_repaint();
    }

    fn first(&self, key: Key, bytes: &Bytes) {
        let visible = |s: &Store| s.entries.get(&key).is_some_and(|e| s.frame <= e.frame + 2);
        if !visible(&self.0.store.lock()) {
            self.0.store.lock().entries.remove(&key);
            return;
        }
        match decode(bytes, key.1) {
            Ok(p) => {
                let natural = vec2(p.natural[0] as f32, p.natural[1] as f32);
                let small = matches!(key.1, Fit::Width(w) if w <= 32).then(|| Arc::new(p.image.clone()));
                let texture = self.0.ctx.load_texture("img", p.image, TextureOptions::LINEAR);
                let now = Instant::now();
                if let Some(e) = self.0.store.lock().entries.get_mut(&key) {
                    e.anim = p.anim.map(|a| Playing { until: now + a.delay, ready_delay: a.delay, source: Some(a), ready: None });
                    e.state = State::Ready(Ready { texture, natural, pixels: small });
                }
            }
            Err(e) => {
                log::debug!("imagen: {e}");
                if let Some(d) = self.0.dir.as_ref().filter(|_| key.0.starts_with("https://") && !is_heif(bytes)) {
                    let _ = std::fs::remove_file(d.join(disk_name(&key.0)));
                }
                self.failed(&key);
            }
        }
        self.0.ctx.request_repaint();
    }
}

fn step(v: f32) -> u16 {
    const STEPS: [u16; 14] = [24, 36, 48, 64, 88, 120, 160, 220, 300, 400, 540, 720, 1080, 1600];
    STEPS.into_iter().find(|s| *s as f32 >= v - 1.0).unwrap_or(2048)
}

pub fn dm_photo(url: &str, key: &str) -> String {
    format!("{DM_PHOTO}{key}|{url}")
}

pub fn local(file: &Path) -> String {
    format!("{LOCAL}{}", file.to_string_lossy())
}

pub fn dm_bubble(id: &str) -> String {
    format!("{DM_BUBBLE}{id}")
}

const LOCAL: &str = "file:///";
pub(crate) const DM_PHOTO: &str = "dmimg:";
pub(crate) const DM_BUBBLE: &str = "bubble:";
pub(crate) const WEB_IMAGE: &str = "web:";

fn host(url: &str) -> Option<&str> {
    url.strip_prefix("https://")?.split(['/', '?']).next()
}

fn needs_cookies(url: &str) -> bool {
    host(url).is_some_and(|h| h.to_ascii_lowercase().starts_with("image") && h.to_ascii_lowercase().ends_with(".tiktok.com"))
}

fn disk_name(url: &str) -> String {
    let stable = match url.split_once('?') {
        Some((path, query)) if query.contains("x-expires=") || query.contains("x-signature=") => path,
        _ => url,
    };
    let h = stable
        .bytes()
        .fold(0x6c62272e07bb014262b821756295c58d_u128, |h, b| (h ^ b as u128).wrapping_mul(0x0000000001000000000000000000013b));
    format!("{h:032x}")
}

fn file_of(url: &str) -> Option<Result<&Path, &'static str>> {
    if let Some(path) = url.strip_prefix(LOCAL) {
        return Some(Ok(Path::new(path)));
    }
    let slash = |c: char| c == '/' || c == '\\';
    let ours = || [lk_data::data_dir(), lk_data::cache_dir()].iter().any(|d| Path::new(url).starts_with(d));
    let network = url.starts_with(slash) && url[1..].starts_with(slash) && !ours();
    (!url.contains("://")).then(|| if network { Err("ruta no permitida") } else { Ok(Path::new(url)) })
}

async fn read_file(path: &Path) -> lk_net::Result<Bytes> {
    let info = tokio::fs::metadata(path).await.map_err(|e| e.to_string())?;
    if !info.is_file() {
        return Err("no es un archivo".into());
    }
    tokio::fs::read(path).await.map(Bytes::from).map_err(|e| e.to_string())
}

async fn fetch(url: &str, cookies: &str, dir: Option<&Path>) -> lk_net::Result<Bytes> {
    if let Some(path) = file_of(url) {
        return read_file(path?).await;
    }
    let file = dir.filter(|_| cookies.is_empty()).map(|d| d.join(disk_name(url)));
    if let Some(f) = &file
        && let Ok(b) = tokio::fs::read(f).await
    {
        touch(f);
        return Ok(b.into());
    }
    let mut headers = Vec::new();
    if !cookies.is_empty() {
        headers.push(("Referer".to_owned(), "https://www.tiktok.com/".to_owned()));
    }
    let mut d = lk_net::download(url, &headers, cookies).await?;
    if d.status != 200 {
        return Err(format!("HTTP {}", d.status));
    }
    let mut all = BytesMut::new();
    while let Some(chunk) = d.chunks.recv().await {
        all.extend_from_slice(&chunk?);
        if all.len() > MAX_BYTES {
            return Err("imagen demasiado grande".into());
        }
    }
    let all = all.freeze();
    if let Some(f) = file {
        let part = f.with_extension("part");
        if tokio::fs::write(&part, &all).await.is_ok() {
            let _ = tokio::fs::rename(&part, &f).await;
            static NEW: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
            let new = NEW.fetch_add(all.len() as u64, std::sync::atomic::Ordering::Relaxed) + all.len() as u64;
            if new >= CHECK_EVERY
                && let Some(d) = f.parent().map(Path::to_path_buf)
            {
                NEW.store(0, std::sync::atomic::Ordering::Relaxed);
                tokio::task::spawn_blocking(move || prune(&d, lk_data::cache_limit(lk_data::Cache::Images)));
            }
        }
    }
    Ok(all)
}

fn touch(f: &Path) {
    let old = |m: std::fs::Metadata| m.modified().ok()?.elapsed().ok().map(|e| e > Duration::from_secs(86400));
    if std::fs::metadata(f).ok().and_then(old) == Some(true)
        && let Ok(f) = std::fs::File::options().append(true).open(f)
    {
        let _ = f.set_modified(SystemTime::now());
    }
}

fn prune(dir: &Path, limit: u64) {
    let _ = std::fs::create_dir_all(dir);
    let Ok(list) = std::fs::read_dir(dir) else { return };
    let mut files: Vec<(SystemTime, u64, PathBuf)> = list
        .flatten()
        .filter_map(|f| {
            let m = f.metadata().ok()?;
            Some((m.modified().ok()?, m.len(), f.path()))
        })
        .collect();
    let mut total: u64 = files.iter().map(|f| f.1).sum();
    if total <= limit {
        return;
    }
    files.sort();
    for (_, size, path) in files {
        if total <= limit * 3 / 4 {
            break;
        }
        if std::fs::remove_file(path).is_ok() {
            total -= size;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cookies_solo_a_los_servidores_de_imagenes() {
        assert!(needs_cookies("https://image-va.tiktok.com/x"));
        for u in [
            "http://image-va.tiktok.com/x",
            "https://www.tiktok.com/image",
            "https://image.evil.com/a.tiktok.com",
            "https://p16-sign.tiktokcdn.com/x",
        ] {
            assert!(!needs_cookies(u), "{u}");
        }
    }

    #[test]
    fn mismo_archivo_aunque_cambie_la_firma() {
        let a = disk_name("https://p16.tiktokcdn.com/a~1.webp?x-expires=1&x-signature=z");
        assert_eq!(a, disk_name("https://p16.tiktokcdn.com/a~1.webp?x-expires=2&x-signature=y"));
        assert_ne!(disk_name("https://a.com/i?id=1"), disk_name("https://a.com/i?id=2"));
    }

    #[test]
    fn que_archivos_se_abren() {
        let ok = |u: &str| matches!(file_of(u), Some(Ok(_)));
        assert!(ok(r"C:\fotos\a.png") && ok("/home/ana/a.png") && file_of("https://a.com/x").is_none());
        for bad in [r"\\evil.com\x\a.png", "//evil.com/x/a.png", r"\/evil.com/x", r"\\.\pipe\x", r"\\?\UNC\evil.com\x"] {
            assert!(matches!(file_of(bad), Some(Err(_))), "{bad}");
        }
        let nas = r"\\nas\fotos\a.png";
        assert_eq!(file_of(&local(Path::new(nas))), Some(Ok(Path::new(nas))));
    }

    #[test]
    fn tamanos_escalonados() {
        assert_eq!((step(24.0), step(25.0), step(26.0), step(9999.0)), (24, 24, 36, 2048));
    }

    #[test]
    fn se_pide_se_ve_y_se_suelta() {
        let file = std::env::temp_dir().join("lk_ui_prueba.png");
        image::RgbaImage::new(40, 40).save(&file).unwrap();
        let ctx = Context::default();
        let images = Images::new(&ctx, None);
        let url = file.to_string_lossy().into_owned();
        let mut ok = false;
        for _ in 0..200 {
            ok = matches!(images.cover(&url, vec2(20.0, 20.0)), Img::Ready(_));
            images.end_frame();
            if ok {
                break;
            }
            std::thread::sleep(Duration::from_millis(10));
        }
        assert!(ok);
        assert_eq!(images.usage().0, 1);
        images.0.store.lock().entries.values_mut().for_each(|e| e.used -= KEEP);
        (0..3).for_each(|_| images.end_frame());
        assert_eq!(images.usage().0, 0);
        assert!(matches!(images.get("C:/no/existe.png", Fit::Full), Img::Loading));
    }

    #[test]
    fn se_van_las_mas_viejas() {
        let dir = std::env::temp_dir().join(format!("lk_ui_limite_{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        for i in 0..10u64 {
            let f = std::fs::File::create(dir.join(i.to_string())).unwrap();
            f.set_len(100).unwrap();
            f.set_modified(SystemTime::now() - Duration::from_secs(1000 - i * 10)).unwrap();
        }
        prune(&dir, 1000);
        assert_eq!(lk_data::folder_bytes(&dir), 1000);
        prune(&dir, 800);
        assert_eq!((lk_data::folder_bytes(&dir), dir.join("3").exists(), dir.join("9").exists()), (600, false, true));
        lk_data::empty_folder(&dir);
        assert_eq!(lk_data::folder_bytes(&dir), 0);
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn la_copia_mala_no_se_queda() {
        let dir = std::env::temp_dir().join(format!("lk_ui_copia_{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let url = "https://prueba.invalid/a.webp";
        let copy = dir.join(disk_name(url));
        std::fs::write(&copy, [0; 500]).unwrap();
        let images = Images::new(&Context::default(), Some(dir.clone()));
        let failed = (0..300).any(|_| {
            std::thread::sleep(Duration::from_millis(10));
            matches!(images.get(url, Fit::Full), Img::Failed)
        });
        assert!(failed && !copy.exists());
        let _ = std::fs::remove_dir_all(dir);
    }
}
