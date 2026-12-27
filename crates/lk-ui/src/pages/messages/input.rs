use super::kit::{self, MenuLook, act, menu_rows};
use super::model::or;
use super::people::Person;
use super::stickers::{Choice, StickerPicker};
use super::{Link, Messages, Reply, WhisperTo, when};
use crate::anim::{self, Ease};
use crate::app::AppCtx;
use crate::components::{Avatar, LkButton, Popup, Side, Spinner, at, touch_as};
use crate::icons::Icon;
use crate::images::Img;
use crate::paint;
use crate::shared::SharePopup;
use crate::text::{self, Regular, SemiBold};
use crate::theme::{rgb, theme};
use egui::{Align2, Color32, CursorIcon, Event, Id, Key, Modifiers, Rect, ScrollArea, Sense, Stroke, Ui, pos2, vec2};
use lk_dm::{Attachment, Dm, Kind, Mention, MentionTarget, Message, Quote, SendOptions, Whisper};
use lk_lang::tr;
use std::collections::{HashMap, VecDeque};
use std::path::PathBuf;

const MAX_FILES: usize = 20;
const MAX_TEXT: usize = 6000;

#[derive(Default)]
pub struct Composer {
    pub text: String,
    known: String,
    pub focus: bool,
    pub id: Option<Id>,
    files: Vec<Attachment>,
    show_last: bool,
    query: Option<(String, usize)>,
    place: (usize, usize),
    picked: Vec<MentionTarget>,
    outbox: VecDeque<Outgoing>,
    pub waiting: String,
    pub sending: Vec<(Message, Option<PathBuf>)>,
    pub extras: HashMap<String, &'static str>,
    pub bubble_warned: bool,
    pub plus: Popup,
    pub stickers: StickerPicker,
    v_down: bool,
}

#[derive(Default)]
pub struct Quick {
    text: String,
    pub id: Option<Id>,
    pub sent: std::collections::HashSet<String>,
}

enum Body {
    Photo(PathBuf),
    Clip(PathBuf),
    Text(String, Option<Box<Message>>),
}

struct Outgoing {
    conv_id: String,
    client_id: String,
    body: Body,
    options: SendOptions,
}

pub struct Draft {
    text: String,
    picked: Vec<MentionTarget>,
}

impl Composer {
    pub fn draft(&mut self) -> Option<Draft> {
        let (text, picked) = (std::mem::take(&mut self.text), std::mem::take(&mut self.picked));
        (!text.trim().is_empty()).then_some(Draft { text, picked })
    }

    pub fn resume(&mut self, d: Draft) {
        (self.text, self.picked) = (d.text, d.picked);
    }

    pub fn reset(&mut self) {
        self.text.clear();
        self.known.clear();
        self.files.clear();
        self.query = None;
        self.picked.clear();
    }

    fn ready(&self) -> bool {
        !self.text.trim().is_empty() || !self.files.is_empty()
    }
}

#[derive(Clone, Copy)]
enum Plus {
    Files,
    Gif,
    Card,
    Banner,
    Pet,
    Invite,
    Bubble,
    Whisper,
    Hide,
}

pub fn mention_ranges(text: &str, picked: &[MentionTarget]) -> Vec<Mention> {
    let mut names: Vec<&MentionTarget> = picked.iter().filter(|p| !p.name.is_empty()).collect();
    names.sort_by_key(|p| std::cmp::Reverse(p.name.chars().count()));
    let (mut out, mut from) = (Vec::new(), 0);
    while let Some(start) = text[from..].find('@').map(|i| i + from) {
        from = start + 1;
        if let Some(p) = names.iter().find(|p| text[from..].starts_with(&p.name)) {
            from += p.name.len();
            out.push(Mention { start, end: from, uid: p.uid.clone() });
        }
    }
    out
}

fn mention_query(text: &str, cursor: usize) -> Option<(String, usize)> {
    let before = &text[..kit::byte_at(text, cursor)];
    let word = before.rsplit(char::is_whitespace).next()?;
    let q = word.strip_prefix('@').filter(|q| !q.contains('@'))?;
    Some((q.to_owned(), cursor.checked_sub(q.chars().count() + 1)?))
}

impl Messages {
    pub(super) fn closed(&self) -> bool {
        self.conv.request || self.conv.blocked
    }

    pub(super) fn composer_height(&self, ui: &Ui, width: f32) -> f32 {
        if self.conv.blocked {
            return self.blocked_text(ui, width).1 + 38.0 + 32.0;
        }
        if self.conv.request {
            return self.request_text(ui, width).1 + 38.0 + 32.0;
        }
        let bar = if self.reply.is_some() || self.whisper.is_some() { 46.0 } else { 0.0 };
        76.0 + bar + if self.input.files.is_empty() { 0.0 } else { 92.0 }
    }

    pub(super) fn send_extra(&mut self, what: &'static str, cx: &AppCtx, send: impl FnOnce(&Dm) -> String) {
        let conv = self.conv_id.clone();
        self.send_extra_to(&conv, what, cx, send);
    }

