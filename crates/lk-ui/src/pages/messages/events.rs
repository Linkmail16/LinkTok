use super::Messages;
use super::kit::act;
use super::model::Status;
use crate::app::AppCtx;
use crate::clients::Event;
use lk_dm::Event as E;
use lk_lang::tr;

fn send_failed(what: &str) -> &'static str {
    match what {
        "gif" => tr!("No se pudo enviar el GIF"),
        "sticker" => tr!("No se pudo enviar el sticker"),
        "card" => tr!("No se pudo enviar la tarjeta"),
        "invite" => tr!("No se pudo enviar la invitación"),
        "comment" => tr!("No se pudo enviar el comentario"),
        "music" => tr!("No se pudo enviar el sonido"),
        _ => tr!("No se pudo enviar el mensaje"),
    }
}

fn with_reason(text: &str, reason: &str) -> String {
    if reason.is_empty() { text.into() } else { tr!("%1: %2⟦aviso: motivo⟧", text, reason) }
}

impl Messages {
    pub(super) fn on_event(&mut self, e: &Event, cx: &mut AppCtx) {
        self.watch(cx);
        self.videos.event(e, cx);
        self.listener.event(e, cx);
        self.people.event(e, cx);
        self.forward.event(e, cx);
        self.mention.event(e, cx);
        self.panel.event(e, cx);
        self.input.stickers.event(e);
        if matches!(e, Event::Language) {
            return self.relabel(cx);
        }
        if matches!(e, Event::Recovered) {
            self.previews.retry();
        }
        if matches!(e, Event::Recovered) && !self.conv_id.is_empty() && !self.error.is_empty() {
            self.error.clear();
            (self.loading, self.stalled) = (true, false);
            let cursor = if self.thread.len() > 0 { self.cursor.as_str() } else { "" };
            cx.clients.dm.fetch_messages(&self.conv_id, cursor, self.opening);
        }
        if matches!(e, Event::Dm(E::UsersReady)) {
            return self.relabel(cx);
        }
        if let Event::Test(what, chats) = e
            && what == "chats"
        {
            return self.staged(chats);
        }
        let Event::Dm(e) = e else { return };
        let here = |id: &String| !id.is_empty() && *id == self.conv_id;
        match e {
            E::ConversationsChanged => self.sync(cx),
            E::InboxError { message } => self.list.error.clone_from(message),
            E::LoadingChanged => {
                if cx.clients.dm.loading() {
                    self.list.error.clear();
                }
            }
            E::StreakRestored { conv_id, error } => self.streak.done(conv_id, error, cx.ctx.time()),
            E::StickersChanged => self.input.stickers.reload(cx),
            E::PinsReady { conv_id, messages } if here(conv_id) => self.pins.clone_from(messages),
            E::GroupMembersReady { conv_id, members } if here(conv_id) => self.members.clone_from(members),
            E::TypingChanged { conv_id, typing } if here(conv_id) => {
                self.typing = *typing;
                self.typing_people = if *typing { cx.clients.dm.typing_users(conv_id) } else { Vec::new() };
            }
            E::ReadIndexChanged { conv_id, index } if here(conv_id) => self.peer_read = self.peer_read.max(*index),

            E::MessagesReceived { conv_id, messages, next_cursor, has_more, first_page, request }
                if here(conv_id) && *request == self.opening =>
            {
                (self.loading, self.has_more, self.stalled) = (false, *has_more, false);
                self.error.clear();
                self.cursor.clone_from(next_cursor);
                if *first_page {
                    self.keep_seeking(cx);
                } else if self.videos.older(messages, self.has_more, &self.conv, cx) {
                    self.load_more(cx);
                }
                if std::mem::take(&mut self.relabeling) && *first_page {
                    self.thread.relabel(messages)
                } else {
                    self.thread.add_page(messages)
                }
                self.continue_jump(cx);
            }
            E::MessagesSynced { conv_id, messages, cursor, has_more, reset } if here(conv_id) => {
                if *reset {
                    self.thread.reset();
                    self.scroll.rest();
                    self.cursor.clone_from(cursor);
                    self.opening += 1;
                    self.relabeling = false;
                    (self.has_more, self.loading, self.stalled) = (*has_more, false, false);
                    self.error.clear();
                    self.show_sending();
                    self.keep_seeking(cx);
                }
                self.thread.add_synced(messages);
            }
            E::MessagesError { conv_id, message, request } if here(conv_id) && *request == self.opening => {
                (self.loading, self.stalled, self.relabeling) = (false, true, false);
                self.videos.stop_seeking();
                self.error.clone_from(message);
                if self.jump.take().is_some() {
                    cx.toast(with_reason(tr!("No se pudo cargar el chat"), message), "alert");
                }
            }
            E::VideoStates { states } => {
                for r in self.thread.rows.iter_mut().filter(|r| !r.m.video_id.is_empty()) {
                    if let Some(up) = states.get(&r.m.video_id) {
                        r.m.gone = !up;
                    }
                }
            }

            E::MessageUpdated { conv_id, message } if here(conv_id) => self.thread.update(message),
            E::MessageReceived { message: m } if here(&m.conv_id) => {
                let bubble = cx.clients.dm.bubble();
                let known = self.thread.receive(m);
                if known.is_some() && m.kind == lk_dm::Kind::Text && !bubble.is_empty() && m.bubble != bubble && !self.input.bubble_warned {
                    self.input.bubble_warned = true;
                    cx.toast(tr!("TikTok usó la burbuja que tienes elegida en el teléfono"), "message");
                }
                if known.is_none() && m.mine {
                    self.scroll.rest();
                }
                if m.pin_notice {
                    cx.clients.dm.fetch_pins(&self.conv_id);
                }
            }
            E::ReactionsChanged { conv_id, msg_id, reactions, live } if here(conv_id) => {
                self.thread.set_reactions(msg_id, reactions.clone(), *live)
            }
            E::MessageRecalled { conv_id, msg_id, .. } if here(conv_id) => {
                self.forget_reply(msg_id);
                self.thread.recall(msg_id)
            }
            E::MessageRemoved { conv_id, msg_id } if here(conv_id) => {
                self.forget_reply(msg_id);
                if let Some(i) = self.thread.find(msg_id) {
                    let near = self.thread.rows.get(i + 1).or(i.checked_sub(1).and_then(|i| self.thread.rows.get(i)));
                    self.scroll.gone(self.thread.rows[i].n, near.map(|r| r.n));
                    self.thread.rows.remove(i);
                }
            }
            E::SendResult { client_id, ok, error, .. } => self.sent(client_id, *ok, error, cx),

            E::AcceptResult { conv_id, ok, error } if here(conv_id) => {
                (self.accepting, self.accept_confirm) = (false, false);
                self.accept_error = if *ok { String::new() } else { error.clone() };
                if *ok && let Some(c) = cx.clients.dm.conversation(conv_id) {
                    self.conv = c;
                }
            }
            E::GroupLinkRead { invite, error } => {
                let conv = self.invites.pop_front();
                if !error.is_empty() {
                    cx.toast(error, "alert");
                } else if let Some(conv) = conv {
                    self.send_extra_to(&conv, "invite", cx, |dm| dm.send_group_invite(&conv, invite));
                }
            }
            E::ChatReady { conv_id, missing } => {
                self.list.requests = false;
                self.sync(cx);
                self.list.allowed.insert(conv_id.clone());
                self.open(conv_id, cx);
                if !missing.is_empty() {
                    cx.toast(tr!("TikTok no dejó añadir a %1", missing.join(", ")), "alert");
                }
            }
            E::ChatFailed { error } => cx.toast(error, "alert"),
            E::ChatGone { conv_id } if here(conv_id) => self.close(cx),
            E::GroupActionResult { conv_id, action, ok, error } => match self.marked.result(conv_id, action, *ok, error) {
                Some(said) => said.into_iter().for_each(|(s, icon)| cx.toast(s, icon)),
                None => self.group_result(action, *ok, error, cx),
            },
            E::TranslationReady { msg_id, text, error } => {
                if !error.is_empty() {
                    cx.toast(tr!("No se pudo traducir: %1", error), "alert");
                } else if let Some(i) = self.thread.find(msg_id) {
                    self.thread.rows[i].translation.clone_from(text);
                }
            }
            E::ReadersReady { conv_id, msg_id, users, error } if here(conv_id) => {
                if error.is_empty() && self.seen.id == *msg_id {
                    self.seen.by.clone_from(users);
                }
                if self.readers_wanted.as_ref() != Some(msg_id) {
                    return;
                }
                self.readers_wanted = None;
                if error.is_empty() {
                    self.readers = Some(users.clone());
                } else {
                    cx.toast(error, "alert");
                }
            }
            E::PhotoSaved { ok, error } => {
                let done =
                    if *ok { tr!("Guardada en Descargas › LinkTok Downloads").into() } else { tr!("No se pudo guardar: %1", error) };
                cx.toast(done, if *ok { "download" } else { "alert" });
            }
            E::ClipSaved { ok, error } => {
                let done =
                    if *ok { tr!("Guardado en Descargas › LinkTok Downloads").into() } else { tr!("No se pudo guardar: %1", error) };
                cx.toast(done, if *ok { "download" } else { "alert" });
            }
            E::ClipReady { msg_id, file, error } => self.clip.ready(msg_id, file, error, cx),
            E::MessageActionResult { action, ok, error, .. } => match (*action, *ok) {
                ("pin", true) => cx.toast(tr!("Mensaje fijado"), "pin"),
                ("unpin", true) => cx.toast(tr!("Mensaje desfijado"), "pin"),
                ("pin", _) => cx.toast(with_reason(tr!("No se pudo fijar"), error), "alert"),
                ("unpin", _) => cx.toast(with_reason(tr!("No se pudo desfijar"), error), "alert"),
                ("recall", true) => cx.toast(tr!("Se anuló el envío"), "check"),
                ("recall", _) => cx.toast(with_reason(tr!("No se pudo anular el envío"), error), "alert"),
                (_, true) => cx.toast(tr!("Mensaje eliminado para ti"), "check"),
                _ => cx.toast(with_reason(tr!("No se pudo eliminar"), error), "alert"),
            },
            E::ChatActionResult { conv_id, action, ok, error } => {
                if let Some(said) = self.marked.result(conv_id, action, *ok, error) {
                    return said.into_iter().for_each(|(s, icon)| cx.toast(s, icon));
                }
                if !ok {
                    return cx.toast(if error.is_empty() { tr!("No se pudo hacer el cambio") } else { error }, "alert");
                }
                let c = cx.clients.dm.conversation(conv_id).unwrap_or_default();
                let (said, icon) = match *action {
                    "pin" => (if c.pinned { tr!("Chat fijado arriba") } else { tr!("Chat desfijado") }, "pin"),
                    "mute" if c.muted => (tr!("Chat silenciado"), "bell-off"),
                    "mute" => (tr!("Notificaciones activadas"), "bell"),
                    "star" => (if c.starred { tr!("Chat destacado") } else { tr!("Ya no está destacado") }, "star"),
                    "block" => (if c.blocked { tr!("Usuario bloqueado") } else { tr!("Usuario desbloqueado") }, "ban"),
                    "background" => (if c.has_background { tr!("Fondo cambiado para todos") } else { tr!("Fondo quitado") }, "camera"),
                    "delete" => (tr!("Chat eliminado"), "trash"),
                    _ => return,
                };
                cx.toast(said, icon);
            }
            _ => {}
        }
    }

