use super::kit::{Canvas, first_line, put_centered};
use super::list::{STREAK_BIG, dots, streak};
use super::model::or;
use super::row::{self, Act, Neighbors, View};
use super::{Messages, when};
use crate::anim::{self, Ease};
use crate::app::{AppCtx, Go};
use crate::components::{Avatar, IconButton, Spinner, at, touch_as};
use crate::icons::Icon;
use crate::paint;
use crate::text::{self, Bold, Regular, SemiBold};
use crate::theme::{alpha, theme};
use egui::{Align2, Color32, Id, Rect, Sense, Stroke, Ui, pos2, vec2};
use lk_lang::tr;
use std::time::Duration;

#[derive(Default)]
pub struct Scroll {
    anchor: Option<(u64, f32)>,
    goto: Option<u64>,
    pub nudge: f32,
}

impl Scroll {
    pub fn go_to(&mut self, n: u64) {
        self.goto = Some(n);
    }

    pub fn rest(&mut self) {
        (self.anchor, self.goto) = (None, None);
    }

    pub fn gone(&mut self, n: u64, near: Option<u64>) {
        if let Some((k, d)) = self.anchor.filter(|a| a.0 == n) {
            self.anchor = near.filter(|n| *n != k).map(|n| (n, d));
        }
    }

    pub fn at_bottom(&self) -> bool {
        self.anchor.is_none()
    }

    #[cfg(test)]
    pub fn anchor(&self) -> Option<(u64, f32)> {
        self.anchor
    }
}

const GAP: f32 = 4.0;
const EDGE: f32 = 12.0;
const TYPING: f32 = 50.0;

impl Messages {
    pub(super) fn chat_ui(&mut self, ui: &mut Ui, full: Rect, narrow: bool, cx: &mut AppCtx) {
        if self.conv_id.is_empty() {
            return nothing(ui, full);
        }
        if !self.engaged {
            let writing = self.input.id.is_some_and(|id| ui.memory(|m| m.has_focus(id)));
            self.engaged = ui.input(|i| {
                let over = i.pointer.latest_pos().is_some_and(|p| full.contains(p));
                over && (i.pointer.any_pressed() || i.smooth_scroll_delta().y != 0.0)
                    || writing && i.events.iter().any(|e| matches!(e, egui::Event::Text(_) | egui::Event::Key { pressed: true, .. }))
            });
        }
        let head = Rect::from_min_size(full.min, vec2(full.width(), 72.0));
        let composer_h = self.composer_height(ui, full.width());
        let composer = Rect::from_min_max(pos2(full.left(), full.bottom() - composer_h), full.max);
        let area = Rect::from_min_max(head.left_bottom(), composer.right_top());

        if let Some(file) = &self.conv.background {
            cx.images.paint(&ui.painter().with_clip_rect(area), &file.to_string_lossy(), area, 0.0);
            ui.painter().rect_filled(area, 0.0, alpha(theme().bg, 0.55));
        }
        self.header_ui(ui, head, narrow, cx);
        let pin_h = if self.pins.is_empty() { 0.0 } else { 42.0 };
        let list = Rect::from_min_max(pos2(area.left(), area.top() + pin_h), area.max);
        let mut acts = Vec::new();
        self.thread_ui(ui, list, cx, &mut acts);
        if pin_h > 0.0 {
            self.pin_ui(ui, Rect::from_min_size(area.min, vec2(area.width(), pin_h)), &mut acts);
        }
        for a in acts {
            self.do_act(a, cx);
        }
        at(ui, composer, |ui| self.composer_ui(ui, composer, cx));
        self.drop_ui(ui, full, cx);
    }

