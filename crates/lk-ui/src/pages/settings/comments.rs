use super::parts::{day_key, day_name, need, rows};
use super::{Look, viewer};
use crate::anim::Ease;
use crate::app::AppCtx;
use crate::clients::Event;
use crate::components::{LkButton, Spinner, at, touch_as};
use crate::icons::Icon;
use crate::shared::VideoFeed;
use crate::text::{self, Bold, Regular, SemiBold, Text};
use crate::theme::theme;
use egui::{Align2, CursorIcon, Galley, Painter, Rect, Sense, Ui, pos2, vec2};
use lk_lang::{key, tr};
use lk_model::HistoryComment;
use std::collections::HashSet;
use std::sync::Arc;

struct Row {
    c: HistoryComment,
    day: String,
}

struct Opened {
    cid: String,
    video: String,
    feed: VideoFeed,
    ready: Option<f64>,
    shown: bool,
}

struct Gap {
    before: usize,
    height: f32,
    start: f64,
}

#[derive(Default)]
pub(super) struct Comments {
    rows: Vec<Row>,
    oldest: bool,
    offset: i32,
    more: bool,
    loading: bool,
    error: String,
    request: i32,
    misses: u32,
    seen: HashSet<String>,
    confirming: String,
    deleting: HashSet<String>,
    gap: Option<Gap>,
    opened: Option<Opened>,
    top: bool,
    now: f64,
    heights: Vec<f32>,
}

fn answers(p: &Painter) -> [f32; 2] {
    [tr!("Cancelar"), tr!("Borrar")].map(|s| (need(p, s) + 24.0).max(82.0))
}

fn spaces(s: &str) -> String {
    s.split_whitespace().collect::<Vec<_>>().join(" ")
}

impl Comments {
    pub fn new(cx: &AppCtx) -> Self {
        let mut c = Self { more: true, ..Default::default() };
        c.load_more(cx);
        c
    }

    fn reload(&mut self, cx: &AppCtx) {
        self.rows.clear();
        self.seen.clear();
        self.confirming.clear();
        (self.offset, self.more, self.misses, self.loading, self.gap, self.top) = (0, true, 0, false, None, true);
        self.load_more(cx);
    }

    fn load_more(&mut self, cx: &AppCtx) {
        if self.loading || !self.more {
            return;
        }
        (self.loading, self.error) = (true, String::new());
        self.request += 1;
        cx.clients.api.fetch_comment_history(self.request, self.offset, self.oldest);
    }

    pub fn event(&mut self, e: &Event, cx: &mut AppCtx) {
        use lk_api::Event::*;
        if let Some(o) = &mut self.opened {
            o.feed.event(e, cx);
        }
        let Event::Api(e) = e else { return };
        match e {
            CommentHistoryReceived { request, items, offset, more, error } if *request == self.request => {
                self.loading = false;
                if !error.is_empty() {
                    self.error.clone_from(error);
                    return;
                }
                let fresh: Vec<_> = items.iter().filter(|c| self.seen.insert(c.cid.clone())).cloned().collect();
                self.misses = if fresh.is_empty() { self.misses + 1 } else { 0 };
                self.more = *more && *offset > self.offset && self.misses < 5;
                self.offset = *offset;
                self.rows.extend(fresh.into_iter().map(|c| Row { day: day_key(c.at), c }));
            }
            ItemDetailReceived { item_id, item } => {
                if let Some(o) = self.opened.as_mut().filter(|o| o.video == *item_id && o.ready.is_none()) {
                    o.feed.model.append_videos(vec![(**item).clone()], "", false);
                    o.feed.active(true, cx);
                    o.ready = Some(cx.ctx.time());
                }
            }
            ItemDetailError { item_id, message } if self.opened.as_ref().is_some_and(|o| o.video == *item_id && o.ready.is_none()) => {
                self.opened = None;
                cx.toast(message, "alert");
            }
            CommentDeleted { cid, ok, error } => {
                if self.deleting.remove(cid) {
                    match (ok, error.as_str()) {
                        (true, _) => cx.toast(tr!("Comentario eliminado"), "check"),
                        (_, "") => cx.toast(tr!("No se pudo eliminar el comentario"), "alert"),
                        (_, e) => cx.toast(e, "alert"),
                    }
                }
                if *ok && let Some(i) = self.rows.iter().position(|r| r.c.cid == *cid) {
                    let height = self.heights.get(i).copied().unwrap_or(96.0);
                    self.gap = Some(Gap { before: i, height, start: self.now });
                    self.rows.remove(i);
                    self.offset = (self.offset - 1).max(0);
                }
            }
            _ => {}
        }
    }