    pub(super) fn send_extra_to(&mut self, conv: &str, what: &'static str, cx: &AppCtx, send: impl FnOnce(&Dm) -> String) -> String {
        let id = SharePopup::deliver(cx, conv, send);
        self.input.extras.insert(id.clone(), what);
        id
    }

    pub(super) fn add_files(&mut self, files: &[PathBuf], cx: &mut AppCtx) -> usize {
        if self.conv_id.is_empty() || self.closed() {
            return 0;
        }
        let list = cx.clients.dm.attachable(files);
        let (found, room) = (list.len(), MAX_FILES.saturating_sub(self.input.files.len()));
        self.input.files.extend(list.into_iter().take(room));
        if found > room {
            cx.toast(tr!("Hasta 20 archivos a la vez"), "alert");
        }
        if found > 0 {
            (self.input.show_last, self.input.focus) = (true, true);
        }
        found
    }

    pub(super) fn pump(&mut self, cx: &AppCtx) {
        if !self.input.waiting.is_empty() {
            return;
        }
        let Some(o) = self.input.outbox.pop_front() else { return };
        self.input.waiting = o.client_id;
        let id = SharePopup::deliver(cx, &o.conv_id, |dm| match &o.body {
            Body::Photo(f) => dm.send_photo(&o.conv_id, f, &o.options),
            Body::Clip(f) => dm.send_video_file(&o.conv_id, f, &o.options),
            Body::Text(t, reply) => dm.send_text(&o.conv_id, t, reply.as_deref(), &o.options),
        });
        if id.starts_with("prueba-") {
            if let Some(i) = self.thread.find_client(&self.input.waiting) {
                self.thread.rows[i].m.client_id.clone_from(&id);
            }
            if let Some((m, _)) = self.input.sending.iter_mut().find(|(m, _)| m.client_id == self.input.waiting) {
                m.client_id.clone_from(&id);
            }
            self.input.waiting = id;
        }
    }

    pub(super) fn show_sending(&mut self) {
        for (m, local) in self.input.sending.iter().filter(|(m, _)| m.conv_id == self.conv_id) {
            if self.thread.find_client(&m.client_id).is_none() {
                self.thread.push_sending(m.clone(), local.clone());
            }
        }
    }

    pub(super) fn send(&mut self, cx: &mut AppCtx) {
        if !self.input.ready() || self.conv_id.is_empty() || self.closed() || !connected(cx) {
            return;
        }
        let whisper = self.whisper.take().filter(|_| self.conv.is_group);
        let note = whisper.as_ref().map(|w| Whisper {
            except: w.except,
            uids: w.uids.clone(),
            text: if w.except { tr!("Oculto para %1", w.name) } else { tr!("Solo lo ve %1", w.name) },
        });
        let options = |id: &str| {
            let mut o = SendOptions { client_id: id.into(), ..Default::default() };
            if let Some(w) = &whisper {
                *(if w.except { &mut o.hidden_from } else { &mut o.visible_to }) = w.uids.clone();
            }
            o
        };
        let base = Message { conv_id: self.conv_id.clone(), mine: true, time: when::now_ms(), whisper: note, ..Default::default() };
        for f in std::mem::take(&mut self.input.files) {
            let id = cx.clients.dm.new_client_id();
            let clip = f.kind == Kind::Clip;
            let m = Message { client_id: id.clone(), kind: f.kind, msg_type: if clip { 1803 } else { 1802 }, ..base.clone() };
            self.input.sending.push((m.clone(), Some(f.path.clone())));
            self.thread.push_sending(m, Some(f.path.clone()));
            let body = if clip { Body::Clip(f.path) } else { Body::Photo(f.path) };
            self.input.outbox.push_back(Outgoing { conv_id: self.conv_id.clone(), options: options(&id), client_id: id, body });
        }
        let text = self.input.text.trim().to_owned();
        let reply = self.reply.take();
        if !text.is_empty() {
            let id = cx.clients.dm.new_client_id();
            let mentions: Vec<MentionTarget> =
                self.input.picked.iter().filter(|p| text.contains(&format!("@{}", p.name))).cloned().collect();
            let quote = reply.as_ref().map(|r| Quote {
                id: r.m.id.clone(),
                uid: r.m.sender.clone(),
                kind: r.m.kind,
                text: r.preview.clone(),
                image: r.image.clone(),
                name: r.name.clone(),
                mine: r.m.mine,
                ..Default::default()
            });
            let m = Message {
                client_id: id.clone(),
                kind: Kind::Text,
                msg_type: 7,
                text: text.clone(),
                bubble: cx.clients.dm.bubble(),
                mentions: mention_ranges(&text, &mentions),
                quote,
                ..base
            };
            self.input.sending.push((m.clone(), None));
            self.thread.push_sending(m, None);
            let options = SendOptions { mentions, ..options(&id) };
            self.input.outbox.push_back(Outgoing {
                conv_id: self.conv_id.clone(),
                client_id: id,
                body: Body::Text(text, reply.map(|r| Box::new(r.m))),
                options,
            });
        }
        self.pump(cx);
        self.input.reset();
        self.scroll.rest();
    }

