use crate::core::{CLOSED, Dm, Inner, Me};
use crate::crypto::{decrypt, sha1_hex, unhex};
use crate::event::Event;
use crate::transfers::url_key;
use crate::util::{save_file, stamp, suffix, write_file};
use crate::wire::{headers, media_request};
use bytes::Bytes;
use lk_lang::tr;
use lk_net::{Request, Result};
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime};
use tokio::sync::oneshot;

fn unreadable() -> String {
    tr!("No se pudo descifrar la foto").into()
}

#[derive(Default)]
pub(crate) struct Clips {
    waiting: HashMap<String, Vec<oneshot::Sender<Result<PathBuf>>>>,
    saving: HashSet<String>,
}

pub(crate) fn photo_suffix(data: &[u8]) -> &'static str {
    if data.starts_with(b"\x89PNG") {
        "png"
    } else if data.starts_with(b"GIF8") {
        "gif"
    } else if data.get(8..12) == Some(b"WEBP") {
        "webp"
    } else {
        "jpg"
    }
}

impl Inner {
    pub async fn fetch_photo(&self, url: &str, key: &str, bar: Option<&str>) -> Result<Bytes> {
        let bar = bar.unwrap_or(url_key(url));
        let request = media_request(&*self.account, url, &self.own(), self.transfers.reporter(bar));
        let r = self.net.send(request).await;
        self.transfers.finish(bar);
        let r = r?;
        if r.status != 200 {
            return Err(format!("HTTP {}", r.status));
        }
        if key.is_empty() {
            return if r.body.is_empty() { Err(unreadable()) } else { Ok(r.body) };
        }
        decrypt(&unhex(key), &r.body).filter(|d| !d.is_empty()).map(Bytes::from).ok_or_else(unreadable)
    }

    pub fn account_dirs(&self) -> [PathBuf; 5] {
        let cache = |name| self.dirs.cache.join(name);
        [self.dirs.data.join("backgrounds"), cache("dmmedia"), cache("clips"), cache("pasted"), cache("bubbles")]
    }

    pub fn clean_cache(&self) {
        let cache = self.dirs.cache.clone();
        lk_net::rt().spawn_blocking(move || {
            for old in ["pasted", "clips"] {
                let _ = std::fs::remove_dir_all(cache.join(old));
            }
            trim(&cache.join("dmmedia"), MONTH, lk_data::cache_limit(lk_data::Cache::Chats));
        });
    }

    async fn obtain_clip(self: &Me, conv: &str, msg_id: &str, url: &str, index: i64) -> Result<PathBuf> {
        let path = self.dirs.cache.join("clips").join(format!("{msg_id}.mp4"));
        if std::fs::metadata(&path).is_ok_and(|m| m.len() > 0) {
            return Ok(path);
        }
        let (tx, rx) = oneshot::channel();
        let first = {
            let mut clips = self.clips.lock();
            let list = clips.waiting.entry(msg_id.to_owned()).or_default();
            list.push(tx);
            list.len() == 1
        };
        if first {
            let epoch = self.epoch();
            let done = self.download_clip(conv, msg_id, url, index).await.and_then(|data| {
                if self.epoch() != epoch {
                    return Err(CLOSED.into());
                }
                if save_file(&path, &data) { Ok(path.clone()) } else { Err(tr!("No se pudo guardar el video").into()) }
            });
            for tx in self.clips.lock().waiting.remove(msg_id).unwrap_or_default() {
                let _ = tx.send(done.clone());
            }
        }
        rx.await.unwrap_or_else(|_| Err(tr!("No se pudo guardar el video").into()))
    }

    async fn download_clip(self: &Me, conv: &str, msg_id: &str, url: &str, index: i64) -> Result<Bytes> {
        let why = if url.is_empty() {
            tr!("El video ya no está disponible").to_owned()
        } else {
            match self.fetch_photo(url, "", Some(msg_id)).await {
                Ok(data) => return Ok(data),
                Err(e) => e,
            }
        };
        let cursor = if index > 0 { (index + 1).to_string() } else { String::new() };
        let page = self.history_page(conv, &cursor, 20).await.map_err(|_| why.clone())?;
        let m = page.messages.into_iter().find(|m| m.id == msg_id && !m.media.url.is_empty()).ok_or(why)?;
        let fresh = m.media.url.clone();
        self.emit(Event::MessageUpdated { conv_id: conv.to_owned(), message: Box::new(m) });
        self.fetch_photo(&fresh, "", Some(msg_id)).await
    }

