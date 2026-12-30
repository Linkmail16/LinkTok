use crate::core::Inner;
use crate::crypto::{AwsKeys, aws4, crc32, encrypt, hex, percent, sha256_hex};
use crate::json::{Js, parse as json};
use crate::pb::{Fields, Pb};
use crate::util::{aws_now, uuid};
use crate::wire::headers;
use image::codecs::gif::GifDecoder;
use image::codecs::jpeg::JpegEncoder;
use image::{AnimationDecoder, DynamicImage, ImageDecoder, ImageFormat, ImageReader};
use lk_lang::tr;
use lk_net::{Progress, Request, Result};
use serde_json::Value;
use std::collections::BTreeMap;
use std::io::Cursor;
use std::path::Path;
use std::time::Duration;

const REGION: &str = "ap-singapore-1";

#[derive(Default)]
struct Keys {
    space: String,
    host: String,
    access: String,
    token: String,
    secret: String,
}

#[derive(Debug, Default)]
pub(crate) struct Photo {
    pub data: Vec<u8>,
    pub width: u32,
    pub height: u32,
    pub uri: String,
    pub key: String,
    pub size: u64,
}

#[derive(Debug, Default)]
pub(crate) struct Video {
    pub vid: String,
    pub cover: String,
    pub codec: String,
    pub width: i32,
    pub height: i32,
    pub ms: i64,
    pub size: u64,
}

fn read_image(file: &Path) -> Result<Vec<u8>> {
    if std::fs::metadata(file).is_ok_and(|m| m.len() > 200 << 20) {
        return Err(tr!("La imagen pesa demasiado").into());
    }
    std::fs::read(file).map_err(|_| tr!("No se pudo leer la imagen").into())
}

pub(crate) fn prepare_photo(file: &Path) -> Result<Photo> {
    let unreadable = || tr!("No se pudo leer la imagen");
    let raw = read_image(file)?;
    let format = image::guess_format(&raw).map_err(|_| unreadable())?;
    let animated = || Some(GifDecoder::new(Cursor::new(&raw)).ok()?.into_frames().take(2).count() > 1);
    let photo = if format == ImageFormat::Gif && animated() == Some(true) {
        let (width, height) = GifDecoder::new(Cursor::new(&raw)).map_err(|_| unreadable())?.dimensions();
        Photo { data: raw, width, height, ..Default::default() }
    } else {
        let mut img = upright(&raw, format).ok_or_else(unreadable)?;
        let (w, h) = (img.width(), img.height());
        if w.max(h) > 2560 {
            img = fit(img);
        }
        let alpha = img.color().has_alpha() && (format != ImageFormat::Gif || img.to_rgba8().pixels().any(|p| p[3] < 255));
        let mut data = Vec::new();
        let written = if alpha {
            DynamicImage::from(img.to_rgba8()).write_to(&mut Cursor::new(&mut data), ImageFormat::Png)
        } else {
            JpegEncoder::new_with_quality(&mut data, 92).encode_image(&img.to_rgb8())
        };
        written.map_err(|_| unreadable())?;
        Photo { data, width: img.width(), height: img.height(), ..Default::default() }
    };
    if photo.data.len() > 30 * 1024 * 1024 {
        return Err(tr!("La imagen pesa demasiado").into());
    }
    Ok(photo)
}

fn fit(img: DynamicImage) -> DynamicImage {
    let (w, h) = (img.width(), img.height());
    if w.max(h) <= 2560 {
        return img;
    }
    let small = |a: u32, b: u32| ((u64::from(a) * 2560 / u64::from(b)) as u32).max(1);
    let (nw, nh) = if w >= h { (2560, small(h, w)) } else { (small(w, h), 2560) };
    img.resize_exact(nw, nh, image::imageops::FilterType::Triangle)
}

fn comment_jpeg(file: &Path) -> Result<(Vec<u8>, u32, u32)> {
    let unreadable = || tr!("No se pudo leer la imagen");
    let raw = read_image(file)?;
    let format = image::guess_format(&raw).map_err(|_| unreadable())?;
    let mut img = fit(upright(&raw, format).ok_or_else(unreadable)?);
    if img.color().has_alpha() {
        let mut back = image::RgbaImage::from_pixel(img.width(), img.height(), image::Rgba([255; 4]));
        image::imageops::overlay(&mut back, &img.to_rgba8(), 0, 0);
        img = back.into();
    }
    let mut data = Vec::new();
    JpegEncoder::new_with_quality(&mut data, 92).encode_image(&img.to_rgb8()).map_err(|_| unreadable())?;
    Ok((data, img.width(), img.height()))
}

