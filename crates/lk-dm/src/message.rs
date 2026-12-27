use crate::json::{Js, first_url, parse as json};
use crate::pb::{Fields, Pb, read_varint, utf8};
use base64::Engine;
use base64::engine::general_purpose::STANDARD as B64;
use lk_lang::tr;
use regex::Regex;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::{HashMap, HashSet};
use std::sync::{Arc, LazyLock};

macro_rules! kinds {
    ($($(#[$doc:meta])* $name:ident = $text:literal,)*) => {
        #[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
        pub enum Kind { $($(#[$doc])* $name,)* }
        impl Kind {
            pub fn as_str(self) -> &'static str {
                match self { $(Kind::$name => $text,)* }
            }
        }
    };
}
kinds! {
    #[default]
    Text = "text",
    Hidden = "hidden",
    Recalled = "recalled",
    System = "system",
    Invite = "invite",
    Card = "card",
    Poll = "poll",
    Banner = "banner",
    Pet = "pet",
    AppCard = "appcard",
    Unsupported = "unsupported",
    Sticker = "sticker",
    Photo = "photo",
    Video = "video",
    Image = "image",
    Clip = "clip",
    Voice = "voice",
    Audio = "audio",
    Profile = "profile",
    Live = "live",
    Comment = "comment",
    Call = "call",
    Unknown = "unknown",
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Media {
    pub uri: String,
    pub url: String,
    pub key: String,
    pub thumb_url: String,
    pub thumb_key: String,
    pub w: i32,
    pub h: i32,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Call {
    pub status: i32,
    pub duration: i64,
    pub missed: bool,
    pub video: bool,
    pub untitled: bool,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Extra {
    Invite { members: i32, inviter: String, invite_id: String, conv_id: String },
    Card { signature: String, design: String },
    Streak { days: i32, restore_before: i64 },
    Poll { options: Vec<String>, ends_at: i64, multiple: bool },
    Banner { covers: Vec<String>, scene: String },
    App { state: String, scene: String },
    Comment { likes: i64, picture: String },
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Mention {
    pub start: usize,
    pub end: usize,
    pub uid: String,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Reaction {
    pub count: i32,
    pub emoji: String,
    pub keys: Vec<String>,
    pub mine: bool,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Whisper {
    pub except: bool,
    pub uids: Vec<String>,
    pub text: String,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Quote {
    pub id: String,
    pub uid: String,
    pub kind: Kind,
    pub text: String,
    pub said: String,
    pub image: String,
    pub name: String,
    pub mine: bool,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Message {
    pub conv_id: String,
    pub id: String,
    pub index: i64,
    pub time: i64,
    pub sender: String,
    pub mine: bool,
    pub msg_type: i32,
    pub client_id: String,
    pub kind: Kind,
    pub text: String,
    pub bubble: String,

    pub title: String,
    pub image: String,
    pub cover: String,
    pub video_id: String,
    pub video_uid: String,
    pub gone: bool,
    pub media: Media,
    pub voice_secs: i32,
    pub voice_vid: String,
    pub voice_wave: Vec<f32>,
    pub music_id: String,
    pub music_count: i64,
    pub music_covers: Vec<String>,
    pub profile_username: String,
    pub room_id: String,
    pub live_uid: String,
    pub live_username: String,
    pub call: Option<Call>,
    pub extra: Option<Extra>,

    pub mentions: Vec<Mention>,
    pub reactions: Vec<Reaction>,
    pub quote: Option<Quote>,
    pub whisper: Option<Whisper>,
    pub event: Option<Arc<Value>>,
    pub pin_notice: bool,

    pub sender_name: String,
    pub sender_username: String,
    pub sender_avatar: String,
    pub preview: String,

    pub raw_content: String,
    pub sticker_card: String,
    pub raw: String,

    pub recall_by: String,
    pub recall_target: String,
    pub react_target: String,
}

impl Message {
    pub(crate) fn uids(&self) -> Vec<String> {
        let mut v = vec![self.sender.clone()];
        v.extend(self.whisper.iter().flat_map(|w| w.uids.iter().cloned()));
        v.extend(self.quote.iter().map(|q| q.uid.clone()));
        v.push(self.live_uid.clone());
        v.retain(|u| !u.is_empty());
        v
    }

    fn only_web(&mut self) {
        let fine = if self.mine { is_web } else { is_trusted };
        let m = &mut self.media;
        let mut all = vec![&mut self.image, &mut self.cover, &mut m.url, &mut m.thumb_url];
        all.extend(&mut self.music_covers);
        all.extend(self.quote.as_mut().map(|q| &mut q.image));
        match &mut self.extra {
            Some(Extra::Banner { covers, .. }) => all.extend(covers),
            Some(Extra::Comment { picture, .. }) => all.push(picture),
            _ => {}
        }
        all.into_iter().filter(|u| !fine(u)).for_each(String::clear);
    }

    pub(crate) fn localize(&mut self, own: &str) {
        if let Some(o) = self.event.as_ref().filter(|_| self.kind == Kind::System) {
            self.text = group_event_text(o, own);
        }
        if self.call.as_ref().is_some_and(|c| c.untitled) {
            self.text = tr!("Llamada").into();
        }
        if let Some(q) = &mut self.quote {
            q.text = quote_label(q.kind, &q.said);
        }
    }

    pub(crate) fn recalled(self, by: String) -> Message {
        Message {
            conv_id: self.conv_id,
            id: self.id,
            index: self.index,
            time: self.time,
            sender: self.sender,
            mine: self.mine,
            msg_type: self.msg_type,
            client_id: self.client_id,
            kind: Kind::Recalled,
            recall_by: by,
            ..Default::default()
        }
    }

    pub(crate) fn media_expired(&self, now_secs: i64) -> bool {
        static RX: LazyLock<Regex> = LazyLock::new(|| Regex::new("x-(?:orig-)?expires=([0-9]+)").unwrap());
        let covers = match &self.extra {
            Some(Extra::Banner { covers, .. }) => covers.as_slice(),
            _ => &[],
        };
        self.no_address()
            || self
                .music_covers
                .iter()
                .chain(covers)
                .chain([&self.cover, &self.image, &self.media.thumb_url, &self.media.url])
                .any(|u| RX.captures(u).is_some_and(|c| c[1].parse().unwrap_or(0) < now_secs + 60))
    }

    pub fn no_address(&self) -> bool {
        self.kind == Kind::Image && self.media.thumb_url.is_empty() || self.kind == Kind::Clip && self.media.url.is_empty()
    }

    pub fn preview_text(&self) -> String {
        match self.kind {
            Kind::Text | Kind::System | Kind::Call | Kind::AppCard => self.text.clone(),
            Kind::Recalled => tr!("Mensaje eliminado").into(),
            Kind::Video => tr!("Compartió un video").into(),
            Kind::Photo => tr!("Compartió una publicación").into(),
            Kind::Sticker => tr!("Sticker").into(),
            Kind::Voice => tr!("Mensaje de voz").into(),
            Kind::Audio => tr!("Compartió un sonido").into(),
            Kind::Profile => tr!("Compartió un perfil").into(),
            Kind::Live => tr!("LIVE de %1", self.title),
            Kind::Comment => tr!("Compartió un comentario").into(),
            Kind::Image => tr!("📷 Foto").into(),
            Kind::Clip => tr!("🎬 Video").into(),
            Kind::Card => tr!("💌 Tarjeta").into(),
            Kind::Poll => format!("📊 {}", self.text),
            Kind::Banner => self.title.clone(),
            Kind::Pet => tr!("🥚 Mascota de racha").into(),
            Kind::Invite => tr!("Invitación al grupo %1", self.title),
            Kind::Unsupported => tr!("Mensaje no disponible en la web").into(),
            Kind::Hidden | Kind::Unknown => tr!("Mensaje").into(),
        }
    }
}

pub(crate) fn is_web(url: &str) -> bool {
    url.starts_with("https://")
}

const IMAGE_HOSTS: [&str; 13] = [
    "tiktok.com",
    "tiktokcdn.com",
    "tiktokcdn-us.com",
    "tiktokcdn-eu.com",
    "tiktokv.com",
    "tiktokv.us",
    "tiktokv.eu",
    "ibyteimg.com",
    "ibytedtos.com",
    "byteoversea.com",
    "muscdn.com",
    "tenor.com",
    "giphy.com",
];
fn known_host(url: &str) -> bool {
    let Some(rest) = url.strip_prefix("https://") else { return false };
    let host = rest.split(['/', '?', '#', '\\']).next().unwrap_or("").to_ascii_lowercase();
    IMAGE_HOSTS.iter().any(|d| host.strip_suffix(d).is_some_and(|sub| sub.is_empty() || sub.ends_with('.')))
}

fn is_trusted(url: &str) -> bool {
    known_host(url) || cfg!(debug_assertions) && is_web(url)
}

pub(crate) fn clean_name(s: &str) -> String {
    s.replace(['\u{2068}', '\u{2069}'], "").trim().to_owned()
}

fn simplified(s: &str) -> String {
    s.split_whitespace().collect::<Vec<_>>().join(" ")
}

fn uid_list(s: &str) -> impl Iterator<Item = &str> {
    s.split([',', ';', ' ']).filter(|u| !u.is_empty())
}

fn contains(hay: &[u8], needle: &[u8]) -> bool {
    hay.windows(needle.len()).any(|w| w == needle)
}

fn mentions_of(o: &Value, uids: &str) -> Vec<Mention> {
    let text = o["text"].as_str().unwrap_or_default();
    let raw = &o["rich_text_infos"];
    let parsed = raw.as_str().map(|s| json(s.as_bytes()));
    let byte = |units: usize| -> Option<usize> {
        let mut n = 0;
        for (i, c) in text.char_indices() {
            if n >= units {
                return Some(i);
            }
            n += c.len_utf16();
        }
        (n >= units).then_some(text.len())
    };
    let mut out = Vec::new();
    for r in parsed.as_ref().unwrap_or(raw).list() {
        let (uid, start, len) = (r["mentioned_uid"].any(), r["position"].int(-1), r["length"].int(0));
        if uid.is_empty() || start < 0 || len <= 0 {
            continue;
        }
        let end = start as usize + len as usize;
        let (Some(a), Some(b)) = (byte(start as usize), byte(end)) else { continue };
        if text[a..].starts_with('@') {
            out.push(Mention { start: a, end: b, uid });
        }
    }
    if !out.is_empty() || uids.is_empty() {
        return out;
    }

    static RX: LazyLock<Regex> = LazyLock::new(|| Regex::new("@\u{2068}[^\u{2069}]+\u{2069}").unwrap());
    let ids: Vec<&str> = uids.split(|c: char| !c.is_ascii_digit()).filter(|s| !s.is_empty()).collect();
    let hits: Vec<_> = RX.find_iter(text).collect();
    if hits.len() != ids.len() {
        return Vec::new();
    }
    hits.iter().zip(ids).map(|(h, id)| Mention { start: h.start(), end: h.end(), uid: id.to_owned() }).collect()
}

fn wave(b: &[u8]) -> Vec<f32> {
    let float = |p: usize| f32::from_le_bytes([b[p], b[p + 1], b[p + 2], b[p + 3]]);
    let (mut vals, mut p) = (Vec::new(), 0);
    while p < b.len() {
        let Some(tag) = read_varint(b, &mut p) else { break };
        match tag & 7 {
            5 if p + 4 <= b.len() => {
                vals.push(float(p));
                p += 4;
            }
            2 => {
                let Some(len) = read_varint(b, &mut p) else { break };
                let end = p.saturating_add(len as usize).min(b.len());
                while p + 4 <= end {
                    vals.push(float(p));
                    p += 4;
                }
                p = end;
            }
            0 => {
                if read_varint(b, &mut p).is_none() {
                    break;
                }
            }
            _ => break,
        }
    }
    let size = |v: &f32| if v.is_finite() { v.abs() } else { 0.0 };
    let max = vals.iter().map(size).fold(0.0, f32::max);
    let n = vals.len().min(40);
    (0..n)
        .map(|i| {
            let top = vals[i * vals.len() / n..(i + 1) * vals.len() / n].iter().map(size).fold(0.0, f32::max);
            if max > 0.0 { top / max } else { 0.2 }
        })
        .collect()
}

fn group_event_text(o: &Value, own: &str) -> String {
    let names = |a: &Value, max: i32, object: bool| -> Vec<String> {
        let max = if max > 0 { max as usize } else { usize::MAX };
        let mine = if object { tr!("ti") } else { tr!("Tú") };
        a.list()
            .iter()
            .take(max)
            .map(|u| if u["uid"].as_str().unwrap_or_default() == own { mine.to_owned() } else { u["nickname"].text() })
            .collect()
    };
    let list = lk_lang::list;
    let (subjects, objects) = (&o["subject_users"], &o["object_users"]);
    let subj = names(subjects, o["max_display_subject_users"].int(10), false);
    let who = if subj.is_empty() { tr!("Alguien").to_owned() } else { list(&subj) };
    let whom = list(&names(objects, o["max_display_object_users"].int(10), true));
    let name = o["group_name"].as_str().unwrap_or_default().trim();
    let many = subj.len() > 1;
    let first = || names(objects, 3, true);
    let rest = objects.list().len() as i64 - 3;
    let kind = o["aweType"].int(0);
    if subj.len() == 1 && subjects[0]["uid"].as_str().unwrap_or_default() == own {
        match kind {
            103101 => return tr!("Creaste el grupo").into(),
            103102 => return tr!("Sacaste a %1 del grupo", whom),
            103103 => return tr!("Ahora eres administrador del grupo").into(),
            103104 => return tr!("Saliste del grupo").into(),
            103105 => return tr!("Añadiste a %1 al grupo", whom),
            103106 => return tr!("Cambiaste el nombre del grupo a “%1”", name),
            103111 => return tr!("Ya no estás en el grupo").into(),
            103112 if objects.list().is_empty() => return tr!("Creaste el grupo").into(),
            103112 => {
                let who = if rest > 0 { tr!("%1 y %n más⟦personas⟧", n = rest, first().join(", ")) } else { list(&first()) };
                return tr!("Creaste el grupo y añadiste a %1", who);
            }
            _ => {}
        }
    }
    match kind {
        103101 => tr!("%1 creó el grupo", who),
        103102 => tr!("%1 eliminó a %2 del grupo", who, whom),
        103103 if many => tr!("%1 ahora son administradores", who),
        103103 => tr!("%1 ahora es administrador del grupo", who),
        103104 if many => tr!("%1 salieron del grupo", who),
        103104 => tr!("%1 salió del grupo", who),
        103105 => tr!("%1 añadió a %2 al grupo", who, whom),
        103106 => tr!("%1 cambió el nombre del grupo a “%2”", who, name),
        103107 => tr!("%1 no es amigo de nadie de este grupo. Repórtalo si te envía mensajes inapropiados.", who),
        103108 => tr!("Se restableció el nombre del grupo porque no cumplía las Normas de la comunidad.").into(),
        103109 | 103110 => tr!("Tu seguridad es nuestra prioridad. Si ves mensajes inapropiados en el grupo, repórtalos.").into(),
        103111 if many => tr!("%1 fueron eliminados del grupo", who),
        103111 => tr!("%1 fue eliminado del grupo", who),
        103112 if objects.list().is_empty() => tr!("%1 creó el grupo", who),
        103112 if rest > 0 => tr!("%1 creó el grupo y añadió a %2 y %n más", n = rest, who, first().join(", ")),
        103112 => tr!("%1 creó el grupo y añadió a %2", who, list(&first())),
        103114 => String::new(),
        _ if subjects.list().is_empty() => tr!("Actividad del grupo").into(),
        _ => tr!("%1 actualizó el grupo", list(&names(subjects, 0, false))),
    }
}

pub(crate) fn reactions_from(f: &Fields, own: &str) -> Vec<Reaction> {
    const HEART: &str = "❤️";
    let mut marks: Vec<(String, u64)> = Vec::new();
    let mut with_emoji = HashSet::new();
    for entry in f.all(15).map(Fields::parse) {
        let key = entry.str(1);
        let Some(raw) = key.strip_prefix("e:") else { continue };
        for item in entry.sub(2).all(1).map(Fields::parse) {
            let uid = item.varint(1);
            marks.push((raw.to_owned(), uid));
            if raw != "love" {
                with_emoji.insert(uid);
            }
        }
    }
    let mut out: Vec<(Reaction, HashSet<u64>)> = Vec::new();
    for (raw, uid) in marks {
        if raw == "love" && with_emoji.contains(&uid) {
            continue;
        }
        let emoji = if raw == "love" || raw == "❤" { HEART } else { &raw };
        let at = out.iter().position(|(r, _)| r.emoji == emoji).unwrap_or_else(|| {
            out.push((Reaction { emoji: emoji.to_owned(), ..Default::default() }, HashSet::new()));
            out.len() - 1
        });
        let (r, users) = &mut out[at];
        users.insert(uid);
        r.count = users.len() as i32;
        if uid.to_string() == own {
            r.mine = true;
            if !r.keys.contains(&raw) {
                r.keys.push(raw);
            }
        }
    }
    out.into_iter().map(|(r, _)| r).collect()
}

fn quote_of(rf: &Fields) -> Quote {
    let ro = json(rf.bytes(2));
    let inner = json(ro["content"].as_str().unwrap_or_default().as_bytes());
    let (awe, kind) = (inner["aweType"].int(0), rf.varint(3) as i32);
    let is = |t: i32| awe == t || kind == t;
    let or = |t: String, def: &str| if t.is_empty() { def.to_owned() } else { t };
    let two = |a: &str, b: &str| or(first_url(&inner, a), &first_url(&inner, b));
    let mut q = Quote { id: rf.varint(1).to_string(), uid: ro["refmsg_uid"].text(), said: inner["text"].text(), ..Default::default() };
    if awe == 800 || awe == 810 || inner.has("itemId") {
        q.kind = if awe == 810 { Kind::Photo } else { Kind::Video };
        q.image = two("cover_url", "content_thumb");
    } else if is(1805) {
        q.kind = Kind::Sticker;
    } else if is(1802) {
        q.kind = Kind::Image;
    } else if is(1813) {
        q.kind = Kind::Voice;
    } else if is(22) {
        q.kind = Kind::Audio;
        q.said = inner["title"].text();
        q.image = first_url(&inner, "music_cover");
    } else if is(25) {
        q.kind = Kind::Profile;
        q.said = inner["name"].text();
        q.image = first_url(&inner, "avatar");
    } else if is(1021) {
        q.kind = Kind::Live;
        q.said = inner["room_owner_name"].text();
        q.image = two("cover_url", "room_owner_avatar");
    } else if is(1823) {
        q.kind = Kind::Call;
    }
    q
}

fn quote_label(kind: Kind, said: &str) -> String {
    let or = |text: &str| if said.is_empty() { text.to_owned() } else { said.to_owned() };
    match kind {
        Kind::Video => or(tr!("Video")),
        Kind::Photo => or(tr!("Publicación")),
        Kind::Sticker => or(tr!("Sticker")),
        Kind::Image => tr!("📷 Foto").into(),
        Kind::Voice => tr!("🎤 Mensaje de voz").into(),
        Kind::Audio => format!("🎵 {}", or(tr!("Sonido"))),
        Kind::Profile => format!("👤 {}", or(tr!("Perfil"))),
        Kind::Live => tr!("LIVE de %1", said),
        Kind::Call => tr!("📞 Llamada").into(),
        _ => or(tr!("Mensaje")),
    }
}

pub fn parse(body: &[u8], own: &str) -> Message {
    let f = Fields::parse(body);
    let sender = f.varint(7).to_string();
    let msg_type = f.varint(6) as i32;
    let mut m = Message {
        conv_id: f.str(1),
        id: f.varint(3).to_string(),
        index: f.int(4),
        time: f.int(10),
        mine: !own.is_empty() && sender == own,
        sender,
        msg_type,
        client_id: f.ext(9, "s:client_message_id").to_lowercase(),
        ..Default::default()
    };
    let bubble = f.at(&[26, 7]).varint(1);
    if bubble != 0 {
        m.bubble = bubble.to_string();
    }

    let content = f.bytes(8);
    let o = json(content);
    let card = f.sub(20);
    let scene = f.str(21);
    let awe = if o.has("aweType") { o["aweType"].int(0) } else { msg_type };
    let mut kind = Kind::Text;
    let mut text = o["text"].text();

    let (only_for, not_for) = (f.ext(9, "s:visible"), f.ext(9, "s:invisible"));
    let me_in = |list: &str| !own.is_empty() && uid_list(list).any(|u| u == own);
    let hidden_for_me = (!only_for.is_empty() && !me_in(&only_for)) || (!not_for.is_empty() && me_in(&not_for));
    let wrapped = |f: &Fields, n: i32| f.sub(n).str(1);

    if hidden_for_me && msg_type < 50000 {
        kind = Kind::Hidden;
    } else if msg_type < 50000 && f.ext(9, "s:is_recalled") == "1" {
        kind = Kind::Recalled;
        text.clear();
        m.recall_by = f.ext(9, "s:recall_uid");
    } else if msg_type >= 50000 {
        kind = Kind::Hidden;
        if msg_type == 70002 {
            m.react_target = f.ext(9, "s:server_message_id");
        }
        if msg_type == 50021 {
            m.recall_target = f.ext(9, "s:server_message_id");
            m.recall_by = f.ext(9, "s:recall_uid");
        }
    } else if o.has("tips") {
        kind = Kind::System;
        text = o["tips"].text();
        let (mut days, mut restore_before) = (None, 0);
        for t in o["template"].list() {
            let (more, flame) = (&t["extra"], t["action"].int(0) == 200002);
            let restore = more["panel_schema"].as_str().unwrap_or_default().contains("streak_restore");
            let number = |k: &str| more[k].any().parse::<f64>().unwrap_or(0.0) as i64;
            if flame && more.has("streak_badge_streak_num") {
                days = Some(number("streak_badge_streak_num") as i32);
            }
            if restore {
                restore_before = number("streak_badge_restorable_before");
            }
            let name = if flame {
                "🔥"
            } else if restore {
                ""
            } else {
                t["name"].as_str().unwrap_or_default()
            };
            text = text.replace(&format!("{{{{{}}}}}", t["key"].any()), name);
        }
        text = simplified(&text);
        if days.is_some() || restore_before > 0 {
            m.extra = Some(Extra::Streak { days: days.unwrap_or(0), restore_before });
        }
    } else if awe == 103301 {
        kind = Kind::Invite;
        let g = &o["group"];
        m.title = clean_name(&g["name"].text());
        m.image = g["avatar_url"].text();
        m.extra = Some(Extra::Invite {
            members: g["group_size"].int(0),
            inviter: o["inviter_name"].text(),
            invite_id: o["invite_id"].any(),
            conv_id: g["conversation_id"].any(),
        });
    } else if awe == 1814 {
        kind = Kind::Card;
        let g = card.at(&[15, 2]);
        text = g.str(1);
        m.title = g.str(2);
        m.extra = Some(Extra::Card { signature: g.str(3), design: g.str(5) });
    } else if awe == 1825 {
        kind = Kind::Poll;
        let p = card.sub(25);
        text = wrapped(&p, 3);
        m.extra = Some(Extra::Poll {
            options: p.all(4).map(|op| wrapped(&Fields::parse(op), 2)).collect(),
            ends_at: p.int(7),
            multiple: p.varint(5) != 0,
        });
    } else if awe == 1801 {
        kind = Kind::Banner;
        let b = card.sub(2);
        let head = b.sub(1);
        m.title = wrapped(&head, 2);
        text = wrapped(&head, 3);
        let covers = b.all(2).map(|im| Fields::parse(im).sub(3).str(2)).filter(|u| !u.is_empty()).collect();
        m.extra = Some(Extra::Banner { covers, scene: scene.clone() });
    } else if awe == 2000 {
        let d = card.sub(101);
        text = wrapped(&d.sub(11), if m.mine { 1 } else { 2 }).trim_start_matches([':', ' ']).to_owned();
        kind = if scene.contains("pet") {
            Kind::Pet
        } else if text.is_empty() {
            Kind::Unsupported
        } else {
            Kind::AppCard
        };
        m.extra = Some(Extra::App { state: json(d.sub(1).bytes(9))["bizData"]["status"].text(), scene: scene.clone() });
    } else if awe == 502 {
        kind = Kind::Sticker;
        m.image = first_url(&o, "url");
        text.clear();
    } else if awe >= 100000 {
        kind = Kind::System;
        text = group_event_text(&o, own);
        m.event = Some(Arc::new(o.clone()));
    } else if awe == 800 || awe == 810 || o.has("itemId") {
        kind = if awe == 810 { Kind::Photo } else { Kind::Video };
        m.video_id = o["itemId"].text();
        m.video_uid = o["uid"].text();
        m.cover = first_url(&o, "cover_url");
        if m.cover.is_empty() {
            m.cover = first_url(&o, "content_thumb");
        }
        m.title = o["content_name"].text();
    } else if msg_type == 15 {
        kind = Kind::Unsupported;
    } else if awe == 1802 {
        kind = Kind::Image;
        m.media = picture(&f, &card);
    } else if awe == 1803 {
        kind = Kind::Clip;
        for file in f.sub(24).all(20).map(Fields::parse) {
            match file.bytes(1) {
                b"cover" => m.media.thumb_url = file.str(2),
                b"play" => {
                    m.media.url = file.str(2);
                    m.media.w = file.varint(20) as i32;
                    m.media.h = file.varint(21) as i32;
                    m.voice_secs = (file.varint(22) / 1000) as i32;
                }
                _ => {}
            }
        }
        let one = card.at(&[5, 1]);
        if m.media.thumb_url.is_empty() {
            m.media.thumb_url = one.sub(3).str(2);
        }
        if m.media.w == 0 {
            let size = one.sub(6);
            m.media.w = size.varint(1) as i32;
            m.media.h = size.varint(2) as i32;
        }
    } else if awe == 1805 {
        kind = Kind::Sticker;
        let st = card.sub(7);
        m.image = st.sub(1).str(2);
        if m.image.is_empty() {
            m.image = loose_url(body);
        }
        text = st.at(&[2, 6]).str(1);
        if !st.bytes(1).is_empty() {
            let again =
                st.0.iter().filter(|p| p.wt == 2 && matches!(p.num, 1 | 2 | 4 | 200)).fold(Pb::new(), |b, p| b.bytes(p.num as u32, p.b));
            m.sticker_card = format!("{}:{}", if scene.is_empty() { "sticker" } else { &scene }, B64.encode(again));
        }
    } else if awe == 1813 {
        kind = Kind::Voice;
        static RX: LazyLock<Regex> = LazyLock::new(|| Regex::new("([0-9]+):([0-9][0-9])").unwrap());
        let ac = card.sub(14);
        m.voice_vid = f.sub(24).str(1);
        if let Some(c) = RX.captures(&ac.at(&[102, 3]).str(1)) {
            let n = |i: usize| c[i].parse::<i32>().unwrap_or(0);
            m.voice_secs = n(1).wrapping_mul(60).wrapping_add(n(2));
        }
        m.voice_wave = wave(ac.bytes(1));
    } else if awe == 22 {
        kind = Kind::Audio;
        m.title = o["title"].text();
        m.music_id = o["music_id"].text();
        m.image = first_url(&o, "music_cover");
        m.music_count = o["user_count"].num() as i64;
        m.music_covers = o["cover_url"].list().iter().filter_map(|c| c["url_list"].list().first().map(Js::text)).take(3).collect();
    } else if awe == 25 {
        kind = Kind::Profile;
        m.title = o["name"].text();
        m.profile_username = o["desc"].text();
        m.image = first_url(&o, "avatar");
    } else if awe == 1021 {
        kind = Kind::Live;
        m.title = o["room_owner_name"].text();
        m.room_id = o["room_id"].text();
        m.live_uid = o["room_owner_id"].text();
        m.image = first_url(&o, "room_owner_avatar");
        m.cover = first_url(&o, "cover_url");
    } else if awe == 40 {
        kind = Kind::Comment;
        text = o["comment"].text();
        m.title = o["author_name"].text();
        m.image = first_url(&o, "avatar_url");
        m.cover = first_url(&o, "cover_url");
        m.video_id = o["aweme_id"].text();
        m.extra =
            Some(Extra::Comment { likes: o["comment_like_count"].num() as i64, picture: o["comment_image_list"][0]["url_list"][0].text() });
    } else if awe == 1823 {
        kind = Kind::Call;
        let c = card.sub(23);
        let tx = c.sub(4);
        let status = c.varint(2) as i32;
        let preview = wrapped(&tx, 3);
        text = wrapped(&tx, if m.mine { 1 } else { 2 });
        m.call = Some(Call {
            status,
            duration: if matches!(status, 14 | 7) { c.int(3) } else { 0 },
            missed: !m.mine && matches!(status, 9 | 10),
            video: preview.to_lowercase().contains("video"),
            untitled: text.is_empty() && preview.is_empty(),
        });
        if text.is_empty() {
            text = preview;
        }
    } else if text.is_empty() {
        kind = Kind::Unknown;
    }

    if kind == Kind::Text {
        m.mentions = mentions_of(&o, &f.ext(9, "a:mentioned_uids"));
    }
    m.pin_notice = kind == Kind::System && contains(content, b"dm_pin");
    if !matches!(kind, Kind::System | Kind::Hidden) && !(only_for.is_empty() && not_for.is_empty()) {
        let except = only_for.is_empty();
        let who = uid_list(if except { &not_for } else { &only_for }).filter(|u| *u != m.sender).map(str::to_owned).collect();
        m.whisper = Some(Whisper { except, uids: who, text: String::new() });
    }
    if matches!(
        kind,
        Kind::Audio
            | Kind::Profile
            | Kind::Live
            | Kind::Image
            | Kind::Voice
            | Kind::Sticker
            | Kind::Comment
            | Kind::Invite
            | Kind::Video
            | Kind::Photo
    ) {
        m.raw_content = utf8(content);
    }
    if kind == Kind::Unknown {
        m.raw = utf8(&content[..content.len().min(400)]);
    }
    m.reactions = reactions_from(&f, own);
    if !f.bytes(18).is_empty() {
        m.quote = Some(quote_of(&f.sub(18)));
    }
    m.kind = kind;
    m.text = text;
    m.only_web();
    m.localize(own);
    m
}

fn picture(f: &Fields, card: &Fields) -> Media {
    let pic = card.sub(4);
    let (full, thumb) = (pic.sub(1), pic.sub(2));
    let size = full.sub(5);
    let url = |p: &Fields| p.all(2).next().map(utf8);
    let mut m = Media {
        uri: full.str(1),
        key: full.str(6),
        url: url(&full).unwrap_or_default(),
        thumb_url: url(&thumb).or(url(&full)).unwrap_or_default(),
        thumb_key: if thumb.bytes(6).is_empty() { full.str(6) } else { thumb.str(6) },
        w: size.varint(1) as i32,
        h: size.varint(2) as i32,
    };
    if url(&full).is_none() && url(&thumb).is_none() {
        let media = f.sub(24);
        let files: HashMap<&[u8], Fields> = media.all(20).map(Fields::parse).map(|x| (x.bytes(1), x)).collect();
        let none = Fields::default();
        let small = files.get(&b"preview"[..]);
        let big = files.get(&b"full"[..]).or(small).unwrap_or(&none);
        m.url = big.str(2);
        m.thumb_url = small.unwrap_or(big).str(2);
        if !media.bytes(3).is_empty() {
            m.key = media.str(3);
        }
        m.thumb_key = m.key.clone();
        if m.w == 0 {
            m.w = big.varint(20) as i32;
            m.h = big.varint(21) as i32;
        }
    }
    m
}

fn loose_url(body: &[u8]) -> String {
    static RX: LazyLock<regex::bytes::Regex> =
        LazyLock::new(|| regex::bytes::Regex::new(r"(?-u)https://[A-Za-z0-9\-._~/:@!$&'()*+,;=%?]+").unwrap());
    let all: Vec<&[u8]> = RX.find_iter(body).map(|h| h.as_bytes()).collect();
    let best = all.iter().find(|u| contains(u, b"ibyteimg") || contains(u, b"tiktokcdn")).or(all.first());
    best.map(|u| utf8(u)).unwrap_or_default()
}

pub(crate) fn without_content(blob: &[u8]) -> Vec<u8> {
    let f = Fields::parse(blob);
    [3, 4, 6, 7, 10].iter().fold(Pb::new().str(1, &f.str(1)), |b, n| b.varint(*n as u32, f.varint(*n))).0
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn servidores_de_confianza() {
        for ok in [
            "https://p16-common-sign.tiktokcdn.com/a.webp?x=1",
            "https://p19-tiktok-dm-sticker-sign-sg.ibyteimg.com/a",
            "https://TikTok.com",
            "https://media.tenor.com/a.gif",
        ] {
            assert!(known_host(ok), "{ok}");
        }
        for bad in [
            "https://eviltiktok.com/a",
            "https://tiktok.com.evil.net/a",
            "https://evil.net/tiktok.com",
            "https://evil.net#.tiktok.com",
            "https://evil.net\\.tiktok.com",
            "https://tiktok.com@evil.net/a",
            "https://a.tiktok.com:8443/a",
            "http://p16.tiktokcdn.com/a",
            "",
        ] {
            assert!(!known_host(bad), "{bad}");
        }
    }

    #[test]
    fn las_imagenes_son_direcciones_https() {
        let read = |awe: i32, field: &str, url: &str| {
            let image = serde_json::json!({ "url_list": [url] });
            let o = serde_json::json!({ "aweType": awe, "name": "Ana", field: image, "group": { "avatar_url": url } });
            parse(&Pb::new().varint(6, 7).varint(7, 2001).str(8, &o.to_string()).0, "1001")
        };
        let evil = [
            "\\\\evil.com\\x\\a.png",
            "//evil.com/x",
            "file:///C:/a.png",
            "http://192.168.1.1/a",
            "dmimg:|https://a/b",
            "C:\\a.png",
            "/dev/zero",
        ];
        for (awe, field) in [(25, "avatar"), (800, "cover_url"), (22, "music_cover"), (502, "url"), (103_301, "x")] {
            let seen = |m: Message| [m.image, m.cover].concat();
            assert_eq!(seen(read(awe, field, "https://a/b.png")), "https://a/b.png", "{awe}");
            for url in evil {
                assert_eq!(seen(read(awe, field, url)), "", "{awe} {url}");
            }
        }
        let card = Pb::new().bytes(7, Pb::new().bytes(1, Pb::new().str(2, evil[0])));
        let m = parse(&Pb::new().varint(6, 1805).varint(7, 2001).str(8, "{}").bytes(20, card).0, "1001");
        assert_eq!((m.kind, m.image.as_str()), (Kind::Sticker, ""));
    }
}