    fn mention_matches(&self) -> Vec<(Person, bool)> {
        let Some((q, _)) = self.input.query.as_ref().filter(|_| self.conv.is_group) else { return Vec::new() };
        let q = q.to_lowercase();
        let all = Person { uid: "0".into(), nickname: tr!("todos⟦mención a todo el grupo⟧").into(), ..Default::default() };
        let people = self.members.iter().filter(|m| !m.me).map(|m| (Person::from(m), false)).chain([(all, true)]);
        people.filter(|(p, _)| q.is_empty() || format!("{} {}", p.name(), p.username).to_lowercase().contains(&q)).take(6).collect()
    }

    fn pick_mention(&mut self, p: &Person, ctx: &egui::Context, id: Id) {
        let Some((_, start)) = self.input.query.take() else { return };
        let text = &mut self.input.text;
        let cursor = kit::cursor(ctx, id).unwrap_or(usize::MAX).min(text.chars().count());
        let put = format!("@{} ", p.name());
        let (a, b) = (kit::byte_at(text, start), kit::byte_at(text, cursor));
        text.replace_range(a..b.max(a), &put);
        kit::set_cursor(ctx, id, start + put.chars().count());
        self.input.picked.push(MentionTarget { uid: p.uid.clone(), name: p.name().into() });
        self.input.focus = true;
    }

    pub(super) fn composer_ui(&mut self, ui: &mut Ui, full: Rect, cx: &mut AppCtx) {
        let t = theme();
        ui.painter().hline(full.x_range(), full.top() + 0.5, Stroke::new(1.0, t.border_soft));
        if self.conv.blocked {
            return self.blocked_ui(ui, full, cx);
        }
        if self.conv.request {
            return self.request_ui(ui, full, cx);
        }
        if self.reply.is_some() || self.whisper.is_some() {
            self.reply_ui(ui, Rect::from_min_size(full.min + vec2(0.0, 1.0), vec2(full.width(), 46.0)), cx);
        }
        if !self.input.files.is_empty() {
            let r = Rect::from_min_max(pos2(full.left() + 20.0, full.bottom() - 156.0), pos2(full.right() - 20.0, full.bottom() - 72.0));
            self.tray_ui(ui, r, cx);
        }

        let plus = Rect::from_min_size(pos2(full.left() + 16.0, full.bottom() - 58.0), vec2(40.0, 40.0));
        let hit = touch_as(ui, plus, "más");
        let on = self.input.plus.is_open();
        let fill = anim::color(ui.ctx(), hit.id.with("c"), if on || hit.hovered() { t.surface_hover } else { t.surface_hi }, 120);
        let turn = anim::toggle(ui.ctx(), hit.id.with("giro"), on, 140, Ease::OutQuad);
        ui.painter().circle_filled(plus.center(), 20.0, fill);
        Icon::new("plus").size(20.0).color(t.text).angle(turn * std::f32::consts::FRAC_PI_4).paint(ui.painter(), plus.center());
        if hit.clicked() {
            self.input.plus.toggle(ui.ctx());
        }
        self.plus_ui(ui, plus, cx);

        let ready = self.input.ready() && connected(cx);
        let send = Rect::from_min_size(pos2(full.right() - 56.0, full.bottom() - 58.0), vec2(40.0, 40.0));
        let hit = ui.interact(send, ui.unique_id().with("enviar"), Sense::click());
        let hit = if ready { hit.on_hover_cursor(CursorIcon::PointingHand) } else { hit };
        let show = anim::value(ui.ctx(), hit.id.with("o"), if ready { 1.0 } else { 0.35 }, 150, Ease::Linear);
        let k =
            anim::value(ui.ctx(), hit.id.with("s"), if ready && hit.is_pointer_button_down_on() { 0.88 } else { 1.0 }, 90, Ease::Linear);
        let mut p = ui.painter().clone();
        p.multiply_opacity(show);
        let color = if ready && hit.hovered() { t.accent_hover } else { t.accent };
        Icon::new("send-solid").size(26.0).color(color).scale(k).angle((-35f32).to_radians()).paint(&p, send.center());

        let bx = Rect::from_min_max(pos2(plus.right() + 10.0, full.bottom() - 61.0), pos2(send.left() - 10.0, full.bottom() - 15.0));
        let id = *self.input.id.insert(ui.unique_id().with("escribir"));
        let focused = ui.memory(|m| m.has_focus(id));
        let back = ui.interact(bx, id.with("fondo"), Sense::click()).on_hover_cursor(CursorIcon::Text);
        paint::rect(ui.painter(), bx, 23.0, t.surface_hi, Stroke::new(1.0, if focused { t.border } else { Color32::TRANSPARENT }));
        let sticker = Rect::from_min_size(pos2(bx.right() - 44.0, bx.center().y - 20.0), vec2(40.0, 40.0));
        self.sticker_button(ui, sticker, None, cx);

        let matches = self.mention_matches();
        let mut go = hit.clicked();
        if focused {
            self.keys(ui, id, &matches, &mut go, cx);
        }
        if !self.menu_open() && kit::escaped(ui, id) {
            if self.input.query.take().is_none() {
                (self.reply, self.whisper) = (None, None);
            }
            self.input.focus = true;
        }
        let hint = if !connected(cx) {
            tr!("Conectando…")
        } else if self.input.files.is_empty() {
            tr!("Enviar un mensaje…")
        } else {
            tr!("Añade un mensaje (se manda al final)")
        };
        let inner = Rect::from_min_max(pos2(bx.left() + 18.0, bx.top()), pos2(bx.right() - 50.0, bx.bottom()));
        let r = kit::field(ui, inner, id, &mut self.input.text, hint, 14.0, MAX_TEXT);
        if back.clicked() || std::mem::take(&mut self.input.focus) {
            r.request_focus();
        }
        let place = (kit::cursor(ui.ctx(), id).unwrap_or(0), self.input.text.len());
        if place != self.input.place {
            self.input.place = place;
            self.input.query = if self.conv.is_group { mention_query(&self.input.text, place.0) } else { None };
        }
        if self.input.text != self.input.known {
            self.input.known.clone_from(&self.input.text);
            if !crate::dev::hooks().testing {
                cx.clients.dm.send_typing(&self.conv_id, !self.input.text.trim().is_empty());
            }
        }
        if !matches.is_empty() {
            let r = pos2(plus.right() + 10.0, full.bottom() - 68.0);
            if let Some(p) = mention_list(ui, r, (full.width() - 100.0).min(340.0), &matches, cx) {
                self.pick_mention(&p, ui.ctx(), id);
            }
        }
        if go && ready {
            self.send(cx);
            self.input.focus = true;
        }
    }

