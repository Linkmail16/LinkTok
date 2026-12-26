use super::{Stories, ago};
use crate::anim::{self, Ease};
use crate::app::{AppCtx, Go};
use crate::components::{Avatar, IconButton, Spinner, field, touch, type_in};
use crate::icons::Icon;
use crate::images::Img;
use crate::mirror;
use crate::paint;
use crate::shared::{fade, keep};
use crate::text::{self, Bold, Regular, SemiBold, Text};
use crate::theme::{argb, rgb, theme};
use egui::{Align2, Color32, Id, Key, Modifiers, Painter, Rect, Sense, Ui, UiBuilder, Vec2, Widget, pos2, vec2};
use lk_lang::tr;
use lk_model::User;

const WHITE: Color32 = Color32::WHITE;

fn name_of(u: &User) -> &str {
    if u.nickname.is_empty() { &u.username } else { &u.nickname }
}

fn button(ui: &mut Ui, id: Id, rect: Rect, b: IconButton<'_>) -> bool {
    b.ui(&mut ui.new_child(UiBuilder::new().scope_id(id).max_rect(rect))).clicked()
}

fn fit(p: &Painter, rect: Rect, radius: f32, tex: egui::TextureId, size: Vec2) {
    let k = (rect.width() / size.x).min(rect.height() / size.y);
    let r = Rect::from_center_size(rect.center(), size * k);
    let gap = (rect.width() - r.width()).max(rect.height() - r.height()) / 2.0;
    paint::image(p, r, (radius - gap).max(0.0), tex, size, WHITE);
}

impl Stories {
    pub(super) fn draw(&mut self, ui: &mut Ui, cx: &mut AppCtx) {
        let full = ui.max_rect();
        let id = Id::unique("historias");
        let p = ui.painter().clone();
        p.rect_filled(full, 0.0, argb(0xf2000000));
        let back = ui.interact(full, id.with("fondo"), Sense::click_and_drag());

        let h = full.height() - 20.0;
        let card = Rect::from_center_size(full.center(), vec2((full.width() - 150.0).min(h * 0.5625), h)).round();
        for d in [-2, -1, 1, 2] {
            if self.side(ui, full, card, d, id, cx) {
                return self.go_person(d, cx);
            }
        }
        ui.interact(card, id.with("tarjeta"), Sense::click_and_drag());
        self.media(ui, card, cx);

        let zone = Rect::from_min_max(card.min + vec2(0.0, 80.0), card.max - vec2(0.0, 90.0));
        let r = touch(ui, zone, id.with("tocar"));
        if let Some(at) = r.interact_pointer_pos().filter(|_| r.clicked()) {
            let k = (at.x - zone.left()) / zone.width();
            let k = if mirror::on() { 1.0 - k } else { k };
            if self.writing {
                ui.memory_mut(|m| m.surrender_focus(id.with("mensaje")));
            } else if k < 0.35 {
                self.prev(cx);
            } else if k > 0.65 {
                self.next(cx);
            } else {
                self.paused = !self.paused;
            }
        }
        if self.paused {
            Icon::new("play").size(54.0).filled(true).color(argb(0xe6ffffff)).paint(&p, card.center());
        }
        self.header(ui, card, id, cx);
        self.footer(ui, card, id, cx);

        for (d, icon) in [(-1.0, "chevron-left"), (1.0, "chevron-right")] {
            if d < 0.0 && self.person == 0 && self.at == 0 {
                continue;
            }
            let side = if mirror::on() { -d } else { d };
            let c = pos2(full.center().x + side * (card.width() / 2.0 + 34.0), full.center().y);
            let name = if side < 0.0 { "chevron-left" } else { "chevron-right" };
            let b = IconButton::new(name).size(36.0).icon_size(20.0).color(WHITE).fill(argb(0x40ffffff), argb(0x66ffffff));
            if button(ui, id.with(icon), Rect::from_center_size(c, vec2(36.0, 36.0)), b) {
                if d < 0.0 { self.prev(cx) } else { self.next(cx) }
            }
        }
        let b = IconButton::new("x").size(42.0).icon_size(20.0).color(WHITE).fill(argb(0x33ffffff), argb(0x59ffffff));
        let x = Rect::from_min_size(pos2(full.right() - 60.0, full.top() + 18.0), vec2(42.0, 42.0));
        if button(ui, id.with("cerrar"), x, b) || back.clicked() {
            self.close(cx);
        }
    }

