#![allow(dead_code)]
use base64::Engine;
use base64::engine::general_purpose::STANDARD;
use lk_dm::pb::Fields;
use lk_dm::{Conversation, Event, Extra, Message, Net, Reaction};
use lk_model::User;
use lk_net::{Account, AccountEvent, BoxFuture, Request, Response, Result, Servers, WsMessage, WsReceiver, WsSender};
use parking_lot::Mutex;
use serde_json::{Map, Value, json};
use std::collections::HashMap;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering::SeqCst};
use tokio::sync::mpsc;

pub fn b64(b: impl AsRef<[u8]>) -> String {
    STANDARD.encode(b)
}

pub fn unb64(v: &Value) -> Vec<u8> {
    STANDARD.decode(v.as_str().unwrap_or_default()).unwrap()
}

pub fn norm(v: &Value) -> Value {
    match v {
        Value::Bool(false) => Value::Null,
        Value::String(s) if s.is_empty() => Value::Null,
        Value::String(s) if s.contains('\u{fffd}') => {
            let mut s = s.clone();
            while s.contains("\u{fffd}\u{fffd}") {
                s = s.replace("\u{fffd}\u{fffd}", "\u{fffd}");
            }
            json!(s)
        }
        Value::Number(n) => {
            let f = (n.as_f64().unwrap() * 1e5).round() / 1e5;
            if f == 0.0 { Value::Null } else { json!(f) }
        }
        Value::Array(a) if a.is_empty() => Value::Null,
        Value::Array(a) => a.iter().map(norm).collect(),
        Value::Object(o) => {
            let m: Map<String, Value> = o.iter().map(|(k, v)| (k.clone(), norm(v))).filter(|(_, v)| !v.is_null()).collect();
            if m.is_empty() { Value::Null } else { Value::Object(m) }
        }
        other => other.clone(),
    }
}

fn reactions(r: &[Reaction]) -> Value {
    serde_json::to_value(r).unwrap()
}

pub fn message(m: &Message) -> Value {
    let units = |at: usize| m.text[..at].encode_utf16().count();
    let mut o = json!({
        "convId": m.conv_id, "id": m.id, "index": m.index, "time": m.time, "sender": m.sender, "mine": m.mine, "msgType": m.msg_type,
        "clientId": m.client_id, "kind": m.kind.as_str(), "text": m.text, "bubble": m.bubble, "title": m.title, "image": m.image,
        "cover": m.cover, "videoId": m.video_id, "videoUid": m.video_uid, "gone": m.gone, "mediaUri": m.media.uri, "mediaUrl": m.media.url,
        "mediaKey": m.media.key, "thumbUrl": m.media.thumb_url, "thumbKey": m.media.thumb_key, "mediaW": m.media.w, "mediaH": m.media.h,
        "voiceSecs": m.voice_secs, "voiceVid": m.voice_vid, "voiceWave": m.voice_wave, "musicId": m.music_id, "musicCount": m.music_count,
        "musicCovers": m.music_covers, "profileUsername": m.profile_username, "roomId": m.room_id, "liveUid": m.live_uid,
        "liveUsername": m.live_username, "reactions": reactions(&m.reactions), "pinNotice": m.pin_notice, "senderName": m.sender_name,
        "senderUsername": m.sender_username, "senderAvatar": m.sender_avatar, "preview": m.preview, "rawContent": m.raw_content,
        "stickerCard": m.sticker_card, "raw": m.raw, "recallBy": m.recall_by, "recallTarget": m.recall_target, "reactTarget": m.react_target,
        "mentions": m.mentions.iter().map(|x| json!({ "start": units(x.start), "end": units(x.end), "uid": x.uid })).collect::<Vec<_>>(),
    });
    if let Some(c) = &m.call {
        o["callStatus"] = json!(c.status);
        o["callDuration"] = json!(c.duration);
        o["missed"] = json!(c.missed);
        o["videoCall"] = json!(c.video);
    }
    if let Some(w) = &m.whisper {
        o["whisper"] = json!(if w.except { "except" } else { "only" });
        o["whisperUids"] = json!(w.uids);
        o["whisperText"] = json!(w.text);
    }
    if let Some(q) = &m.quote {
        o["quoteId"] = json!(q.id);
        o["quoteUid"] = json!(q.uid);
        o["quoteKind"] = json!(q.kind.as_str());
        o["quoteText"] = json!(q.text);
        o["quoteImage"] = json!(q.image);
        o["quoteName"] = json!(q.name);
    }
    o["extra"] = match &m.extra {
        None => Value::Null,
        Some(Extra::Invite { members, inviter, .. }) => json!({ "members": members, "inviter": inviter }),
        Some(Extra::Streak { days, restore_before }) => json!({ "days": days, "restoreBefore": restore_before }),
        Some(Extra::Card { signature, design }) => json!({ "signature": signature, "design": design }),
        Some(Extra::Poll { options, ends_at, multiple }) => json!({ "options": options, "endsAt": ends_at, "multiple": multiple }),
        Some(Extra::Banner { covers, scene }) => json!({ "covers": covers, "scene": scene }),
        Some(Extra::App { state, scene }) => json!({ "state": state, "scene": scene }),
        Some(Extra::Comment { likes, picture }) => json!({ "likes": likes, "picture": picture }),
    };
    o
}

