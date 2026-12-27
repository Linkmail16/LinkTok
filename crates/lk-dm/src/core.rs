use crate::Net;
use crate::conv::{Conv, Conversation, INBOX_GROUPS, INBOX_PRIVATE, INBOX_REQUESTS, Profile, Streak, TypingUser, apply_status, is_starred};
use crate::event::Event;
use crate::history::Hist;
use crate::json::{Js, first_url, parse as json};
use crate::message::{Extra, Kind, Message, parse};
use crate::pb::{Fields, Pb};
use crate::settings::Settings;
use crate::stickers::Favorites;
use crate::transfers::Transfers;
use crate::util::{Dirs, now_ms, uuid};
use crate::{RealNet, wire};
use crossbeam_channel::Sender;
use lk_lang::tr;
use lk_model::User;
use lk_net::{Account, AccountEvent, WsMessage, WsSender};
use parking_lot::Mutex;
use std::collections::{HashMap, HashSet, VecDeque};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicI32, AtomicU64, Ordering::SeqCst};
use std::sync::{Arc, Weak};
use std::time::Duration;
use tokio::sync::{Notify, Semaphore, oneshot, watch};
use tokio::task::JoinHandle;

const MAX_REQUEST_PAGES: i32 = 5;
const MAX_WAIT: Duration = Duration::from_secs(60);
const MAX_PRIVATE_PAGES: i32 = 6;
const MAX_GROUP_PAGES: i32 = 3;
pub(crate) const CLOSED: &str = "La sesión se cerró";
pub(crate) fn no_connection() -> &'static str {
    tr!("Sin conexión con el servidor de mensajes")
}

#[derive(Clone)]
pub(crate) struct Bus {
    tx: Sender<Event>,
    ring: Arc<Notify>,
}

impl Bus {
    pub fn emit(&self, e: Event) {
        let _ = self.tx.send(e);
        self.ring.notify_one();
    }
}

#[derive(Clone)]
pub struct Dm(pub(crate) Arc<Inner>);

pub(crate) struct Pending {
    pub conv: String,
    pub sent_at: i64,
    pub group_clip: bool,
}

#[derive(Default)]
pub(crate) struct State {
    pub started: bool,
    pub connected: bool,
    pub ws_failures: u32,
    pub inbox_busy: i32,
    pub inbox_generation: u64,
    inbox_failures: u32,
    pub status_failed: bool,
    pub unread_total: i32,
    pub own: String,
    pub active: String,
    pub open: String,
    pub convs: HashMap<String, Conv>,
    pub bg_asked: HashSet<String>,
    pub streaks: HashMap<String, Streak>,
    pub users: HashMap<String, Profile>,
    pub users_pending: HashSet<String>,
    users_failed: HashSet<String>,
    users_retrying: bool,
    pub pending: HashMap<String, Pending>,
    pub arriving: HashMap<String, VecDeque<(i32, Message, bool)>>,
    pub waiters: HashMap<i32, oneshot::Sender<lk_net::Result<Vec<u8>>>>,
    pub typing: HashMap<String, i64>,
    pub typing_who: HashMap<String, HashMap<String, i64>>,
    pub typing_sent: HashMap<String, i64>,
    read_queue: VecDeque<String>,
    pub groups_dirty: HashSet<String>,
    live_states: HashMap<String, i32>,
    live_queue: HashSet<String>,
    live_pending: HashSet<String>,
    live_revision: i32,
    pub bubble: String,
}

pub(crate) struct Inner {
    pub account: Arc<dyn Account>,
    pub net: Arc<dyn Net>,
    pub bus: Bus,
    pub dirs: Dirs,
    pub settings: Settings,
    pub transfers: Transfers,
    pub state: Mutex<State>,
    pub hist: Mutex<Hist>,
    pub ws: Mutex<Option<WsSender>>,
    pub ws_task: Mutex<Option<JoinHandle<()>>>,
    pub epoch: AtomicU64,
    seq: AtomicI32,
    users_rev: watch::Sender<u64>,
    pub photos: Semaphore,
    pub clips: Mutex<crate::media::Clips>,
    pub favorites: Mutex<Favorites>,
    pub stickers_rev: AtomicI32,
    list_dirty: AtomicBool,
    live_dirty: AtomicBool,
    reading: AtomicBool,
    pub typing_on: AtomicBool,
    pub pending_on: AtomicBool,
    inbox_later: AtomicU64,
    pub groups_later: AtomicU64,
    pub me: Weak<Inner>,
}

impl Drop for Inner {
    fn drop(&mut self) {
        if let Some(t) = self.ws_task.get_mut().take() {
            t.abort();
        }
        self.bus.ring.notify_one();
    }
}

pub(crate) type Me = Arc<Inner>;

#[derive(Clone)]
pub(crate) struct Target {
    pub id: String,
    pub short_id: u64,
    pub kind: i32,
    pub inbox: i32,
    pub request: bool,
}

impl Target {
    pub fn pb(&self) -> Pb {
        Pb::new().str(1, &self.id).varint(2, self.short_id).varint(3, self.kind as u64)
    }

    pub fn pb_kind(&self) -> Pb {
        Pb::new().str(1, &self.id).varint(2, self.kind as u64).varint(3, self.short_id)
    }
}

impl State {
    pub fn target(&self, conv: &str) -> Option<Target> {
        self.convs.get(conv).map(|c| Target { id: c.id.clone(), short_id: c.short_id, kind: c.kind, inbox: c.inbox, request: c.request })
    }

    pub fn name(&self, uid: &str) -> String {
        self.users.get(uid).map(|u| u.name().to_owned()).unwrap_or_default()
    }