    fn menu_open(&self) -> bool {
        let popups = [&self.input.plus, &self.chat_menu.popup, &self.msg_menu.popup, &self.picker, &self.list.new_menu];
        popups.iter().any(|p| p.is_open()) || self.input.stickers.is_open()
    }

    fn keys(&mut self, ui: &Ui, id: Id, matches: &[(Person, bool)], go: &mut bool, cx: &mut AppCtx) {
        if ui.input_mut(|i| i.consume_key(Modifiers::NONE, Key::Enter)) {
            match matches.first() {
                Some((p, _)) => self.pick_mention(p, ui.ctx(), id),
                None => *go = true,
            }
        }
        let mut paste = false;
        ui.input_mut(|i| {
            let mut told = false;
            i.events.retain(|e| match e {
                Event::Paste(_) => {
                    told = true;
                    let media = has_media();
                    paste |= media;
                    !media
                }
                Event::PasteImage(_) => {
                    (told, paste) = (true, true);
                    false
                }
                _ => true,
            });
            self.input.v_down |= told;
            for e in &i.events {
                if let Event::Key { key: Key::V, pressed, .. } = e {
                    paste |= !*pressed && !self.input.v_down;
                    self.input.v_down = *pressed;
                }
            }
        });
        if paste {
            self.paste(cx);
        }
    }

    pub(super) fn paste(&self, cx: &AppCtx) {
        let (dm, tx, wake, conv) = (cx.clients.dm.clone(), self.picked.0.clone(), cx.clients.wake.clone(), self.conv_id.clone());
        std::thread::spawn(move || {
            let files = dm.clipboard_media();
            if !files.is_empty() {
                let _ = tx.send(super::Picked::Attach(conv, files));
                wake();
            }
        });
    }

    fn sticker_button(&mut self, ui: &mut Ui, r: Rect, video: Option<&Message>, cx: &mut AppCtx) {
        let t = theme();
        let hit = touch_as(ui, r, "stickers");
        let on = self.input.stickers.is_open();
        Icon::new("smile").size(21.0).color(if on || hit.hovered() { t.text } else { t.text_dim }).paint(ui.painter(), r.center());
        if hit.clicked() {
            if on {
                self.input.stickers.close();
            } else if video.is_none() && self.whisper.is_some() {
                cx.toast(tr!("Los stickers no se pueden mandar en susurro"), "alert");
            } else {
                self.input.stickers.open(cx);
            }
        }
        if let Some(choice) = self.input.stickers.show(ui.ctx(), r, cx) {
            let conv = self.conv_id.clone();
            let to = video.cloned().or_else(|| self.reply.take().map(|r| r.m));
            let id = self.send_extra_to(&conv, "sticker", cx, |dm| match &choice {
                Choice::Saved(id) => dm.send_sticker_id(&conv, id, to.as_ref()),
                Choice::New(s) => dm.send_sticker_data(&conv, s, to.as_ref()),
            });
            if video.is_some() {
                self.quick.sent.insert(id);
            }
        }
    }

    pub(super) fn quick_height(&self) -> f32 {
        if self.closed() || self.conv_id.is_empty() { 0.0 } else { 72.0 }
    }

    pub(super) fn quick_keys(&mut self, ui: &Ui) {
        if self.input.stickers.is_open() && ui.input_mut(|i| i.consume_key(Modifiers::NONE, Key::Escape)) {
            self.input.stickers.close();
        }
        if let Some(id) = self.quick.id {
            kit::escaped(ui, id);
        }
    }