pub fn conversation(c: &Conversation) -> Value {
    json!({
        "id": c.id, "isGroup": c.is_group, "name": c.name, "username": c.username, "avatar": c.avatar, "peerUid": c.peer_uid,
        "members": c.members, "unread": c.unread, "muted": c.muted, "lastTime": c.last_time, "lastText": c.last_text, "pinned": c.pinned,
        "starred": c.starred, "streak": c.streak, "streakLevel": c.streak_level, "streakWarn": c.streak_warn,
        "streakLitUntil": c.streak_lit_until, "streakDeadline": c.streak_deadline, "request": c.request, "peerRead": c.peer_read,
        "peerSeen": c.peer_seen, "description": c.description, "joinApproval": c.join_approval, "memberLimit": c.member_limit,
        "myRole": c.my_role.map(|r| r.as_str()), "typing": c.typing, "hasBackground": c.has_background,
        "background": c.background.as_ref().map(|_| "file"), "blocked": c.blocked, "lastMine": c.last_mine, "lastSeen": c.last_seen,
        "readKnown": c.read_known,
    })
}

fn user(u: &User) -> Value {
    json!({ "uid": u.uid, "username": u.username, "nickname": u.nickname, "avatar": u.avatar, "relation": u.relation })
}

fn merge(mut a: Value, b: Value) -> Value {
    a.as_object_mut().unwrap().extend(b.as_object().unwrap().clone());
    a
}