    pub fn user(&self, uid: &str) -> User {
        self.users.get(uid).map(|u| u.user.clone()).unwrap_or_default()
    }

    pub fn enrich(&self, m: &mut Message) {
        let u = self.user(&m.sender);
        m.sender_name = self.convs.get(&m.conv_id).and_then(|c| c.nicks.get(&m.sender)).cloned().unwrap_or(if u.nickname.is_empty() {
            u.username.clone()
        } else {
            u.nickname
        });
        m.sender_username = u.username;
        m.sender_avatar = u.avatar;
        if !m.live_uid.is_empty() {
            let owner = self.user(&m.live_uid);
            m.live_username = owner.username;
            if !owner.avatar.is_empty() {
                m.image = owner.avatar;
            }
        }
        m.localize(&self.own);
        if let Some(w) = &mut m.whisper {
            let who: Vec<String> =
                w.uids.iter().map(|u| if *u == self.own { tr!("ti").to_owned() } else { self.name(u) }).filter(|n| !n.is_empty()).collect();
            let who = who.join(", ");
            w.text = match (w.except, m.mine, who.is_empty()) {
                (true, _, true) => tr!("Oculto para alguien").into(),
                (true, ..) => tr!("Oculto para %1", who),
                (_, false, _) => tr!("Solo tú y quien lo envió lo ven").into(),
                (_, _, true) => tr!("Solo lo ve una persona").into(),
                _ => tr!("Solo lo ve %1", who),
            };
        }
        if let Some(q) = &mut m.quote {
            q.mine = !q.uid.is_empty() && q.uid == self.own;
            q.name = if q.mine { tr!("ti").into() } else { self.name(&q.uid) };
        }
    }
}

impl Inner {
    pub fn emit(&self, e: Event) {
        self.bus.emit(e);
    }

    pub fn own(&self) -> String {
        self.state.lock().own.clone()
    }

    pub fn epoch(&self) -> u64 {
        self.epoch.load(SeqCst)
    }

    pub fn next_seq(&self) -> i32 {
        self.seq.fetch_add(1, SeqCst)
    }

