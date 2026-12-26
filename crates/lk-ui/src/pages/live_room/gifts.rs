use super::chat::{called, fitted, sent, slanted};
use crate::anim::Ease;
use crate::app::AppCtx;
use crate::components::Avatar;
use crate::icons::Icon;
use crate::paint;
use crate::text::{self, Bold, SemiBold};
use crate::theme::{argb, rgb};
use egui::emath::TSTransform;
use egui::{Align2, Color32, Painter, Pos2, Rect, pos2, vec2};
use lk_live::ChatEvent;

const LIFE: f64 = 4.0;
const LEAVE: f64 = 0.25;

#[derive(Debug)]
struct Banner {
    combo: String,
    name: String,
    avatar: String,
    gift: String,
    image: String,
    count: i32,
    born: f64,
    beat: f64,
}

#[derive(Default)]
pub(super) struct Banners(Vec<Banner>);
impl Banners {
    pub fn push(&mut self, e: &ChatEvent, now: f64) {
        if let Some(b) = self.0.iter_mut().find(|b| !e.combo.is_empty() && b.combo == e.combo) {
            b.count = b.count.max(e.count);
            if now < b.beat + LIFE {
                b.beat = now;
            }
            return;
        }
        if self.0.len() >= 3 {
            self.0.remove(0);
        }
        self.0.push(Banner {
            combo: e.combo.clone(),
            name: called(&e.user.user).into(),
            avatar: e.user.user.avatar.clone(),
            gift: e.gift.clone(),
            image: e.image.clone(),
            count: e.count.max(1),
            born: now,
            beat: now,
        });
    }

    pub fn paint(&mut self, p: &Painter, bottom: Pos2, cx: &AppCtx) {
        let now = p.ctx().time();
        self.0.retain(|b| now < b.beat + LIFE + LEAVE);
        let mut y = bottom.y - self.0.len() as f32 * 60.0 + 8.0;
        for b in &self.0 {
            b.paint(p, pos2(bottom.x, y), now, cx);
            y += 60.0;
        }
        let moving = self.0.iter().any(|b| now < b.born + 0.28 || now < b.beat + 0.26 || now > b.beat + LIFE);
        if moving {
            p.ctx().request_repaint();
        } else if let Some(next) = self.0.iter().map(|b| b.beat + LIFE - now).reduce(f64::min) {
            p.ctx().request_repaint_after(std::time::Duration::from_secs_f64(next.max(0.0) + 0.01));
        }
    }
}

impl Banner {
    fn paint(&self, p: &Painter, at: Pos2, now: f64, cx: &AppCtx) {
        let since = |t: f64| (now - t) as f32;
        let slide = -260.0 * (1.0 - Ease::OutCubic.at(since(self.born) / 0.28));
        let mut show = (since(self.born) / 0.2).min(1.0);
        if now > self.beat + LIFE {
            show = 1.0 - (since(self.beat + LIFE) / LEAVE as f32).min(1.0);
        }
        let mut p = p.clone();
        p.multiply_opacity(show);
        let p = &p;
        let name = text::font(14.0, Bold);
        let gift = text::font(12.0, SemiBold);
        let line = sent(&self.gift);
        let w = text::width(p, &self.name, name.clone()).max(text::width(p, &line, gift.clone())).min(150.0);
        let r = Rect::from_min_size(at + vec2(slide, 0.0), vec2(w + 128.0, 52.0));
        paint::gradient(p, r, 26.0, argb(0xb3000000), argb(0x40000000), true);
        Avatar::new(&self.avatar).size(40.0).paint(p, pos2(r.left() + 26.0, r.center().y), cx);
        let x = r.left() + 56.0;
        text::elide(p, pos2(x, r.center().y - 7.8), Align2::LEFT_CENTER, &self.name, name, Color32::WHITE, w + 0.5);
        text::elide(p, pos2(x, r.center().y + 9.1), Align2::LEFT_CENTER, &line, gift, argb(0xe6ffffff), w + 0.5);
        fitted(p, &self.image, Rect::from_min_size(pos2(x + w + 8.0, r.top()), vec2(52.0, 52.0)), cx);

        let k = if self.beat > self.born { since(self.beat) } else { 1.0 };
        let scale = if k < 0.08 { 1.0 + 0.5 * Ease::OutQuad.at(k / 0.08) } else { 1.5 - 0.5 * Ease::OutBack.at((k - 0.08) / 0.18) };
        let said = format!("x {}", self.count);
        let g = slanted(p, said.clone(), 26.0, Color32::WHITE);
        let center = pos2(r.right() + 12.0 + g.size().x / 2.0, r.center().y);
        let put = |g: std::sync::Arc<egui::Galley>, d: egui::Vec2| {
            let half = g.size() / 2.0;
            let mut s = egui::epaint::TextShape::new(Pos2::ZERO, g, Color32::WHITE);
            s.transform(TSTransform::from_scaling(scale));
            s.pos = center + d - half * scale;
            p.add(s);
        };
        let edge = slanted(p, said, 26.0, argb(0x66000000));
        for d in [vec2(-1.0, 0.0), vec2(1.0, 0.0), vec2(0.0, -1.0), vec2(0.0, 1.0)] {
            put(edge.clone(), d);
        }
        put(g, vec2(0.0, 0.0));
    }
}

