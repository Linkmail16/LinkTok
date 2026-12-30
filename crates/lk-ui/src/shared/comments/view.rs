use super::body::{Act, Body, ReplyBox, Translated};
use super::{CommentsPanel, Place, Thread, Translation};
use crate::app::AppCtx;
use crate::components::{Avatar, CommentInput, IconButton, List, LkButton, Spinner, Submitted, touch};
use crate::icons::Icon;
use crate::paint;
use crate::shared::video_card::search_hint;
use crate::shared::{Share, UserCard};
use crate::state::format_count;
use crate::text::{self, Bold, Regular, SemiBold};
use crate::theme::theme;
use egui::{Align2, Id, Rect, Sense, Stroke, Ui, UiBuilder, Widget, pos2, vec2};
use lk_lang::tr;
use std::collections::HashMap;
use std::time::{Duration, Instant};

const LIST: &str = "comentarios";
const INDENT: f32 = 16.0 + 36.0 + 12.0;
const CONFIRM: Duration = Duration::from_secs(4);

enum Tap {
    On(Place, Act),
    More(usize),
    Hide(usize),
}

struct Rows<'a> {
    threads: &'a [Thread],
    first: &'a str,
    creator: &'a str,
    reply_at: &'a str,
    hint: String,
    busy: bool,
    reveal: bool,
    deleting: &'a str,
    translations: &'a HashMap<String, Translation>,
    input: &'a mut CommentInput,
    card: &'a mut UserCard,
    seen: Vec<(String, bool)>,
    taps: Vec<Tap>,
}

impl Rows<'_> {
    fn body(&mut self, ui: &mut Ui, at: Place, rect: Rect, thread: bool, cx: &mut AppCtx) -> f32 {
        let t = &self.threads[at.0];
        let c = at.1.map_or(&t.c, |j| &t.replies[j]);
        let id = ui.scope_id().with(("comentario", if c.id.is_empty() { "nuevo" } else { &c.id }));
        if !c.sticker.is_empty() || !c.image.is_empty() {
            self.seen.push((c.id.clone(), !c.sticker.is_empty()));
        }
        let reply_box = (!c.id.is_empty() && self.reply_at == c.id).then(|| ReplyBox {
            input: &mut *self.input,
            hint: self.hint.clone(),
            busy: self.busy,
            reveal: self.reveal,
        });
        let reply = at.1.is_some();
        let translation =
            (!c.id.is_empty() && lk_api::comment_translatable(c, lk_lang::code())).then(|| match self.translations.get(&c.id) {
                Some(Translation { shown: true, done: None }) => Translated::Waiting,
                Some(Translation { shown: true, done: Some(done) }) => Translated::Shown(done),
                _ => Translated::Offered,
            });
        let body = Body {
            c,
            id,
            avatar: if reply { 24.0 } else { 36.0 },
            reply,
            top: if reply { 8.0 } else { 0.0 },
            thread,
            focused: !c.id.is_empty() && c.id == self.first,
            confirm: !c.id.is_empty() && c.id == self.deleting,
            creator: self.creator,
            translation,
            reply_box,
        };
        let mut child = ui.new_child(UiBuilder::new().scope_id(id).max_rect(rect));
        if let Some(act) = body.show(&mut child, self.card, cx) {
            self.taps.push(Tap::On(at, act));
        }
        child.min_rect().height()
    }

    fn row(&mut self, ui: &mut Ui, i: usize, cx: &mut AppCtx) {
        let full = ui.max_rect();
        let threads = self.threads;
        let t = &threads[i];
        let to_end = |x: f32, y: f32| Rect::from_min_max(pos2(full.left() + x, y), pos2(full.right() - 16.0, f32::INFINITY));
        let mut y = full.top() + 8.0;
        y += self.body(ui, (i, None), to_end(16.0, y), false, cx);
        let n = t.visible();
        for j in 0..n {
            let thread = if j + 1 < n { t.replies[j + 1].reply_to_cid == t.replies[j].id } else { !t.expanded && t.remaining() > 0 };
            y += self.body(ui, (i, Some(j)), to_end(INDENT, y), thread, cx);
        }
        if t.remaining() > 0 || t.expanded || t.loading {
            self.controls(ui, i, pos2(full.left() + INDENT, y + 16.0));
            y += 32.0;
        }
        ui.allocate_rect(Rect::from_min_max(full.min, pos2(full.right(), y + 8.0)), Sense::hover());
    }

    fn controls(&mut self, ui: &Ui, i: usize, at: egui::Pos2) {
        let c = theme();
        let t = &self.threads[i];
        let id = ui.scope_id().with(("respuestas", i));
        let p = ui.painter();
        let mut x = at.x;
        let link = |x: f32, label: &str, name: &str, on: bool| {
            let g = text::galley(p, label, text::font(12.0, SemiBold), egui::Color32::PLACEHOLDER, 300.0, 1);
            let r = Align2::LEFT_CENTER.anchor_size(pos2(x, at.y), g.size());
            let m = on.then(|| touch(ui, r.expand(6.0), id.with(name)));
            let color = if m.as_ref().is_some_and(|m| m.hovered()) { c.text } else { c.text_dim };
            p.galley(r.min - vec2(0.0, 0.01), g, color);
            (r.right(), color, m.is_some_and(|m| m.clicked()))
        };
        if t.loading || if t.expanded { t.more } else { t.remaining() > 0 } {
            p.rect_filled(Rect::from_min_size(pos2(x, at.y), vec2(24.0, 1.0)), 0.0, c.line);
            x += 32.0;
            if t.loading {
                Spinner::new().size(12.0).stroke(1.6).paint(p, pos2(x + 6.0, at.y));
                x += 20.0;
            }
            let n = t.remaining();
            let label = match (t.loading, t.expanded, n) {
                (true, ..) => tr!("Cargando…").into(),
                (_, true, 0) => tr!("Ver más").into(),
                (_, true, n) => tr!("Ver %n más⟦respuestas⟧", n = n),
                (_, _, n) => tr!("Ver %n respuesta(s)", n = n),
            };
            let (right, color, tapped) = link(x, &label, "más", !t.loading);
            x = right;
            if !t.loading {
                Icon::new("chevron-down").size(14.0).stroke(2.4).color(color).paint(p, pos2(x + 15.0, at.y));
                x += 22.0;
            }
            if tapped {
                self.taps.push(Tap::More(i));
            }
            x += 18.0;
        }
        if t.expanded && !t.loading {
            let (right, color, tapped) = link(x, tr!("Ocultar"), "ocultar", true);
            Icon::new("chevron-up").size(14.0).stroke(2.4).color(color).paint(p, pos2(right + 13.0, at.y));
            if tapped {
                self.taps.push(Tap::Hide(i));
            }
        }
    }
}

