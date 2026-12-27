use crate::conv::apply_status;
use crate::core::{Dm, Inner, Me};
use crate::event::Event;
use crate::message::{Kind, Message, parse, without_content};
use crate::pb::Fields;
use crate::store::{Chat, MessageStore, Row};
use crate::util::now_ms;
use lk_lang::tr;
use std::collections::{HashMap, HashSet};
use std::time::Duration;

const PAGE: usize = 20;

#[derive(Default)]
pub(crate) struct Hist {
    pub db: MessageStore,
    pub synced: HashSet<String>,
    syncing: HashMap<String, Vec<Vec<u8>>>,
    asked: HashSet<String>,
    live_top: HashMap<String, i64>,
}

impl Hist {
    pub fn forget(&mut self) {
        self.synced.clear();
        self.syncing.clear();
        self.asked.clear();
        self.live_top.clear();
    }

    pub fn forget_chat(&mut self, conv: &str) {
        self.synced.remove(conv);
        self.syncing.remove(conv);
        self.live_top.remove(conv);
    }
}

struct Raw {
    body: Vec<u8>,
    before: i64,
}

#[derive(Default)]
struct Batch {
    messages: Vec<Message>,
    uids: Vec<String>,
    rows: Vec<Row>,
    first: i64,
    next: i64,
    more: bool,
}

pub(crate) struct Page {
    pub messages: Vec<Message>,
    pub next: String,
    pub more: bool,
}

fn json_of(m: &Message) -> Vec<u8> {
    serde_json::to_vec(&m.reactions).unwrap_or_default()
}

fn stored(row: Row, own: &str) -> Message {
    let mut m = parse(&row.blob, own);
    if row.recalled {
        return m.recalled(row.recalled_by);
    }
    if !row.reactions.is_empty() {
        m.reactions = serde_json::from_slice(&row.reactions).unwrap_or_default();
    }
    m
}

impl Inner {
    async fn network_page(&self, conv: &str, before: i64, count: usize) -> lk_net::Result<Raw> {
        let t = self.state.lock().target(conv).ok_or_else(|| tr!("Chat desconocido"))?;
        let inner = t.pb_kind().varint(4, 1).varint(5, before as u64).varint(6, count as u64);
        Ok(Raw { body: self.im_read("/v1/message/get_by_conversation", 301, t.inbox, inner).await?, before })
    }

    fn absorb(self: &Me, h: &mut Hist, conv: &str, raw: &Raw) -> Batch {
        let f = Fields::parse(&raw.body);
        let mut b = Batch { first: raw.before, next: f.int(2), more: f.varint(3) != 0, ..Default::default() };
        let own = self.own();
        let (mut streaks, mut reacted) = (false, HashSet::new());
        for (i, blob) in f.all(1).enumerate() {
            let mb = Fields::parse(blob);
            let idx = mb.int(4);
            if i == 0 {
                b.first = idx;
            }
            if apply_status(&mut self.state.lock().streaks, &mb) {
                streaks = true;
                continue;
            }
            let m = parse(blob, &own);
            if !m.react_target.is_empty() && reacted.insert(m.react_target.clone()) {
                let newer = h.db.set_reactions(conv, &m.react_target, idx, &json_of(&m));
                if newer || !h.db.usable() {
                    self.emit(Event::ReactionsChanged {
                        conv_id: conv.to_owned(),
                        msg_id: m.react_target.clone(),
                        reactions: m.reactions.clone(),
                        live: newer,
                    });
                }
            }
            if !m.recall_target.is_empty() && h.db.intact(conv, &m.recall_target) {
                self.apply_recall(h, conv, &m.recall_target, &m.recall_by);
            }
            if m.kind == Kind::Hidden {
                continue;
            }
            if m.mine {
                self.arrived(&m);
            }
            b.uids.extend(m.uids());
            if m.kind == Kind::Recalled {
                if h.db.intact(conv, &m.id) {
                    self.apply_recall(h, conv, &m.id, &m.recall_by);
                }
                b.rows.push(Row { recalled: true, recalled_by: m.recall_by.clone(), ..Row::new(&m.id, idx, &without_content(blob)) });
            } else {
                b.rows.push(Row::new(&m.id, idx, blob));
                let changed = mb.int(11).wrapping_mul(1000);
                if changed > 0 && h.db.intact(conv, &m.id) && h.db.set_reactions(conv, &m.id, changed, &json_of(&m)) {
                    self.emit(Event::ReactionsChanged {
                        conv_id: conv.to_owned(),
                        msg_id: m.id.clone(),
                        reactions: m.reactions.clone(),
                        live: true,
                    });
                }
            }
            b.messages.push(m);
        }
        if streaks {
            self.list_changed();
        }
        b
    }