    pub fn active(&mut self, on: bool, cx: &mut AppCtx) {
        if let Some(o) = &mut self.opened {
            o.feed.active(on, cx);
        }
    }

    fn open(&mut self, i: usize, cx: &mut AppCtx) {
        let Some(Row { c, .. }) = self.rows.get(i) else { return };
        if c.gone {
            cx.toast(tr!("Ese video ya no está disponible"), "alert");
            return;
        }
        cx.clients.api.fetch_item_detail(&c.video_id);
        self.opened = Some(Opened { cid: c.cid.clone(), video: c.video_id.clone(), feed: VideoFeed::default(), ready: None, shown: false });
    }

    pub fn viewer(&mut self, ui: &mut Ui, cx: &mut AppCtx) -> bool {
        let Some(o) = &mut self.opened else { return false };
        if let Some(at) = o.ready.filter(|_| !o.shown) {
            let left = 0.25 - (ui.ctx().time() - at);
            if left <= 0.0 {
                o.shown = true;
                o.feed.open_comments(&o.cid, cx);
            } else {
                ui.ctx().request_repaint_after(std::time::Duration::from_secs_f64(left));
            }
        }
        let (close, _) = viewer(ui, &mut o.feed, cx);
        if close && let Some(mut o) = self.opened.take() {
            o.feed.active(false, cx);
        }
        true
    }

    pub fn show(&mut self, ui: &mut Ui, cx: &mut AppCtx) {
        let t = theme();
        let body = ui.max_rect();
        self.now = ui.ctx().time();
        let y = body.top() + 32.0 + 17.0;
        let mut right = body.right() - 32.0;
        for (label, oldest) in [(key!("Más antiguos"), true), (key!("Más recientes"), false)] {
            let label = lk_lang::text(label);
            let on = self.oldest == oldest;
            let font = text::font(13.0, SemiBold);
            let w = text::width(ui.painter(), label, font.clone()) + 26.0;
            let r = Rect::from_min_size(pos2(right - w, y - 17.0), vec2(w, 34.0));
            right = r.left() - 8.0;
            let m = touch_as(ui, r, label);
            ui.painter().rect_filled(
                r,
                17.0,
                if on {
                    t.text
                } else if m.hovered() {
                    t.surface_hover
                } else {
                    t.surface_hi
                },
            );
            text::draw(ui.painter(), r.center(), Align2::CENTER_CENTER, label, font, if on { t.bg } else { t.text });
            if m.clicked() && !on {
                self.oldest = oldest;
                self.reload(cx);
            }
        }
        let left = body.left() + 32.0;
        text::elide(
            ui.painter(),
            pos2(left, y),
            Align2::LEFT_CENTER,
            tr!("Mis comentarios"),
            text::font(22.0, Bold),
            t.text,
            right - 8.0 - left,
        );

        let area = Rect::from_min_max(pos2(body.left() + 20.0, body.top() + 78.0), pos2(body.right() - 20.0, body.bottom()));
        self.list(ui, area, cx);
        if !self.rows.is_empty() {
            return;
        }
        let failed = !self.error.is_empty();
        let title = if failed { tr!("No se pudieron cargar tus comentarios") } else { tr!("Aún no has comentado nada") };
        let look = Look { loading: self.loading, icon: if failed { "alert" } else { "message" }, title, error: &self.error };
        if super::empty(ui, area, &look) {
            self.load_more(cx);
        }
    }

