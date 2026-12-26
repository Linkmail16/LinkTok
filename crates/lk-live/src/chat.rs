use crate::pb::{Message, Writer};
use crate::types::{Badge, ChatEvent, ChatKind, Event, GiftInfo, LiveUser};
use lk_model::User;
use parking_lot::Mutex;
use std::borrow::Cow;
use std::collections::{HashMap, HashSet, VecDeque};
use std::io::Read;
use std::sync::Arc;

const SEEN_MAX: usize = 5000;

pub fn gunzip(data: &[u8]) -> Cow<'_, [u8]> {
    if !data.starts_with(&[0x1f, 0x8b]) {
        return data.into();
    }
    let mut out = Vec::new();
    match flate2::read::GzDecoder::new(data).read_to_end(&mut out) {
        Err(e) if e.kind() != std::io::ErrorKind::UnexpectedEof => Cow::default(),
        _ => out.into(),
    }
}

fn image_url(image: &Message) -> String {
    image.text(1)
}

fn user_from(u: &Message) -> LiveUser {
    let mut out = LiveUser {
        user: User {
            uid: u.varint(1).to_string(),
            nickname: u.text(3),
            username: u.text(38),
            sec_uid: u.text(46),
            avatar: image_url(&u.sub(9)),
            ..Default::default()
        },
        ..Default::default()
    };
    for badge in u.all(64).map(Message::parse) {
        let slot = match badge.varint(3) {
            8 => &mut out.level,
            10 => &mut out.fans,
            _ => continue,
        };
        let combine = badge.sub(23);
        let b = Badge { text: combine.text(4), icon: image_url(&combine.sub(2)), color: combine.sub(11).text(2) };
        if slot.is_none() && !(b.text.is_empty() && b.icon.is_empty()) {
            *slot = Some(b);
        }
    }
    out
}

pub type GiftList = HashMap<String, (String, i32, String)>;

#[derive(Default)]
pub struct Gifts {
    lang: String,
    list: GiftList,
}

impl Gifts {
    pub fn start(&mut self, lang: &str) -> bool {
        if self.lang == lang {
            return false;
        }
        *self = Self { lang: lang.into(), list: GiftList::new() };
        true
    }

    pub fn finish(&mut self, lang: &str, found: Option<GiftList>) {
        if self.lang == lang {
            match found {
                Some(list) => self.list = list,
                None => self.lang.clear(),
            }
        }
    }

    pub fn info(&self, id: &str) -> Option<GiftInfo> {
        self.list.get(id).map(|(gift, diamonds, image)| GiftInfo { gift: gift.clone(), diamonds: *diamonds, image: image.clone() })
    }
}

#[derive(Default)]
pub struct Room {
    pub id: String,
    pub chat_ready: bool,
    pub viewers: i64,
    pub likes: i64,
    pub cursor: String,
    pub internal_ext: String,
    pub push_server: String,
    pub history_cursor: String,
    pub fetch_interval: u64,
    pub gifts: Arc<Mutex<Gifts>>,
    intro_shown: bool,
    seen: HashSet<String>,
    seen_order: VecDeque<String>,
}

impl Room {
    pub fn set_stats(&mut self, viewers: i64, likes: i64, out: &mut Vec<Event>) {
        if (viewers, likes) != (self.viewers, self.likes) {
            (self.viewers, self.likes) = (viewers, likes);
            out.push(Event::StatsChanged);
        }
    }

    pub fn set_chat_ready(&mut self, ready: bool, out: &mut Vec<Event>) {
        if ready != self.chat_ready {
            self.chat_ready = ready;
            out.push(Event::ChatReadyChanged);
        }
    }

    pub fn remember_seen(&mut self, id: &str) -> bool {
        if !self.seen.insert(id.to_owned()) {
            return false;
        }
        self.seen_order.push_back(id.to_owned());
        while self.seen_order.len() > SEEN_MAX {
            if let Some(old) = self.seen_order.pop_front() {
                self.seen.remove(&old);
            }
        }
        true
    }