    pub(super) fn quick_ui(&mut self, ui: &mut Ui, full: Rect, cx: &mut AppCtx) {
        let Some((to, name)) = self.videos.current().map(|(m, name)| (m.clone(), name.to_owned())) else { return };
        let t = theme();
        ui.painter().rect_filled(full, 0.0, t.bg);
        ui.painter().hline(full.x_range(), full.top() + 0.5, Stroke::new(1.0, t.border_soft));
        let row = Rect::from_center_size(full.center(), vec2((full.width() - 32.0).min(620.0), 46.0));
        let send = Rect::from_center_size(pos2(row.right() - 20.0, row.center().y), vec2(40.0, 40.0));
        let ready = !self.quick.text.trim().is_empty() && connected(cx);
        let hit = ui.interact(send, ui.unique_id().with("enviar respuesta"), Sense::click());
        let hit = if ready { hit.on_hover_cursor(CursorIcon::PointingHand) } else { hit };
        let mut p = ui.painter().clone();
        p.multiply_opacity(if ready { 1.0 } else { 0.35 });
        let color = if ready && hit.hovered() { t.accent_hover } else { t.accent };
        Icon::new("send-solid").size(26.0).color(color).angle((-35f32).to_radians()).paint(&p, send.center());

        let bx = Rect::from_min_max(row.min, pos2(send.left() - 10.0, row.bottom()));
        let id = *self.quick.id.insert(ui.unique_id().with("responder al video"));
        let focused = ui.memory(|m| m.has_focus(id));
        let back = ui.interact(bx, id.with("fondo"), Sense::click()).on_hover_cursor(CursorIcon::Text);
        paint::rect(ui.painter(), bx, 23.0, t.surface_hi, Stroke::new(1.0, if focused { t.border } else { Color32::TRANSPARENT }));
        let sticker = Rect::from_center_size(pos2(bx.right() - 24.0, bx.center().y), vec2(40.0, 40.0));
        self.sticker_button(ui, sticker, Some(&to), cx);
        let hint = if !connected(cx) {
            tr!("Conectando…").to_owned()
        } else if name.is_empty() {
            tr!("Enviar un mensaje…").to_owned()
        } else {
            tr!("Responder a %1", name)
        };
        let go = hit.clicked() || focused && ui.input_mut(|i| i.consume_key(Modifiers::NONE, Key::Enter));
        let inner = Rect::from_min_max(pos2(bx.left() + 18.0, bx.top()), pos2(bx.right() - 50.0, bx.bottom()));
        let r = kit::field(ui, inner, id, &mut self.quick.text, &hint, 14.0, MAX_TEXT);
        if back.clicked() || go {
            r.request_focus();
        }
        if go && ready {
            self.quick_send(&to, &name, cx);
        }
    }

    fn quick_send(&mut self, to: &Message, name: &str, cx: &mut AppCtx) {
        let (preview, image) = super::preview(to);
        let name = or(name, &self.conv.name).to_owned();
        let text = std::mem::take(&mut self.quick.text);
        let old = (
            std::mem::replace(&mut self.input.text, text),
            std::mem::take(&mut self.input.known),
            std::mem::take(&mut self.input.files),
            std::mem::take(&mut self.input.picked),
        );
        let reply = self.reply.replace(Reply { m: to.clone(), preview, image, name });
        let whisper = self.whisper.take();
        self.send(cx);
        if let Some((m, _)) = self.input.sending.last() {
            self.quick.sent.insert(m.client_id.clone());
        }
        (self.input.text, self.input.known, self.input.files, self.input.picked) = old;
        (self.reply, self.whisper) = (reply, whisper);
    }

    fn plus_ui(&mut self, ui: &Ui, anchor: Rect, cx: &mut AppCtx) {
        let mut items = vec![
            (Plus::Files, "images", tr!("Fotos y videos"), false),
            (Plus::Gif, "smile", tr!("GIF desde un enlace"), false),
            (Plus::Card, "mail", tr!("Tarjeta de felicitación"), false),
            (Plus::Banner, "bookmark", tr!("Tarjeta con título"), false),
            (Plus::Pet, "gift", tr!("Invitar a una mascota de racha"), false),
            (Plus::Invite, "link", tr!("Invitación a un grupo"), false),
            (Plus::Bubble, "palette", tr!("Burbuja de mis mensajes"), false),
        ];
        if self.whisper.is_some() {
            items.retain(|i| matches!(i.0, Plus::Files | Plus::Bubble));
        }
        if self.conv.is_group {
            items.extend([(Plus::Whisper, "eye", tr!("Susurrar a…"), false), (Plus::Hide, "user", tr!("Ocultar el mensaje a…"), false)]);
        }
        self.input.plus.width(kit::menu_width(ui.ctx(), &items, 250.0)).style(6.0, 14.0);
        let anchor = anchor.with_min_y(anchor.top() - 2.0);
        let Some(Some(what)) = self.input.plus.show(ui.ctx(), anchor, Side::Above, |ui| menu_rows(ui, MenuLook::plus(), &items)) else {
            return;
        };
        self.input.plus.close();
        self.plus_do(what, cx);
    }