    fn list(&mut self, ui: &mut Ui, area: Rect, cx: &mut AppCtx) {
        let p = ui.painter().clone();
        let laid: Vec<Laid> = (0..self.rows.len()).map(|i| self.row(&p, i, area.width())).collect();
        let mut heights: Vec<f32> = laid.iter().map(|l| l.height).collect();
        self.heights.clone_from(&heights);
        heights.push(90.0);
        if let Some(g) = &self.gap {
            let k = ((self.now - g.start) / 0.18) as f32;
            if k >= 1.0 {
                self.gap = None;
            } else {
                heights[g.before] += g.height * (1.0 - Ease::OutCubic.at(k));
                ui.ctx().request_repaint();
            }
        }
        let gap = self.gap.as_ref().map(|g| g.before);
        let go = std::mem::take(&mut self.top).then_some(0.0);
        let mut act = None;
        let out = at(ui, area, |ui| {
            ui.set_clip_rect(area);
            let key = |i: usize| self.rows.get(i).and_then(|r| r.c.cid.parse().ok()).unwrap_or(i as u64);
            rows(ui, "comentarios", &heights, go, key, |ui, i, r| {
                let Some(l) = laid.get(i) else {
                    if super::footer(ui, r, self.loading, !self.rows.is_empty(), self.more, &self.error, tr!("No hay más comentarios")) {
                        act = Some((i, Act::More));
                    }
                    return;
                };
                let r = if gap == Some(i) { Rect::from_min_max(pos2(r.left(), r.bottom() - l.height), r.max) } else { r };
                act = self.draw(ui, r, i, l, cx).map(|a| (i, a)).or(act.take());
            })
        });
        match act {
            Some((_, Act::More)) => self.load_more(cx),
            Some((i, Act::Open)) => self.open(i, cx),
            Some((i, Act::Ask)) => self.confirming.clone_from(&self.rows[i].c.cid),
            Some((_, Act::Cancel)) => self.confirming.clear(),
            Some((i, Act::Delete)) => {
                self.confirming.clear();
                let c = &self.rows[i].c;
                self.deleting.insert(c.cid.clone());
                cx.clients.api.delete_comment(&c.video_id, &c.cid);
            }
            None => {}
        }
        if self.error.is_empty() && !self.rows.is_empty() && out.offset > out.max - 900.0 {
            self.load_more(cx);
        }
    }

    fn row(&self, p: &Painter, i: usize, width: f32) -> Laid {
        let t = theme();
        let Row { c, day } = &self.rows[i];
        let side = if self.confirming == c.cid {
            let ask = text::width(p, tr!("¿Borrar comentario?"), text::font(13.0, SemiBold));
            let [no, yes] = answers(p);
            ask.max(no + 6.0 + yes).max(170.0)
        } else {
            text::width(p, &lk_lang::time(c.at), text::font(12.0, Regular)).max(76.0)
        };
        let w = width - 12.0 - 54.0 - 14.0 - 14.0 - side - 12.0;
        let (said, color) = if c.text.is_empty() { (&c.extra, t.text_dim) } else { (&c.text, t.text) };
        let text = Text::new(said.as_str()).size(15.0).weight(SemiBold).color(color).lines(4);
        let text = text.layout(p, w);
        let line = |s: String, color| text::galley(p, &s, text::font(13.0, Regular), color, w, 1);
        let reply = (!c.reply_to.is_empty() || !c.reply_text.is_empty()).then(|| {
            let who = if c.reply_to.is_empty() { tr!("En respuesta a alguien").into() } else { tr!("En respuesta a %1", c.reply_to) };
            let what = if c.reply_text.is_empty() { String::new() } else { format!(": {}", spaces(&c.reply_text)) };
            line(format!("{who}{what}"), t.text_dim)
        });
        let video = if c.gone {
            tr!("El video ya no está disponible").to_owned()
        } else {
            let of = if c.author.is_empty() { tr!("Video").into() } else { tr!("Video de %1", c.author) };
            if c.desc.is_empty() { of } else { format!("{of} · {}", spaces(&c.desc)) }
        };
        let lines = [Some(text), reply, Some(line(video, t.text_mute))];
        let body = lines.iter().flatten().map(|g| g.size().y + 5.0).sum::<f32>() - 5.0;
        let head = if i == 0 || self.rows[i - 1].day != *day { 18.0 + 20.8 + 6.0 } else { 0.0 };
        Laid { height: head + (body + 24.0).max(96.0), head, lines }
    }