fn square_jpeg(file: &Path) -> Result<Vec<u8>> {
    let unreadable = || tr!("No se pudo leer la imagen");
    let raw = read_image(file)?;
    let format = image::guess_format(&raw).map_err(|_| unreadable())?;
    let mut img = upright(&raw, format).ok_or_else(unreadable)?;
    let side = img.width().min(img.height());
    img = img.crop_imm((img.width() - side) / 2, (img.height() - side) / 2, side, side);
    if side > 1080 {
        img = img.resize_exact(1080, 1080, image::imageops::FilterType::Triangle);
    }
    let mut data = Vec::new();
    JpegEncoder::new_with_quality(&mut data, 92).encode_image(&img.to_rgb8()).map_err(|_| unreadable())?;
    Ok(data)
}

fn upright(raw: &[u8], format: ImageFormat) -> Option<DynamicImage> {
    let mut decoder = ImageReader::with_format(Cursor::new(raw), format).into_decoder().ok()?;
    let turn = decoder.orientation().unwrap_or(image::metadata::Orientation::NoTransforms);
    let mut img = DynamicImage::from_decoder(decoder).ok()?;
    img.apply_orientation(turn);
    Some(img)
}

fn signed_request(
    k: &Keys,
    service: &str,
    method: &'static str,
    query: &BTreeMap<&str, String>,
    body: Vec<u8>,
    ua: &str,
    now: &str,
) -> Request {
    let qs = query.iter().map(|(n, v)| format!("{n}={}", percent(v))).collect::<Vec<_>>().join("&");
    let mut signed = BTreeMap::from([("x-amz-date", now.to_owned()), ("x-amz-security-token", k.token.clone())]);
    if !body.is_empty() {
        signed.insert("x-amz-content-sha256", sha256_hex(&body));
    }
    let keys = AwsKeys { access: &k.access, secret: &k.secret, region: REGION, service };
    let auth = aws4(&keys, method, &qs, &signed, &body, now);
    let mut all: Vec<(String, String)> = signed.into_iter().map(|(n, v)| (n.to_owned(), v)).collect();
    all.extend(headers(&[
        ("Authorization", &auth),
        ("User-Agent", ua),
        ("Origin", "https://www.tiktok.com"),
        ("Referer", "https://www.tiktok.com/"),
    ]));
    Request {
        method,
        url: format!("https://{}/?{qs}", k.host),
        headers: all,
        cookie: String::new(),
        body,
        timeout: Duration::from_secs(30),
        progress: None,
    }
}

impl Inner {
    async fn upload_keys(&self, kind: u64) -> Result<Keys> {
        let body = self.im_read("/v1/media/upload_config", 2059, 0, Pb::new()).await?;
        let f = Fields::parse(&body);
        f.all(1)
            .map(Fields::parse)
            .filter(|c| c.varint(1) == kind)
            .last()
            .map(|c| Keys { space: c.str(2), host: c.str(3), access: c.str(6), token: c.str(7), secret: c.str(8) })
            .filter(|k| !k.host.is_empty())
            .ok_or_else(|| tr!("TikTok no deja subir archivos con esta cuenta").into())
    }

    async fn signed_call(
        &self,
        k: &Keys,
        service: &str,
        method: &'static str,
        query: &BTreeMap<&str, String>,
        body: Vec<u8>,
    ) -> Result<Value> {
        let r = self.net.send(signed_request(k, service, method, query, body, &self.account.user_agent(), &aws_now())).await?;
        let result = json(&r.body)["Result"].take();
        let empty = result.as_object().is_none_or(serde_json::Map::is_empty);
        if r.status != 200 || empty { Err(tr!("TikTok no aceptó el archivo (HTTP %1)", r.status)) } else { Ok(result) }
    }