    pub fn spawn<F: Future<Output = ()> + Send + 'static>(&self, f: F) {
        lk_net::rt().spawn(f);
    }

    pub fn debounce(self: &Me, counter: fn(&Inner) -> &AtomicU64, after: u64, f: fn(&Me)) {
        let turn = counter(self).fetch_add(1, SeqCst) + 1;
        let (weak, epoch) = (Arc::downgrade(self), self.epoch());
        self.spawn(async move {
            tokio::time::sleep(Duration::from_millis(after)).await;
            if let Some(me) = weak.upgrade()
                && counter(&me).load(SeqCst) == turn
                && me.epoch() == epoch
            {
                f(&me);
            }
        });
    }

    pub async fn im_post(&self, path: &str, cmd: i32, inbox: i32, inner: Pb) -> lk_net::Result<Vec<u8>> {
        self.im_call(path, cmd, inbox, inner, false).await
    }

    pub async fn im_read(&self, path: &str, cmd: i32, inbox: i32, inner: Pb) -> lk_net::Result<Vec<u8>> {
        self.im_call(path, cmd, inbox, inner, true).await
    }

    async fn im_call(&self, path: &str, cmd: i32, inbox: i32, inner: Pb, reads: bool) -> lk_net::Result<Vec<u8>> {
        let epoch = self.epoch();
        let a = &*self.account;
        a.servers_ready().await;
        if self.epoch() != epoch {
            return Err(CLOSED.into());
        }
        let body = wire::request_body(a, cmd, self.next_seq(), inbox, cmd, &inner.0, false);
        let request = wire::im_request(a, path, body);
        let r = if reads { self.net.read(request) } else { self.net.send(request) }.await;
        if self.epoch() != epoch {
            return Err(CLOSED.into());
        }
        let r = r?;
        if !r.set_cookies.is_empty() {
            a.absorb_set_cookies(&r.set_cookies);
        }
        if r.status != 200 {
            return Err(format!("HTTP {}", r.status));
        }
        let top = Fields::try_parse(&r.body).filter(|f| !f.is_empty()).ok_or_else(|| tr!("Respuesta inválida del servidor de mensajes"))?;
        if top.varint(3) != 0 {
            let msg = top.str(4);
            return Err(if msg.is_empty() { tr!("Error %1", top.varint(3)) } else { msg });
        }
        Ok(top.sub(6).bytes(cmd).to_vec())
    }

    pub fn ws_send(&self, frame: Vec<u8>) {
        if let Some(ws) = &*self.ws.lock() {
            let _ = ws.0.send(WsMessage::Binary(frame.into()));
        }
    }

    pub fn ws_command(&self, cmd: i32, inbox: i32, body_field: i32, inner: &[u8], signed: bool) -> i32 {
        let seq = self.next_seq();
        self.ws_command_as(seq, cmd, inbox, body_field, inner, signed);
        seq
    }

    fn ws_command_as(&self, seq: i32, cmd: i32, inbox: i32, body_field: i32, inner: &[u8], signed: bool) {
        let a = &*self.account;
        let request = wire::request_body(a, cmd, seq, inbox, body_field, inner, signed);
        self.ws_send(wire::ws_frame(a, seq, &request, signed));
    }

    pub async fn ws_request(&self, cmd: i32, inbox: i32, inner: Pb) -> lk_net::Result<Vec<u8>> {
        let (tx, rx) = oneshot::channel();
        let seq = self.next_seq();
        {
            let mut st = self.state.lock();
            if !st.connected {
                return Err(no_connection().into());
            }
            st.waiters.insert(seq, tx);
        }
        self.ws_command_as(seq, cmd, inbox, cmd, &inner.0, true);
        match tokio::time::timeout(Duration::from_secs(10), rx).await {
            Ok(Ok(r)) => r,
            Ok(Err(_)) => Err(CLOSED.into()),
            Err(_) => {
                self.state.lock().waiters.remove(&seq);
                Err(tr!("TikTok no respondió").into())
            }
        }
    }

    fn set_own(&self, uid: &str) {
        {
            let mut st = self.state.lock();
            if st.own == uid {
                return;
            }
            st.own = uid.to_owned();
        }
        self.hist.lock().db.set_owner(uid);
        self.emit(Event::OwnUidChanged);
    }

    pub fn start(self: &Me) {
        if !self.account.has_session() {
            return;
        }
        if self.own().is_empty() {
            self.set_own(&self.account.me().uid);
        }
        {
            let mut st = self.state.lock();
            st.started = true;
            if self.dirs.settings {
                st.bubble = self.settings.get("dm/bubble");
            }
        }
        self.refresh_inbox();
        self.connect_ws();
        self.recent_status();
    }

    pub fn recent_status(self: &Me) {
        let since = (now_ms() - 3 * 86_400_000) * 1000;
        for inbox in [INBOX_PRIVATE, INBOX_GROUPS] {
            let me = self.clone();
            self.spawn(async move { me.fetch_status(inbox, since).await });
        }
    }

    pub fn stop(&self) {
        self.epoch.fetch_add(1, SeqCst);
        if let Some(t) = self.ws_task.lock().take() {
            t.abort();
        }
        *self.ws.lock() = None;
        self.hist.lock().forget();
        self.set_own("");
        let was = {
            let mut st = self.state.lock();
            let was = st.connected;
            let old = std::mem::take(&mut *st);
            st.unread_total = old.unread_total;
            st.inbox_generation = old.inbox_generation + 1;
            st.live_states = old.live_states;
            st.live_revision = old.live_revision;
            st.bubble = old.bubble;
            self.recompute_unread(&mut st);
            was
        };
        self.users_rev.send_modify(|n| *n += 1);
        if was {
            self.emit(Event::ConnectedChanged);
        }
        self.emit(Event::LoadingChanged);
        self.list_changed();
    }

    pub fn refresh_inbox(self: &Me) {
        if !self.account.has_session() {
            return;
        }
        let generation = {
            let mut st = self.state.lock();
            st.inbox_generation += 1;
            st.inbox_busy = 0;
            st.inbox_generation
        };
        for inbox in [INBOX_PRIVATE, INBOX_GROUPS, INBOX_REQUESTS] {
            self.inbox_begins(generation);
            let me = self.clone();
            self.spawn(async move { me.fetch_inbox(inbox, generation).await });
        }
    }

    pub fn refresh_inbox_later(self: &Me) {
        self.debounce(|i| &i.inbox_later, 1500, Inner::refresh_inbox);
    }

    fn inbox_begins(&self, generation: u64) -> bool {
        let mut st = self.state.lock();
        if st.inbox_generation != generation {
            return false;
        }
        st.inbox_busy += 1;
        if st.inbox_busy == 1 {
            self.emit(Event::LoadingChanged);
        }
        true
    }

    async fn fetch_inbox(self: Me, inbox: i32, generation: u64) {
        let max = match inbox {
            INBOX_PRIVATE => MAX_PRIVATE_PAGES,
            INBOX_GROUPS => MAX_GROUP_PAGES,
            _ => MAX_REQUEST_PAGES,
        };
        let mut offset = 0;
        for page in 0..max {
            if page > 0 && !self.inbox_begins(generation) {
                return;
            }
            let got = self.im_read("/v2/message/get_by_user_init", 203, inbox, Pb::new().varint(1, offset as u64)).await;
            if self.state.lock().inbox_generation != generation {
                return;
            }
            let next = got.map(|body| self.parse_inbox(inbox, &body));
            let (uids, active) = {
                let mut st = self.state.lock();
                st.inbox_busy -= 1;
                if st.inbox_busy == 0 {
                    self.emit(Event::LoadingChanged);
                }
                self.recompute_unread(&mut st);
                let uids = st.convs.values().flat_map(|c| [Some(c.peer_uid.clone()), c.last.as_ref().map(|m| m.sender.clone())]);
                (uids.flatten().collect(), st.active.clone())
            };
            match next {
                Err(message) => {
                    if page == 0 {
                        self.emit(Event::InboxError { message });
                    }
                    self.inbox_again(generation).await;
                    return;
                }
                Ok(next) => {
                    self.state.lock().inbox_failures = 0;
                    self.with_users(uids, |me| me.list_changed());
                    self.list_changed();
                    self.mark_read(&active);
                    self.queue_read_indexes();
                    match next {
                        Some(n) => offset = n,
                        None => return,
                    }
                }
            }
        }
    }

    async fn inbox_again(self: &Me, generation: u64) {
        let failures = {
            let mut st = self.state.lock();
            st.inbox_failures += 1;
            st.inbox_failures - 1
        };
        lk_net::pause(Duration::from_secs(3 << failures.min(5)).min(MAX_WAIT)).await;
        if self.state.lock().inbox_generation == generation {
            self.refresh_inbox();
        }
    }

    fn parse_inbox(&self, inbox: i32, resp: &[u8]) -> Option<i64> {
        let f = Fields::parse(resp);
        if self.own().is_empty() {
            let mut freq: HashMap<String, i32> = HashMap::new();
            for b in f.all(2) {
                let id = Fields::parse(b).str(1);
                if let [_, _, a, b] = id.split(':').collect::<Vec<_>>()[..] {
                    *freq.entry(a.to_owned()).or_default() += 1;
                    *freq.entry(b.to_owned()).or_default() += 1;
                }
            }
            if let Some((uid, _)) = freq.iter().filter(|(_, n)| **n > 1).max_by_key(|(_, n)| **n) {
                self.set_own(uid);
            }
        }
        let mut st = self.state.lock();
        for b in f.all(2) {
            Self::apply_conversation(&mut st, b, inbox);
        }
        for b in f.all(1) {
            if apply_status(&mut st.streaks, &Fields::parse(b)) {
                continue;
            }
            let m = parse(b, &st.own);
            if let Some(c) = st.convs.get_mut(&m.conv_id)
                && m.kind != Kind::Hidden
                && m.index >= c.last_index
            {
                c.apply_last(&m);
            }
        }
        (f.varint(5) != 0 && f.int(4) > 0).then(|| f.int(4))
    }

    pub fn apply_conversation(st: &mut State, blob: &[u8], inbox: i32) -> Option<String> {
        let cf = Fields::parse(blob);
        let id = cf.str(1);
        if id.is_empty() {
            return None;
        }
        let own = st.own.clone();
        st.convs.entry(id.clone()).or_default().apply(&cf, inbox, &own);
        Some(id)
    }

    pub fn recompute_unread(&self, st: &mut State) {
        let total = st.convs.values().filter(|c| !c.muted && !c.request).map(Conv::unread).sum();
        if total != st.unread_total {
            st.unread_total = total;
            self.emit(Event::UnreadTotalChanged);
        }
    }

    pub fn list_changed(&self) {
        if self.list_dirty.swap(true, SeqCst) {
            return;
        }
        let weak = self.me.clone();
        self.spawn(async move {
            tokio::time::sleep(Duration::from_millis(150)).await;
            if let Some(me) = weak.upgrade() {
                me.list_dirty.store(false, SeqCst);
                let open = me.state.lock().open.clone();
                me.load_background(&open);
                me.emit(Event::ConversationsChanged);
            }
        });
    }

    pub fn background_file(&self, uri: &str) -> PathBuf {
        self.dirs.data.join("backgrounds").join(crate::crypto::sha1_hex(uri) + ".img")
    }

    pub fn conversation_of(&self, st: &State, c: &Conv) -> Conversation {
        let group = c.kind != 1;
        let (mut name, mut avatar, mut username) = (c.name.clone(), c.avatar.clone(), String::new());
        let peer = if group { None } else { st.users.get(&c.peer_uid) };
        if let Some(p) = peer {
            name = p.name().to_owned();
            avatar = p.user.avatar.clone();
            username = p.user.username.clone();
        }
        if name.is_empty() {
            name = if group { tr!("Grupo") } else { "…" }.into();
        }
        let mut last_text = String::new();
        if let Some(last) = &c.last {
            let mut last = last.clone();
            st.enrich(&mut last);
            last_text = last.preview_text();
            if !last_text.is_empty() {
                if last.mine {
                    last_text = tr!("Tú: %1", last_text);
                } else if group && last.kind != Kind::System && !last.sender_name.is_empty() {
                    last_text = format!("{}: {last_text}", last.sender_name);
                }
            }
        }
        let streak = st.streaks.get(&c.id).copied().unwrap_or_default();
        let file = (!c.bg_uri.is_empty()).then(|| self.background_file(&c.bg_uri)).filter(|f| f.exists());
        Conversation {
            id: c.id.clone(),
            is_group: group,
            name,
            username,
            avatar,
            peer_uid: c.peer_uid.clone(),
            members: c.members,
            unread: c.unread(),
            muted: c.muted,
            last_time: c.last_time,
            last_text,
            pinned: c.pinned != 0,
            starred: c.starred,
            streak: streak.days,
            streak_level: streak.level,
            streak_warn: streak.warn,
            streak_lit_until: streak.lit_until,
            streak_deadline: streak.deadline,
            request: c.request,
            peer_read: c.peer_read,
            peer_seen: c.peer_seen,
            description: c.description.clone(),
            join_approval: c.join_approval,
            member_limit: c.member_limit,
            my_role: group.then(|| c.role(&st.own)),
            typing: st.typing.contains_key(&c.id),
            has_background: !c.bg_uri.is_empty(),
            background: file,
            blocked: peer.is_some_and(|p| p.blocked),
            last_mine: !group && !c.request && c.last.as_ref().is_some_and(|m| m.mine && m.kind != Kind::System),
            last_seen: c.peer_read > 0 && c.last_index > 0 && c.last_index <= c.peer_read,
            read_known: c.read_fetched || c.peer_read > 0,
        }
    }

    fn missing(st: &State, uids: &[String]) -> Vec<String> {
        let mut out: Vec<String> = Vec::new();
        for u in uids {
            if !u.is_empty() && u != "0" && !st.users.contains_key(u) && !out.contains(u) {
                out.push(u.clone());
            }
        }
        out
    }

    pub async fn ensure_users(self: &Me, uids: &[String]) -> bool {
        let epoch = self.epoch();
        let mut rev = self.users_rev.subscribe();
        let missing = {
            let mut st = self.state.lock();
            let missing = Self::missing(&st, uids);
            let fetch: Vec<String> = missing.iter().filter(|u| st.users_pending.insert((*u).clone())).cloned().collect();
            for batch in fetch.chunks(20) {
                let (me, batch) = (self.clone(), batch.to_vec());
                self.spawn(async move { me.fetch_users(batch, epoch).await });
            }
            missing
        };
        loop {
            if self.epoch() != epoch {
                return false;
            }
            if missing.iter().all(|u| self.state.lock().users.contains_key(u)) {
                return true;
            }
            if rev.changed().await.is_err() {
                return false;
            }
        }
    }

    pub fn with_users(self: &Me, uids: Vec<String>, f: impl FnOnce(&Me) + Send + 'static) {
        let ready = Self::missing(&self.state.lock(), &uids).is_empty();
        if ready {
            return f(self);
        }
        let me = self.clone();
        self.spawn(async move {
            if me.ensure_users(&uids).await {
                f(&me);
            }
        });
    }

    pub async fn refresh_peer(self: Me, conv: String) {
        let uid = self.state.lock().convs.get(&conv).filter(|c| c.kind == 1).map(|c| c.peer_uid.clone()).unwrap_or_default();
        if !uid.is_empty() {
            let epoch = self.epoch();
            self.clone().fetch_users(vec![uid], epoch).await;
            self.list_changed();
        }
    }

    async fn fetch_users(self: Me, batch: Vec<String>, epoch: u64) {
        let r = self.net.read(wire::profiles_request(&*self.account, &batch)).await;
        let (obj, problem) = match &r {
            Ok(r) => (json(&r.body), if r.status == 200 { None } else { Some(format!("HTTP {}", r.status)) }),
            Err(e) => (serde_json::Value::Null, Some(e.clone())),
        };
        let problem = problem.or_else(|| (!obj.is_object()).then(|| "respuesta vacía".to_owned()));
        if let Some(e) = &problem {
            log::warn!("dm: perfiles: {e}");
        }
        if self.epoch() != epoch {
            return;
        }
        {
            let mut st = self.state.lock();
            for v in obj["users"].list() {
                let p = &v["im_user_profile"];
                let mut u = User {
                    uid: p["user_id_str"].text(),
                    username: p["unique_id"].text(),
                    nickname: p["nick_name"].text(),
                    ..Default::default()
                };
                let (mine_to, to_me) = (p["follow_status"].int(0), p["follower_status"].int(0));
                u.relation = match mine_to {
                    4 => 3,
                    1.. => mine_to,
                    _ if to_me > 0 => 6,
                    _ => 0,
                };
                for k in ["avatar_small", "avatar_thumb", "avatar_medium"] {
                    let url = first_url(&p["avatars"], k);
                    let plain = !url.is_empty() && !url.split('?').next().unwrap_or_default().ends_with(".webp");
                    if u.avatar.is_empty() || plain {
                        u.avatar = url;
                    }
                    if plain {
                        break;
                    }
                }
                if !u.uid.is_empty() {
                    st.users_failed.remove(&u.uid);
                    st.users.insert(u.uid.clone(), Profile { user: u, blocked: p["block_info"]["block"].flag() });
                }
            }
            for id in batch {
                st.users_pending.remove(&id);
                if problem.is_none() {
                    st.users_failed.remove(&id);
                } else {
                    if !std::mem::replace(&mut st.users_retrying, true) {
                        let me = self.clone();
                        self.spawn(me.missing_users(epoch));
                    }
                    st.users_failed.insert(id.clone());
                }
                st.users.entry(id.clone()).or_insert_with(|| Profile { user: User { uid: id, ..Default::default() }, blocked: false });
            }
        }
        self.users_rev.send_modify(|n| *n += 1);
    }

    fn missing_users(self: Me, epoch: u64) -> lk_net::BoxFuture<'static, ()> {
        Box::pin(async move {
            let mut wait = Duration::from_secs(3);
            loop {
                lk_net::pause(wait).await;
                wait = (wait * 2).min(MAX_WAIT);
                if self.epoch() != epoch {
                    return;
                }
                let batches: Vec<Vec<String>> = {
                    let mut st = self.state.lock();
                    let failed: Vec<String> = st.users_failed.iter().cloned().collect();
                    failed.iter().for_each(|u| _ = st.users_pending.insert(u.clone()));
                    failed.chunks(20).map(<[String]>::to_vec).collect()
                };
                let before: usize = batches.iter().map(Vec::len).sum();
                for batch in batches {
                    self.clone().fetch_users(batch, epoch).await;
                }
                if self.epoch() != epoch {
                    return;
                }
                let left = {
                    let mut st = self.state.lock();
                    st.users_retrying = !st.users_failed.is_empty();
                    st.users_failed.len()
                };
                if left < before {
                    self.list_changed();
                    self.emit(Event::UsersReady);
                }
                if left == 0 {
                    return;
                }
            }
        })
    }

    fn queue_read_indexes(self: &Me) {
        {
            let mut guard = self.state.lock();
            let st = &mut *guard;
            let mut cand: Vec<(i64, &String)> = st
                .convs
                .values()
                .filter(|c| c.kind == 1 && !c.request && !c.read_fetched && c.last.as_ref().is_some_and(|m| m.mine))
                .filter(|c| !(c.peer_read > 0 && c.last_index <= c.peer_read))
                .map(|c| (c.last_time, &c.id))
                .collect();
            cand.sort_by_key(|c| -c.0);
            for (_, id) in cand.into_iter().take(8) {
                if !st.read_queue.contains(id) {
                    st.read_queue.push_back(id.clone());
                }
            }
            if st.read_queue.is_empty() || self.reading.swap(true, SeqCst) {
                return;
            }
        }
        let weak = Arc::downgrade(self);
        self.spawn(async move {
            loop {
                tokio::time::sleep(Duration::from_secs(20)).await;
                let Some(me) = weak.upgrade() else { return };
                let next = me.state.lock().read_queue.pop_front();
                if let Some(id) = next {
                    me.fetch_read_index(&id);
                }
                if me.state.lock().read_queue.is_empty() {
                    me.reading.store(false, SeqCst);
                    return;
                }
            }
        });
    }

    async fn read_indexes(&self, t: &Target) -> lk_net::Result<Vec<(String, i64)>> {
        let inner = Pb::new().varint(1, t.short_id).varint(2, t.kind as u64).str(3, &t.id);
        let body = self.im_read("/v3/conversation/get_read_index", 2000, t.inbox, inner).await?;
        let own = self.own();
        let all =
            Fields::parse(&body).all(1).map(Fields::parse).map(|p| (p.varint(1).to_string(), p.int(3))).filter(|p| p.0 != own).collect();
        Ok(all)
    }

    pub fn fetch_read_index(self: &Me, conv: &str) {
        let t = {
            let mut st = self.state.lock();
            let Some(t) = st.target(conv).filter(|t| t.kind == 1 && !t.request) else { return };
            if let Some(c) = st.convs.get_mut(conv) {
                c.read_fetched = true;
            }
            t
        };
        let me = self.clone();
        self.spawn(async move {
            let got = me.read_indexes(&t).await;
            let mut st = me.state.lock();
            let Some(c) = st.convs.get_mut(&t.id) else { return };
            let Ok(all) = got else {
                c.read_fetched = false;
                return;
            };
            me.list_changed();
            let best = all.iter().map(|p| p.1).max().unwrap_or(0);
            if best > c.peer_read {
                c.peer_read = best;
                me.emit(Event::ReadIndexChanged { conv_id: t.id, index: best });
            }
        });
    }

    async fn fetch_status(self: Me, inbox: i32, mut cursor: i64) {
        for _ in 0..=30 {
            let entry = Pb::new().varint(1, inbox as u64).varint(2, cursor as u64).varint(3, 50).varint(4, 8);
            let Ok(body) = self.im_read("/v1/message/get_by_user_combo", 204, 0, Pb::new().bytes(1, entry)).await else {
                self.state.lock().status_failed = true;
                return;
            };
            let (mut changed, mut next) = (false, 0);
            for e in Fields::parse(&body).all(1).map(Fields::parse).filter(|e| e.varint(1) as i32 == inbox) {
                let mut st = self.state.lock();
                for m in e.all(2) {
                    changed |= apply_status(&mut st.streaks, &Fields::parse(m));
                }
                next = if e.varint(4) != 0 { e.int(5) } else { 0 };
            }
            if changed {
                self.list_changed();
            }
            if next <= 0 {
                return;
            }
            cursor = next;
        }
    }

    fn live_state(self: &Me, room: &str) -> i32 {
        if room.is_empty() {
            return 0;
        }
        {
            let mut st = self.state.lock();
            if let Some(s) = st.live_states.get(room) {
                return *s;
            }
            if st.live_pending.contains(room) || !st.live_queue.insert(room.to_owned()) {
                return -1;
            }
        }
        if !self.live_dirty.swap(true, SeqCst) {
            let me = self.clone();
            self.spawn(async move {
                tokio::time::sleep(Duration::from_millis(50)).await;
                me.live_dirty.store(false, SeqCst);
                let rooms: Vec<String> = {
                    let mut st = me.state.lock();
                    let rooms: Vec<String> = st.live_queue.drain().collect();
                    st.live_pending.extend(rooms.iter().cloned());
                    rooms
                };
                for batch in rooms.chunks(20) {
                    let (me, batch) = (me.clone(), batch.to_vec());
                    lk_net::rt().spawn(async move { me.check_live_rooms(batch).await });
                }
            });
        }
        -1
    }

    async fn check_live_rooms(self: Me, batch: Vec<String>) {
        let r = self.net.send(wire::alive_request(&*self.account, &batch)).await;
        let obj = r.map(|r| json(&r.body)).unwrap_or_default();
        {
            let mut st = self.state.lock();
            for o in obj["data"].list() {
                let id = if o["room_id_str"].text().is_empty() { o["room_id"].any() } else { o["room_id_str"].text() };
                st.live_states.insert(id, i32::from(o["alive"].flag()));
            }
            for id in batch {
                st.live_pending.remove(&id);
                st.live_states.entry(id).or_insert(0);
            }
            st.live_revision += 1;
        }
        self.emit(Event::LiveStatusChanged);
    }

    fn set_setting(self: &Me, conv: &str, field: u32, value: bool, action: &'static str) {
        let conv = conv.to_owned();
        let Some(t) = self.state.lock().target(&conv) else {
            return self.emit(Event::ChatActionResult { conv_id: conv, action, ok: false, error: tr!("Chat no encontrado").into() });
        };
        let me = self.clone();
        self.spawn(async move {
            let inner = if action == "star" { t.pb().str(field, "_starred_") } else { t.pb().varint(field, u64::from(value)) };
            let done = match me.im_post("/v1/conversation/set_setting_info", 921, t.inbox, inner).await {
                Err(e) => Err(e),
                Ok(body) => {
                    let body = Fields::parse(&body);
                    let info = body.sub(1);
                    let known = !info.is_empty();
                    let mut st = me.state.lock();
                    let Some(c) = st.convs.get_mut(&conv) else { return };
                    let now = match action {
                        "star" => {
                            c.starred = if known { is_starred(&info) } else { value };
                            c.starred
                        }
                        "pin" => {
                            c.pinned = if known { info.int(7) } else { i64::from(value) };
                            c.pinned != 0
                        }
                        _ => {
                            c.muted = if known { info.varint(6) == 1 } else { value };
                            c.muted
                        }
                    };
                    me.recompute_unread(&mut st);
                    me.list_changed();
                    if now == value { Ok(()) } else { Err(tr!("TikTok no aplicó el cambio").into()) }
                }
            };
            me.chat_action(conv, action, done);
        });
    }

    pub fn chat_action(&self, conv_id: String, action: &'static str, done: lk_net::Result<()>) {
        self.emit(Event::ChatActionResult { conv_id, action, ok: done.is_ok(), error: done.err().unwrap_or_default() });
    }
}