    fn side(&self, ui: &Ui, full: Rect, card: Rect, d: isize, id: Id, cx: &AppCtx) -> bool {
        let Some(u) = self.beside(d) else { return false };
        let list = self.items.get(&u.uid);
        if list.is_some_and(|l| l.is_empty()) {
            return false;
        }
        let k = (full.height() / 900.0).clamp(0.7, 1.0);
        let size = vec2(200.0 * k, 355.0 * k);
        let edge = card.width() / 2.0 + 82.0 + (d.unsigned_abs() as f32 - 1.0) * (size.x + 64.0);
        if edge + size.x >= full.width() / 2.0 + size.x * 0.4 {
            return false;
        }
        let x = if (d > 0) != mirror::on() { full.center().x + edge } else { full.center().x - edge - size.x };
        let r = Rect::from_min_size(pos2(x, full.center().y - size.y / 2.0), size).round();
        let p = ui.painter();
        p.rect_filled(r, 14.0, theme().surface_hi);
        let last = list.and_then(|l| l.last());
        if let Some(s) = last {
            cx.images.paint(p, &s.video.cover, r, 14.0);
        }
        p.rect_filled(r, 14.0, argb(0x8c000000));
        let c = r.center();
        let name = text::galley(p, name_of(u), text::font(16.0, Bold), WHITE, size.x - 16.0, 1);
        let when = last.map(|s| text::galley(p, &ago(s.time), text::font(13.0, SemiBold), argb(0xd9ffffff), size.x - 16.0, 1));
        let total = 74.0 + name.size().y + when.as_ref().map_or(0.0, |g| g.size().y + 4.0);
        let y = c.y - total / 2.0;
        Avatar::new(&u.avatar).size(58.0).story(&u.uid).ring(2.0, 2.5).paint(p, pos2(c.x, y + 29.0), cx);
        let y = text::put(p, pos2(c.x, y + 74.0), Align2::CENTER_TOP, name).bottom();
        if let Some(g) = when {
            text::put(p, pos2(c.x, y + 4.0), Align2::CENTER_TOP, g);
        }
        touch(ui, r, id.with(("lado", d))).clicked()
    }

    fn media(&self, ui: &Ui, card: Rect, cx: &AppCtx) {
        let p = ui.painter();
        paint::gradient(p, card, 16.0, rgb(0x2a2a2c), rgb(0x101012), false);
        let photo = self.is_photo();
        let frame = self.player.as_ref().filter(|_| !photo).and_then(|pl| pl.frame(ui.ctx()));
        match (frame, self.story()) {
            (Some(f), _) => fit(p, card, 16.0, f.texture, f.size),
            (None, Some(s)) => {
                let url = if photo { s.video.images.first().map_or("", |u| u) } else { &s.video.cover };
                if let Img::Ready(r) = cx.images.cover(url, card.size()) {
                    fit(p, card, 16.0, r.texture.id(), r.texture.size_vec2());
                }
            }
            _ => {}
        }
        let clear = Color32::TRANSPARENT;
        fade(p, Rect::from_min_size(card.min, vec2(card.width(), 120.0)), 16.0, 0.0, &[(0.0, argb(0x80000000)), (1.0, clear)]);
        fade(
            p,
            Rect::from_min_max(pos2(card.left(), card.bottom() - 160.0), card.max),
            0.0,
            16.0,
            &[(0.0, clear), (1.0, argb(0x99000000))],
        );
        if self.broken() {
            let why =
                Text::new(tr!("No se pudo reproducir este video")).size(14.0).weight(SemiBold).color(WHITE).align(egui::Align::Center);
            p.galley(card.center(), why.layout(p, card.width() - 48.0), WHITE);
        } else if self.story().is_none() || !photo && frame.is_none() && !self.paused {
            Spinner::new().size(38.0).color(WHITE).paint(p, card.center());
        }
    }

    fn header(&mut self, ui: &mut Ui, card: Rect, id: Id, cx: &mut AppCtx) {
        let p = ui.painter().clone();
        let n = self.list().len();
        let w = (card.width() - 32.0 - n.saturating_sub(1) as f32 * 2.0) / n.max(1) as f32;
        for i in 0..n {
            let r = Rect::from_min_size(card.min + vec2(16.0 + i as f32 * (w + 2.0), 16.0), vec2(w, 4.0));
            p.rect_filled(keep(card, r), 2.0, argb(0x73ffffff));
            let k = if i < self.at {
                1.0
            } else if i == self.at {
                self.progress()
            } else {
                0.0
            };
            if k > 0.0 {
                p.rect_filled(keep(card, r.with_max_x(r.left() + w * k)), 2.0, WHITE);
            }
        }
        let u = self.who().clone();
        let y = card.top() + 51.0;
        Avatar::new(&u.avatar).size(34.0).paint(&p, pos2(card.left() + 33.0, y), cx);
        let when = self
            .story()
            .map(|s| text::galley(&p, &format!("· {}", ago(s.time)), text::font(15.0, SemiBold), argb(0xb3ffffff), f32::INFINITY, 1));
        let most = card.width() - when.as_ref().map_or(0.0, |g| 120.0 + g.size().x).max(210.0);
        let name = text::elide(&p, pos2(card.left() + 60.0, y), Align2::LEFT_CENTER, name_of(&u), text::font(16.0, Bold), WHITE, most);
        let r = touch(ui, name, id.with("nombre"));
        if r.hovered() {
            p.hline(name.x_range(), name.bottom() - 2.0, egui::Stroke::new(1.0, WHITE));
        }
        if r.clicked() {
            cx.go(Go::user(&u));
        }
        if let Some(g) = when {
            text::put(&p, pos2(name.right() + 10.0, y), Align2::LEFT_CENTER, g);
        }
        let icon = if cx.state.muted || cx.state.volume == 0.0 { "volume-x" } else { "volume-2" };
        let b = IconButton::new(icon).size(38.0).icon_size(21.0).color(WHITE).fill(Color32::TRANSPARENT, argb(0x33ffffff));
        if button(ui, id.with("volumen"), Rect::from_min_size(pos2(card.right() - 50.0, card.top() + 32.0), vec2(38.0, 38.0)), b) {
            cx.state.toggle_mute();
        }
    }

