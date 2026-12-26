use crate::conv::apply_status;
use crate::core::{Dm, Inner, Me, Pending, State};
use crate::event::Event;
use crate::json::{Js, parse as json};
use crate::message::{Kind, Message, parse};
use crate::pb::{Fields, Pb, lz4_block};
use crate::util::{now_ms, uuid};
use crate::wire;
use lk_lang::tr;
use lk_net::{WsMessage, WsSender};
use std::collections::VecDeque;
use std::sync::atomic::Ordering::SeqCst;
use std::sync::{Arc, Weak};
use std::time::Duration;

async fn run(weak: Weak<Inner>, epoch: u64) {
    loop {
        let account = {
            let Some(me) = weak.upgrade().filter(|m| m.epoch() == epoch) else { return };
            me.account.clone()
        };
        account.servers_ready().await;
        drop(account);
        let connecting = {
            let Some(me) = weak.upgrade().filter(|m| m.epoch() == epoch) else { return };
            let (url, headers, cookie) = wire::ws_target(&*me.account);
            me.net.ws(url, headers, cookie)
        };
        let reason = match tokio::time::timeout(Duration::from_secs(30), connecting).await {
            Err(_) => "no respondió".to_owned(),
            Ok(Err(e)) => e,
            Ok(Ok((tx, mut rx))) => {
                {
                    let Some(me) = weak.upgrade().filter(|m| m.epoch() == epoch) else { return };
                    me.opened(tx);
                }
                let mut beat = tokio::time::interval(Duration::from_secs(10));
                beat.tick().await;
                let mut reason = "conexión cerrada".to_owned();
                loop {
                    tokio::select! {
                        got = rx.0.recv() => match got {
                            None => break reason,
                            Some(Err(e)) => reason = e,
                            Some(Ok(WsMessage::Binary(frame))) => {
                                let Some(me) = weak.upgrade().filter(|m| m.epoch() == epoch) else { return };
                                me.on_ws_binary(&frame);
                            }
                            Some(Ok(WsMessage::Text(_))) => {}
                        },
                        _ = beat.tick() => {
                            let Some(me) = weak.upgrade() else { return };
                            me.state.lock().ws_failures = 0;
                            me.beat();
                        }
                    }
                }
            }
        };
        let delay = {
            let Some(me) = weak.upgrade().filter(|m| m.epoch() == epoch) else { return };
            me.closed(&reason)
        };
        lk_net::pause(delay).await;
    }
}

fn said_by_someone(payload: &[u8]) -> bool {
    let r = Fields::parse(payload);
    r.varint(1) == 500 && Fields::parse(r.at(&[6, 500]).bytes(5)).varint_or(6, 50_000) < 50_000
}

impl Inner {
    pub fn connect_ws(self: &Me) {
        if !self.account.has_session() || self.state.lock().connected {
            return;
        }
        let task = lk_net::rt().spawn(run(Arc::downgrade(self), self.epoch()));
        if let Some(old) = self.ws_task.lock().replace(task) {
            old.abort();
        }
    }

    fn beat(&self) {
        if let Some(ws) = &*self.ws.lock() {
            let _ = ws.0.send(WsMessage::Text("hi".into()));
        }
    }

    fn opened(self: &Me, tx: WsSender) {
        *self.ws.lock() = Some(tx);
        self.beat();
        let (open, back, status) = {
            let mut st = self.state.lock();
            st.connected = true;
            (st.open.clone(), st.ws_failures > 0, std::mem::take(&mut st.status_failed))
        };
        self.emit(Event::ConnectedChanged);
        self.hist.lock().synced.clear();
        if !open.is_empty() {
            self.sync(&open);
        }
        if back {
            self.refresh_inbox_later();
        }
        if status {
            self.recent_status();
        }
    }

    fn closed(self: &Me, reason: &str) -> Duration {
        *self.ws.lock() = None;
        let (was, failures) = {
            let mut st = self.state.lock();
            st.ws_failures += 1;
            (std::mem::take(&mut st.connected), st.ws_failures - 1)
        };
        if was {
            self.emit(Event::ConnectedChanged);
        }
        log::warn!("dm: WebSocket cerrado: {reason}");
        self.refresh_inbox_later();
        Duration::from_secs(3 << failures.min(4))
    }