impl Dm {
    pub fn new(account: Arc<dyn Account>, events: Sender<Event>, wake: Arc<dyn Fn() + Send + Sync>) -> Self {
        let dirs = Dirs::default();
        let _ = std::fs::create_dir_all(&dirs.data);
        let db = dirs.data.join("mensajes.db");
        let dm = Self::with(account, events, wake, dirs, Arc::new(RealNet));
        dm.open_store(&db);
        dm
    }

    pub fn with_dirs(account: Arc<dyn Account>, events: Sender<Event>, wake: Arc<dyn Fn() + Send + Sync>, dirs: Dirs) -> Self {
        Self::with(account, events, wake, dirs, Arc::new(RealNet))
    }

    #[doc(hidden)]
    pub fn with(
        account: Arc<dyn Account>,
        events: Sender<Event>,
        wake: Arc<dyn Fn() + Send + Sync>,
        dirs: Dirs,
        net: Arc<dyn Net>,
    ) -> Self {
        let settings = Settings::new(dirs.settings);
        let bus = Bus { tx: events, ring: Arc::default() };
        let state = State { bubble: settings.get("dm/bubble"), ..Default::default() };
        let inner = Arc::new_cyclic(|me| Inner {
            account,
            net,
            transfers: Transfers::new(bus.clone()),
            bus: bus.clone(),
            dirs,
            settings,
            state: Mutex::new(state),
            hist: Mutex::default(),
            ws: Mutex::default(),
            ws_task: Mutex::default(),
            epoch: AtomicU64::new(1),
            seq: AtomicI32::new(10001),
            users_rev: watch::Sender::new(0),
            photos: Semaphore::new(4),
            clips: Mutex::default(),
            favorites: Mutex::default(),
            stickers_rev: AtomicI32::new(0),
            list_dirty: AtomicBool::default(),
            live_dirty: AtomicBool::default(),
            reading: AtomicBool::default(),
            typing_on: AtomicBool::default(),
            pending_on: AtomicBool::default(),
            inbox_later: AtomicU64::default(),
            groups_later: AtomicU64::default(),
            me: me.clone(),
        });
        let weak = Arc::downgrade(&inner);
        inner.spawn(async move {
            loop {
                bus.ring.notified().await;
                wake();
                if weak.strong_count() == 0 {
                    return;
                }
            }
        });
        inner.clean_cache();
        let weak = Arc::downgrade(&inner);
        inner.account.subscribe(Box::new(move |e| {
            let Some(me) = weak.upgrade() else { return };
            match e {
                AccountEvent::Me(user) => {
                    if !user.uid.is_empty() {
                        me.set_own(&user.uid);
                    }
                    if !me.state.lock().started {
                        me.start();
                    }
                }
                AccountEvent::Removed(uid, others) => {
                    me.stop();
                    let mut h = me.hist.lock();
                    if others {
                        h.db.clear_of(&uid)
                    } else {
                        h.db.clear()
                    }
                    h.synced.clear();
                    drop(h);
                    me.forget_stickers();
                    for dir in me.account_dirs() {
                        let _ = std::fs::remove_dir_all(dir);
                    }
                    let mut s = me.state.lock();
                    s.bg_asked.clear();
                    s.bubble.clear();
                }
                AccountEvent::Forgotten(uid) => {
                    me.hist.lock().db.clear_of(&uid);
                    let _ = std::fs::remove_dir_all(me.dirs.cache.join("dmmedia"));
                }
                AccountEvent::LoggedOut => me.stop(),
            }
        }));
        Self(inner)
    }

