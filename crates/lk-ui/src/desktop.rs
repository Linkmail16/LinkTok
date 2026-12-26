use crate::anim;
use crate::components::{Avatar, touch_as};
use crate::icons::Icon;
use crate::images::Images;
pub use crate::logo::logo;
use crate::text::{self, Bold, Regular};
use crate::theme::{rgb, theme};
use egui::{Align2, Color32, Context, Rect, Sense, Stroke, Ui, ViewportBuilder, ViewportId, pos2, vec2};
use lk_lang::tr;
use parking_lot::Mutex;
use std::sync::Arc;

const WIDTH: f32 = 392.0;
const LIFE: f64 = 7.0;

#[derive(Clone, Debug, Default)]
pub struct Alert {
    pub key: String,
    pub kind: String,
    pub title: String,
    pub text: String,
    pub avatar: String,
    pub thumb: String,
    pub conv_id: String,
}

struct Card {
    alert: Alert,
    count: u32,
    serial: u64,
    left: f64,
    born: Option<f64>,
}

#[derive(Default)]
struct Shared {
    cards: Vec<Card>,
    clicked: Vec<Alert>,
    height: f32,
    last: f64,
    styled: bool,
}

#[derive(Clone, Default)]
pub struct Alerts {
    shared: Arc<Mutex<Shared>>,
    serial: u64,
}

impl Alerts {
    pub(crate) fn viewport() -> ViewportId {
        ViewportId::from_hash_of("avisos")
    }

    pub fn push(&mut self, alert: Alert) {
        let mut s = self.shared.lock();
        let old = s.cards.iter().position(|c| !alert.key.is_empty() && c.alert.key == alert.key);
        let count = old.map_or(1, |i| s.cards.remove(i).count + 1);
        self.serial += 1;
        s.cards.push(Card { alert, count, serial: self.serial, left: LIFE, born: None });
        let extra = s.cards.len().saturating_sub(4);
        s.cards.drain(..extra);
    }

    pub fn is_empty(&self) -> bool {
        self.shared.lock().cards.is_empty()
    }

    #[cfg(test)]
    pub(crate) fn first(&self) -> Option<Alert> {
        self.shared.lock().cards.first().map(|c| c.alert.clone())
    }

    #[cfg(test)]
    pub(crate) fn len(&self) -> usize {
        self.shared.lock().cards.len()
    }

    pub fn clear(&mut self) {
        self.shared.lock().cards.clear();
    }

    pub(crate) fn take_clicked(&self) -> Vec<Alert> {
        std::mem::take(&mut self.shared.lock().clicked)
    }

    pub(crate) fn show(&self, ctx: &Context, images: &Images, area: Rect) {
        if self.is_empty() {
            let mut s = self.shared.lock();
            (s.height, s.styled, s.last) = (0.0, false, 0.0);
            return;
        }
        let height = self.shared.lock().height.max(100.0);
        let size = vec2(WIDTH, height);
        let builder = ViewportBuilder::default()
            .with_title("LinkTok — avisos")
            .with_decorations(false)
            .with_transparent(true)
            .with_always_on_top()
            .with_taskbar(false)
            .with_active(false)
            .with_resizable(false)
            .with_has_shadow(false)
            .with_inner_size(size)
            .with_position(area.max - size - vec2(4.0, 4.0));
        let (shared, images) = (self.shared.clone(), images.clone());
        ctx.show_viewport_deferred(Self::viewport(), builder, move |ui, _| {
            anim::frame();
            draw(ui, &mut shared.lock(), &images);
        });
        ctx.request_repaint_of(Self::viewport());
    }
}

fn kind_look(kind: &str) -> (&'static str, Color32) {
    let t = theme();
    match kind {
        "message" | "comment" => ("message", t.cyan),
        "request" => ("mail", t.cyan),
        "mention" => ("user", rgb(0xa78bfa)),
        "like" => ("heart", t.like),
        "follow" => ("user-plus", t.accent),
        "streak" => ("flame", rgb(0xff8a00)),
        _ => ("bell", rgb(0x8e8e93)),
    }
}

fn draw(ui: &mut Ui, s: &mut Shared, images: &Images) {
    let ctx = ui.ctx().clone();
    if !s.styled {
        s.styled = crate::shell::overlay_style("LinkTok — avisos");
    }
    let now = ctx.time();
    let dt = if s.last == 0.0 { 0.0 } else { now - s.last };
    s.last = now;
    let mut y = 12.0;
    let mut gone = Vec::new();
    let mut soon = LIFE;
    let full = ui.max_rect();
    for card in &mut s.cards {
        let (h, click, close, hovered) = draw_card(ui, card, pos2(full.left() + 12.0, full.top() + y), images);
        y += h + 8.0;
        if click {
            s.clicked.push(card.alert.clone());
            ctx.request_repaint_of(ViewportId::ROOT);
        }
        card.left = if hovered { LIFE } else { card.left - dt };
        if click || close || card.left <= 0.0 {
            gone.push(card.serial);
        }
        soon = soon.min(card.left);
    }
    let height = y + 4.0;
    if !gone.is_empty() || (height - s.height).abs() > 0.5 {
        s.cards.retain(|c| !gone.contains(&c.serial));
        s.height = height;
        ctx.request_repaint_of(ViewportId::ROOT);
        ctx.request_repaint();
    }
    ctx.request_repaint_after(std::time::Duration::from_secs_f64(soon.max(0.02)));
}