    pub(crate) fn on_ws_binary(self: &Me, frame: &[u8]) {
        let Some(f) = Fields::try_parse(frame) else { return };
        let unpacked;
        let mut payload = f.bytes(8);
        if f.bytes(6) == b"__lz4" {
            unpacked = lz4_block(payload);
            payload = &unpacked;
        }
        if payload.is_empty() {
            return;
        }
        if payload.windows(11).any(|w| w == b"sending_ban") && !said_by_someone(payload) {
            let all = std::mem::take(&mut self.state.lock().pending);
            for (client_id, p) in all {
                self.send_failed(&p.conv, client_id, tr!("TikTok restringió el envío de mensajes de esta cuenta"));
            }
            return;
        }
        self.handle_push(payload);
    }

    pub fn send_failed(&self, conv: &str, client_id: String, error: &str) -> String {
        self.emit(Event::SendResult { conv_id: conv.to_owned(), client_id: client_id.clone(), ok: false, error: error.to_owned() });
        client_id
    }

    fn handle_push(self: &Me, response: &[u8]) {
        let Some(r) = Fields::try_parse(response) else { return };
        let cmd = r.varint(1) as i32;
        let body = r.sub(6);
        let status = r.varint(3);

        if cmd != 500 {
            let waiter = self.state.lock().waiters.remove(&(r.varint(2) as i32));
            if let Some(tx) = waiter {
                let msg = r.str(4);
                let _ = tx.send(match status {
                    0 => Ok(body.bytes(cmd).to_vec()),
                    _ if msg.is_empty() || msg == "OK" => Err(tr!("TikTok no aceptó el cambio (código %1)", status)),
                    _ => Err(msg),
                });
                return;
            }
        }
        match cmd {
            100 => self.on_sent(status, &r.str(4), &body.sub(100)),
            500 => self.on_message(&body.sub(500)),
            501 => self.on_read(&body.sub(501)),
            510 => self.on_typing(&body.sub(510)),
            _ => {}
        }
    }

    fn on_sent(&self, status: u64, description: &str, s: &Fields) {
        let client_id = s.str(4).to_lowercase();
        let Some(p) = self.state.lock().pending.remove(&client_id) else { return };
        let check = s.varint(5);
        if status == 0 && check == 0 {
            return self.emit(Event::SendResult { conv_id: p.conv, client_id, ok: true, error: String::new() });
        }
        let code = if check != 0 { check } else { status };
        let mut msg = s.str(6);
        if msg.starts_with('{') {
            msg = json(msg.as_bytes())["status_msg"].text();
            if msg.is_empty() {
                msg = if p.group_clip {
                    tr!("TikTok no deja mandar videos a grupos desde la PC").into()
                } else {
                    tr!("TikTok no aceptó el mensaje (código %1)", code)
                };
            }
        }
        if msg.is_empty() {
            msg = description.to_owned();
        }
        if msg.is_empty() || msg == "OK" {
            msg = tr!("TikTok rechazó el mensaje (código %1)", code);
        }
        self.send_failed(&p.conv, client_id, &msg);
    }

    fn on_typing(self: &Me, n: &Fields) {
        let (uid, conv) = (n.varint(1).to_string(), n.str(2));
        let writing = n.varint_or(5, 3) == 3;
        let mut guard = self.state.lock();
        let st = &mut *guard;
        if conv.is_empty() || uid == st.own {
            return;
        }
        if let Some(c) = st.convs.get_mut(&conv).filter(|c| c.kind == 1) {
            c.peer_seen = now_ms();
        }
        if n.varint_or(4, 1) == 1 {
            return self.set_typing(st, &conv, writing);
        }
        let who = st.typing_who.entry(conv.clone()).or_default();
        let fresh = if writing {
            who.insert(uid.clone(), now_ms() + 4000).is_none()
        } else {
            who.remove(&uid);
            false
        };
        if who.is_empty() {
            return self.set_typing(st, &conv, false);
        }
        self.set_typing(st, &conv, true);
        drop(guard);
        if fresh {
            self.with_users(vec![uid], move |me| {
                let typing = me.state.lock().typing.contains_key(&conv);
                me.emit(Event::TypingChanged { conv_id: conv, typing });
            });
        }
    }