    pub fn open_store(&self, path: &Path) -> bool {
        self.0.hist.lock().db.open(path)
    }

    pub fn connected(&self) -> bool {
        self.0.state.lock().connected
    }

    pub fn unread_total(&self) -> i32 {
        self.0.state.lock().unread_total
    }

    pub fn loading(&self) -> bool {
        self.0.state.lock().inbox_busy > 0
    }

    pub fn own_uid(&self) -> String {
        self.0.own()
    }

    pub fn live_revision(&self) -> i32 {
        self.0.state.lock().live_revision
    }

    pub fn request_count(&self) -> i32 {
        self.0.state.lock().convs.values().filter(|c| c.request).count() as i32
    }

    pub fn request_unread(&self) -> i32 {
        self.0.state.lock().convs.values().filter(|c| c.request).map(Conv::unread).sum()
    }

    pub fn stickers_rev(&self) -> i32 {
        self.0.stickers_rev.load(SeqCst)
    }

    pub fn bubble(&self) -> String {
        self.0.state.lock().bubble.clone()
    }

    pub fn set_bubble(&self, id: &str) {
        {
            let mut st = self.0.state.lock();
            if st.bubble == id {
                return;
            }
            st.bubble = id.to_owned();
        }
        self.0.settings.set("dm/bubble", id);
        self.0.emit(Event::BubbleChanged);
    }