    pub fn handle_im(&mut self, body: &[u8], history: bool, out: &mut Vec<Event>) {
        let raw = gunzip(body);
        let top = Message::parse(&raw);
        if history {
            let events = self.parse_messages(&top, true, out);
            self.history_cursor = if events.is_empty() { String::new() } else { top.text(12) };
            if !events.is_empty() {
                out.push(Event::ChatEvents { room_id: self.id.clone(), events, history: true });
            }
            out.push(Event::HistoryDone { room_id: self.id.clone(), has_more: !self.history_cursor.is_empty() });
            return;
        }
        for (field, slot) in [(2, &mut self.cursor), (5, &mut self.internal_ext), (10, &mut self.push_server)] {
            let value = top.text(field);
            if !value.is_empty() {
                *slot = value;
            }
        }
        if top.varint(3) != 0 {
            self.fetch_interval = top.varint(3);
        }
        if self.history_cursor.is_empty() {
            self.history_cursor = top.text(12);
        }
        let events = self.parse_messages(&top, false, out);
        if !events.is_empty() {
            out.push(Event::ChatEvents { room_id: self.id.clone(), events, history: false });
        }
    }

    fn parse_messages(&mut self, top: &Message, history: bool, out: &mut Vec<Event>) -> Vec<ChatEvent> {
        let mut events = Vec::new();
        for m in top.all(1).map(Message::parse) {
            let p = m.sub(2);
            let common = p.sub(1);
            let id = match m.varint(3) {
                0 => common.varint(2),
                id => id,
            }
            .to_string();
            if !self.remember_seen(&id) && id != "0" {
                continue;
            }
            let e = ChatEvent { id, time: common.varint(4) as i64, ..Default::default() };
            if let Some(e) = self.parse_message(&m.text(1), &p, &common, history, e, out) {
                events.push(e);
            }
        }
        let last = events.iter().rposition(|e| e.kind == ChatKind::Join);
        let mut i = 0;
        events.retain(|e| {
            i += 1;
            e.kind != ChatKind::Join || Some(i - 1) == last
        });
        events
    }