pub fn event(e: &Event) -> (&'static str, Value) {
    let list = |m: &[Message]| m.iter().map(message).collect::<Value>();
    match e {
        Event::BubbleChanged => ("bubbleChanged", json!([])),
        Event::StickersChanged => ("stickersChanged", json!([])),
        Event::ConnectedChanged => ("connectedChanged", json!([])),
        Event::UnreadTotalChanged => ("unreadTotalChanged", json!([])),
        Event::LoadingChanged => ("loadingChanged", json!([])),
        Event::OwnUidChanged => ("ownUidChanged", json!([])),
        Event::LiveStatusChanged => ("liveStatusChanged", json!([])),
        Event::ConversationsChanged => ("conversationsChanged", json!([])),
        Event::UsersReady => ("usersReady", json!([])),
        Event::FavoriteStickerResult { added, error } => ("favoriteStickerResult", json!([added, error])),
        Event::PinsReady { conv_id, messages } => ("pinsReady", json!([conv_id, list(messages)])),
        Event::InboxError { message } => ("inboxError", json!([message])),
        Event::MessagesReceived { conv_id, messages, next_cursor, has_more, first_page, request } => {
            ("messagesReceived", json!([conv_id, list(messages), next_cursor, has_more, first_page, request]))
        }
        Event::MessagesError { conv_id, message, request } => ("messagesError", json!([conv_id, message, request])),
        Event::MessagesSynced { conv_id, messages, cursor, has_more, reset } => {
            ("messagesSynced", json!([conv_id, list(messages), cursor, has_more, reset]))
        }
        Event::VideoStates { states } => {
            ("videoStates", json!([states.iter().map(|(k, v)| (k.clone(), json!(if *v { "sí" } else { "no" }))).collect::<Map<_, _>>()]))
        }
        Event::MessageReceived { message: m } => ("messageReceived", json!([message(m)])),
        Event::SendResult { conv_id, client_id, ok, error } => {
            ("sendResult", json!([conv_id, if client_id.len() == 36 { "uuid" } else { client_id }, ok, error]))
        }
        Event::IncomingMessage { message: m, conversation: c } => ("incomingMessage", json!([message(m), conversation(c)])),
        Event::ReadIndexChanged { conv_id, index } => ("readIndexChanged", json!([conv_id, index])),
        Event::ReactionsChanged { conv_id, msg_id, reactions: r, live } => {
            ("reactionsChanged", json!([conv_id, msg_id, reactions(r), live]))
        }
        Event::AcceptResult { conv_id, ok, error } => ("acceptResult", json!([conv_id, ok, error])),
        Event::TypingChanged { conv_id, typing } => ("typingChanged", json!([conv_id, typing])),
        Event::MessageRecalled { conv_id, msg_id, by_uid, by_name } => ("messageRecalled", json!([conv_id, msg_id, by_uid, by_name])),
        Event::MessageRemoved { conv_id, msg_id } => ("messageRemoved", json!([conv_id, msg_id])),
        Event::MessageActionResult { conv_id, msg_id, action, ok, error } => {
            ("messageActionResult", json!([conv_id, msg_id, action, ok, error]))
        }
        Event::GroupMembersReady { conv_id, members } => {
            let all =
                members.iter().map(|m| merge(user(&m.user), json!({ "me": m.me, "groupNick": m.group_nick, "role": m.role.as_str() })));
            ("groupMembersReady", json!([conv_id, all.collect::<Value>()]))
        }
        Event::GroupActionResult { conv_id, action, ok, error } => ("groupActionResult", json!([conv_id, action, ok, error])),
        Event::JoinRequestsReady { conv_id, requests } => {
            let all = requests
                .iter()
                .map(|r| merge(user(&r.user), json!({ "id": r.id, "invitedBy": r.invited_by, "invitedByName": r.invited_by_name })));
            ("joinRequestsReady", json!([conv_id, all.collect::<Value>()]))
        }
        Event::JoinRequestsChanged { conv_id } => ("joinRequestsChanged", json!([conv_id])),
        Event::ChatReady { conv_id, missing } => ("chatReady", json!([conv_id, missing])),
        Event::ChatFailed { error } => ("chatFailed", json!([error])),
        Event::ChatGone { conv_id } => ("chatGone", json!([conv_id])),
        Event::ReadersReady { conv_id, msg_id, users, error } => {
            ("readersReady", json!([conv_id, msg_id, users.iter().map(user).collect::<Value>(), error]))
        }
        Event::TranslationReady { msg_id, text, error } => ("translationReady", json!([msg_id, text, error])),
        Event::PhotoSaved { ok, error } => ("photoSaved", json!([ok, error])),
        Event::ClipReady { msg_id, file, error } => ("clipReady", json!([msg_id, file, error])),
        Event::ClipSaved { ok, error } => ("clipSaved", json!([ok, error])),
        Event::HistoryScanned { conv_id, messages, next, more, error } => {
            ("historyScanned", json!([conv_id, list(messages), next, more, error]))
        }
        Event::GroupJoined { conv_id, pending, error } => ("groupJoined", json!([conv_id, pending, error])),
        Event::StreakRestored { conv_id, error } => ("streakRestored", json!([conv_id, error])),
        Event::GroupLinkRead { invite: g, error } => (
            "groupLinkRead",
            json!([{ "convId": g.conv_id, "inviteId": g.invite_id, "name": g.name, "avatar": g.avatar, "members": g.members }, error]),
        ),
        Event::MessageUpdated { conv_id, message: m } => ("messageUpdated", json!([conv_id, message(m)])),
        Event::ChatActionResult { conv_id, action, ok, error } => ("chatActionResult", json!([conv_id, action, ok, error])),
        Event::Progress { key, percent } => ("progress", json!([key, percent])),
    }
}