impl CommentsPanel {
    pub fn show(&mut self, ui: &mut Ui, cx: &mut AppCtx) -> bool {
        let t = theme();
        let full = ui.max_rect();
        let id = ui.scope_id().with("panel de comentarios");
        ui.interact(full, id, Sense::click_and_drag());
        let card = Rect::from_min_max(full.min + vec2(0.0, 12.0), full.max - vec2(12.0, 12.0));
        paint::rect(ui.painter(), card, 16.0, t.surface, Stroke::new(1.0, t.border_soft));

        let head = card.top() + 27.0;
        let title = match self.total {
            ..=0 => tr!("Comentarios").into(),
            n if n < 10_000 => tr!("%n comentario(s)", n = n),
            n => tr!("%1 comentarios", format_count(n)),
        };
        text::draw(ui.painter(), pos2(card.center().x, head), Align2::CENTER_CENTER, &title, text::font(14.0, Bold), t.text);
        let x = Rect::from_center_size(pos2(card.right() - 29.0, head), vec2(30.0, 30.0));
        let b = IconButton::new("x").size(30.0).icon_size(14.0).color(t.text).fill(t.surface_hi, t.surface_hover);
        let mut close = b.ui(&mut ui.new_child(UiBuilder::new().scope_id(id.with("cerrar")).max_rect(x))).clicked();

        self.take_picked();
        if self.menu_open() && ui.input_mut(|i| i.consume_key(egui::Modifiers::NONE, egui::Key::Escape)) {
            self.close_menus();
        }
        let tall = self.input.height();
        let foot = card.bottom() - 24.0 - tall;
        let mut top = card.top() + 54.0;
        if !self.search_word.is_empty() {
            let r = Rect::from_min_max(pos2(card.left() + 1.0, top), pos2(card.right() - 1.0, top + 40.0));
            search_hint(ui, r, id.with("busqueda"), &self.search_word, false, cx);
            top = r.bottom();
        }
        let body = Rect::from_min_max(pos2(card.left(), top), pos2(card.right(), foot));
        let mut list = ui.new_child(UiBuilder::new().scope_id(id.with("lista")).max_rect(body));
        list.set_clip_rect(body.intersect(ui.clip_rect()));
        if self.threads.is_empty() {
            self.empty(&mut list, body, id, cx);
        } else {
            self.list(&mut list, cx);
        }

        ui.painter().rect_filled(Rect::from_min_size(pos2(card.left() + 1.0, foot), vec2(card.width() - 2.0, 1.0)), 0.0, t.border_soft);
        let y = card.bottom() - 33.0;
        let me = cx.me.as_ref().map_or("", |m| &m.avatar);
        Avatar::new(me).size(36.0).paint(ui.painter(), pos2(card.left() + 32.0, y), cx);
        let r = Rect::from_min_max(pos2(card.left() + 60.0, y + 21.0 - tall), pos2(card.right() - 12.0, y + 21.0));
        let mut child = ui.new_child(UiBuilder::new().scope_id(id.with("escribir")).max_rect(r));
        let busy = self.posting && self.sent.is_none();
        match self.input.show(&mut child, cx, tr!("Añadir comentario…"), false, busy) {
            Some(Submitted::Text(text, mentions)) => self.publish(&text, &mentions, None, cx),
            Some(Submitted::Cancelled) => close = true,
            Some(Submitted::AskPhoto) => self.ask_photo(false, cx),
            Some(Submitted::Pasted) => self.paste(false, cx),
            Some(Submitted::AskSticker(at)) => self.ask_sticker(at, false, cx),
            None => {}
        }
        if (self.input.wants_candidates || self.reply_input.wants_candidates) && !std::mem::replace(&mut self.candidates_asked, true) {
            cx.clients.api.fetch_mention_candidates();
        }
        if let Some(choice) = self.stickers.show(ui.ctx(), self.stickers_at.0, cx) {
            self.sticker_chosen(choice, cx);
        }
        self.card.show(ui.ctx(), cx);
        self.share.show(ui.ctx(), cx);
        close
    }