    fn parse_message(
        &mut self,
        method: &str,
        p: &Message,
        common: &Message,
        history: bool,
        mut e: ChatEvent,
        out: &mut Vec<Event>,
    ) -> Option<ChatEvent> {
        let int = |field| p.varint(field) as i32;
        match method {
            "WebcastChatMessage" => {
                e.text = p.text(3);
                if e.text.trim().is_empty() {
                    return None;
                }
                e.user = user_from(&p.sub(2));
            }
            "WebcastMemberMessage" => {
                if history || p.varint(10) != 1 {
                    return None;
                }
                e.kind = ChatKind::Join;
                e.user = user_from(&p.sub(2));
                if p.varint(3) != 0 {
                    self.set_stats(int(3).into(), self.likes, out);
                }
            }
            "WebcastLikeMessage" => {
                if p.varint(3) != 0 {
                    self.set_stats(self.viewers, p.varint(3) as i64, out);
                }
                if history {
                    return None;
                }
                e.kind = ChatKind::Like;
                e.count = int(2);
                e.user = user_from(&p.sub(5));
            }
            "WebcastGiftMessage" => {
                let g = p.sub(15);
                let gift_id = match p.varint(2) {
                    0 => g.varint(5),
                    id => id,
                };
                e.done = g.varint(11) != 1 || p.varint(9) == 1;
                if history && !e.done {
                    return None;
                }
                e.kind = ChatKind::Gift;
                e.user = user_from(&p.sub(7));
                e.describe = common.text(7);
                e.count = p.varint(5).max(1) as i32;
                e.combo = format!("{}:{gift_id}:{}", e.user.user.uid, p.varint(11));
                let sent = GiftInfo { gift: g.text(16), diamonds: g.varint(12) as i32, image: image_url(&g.sub(1)) };
                let known = self.gifts.lock().info(&gift_id.to_string()).unwrap_or_default();
                e.gift = if known.gift.is_empty() { sent.gift } else { known.gift };
                e.diamonds = if known.diamonds == 0 { sent.diamonds } else { known.diamonds };
                e.image = if known.image.is_empty() { sent.image } else { known.image };
            }
            "WebcastSocialMessage" => {
                if history {
                    return None;
                }
                e.kind = if common.sub(8).text(1).contains("share") { ChatKind::Share } else { ChatKind::Follow };
                e.user = user_from(&p.sub(2));
            }
            "WebcastRoomUserSeqMessage" => {
                if p.varint(3) != 0 {
                    self.set_stats(int(3).into(), self.likes, out);
                }
                let users: Vec<_> = p
                    .all(2)
                    .map(Message::parse)
                    .map(|r| LiveUser { rank: r.varint(3) as i32, score: r.varint(1) as i32, ..user_from(&r.sub(2)) })
                    .filter(|u| !(u.user.nickname.is_empty() && u.user.username.is_empty()))
                    .collect();
                if !users.is_empty() && !history {
                    out.push(Event::ViewersReceived { room_id: self.id.clone(), users, total: self.viewers });
                }
                return None;
            }
            "WebcastLiveIntroMessage" => {
                let intro = p.text(4).trim().to_owned();
                if intro.is_empty() || history || self.intro_shown {
                    return None;
                }
                self.intro_shown = true;
                e.kind = ChatKind::System;
                e.text = intro;
            }
            "WebcastEmoteChatMessage" => {
                e.image = image_url(&p.sub(3).sub(2));
                if e.image.is_empty() {
                    return None;
                }
                e.kind = ChatKind::Emote;
                e.user = user_from(&p.sub(2));
            }
            "WebcastLinkMicFanTicketMethod" => {
                if !history {
                    let coins = p.sub(2).all(1).map(Message::parse).map(|u| (u.varint(1).to_string(), u.varint(2) as i64)).collect();
                    out.push(Event::GuestCoins { room_id: self.id.clone(), coins });
                }
                return None;
            }
            "WebcastControlMessage" => {
                if matches!(p.varint(2), 3 | 4) {
                    out.push(Event::RoomEnded { room_id: self.id.clone() });
                }
                return None;
            }
            "RoomMessage" | "WebcastRoomMessage" | "WebcastSystemMessage" => {
                e.text = p.text(2);
                if e.text.is_empty() || history {
                    return None;
                }
                e.kind = ChatKind::System;
            }
            _ => return None,
        }
        Some(e)
    }

    pub fn on_frame(&mut self, data: &[u8], out: &mut Vec<Event>) -> (bool, Option<Vec<u8>>) {
        let f = Message::parse(data);
        let kind = f.bytes(7);
        let entered = kind == b"im_enter_room_resp";
        if !entered && kind != b"msg" {
            return (false, None);
        }
        let payload = gunzip(f.bytes(8));
        if entered {
            self.set_chat_ready(true, out);
        }
        self.handle_im(&payload, false, out);
        let log_id = f.varint(2);
        let ack = (!entered && log_id != 0).then(|| frame("ack", Message::parse(&payload).bytes(5), log_id));
        (true, ack)
    }

    pub fn enter_frame(&self) -> Vec<u8> {
        let enter = Writer::default()
            .varint(1, self.id.parse().unwrap_or(0))
            .varint(4, 12)
            .bytes(5, b"audience")
            .bytes(6, self.cursor.as_bytes())
            .varint(7, 0)
            .bytes(9, b"0")
            .varint(10, 0);
        frame("im_enter_room", &enter.0, 0)
    }

    pub fn heartbeat_frame(&self) -> Vec<u8> {
        frame("hb", &Writer::default().varint(1, self.id.parse().unwrap_or(0)).0, 0)
    }
}

fn frame(kind: &str, payload: &[u8], log_id: u64) -> Vec<u8> {
    let w = Writer::default();
    let w = if log_id != 0 { w.varint(2, log_id) } else { w };
    w.bytes(6, b"pb").bytes(7, kind.as_bytes()).bytes(8, payload).0
}