pub fn messages_of(e: &Event) -> Vec<Message> {
    match e {
        Event::MessagesReceived { messages, .. }
        | Event::MessagesSynced { messages, .. }
        | Event::PinsReady { messages, .. }
        | Event::HistoryScanned { messages, .. } => messages.clone(),
        Event::MessageReceived { message } | Event::IncomingMessage { message, .. } | Event::MessageUpdated { message, .. } => {
            vec![(**message).clone()]
        }
        _ => Vec::new(),
    }
}

#[derive(Default)]
pub struct FakeNet {
    pub rules: Mutex<Vec<Value>>,
    pub asked: Mutex<Vec<Request>>,
    pub sockets: Mutex<Vec<String>>,
    pub down: AtomicBool,
    pub slow: Mutex<Option<(&'static str, std::time::Duration)>>,
    pub flaky: AtomicBool,
    pub push: Mutex<Option<mpsc::Sender<Result<WsMessage>>>>,
    out: Mutex<Option<mpsc::UnboundedReceiver<WsMessage>>>,
}

impl FakeNet {
    fn rule(&self, r: &Request) -> Option<Value> {
        let f = Fields::parse(&r.body);
        let inner = f.at(&[8, f.varint(1) as i32]);
        let num = |v: &Value| v.as_str().unwrap().parse::<u64>().unwrap();
        let fits = |o: &&Value| {
            r.url.contains(o["url"].as_str().unwrap())
                && o.get("inbox").is_none_or(|i| f.varint(6) == i.as_u64().unwrap())
                && o.get("before").is_none_or(|b| inner.varint(5) == num(b))
                && o.get("offset").is_none_or(|b| inner.varint(1) == num(b))
        };
        self.rules.lock().iter().find(fits).cloned()
    }

    pub fn frames(&self) -> Vec<Vec<u8>> {
        let mut out = Vec::new();
        while let Some(Ok(m)) = self.out.lock().as_mut().map(mpsc::UnboundedReceiver::try_recv) {
            if let WsMessage::Binary(b) = m {
                out.push(b.to_vec());
            }
        }
        out
    }
}

impl Net for FakeNet {
    fn send(&self, r: Request) -> BoxFuture<'static, Result<Response>> {
        let answer = match self.rule(&r) {
            _ if self.down.load(SeqCst) => Err("sin red".into()),
            None => Ok(Response { status: 500, ..Default::default() }),
            Some(o) if o["error"].is_string() => Err(o["error"].as_str().unwrap().to_owned()),
            Some(o) => {
                Ok(Response { status: o["status"].as_u64().unwrap_or(200) as u16, body: unb64(&o["body"]).into(), ..Default::default() })
            }
        };
        let wait = self.slow.lock().filter(|s| r.url.contains(s.0)).map(|s| s.1);
        self.asked.lock().push(r);
        Box::pin(async move {
            if let Some(d) = wait {
                tokio::time::sleep(d).await;
            }
            answer
        })
    }

    fn ws(&self, url: String, _: Vec<(String, String)>, _: String) -> BoxFuture<'static, Result<(WsSender, WsReceiver)>> {
        if self.down.load(SeqCst) {
            return Box::pin(async { Err("sin red".into()) });
        }
        self.sockets.lock().push(url);
        let (in_tx, in_rx) = mpsc::channel(64);
        let (out_tx, out_rx) = mpsc::unbounded_channel();
        *self.push.lock() = (!self.flaky.load(SeqCst)).then_some(in_tx);
        *self.out.lock() = Some(out_rx);
        Box::pin(async { Ok((WsSender(out_tx), WsReceiver(in_rx))) })
    }
}