    fn set_typing(self: &Me, st: &mut State, conv: &str, typing: bool) {
        let was = if typing {
            st.typing.insert(conv.to_owned(), now_ms() + 4000).is_some()
        } else {
            st.typing_who.remove(conv);
            st.typing.remove(conv).is_some()
        };
        if was != typing {
            self.emit(Event::TypingChanged { conv_id: conv.to_owned(), typing });
            self.list_changed();
        }
        if typing && !self.typing_on.swap(true, SeqCst) {
            let weak = Arc::downgrade(self);
            self.spawn(async move {
                loop {
                    tokio::time::sleep(Duration::from_millis(500)).await;
                    let Some(me) = weak.upgrade() else { return };
                    let mut st = me.state.lock();
                    let now = now_ms();
                    let over: Vec<String> = st.typing.iter().filter(|(_, until)| **until <= now).map(|(id, _)| id.clone()).collect();
                    for id in over {
                        me.set_typing(&mut st, &id, false);
                    }
                    if st.typing.is_empty() {
                        me.typing_on.store(false, SeqCst);
                        return;
                    }
                }
            });
        }
    }

    fn on_read(&self, n: &Fields) {
        let (conv_id, uid, index) = (n.str(1), n.varint(5).to_string(), n.int(3));
        let mut guard = self.state.lock();
        let st = &mut *guard;
        let Some(c) = st.convs.get_mut(&conv_id) else { return };
        if uid == st.own || index <= c.peer_read {
            return;
        }
        c.peer_read = index;
        if c.kind == 1 {
            c.peer_seen = now_ms();
        }
        self.emit(Event::ReadIndexChanged { conv_id, index });
        self.list_changed();
    }

    fn on_message(self: &Me, n: &Fields) {
        let blob = n.bytes(5);
        if blob.is_empty() {
            return;
        }
        let mb = Fields::parse(blob);
        let m = {
            let mut st = self.state.lock();
            if apply_status(&mut st.streaks, &mb) {
                return self.list_changed();
            }
            parse(blob, &st.own)
        };
        let conv = m.conv_id.clone();
        let badge = n.sub(25).int(4);
        self.store_live(&mut self.hist.lock(), &conv, blob, &m);

        if !m.react_target.is_empty() {
            return self.emit(Event::ReactionsChanged { conv_id: conv, msg_id: m.react_target, reactions: m.reactions, live: true });
        }
        if !m.recall_target.is_empty() {
            return self.apply_recall(&mut self.hist.lock(), &conv, &m.recall_target, &m.recall_by);
        }
        if !mb.ext(9, "s:sync_update_core_biz_ext").is_empty() {
            self.refresh_inbox_later();
        }

        let content = json(mb.bytes(8));
        if matches!(m.msg_type, 90001 | 90002) && content.has("apply_id") {
            return self.emit(Event::JoinRequestsChanged { conv_id: conv });
        }
        if (103101..103200).contains(&content["aweType"].int(0))
            || !mb.ext(9, "s:sync_update_mbr_info_list").is_empty()
            || !mb.ext(9, "s:sync_update_core_ext").is_empty()
        {
            self.group_changed(&conv);
        }

        if m.kind == Kind::Hidden {
            let id = content["conversation_id"].as_str().unwrap_or(&conv);
            let mut st = self.state.lock();
            if content["command_type"].int(0) == 1
                && let Some(c) = st.convs.get_mut(id)
            {
                c.read_badge = c.read_badge.max(content["read_badge_count_v2"].num() as i64);
                if badge > 0 {
                    c.badge = c.badge.max(badge);
                }
                self.recompute_unread(&mut st);
                self.list_changed();
            }
            return;
        }

        let mut look = false;
        {
            let mut guard = self.state.lock();
            let st = &mut *guard;
            self.confirm(st, &m);
            if !m.mine && st.convs.contains_key(&conv) {
                let more = st.typing_who.get_mut(&conv).is_some_and(|w| {
                    w.remove(&m.sender);
                    !w.is_empty()
                });
                if more {
                    self.emit(Event::TypingChanged { conv_id: conv.clone(), typing: true });
                } else {
                    self.set_typing(st, &conv, false);
                }
            }
            match st.convs.get_mut(&conv) {
                None => self.refresh_inbox_later(),
                Some(c) => {
                    c.badge = if badge > 0 { c.badge.max(badge) } else { c.badge + 1 };
                    if !m.mine && c.kind == 1 {
                        c.peer_seen = c.peer_seen.max(m.time);
                    }
                    c.apply_last(&m);
                    if m.mine {
                        c.read_badge = c.badge;
                    }
                    look = !m.mine && conv == st.active;
                    self.recompute_unread(st);
                    self.list_changed();
                }
            }
        }
        if look {
            self.mark_read(&m.conv_id);
        }
        let (uids, turn) = (m.uids(), self.next_seq());
        self.state.lock().arriving.entry(conv.clone()).or_default().push_back((turn, m, false));
        self.with_users(uids, move |me| me.deliver_arrived(&conv, turn));
    }

