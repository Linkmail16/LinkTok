use crate::conv::{GroupInvite, INBOX_GROUPS, INBOX_PRIVATE, JoinRequest, Member, Role, background_of};
use crate::core::{Dm, Inner, Me, Target};
use crate::event::Event;
use crate::message::{Kind, Message, clean_name, parse};
use crate::pb::{Fields, Pb};
use crate::upload::Photo;
use crate::util::{now_ms, save_file, uuid, write_file};
use crate::wire::{headers, refusal};
use lk_lang::tr;
use lk_net::{Request, Result};
use std::path::Path;
use std::time::Duration;
use url::Url;

fn uid_num(uid: &str) -> u64 {
    uid.parse().unwrap_or(0)
}

impl Inner {
    pub fn group_changed(self: &Me, conv: &str) {
        {
            let mut st = self.state.lock();
            if !st.convs.contains_key(conv) {
                return;
            }
            st.groups_dirty.insert(conv.to_owned());
        }
        self.debounce(
            |i| &i.groups_later,
            1500,
            |me| {
                let ids = std::mem::take(&mut me.state.lock().groups_dirty);
                for id in ids {
                    me.refresh_group(&id);
                }
            },
        );
    }

    fn refresh_group(self: &Me, conv: &str) {
        let Some(t) = self.state.lock().target(conv).filter(|t| t.kind != 1) else { return };
        let me = self.clone();
        self.spawn(async move {
            if me.read_group(&t).await == Ok(true) {
                me.list_changed();
                me.fetch_group_members(&t.id);
            }
        });
    }

    async fn read_group(&self, t: &Target) -> Result<bool> {
        let body = self.im_read("/v2/conversation/get_info_list", 610, t.inbox, Pb::new().bytes(1, t.pb())).await?;
        let f = Fields::parse(&body);
        let Some(blob) = f.all(1).find(|b| Fields::parse(b).str(1) == t.id) else { return Ok(false) };
        let mut st = self.state.lock();
        if !st.convs.contains_key(&t.id) {
            return Ok(false);
        }
        Self::apply_conversation(&mut st, blob, t.inbox);
        self.recompute_unread(&mut st);
        Ok(true)
    }

    fn left(&self, conv: &str) -> bool {
        let st = self.state.lock();
        st.convs.get(conv).is_some_and(|c| c.left(&st.own))
    }

    async fn delete(&self, conv: &str) -> Result<()> {
        let found = {
            let st = self.state.lock();
            let c = st.convs.get(conv).filter(|c| !c.request);
            c.and_then(|c| Some((st.target(conv)?, c.last_index as u64, c.badge as u64)))
        };
        let Some((t, last, badge)) = found else { return Err(tr!("Chat no disponible").into()) };
        self.ws_request(603, t.inbox, t.pb().varint(4, last).varint(5, last).varint(6, badge)).await?;
        self.drop_chat(conv);
        Ok(())
    }

    fn fetch_group_members(self: &Me, conv: &str) {
        let Some(uids) = self.state.lock().convs.get(conv).map(|c| c.member_uids.clone()) else { return };
        let conv_id = conv.to_owned();
        self.with_users(uids, |me| {
            let members = {
                let st = me.state.lock();
                let Some(c) = st.convs.get(&conv_id) else { return };
                let mut out: Vec<Member> = c
                    .member_uids
                    .iter()
                    .map(|uid| {
                        let mut user = st.user(uid);
                        user.uid.clone_from(uid);
                        Member { user, me: *uid == st.own, group_nick: c.nicks.get(uid).cloned().unwrap_or_default(), role: c.role(uid) }
                    })
                    .collect();
                out.sort_by_key(|m| m.role);
                out
            };
            me.emit(Event::GroupMembersReady { conv_id, members });
        });
    }

    fn group_action(&self, conv_id: String, action: &'static str, done: Result<()>) {
        self.emit(Event::GroupActionResult { conv_id, action, ok: done.is_ok(), error: done.err().unwrap_or_default() });
    }