    pub fn transfers(&self) -> Transfers {
        self.0.transfers.clone()
    }

    pub fn start(&self) {
        self.0.start();
    }

    pub fn stop(&self) {
        self.0.stop();
    }

    pub fn language_changed(&self) {
        self.0.language_changed();
    }

    pub fn refresh_inbox(&self) {
        self.0.refresh_inbox();
    }

    fn list(&self, request: bool) -> Vec<Conversation> {
        let st = self.0.state.lock();
        let mut list: Vec<&Conv> = st.convs.values().filter(|c| c.request == request).collect();
        list.sort_by_key(|c| (if request { 0 } else { -c.pinned }, -c.last_time));
        list.into_iter().map(|c| self.0.conversation_of(&st, c)).collect()
    }

    pub fn conversations(&self) -> Vec<Conversation> {
        self.list(false)
    }

    pub fn requests(&self) -> Vec<Conversation> {
        self.list(true)
    }

    pub fn conversation(&self, conv_id: &str) -> Option<Conversation> {
        let st = self.0.state.lock();
        st.convs.get(conv_id).map(|c| self.0.conversation_of(&st, c))
    }

    pub fn fetch_read_index(&self, conv_id: &str) {
        self.0.fetch_read_index(conv_id);
    }

    pub fn fetch_readers(&self, conv_id: &str, msg_id: &str, index: i64) {
        let me = self.0.clone();
        let Some(t) = me.state.lock().target(conv_id).filter(|t| !t.request) else { return };
        let msg_id = msg_id.to_owned();
        self.0.spawn(async move {
            let (all, error) = match me.read_indexes(&t).await {
                Ok(all) => (all, String::new()),
                Err(e) => (Vec::new(), e),
            };
            let uids: Vec<String> = all.into_iter().filter(|p| p.1 >= index).map(|p| p.0).collect();
            if me.ensure_users(&uids).await {
                let users = uids.iter().map(|u| me.state.lock().user(u)).collect();
                me.emit(Event::ReadersReady { conv_id: t.id, msg_id, users, error });
            }
        });
    }