    fn group_result(&mut self, action: &str, ok: bool, error: &str, cx: &mut AppCtx) {
        if !ok {
            return cx.toast(if error.is_empty() { tr!("No se pudo hacer el cambio") } else { error }, "alert");
        }
        let said = match action {
            "name" => tr!("Nombre cambiado"),
            "description" => tr!("Descripción cambiada"),
            "photo" => tr!("Foto del grupo cambiada"),
            "nickname" => tr!("Apodo cambiado"),
            "add" => tr!("Se añadió al grupo"),
            "remove" => tr!("Ya no está en el grupo"),
            "role" => tr!("Rol cambiado"),
            "approval" => tr!("Listo"),
            "answer" => tr!("Solicitud respondida"),
            "leave" => tr!("Saliste del grupo"),
            "dissolve" => tr!("Grupo cerrado"),
            _ => return,
        };
        cx.toast(said, "check");
    }

    fn sent(&mut self, client_id: &str, ok: bool, error: &str, cx: &mut AppCtx) {
        if self.input.waiting == client_id {
            self.input.waiting.clear();
            self.pump(cx);
        }
        let quick = self.quick.sent.remove(client_id);
        if quick && ok {
            cx.toast(tr!("Enviado"), "check");
        } else if quick && !self.input.extras.contains_key(client_id) {
            cx.toast(with_reason(send_failed(""), error), "alert");
        }
        if let Some(what) = self.input.extras.remove(client_id)
            && !ok
        {
            cx.toast(with_reason(send_failed(what), error), "alert");
        }
        let ours = self.input.sending.iter().position(|(m, _)| m.client_id == client_id).map(|i| self.input.sending.remove(i));
        let Some(i) = self.thread.find_client(client_id) else {
            if ours.is_some() && !ok {
                cx.toast(with_reason(send_failed(""), error), "alert");
            }
            return;
        };
        let r = &mut self.thread.rows[i];
        r.status = if ok { Status::Sent } else { Status::Failed };
        r.error = if ok { String::new() } else { error.into() };
    }