    fn plus_do(&mut self, what: Plus, cx: &mut AppCtx) {
        match what {
            Plus::Files => self.ask_media(cx),
            Plus::Gif | Plus::Invite => {
                self.link_text.clear();
                cx.ctx.memory_mut(|m| m.focused().into_iter().for_each(|id| m.surrender_focus(id)));
                self.link = Some(if matches!(what, Plus::Gif) { Link::Gif } else { Link::Invite });
            }
            Plus::Card => self.cards.write(false, cx),
            Plus::Banner => self.cards.write(true, cx),
            Plus::Pet => {
                let conv = self.conv_id.clone();
                self.send_extra("invite", cx, |dm| dm.send_pet_invite(&conv));
            }
            Plus::Bubble => self.bubbles.open(),
            Plus::Whisper => self.whisper_pick(false, cx),
            Plus::Hide => self.whisper_pick(true, cx),
        }
    }

    fn reply_ui(&mut self, ui: &mut Ui, r: Rect, cx: &AppCtx) {
        let t = theme();
        let p = ui.painter().clone();
        let cy = r.center().y + 3.0;
        let color = if self.whisper.is_some() { t.cyan_text } else { t.accent };
        p.rect_filled(Rect::from_min_max(pos2(r.left() + 20.0, r.top() + 10.0), pos2(r.left() + 23.0, r.bottom() - 4.0)), 1.5, color);
        let mut x = r.left() + 32.0;
        if let Some(q) = self.reply.as_ref().filter(|q| !q.image.is_empty()) {
            let b = Rect::from_min_size(pos2(x, cy - 17.0), vec2(26.0, 34.0));
            let img = cx.images.cover(&q.image, b.size());
            if q.m.kind != Kind::Sticker {
                p.rect_filled(b, 5.0, t.surface_hi);
            }
            match &img {
                Img::Ready(i) if q.m.kind == Kind::Sticker => {
                    let k = (b.width() / i.natural.x).min(b.height() / i.natural.y);
                    paint::image(
                        &p,
                        Rect::from_center_size(b.center(), i.natural * k),
                        0.0,
                        i.texture.id(),
                        i.texture.size_vec2(),
                        Color32::WHITE,
                    );
                }
                Img::Ready(i) => paint::image(&p, b, 5.0, i.texture.id(), i.texture.size_vec2(), Color32::WHITE),
                Img::Loading => Spinner::new().size(14.0).stroke(2.0).paint(&p, b.center()),
                Img::Failed => {}
            }
            x = b.right() + 10.0;
        }
        let width = r.right() - 52.0 - x;
        let title = match (&self.whisper, &self.reply) {
            (Some(WhisperTo { except: true, name, .. }), _) => tr!("No lo verá %1", name),
            (Some(w), _) => tr!("Susurro: solo lo verá %1", w.name),
            (_, Some(q)) if q.m.mine => tr!("Respondiendo a ti").into(),
            (_, Some(q)) => tr!("Respondiendo a %1", q.name),
            _ => String::new(),
        };
        let preview = self.reply.as_ref().map_or("", |q| q.preview.as_str());
        let up = if preview.is_empty() { 0.0 } else { 8.0 };
        let color = if self.whisper.is_some() { t.cyan_text } else { t.text_dim };
        text::elide(&p, pos2(x, cy - up), Align2::LEFT_CENTER, &title, text::font(12.0, SemiBold), color, width);
        if up > 0.0 {
            text::elide(
                &p,
                pos2(x, cy + up),
                Align2::LEFT_CENTER,
                &kit::first_line(preview),
                text::font(12.0, Regular),
                t.text_mute,
                width,
            );
        }
        let b = Rect::from_center_size(pos2(r.right() - 30.0, cy), vec2(28.0, 28.0));
        if at(ui, b, |ui| ui.add(crate::components::IconButton::new("x").size(28.0).icon_size(14.0).plain())).clicked() {
            (self.reply, self.whisper) = (None, None);
        }
    }