    fn list(&mut self, ui: &mut Ui, cx: &mut AppCtx) {
        if std::mem::take(&mut self.to_top) {
            List::go_to(ui, LIST, 0);
        }
        if let Some((_, at)) = &self.deleting {
            match CONFIRM.checked_sub(at.elapsed()) {
                Some(left) => ui.ctx().request_repaint_after(left + Duration::from_millis(10)),
                None => self.deleting = None,
            }
        }
        let loading = self.loading;
        let mut rows = Rows {
            threads: &self.threads,
            first: &self.first,
            creator: &self.creator,
            reply_at: self.reply.as_ref().map_or("", |r| r.at()),
            hint: self.reply.as_ref().map_or(String::new(), |r| tr!("Responder a %1", r.name)),
            busy: self.posting && self.sent.is_some(),
            reveal: self.reveal,
            deleting: self.deleting.as_ref().map_or("", |d| &d.0),
            translations: &self.translations,
            input: &mut self.reply_input,
            card: &mut self.card,
            seen: Vec::new(),
            taps: Vec::new(),
        };
        let count = rows.threads.len();
        let list = List::new(LIST, count).of(self.turn).estimate(96.0).margin(0.0, 8.0).footer(if loading { 56.0 } else { 0.0 });
        let out = list.show(ui, |ui, i| rows.row(ui, i, cx));
        let (seen, taps) = (rows.seen, rows.taps);
        self.reveal = false;
        if loading {
            let r = ui.max_rect();
            if out.last + 1 == count {
                Spinner::new().size(22.0).paint(ui.painter(), pos2(r.center().x, r.bottom() - 28.0));
            }
        }
        if self.track {
            for (cid, sticker) in seen {
                if !cid.is_empty() && self.media_seen.insert(cid.clone()) {
                    cx.clients.api.comments_media_seen(&self.video_id, &cid, if sticker { "sticker" } else { "picture" });
                }
            }
            if !self.scrolled && ui.rect_contains_pointer(ui.max_rect()) && ui.input(|i| i.smooth_scroll_delta().y != 0.0) {
                self.scrolled = true;
                cx.clients.api.comments_scrolled(&self.video_id);
            }
        }
        if let Some(at) = &mut self.stuck {
            if at.is_nan() {
                *at = out.offset;
            } else if (*at - out.offset).abs() > 1.0 {
                self.stuck = None;
            }
        }
        if out.near_end && self.more && !loading && self.stuck.is_none() {
            self.load(self.next, cx);
        }
        for tap in taps {
            self.tapped(tap, cx);
        }
    }