    fn footer(&mut self, ui: &mut Ui, card: Rect, id: Id, cx: &mut AppCtx) {
        let t = theme();
        let p = ui.painter().clone();
        let row = Rect::from_min_max(pos2(card.left() + 16.0, card.bottom() - 62.0), card.max - vec2(16.0, 16.0));
        if let Some(s) = self.story().filter(|s| !s.desc.is_empty()) {
            let g = Text::new(s.desc.as_str()).size(14.0).weight(SemiBold).color(WHITE).lines(3).layout(&p, card.width() - 36.0);
            text::put(&p, pos2(card.left() + 18.0, row.top() - 10.0), Align2::LEFT_BOTTOM, g);
        }
        let look = |icon, filled, color| {
            IconButton::new(icon).size(40.0).icon_size(25.0).filled(filled).color(color).fill(Color32::TRANSPARENT, argb(0x26ffffff))
        };
        let slot = |x: f32| Rect::from_center_size(pos2(x, row.center().y), vec2(40.0, 40.0));
        let mine = cx.me.as_ref().is_some_and(|m| m.uid == self.who().uid);
        self.writing = false;
        if mine {
            if button(ui, id.with("compartir"), slot(row.left() + 20.0), look("share", false, WHITE)) {
                self.open_share(cx);
            }
            return;
        }
        if button(ui, id.with("compartir"), slot(row.right() - 20.0), look("share", false, WHITE)) {
            self.open_share(cx);
        }
        if button(ui, id.with("corazon"), slot(row.right() - 66.0), look("heart", self.liked, if self.liked { t.like } else { WHITE })) {
            self.toggle_like(cx);
        }

        let bx = Rect::from_min_max(row.min, pos2(row.right() - 92.0, row.bottom()));
        p.rect_filled(bx, 23.0, argb(0x52ffffff));
        let empty = self.text.is_empty();
        let right = if empty { 10.0 + 3.0 * 38.0 + 2.0 * 2.0 } else { 40.0 };
        let inner = Rect::from_min_max(pos2(bx.left() + 16.0, bx.center().y - 10.0), pos2(bx.right() - right - 8.0, bx.center().y + 10.0));
        if touch(ui, bx, id.with("caja")).on_hover_cursor(egui::CursorIcon::Text).clicked() {
            ui.memory_mut(|m| m.request_focus(id.with("mensaje")));
        }
        let focused = ui.memory(|m| m.has_focus(id.with("mensaje")));
        let hit = |k| focused && ui.input_mut(|i| i.consume_key(Modifiers::NONE, k));
        let (enter, escape) = (hit(Key::Enter), crate::components::escaped(ui, id.with("mensaje")));
        if empty {
            text::elide(
                &p,
                pos2(inner.left(), inner.center().y),
                Align2::LEFT_CENTER,
                tr!("Mensaje…"),
                text::font(15.0, Regular),
                argb(0xb3ffffff),
                inner.width(),
            );
        }
        let edit = field(&mut self.text, id.with("mensaje"), "", 15.0).text_color(WHITE).char_limit(500);
        let r = type_in(ui, inner, edit);
        self.writing = r.has_focus();
        let mut send = None;
        if escape {
            self.text.clear();
        }
        if empty {
            for (i, e) in ["😍", "😂", "😳"].into_iter().enumerate() {
                let cell = Rect::from_center_size(pos2(bx.right() - 10.0 - 19.0 - (2 - i) as f32 * 40.0, bx.center().y), vec2(38.0, 32.0));
                let r = touch(ui, cell, id.with(("rapido", i)));
                let k = anim::value(ui.ctx(), r.id.with("k"), if r.hovered() { 1.2 } else { 1.0 }, 100, Ease::Linear);
                text::draw(&p, cell.center(), Align2::CENTER_CENTER, e, text::font((24.0 * k).round(), Regular), WHITE);
                if r.clicked() {
                    send = Some(e.to_owned());
                }
            }
        } else {
            let b = IconButton::new("arrow-up").size(34.0).icon_size(18.0).color(WHITE).fill(t.accent, t.accent_hover);
            let at = Rect::from_center_size(pos2(bx.right() - 23.0, bx.center().y), vec2(34.0, 34.0));
            if button(ui, id.with("enviar"), at, b) || enter {
                send = Some(self.text.clone());
            }
        }
        if escape || send.is_some() {
            ui.memory_mut(|m| m.surrender_focus(id.with("mensaje")));
        }
        if let Some(text) = send {
            self.reply(&text, cx);
        }
    }
}