    fn tray_ui(&mut self, ui: &mut Ui, r: Rect, cx: &AppCtx) {
        let t = theme();
        let (mut remove, mut see) = (None, None);
        let (files, peeks) = (&self.input.files, &mut self.peeks);
        let last = std::mem::take(&mut self.input.show_last);
        at(ui, r, |ui| {
            ui.set_clip_rect(r);
            let wheel = if ui.rect_contains_pointer(r) { ui.input(|i| i.smooth_scroll_delta().y) } else { 0.0 };
            let id = ui.unique_id().with("corrida");
            let total = files.len() as f32 * 86.0 - 8.0;
            let max = (total - r.width()).max(0.0);
            let mut from: f32 = ui.data(|d| d.get_temp(id)).unwrap_or(0.0);
            from = if last { max } else { (from - wheel).clamp(0.0, max) };
            ui.data_mut(|d| d.insert_temp(id, from));
            ScrollArea::neither().show(ui, |ui| {
                for (i, f) in files.iter().enumerate() {
                    let cell = Rect::from_min_size(pos2(r.left() - from + i as f32 * 86.0, r.top()), vec2(78.0, 84.0));
                    if !cell.intersects(r) {
                        continue;
                    }
                    let b = Rect::from_min_size(pos2(cell.left(), cell.bottom() - 76.0), vec2(72.0, 76.0));
                    let p = ui.painter().clone();
                    paint::rect(&p, b, 10.0, t.surface_hi, Stroke::new(1.0, t.border));
                    if f.kind == Kind::Clip {
                        peeks.get(&f.path, cx).paint(&p, b.shrink(1.0), 0.0, 11.0);
                    } else {
                        cx.images.paint(&p, &crate::images::local(&f.path), b.shrink(1.0), 0.0);
                    }
                    if touch_as(ui, b, ("ver", i)).clicked() {
                        see = Some(i);
                    }
                    let c = pos2(cell.right() - 10.0, cell.top() + 10.0);
                    let x = touch_as(ui, Rect::from_center_size(c, vec2(26.0, 26.0)), ("quitar", i));
                    p.circle_filled(c, 10.0, if x.hovered() { t.accent } else { rgb(0x3a3a44) });
                    Icon::new("x").size(10.0).stroke(3.0).color(Color32::WHITE).paint(&p, c);
                    if x.clicked() {
                        remove = Some(i);
                    }
                }
            });
        });
        if let Some(i) = remove {
            self.input.files.remove(i);
        } else if let Some(i) = see {
            self.see_file(i, cx);
        }
    }

    pub(super) fn see_file(&mut self, i: usize, cx: &AppCtx) {
        let Some(f) = self.input.files.get(i) else { return };
        if f.kind == Kind::Clip {
            self.clip.open(&self.conv_id, &Message::default(), Some(f.path.clone()), cx);
        } else {
            self.photo.open(&Default::default(), Some(&f.path), &cx.ctx);
        }
    }

    fn request_text(&self, ui: &Ui, width: f32) -> (Vec<(String, f32, Color32)>, f32) {
        let t = theme();
        let ask = if self.conv.name.is_empty() {
            tr!("Esta persona quiere enviarte mensajes. No sabrá que los viste hasta que aceptes.").into()
        } else {
            tr!("%1 quiere enviarte mensajes. No sabrá que los viste hasta que aceptes.", self.conv.name)
        };
        let mut lines = vec![(ask, 13.0, t.text_dim)];
        if !self.accept_error.is_empty() {
            lines.push((tr!("No se pudo aceptar: %1", self.accept_error), 12.0, t.accent));
        }
        let total = lines_height(ui, &lines, width);
        (lines, total)
    }

    fn blocked_text(&self, ui: &Ui, width: f32) -> (Vec<(String, f32, Color32)>, f32) {
        let t = theme();
        let lines = vec![
            (tr!("Has bloqueado a este usuario").into(), 14.0, t.text),
            (tr!("Desbloquéalo para escribirle o ver sus videos").into(), 13.0, t.text_dim),
        ];
        let total = lines_height(ui, &lines, width);
        (lines, total)
    }

    fn blocked_ui(&mut self, ui: &mut Ui, r: Rect, cx: &AppCtx) {
        let y = put_lines(ui, r, self.blocked_text(ui, r.width()).0);
        let label = tr!("Desbloquear");
        let w = (text::width(ui.painter(), label, text::font(14.0, SemiBold)) + 32.0).max(150.0);
        let b = Rect::from_min_size(pos2(r.center().x - w / 2.0, y), vec2(w, 38.0));
        if at(ui, b, |ui| ui.push_id("desbloquear", |ui| ui.add(LkButton::new(label).secondary().width(w).min_size(w, 38.0))).inner)
            .clicked()
        {
            act(cx, "desbloquear", |dm| dm.set_blocked(&self.conv_id, false));
        }
    }

    fn request_ui(&mut self, ui: &mut Ui, r: Rect, cx: &AppCtx) {
        let t = theme();
        let y = put_lines(ui, r, self.request_text(ui, r.width()).0);
        let p = ui.painter().clone();
        let label = if self.accepting {
            tr!("Aceptando…")
        } else if self.accept_confirm {
            tr!("Sí, aceptar solicitud")
        } else {
            tr!("Aceptar")
        };
        let wide = |s: &str, least: f32| (text::width(&p, s, text::font(14.0, SemiBold)) + 32.0).max(least);
        let yes = wide(label, if self.accept_confirm { 190.0 } else { 150.0 });
        let no = wide(tr!("Cancelar"), 110.0);
        let total = yes + if self.accept_confirm { no + 10.0 } else { 0.0 };
        let mut x = r.center().x - total / 2.0;
        if self.accept_confirm {
            let b = Rect::from_min_size(pos2(x, y), vec2(no, 38.0));
            let hit = touch_as(ui, b, "cancelar");
            p.rect_filled(b, 8.0, if hit.hovered() { t.surface_hover } else { t.surface_hi });
            text::draw(&p, b.center(), Align2::CENTER_CENTER, tr!("Cancelar"), text::font(14.0, SemiBold), t.text);
            if hit.clicked() {
                self.accept_confirm = false;
            }
            x += no + 10.0;
        }
        let b = Rect::from_min_size(pos2(x, y), vec2(yes, 38.0));
        let hit = touch_as(ui, b, "aceptar");
        let mut p = p;
        p.multiply_opacity(if self.accepting { 0.6 } else { 1.0 });
        p.rect_filled(b, 8.0, if hit.hovered() { t.accent_hover } else { t.accent });
        text::draw(&p, b.center(), Align2::CENTER_CENTER, label, text::font(14.0, SemiBold), Color32::WHITE);
        if hit.clicked() && !self.accepting {
            self.accept(cx);
        }
    }