    fn header_ui(&mut self, ui: &mut Ui, r: Rect, narrow: bool, cx: &mut AppCtx) {
        let t = theme();
        let c = self.conv.clone();
        let mut x = r.left() + 24.0;
        let cy = r.center().y;
        if narrow {
            let b = Rect::from_center_size(pos2(r.left() + 30.0, cy), vec2(36.0, 36.0));
            if at(ui, b, |ui| ui.add(IconButton::new("arrow-left").size(36.0).icon_size(18.0).color(t.text).plain())).clicked() {
                self.close(cx);
                return;
            }
            x = b.right() + 8.0;
        }
        let buttons = if c.request { 56.0 } else { 96.0 };
        let p = ui.painter().clone();
        Avatar::new(&c.avatar).size(44.0).paint(&p, pos2(x + 22.0, cy), cx);
        let tx = x + 56.0;
        let sub = if c.is_group {
            tr!("%n miembro(s)", n = c.members)
        } else {
            let mut s = if c.username.is_empty() { String::new() } else { format!("@{}", c.username) };
            if c.peer_seen > 0 && !c.request {
                s = format!("{s} · {}", when::seen(c.peer_seen, when::now_ms()));
                ui.ctx().request_repaint_after(Duration::from_secs(60));
            }
            s
        };
        let up = if sub.is_empty() { 0.0 } else { 9.0 };
        let room = (r.right() - buttons - tx - if c.streak > 0 { 70.0 } else { 0.0 }).max(40.0);
        let name = text::elide(&p, pos2(tx, cy - up), Align2::LEFT_CENTER, &c.name, text::font(16.0, Bold), t.text, room);
        let mut right = name.right();
        if up > 0.0 {
            let s = text::elide(
                &p,
                pos2(tx, cy + 11.4),
                Align2::LEFT_CENTER,
                &sub,
                text::font(12.0, Regular),
                t.text_mute,
                r.right() - buttons - tx,
            );
            right = right.max(s.right());
        }
        if c.is_group || !c.username.is_empty() {
            let zone = Rect::from_min_max(pos2(x, cy - 22.0), pos2(right, cy + 22.0));
            if touch_as(ui, zone, "quién").clicked() {
                if !c.is_group {
                    cx.go(Go::profile(&c.username, &c.name, &c.avatar));
                } else if self.panel.is_open() {
                    self.panel.hide();
                } else {
                    self.panel.show(&c, &self.members, "", cx);
                }
            }
        }
        streak(ui, pos2(name.right() + 8.0, name.center().y), &c, STREAK_BIG);

        let b = Rect::from_center_size(pos2(r.right() - 34.0, cy), vec2(36.0, 36.0));
        let main = self.panel.is_open() && self.panel.on_main();
        if !c.request {
            let button = IconButton::new("dots")
                .size(36.0)
                .icon_size(19.0)
                .color(t.text_dim)
                .fill(if main { t.tint } else { Color32::TRANSPARENT }, t.tint);
            if at(ui, b, |ui| ui.add(button)).clicked() {
                if main { self.panel.hide() } else { self.panel.show(&c, &self.members, "", cx) }
            }
        }
        let b = if c.request { b } else { b.translate(vec2(-40.0, 0.0)) };
        let search = ui
            .push_id("buscar en el chat", |ui| at(ui, b, |ui| ui.add(IconButton::new("search").size(36.0).icon_size(17.0).plain())))
            .inner;
        if search.clicked() {
            self.panel.show(&c, &self.members, "search", cx);
        }
        p.hline(r.x_range(), r.bottom() - 0.5, Stroke::new(1.0, t.border_soft));
    }

    fn pin_ui(&self, ui: &Ui, r: Rect, acts: &mut Vec<Act>) {
        let t = theme();
        let Some(pin) = self.pins.first() else { return };
        let hit = touch_as(ui, r, "fijado");
        let p = ui.painter();
        p.rect_filled(r, 0.0, if hit.hovered() { t.surface_hover } else { t.surface });
        let cy = r.center().y;
        Icon::new("pin").size(15.0).color(t.accent).paint(p, pos2(r.left() + 29.5, cy));
        let mut right = r.right() - 22.0;
        if self.pins.len() > 1 {
            right = text::draw(
                p,
                pos2(right, cy),
                Align2::RIGHT_CENTER,
                &format!("+{}", self.pins.len() - 1),
                text::font(12.0, Regular),
                t.text_mute,
            )
            .left();
        }
        let said = first_line(&pin.preview);
        let said = if pin.mine {
            tr!("Tú: %1", said)
        } else if pin.sender_name.is_empty() {
            said.into_owned()
        } else {
            format!("{}: {said}", pin.sender_name)
        };
        let x = r.left() + 49.0;
        text::elide(p, pos2(x, cy), Align2::LEFT_CENTER, &said, text::font(13.0, Regular), t.text, right - 10.0 - x);
        p.hline(r.x_range(), r.bottom() - 0.5, Stroke::new(1.0, t.border_soft));
        if hit.clicked() {
            acts.push(Act::Jump(pin.id.clone()));
        }
    }