    pub fn live_state(&self, room_id: &str) -> i32 {
        self.0.live_state(room_id)
    }

    pub fn is_typing(&self, conv_id: &str) -> bool {
        self.0.state.lock().typing.contains_key(conv_id)
    }

    pub fn typing_names(&self, conv_id: &str) -> Vec<String> {
        self.typing_users(conv_id).into_iter().map(|u| u.name).collect()
    }

    pub fn typing_users(&self, conv_id: &str) -> Vec<TypingUser> {
        let (st, now) = (self.0.state.lock(), now_ms());
        let who = st.typing_who.get(conv_id).into_iter().flatten().filter(|(_, until)| **until >= now);
        let mut out: Vec<TypingUser> = who
            .map(|(uid, _)| TypingUser { uid: uid.clone(), name: st.name(uid), avatar: st.user(uid).avatar })
            .filter(|u| !u.name.is_empty())
            .collect();
        out.sort_by(|a, b| a.uid.cmp(&b.uid));
        out
    }

    pub fn set_pinned(&self, conv_id: &str, pinned: bool) {
        self.0.set_setting(conv_id, 4, pinned, "pin");
    }

    pub fn set_muted(&self, conv_id: &str, muted: bool) {
        self.0.set_setting(conv_id, 5, muted, "mute");
    }