    fn photo_file(&self, url: &str) -> PathBuf {
        let path = url::Url::parse(url).map(|u| percent_decoded(u.path())).unwrap_or_default();
        self.dirs.cache.join("dmmedia").join(sha1_hex(&path) + ".img")
    }
}

fn percent_decoded(path: &str) -> String {
    let b = path.as_bytes();
    let (mut out, mut p) = (Vec::with_capacity(b.len()), 0);
    while p < b.len() {
        let hex = b.get(p + 1..p + 3).filter(|_| b[p] == b'%').and_then(|h| u8::from_str_radix(std::str::from_utf8(h).ok()?, 16).ok());
        match hex {
            Some(c) => {
                out.push(c);
                p += 3;
            }
            None => {
                out.push(b[p]);
                p += 1;
            }
        }
    }
    String::from_utf8_lossy(&out).into_owned()
}

const MONTH: Duration = Duration::from_secs(30 * 86400);

fn trim(dir: &Path, age: Duration, limit: u64) {
    let _ = std::fs::create_dir_all(dir);
    let oldest = SystemTime::now() - age;
    let files = std::fs::read_dir(dir).into_iter().flatten().flatten().filter(|f| suffix(&f.path()) == "img");
    let mut kept: Vec<(SystemTime, u64, PathBuf)> =
        files.filter_map(|f| f.metadata().ok().and_then(|m| Some((m.modified().ok()?, m.len(), f.path())))).collect();
    kept.retain(|(at, _, path)| {
        let old = *at < oldest;
        if old {
            let _ = std::fs::remove_file(path);
        }
        !old
    });
    kept.sort();
    let mut total: u64 = kept.iter().map(|f| f.1).sum();
    for (_, size, path) in kept {
        if total <= limit {
            break;
        }
        if std::fs::remove_file(path).is_ok() {
            total -= size;
        }
    }
}

impl Dm {
    pub fn cache_bytes(&self) -> u64 {
        ["dmmedia", "clips"].iter().map(|d| lk_data::folder_bytes(&self.0.dirs.cache.join(d))).sum()
    }

    pub fn trim_cache(&self) {
        let dir = self.0.dirs.cache.join("dmmedia");
        lk_net::rt().spawn_blocking(move || trim(&dir, MONTH, lk_data::cache_limit(lk_data::Cache::Chats)));
    }

    pub fn clear_cache(&self) {
        ["dmmedia", "clips"].iter().for_each(|d| lk_data::empty_folder(&self.0.dirs.cache.join(d)));
    }

    pub async fn photo(&self, url: &str, key: &str) -> Result<Bytes> {
        let me = &self.0;
        let file = me.photo_file(url);
        let saved = || async { tokio::fs::read(&file).await.ok().filter(|d| !d.is_empty()).map(Bytes::from) };
        if let Some(data) = saved().await {
            return Ok(data);
        }
        let epoch = me.epoch();
        let _turn = me.photos.acquire().await;
        if let Some(data) = saved().await {
            return Ok(data);
        }
        let data = me.fetch_photo(url, key, None).await?;
        if me.epoch() == epoch {
            save_file(&file, &data);
        }
        Ok(data)
    }

    pub async fn bubble_image(&self, id: &str) -> Result<Bytes> {
        let failed = || Err(tr!("No se pudo cargar la burbuja").into());
        if id.len() != 32 || !id.bytes().all(|c| c.is_ascii_digit() || (b'a'..=b'f').contains(&c)) {
            return failed();
        }
        let file = self.0.dirs.cache.join("bubbles").join(format!("{id}.png"));
        let good = |d: &[u8]| image::guess_format(d).is_ok();
        if let Some(data) = tokio::fs::read(&file).await.ok().filter(|d| good(d)) {
            return Ok(data.into());
        }
        let _turn = self.0.photos.acquire().await;
        for host in ["lf16-effectcdn-sg", "lf19-effectcdn-sg"] {
            let request = Request {
                method: "GET",
                url: format!("https://{host}.tiktokcdn.com/obj/ies.fe.effect.alisg/{id}"),
                headers: headers(&[("Accept", "image/*")]),
                cookie: String::new(),
                body: Vec::new(),
                timeout: Duration::from_secs(30),
                progress: None,
            };
            if let Ok(r) = self.0.net.send(request).await
                && r.status == 200
                && good(&r.body)
            {
                save_file(&file, &r.body);
                return Ok(r.body);
            }
        }
        failed()
    }