    fn group_change(self: &Me, cmd: i32, conv: &str, extra: Pb, answer: Option<(i32, i32, i32)>, action: &'static str) {
        let conv = conv.to_owned();
        let Some(t) = self.state.lock().target(&conv).filter(|t| t.kind != 1) else {
            return self.group_action(conv, action, Err(tr!("Grupo desconocido").into()));
        };
        let me = self.clone();
        self.spawn(async move {
            let done = me.ws_request(cmd, t.inbox, t.pb().raw(extra)).await.and_then(|body| match answer {
                Some((st, code, msg)) => refusal(&body, st, code, msg),
                None => Ok(()),
            });
            if done.is_ok() {
                if answer.is_some() { me.refresh_group(&conv) } else { me.drop_chat(&conv) }
            }
            me.group_action(conv, action, done);
        });
    }

    fn drop_chat(&self, conv: &str) {
        {
            let mut st = self.state.lock();
            st.convs.remove(conv);
            if st.active == conv {
                st.active.clear();
            }
            self.recompute_unread(&mut st);
        }
        {
            let mut h = self.hist.lock();
            h.db.remove_chat(conv);
            h.forget_chat(conv);
        }
        self.list_changed();
        self.emit(Event::ChatGone { conv_id: conv.to_owned() });
    }

    async fn create(&self, kind: u64, inbox: i32, uids: &[u64], failed: &str) -> Result<String> {
        let inner = uids.iter().fold(Pb::new().varint(1, kind), |b, u| b.varint(2, *u)).str(4, &uuid());
        let body = self.ws_request(609, inbox, inner).await?;
        refusal(&body, 5, 2, 3)?;
        let mut st = self.state.lock();
        let id = Self::apply_conversation(&mut st, Fields::parse(&body).bytes(1), inbox).ok_or(failed)?;
        if let Some(c) = st.convs.get_mut(&id).filter(|c| c.last_time == 0) {
            c.last_time = now_ms();
        }
        Ok(id)
    }

    async fn change_background(&self, conv: &str, photo: Option<Photo>) -> Result<()> {
        let t = self.state.lock().target(conv).ok_or_else(|| tr!("Chat no disponible"))?;
        let (now, own) = (now_ms() as u64 * 1000, self.own());
        let data = match &photo {
            None => Pb::new(),
            Some(p) => {
                let pic = Pb::new()
                    .str(2, &p.uri)
                    .double(5, 1.0)
                    .double(6, 0.5)
                    .double(7, 0.5)
                    .double(8, p.width.into())
                    .double(9, p.height.into())
                    .str(10, &p.key);
                let bg = Pb::new().varint(1, 2).bytes(2, pic).varint(3, uid_num(&own)).varint(4, now).varint(5, 2);
                Pb::new().bytes(1, Pb::new().bytes(3, bg))
            }
        };
        let field = Pb::new().varint(1, 3).bytes(2, data).varint(3, now);
        let body = self.ws_request(902, t.inbox, t.pb().bytes(14, Pb::new().bytes(1, field))).await?;
        let r = Fields::parse(&body);
        if r.varint(2) != 0 || r.varint(4) != 0 {
            let why = crate::json::parse(r.bytes(5))["status_msg"].as_str().unwrap_or_default().to_owned();
            return Err(if why.is_empty() { tr!("TikTok no dejó cambiar el fondo").into() } else { why });
        }
        let uri = photo.as_ref().map(|p| p.uri.clone()).unwrap_or_default();
        if let Some(p) = photo {
            write_file(&self.background_file(&uri), &p.data);
        }
        if let Some(c) = self.state.lock().convs.get_mut(conv) {
            c.bg_by = if uri.is_empty() { String::new() } else { own };
            c.bg_uri = uri;
        }
        self.list_changed();
        Ok(())
    }

    pub fn load_background(self: &Me, conv: &str) {
        let (t, uri, path) = {
            let mut st = self.state.lock();
            let Some(uri) = st.convs.get(conv).filter(|c| !c.request && !c.bg_uri.is_empty()).map(|c| c.bg_uri.clone()) else { return };
            let path = self.background_file(&uri);
            let Some(t) = st.target(conv).filter(|_| !path.exists()) else { return };
            if !st.bg_asked.insert(uri.clone()) {
                return;
            }
            (t, uri, path)
        };
        let (me, epoch) = (self.clone(), self.epoch());
        self.spawn(async move {
            let Ok(body) = me.im_read("/v2/conversation/get_info_list", 610, t.inbox, Pb::new().bytes(1, t.pb())).await else { return };
            let found = {
                let f = Fields::parse(&body);
                let mut all = f.all(1).map(|b| background_of(&Fields::parse(b).sub(50)));
                all.find(|bg| bg.sub(2).bytes(2) == uri.as_bytes()).map(|bg| (bg.str(6), bg.sub(2).str(10)))
            };
            let Some((url, key)) = found.filter(|f| !f.0.is_empty()) else { return };
            match me.fetch_photo(&url, &key, None).await {
                Err(e) => log::info!("dm: fondo del chat: {e}"),
                Ok(data) if me.epoch() == epoch && save_file(&path, &data) => me.list_changed(),
                Ok(_) => {}
            }
        });
    }