    async fn deliver(self: &Me, mut messages: Vec<Message>, uids: &[String]) -> lk_net::Result<Vec<Message>> {
        if !self.ensure_users(uids).await {
            return Err(crate::core::CLOSED.into());
        }
        let known = self.hist.lock().db.items(messages.iter().map(|m| m.video_id.as_str()).filter(|id| !id.is_empty()));
        let st = self.state.lock();
        for m in &mut messages {
            st.enrich(m);
            m.gone = known.get(&m.video_id).is_some_and(|i| !i.available);
        }
        Ok(messages)
    }

    pub async fn history_page(self: &Me, conv: &str, cursor: &str, count: usize) -> lk_net::Result<Page> {
        let mut before: i64 = cursor.parse().unwrap_or(0);
        loop {
            let normal = self.state.lock().convs.get(conv).is_some_and(|c| !c.request);
            let (keep, chat, rows) = {
                let mut h = self.hist.lock();
                let mut keep = h.db.usable() && normal;
                let mut chat = if keep { h.db.chat(conv) } else { Chat::default() };
                let outside = if before > 0 { before < chat.floor || before > chat.top + 1 } else { h.syncing.contains_key(conv) };
                if chat.known && outside {
                    keep = false;
                    chat = Chat::default();
                }
                let from = if before > 0 { before } else { chat.top + 1 };
                let rows = if chat.known { h.db.page(conv, from, count) } else { Vec::new() };
                if h.db.mend() {
                    h.synced.clear();
                    continue;
                }
                (keep, chat, rows)
            };
            if let Some(last) = rows.last() {
                let (next, more) = (last.idx, chat.more || rows.len() == count);
                let own = self.own();
                let messages: Vec<Message> = rows.into_iter().map(|r| stored(r, &own)).collect();
                let uids: Vec<String> = messages.iter().flat_map(Message::uids).collect();
                return Ok(Page { messages: self.deliver(messages, &uids).await?, next: next.to_string(), more });
            }
            if chat.known && !chat.more {
                return Ok(Page { messages: Vec::new(), next: before.to_string(), more: false });
            }

            let raw = self.network_page(conv, if chat.known { chat.floor } else { before }, count).await?;
            let b = {
                let mut h = self.hist.lock();
                let b = self.absorb(&mut h, conv, &raw);
                let mut now = h.db.chat(conv);
                if keep && (now.known || before == 0) && h.db.put(conv, &b.rows) {
                    if !now.known {
                        h.db.set_chat(conv, &Chat { known: true, top: b.first, floor: b.next, more: b.more });
                        if h.live_top.get(conv).is_none_or(|top| *top <= b.first) {
                            h.synced.insert(conv.to_owned());
                        }
                    } else if chat.known && b.next < now.floor {
                        now.floor = b.next;
                        now.more = b.more;
                        h.db.set_chat(conv, &now);
                    }
                }
                if let Some(r) = b.rows.first() {
                    h.asked.insert(format!("{conv}/{}", r.idx));
                }
                b
            };
            if b.messages.is_empty() && b.more && b.next != before {
                before = b.next;
                continue;
            }
            return Ok(Page { messages: self.deliver(b.messages, &b.uids).await?, next: b.next.to_string(), more: b.more });
        }
    }

    pub fn language_changed(self: &Me) {
        self.emit(Event::StickersChanged);
        self.list_changed();
        let (started, conv) = {
            let st = self.state.lock();
            (st.started, st.open.clone())
        };
        if !started {
            return;
        }
        self.refresh_inbox_later();
        if conv.is_empty() || !self.hist.lock().db.chat(&conv).known {
            return;
        }
        let me = self.clone();
        self.spawn(async move {
            me.fetch_pins(&conv);
            if let Ok(raw) = me.network_page(&conv, 0, PAGE).await {
                let mut h = me.hist.lock();
                let mut b = me.absorb(&mut h, &conv, &raw);
                b.rows.retain(|r| h.db.has(&conv, &r.id));
                h.db.put(&conv, &b.rows);
            }
            let Ok(page) = me.history_page(&conv, "0", 200).await else { return };
            for m in page.messages {
                if matches!(m.kind, Kind::System | Kind::Call) || m.quote.is_some() || m.whisper.is_some() {
                    me.emit(Event::MessageUpdated { conv_id: conv.clone(), message: Box::new(m) });
                }
            }
        });
    }