    pub fn set_starred(&self, conv_id: &str, starred: bool) {
        self.0.set_setting(conv_id, if starred { 10 } else { 9 }, starred, "star");
    }

    pub fn set_blocked(&self, conv_id: &str, blocked: bool) {
        let (me, conv) = (self.0.clone(), conv_id.to_owned());
        let uid = me.state.lock().convs.get(conv_id).filter(|c| c.kind == 1).map(|c| c.peer_uid.clone()).unwrap_or_default();
        if uid.is_empty() {
            return me.chat_action(conv, "block", Err(tr!("Solo se puede bloquear en chats privados").into()));
        }
        self.0.spawn(async move {
            let done = me.account.block_user(&uid, blocked).await;
            if done.is_ok() {
                if let Some(u) = me.state.lock().users.get_mut(&uid) {
                    u.blocked = blocked;
                }
                me.list_changed();
            }
            me.chat_action(conv, "block", done);
        });
    }

    pub fn mark_blocked(&self, uid: &str, blocked: bool) {
        let changed = self.0.state.lock().users.get_mut(uid).is_some_and(|u| std::mem::replace(&mut u.blocked, blocked) != blocked);
        if changed {
            self.0.list_changed();
        }
    }

    pub fn accept_request(&self, conv_id: &str) {
        let (me, conv_id) = (self.0.clone(), conv_id.to_owned());
        let uid = me.state.lock().convs.get(&conv_id).filter(|c| c.request).map(|c| c.peer_uid.clone()).unwrap_or_default();
        if uid.is_empty() {
            return me.emit(Event::AcceptResult { conv_id, ok: false, error: tr!("No es una solicitud de mensajes").into() });
        }
        self.0.spawn(async move {
            let done = me.account.accept_message_request(&conv_id, &uid).await;
            if done.is_ok() {
                {
                    let mut st = me.state.lock();
                    if let Some(c) = st.convs.get_mut(&conv_id) {
                        c.request = false;
                    }
                    me.recompute_unread(&mut st);
                }
                me.list_changed();
                me.refresh_inbox_later();
            }
            me.emit(Event::AcceptResult { conv_id, ok: done.is_ok(), error: done.err().unwrap_or_default() });
        });
    }

    pub fn translate_message(&self, msg_id: &str, text: &str) {
        let (me, msg_id, text) = (self.0.clone(), msg_id.to_owned(), text.to_owned());
        self.0.spawn(async move {
            let (text, error) = match me.account.translate(&text, lk_lang::code()).await {
                Ok(t) => (t, String::new()),
                Err(e) => (String::new(), e),
            };
            me.emit(Event::TranslationReady { msg_id, text, error });
        });
    }

    pub fn new_client_id(&self) -> String {
        uuid()
    }
}

impl Message {
    pub fn covers(&self) -> &[String] {
        match &self.extra {
            Some(Extra::Banner { covers, .. }) => covers,
            _ => &self.music_covers,
        }
    }
}