    pub fn fetch_pins(self: &Me, conv: &str) {
        let Some(t) = self.state.lock().target(conv).filter(|t| !t.request) else { return };
        let me = self.clone();
        self.spawn(async move {
            let Ok(body) = me.im_read("/v1/message/get_pins", 2205, t.inbox, Pb::new().varint(1, t.short_id)).await else { return };
            let own = me.own();
            let mut messages: Vec<Message> = Fields::parse(&body).all(1).map(|b| parse(b, &own)).collect();
            messages.retain(|m| !matches!(m.kind, Kind::Hidden | Kind::Recalled));
            let uids: Vec<String> = messages.iter().flat_map(Message::uids).collect();
            if !me.ensure_users(&uids).await {
                return;
            }
            for m in &mut messages {
                me.state.lock().enrich(m);
                m.preview = m.preview_text();
            }
            me.emit(Event::PinsReady { conv_id: t.id, messages });
        });
    }

    fn message_action(&self, conv_id: &str, msg_id: &str, action: &'static str, done: Result<()>) {
        self.emit(Event::MessageActionResult {
            conv_id: conv_id.to_owned(),
            msg_id: msg_id.to_owned(),
            action,
            ok: done.is_ok(),
            error: done.err().unwrap_or_default(),
        });
    }

    fn remove_message(self: &Me, conv: &str, msg_id: &str, recall: bool) {
        let action = if recall { "recall" } else { "delete" };
        let Some(t) = self.state.lock().target(conv).filter(|_| uid_num(msg_id) != 0) else {
            return self.message_action(conv, msg_id, action, Err(tr!("Mensaje desconocido").into()));
        };
        let (me, id) = (self.clone(), msg_id.to_owned());
        self.spawn(async move {
            let (path, cmd) = if recall { ("/v1/message/recall", 702) } else { ("/v1/message/delete", 701) };
            let done = me.im_post(path, cmd, t.inbox, t.pb().varint(4, uid_num(&id))).await.map(drop);
            if done.is_ok() && recall {
                let own = me.own();
                me.apply_recall(&mut me.hist.lock(), &t.id, &id, &own);
            } else if done.is_ok() {
                me.hist.lock().db.remove(&t.id, std::slice::from_ref(&id));
                me.emit(Event::MessageRemoved { conv_id: t.id.clone(), msg_id: id.clone() });
            }
            me.message_action(&t.id, &id, action, done);
        });
    }

    fn fetch_join_requests(self: &Me, conv: &str) {
        let Some(t) = self.state.lock().target(conv).filter(|t| t.kind != 1) else { return };
        let me = self.clone();
        self.spawn(async move {
            let inner = Pb::new().varint(1, 0).varint(2, 50).varint(3, t.short_id).varint(4, 1);
            let body = me.ws_request(2027, t.inbox, inner).await.unwrap_or_default();
            let list: Vec<[String; 3]> = Fields::parse(&body)
                .all(1)
                .map(Fields::parse)
                .filter(|r| r.varint(4) == 1)
                .map(|r| [5, 1, 10].map(|n| r.varint(n).to_string()))
                .collect();
            let uids: Vec<String> = list.iter().flat_map(|r| r[1..].to_vec()).collect();
            if !me.ensure_users(&uids).await {
                return;
            }
            let requests = {
                let st = me.state.lock();
                list.into_iter()
                    .map(|[id, uid, by]| JoinRequest { id, user: st.user(&uid), invited_by_name: st.name(&by), invited_by: by })
                    .collect()
            };
            me.emit(Event::JoinRequestsReady { conv_id: t.id, requests });
        });
    }