    async fn store_file(&self, host: &str, store: &Value, data: Vec<u8>, progress: Option<Progress>) -> Result<()> {
        let request = Request {
            method: "POST",
            url: format!("https://{host}/upload/v1/{}", store["StoreUri"].text()),
            headers: headers(&[
                ("Authorization", &store["Auth"].text()),
                ("Content-CRC32", &format!("{:08x}", crc32(&data))),
                ("Content-Type", "application/octet-stream"),
                ("User-Agent", &self.account.user_agent()),
                ("Origin", "https://www.tiktok.com"),
                ("Referer", "https://www.tiktok.com/"),
            ]),
            cookie: String::new(),
            body: data,
            timeout: Duration::from_secs(600),
            progress,
        };
        let r = self.net.send(request).await?;
        if r.status == 200 && json(&r.body)["code"].int(0) == 2000 {
            Ok(())
        } else {
            Err(tr!("No se pudo subir el archivo (HTTP %1)", r.status))
        }
    }

    pub async fn upload_photo(&self, file: &Path, progress_key: &str) -> Result<Photo> {
        let keys = self.upload_keys(1).await?;
        let file = file.to_owned();
        let secret: [u8; 32] = rand::random();
        let made = tokio::task::spawn_blocking(move || {
            let p = prepare_photo(&file)?;
            let sealed = encrypt(&secret, &rand::random(), &p.data).ok_or_else(|| tr!("No se pudo cifrar la foto"))?;
            Ok::<_, String>((p, sealed))
        });
        let (mut p, sealed) = made.await.map_err(|_| tr!("No se pudo leer la imagen"))??;
        p.size = sealed.len() as u64;
        let done = self.store_photo(&keys, sealed, self.transfers.reporter(progress_key)).await;
        self.transfers.finish(progress_key);
        p.uri = done?;
        p.key = hex(&secret);
        Ok(p)
    }

    async fn group_photo_keys(&self) -> Result<Keys> {
        const URL: &str = "https://api16-normal-c-useast1a.tiktokv.com/tiktok/v1/im/upload_config";
        let o = self.account.signed_json("GET", URL, &[("upload_scene", "5".into())], "https://www.tiktok.com/messages").await?;
        let (c, t) = (&o["image_upload_config"], &o["image_upload_config"]["auth_token"]);
        if c["service_id"].text().is_empty() {
            return Err(tr!("TikTok no deja subir la foto con esta cuenta").into());
        }
        Ok(Keys {
            space: c["service_id"].text(),
            host: c["host"].text(),
            access: t["access_key_id"].text(),
            token: t["session_token"].text(),
            secret: t["secret_access_key"].text(),
        })
    }

    pub async fn upload_group_photo(&self, file: &Path) -> Result<String> {
        let file = file.to_owned();
        let data = tokio::task::spawn_blocking(move || square_jpeg(&file)).await.map_err(|_| tr!("No se pudo leer la imagen"))??;
        let keys = self.group_photo_keys().await?;
        self.store_photo(&keys, data, None).await
    }

    async fn comment_photo_keys(&self) -> Result<Keys> {
        const URL: &str = "https://api16-normal-c-useast1a.tiktokv.com/aweme/v2/comment/upload/auth/";
        let q = [("aid", "1233".into()), ("content_type", "0".into())];
        let o = self.account.signed_json("POST", URL, &q, "https://www.tiktok.com/").await?;
        let k = Keys {
            space: o["service_id"].text(),
            host: o["upload_domain"].text(),
            access: o["access_key"].text(),
            token: o["session_token"].text(),
            secret: o["secret_key"].text(),
        };
        if k.space.is_empty() || k.host.is_empty() || k.secret.is_empty() {
            return Err(tr!("TikTok no deja subir la foto con esta cuenta").into());
        }
        Ok(k)
    }

    async fn store_photo(&self, k: &Keys, data: Vec<u8>, progress: Option<Progress>) -> Result<String> {
        let base = BTreeMap::from([("Version", "2018-08-01".to_owned()), ("ServiceId", k.space.clone())]);
        let mut apply = base.clone();
        apply.extend([("Action", "ApplyImageUpload".to_owned()), ("FileSize", data.len().to_string()), ("s", nonce())]);
        let address = self.signed_call(k, "imagex", "GET", &apply, Vec::new()).await?["UploadAddress"].take();
        let store = &address["StoreInfos"][0];
        let (host, uri) = (address["UploadHosts"][0].text(), store["StoreUri"].text());
        if host.is_empty() || uri.is_empty() {
            return Err(tr!("TikTok no dijo dónde subir la foto").into());
        }
        self.store_file(&host, store, data, progress).await?;
        let mut commit = base;
        commit.insert("Action", "CommitImageUpload".into());
        let body = serde_json::json!({ "SessionKey": address["SessionKey"] }).to_string().into_bytes();
        self.signed_call(k, "imagex", "POST", &commit, body).await?;
        Ok(uri)
    }

