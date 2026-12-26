use super::VideoCard;
use super::stage::RADIUS;
use crate::anim::{self, Ease};
use crate::app::AppCtx;
use crate::components::touch;
use crate::icons::Icon;
use crate::images::Img;
use crate::paint;
use crate::text::{self, SemiBold};
use crate::theme::argb;
use egui::{Align2, Color32, Id, Painter, Rect, Stroke, Ui, Vec2, pos2, vec2};
use lk_model::Item;

#[derive(Default)]
pub(super) struct Dots {
    last: usize,
    right: bool,
    start: Option<f64>,
}

impl Dots {
    fn stretch(&mut self, ctx: &egui::Context, at: usize) -> f32 {
        if at != self.last {
            (self.right, self.last, self.start) = (at > self.last, at, Some(ctx.time()));
        }
        let Some(start) = self.start else { return 0.0 };
        let ms = ((ctx.time() - start) * 1000.0) as f32;
        if ms >= 350.0 {
            self.start = None;
            return 0.0;
        }
        ctx.request_repaint();
        if ms < 110.0 { 6.0 * Ease::OutQuad.at(ms / 110.0) } else { (6.0 - 6.0 * Ease::OutBack.at((ms - 110.0) / 240.0)).max(0.0) }
    }
}

const PITCH: f32 = 13.0;

impl VideoCard {
    pub(super) fn paint_photos(&self, p: &Painter, stage: Rect, id: Id, item: &Item, cx: &AppCtx) {
        let n = item.video.images.len();
        for (i, url) in item.video.images.iter().enumerate() {
            let k = anim::toggle(p.ctx(), id.with(("foto", i)), i == self.photo, 220, Ease::Linear);
            let far = i.abs_diff(self.photo);
            if k <= 0.0 && far > 1 && far != n - 1 {
                continue;
            }
            let Img::Ready(r) = cx.images.cover(url, stage.size()) else { continue };
            if k <= 0.0 {
                continue;
            }
            let fit = (stage.width() / r.natural.x).min(stage.height() / r.natural.y);
            let rect = Rect::from_center_size(stage.center(), r.natural * fit);
            let gap = (stage.width() - rect.width()).max(stage.height() - rect.height()) / 2.0;
            paint::image(p, rect, (RADIUS - gap).max(0.0), r.texture.id(), r.texture.size_vec2(), Color32::WHITE.gamma_multiply(k));
        }
    }

    pub(super) fn photo_nav(&mut self, ui: &mut Ui, x: f32, bottom: f32, id: Id, item: &Item) {
        let n = item.video.images.len();
        if n < 2 {
            return;
        }
        let inner = if n > 20 { 90.0 } else { n as f32 * PITCH };
        let row = Rect::from_center_size(pos2(x, bottom - 17.0), vec2(inner + 118.0, 34.0));
        crate::mirror::island(ui, row, |ui| self.photo_row(ui, x, bottom, id, n));
    }

    fn photo_row(&mut self, ui: &Ui, x: f32, bottom: f32, id: Id, n: usize) {
        let (p, ctx) = (ui.painter(), ui.ctx());
        let (small, big, pitch) = (6.0, 9.0, PITCH);
        let count =
            (n > 20).then(|| text::galley(p, &format!("{} / {n}", self.photo + 1), text::font(12.0, SemiBold), Color32::WHITE, 200.0, 1));
        let inner = count.as_ref().map_or(n as f32 * pitch, |g| g.size().x);
        let pill = Rect::from_center_size(pos2(x, bottom - 17.0), vec2(inner + 30.0, 34.0));
        touch(ui, pill, id.with("puntos"));
        paint::rect(p, pill, 17.0, argb(0x66000000), Stroke::new(1.0, argb(0x26ffffff)));
        let mut go = None;
        match count {
            Some(g) => _ = text::put(p, pill.center(), Align2::CENTER_CENTER, g),
            None => {
                let left = pill.left() + 15.0;
                let y = pill.center().y;
                for i in 0..n {
                    let c = pos2(left + (i as f32 + 0.5) * pitch, y);
                    p.circle_filled(c, small / 2.0, argb(0x8cffffff));
                    if touch(ui, Rect::from_center_size(c, Vec2::splat(small + 8.0)), id.with(("punto", i))).clicked() {
                        go = Some(i);
                    }
                }
                let slide = anim::value(ctx, id.with("punto-x"), self.photo as f32 * pitch + (pitch - big) / 2.0, 260, Ease::OutCubic);
                let stretch = self.dots.stretch(ctx, self.photo);
                let from = left + slide - if self.dots.right { stretch } else { 0.0 };
                p.rect_filled(Rect::from_min_size(pos2(from, y - big / 2.0), vec2(big + stretch, big)), big / 2.0, Color32::WHITE);
            }
        }
        for (next, x) in [(false, pill.left() - 27.0), (true, pill.right() + 27.0)] {
            let c = pos2(x, pill.center().y);
            let r = touch(ui, Rect::from_center_size(c, vec2(34.0, 34.0)), id.with(("foto-boton", next)));
            let fill = anim::color(ctx, r.id.with("c"), argb(if r.hovered() { 0x99000000 } else { 0x66000000 }), 120);
            let k = anim::value(ctx, r.id.with("s"), if r.is_pointer_button_down_on() { 0.9 } else { 1.0 }, 90, Ease::Linear);
            paint::rect(p, Rect::from_center_size(c, Vec2::splat(34.0 * k)), 17.0 * k, fill, Stroke::new(1.0, argb(0x26ffffff)));
            let (name, dx) = if next { ("chevron-right", 1.0) } else { ("chevron-left", -1.0) };
            Icon::new(name).size(17.0).color(Color32::WHITE).scale(k).paint(p, c + vec2(dx, 0.0));
            if r.clicked() {
                go = Some(if next { (self.photo + 1) % n } else { (self.photo + n - 1) % n });
            }
        }
        if let Some(i) = go {
            (self.photo, self.by_hand) = (i, true);
        }
    }
}