    async fn follow_group_link(&self, link: &str) -> Option<GroupInvite> {
        let mut url = Url::parse(link).ok()?;
        let host = url.host_str()?;
        if url.scheme() != "https" || !(matches!(host, "tiktok.me" | "tiktok.com") || host.ends_with(".tiktok.com")) {
            return None;
        }
        if let Some(found) = self.invite_in(&url) {
            return Some(found);
        }
        let request = Request {
            method: "GET",
            url: url.to_string(),
            headers: headers(&[("User-Agent", &self.account.user_agent())]),
            cookie: String::new(),
            body: Vec::new(),
            timeout: Duration::from_secs(15),
            progress: None,
        };
        let r = self.net.send(request).await.ok()?;
        for (_, to) in r.headers.iter().filter(|(k, _)| k == "location") {
            url = url.join(to).ok()?;
            if let Some(found) = self.invite_in(&url) {
                return Some(found);
            }
        }
        None
    }

    fn invite_in(&self, url: &Url) -> Option<GroupInvite> {
        let host = url.host_str()?;
        if !(host == "tiktok.com" || host.ends_with(".tiktok.com")) || !url.path().starts_with("/messages/group") {
            return None;
        }
        let get = |k: &str| url.query_pairs().find(|(n, _)| n == k).map(|(_, v)| v.into_owned());
        let invite_id = get("invite_id")?;
        let conv_id = get("conversation_id").unwrap_or_default();
        let st = self.state.lock();
        let c = st.convs.get(&conv_id);
        let name =
            c.map(|c| c.name.clone()).filter(|n| !n.is_empty()).unwrap_or_else(|| clean_name(&get("group_name").unwrap_or_default()));
        Some(GroupInvite {
            invite_id,
            name,
            avatar: c.map(|c| c.avatar.clone()).unwrap_or_default(),
            members: c.map_or(0, |c| c.members),
            conv_id,
        })
    }
}

impl Dm {
    pub fn refresh_group(&self, conv_id: &str) {
        self.0.refresh_group(conv_id);
    }

    pub fn fetch_group_members(&self, conv_id: &str) {
        self.0.fetch_group_members(conv_id);
    }

    pub fn set_group_name(&self, conv_id: &str, name: &str) {
        self.0.group_change(902, conv_id, Pb::new().str(4, name.trim()).varint(8, 1), Some((2, 4, 5)), "name");
    }

    pub fn set_group_description(&self, conv_id: &str, description: &str) {
        self.0.group_change(902, conv_id, Pb::new().str(5, description.trim()).varint(9, 1), Some((2, 4, 5)), "description");
    }

    pub fn set_group_photo(&self, conv_id: &str, file: &Path) {
        let (me, conv, file, epoch) = (self.0.clone(), conv_id.to_owned(), file.to_owned(), self.0.epoch());
        self.0.spawn(async move {
            match me.upload_group_photo(&file).await {
                _ if me.epoch() != epoch => {}
                Err(e) => me.group_action(conv, "photo", Err(e)),
                Ok(uri) => me.group_change(902, &conv, Pb::new().str(6, &uri).varint(10, 1), Some((2, 4, 5)), "photo"),
            }
        });
    }

    pub fn add_members(&self, conv_id: &str, uids: &[String]) {
        if !uids.is_empty() {
            let x = uids.iter().fold(Pb::new(), |b, u| b.varint(4, uid_num(u)));
            self.0.group_change(650, conv_id, x, Some((3, 5, 6)), "add");
        }
    }

    pub fn remove_member(&self, conv_id: &str, uid: &str) {
        self.0.group_change(651, conv_id, Pb::new().varint(4, uid_num(uid)), Some((2, 4, 5)), "remove");
    }

    pub fn set_member_role(&self, conv_id: &str, uid: &str, role: Role) {
        self.0.group_change(655, conv_id, Pb::new().varint(4, uid_num(uid)).varint(5, role.code()), Some((2, 4, 5)), "role");
    }

    pub fn set_group_nickname(&self, conv_id: &str, nickname: &str) {
        let x = Pb::new().varint(4, uid_num(&self.0.own())).str(6, nickname.trim()).varint(7, 1);
        self.0.group_change(655, conv_id, x, Some((2, 4, 5)), "nickname");
    }

    pub fn set_join_approval(&self, conv_id: &str, on: bool) {
        let Some(t) = self.0.state.lock().target(conv_id).filter(|t| t.kind != 1) else { return };
        let me = self.0.clone();
        self.0.spawn(async move {
            let inner = Pb::new().varint(1, t.short_id).varint(2, 2).varint(3, u64::from(on));
            let done = me.ws_request(2023, t.inbox, inner).await.and_then(|b| refusal(&b, 2, 3, 4));
            if done.is_ok() {
                if let Some(c) = me.state.lock().convs.get_mut(&t.id) {
                    c.join_approval = on;
                }
                me.list_changed();
            }
            me.group_action(t.id, "approval", done);
        });
    }