    fn thread_ui(&mut self, ui: &mut Ui, full: Rect, cx: &mut AppCtx, acts: &mut Vec<Act>) {
        let ctx = ui.ctx().clone();
        let view = full.shrink2(vec2(20.0, 0.0));
        let n = self.thread.len();
        if n == 0 {
            if self.loading {
                Spinner::new().size(22.0).paint(ui.painter(), pos2(full.center().x, full.bottom() - EDGE - 24.0));
            } else if !self.error.is_empty() {
                let s = format!("{}\n{}", tr!("No se pudo cargar el chat"), self.error);
                put_centered(
                    ui.painter(),
                    full.center() - vec2(0.0, 17.0),
                    &s,
                    text::font(13.0, Regular),
                    theme().text_mute,
                    full.width() - 40.0,
                    6,
                    1.0,
                );
            }
            return;
        }
        let mut child = ui.new_child(egui::UiBuilder::new().id_salt("mensajes").max_rect(view));
        child.set_clip_rect(full.intersect(ui.clip_rect()));
        let ui = &mut child;
        let mut wheel = std::mem::take(&mut self.scroll.nudge);
        if ui.rect_contains_pointer(full) {
            wheel += ui.input(|i| i.smooth_scroll_delta().y);
        }
        if wheel != 0.0 {
            self.stalled = false;
        }
        if let Some((_, since)) = &self.flash {
            let left = 1.4 - (ctx.time() - since);
            if left <= 0.0 { self.flash = None } else { ctx.request_repaint_after(Duration::from_secs_f64(left)) }
        }
        let flash = self.flash.as_ref().map_or("", |f| f.0.as_str());
        let picker = if self.picker.is_open() { self.picker_for.as_str() } else { "" };
        let v = View {
            conv: &self.conv,
            background: self.conv.background.is_some(),
            width: view.width(),
            sound: self.listener.state(),
            moving: self.active,
            peer_read: self.peer_read,
            previews: &self.previews,
            seen: &self.seen,
            last_streak: if self.streak.pending(&self.conv_id) { self.thread.last_streak() } else { "" },
            flash,
            picker,
        };
        let (rows, peeks) = (&self.thread.rows, &mut self.peeks);
        let near = |i: usize| Neighbors { older: rows.get(i + 1), newer: i.checked_sub(1).and_then(|i| rows.get(i)) };
        let id_of = |ui: &Ui, i: usize| ui.scope_id().with(rows[i].n);
        let mut height = |ui: &mut Ui, i: usize| {
            let id = id_of(ui, i);
            Canvas::new(ui, id).dry(|c| row::show(c, view.min, i, &rows[i], &near(i), &v, cx, peeks, &mut Vec::new()))
        };

        let floor = view.bottom() - EDGE - if self.typing { TYPING } else { 0.0 };
        let ceiling = view.top() + EDGE + if self.loading { 48.0 } else { 0.0 };
        let (mut i, mut bottom) = (0, floor);
        if let Some(k) = self.scroll.goto.take().and_then(|k| rows.iter().position(|r| r.n == k)) {
            (i, bottom) = (k, view.center().y + height(ui, k) / 2.0);
        } else if let Some((k, d)) = self.scroll.anchor
            && let Some(k) = rows.iter().position(|r| r.n == k)
        {
            (i, bottom) = (k, view.bottom() + d);
        }
        bottom += wheel;
        let mut placed: Vec<(usize, f32, f32)> = Vec::new();
        let mut reached = false;
        for _ in 0..3 {
            while i > 0 && bottom + GAP < view.bottom() {
                i -= 1;
                bottom += GAP + height(ui, i);
            }
            if i == 0 && bottom < floor {
                bottom = floor;
            }
            placed.clear();
            let (mut k, mut b) = (i, bottom);
            while k < n && b > view.top() - 400.0 {
                let h = height(ui, k);
                let top = b - h;
                if top >= view.bottom() && k + 1 < n {
                    (i, bottom) = (k + 1, top - GAP);
                } else {
                    placed.push((k, top, h));
                }
                (k, b) = (k + 1, top - GAP);
            }
            reached = k == n;
            let over = b + GAP - ceiling;
            if reached && over > 0.5 && !(i == 0 && bottom <= floor + 0.5) {
                bottom -= over;
                continue;
            }
            break;
        }
        self.scroll.anchor = if i == 0 && bottom <= floor + 0.5 { None } else { Some((rows[i].n, bottom - view.bottom())) };

        let mut last_top = view.bottom();
        for (k, top, h) in placed {
            last_top = top;
            if top >= view.bottom() || top + h <= view.top() {
                continue;
            }
            let id = id_of(ui, k);
            let min = pos2(view.left(), (top * ui.pixels_per_point()).round() / ui.pixels_per_point());
            row::show(&mut Canvas::new(ui, id), min, k, &rows[k], &near(k), &v, cx, peeks, acts);
        }
        if self.loading {
            let y = if reached { last_top - 24.0 } else { view.top() - 100.0 };
            if y > view.top() - 20.0 {
                Spinner::new().size(22.0).paint(ui.painter(), pos2(view.center().x, y));
            }
        }
        if self.typing || anim::toggle(&ctx, ui.scope_id().with("escribe"), self.typing, 160, Ease::Linear) > 0.0 {
            let end = if i == 0 { bottom + TYPING } else { f32::INFINITY };
            self.typing_ui(ui, view.left(), end, cx);
        }
        if reached && last_top > view.top() - 400.0 && !self.stalled {
            self.load_more(cx);
        }
    }