    fn deliver_arrived(self: &Me, conv: &str, turn: i32) {
        let mut st = self.state.lock();
        let Some(list) = st.arriving.get_mut(conv) else { return };
        if let Some(x) = list.iter_mut().find(|x| x.0 == turn) {
            x.2 = true;
        }
        let n = list.iter().take_while(|x| x.2).count();
        let ready: VecDeque<Message> = list.drain(..n).map(|x| x.1).collect();
        if list.is_empty() {
            st.arriving.remove(conv);
        }
        for m in ready {
            self.deliver_live(&st, m);
        }
    }

    fn deliver_live(self: &Me, st: &State, mut m: Message) {
        st.enrich(&mut m);
        let conversation = st.convs.get(&m.conv_id).map(|c| self.conversation_of(st, c));
        self.emit(Event::MessageReceived { message: Box::new(m.clone()) });
        if (m.kind == Kind::Image && m.media.thumb_url.is_empty()) || (m.kind == Kind::Clip && m.media.url.is_empty()) {
            let (me, conv, id) = (self.clone(), m.conv_id.clone(), m.id.clone());
            self.spawn(async move {
                tokio::time::sleep(Duration::from_millis(1500)).await;
                me.refresh_message(&conv, &id).await;
            });
        }
        if !m.mine {
            match conversation {
                Some(c) => self.announce(m, c),
                None => self.announce_later(m),
            }
        }
        self.list_changed();
    }

    fn announce(&self, m: Message, c: crate::conv::Conversation) {
        if !c.muted {
            self.emit(Event::IncomingMessage { message: Box::new(m), conversation: Box::new(c) });
        }
    }

    fn announce_later(self: &Me, m: Message) {
        let (me, epoch) = (self.clone(), self.epoch());
        self.spawn(async move {
            let mut found = None;
            for _ in 0..40 {
                tokio::time::sleep(Duration::from_millis(250)).await;
                if me.epoch() != epoch {
                    return;
                }
                let st = me.state.lock();
                found = st.convs.get(&m.conv_id).map(|c| me.conversation_of(&st, c));
                if found.is_some() {
                    break;
                }
            }
            me.announce(m, found.unwrap_or_default());
        });
    }

    fn confirm(&self, st: &mut State, m: &Message) {
        if !m.client_id.is_empty() && st.pending.remove(&m.client_id).is_some() {
            self.emit(Event::SendResult { conv_id: m.conv_id.clone(), client_id: m.client_id.clone(), ok: true, error: String::new() });
        }
    }

    pub fn arrived(&self, m: &Message) {
        self.confirm(&mut self.state.lock(), m);
    }