    pub fn fetch_join_requests(&self, conv_id: &str) {
        self.0.fetch_join_requests(conv_id);
    }

    pub fn answer_join_request(&self, conv_id: &str, request_id: &str, approve: bool) {
        let (me, conv) = (self.0.clone(), conv_id.to_owned());
        let inner = Pb::new().varint(1, uid_num(request_id)).varint(2, if approve { 2 } else { 3 });
        self.0.spawn(async move {
            let done = me.ws_request(2025, INBOX_GROUPS, inner).await.and_then(|b| refusal(&b, 2, 3, 4));
            let ok = done.is_ok();
            me.group_action(conv.clone(), "answer", done);
            me.fetch_join_requests(&conv);
            if ok {
                me.group_changed(&conv);
            }
        });
    }

    pub fn leave_group(&self, conv_id: &str) {
        let (me, conv) = (self.0.clone(), conv_id.to_owned());
        let Some(t) = me.state.lock().target(&conv).filter(|t| t.kind != 1) else {
            return me.group_action(conv, "leave", Err(tr!("Grupo desconocido").into()));
        };
        self.0.spawn(async move {
            let mut done = me.ws_request(652, t.inbox, t.pb()).await.map(drop);
            if done.is_ok() {
                me.drop_chat(&conv);
            } else {
                let out = me.left(&conv) || me.read_group(&t).await == Ok(false) || me.left(&conv);
                if out {
                    done = me.delete(&conv).await;
                }
            }
            me.group_action(conv, "leave", done);
        });
    }

    pub fn dissolve_group(&self, conv_id: &str) {
        self.0.group_change(614, conv_id, Pb::new(), None, "dissolve");
    }

    pub fn delete_chat(&self, conv_id: &str) {
        let (me, conv) = (self.0.clone(), conv_id.to_owned());
        self.0.spawn(async move {
            let done = me.delete(&conv).await;
            me.chat_action(conv, "delete", done);
        });
    }

    pub fn create_group(&self, uids: &[String], name: &str) {
        let (me, uids, name) = (self.0.clone(), uids.to_vec(), name.trim().to_owned());
        self.0.spawn(async move {
            let own = me.own();
            let all: Vec<u64> = std::iter::once(&own).chain(uids.iter().filter(|u| **u != own)).map(|u| uid_num(u)).collect();
            let conv_id = match me.create(2, INBOX_GROUPS, &all, tr!("TikTok no creó el grupo")).await {
                Ok(id) => id,
                Err(error) => return me.emit(Event::ChatFailed { error }),
            };
            let inside = me.state.lock().convs.get(&conv_id).map(|c| c.member_uids.clone()).unwrap_or_default();
            if !name.is_empty() {
                Dm(me.clone()).set_group_name(&conv_id, &name);
            }
            me.list_changed();
            if me.ensure_users(&uids).await {
                let missing = {
                    let st = me.state.lock();
                    uids.iter().filter(|u| !inside.contains(u)).map(|u| st.name(u)).collect()
                };
                me.emit(Event::ChatReady { conv_id, missing });
            }
        });
    }

    pub fn open_chat_with(&self, uid: &str) {
        let (me, uid) = (self.0.clone(), uid.to_owned());
        let (a, b) = (uid_num(&me.own()), uid_num(&uid));
        if a == 0 || b == 0 || a == b {
            return me.emit(Event::ChatFailed { error: tr!("Usuario desconocido").into() });
        }
        let conv_id = format!("0:1:{}:{}", a.min(b), a.max(b));
        if me.state.lock().convs.contains_key(&conv_id) {
            return me.emit(Event::ChatReady { conv_id, missing: Vec::new() });
        }
        self.0.spawn(async move {
            let conv_id = match me.create(1, INBOX_PRIVATE, &[a, b], tr!("TikTok no abrió el chat")).await {
                Ok(id) => id,
                Err(error) => return me.emit(Event::ChatFailed { error }),
            };
            if me.ensure_users(&[uid]).await {
                me.list_changed();
                me.emit(Event::ChatReady { conv_id, missing: Vec::new() });
            }
        });
    }