    pub(super) fn dev_say(&mut self, text: &str, cx: &AppCtx) {
        self.input.text = text.into();
        if let Some(id) = self.input.id {
            kit::set_cursor(&cx.ctx, id, text.chars().count());
        }
        self.input.focus = true;
    }

    pub(super) fn dev_plus(&mut self, cx: &AppCtx) {
        self.input.plus.open(&cx.ctx);
    }
}

fn lines_height(ui: &Ui, lines: &[(String, f32, Color32)], width: f32) -> f32 {
    let height = |(s, size, c): &(String, f32, Color32)| {
        text::galley(ui.painter(), s, text::font(*size, Regular), *c, width - 48.0, usize::MAX).size().y
    };
    lines.iter().map(|l| height(l) + 10.0).sum()
}

fn put_lines(ui: &Ui, r: Rect, lines: Vec<(String, f32, Color32)>) -> f32 {
    lines.into_iter().fold(r.top() + 16.0, |y, (s, size, color)| {
        let at = pos2(r.center().x, y);
        kit::put_centered(ui.painter(), at, &s, text::font(size, Regular), color, r.width() - 48.0, usize::MAX, 1.0).bottom() + 10.0
    })
}

pub fn connected(cx: &AppCtx) -> bool {
    cx.clients.dm.connected() || !crate::dev::hooks().me.is_empty()
}

fn has_media() -> bool {
    lk_desktop::clipboard::has_media()
}

fn mention_list(ui: &Ui, base: egui::Pos2, width: f32, people: &[(Person, bool)], cx: &AppCtx) -> Option<Person> {
    let t = theme();
    let r = Rect::from_min_size(pos2(base.x, base.y - people.len() as f32 * 44.0 - 12.0), vec2(width, people.len() as f32 * 44.0 + 12.0));
    let mut picked = None;
    egui::Area::new(Id::unique("menciones del chat")).order(egui::Order::Foreground).fixed_pos(r.min).constrain(false).fade_in(false).show(
        ui.ctx(),
        |ui| {
            ui.allocate_rect(r, Sense::hover());
            paint::rect(ui.painter(), r, 12.0, t.surface, Stroke::new(1.0, t.border));
            for (i, (p, all)) in people.iter().enumerate() {
                let row = Rect::from_min_size(r.min + vec2(6.0, 6.0 + i as f32 * 44.0), vec2(width - 12.0, 44.0));
                let hit = touch_as(ui, row, i);
                if i == 0 || hit.hovered() {
                    ui.painter().rect_filled(row, 8.0, t.surface_hi);
                }
                let c = pos2(row.left() + 23.0, row.center().y);
                if *all {
                    Icon::new("users").size(18.0).color(t.text).paint(ui.painter(), c);
                } else {
                    Avatar::new(&p.avatar).size(30.0).paint(ui.painter(), c, cx);
                }
                let (x, w) = (row.left() + 48.0, row.width() - 56.0);
                text::elide(ui.painter(), pos2(x, c.y - 7.5), Align2::LEFT_CENTER, p.name(), text::font(13.0, SemiBold), t.text, w);
                let sub = if *all { tr!("Avisar a todo el grupo").into() } else { format!("@{}", p.username) };
                text::elide(ui.painter(), pos2(x, c.y + 8.5), Align2::LEFT_CENTER, &sub, text::font(11.0, Regular), t.text_mute, w);
                if hit.clicked() {
                    picked = Some(p.clone());
                }
            }
        },
    );
    picked
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn etiquetas_en_el_texto() {
        let who = |n: &str, u: &str| MentionTarget { name: n.into(), uid: u.into() };
        let text = "😀 @Ana María y @Ana, @nadie";
        let r = mention_ranges(text, &[who("Ana", "5"), who("Ana María", "7")]);
        let said: Vec<_> = r.iter().map(|m| (&text[m.start..m.end], m.uid.as_str())).collect();
        assert_eq!(said, [("@Ana María", "7"), ("@Ana", "5")]);
        assert!(mention_ranges("hola", &[who("", "1")]).is_empty());
    }

    #[test]
    fn lo_escrito_tras_la_arroba() {
        assert_eq!(mention_query("hola 😀 @an", 10), Some(("an".into(), 7)));
        assert_eq!(mention_query("@", 1), Some((String::new(), 0)));
        assert_eq!(mention_query("hola @ana ", 10), None);
        assert_eq!(mention_query("a@b", 3), None);
    }
}