    pub fn mark_read(&self, conv: &str) {
        let (t, inner) = {
            let mut guard = self.state.lock();
            let st = &mut *guard;
            let (Some(t), Some(c)) = (st.target(conv), st.convs.get_mut(conv)) else { return };
            if c.request || c.unread() == 0 {
                return;
            }
            c.read_badge = c.badge;
            let (inner, known) = (t.pb().varint(4, c.last_index as u64).varint(11, c.badge as u64), c.last_index != 0);
            self.recompute_unread(st);
            self.list_changed();
            if !st.connected || !known {
                return;
            }
            (t, inner)
        };
        self.ws_command(2002, t.inbox, 604, &inner.0, false);
    }

    pub fn wait_sent(self: &Me, client_id: &str, conv: &str, group_clip: bool) {
        self.state.lock().pending.insert(client_id.to_owned(), Pending { conv: conv.to_owned(), sent_at: now_ms(), group_clip });
        if self.pending_on.swap(true, SeqCst) {
            return;
        }
        let weak = Arc::downgrade(self);
        self.spawn(async move {
            loop {
                tokio::time::sleep(Duration::from_secs(2)).await;
                let Some(me) = weak.upgrade() else { return };
                let mut st = me.state.lock();
                let now = now_ms();
                let late: Vec<String> = st.pending.iter().filter(|(_, p)| now - p.sent_at > 20_000).map(|(id, _)| id.clone()).collect();
                for id in late {
                    if let Some(p) = st.pending.remove(&id) {
                        me.send_failed(&p.conv, id, tr!("TikTok no confirmó el envío"));
                    }
                }
                if st.pending.is_empty() {
                    me.pending_on.store(false, SeqCst);
                    return;
                }
            }
        });
    }
}

impl Dm {
    #[doc(hidden)]
    pub fn start_socket(&self) {
        self.0.connect_ws();
    }

    pub fn set_active_conversation(&self, conv_id: &str) {
        self.0.state.lock().active = conv_id.to_owned();
        if !conv_id.is_empty() {
            self.0.mark_read(conv_id);
        }
    }

    pub fn mark_read(&self, conv_id: &str) {
        self.0.mark_read(conv_id);
    }

    pub fn react(&self, conv_id: &str, msg_id: &str, client_msg_id: &str, emoji: &str, remove: bool) {
        let me = &self.0;
        let (t, own) = {
            let st = me.state.lock();
            let Some(t) = st.target(conv_id).filter(|t| st.connected && !t.request) else { return };
            (t, st.own.clone())
        };
        if msg_id.is_empty() || emoji.is_empty() {
            return;
        }
        let change = Pb::new().varint(1, u64::from(remove)).str(2, &format!("e:{emoji}")).str(4, &own);
        let client = if client_msg_id.is_empty() { uuid() } else { client_msg_id.to_owned() };
        let prop = t.pb_kind().varint(4, msg_id.parse().unwrap_or(0)).str(5, &client).bytes(6, change);
        me.ws_command(705, t.inbox, 705, &Pb::new().bytes(1, prop).str(2, "deprecated").0, true);
    }

    pub fn send_typing(&self, conv_id: &str, typing: bool) {
        let t = {
            let mut st = self.0.state.lock();
            let Some(t) = st.target(conv_id).filter(|t| st.connected && !t.request) else { return };
            let (now, last) = (now_ms(), st.typing_sent.get(conv_id).copied().unwrap_or(0));
            if if typing { last > 0 && now - last < 3000 } else { last == 0 } {
                return;
            }
            st.typing_sent.insert(conv_id.to_owned(), if typing { now } else { 0 });
            t
        };
        self.0.ws_command(411, t.inbox, 411, &t.pb_kind().varint(4, if typing { 3 } else { 4 }).0, true);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn un_texto_no_es_una_restriccion() {
        let push = |kind: u64| {
            let m = Pb::new().varint(6, kind).str(8, r#"{"text":"sending_ban"}"#);
            Pb::new().varint(1, 500).bytes(6, Pb::new().bytes(500, Pb::new().bytes(5, m))).0
        };
        assert!(said_by_someone(&push(7)) && !said_by_someone(&push(50_001)));
        assert!(!said_by_someone(b"sending_ban") && !said_by_someone(&Pb::new().varint(1, 100).str(4, "sending_ban").0));
    }
}