    pub fn sync(self: &Me, conv: &str) {
        self.sync_or_retry(conv, Duration::from_secs(3));
    }

    fn sync_or_retry(self: &Me, conv: &str, wait: Duration) {
        let top = {
            let mut h = self.hist.lock();
            if !h.db.usable() || h.synced.contains(conv) || h.syncing.contains_key(conv) || !self.state.lock().convs.contains_key(conv) {
                return;
            }
            let chat = h.db.chat(conv);
            if !chat.known {
                return;
            }
            h.syncing.insert(conv.to_owned(), Vec::new());
            chat.top
        };
        let (me, conv, epoch) = (self.clone(), conv.to_owned(), self.epoch());
        self.spawn(async move {
            if me.sync_steps(&conv, top).await || wait > Duration::from_secs(48) {
                return;
            }
            lk_net::pause(wait).await;
            if me.epoch() == epoch && me.state.lock().open == conv {
                me.sync_or_retry(&conv, wait * 2);
            }
        });
    }

    async fn sync_steps(self: &Me, conv: &str, top: i64) -> bool {
        let (mut newest, mut before, mut kept) = (0, 0, true);
        let (mut fresh, mut uids) = (Vec::new(), Vec::new());
        for page in 0..10 {
            let raw = self.network_page(conv, before, PAGE).await;
            let (chat, latest) = {
                let mut guard = self.hist.lock();
                let h = &mut *guard;
                if !h.syncing.contains_key(conv) {
                    return true;
                }
                let Ok(raw) = raw else {
                    h.syncing.remove(conv);
                    return false;
                };
                let b = self.absorb(h, conv, &raw);
                fresh.extend(b.messages.iter().filter(|m| !h.db.has(conv, &m.id)).cloned());
                self.drop_missing(h, conv, &b);
                uids.extend(b.uids);
                kept &= h.db.put(conv, &b.rows);
                if page == 0 {
                    newest = b.first;
                }
                let joined = b.next <= top || !b.more;
                if !joined && page == 0 {
                    let (me, conv, next, uids) = (self.clone(), conv.to_owned(), b.next, uids.clone());
                    self.spawn(async move { me.deliver_synced(&conv, b.messages, &uids, next, true, true).await });
                }
                if !joined && page < 9 {
                    before = b.next;
                    continue;
                }
                let mut chat = h.db.chat(conv);
                let waiting = h.syncing.remove(conv).unwrap_or_default();
                if kept {
                    chat.top = chat.top.max(newest);
                }
                if kept && !joined {
                    h.db.drop_below(conv, b.next);
                    chat.floor = b.next;
                    chat.more = true;
                }
                if kept {
                    h.db.set_chat(conv, &chat);
                    h.synced.insert(conv.to_owned());
                }
                let own = self.own();
                for blob in waiting {
                    self.store_live(h, conv, &blob, &parse(&blob, &own));
                }
                (chat, page == 0)
            };
            if latest && !fresh.is_empty() {
                self.deliver_synced(conv, fresh, &uids, chat.floor, chat.more, false).await;
            }
            return true;
        }
        true
    }

    async fn deliver_synced(self: &Me, conv: &str, messages: Vec<Message>, uids: &[String], cursor: i64, has_more: bool, reset: bool) {
        if let Ok(messages) = self.deliver(messages, uids).await {
            let (conv_id, cursor) = (conv.to_owned(), cursor.to_string());
            self.emit(Event::MessagesSynced { conv_id, messages: messages.clone(), cursor, has_more, reset });
            self.check_videos(&messages);
        }
    }

    pub fn store_live(&self, h: &mut Hist, conv: &str, blob: &[u8], m: &Message) {
        if let Some(waiting) = h.syncing.get_mut(conv) {
            waiting.push(blob.to_vec());
            return;
        }
        let idx = m.index;
        let top = h.live_top.entry(conv.to_owned()).or_default();
        *top = idx.max(*top);
        let mut chat = h.db.chat(conv);
        if !chat.known {
            return;
        }
        if !m.react_target.is_empty() {
            h.db.set_reactions(conv, &m.react_target, idx, &json_of(m));
        }
        if !m.recall_target.is_empty() {
            forget_recalled(h, conv, &m.recall_target, &m.recall_by);
        }
        if !h.synced.contains(conv) {
            return;
        }
        if m.kind != Kind::Hidden && !h.db.put(conv, &[Row::new(&m.id, idx, blob)]) {
            h.synced.remove(conv);
            return;
        }
        if idx > chat.top {
            chat.top = idx;
            h.db.set_chat(conv, &chat);
        }
    }