pub(super) struct Hearts {
    list: Vec<Heart>,
    seed: u32,
}

struct Heart {
    from: f32,
    to: f32,
    color: Color32,
    born: f64,
}

impl Default for Hearts {
    fn default() -> Self {
        Self { list: Vec::new(), seed: 0x9e37_79b9 }
    }
}

const RISE: f64 = 1.3;

impl Hearts {
    fn random(&mut self) -> f32 {
        self.seed ^= self.seed << 13;
        self.seed ^= self.seed >> 17;
        self.seed ^= self.seed << 5;
        self.seed as f32 / u32::MAX as f32
    }

    pub fn spawn(&mut self, now: f64) {
        const COLORS: [u32; 5] = [0xfe2c55, 0xff7aa2, 0x25f4ee, 0xfacc15, 0xa855f7];
        let color = rgb(COLORS[(self.random() * 4.999) as usize]);
        let heart = Heart { from: 10.0 + self.random() * 20.0, to: self.random() * 40.0, color, born: now };
        self.list.push(heart);
    }

    pub fn paint(&mut self, p: &Painter, area: Rect) {
        let now = p.ctx().time();
        self.list.retain(|h| now < h.born + RISE);
        for h in &self.list {
            let k = ((now - h.born) / RISE) as f32;
            let y = (area.height() - 30.0) * (1.0 - Ease::OutQuad.at(k));
            let x = h.from + (h.to - h.from) * k;
            let mut p = p.clone();
            p.multiply_opacity(1.0 - k * k);
            Icon::new("heart").size(30.0).filled(true).color(h.color).paint(&p, area.min + vec2(x + 15.0, y + 15.0));
        }
        if !self.list.is_empty() {
            p.ctx().request_repaint();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tres_a_la_vez_y_el_combo_crece() {
        let gift = |combo: &str, count| ChatEvent { combo: combo.into(), count, ..Default::default() };
        let mut b = Banners::default();
        for (combo, count, at) in [("a", 1, 0.0), ("b", 1, 0.1), ("a", 4, 1.0), ("a", 2, 2.0), ("c", 0, 2.1)] {
            b.push(&gift(combo, count), at);
        }
        assert_eq!(
            b.0.iter().map(|b| (b.combo.as_str(), b.count, b.beat)).collect::<Vec<_>>(),
            [("a", 4, 2.0), ("b", 1, 0.1), ("c", 1, 2.1)]
        );
        b.push(&gift("d", 1), 2.2);
        b.push(&gift("b", 9), 4.2);
        assert_eq!(b.0.iter().map(|b| (b.combo.as_str(), b.beat)).collect::<Vec<_>>(), [("b", 0.1), ("c", 2.1), ("d", 2.2)]);
        b.push(&gift("", 1), 5.0);
        b.push(&gift("", 1), 5.0);
        assert_eq!(b.0.iter().filter(|b| b.combo.is_empty()).count(), 2);
    }

    #[test]
    fn corazones_dentro_de_su_sitio() {
        let mut h = Hearts::default();
        (0..200).for_each(|i| h.spawn(i as f64));
        assert!(h.list.iter().all(|h| (10.0..=30.0).contains(&h.from) && (0.0..=40.0).contains(&h.to)));
        assert!(h.list.iter().any(|a| a.color != h.list[0].color));
    }
}