type Listener = Box<dyn Fn(AccountEvent) + Send + Sync>;
pub struct FakeAccount {
    pub me: User,
    pub net: Arc<FakeNet>,
    pub listeners: Mutex<Vec<Listener>>,
    pub country: &'static str,
    pub slow: Option<std::time::Duration>,
    pub servers: Mutex<Option<Servers>>,
}

impl Account for FakeAccount {
    fn has_session(&self) -> bool {
        true
    }

    fn me(&self) -> User {
        self.me.clone()
    }

    fn cookie_header(&self) -> String {
        "msToken=tokendeprueba".into()
    }

    fn cookie(&self, name: &str) -> String {
        if name == "msToken" { "tokendeprueba".into() } else { String::new() }
    }

    fn device_id(&self) -> String {
        "7000000000000000001".into()
    }

    fn verify_fp(&self) -> String {
        "verify_prueba".into()
    }

    fn user_agent(&self) -> String {
        lk_net::USER_AGENT.into()
    }

    fn web_query(&self, _: &[(&str, String)]) -> String {
        String::new()
    }

    fn ms_token(&self) -> String {
        "tokendeprueba".into()
    }

    fn region(&self) -> String {
        lk_lang::place::region(self.country)
    }

    fn servers(&self) -> Servers {
        self.servers.lock().clone().unwrap_or_else(|| Servers::guess("CO", ""))
    }

    fn servers_ready(&self) -> BoxFuture<'_, ()> {
        Box::pin(async {
            if let Some(wait) = self.slow {
                tokio::time::sleep(wait).await;
                *self.servers.lock() = Some(Servers::guess(&self.region(), ""));
            }
        })
    }

    fn absorb_set_cookies(&self, _: &[String]) {}
    fn subscribe(&self, listener: Listener) {
        self.listeners.lock().push(listener);
    }

    fn signed_json<'a>(&'a self, _: &'static str, url: &'a str, _: &'a [(&'a str, String)], _: &'a str) -> BoxFuture<'a, Result<Value>> {
        let rule = self.net.rules.lock().iter().find(|o| url.contains(o["url"].as_str().unwrap())).cloned();
        Box::pin(async { rule.map(|r| serde_json::from_slice(&unb64(&r["body"])).unwrap()).ok_or_else(|| "sin red".into()) })
    }

    fn check_items<'a>(&'a self, _: &'a [String]) -> BoxFuture<'a, Result<HashMap<String, bool>>> {
        let rule = self.net.rules.lock().iter().find(|o| o["url"] == "/api/item/availability").cloned();
        let o: Value = rule.map(|r| serde_json::from_slice(&unb64(&r["body"])).unwrap()).unwrap_or_default();
        let list = o["availabities"].as_array().cloned().unwrap_or_default();
        let states = list.iter().map(|i| (i["id"].as_str().unwrap().to_owned(), i["available"].as_bool().unwrap_or(true))).collect();
        Box::pin(async { Ok(states) })
    }

    fn accept_message_request<'a>(&'a self, _: &'a str, _: &'a str) -> BoxFuture<'a, Result<()>> {
        Box::pin(async { Ok(()) })
    }

    fn block_user<'a>(&'a self, _: &'a str, _: bool) -> BoxFuture<'a, Result<()>> {
        Box::pin(async { Ok(()) })
    }

    fn translate<'a>(&'a self, text: &'a str, _: &'a str) -> BoxFuture<'a, Result<String>> {
        Box::pin(async move { Ok(text.to_uppercase()) })
    }

    fn upload_image<'a>(&'a self, _: &'a std::path::Path, _: &'a str) -> BoxFuture<'a, Result<String>> {
        Box::pin(async { Ok("tos-prueba/foto".into()) })
    }
}