    fn typing_ui(&self, ui: &Ui, left: f32, bottom: f32, cx: &AppCtx) {
        let t = theme();
        let show = anim::toggle(ui.ctx(), ui.scope_id().with("escribe"), self.typing, 160, Ease::Linear);
        if bottom - TYPING > ui.clip_rect().bottom() || show <= 0.0 {
            return;
        }
        let mut p = ui.painter().clone();
        p.multiply_opacity(show);
        let base = bottom - 4.0;
        let people = if self.conv.is_group { &self.typing_people[..self.typing_people.len().min(3)] } else { &[] };
        let mut width = 32.0;
        if people.is_empty() {
            Avatar::new(&self.conv.avatar).size(32.0).paint(&p, pos2(left + 16.0, base - 16.0), cx);
        } else {
            width += (people.len() - 1) as f32 * 14.0;
            for (i, u) in people.iter().enumerate().rev() {
                Avatar::new(&u.avatar).size(32.0).border(2.0, t.bg).paint(&p, pos2(left + 16.0 + i as f32 * 14.0, base - 16.0), cx);
            }
        }
        let b = Rect::from_min_max(pos2(left + width + 8.0, base - 38.0), pos2(left + width + 70.0, base));
        p.rect_filled(b, 19.0, t.surface_hi);
        dots(&p, b.center() + vec2(0.0, 2.0), 7.0, t.text_dim);
        if self.conv.is_group && !self.typing_people.is_empty() {
            let names: Vec<String> = self.typing_people.iter().map(|u| u.name.clone()).collect();
            text::draw(
                &p,
                pos2(b.right() + 8.0, b.center().y),
                Align2::LEFT_CENTER,
                &when::typing(&names),
                text::font(12.0, Regular),
                t.text_mute,
            );
        }
    }

    fn drop_ui(&mut self, ui: &Ui, full: Rect, cx: &mut AppCtx) {
        if self.closed() {
            return;
        }
        let (over, files) =
            ui.input(|i| (!i.raw.hovered_files.is_empty(), i.raw.dropped_files.iter().map(|f| f.path().to_owned()).collect::<Vec<_>>()));
        if !files.is_empty() && self.add_files(&files, cx) == 0 {
            cx.toast(tr!("Solo se pueden adjuntar fotos y videos"), "alert");
        }
        if over {
            let t = theme();
            let p = ui.ctx().layer_painter(egui::LayerId::new(egui::Order::Foreground, Id::unique("soltar archivos")));
            let r = full.shrink(12.0);
            paint::rect(&p, r, 18.0, alpha(t.bg, 0.8), Stroke::new(2.0, t.accent));
            Icon::new("images").size(40.0).color(t.accent).paint(&p, r.center() - vec2(0.0, 16.0));
            put_centered(
                &p,
                r.center() + vec2(0.0, 16.0),
                tr!("Suelta aquí las fotos y videos"),
                text::font(16.0, SemiBold),
                t.text,
                r.width() - 36.0,
                3,
                1.0,
            );
        }
    }
}

fn nothing(ui: &mut Ui, full: Rect) {
    let (t, p) = (theme(), ui.painter().clone());
    ui.interact(full, ui.unique_id().with("nada"), Sense::hover());
    let height = 88.0 + 14.0 + 20.0 * 1.3 + 14.0 + 13.0 * 1.3;
    let c = full.center();
    let mut y = c.y - height / 2.0;
    p.circle_filled(pos2(c.x, y + 44.0), 44.0, t.surface_hi);
    Icon::new("send").size(40.0).color(t.text_dim).paint(&p, pos2(c.x - 2.0, y + 44.0));
    y += 102.0;
    y = text::draw(&p, pos2(c.x, y), Align2::CENTER_TOP, tr!("Tus mensajes"), text::font(20.0, Bold), t.text).bottom() + 14.0;
    put_centered(
        &p,
        pos2(c.x, y),
        tr!("Elige un chat para leerlo y responder"),
        text::font(13.0, Regular),
        t.text_mute,
        full.width() - 48.0,
        3,
        1.0,
    );
}

pub fn sender_name(m: &lk_dm::Message, conv: &lk_dm::Conversation) -> String {
    if m.mine { String::new() } else { or(or(&m.sender_name, &m.sender_username), &conv.name).into() }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn si_se_borra_la_fila_del_ancla_no_salta_al_final() {
        let mut s = Scroll { anchor: Some((5, 12.0)), ..Default::default() };
        s.gone(9, Some(8));
        assert_eq!(s.anchor(), Some((5, 12.0)));
        s.gone(5, Some(4));
        assert_eq!(s.anchor(), Some((4, 12.0)));
        s.gone(4, None);
        assert!(s.at_bottom());
    }
}