    pub async fn upload_video(&self, file: &Path, progress_key: &str) -> Result<Video> {
        let keys = self.upload_keys(2).await?;
        let size = tokio::fs::metadata(file).await.map_or(0, |m| m.len());
        if size > 200 * 1024 * 1024 {
            return Err(tr!("El video pesa más de 200 MB").into());
        }
        let data = tokio::fs::read(file).await.ok().filter(|d| !d.is_empty()).ok_or_else(|| tr!("No se pudo leer el video"))?;
        let done = self.store_video(&keys, data, self.transfers.reporter(progress_key)).await;
        self.transfers.finish(progress_key);
        done
    }

    async fn store_video(&self, k: &Keys, data: Vec<u8>, progress: Option<Progress>) -> Result<Video> {
        let size = data.len() as u64;
        let base = BTreeMap::from([("Version", "2020-11-19".to_owned()), ("SpaceName", k.space.clone())]);
        let mut apply = base.clone();
        apply.extend([
            ("Action", "ApplyUploadInner".to_owned()),
            ("FileType", "video".into()),
            ("IsInner", "1".into()),
            ("FileSize", size.to_string()),
            ("s", nonce()),
        ]);
        let node = self.signed_call(k, "vod", "GET", &apply, Vec::new()).await?["InnerUploadAddress"]["UploadNodes"][0].take();
        let (host, store) = (node["UploadHost"].text(), &node["StoreInfos"][0]);
        if host.is_empty() || store.is_null() {
            return Err(tr!("TikTok no dijo dónde subir el video").into());
        }
        self.store_file(&host, store, data, progress).await?;
        let mut commit = base;
        commit.insert("Action", "CommitUploadInner".into());
        let body = serde_json::json!({
            "SessionKey": node["SessionKey"],
            "Functions": [{ "name": "Snapshot", "input": { "SnapshotTime": 0, "SkipBlackDetect": true } }],
        });
        let r = self.signed_call(k, "vod", "POST", &commit, body.to_string().into_bytes()).await?["Results"][0].take();
        let meta = &r["VideoMeta"];
        let v = Video {
            vid: r["Vid"].text(),
            cover: r["PosterUri"].text(),
            codec: meta["Codec"].text(),
            width: meta["Width"].num() as i32,
            height: meta["Height"].num() as i32,
            ms: (meta["Duration"].num() * 1000.0) as i64,
            size,
        };
        if meta["FileType"] != "video" || v.vid.is_empty() || v.cover.is_empty() {
            return Err(tr!("TikTok no reconoce el video: tiene que ser MP4 (H.264)").into());
        }
        Ok(v)
    }
}

impl crate::Dm {
    pub async fn upload_comment_photo(&self, file: &Path) -> Result<(&'static str, Value)> {
        let file = file.to_owned();
        let made = tokio::task::spawn_blocking(move || comment_jpeg(&file)).await;
        let (data, width, height) = made.map_err(|_| tr!("No se pudo leer la imagen"))??;
        let keys = self.0.comment_photo_keys().await?;
        let uri = self.0.store_photo(&keys, data, None).await?;
        Ok(("image_extra", serde_json::json!([{ "uri": uri, "width": width, "height": height, "format": "jpeg", "source": 0 }])))
    }

    #[doc(hidden)]
    pub async fn can_upload_group_photo(&self) -> Result<()> {
        self.0
            .group_photo_keys()
            .await
            .and_then(|k| if k.host.is_empty() || k.secret.is_empty() { Err("faltan datos".into()) } else { Ok(()) })
    }
}