fn draw_card(ui: &mut Ui, card: &mut Card, pos: egui::Pos2, images: &Images) -> (f32, bool, bool, bool) {
    let t = theme();
    let ctx = ui.ctx().clone();
    let a = &card.alert;
    let w = WIDTH - 24.0;
    let thumb = !a.thumb.is_empty();
    let left = 14.0 + 46.0 + 12.0;
    let right = w - 8.0 - 22.0 - if thumb { 6.0 + 42.0 } else { 0.0 } - 10.0;
    let p = ui.painter().clone();
    let pill = (card.count > 1).then(|| text::galley(&p, &card.count.to_string(), text::font(11.0, Bold), Color32::WHITE, 99.0, 1));
    let pill_w = pill.as_ref().map_or(0.0, |g| g.size().x + 18.0);
    let title = text::galley(&p, &a.title, text::font(14.0, Bold), t.text, right - left - pill_w, 1);
    let body = text::galley(&p, &a.text, text::font(13.0, Regular), t.text_dim, right - left, 2);
    let small = text::galley(&p, tr!("LinkTok · ahora"), text::font(11.0, Regular), t.text_mute, 200.0, 1);
    let body_h = if a.text.is_empty() { 0.0 } else { body.size().y + 3.0 };
    let inner = title.size().y + 3.0 + body_h + small.size().y;
    let h = (inner + 26.0).max(76.0).round();
    let rect = Rect::from_min_size(pos, vec2(w, h));

    let r = ui.push_id(card.serial, |ui| touch_as(ui, rect, "tarjeta")).inner;
    let x_rect = Rect::from_min_size(pos2(rect.right() - 30.0, rect.top() + 8.0), vec2(22.0, 22.0));
    let x = ui.push_id(card.serial, |ui| touch_as(ui, x_rect, "cerrar")).inner;
    let hovered = r.hovered() || x.hovered();
    let _ = ui.allocate_rect(rect, Sense::hover());
    let show = ((ctx.time() - *card.born.get_or_insert(ctx.time())) / 0.16) as f32;
    if show < 1.0 {
        ctx.request_repaint();
    }
    let mut p = p;
    p.multiply_opacity(show.min(1.0));
    let fill = if hovered { t.surface_hover } else { t.surface_hi };
    crate::paint::rect(&p, rect, 14.0, fill, Stroke::new(1.0, t.line));

    let pic = pos2(rect.left() + 37.0, rect.center().y);
    if a.avatar.is_empty() {
        p.circle_filled(pic, 23.0, t.border);
        logo(&p, Rect::from_center_size(pic, vec2(28.0, 28.0)));
    } else {
        Avatar::new(&a.avatar).size(46.0).paint_photo(&p, pic, images);
    }
    let (icon, color) = kind_look(&a.kind);
    let badge = pic + vec2(16.0, 16.0);
    p.circle_filled(badge, 10.0, fill);
    p.circle_filled(badge, 8.0, color);
    let dark = matches!(a.kind.as_str(), "message" | "request" | "comment");
    Icon::new(icon)
        .size(10.0)
        .stroke(2.6)
        .filled(a.kind == "like")
        .color(if dark { rgb(0x09090b) } else { Color32::WHITE })
        .paint(&p, badge);

    let mut y = rect.center().y - inner / 2.0;
    let at = rect.left() + left;
    let title = text::put(&p, pos2(at, y), Align2::LEFT_TOP, title);
    if let Some(g) = pill {
        let b = Rect::from_min_size(pos2(title.right() + 6.0, title.center().y - 9.0), vec2(g.size().x + 12.0, 18.0));
        p.rect_filled(b, 9.0, t.accent);
        text::put(&p, b.center(), Align2::CENTER_CENTER, g);
    }
    y = title.bottom() + 3.0;
    if body_h > 0.0 {
        y = text::put(&p, pos2(at, y), Align2::LEFT_TOP, body).bottom() + 3.0;
    }
    text::put(&p, pos2(at, y), Align2::LEFT_TOP, small);

    if thumb {
        let b = Rect::from_center_size(pos2(x_rect.left() - 27.0, rect.center().y), vec2(42.0, 56.0));
        if !images.paint(&p, &a.thumb, b, 6.0) {
            p.rect_filled(b, 6.0, t.border);
        }
    }
    if hovered {
        if x.hovered() {
            p.circle_filled(x_rect.center(), 11.0, t.line);
        }
        Icon::new("x").size(12.0).color(t.text_dim).paint(&p, x_rect.center());
    }
    (h, r.clicked(), x.clicked(), hovered)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn mismo_chat_en_una_tarjeta_y_cuatro_como_mucho() {
        let mut a = Alerts::default();
        let one = |key: &str| Alert { key: key.into(), ..Default::default() };
        a.push(one("dm:1"));
        a.push(one("dm:1"));
        assert_eq!(a.shared.lock().cards.iter().map(|c| c.count).collect::<Vec<_>>(), [2]);
        (0..6).for_each(|_| a.push(one("")));
        assert_eq!(a.shared.lock().cards.len(), 4);
    }
}