    fn draw(&self, ui: &mut Ui, r: Rect, i: usize, l: &Laid, cx: &AppCtx) -> Option<Act> {
        let t = theme();
        let Row { c, .. } = &self.rows[i];
        if l.head > 0.0 {
            text::draw(ui.painter(), r.min + vec2(12.0, 18.0), Align2::LEFT_TOP, &day_name(c.at), text::font(16.0, Bold), t.text);
        }
        let r = Rect::from_min_max(r.min + vec2(0.0, l.head), r.max);
        let (busy, asking) = (self.deleting.contains(&c.cid), self.confirming == c.cid);
        let m = ui.interact(r, ui.unique_id().with("fila"), Sense::click());
        let m = if c.gone { m } else { m.on_hover_cursor(CursorIcon::PointingHand) };
        let trash = Rect::from_min_size(r.max - vec2(46.0, 46.0), vec2(34.0, 34.0));
        let del = (!asking).then(|| ui.interact(trash, ui.unique_id().with("borrar"), if busy { Sense::hover() } else { Sense::click() }));
        let hot = del.as_ref().is_some_and(|d| d.hovered()) && !busy;
        if busy {
            ui.set_opacity(0.5);
        }
        let p = ui.painter().clone();
        if m.hovered() || hot || asking {
            p.rect_filled(r, 12.0, t.surface);
        }
        let thumb = Rect::from_min_size(r.min + vec2(12.0, 12.0), vec2(54.0, 72.0));
        p.rect_filled(thumb, 8.0, t.surface_hi);
        if c.cover.is_empty() {
            Icon::new("ban").size(20.0).color(t.text_mute).paint(&p, thumb.center());
        } else {
            cx.images.paint(&p, &c.cover, thumb, 8.0);
        }
        let mut y = r.top() + 12.0;
        for g in l.lines.iter().flatten() {
            y = text::put(&p, pos2(thumb.right() + 14.0, y), Align2::LEFT_TOP, g.clone()).bottom() + 5.0;
        }
        let right = r.right() - 12.0;
        if asking {
            let h = 16.9 + 8.0 + 32.0;
            let y = r.center().y - h / 2.0;
            text::draw(&p, pos2(right, y), Align2::RIGHT_TOP, tr!("¿Borrar comentario?"), text::font(13.0, SemiBold), t.text);
            let [no, yes] = answers(&p);
            let slot = |right: f32, w: f32| Rect::from_min_size(pos2(right - w, y + 24.9), vec2(w, 32.0));
            if at(ui, slot(right - yes - 6.0, no), |ui| ui.add(LkButton::new(tr!("Cancelar")).secondary().width(no).min_size(no, 32.0)))
                .clicked()
            {
                return Some(Act::Cancel);
            }
            if at(ui, slot(right, yes), |ui| {
                ui.push_id("sí", |ui| ui.add(LkButton::new(tr!("Borrar")).width(yes).min_size(yes, 32.0))).inner
            })
            .clicked()
            {
                return Some(Act::Delete);
            }
        } else {
            text::draw(&p, pos2(right, r.top() + 12.0), Align2::RIGHT_TOP, &lk_lang::time(c.at), text::font(12.0, Regular), t.text_mute);
            if hot {
                p.circle_filled(trash.center(), 17.0, t.surface_hover);
            }
            if busy {
                Spinner::new().size(16.0).paint(&p, trash.center());
            } else {
                Icon::new("trash").size(17.0).color(if hot { t.accent } else { t.text_mute }).paint(&p, trash.center());
            }
            if del.is_some_and(|d| d.on_hover_cursor(CursorIcon::PointingHand).clicked()) {
                return Some(Act::Ask);
            }
        }
        m.clicked().then_some(Act::Open)
    }

    pub fn dev(&mut self, act: &str, cx: &mut AppCtx) -> Option<u32> {
        match act.split_once(':').unwrap_or((act, "")) {
            ("open", n) => self.open(n.parse().unwrap_or(0), cx),
            ("oldest", _) => {
                self.oldest = true;
                self.reload(cx);
            }
            ("ask", _) => self.confirming.clone_from(&self.rows.get(1)?.c.cid),
            _ => return None,
        }
        Some(4000)
    }
}

enum Act {
    More,
    Open,
    Ask,
    Cancel,
    Delete,
}

struct Laid {
    height: f32,
    head: f32,
    lines: [Option<Arc<Galley>>; 3],
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn borrar_quita_la_fila_y_corre_la_pagina() {
        let mut cx = AppCtx::offline(&egui::Context::default());
        let mut c = Comments::new(&cx);
        let mine = |cid: &str| HistoryComment { cid: cid.into(), at: 1, ..Default::default() };
        let items = vec![mine("1"), mine("2"), mine("1")];
        c.event(
            &Event::Api(lk_api::Event::CommentHistoryReceived { request: 1, items, offset: 15, more: true, error: String::new() }),
            &mut cx,
        );
        assert_eq!((c.rows.len(), c.offset, c.more), (2, 15, true));
        c.deleting.insert("1".into());
        let gone = |ok| Event::Api(lk_api::Event::CommentDeleted { cid: "1".into(), ok, error: String::new() });
        c.event(&gone(false), &mut cx);
        assert_eq!((c.rows.len(), cx.toast.as_ref().unwrap().text.as_str()), (2, "No se pudo eliminar el comentario"));
        c.event(&gone(true), &mut cx);
        assert_eq!((c.rows.len(), c.offset, c.gap.is_some()), (1, 14, true));
    }
}