    pub fn set_background(&self, conv_id: &str, file: Option<&Path>) {
        let (me, conv, file, epoch) = (self.0.clone(), conv_id.to_owned(), file.map(Path::to_owned), self.0.epoch());
        if me.state.lock().target(conv_id).is_none_or(|t| t.request) {
            return me.chat_action(conv, "background", Err(tr!("Chat no disponible").into()));
        }
        self.0.spawn(async move {
            let photo = match file {
                None => Ok(None),
                Some(f) => me.upload_photo(&f, "").await.map(Some),
            };
            if me.epoch() != epoch {
                return;
            }
            let done = match photo {
                Ok(p) => me.change_background(&conv, p).await,
                Err(e) => Err(e),
            };
            me.chat_action(conv, "background", done);
        });
    }

    pub fn fetch_pins(&self, conv_id: &str) {
        self.0.fetch_pins(conv_id);
    }

    pub fn set_message_pinned(&self, conv_id: &str, msg_id: &str, pinned: bool) {
        let (me, id, action) = (self.0.clone(), msg_id.to_owned(), if pinned { "pin" } else { "unpin" });
        let Some(t) = me.state.lock().target(conv_id).filter(|t| !t.request && uid_num(msg_id) != 0) else {
            return self.0.message_action(conv_id, msg_id, action, Err(tr!("Mensaje desconocido").into()));
        };
        self.0.spawn(async move {
            let inner = Pb::new().varint(1, t.short_id).varint(2, uid_num(&id));
            let done = me.ws_request(if pinned { 2203 } else { 2204 }, t.inbox, inner).await.map(drop);
            let ok = done.is_ok();
            me.message_action(&t.id, &id, action, done);
            if ok {
                me.fetch_pins(&t.id);
            }
        });
    }

    pub fn delete_message(&self, conv_id: &str, msg_id: &str) {
        self.0.remove_message(conv_id, msg_id, false);
    }

    pub fn recall_message(&self, conv_id: &str, msg_id: &str) {
        self.0.remove_message(conv_id, msg_id, true);
    }

    pub fn read_group_link(&self, link: &str) {
        let (me, link) = (self.0.clone(), link.trim().to_owned());
        self.0.spawn(async move {
            let found = me.follow_group_link(&link).await;
            let error = if found.is_some() { String::new() } else { tr!("Ese enlace no es de un grupo").into() };
            me.emit(Event::GroupLinkRead { invite: found.unwrap_or_default(), error });
        });
    }

    pub fn join_group(&self, invite_id: &str, conv_id: &str) {
        let (me, conv_id, form) = (self.0.clone(), conv_id.to_owned(), [("invite_id", invite_id.to_owned())]);
        self.0.spawn(async move {
            let done = me.account.group_post("/tiktok/v1/im/group/invite/accept", &form).await;
            let inside = || me.state.lock().convs.contains_key(&conv_id);
            if done.is_ok() && !inside() {
                tokio::time::sleep(Duration::from_secs(4)).await;
            }
            let pending = done.is_ok() && !inside();
            me.emit(Event::GroupJoined { conv_id, pending, error: done.err().map(|e| e.1).unwrap_or_default() });
        });
    }

    pub fn restore_streak(&self, conv_id: &str) {
        let (me, conv_id) = (self.0.clone(), conv_id.to_owned());
        let form =
            me.state.lock().convs.get(&conv_id).map(|c| {
                if c.kind == 1 { ("peer_user_id", c.peer_uid.clone()) } else { ("conversation_short_id", c.short_id.to_string()) }
            });
        let Some(form) = form else {
            return me.emit(Event::StreakRestored { conv_id, error: tr!("Chat no disponible").into() });
        };
        self.0.spawn(async move {
            let done = me.account.group_post("/tiktok/v1/im/streaks/restore", &[form]).await;
            let error = done.err().map(|(o, said)| match o["status_code"].as_i64() {
                Some(200_008) => tr!("Ya usaron las recuperaciones de este mes en este chat").into(),
                Some(200_003) => tr!("No se puede recuperar porque ya no se siguen mutuamente").into(),
                Some(200_002 | 100_024) => tr!("Esta racha ya no se puede recuperar").into(),
                _ => said,
            });
            me.emit(Event::StreakRestored { conv_id, error: error.unwrap_or_default() });
        });
    }
}