    fn drop_missing(&self, h: &Hist, conv: &str, b: &Batch) {
        if b.next <= 0 || b.first <= b.next {
            return;
        }
        let got: HashSet<&str> = b.rows.iter().map(|r| r.id.as_str()).collect();
        let lost: Vec<String> = h.db.ids(conv, b.next, b.first).into_iter().filter(|id| !got.contains(id.as_str())).collect();
        h.db.remove(conv, &lost);
        for msg_id in lost {
            self.emit(Event::MessageRemoved { conv_id: conv.to_owned(), msg_id });
        }
    }

    fn refresh_page(self: &Me, conv: &str, messages: &[Message], first: bool) {
        let now = now_ms();
        let recent = if first { i64::MAX } else { (now - 7 * 86_400_000) * 1000 };
        let Some(at) = messages.iter().position(|m| m.index > recent || m.media_expired(now / 1000)) else { return };
        let (newest, count) = (messages[at].index, messages.len() - at);
        if newest == 0 || !self.hist.lock().asked.insert(format!("{conv}/{newest}")) {
            return;
        }
        let (me, conv) = (self.clone(), conv.to_owned());
        self.spawn(async move {
            let Ok(raw) = me.network_page(&conv, newest + 1, count + 4).await else { return };
            let own = me.own();
            let (list, uids) = {
                let mut h = me.hist.lock();
                let b = me.absorb(&mut h, &conv, &raw);
                me.drop_missing(&h, &conv, &b);
                let rows: Vec<Row> = b.rows.into_iter().filter(|r| h.db.has(&conv, &r.id)).collect();
                h.db.put(&conv, &rows);
                (h.db.page(&conv, newest + 1, count).into_iter().map(|r| stored(r, &own)).collect(), b.uids)
            };
            for m in me.deliver(list, &uids).await.unwrap_or_default() {
                if !(m.cover.is_empty() && m.image.is_empty() && m.media.thumb_url.is_empty()) {
                    me.emit(Event::MessageUpdated { conv_id: conv.clone(), message: Box::new(m) });
                }
            }
        });
    }

    fn check_videos(self: &Me, messages: &[Message]) {
        let mut ids: Vec<String> = Vec::new();
        for m in messages {
            if matches!(m.kind, Kind::Video | Kind::Photo | Kind::Comment) && !m.video_id.is_empty() && !ids.contains(&m.video_id) {
                ids.push(m.video_id.clone());
            }
        }
        let now = now_ms() / 1000;
        let known = {
            let h = self.hist.lock();
            if !h.db.ready() {
                return;
            }
            h.db.items(ids.iter().map(String::as_str))
        };
        ids.retain(|id| known.get(id).is_none_or(|i| now - i.checked >= 1800));
        if ids.is_empty() {
            return;
        }
        let me = self.clone();
        self.spawn(async move {
            let Ok(mut states) = me.account.check_items(&ids).await else { return };
            if states.is_empty() {
                return;
            }
            me.hist.lock().db.set_items(&states, now);
            states.retain(|id, up| *up != known.get(id).is_none_or(|i| i.available));
            if !states.is_empty() {
                me.emit(Event::VideoStates { states });
            }
        });
    }

    pub fn apply_recall(self: &Me, h: &mut Hist, conv: &str, msg_id: &str, by: &str) {
        forget_recalled(h, conv, msg_id, by);
        if let Some(last) = self.state.lock().convs.get_mut(conv).and_then(|c| c.last.as_mut()).filter(|m| m.id == msg_id) {
            last.kind = Kind::Recalled;
            last.text.clear();
            self.list_changed();
        }
        let (conv_id, msg_id, by_uid) = (conv.to_owned(), msg_id.to_owned(), by.to_owned());
        self.with_users(vec![by_uid.clone()], move |me| {
            let by_name = {
                let st = me.state.lock();
                if by_uid == st.own { String::new() } else { st.name(&by_uid) }
            };
            me.emit(Event::MessageRecalled { conv_id, msg_id, by_uid, by_name });
        });
    }