    pub fn save_photo(&self, url: &str, key: &str, dir: &Path) {
        let (me, url, key, dir) = (self.0.clone(), url.to_owned(), key.to_owned(), dir.to_owned());
        self.0.spawn(async move {
            let done = me.fetch_photo(&url, &key, None).await.and_then(|data| {
                let path = dir.join(format!("foto_{}.{}", stamp(), photo_suffix(&data)));
                if write_file(&path, &data) { Ok(()) } else { Err(tr!("No se pudo escribir en %1", dir.display())) }
            });
            me.emit(Event::PhotoSaved { ok: done.is_ok(), error: done.err().unwrap_or_default() });
        });
    }

    pub fn fetch_clip(&self, conv_id: &str, msg_id: &str, url: &str, index: i64) {
        let (me, conv, msg_id, url) = (self.0.clone(), conv_id.to_owned(), msg_id.to_owned(), url.to_owned());
        self.0.spawn(async move {
            let (file, error) = match me.obtain_clip(&conv, &msg_id, &url, index).await {
                Ok(f) => (f, String::new()),
                Err(e) => (PathBuf::new(), e),
            };
            me.emit(Event::ClipReady { msg_id, file, error });
        });
    }

    pub fn save_clip(&self, conv_id: &str, msg_id: &str, url: &str, index: i64, local: Option<&Path>, dir: &Path) {
        if !self.0.clips.lock().saving.insert(msg_id.to_owned()) {
            return;
        }
        let (me, conv, id, url, dir) = (self.0.clone(), conv_id.to_owned(), msg_id.to_owned(), url.to_owned(), dir.to_owned());
        let mine = local.filter(|p| p.is_file()).map(Path::to_owned);
        self.0.spawn(async move {
            let from = match mine {
                Some(p) => Ok(p),
                None => me.obtain_clip(&conv, &id, &url, index).await,
            };
            me.clips.lock().saving.remove(&id);
            let done = match from {
                Err(e) => Err(e),
                Ok(from) => {
                    let ext = Some(suffix(&from)).filter(|s| !s.is_empty()).unwrap_or("mp4".into());
                    let to = dir.join(format!("video_{}_{}.{ext}", stamp(), id.get(id.len().saturating_sub(4)..).unwrap_or_default()));
                    let ok = tokio::fs::create_dir_all(&dir).await.is_ok() && tokio::fs::copy(from, to).await.is_ok();
                    if ok { Ok(()) } else { Err(tr!("No se pudo escribir en %1", dir.display())) }
                }
            };
            me.emit(Event::ClipSaved { ok: done.is_ok(), error: done.err().unwrap_or_default() });
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cache_recortada() {
        let dir = std::env::temp_dir().join(format!("lkdm-{}", crate::util::uuid()));
        std::fs::create_dir_all(&dir).unwrap();
        for (i, name) in ["vieja.img", "a.img", "b.img", "otra.txt"].iter().enumerate() {
            let f = std::fs::File::create(dir.join(name)).unwrap();
            f.set_len(100).unwrap();
            let days = [40, 3, 1, 90][i];
            f.set_modified(SystemTime::now() - Duration::from_secs(days * 86400)).unwrap();
        }
        trim(&dir, Duration::from_secs(30 * 86400), 150);
        let mut left: Vec<String> = std::fs::read_dir(&dir).unwrap().map(|f| f.unwrap().file_name().into_string().unwrap()).collect();
        left.sort();
        let _ = std::fs::remove_dir_all(&dir);
        assert_eq!(left, ["b.img", "otra.txt"]);
    }

    #[test]
    fn rutas_decodificadas() {
        assert_eq!(percent_decoded("/a%20b/%C3%B1%25%2"), "/a b/ñ%%2");
    }
}