fn nonce() -> String {
    uuid().replace('-', "")[..10].to_owned()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp(name: &str, img: &DynamicImage, f: ImageFormat) -> std::path::PathBuf {
        let p = std::env::temp_dir().join(format!("lkdm-{}-{name}", uuid()));
        img.save_with_format(&p, f).unwrap();
        p
    }

    #[test]
    fn fotos_preparadas() {
        let wide = temp("a.png", &DynamicImage::new_rgb8(3001, 1000), ImageFormat::Png);
        let p = prepare_photo(&wide).unwrap();
        assert_eq!((p.width, p.height, image::guess_format(&p.data).unwrap()), (2560, 853, ImageFormat::Jpeg));
        let clear = temp("b.png", &DynamicImage::new_rgba8(40, 30), ImageFormat::Png);
        let p = prepare_photo(&clear).unwrap();
        assert_eq!((p.width, p.height, image::guess_format(&p.data).unwrap()), (40, 30, ImageFormat::Png));
        let text = std::env::temp_dir().join(format!("lkdm-{}.jpg", uuid()));
        std::fs::write(&text, "no soy una foto").unwrap();
        assert!(prepare_photo(&text).is_err() && square_jpeg(&text).is_err());
        let side = |f: &Path| image::load_from_memory(&square_jpeg(f).unwrap()).map(|i| (i.width(), i.height())).unwrap();
        assert_eq!((side(&wide), side(&clear)), ((1000, 1000), (30, 30)));
        std::fs::File::create(&text).unwrap().set_len(201 << 20).unwrap();
        assert_eq!(prepare_photo(&text).unwrap_err(), tr!("La imagen pesa demasiado"));
        for f in [wide, clear, text] {
            let _ = std::fs::remove_file(f);
        }
    }

    #[test]
    fn foto_de_un_comentario() {
        let clear = DynamicImage::from(image::RgbaImage::from_pixel(3000, 1500, image::Rgba([255, 0, 0, 0])));
        let file = temp("comentario.png", &clear, ImageFormat::Png);
        let (data, w, h) = comment_jpeg(&file).unwrap();
        assert_eq!((w, h, image::guess_format(&data).unwrap()), (2560, 1280, ImageFormat::Jpeg));
        assert!(image::load_from_memory(&data).unwrap().to_rgb8().get_pixel(9, 9).0.iter().all(|c| *c > 250));
        let _ = std::fs::remove_file(file);
    }

    #[test]
    fn firmas_como_en_cpp() {
        let all = json(include_bytes!("../tests/datos/esperado.json"));
        let mut n = 0;
        for u in all["steps"].list().iter().flat_map(|s| s["subidas"].list()) {
            let (h, url) = (&u["headers"], u["url"].text());
            if !h.has("x-amz-date") {
                continue;
            }
            let group = h["x-amz-security-token"] == "t2";
            let (host, qs) = url.strip_prefix("https://").unwrap().split_once("/?").unwrap();
            let k = Keys {
                host: host.into(),
                token: h["x-amz-security-token"].text(),
                access: if group { "AK2" } else { "AKPRUEBA" }.into(),
                secret: if group { "s2" } else { "secreto" }.into(),
                space: String::new(),
            };
            let query: BTreeMap<&str, String> = qs.split('&').filter_map(|p| p.split_once('=')).map(|(k, v)| (k, v.to_owned())).collect();
            let service = if h["Authorization"].text().contains("/vod/") { "vod" } else { "imagex" };
            let method = if u["method"] == "POST" { "POST" } else { "GET" };
            let r = signed_request(&k, service, method, &query, u["body"].text().into_bytes(), "", &h["x-amz-date"].text());
            assert_eq!(r.url, url);
            for (name, value) in r.headers.iter().filter(|x| x.0 != "User-Agent") {
                assert_eq!(h[name.as_str()], *value, "{name}");
            }
            n += 1;
        }
        assert!(n >= 7, "{n}");
    }

    #[test]
    fn foto_girada_por_exif() {
        let mut jpg = Vec::new();
        JpegEncoder::new_with_quality(&mut jpg, 90).encode_image(&image::RgbImage::new(60, 40)).unwrap();
        let exif = [b"\xff\xe1\x00\x22Exif\0\0MM\0*\0\0\0\x08\0\x01".as_slice(), b"\x01\x12\0\x03\0\0\0\x01\0\x06\0\0\0\0\0\0"].concat();
        jpg.splice(2..2, exif);
        let file = std::env::temp_dir().join(format!("lkdm-{}.jpg", uuid()));
        std::fs::write(&file, &jpg).unwrap();
        let p = prepare_photo(&file).unwrap();
        let _ = std::fs::remove_file(file);
        assert_eq!((p.width, p.height), (40, 60));
        assert!(!p.data.windows(4).any(|w| w == b"Exif"));
    }
}