    pub async fn await_media(self: Me, conv: String, msg_id: String) {
        let epoch = self.epoch();
        for wait in [700, 1000, 2000, 4000, 8000, 15_000, 30_000] {
            tokio::time::sleep(Duration::from_millis(wait)).await;
            if self.epoch() != epoch || self.refresh_message(&conv, &msg_id).await {
                return;
            }
        }
    }

    pub async fn refresh_message(self: &Me, conv: &str, msg_id: &str) -> bool {
        let Ok(raw) = self.network_page(conv, 0, PAGE).await else { return false };
        let own = self.own();
        let f = Fields::parse(&raw.body);
        let Some((blob, mut m)) = f.all(1).map(|b| (b, parse(b, &own))).find(|(_, m)| m.id == msg_id) else { return false };
        if m.no_address() {
            return false;
        }
        {
            let h = self.hist.lock();
            if h.db.has(conv, msg_id) {
                h.db.put(conv, &[Row::new(msg_id, m.index, blob)]);
            }
        }
        if self.ensure_users(std::slice::from_ref(&m.sender)).await {
            self.state.lock().enrich(&mut m);
            self.emit(Event::MessageUpdated { conv_id: conv.to_owned(), message: Box::new(m) });
        }
        true
    }
}

fn forget_recalled(h: &Hist, conv: &str, msg_id: &str, by: &str) {
    let was = h.db.blob(conv, msg_id);
    if !was.is_empty() {
        h.db.set_recalled(conv, msg_id, by, &without_content(&was));
    }
}

impl Dm {
    pub fn fetch_messages(&self, conv_id: &str, cursor: &str, request: i32) {
        let first_page = cursor.is_empty() || cursor == "0";
        let (me, conv, cursor) = (self.0.clone(), conv_id.to_owned(), cursor.to_owned());
        if first_page {
            {
                let mut guard = me.state.lock();
                let st = &mut *guard;
                st.open = conv.clone();
                if let Some(c) = st.convs.get(&conv) {
                    st.bg_asked.remove(&c.bg_uri);
                }
            }
            me.load_background(&conv);
        }
        self.0.spawn(async move {
            let known = me.hist.lock().db.chat(&conv).known;
            match me.history_page(&conv, &cursor, PAGE).await {
                Err(message) => me.emit(Event::MessagesError { conv_id: conv, message, request }),
                Ok(p) => {
                    me.emit(Event::MessagesReceived {
                        conv_id: conv.clone(),
                        messages: p.messages.clone(),
                        next_cursor: p.next,
                        has_more: p.more,
                        first_page,
                        request,
                    });
                    if first_page && known {
                        me.sync(&conv);
                    }
                    if known {
                        me.refresh_page(&conv, &p.messages, first_page);
                    }
                    me.check_videos(&p.messages);
                }
            }
        });
    }

    pub fn scan_history(&self, conv_id: &str, cursor: &str) {
        let (me, conv_id, cursor) = (self.0.clone(), conv_id.to_owned(), cursor.to_owned());
        self.0.spawn(async move {
            let (p, error) = match me.history_page(&conv_id, &cursor, 50).await {
                Ok(p) => (p, String::new()),
                Err(e) => (Page { messages: Vec::new(), next: String::new(), more: false }, e),
            };
            me.emit(Event::HistoryScanned { conv_id, messages: p.messages, next: p.next, more: p.more, error });
        });
    }

    pub fn refresh_message(&self, conv_id: &str, msg_id: &str) {
        let (me, conv, id) = (self.0.clone(), conv_id.to_owned(), msg_id.to_owned());
        if !id.is_empty() {
            self.0.spawn(async move { _ = me.refresh_message(&conv, &id).await });
        }
    }

    pub fn stored_bytes(&self) -> u64 {
        self.0.hist.lock().db.bytes()
    }

    pub fn nothing_of(&self, uid: &str) -> bool {
        !self.0.hist.lock().db.has_of(uid) && !self.0.account_dirs().iter().any(|d| d.exists())
    }

    pub fn nothing_stored(&self) -> bool {
        self.0.hist.lock().db.is_empty() && !self.0.account_dirs().iter().any(|d| d.exists())
    }

    pub fn clear_stored(&self) {
        let mut h = self.0.hist.lock();
        h.db.clear();
        h.synced.clear();
    }
}
