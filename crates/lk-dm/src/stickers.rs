use crate::core::{Dm, Inner, Me};
use crate::event::Event;
use crate::json::{Js, parse as json};
use crate::pb::{Fields, Pb};
use crate::util::{now_ms, save_file};
use crate::wire::headers;
use base64::Engine;
use base64::engine::general_purpose::STANDARD as B64;
use lk_lang::tr;
use lk_net::{Request, Result};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::collections::{HashMap, HashSet};
use std::path::PathBuf;
use std::sync::LazyLock;
use std::sync::atomic::Ordering::SeqCst;
use std::time::Duration;

const RECENT: &str = "dm/recentStickers";
const MAX_RECENT: usize = 24;
const PACKS: [(u64, i32); 16] = [
    (1405440006, 300),
    (5591074308, 480),
    (161284611, 300),
    (599040259, 300),
    (133632003, 300),
    (20218434052, 6048),
    (600576003, 300),
    (9970224388, 534),
    (1847816454, 600),
    (1953810947, 300),
    (1916928004, 600),
    (1953792003, 600),
    (1953832195, 300),
    (1953804547, 300),
    (583680003, 300),
    (161280259, 300),
];
const PACKS_URL: &str = "https://api16-normal-c-useast1a.tiktokv.com/tiktok/v1/im/sticker/set/details";
const FAVORITES_URL: &str = "https://api16-normal-c-useast1a.tiktokv.com/tiktok/v2/im/sticker/favorites";
const FRESH_MS: i64 = 24 * 3_600_000;
const RETRY_MS: i64 = 60_000;
fn unsavable() -> String {
    tr!("Este sticker no se puede guardar").into()
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Sticker {
    pub id: String,
    #[serde(rename = "type")]
    pub kind: i32,
    pub creator: String,
    pub set: String,
    pub uri: String,
    pub w: i32,
    pub h: i32,
    pub reco: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub url: String,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct StickerItem {
    pub id: String,
    pub image: String,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct StickerSet {
    pub id: String,
    pub name: String,
    pub icon: &'static str,
    pub icon_url: String,
    pub stickers: Vec<StickerItem>,
}

#[derive(Clone, Debug, Default, PartialEq, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct BubbleStyle {
    pub id: String,
    pub name: String,
    pub group: String,
    pub image: String,
    pub thumb: String,
    pub w: f32,
    pub h: f32,
    pub flex: Vec<f32>,
    pub pad: Vec<f32>,
    pub color: String,
    pub no_flip: bool,
    pub end: String,
}

pub fn bubble_styles() -> &'static [BubbleStyle] {
    static ALL: LazyLock<Vec<BubbleStyle>> = LazyLock::new(|| {
        serde_json::from_str(include_str!("../assets/bubbles.json")).inspect_err(|e| log::warn!("dm: burbujas: {e}")).unwrap_or_default()
    });
    &ALL
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
struct Pack {
    id: String,
    name: String,
    icon: String,
    stickers: Vec<Sticker>,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(default)]
struct Online {
    at: i64,
    packs: Vec<Pack>,
    favorites: HashMap<String, Vec<Sticker>>,
}

#[derive(Default)]
pub(crate) struct Favorites {
    online: Online,
    all: Value,
    read: bool,
    loading: HashSet<String>,
    asked: i64,
}

fn recents(mine: &Value) -> impl Iterator<Item = Sticker> + use<> {
    let list = mine["recent"].list().to_vec();
    list.into_iter().filter_map(|v| serde_json::from_value(v).ok())
}

fn address(image: &Value) -> String {
    image["url_list"].list().iter().filter_map(Value::as_str).find(|u| u.starts_with("https://")).unwrap_or_default().into()
}

fn pack_from(set: &Value) -> Option<Pack> {
    let meta = &set["sticker_set_metadata"];
    let id = meta["id"].any();
    let side = PACKS.iter().find(|(p, _)| p.to_string() == id).map_or(300, |(_, side)| *side);
    let best = |urls: &Value| {
        ["mid_resolution_url", "high_resolution_url", "low_resolution_url"]
            .iter()
            .map(|k| (urls[k]["uri"].text(), address(&urls[k])))
            .find(|(_, a)| !a.is_empty())
    };
    let stickers: Vec<Sticker> = set["stickers"]
        .list()
        .iter()
        .filter_map(|s| {
            let (uri, url) = best(&s["animated_urls"]).or_else(|| best(&s["static_urls"]))?;
            let x = Sticker {
                id: s["id"].any(),
                kind: s["sticker_type"].int(0),
                creator: s["creator_uid"].any(),
                set: id.clone(),
                uri,
                w: side,
                h: side,
                reco: String::new(),
                url,
            };
            (valid(&x.id) && !x.uri.is_empty()).then_some(x)
        })
        .collect();
    (!stickers.is_empty()).then(|| Pack { name: meta["name"].text(), icon: best(&meta["icon_url"]).unwrap_or_default().1, id, stickers })
}

fn favorite_from(s: &Value) -> Option<Sticker> {
    let (base, image) = (&s["base"], &s["base"]["image"]);
    let x = Sticker {
        id: base["id"].any(),
        kind: base["sticker_type"].int(0),
        creator: s["sticker_creator_info"]["creator_id"].any(),
        set: s["set_id"].any(),
        uri: image["uri"].text(),
        w: image["width"].int(0),
        h: image["height"].int(0),
        reco: base["third_party_str_id"].text(),
        url: address(image),
    };
    (valid(&x.id) && !x.uri.is_empty() && !x.url.is_empty()).then_some(x)
}

fn valid(id: &str) -> bool {
    (1..=20).contains(&id.len()) && !id.starts_with('0') && id.bytes().all(|c| c.is_ascii_digit())
}

pub fn sticker_from_card(card: &str) -> Option<Sticker> {
    let raw = B64.decode(card.split_once(':')?.1).ok()?;
    let f = Fields::parse(&raw);
    let (image, meta) = (f.sub(1), f.at(&[200, 1]));
    let size = image.sub(5);
    let get = |k: &str| meta.ext(2, k);
    let s = Sticker {
        id: get("a:sticker_id"),
        kind: get("a:sticker_type").parse().unwrap_or(0),
        creator: get("a:sticker_creator_user_id"),
        set: get("a:sticker_set_id"),
        uri: image.str(1),
        w: size.varint(1) as i32,
        h: size.varint(2) as i32,
        reco: get("a:typing_reco_id"),
        url: Some(image.str(2)).filter(|u| crate::message::is_web(u)).unwrap_or_default(),
    };
    (valid(&s.id) && !s.uri.is_empty()).then_some(s)
}

fn card(x: &Sticker) -> Pb {
    let size = Pb::new().varint(1, x.w as u64).varint(2, x.h as u64);
    let mut meta = Pb::new()
        .str(1, "")
        .kv(2, "a:sticker_id", &x.id)
        .kv(2, "a:sticker_set_id", if x.set.is_empty() { "0" } else { &x.set })
        .kv(2, "a:sticker_creator_user_id", &x.creator)
        .kv(2, "a:sticker_type", &x.kind.to_string())
        .kv(2, "a:sticker_title", "");
    if x.kind == 14 {
        meta = meta.kv(2, "a:typing_reco_id", &x.reco).kv(2, "a:typing_reco_algo_et_id", "0");
    }
    Pb::new()
        .bytes(1, Pb::new().str(1, &x.uri).bytes(5, size).varint(7, 0))
        .bytes(2, Pb::new().text(1, "Enviaste un sticker").text(2, "envió un sticker").text(3, "[sticker]"))
        .bytes(4, Pb::new().varint(1, 0).str(2, ""))
        .bytes(200, Pb::new().bytes(1, meta))
}

fn comment_info(x: &Sticker) -> Value {
    let mut o = json!({
        "id": x.id, "uri": x.uri, "url": x.url, "width": x.w, "height": x.h, "sticker_type": x.kind, "creator_name": "",
        "recommend_sub_type": 0,
    });
    if let Some(set) = x.set.parse::<u64>().ok().filter(|s| *s > 0) {
        o["source_sticker_set_id"] = set.into();
    }
    o
}

fn strings(v: &Value) -> Vec<String> {
    v.list().iter().map(Js::text).collect()
}

impl Inner {
    fn own_stickers(&self) -> PathBuf {
        self.dirs.data.join("stickers")
    }

    fn sticker_file(&self, id: &str) -> PathBuf {
        self.own_stickers().join(format!("{id}.webp"))
    }

    fn recent_file(&self, id: &str) -> PathBuf {
        self.dirs.cache.join("recent_stickers").join(format!("{id}.webp"))
    }

    fn online_file(&self) -> PathBuf {
        self.dirs.cache.join("stickers.json")
    }

    fn load(&self, f: &mut Favorites) {
        if !f.read {
            f.read = true;
            let file = self.own_stickers().join("favorites.json");
            f.all = std::fs::read(&file).map(|b| json(&b)).unwrap_or_default();
            if !f.all.is_object() && file.exists() {
                log::warn!("dm: favorites.json está dañado");
                let _ = std::fs::rename(&file, file.with_extension("json.mal"));
            }
            f.online = std::fs::read(self.online_file()).ok().and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_default();
        }
    }

    pub fn forget_stickers(&self) {
        *self.favorites.lock() = Favorites::default();
        let _ = std::fs::remove_file(self.online_file());
    }

    fn sticker_image(&self, f: &Favorites, x: &Sticker) -> String {
        let files = [self.sticker_file(&x.id), self.recent_file(&x.id)];
        if let Some(file) = files.iter().find(|f| f.exists()) {
            return file.to_string_lossy().into();
        }
        if crate::message::is_web(&x.url) {
            return x.url.clone();
        }
        let known = f.online.packs.iter().flat_map(|p| &p.stickers).chain(f.online.favorites.values().flatten());
        known.into_iter().find(|s| s.id == x.id).map(|s| s.url.clone()).unwrap_or_default()
    }

    fn refresh_stickers(self: &Me, f: &mut Favorites, own: &str) {
        self.load(f);
        let now = now_ms();
        let fresh = now - f.online.at < FRESH_MS && !f.online.packs.is_empty() && f.online.favorites.contains_key(own);
        if own.is_empty() || fresh || now - f.asked < RETRY_MS {
            return;
        }
        f.asked = now;
        self.spawn(self.clone().fetch_stickers(own.to_owned()));
    }

    async fn sticker_json(&self, url: &str, extra: &[(&str, String)]) -> Result<Value> {
        let mut q = vec![("aid", "1233".to_owned())];
        q.extend_from_slice(extra);
        let o = self.account.signed_json("GET", url, &q, "https://www.tiktok.com/").await?;
        if o["status_code"].int(-1) == 0 { Ok(o) } else { Err(o["status_msg"].text()) }
    }

    async fn fetch_stickers(self: Me, own: String) {
        let ids = PACKS.map(|(id, _)| id.to_string()).join("%2C");
        let packs = self.sticker_json(PACKS_URL, &[("sticker_set_ids", format!("%5B{ids}%5D"))]).await;
        let favorites = self.fetch_favorites().await;
        if own != self.own() {
            return;
        }
        {
            let f = &mut *self.favorites.lock();
            match packs {
                Ok(o) => {
                    f.online.packs = o["sticker_sets"].list().iter().filter_map(pack_from).collect();
                    f.online.at = now_ms();
                }
                Err(e) => log::warn!("dm: paquetes de stickers: {e}"),
            }
            f.online.favorites.retain(|uid, _| *uid == own);
            match favorites {
                Ok(l) => drop(f.online.favorites.insert(own, l)),
                Err(e) => log::warn!("dm: stickers favoritos: {e}"),
            }
            save_file(&self.online_file(), &serde_json::to_vec(&f.online).unwrap_or_default());
        }
        self.stickers_rev.fetch_add(1, SeqCst);
        self.emit(Event::StickersChanged);
    }

    async fn fetch_favorites(&self) -> Result<Vec<Sticker>> {
        let (mut out, mut cursor) = (Vec::new(), "0".to_owned());
        for _ in 0..10 {
            let q = [("cursor", cursor.clone()), ("count", "50".into()), ("in_house_tenor", "true".into()), ("source", "1".into())];
            let o = self.sticker_json(FAVORITES_URL, &q).await?;
            out.extend(o["stickers"].list().iter().filter_map(favorite_from));
            let next = o["cursor"].any();
            if !o["has_more"].flag() || next == cursor {
                break;
            }
            cursor = next;
        }
        Ok(out)
    }

    fn favorite_stickers(&self, f: &mut Favorites, own: &str) -> Vec<Sticker> {
        self.load(f);
        let mine = &f.all[own];
        let list = |v: &Value| serde_json::from_value::<Sticker>(v.clone()).ok();
        let mut out: Vec<Sticker> = mine["list"].list().iter().filter_map(list).collect();
        let removed = strings(&mine["removed"]);
        let seen: HashSet<String> = out.iter().map(|s| s.id.clone()).chain(removed).collect();
        out.extend(f.online.favorites.get(own).into_iter().flatten().filter(|s| !seen.contains(&s.id)).cloned());
        out
    }

    fn set_favorites(&self, f: &mut Favorites, own: &str, list: Vec<Value>, removed: Vec<String>) {
        self.save_stickers(f, own, json!({ "list": list, "removed": removed, "recent": f.all[own]["recent"] }));
    }

    fn save_stickers(&self, f: &mut Favorites, own: &str, mine: Value) {
        if !f.all.is_object() {
            f.all = json!({});
        }
        f.all[own] = mine;
        save_file(&self.own_stickers().join("favorites.json"), &serde_json::to_vec_pretty(&f.all).unwrap_or_default());
        self.stickers_rev.fetch_add(1, SeqCst);
        self.emit(Event::StickersChanged);
    }

    fn find_sticker(&self, f: &mut Favorites, own: &str, id: &str) -> Option<Sticker> {
        if let Some(s) = self.favorite_stickers(f, own).into_iter().find(|s| s.id == id) {
            return Some(s);
        }
        let pack = f.online.packs.iter().flat_map(|p| &p.stickers).find(|s| s.id == id).cloned();
        pack.or_else(|| recents(&f.all[own]).find(|s| s.id == id))
    }

    fn remember_sticker(self: &Me, x: &Sticker) {
        let own = self.own();
        if own.is_empty() {
            return;
        }
        let mut ids = self.settings.list(RECENT);
        ids.retain(|id| *id != x.id);
        ids.insert(0, x.id.clone());
        let old = ids.split_off(ids.len().min(MAX_RECENT));
        self.settings.set_list(RECENT, &ids);
        old.iter().for_each(|id| _ = std::fs::remove_file(self.recent_file(id)));
        let mut f = self.favorites.lock();
        self.load(&mut f);
        let known = recents(&f.all[&own]).find(|s| s.id == x.id && x.url.is_empty()).unwrap_or_else(|| x.clone());
        let mut list = vec![known.clone()];
        list.extend(recents(&f.all[&own]).filter(|s| s.id != x.id).take(MAX_RECENT - 1));
        let mine = json!({ "list": f.all[&own]["list"].list(), "removed": f.all[&own]["removed"].list(), "recent": list });
        self.save_stickers(&mut f, &own, mine);
        let missing = !self.sticker_file(&x.id).exists() && !self.recent_file(&x.id).exists();
        if missing && known.url.starts_with("https://") {
            self.spawn(self.clone().keep_recent(known));
        }
    }

    async fn keep_recent(self: Me, x: Sticker) {
        if let Some(image) = self.sticker_bytes(x.url).await
            && save_file(&self.recent_file(&x.id), &image)
        {
            self.stickers_rev.fetch_add(1, SeqCst);
            self.emit(Event::StickersChanged);
        }
    }

    fn add_favorite(&self, own: &str, x: &Sticker) {
        let mut f = self.favorites.lock();
        self.load(&mut f);
        let mut list = f.all[own]["list"].list().to_vec();
        let gone = strings(&f.all[own]["removed"]).into_iter().filter(|id| *id != x.id).collect();
        list.insert(0, serde_json::to_value(Sticker { url: String::new(), ..x.clone() }).unwrap_or_default());
        self.set_favorites(&mut f, own, list, gone);
        drop(f);
        self.favorite_result(Ok(true));
    }

    fn favorite_result(&self, done: Result<bool>) {
        self.emit(Event::FavoriteStickerResult { added: done == Ok(true), error: done.err().unwrap_or_default() });
    }

    async fn sticker_bytes(&self, url: String) -> Option<Vec<u8>> {
        let request = Request {
            method: "GET",
            url,
            headers: headers(&[("User-Agent", &self.account.user_agent())]),
            cookie: String::new(),
            body: Vec::new(),
            timeout: Duration::from_secs(20),
            progress: None,
        };
        let r = self.net.send(request).await;
        let good = r.ok().filter(|r| r.status == 200 && r.body.len() <= 15 << 20 && image::guess_format(&r.body).is_ok());
        good.map(|r| r.body.to_vec())
    }

    async fn download_sticker(self: Me, own: String, x: Sticker, url: String) {
        let image = self.sticker_bytes(url).await;
        self.favorites.lock().loading.remove(&x.id);
        let Some(image) = image else { return self.favorite_result(Err(tr!("No se pudo bajar el sticker").into())) };
        if own != self.own() || self.is_favorite(&x.id) {
            return;
        }
        if !save_file(&self.sticker_file(&x.id), &image) {
            return self.favorite_result(Err(tr!("No se pudo guardar el sticker").into()));
        }
        self.add_favorite(&own, &x);
    }

    fn is_favorite(&self, id: &str) -> bool {
        self.favorite_stickers(&mut self.favorites.lock(), &self.own()).iter().any(|s| s.id == id)
    }
}

impl Dm {
    pub fn bubble_styles(&self) -> &'static [BubbleStyle] {
        bubble_styles()
    }

    pub fn sticker_from_card(&self, card: &str) -> Option<Sticker> {
        sticker_from_card(card)
    }

    pub fn is_favorite_sticker(&self, id: &str) -> bool {
        self.0.is_favorite(id)
    }

    pub fn sticker_sets(&self) -> Vec<StickerSet> {
        let me = &self.0;
        let own = me.own();
        let f = &mut *me.favorites.lock();
        me.refresh_stickers(f, &own);
        let item = |f: &Favorites, s: &Sticker| StickerItem { id: s.id.clone(), image: me.sticker_image(f, s) };
        let favorites = me.favorite_stickers(f, &own).iter().map(|s| item(f, s)).collect();
        let recent: Vec<Sticker> = me.settings.list(RECENT).iter().filter_map(|id| me.find_sticker(f, &own, id)).collect();
        let recent = recent.iter().map(|s| item(f, s)).filter(|i| !i.image.is_empty()).collect();
        let named =
            |id: &str, name: &str, icon, stickers| StickerSet { id: id.into(), name: name.into(), icon, stickers, ..Default::default() };
        let mut out = vec![named("recent", tr!("Recientes"), "clock", recent), named("favorites", tr!("Favoritos"), "star", favorites)];
        for p in &f.online.packs {
            let stickers = p.stickers.iter().map(|s| item(f, s)).collect();
            out.push(StickerSet { icon_url: p.icon.clone(), ..named(&p.id, &p.name, "", stickers) });
        }
        out.retain(|s| !s.stickers.is_empty());
        out
    }

    pub fn sticker(&self, id: &str) -> Option<(Sticker, String)> {
        let me = &self.0;
        let f = &mut *me.favorites.lock();
        let x = me.find_sticker(f, &me.own(), id)?;
        let image = me.sticker_image(f, &x);
        Some((x, image))
    }

    pub fn comment_sticker(&self, x: &Sticker) -> Result<(&'static str, Value)> {
        if !valid(&x.id) || x.uri.is_empty() {
            return Err(tr!("Sticker desconocido").into());
        }
        self.0.remember_sticker(x);
        Ok(("sticker_info", comment_info(x)))
    }

    pub fn send_sticker_id(&self, conv_id: &str, id: &str, reply_to: Option<&crate::Message>) -> String {
        let me = &self.0;
        let found = me.find_sticker(&mut me.favorites.lock(), &me.own(), id);
        let Some(x) = found else { return me.send_failed(conv_id, self.new_client_id(), tr!("Sticker desconocido")) };
        self.send_sticker_data(conv_id, &x, reply_to)
    }

    pub fn send_sticker_data(&self, conv_id: &str, x: &Sticker, reply_to: Option<&crate::Message>) -> String {
        if !valid(&x.id) || x.uri.is_empty() {
            return self.0.send_failed(conv_id, self.new_client_id(), tr!("Sticker desconocido"));
        }
        self.0.remember_sticker(x);
        self.send_sticker_to(conv_id, &format!("sticker:{}", B64.encode(card(x))), reply_to)
    }

    pub fn toggle_favorite_sticker(&self, sticker: &Sticker) {
        let me = &self.0;
        let (own, id) = (me.own(), sticker.id.clone());
        if own.is_empty() || !valid(&id) {
            return me.favorite_result(Err(unsavable()));
        }
        if me.is_favorite(&id) {
            {
                let f = &mut *me.favorites.lock();
                let list = f.all[&own]["list"].list().iter().filter(|s| s["id"] != *id).cloned().collect();
                let mut removed = strings(&f.all[&own]["removed"]);
                if !removed.contains(&id) {
                    removed.push(id.clone());
                }
                me.set_favorites(f, &own, list, removed);
                if me.find_sticker(f, &own, &id).is_none() {
                    let mut recent = me.settings.list(RECENT);
                    recent.retain(|r| *r != id);
                    me.settings.set_list(RECENT, &recent);
                }
                let _ = std::fs::remove_file(me.sticker_file(&id));
            }
            return me.favorite_result(Ok(false));
        }

        let known = me.find_sticker(&mut me.favorites.lock(), &own, &id);
        let x = known.unwrap_or_else(|| sticker.clone());
        if x.uri.is_empty() {
            return me.favorite_result(Err(unsavable()));
        }
        if me.sticker_file(&id).exists() {
            return me.add_favorite(&own, &x);
        }
        let url = if sticker.url.is_empty() { x.url.clone() } else { sticker.url.clone() };
        if !url.starts_with("https://") {
            return me.favorite_result(Err(tr!("Este sticker no trae su imagen").into()));
        }
        if me.favorites.lock().loading.insert(id) {
            me.spawn(me.clone().download_sticker(own, x, url));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tarjeta_ida_y_vuelta() {
        let s = Sticker {
            id: "123".into(),
            kind: 14,
            creator: "9".into(),
            set: "4".into(),
            uri: "tos/x".into(),
            w: 300,
            h: 200,
            reco: "r1".into(),
            url: String::new(),
        };
        assert_eq!(sticker_from_card(&format!("sticker:{}", B64.encode(card(&s)))), Some(s.clone()));
        let sneaky = Sticker { id: "../1".into(), ..s };
        assert_eq!(sticker_from_card(&format!("sticker:{}", B64.encode(card(&sneaky)))), None);
    }

    #[test]
    fn paquetes_de_tiktok() {
        let urls = |n: &str| json!({ "mid_resolution_url": { "uri": format!("tos/{n}"), "url_list": [format!("https://cdn/{n}.awebp?x-expires=1")] } });
        let set = json!({
            "sticker_set_metadata": { "id": 5591074308u64, "name": "Manos", "icon_url": urls("icono") },
            "stickers": [
                { "id": 1, "sticker_type": 2, "creator_uid": 9, "animated_urls": urls("a"), "static_urls": urls("quieto") },
                { "id": 2, "sticker_type": 1, "creator_uid": 9, "static_urls": urls("b") },
                { "id": 3, "sticker_type": 1 },
            ],
        });
        let p = pack_from(&set).unwrap();
        assert_eq!((p.id.as_str(), p.name.as_str(), p.icon.as_str()), ("5591074308", "Manos", "https://cdn/icono.awebp?x-expires=1"));
        let got: Vec<_> = p.stickers.iter().map(|s| (s.id.as_str(), s.kind, s.uri.as_str(), s.w, s.set.as_str())).collect();
        assert_eq!(got, [("1", 2, "tos/a", 480, "5591074308"), ("2", 1, "tos/b", 480, "5591074308")]);
        assert_eq!(pack_from(&json!({})), None);
        let fav = json!({
            "base": { "id": 7, "sticker_type": 14, "third_party_str_id": "t:s:1", "image": { "uri": "tos/f", "width": 200, "height": 316, "url_list": ["https://cdn/f"] } },
            "set_id": 0, "sticker_creator_info": { "creator_id": 1 },
        });
        let f = favorite_from(&fav).unwrap();
        assert_eq!(
            (f.id.as_str(), f.kind, f.w, f.h, f.reco.as_str(), f.set.as_str(), f.creator.as_str()),
            ("7", 14, 200, 316, "t:s:1", "0", "1")
        );
    }

    #[test]
    fn burbujas() {
        assert!(bubble_styles().len() > 10);
        assert!(
            bubble_styles().iter().all(|b| b.id.parse::<u64>().is_ok() && b.image.len() == 32 && b.flex.len() == 4 && b.pad.len() == 4)
        );
    }
}