    fn tapped(&mut self, tap: Tap, cx: &mut AppCtx) {
        cx.ctx.request_repaint();
        let (at, act) = match tap {
            Tap::More(i) => return self.more_replies(i, cx),
            Tap::Hide(i) => {
                if let Some(t) = self.threads.get_mut(i) {
                    t.expanded = false;
                }
                return;
            }
            Tap::On(at, act) => (at, act),
        };
        let Some(cid) = self.get(at).map(|c| c.id.clone()) else { return };
        match act {
            Act::Like => self.like(at, cx),
            Act::Reply => self.start_reply(at),
            Act::Translate => self.translate(at, cx),
            Act::Share => {
                let link = format!("https://www.tiktok.com/@_/video/{}", self.video_id);
                self.share.open(tr!("Enviar comentario"), &link, Share::Comment { video_id: self.video_id.clone(), comment_id: cid }, cx);
            }
            Act::Delete if self.deleting.as_ref().is_some_and(|d| d.0 == cid) => {
                self.deleting = None;
                self.delete(at, cx);
            }
            Act::Delete => self.deleting = Some((cid, Instant::now())),
            Act::Post(Submitted::Cancelled) => self.stop_reply(),
            Act::Post(Submitted::AskPhoto) => self.ask_photo(true, cx),
            Act::Post(Submitted::Pasted) => self.paste(true, cx),
            Act::Post(Submitted::AskSticker(at)) => self.ask_sticker(at, true, cx),
            Act::Post(Submitted::Text(text, mentions)) => {
                let reply = self.reply.clone();
                self.publish(&text, &mentions, reply, cx);
            }
        }
    }

    fn empty(&mut self, ui: &mut Ui, body: Rect, id: Id, cx: &AppCtx) {
        let t = theme();
        let p = ui.painter().clone();
        let c = body.center();
        if self.loading {
            return Spinner::new().paint(&p, c);
        }
        let failed = !self.error.is_empty();
        let (title, sub) = if failed {
            (tr!("No se pudieron cargar los comentarios"), self.error.as_str())
        } else {
            (tr!("Aún no hay comentarios"), tr!("Sé el primero en comentar."))
        };
        let title = text::galley(&p, title, text::font(14.0, SemiBold), t.text, body.width() - 48.0, 1);
        let job = text::Text::new(sub).size(12.0).weight(Regular).color(t.text_mute).lines(3).align(egui::Align::Center);
        let sub = job.layout(&p, body.width() - 48.0);
        let total = 56.0 + 12.0 + title.size().y + 12.0 + sub.size().y + if failed { 56.0 } else { 0.0 };
        let mut y = c.y - total / 2.0;
        p.circle_filled(pos2(c.x, y + 28.0), 28.0, t.surface_hi);
        let (icon, color) = if failed { ("alert", t.accent) } else { ("message", t.text_mute) };
        Icon::new(icon).size(26.0).color(color).paint(&p, pos2(c.x, y + 28.0));
        y = text::put(&p, pos2(c.x, y + 68.0), Align2::CENTER_TOP, title).bottom() + 12.0;
        let h = sub.size().y;
        p.galley(pos2(c.x, y), sub, t.text_mute);
        if failed {
            let label = tr!("Reintentar");
            let w = (text::width(&p, label, text::font(14.0, SemiBold)) + 65.0).max(140.0);
            let r = Rect::from_center_size(pos2(c.x, y + h + 34.0), vec2(w, 44.0));
            let mut child = ui.new_child(UiBuilder::new().scope_id(id.with("reintentar")).max_rect(r));
            if LkButton::new(label).icon("refresh").secondary().width(w).ui(&mut child).clicked() {
                self.load(0, cx);
            }
        }
    }
}