    fn keep_seeking(&mut self, cx: &AppCtx) {
        if !self.has_more {
            self.videos.stop_seeking();
        } else if self.videos.seeking() {
            self.load_more(cx);
        }
    }

    fn forget_reply(&mut self, msg_id: &str) {
        if self.reply.as_ref().is_some_and(|r| r.m.id == msg_id) {
            self.reply = None;
        }
    }

    fn relabel(&mut self, cx: &mut AppCtx) {
        self.sync(cx);
        if self.conv_id.is_empty() {
            return;
        }
        let dm = &cx.clients.dm;
        self.typing_people = if self.typing { dm.typing_users(&self.conv_id) } else { Vec::new() };
        dm.fetch_pins(&self.conv_id);
        if let Some(r) = &mut self.reply {
            r.preview = super::model::preview(&r.m).0;
        }
        if self.thread.len() > 0 {
            (self.relabeling, self.loading) = (true, true);
            self.opening += 1;
            dm.fetch_messages(&self.conv_id, "", self.opening);
        }
    }

    pub(super) fn accept(&mut self, cx: &AppCtx) {
        if !self.accept_confirm {
            self.accept_confirm = true;
            return;
        }
        self.accepting = true;
        self.accept_error.clear();
        act(cx, "aceptar la solicitud", |dm| dm.accept_request(&self.conv_id));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use lk_dm::{Conversation, Kind, Message};

    fn page() -> (Messages, AppCtx) {
        let ctx = egui::Context::default();
        crate::install(&ctx);
        let mut p = Messages { conv_id: "a".into(), ..Default::default() };
        p.start(Conversation { id: "a".into(), ..Default::default() });
        (p, AppCtx::offline(&ctx))
    }

    fn msg(id: &str, index: i64) -> Message {
        Message { conv_id: "a".into(), id: id.into(), index, text: id.into(), ..Default::default() }
    }

    fn received(conv: &str, request: i32, ids: &[(&str, i64)]) -> Event {
        let messages = ids.iter().map(|(id, i)| msg(id, *i)).collect();
        Event::Dm(E::MessagesReceived {
            conv_id: conv.into(),
            messages,
            next_cursor: "c".into(),
            has_more: true,
            first_page: true,
            request,
        })
    }

    #[test]
    fn una_respuesta_atrasada_no_se_cuela() {
        let (mut p, mut cx) = page();
        let now = p.opening;
        p.on_event(&received("b", now, &[("x", 1)]), &mut cx);
        p.on_event(&received("a", now - 1, &[("viejo", 1)]), &mut cx);
        assert!(p.thread.len() == 0);
        p.on_event(&received("a", now, &[("3", 3), ("2", 2)]), &mut cx);
        assert_eq!((p.thread.len(), p.cursor.as_str(), p.has_more), (2, "c", true));
        let synced =
            E::MessagesSynced { conv_id: "a".into(), messages: vec![msg("90", 90)], cursor: "z".into(), has_more: true, reset: true };
        p.on_event(&Event::Dm(synced), &mut cx);
        p.on_event(&received("a", now, &[("1", 1)]), &mut cx);
        assert_eq!((p.thread.len(), p.cursor.as_str(), p.thread.rows[0].m.id.as_str()), (1, "z", "90"));
    }

    #[test]
    fn al_cambiar_de_idioma_se_vuelven_a_pedir() {
        let (mut p, mut cx) = page();
        p.on_event(&received("a", p.opening, &[("3", 3), ("2", 2), ("1", 1)]), &mut cx);
        let (before, n) = (p.opening, p.thread.rows[1].n);
        p.on_event(&Event::Language, &mut cx);
        assert_eq!((p.thread.len(), p.relabeling), (3, true));
        p.on_event(&received("a", before, &[("0", 0)]), &mut cx);
        assert_eq!(p.thread.len(), 3);
        p.on_event(&received("a", p.opening, &[("3", 3), ("2", 2)]), &mut cx);
        assert_eq!((p.thread.len(), p.relabeling, p.thread.rows[1].n), (2, false, n));
    }

    #[test]
    fn enviando_enviado_y_fallo() {
        let (mut p, mut cx) = page();
        p.conv.is_group = true;
        p.thread.push_sending(Message { client_id: "c1".into(), mine: true, kind: Kind::Clip, ..Default::default() }, None);
        let fail = E::SendResult {
            conv_id: "a".into(),
            client_id: "c1".into(),
            ok: false,
            error: "TikTok no deja mandar videos a grupos desde la PC".into(),
        };
        p.on_event(&Event::Dm(fail), &mut cx);
        assert_eq!(
            (p.thread.rows[0].status, p.thread.rows[0].error.as_str()),
            (Status::Failed, "TikTok no deja mandar videos a grupos desde la PC")
        );
        let m = Message { client_id: "c1".into(), mine: true, ..msg("5", 5) };
        p.on_event(&Event::Dm(E::MessageReceived { message: Box::new(m) }), &mut cx);
        assert_eq!((p.thread.len(), p.thread.rows[0].status), (1, Status::Sent));
    }

    #[test]
    fn lo_que_sale_mientras_se_esta_en_otro_chat() {
        let (mut p, mut cx) = page();
        let mine = |id: &str| Message { client_id: id.into(), conv_id: "a".into(), mine: true, ..Default::default() };
        for id in ["c1", "c2"] {
            p.input.sending.push((mine(id), None));
            p.thread.push_sending(mine(id), None);
        }
        p.conv_id = "b".into();
        p.start(Conversation { id: "b".into(), ..Default::default() });
        p.show_sending();
        assert_eq!(p.thread.len(), 0);
        let result = |id: &str, ok| {
            Event::Dm(E::SendResult { conv_id: "a".into(), client_id: id.into(), ok, error: if ok { "" } else { "sin red" }.into() })
        };
        p.on_event(&result("c1", false), &mut cx);
        assert_eq!(cx.toast.take().map(|t| t.text), Some("No se pudo enviar el mensaje: sin red".into()));
        p.conv_id = "a".into();
        p.start(Conversation { id: "a".into(), ..Default::default() });
        p.show_sending();
        assert_eq!((p.thread.len(), p.thread.rows[0].m.client_id.as_str(), p.thread.rows[0].status), (1, "c2", Status::Sending));
        p.on_event(&result("c2", true), &mut cx);
        p.thread.add_page(&[Message { id: "7".into(), index: 7, ..mine("c2") }]);
        assert_eq!((p.thread.len(), p.input.sending.len(), cx.toast.is_none()), (1, 0, true));
    }

    #[test]
    fn lo_escrito_espera_en_su_chat() {
        let (mut p, _) = page();
        p.input.text = "a medias".into();
        p.leave_draft();
        p.conv_id = "b".into();
        p.start(Conversation { id: "b".into(), ..Default::default() });
        assert!(p.input.text.is_empty());
        p.input.text = "  ".into();
        p.leave_draft();
        assert_eq!(p.drafts.keys().collect::<Vec<_>>(), ["a"]);
        p.input.resume(p.drafts.remove("a").unwrap());
        assert_eq!(p.input.text, "a medias");
    }

    #[test]
    fn la_invitacion_va_al_chat_donde_se_pidio() {
        let (mut p, mut cx) = page();
        p.invites.push_back("a".into());
        p.conv_id = "b".into();
        let read = || Event::Dm(E::GroupLinkRead { invite: Default::default(), error: String::new() });
        p.on_event(&read(), &mut cx);
        p.on_event(&read(), &mut cx);
        let to: Vec<String> = cx
            .clients
            .poll()
            .into_iter()
            .filter_map(|e| if let Event::Dm(E::SendResult { conv_id, .. }) = e { Some(conv_id) } else { None })
            .collect();
        assert_eq!(to, ["a"]);
    }

    #[test]
    fn a_un_mensaje_anulado_no_se_le_responde() {
        let (mut p, mut cx) = page();
        p.on_event(&received("a", p.opening, &[("3", 3), ("2", 2)]), &mut cx);
        p.start_reply(0);
        assert!(p.reply.is_some());
        p.on_event(
            &Event::Dm(E::MessageRecalled { conv_id: "a".into(), msg_id: "3".into(), by_uid: "9".into(), by_name: String::new() }),
            &mut cx,
        );
        assert!(p.reply.is_none());
        p.toggle_reaction(0, "😂", &mut cx);
        p.start_reply(0);
        assert!(p.reply.is_none() && p.thread.rows[0].m.reactions.is_empty());
        p.start_reply(1);
        p.on_event(&Event::Dm(E::MessageRemoved { conv_id: "a".into(), msg_id: "2".into() }), &mut cx);
        assert!(p.reply.is_none() && p.thread.len() == 1);
    }

    #[test]
    fn se_cierra_si_el_chat_ya_no_esta() {
        let (mut p, mut cx) = page();
        p.on_event(&Event::Dm(E::ChatGone { conv_id: "otro".into() }), &mut cx);
        assert_eq!(p.conv_id, "a");
        p.on_event(&Event::Dm(E::ChatGone { conv_id: "a".into() }), &mut cx);
        assert!(p.conv_id.is_empty() && p.thread.len() == 0);
    }
}
