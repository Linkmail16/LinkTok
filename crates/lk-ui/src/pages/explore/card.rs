use super::kit::{line, touch_text};
use crate::app::{AppCtx, Go};
use crate::components::touch_as;
use crate::icons::{Icon, paint_photos};
use crate::images::Img;
use crate::paint;
use crate::player::{Input, Options, Player};
use crate::state::format_count;
use crate::text::{self, Bold, Regular, SemiBold};
use crate::theme::{argb, theme};
use egui::{Align2, Color32, CursorIcon, Id, Rect, Ui, pos2, vec2};
use lk_model::{Item, VideoKind};
use std::time::Duration;

#[derive(Default)]
pub(crate) struct Preview {
    over: Option<Id>,
    since: f64,
    player: Option<Player>,
    shown: Option<f64>,
    seen: bool,
}

impl Preview {
    pub fn begin(&mut self) {
        self.seen = false;
    }

    pub fn end(&mut self) {
        if !self.seen {
            *self = Self::default();
        }
    }

    fn hover(&mut self, ui: &Ui, id: Id, delay: f64) -> bool {
        self.seen = true;
        let now = ui.ctx().time();
        if self.over != Some(id) {
            *self = Self { over: Some(id), since: now, seen: true, ..Default::default() };
        }
        let left = self.since + delay - now;
        if left > 0.0 {
            ui.ctx().request_repaint_after(Duration::from_secs_f64(left));
        }
        left <= 0.0
    }

    pub fn play(&mut self, ui: &Ui, id: Id, delay: f64, (rect, radius): (Rect, f32), input: impl FnOnce() -> Input, cx: &AppCtx) {
        if !self.hover(ui, id, delay) {
            return;
        }
        if self.player.is_none() {
            self.player = Some(cx.media.player(input(), Options { audio: false, loops: true, volume: 0.0, ..Default::default() }));
        }
        let Some(player) = &self.player else { return };
        let Some(f) = player.frame(ui.ctx()) else { return };
        let now = ui.ctx().time();
        let k = ((now - *self.shown.get_or_insert(now)) / 0.18).min(1.0) as f32;
        if k < 1.0 {
            ui.ctx().request_repaint();
        }
        paint::image(ui.painter(), rect, radius, f.texture, f.size, Color32::WHITE.gamma_multiply(k));
    }
}

pub(crate) fn card(ui: &mut Ui, item: &Item, cover_height: f32, preview: &mut Preview, cx: &mut AppCtx) -> bool {
    let t = theme();
    let area = ui.max_rect();
    let cover = Rect::from_min_size(area.min, vec2(area.width(), cover_height));
    if !ui.is_rect_visible(cover.with_max_y(cover.bottom() + 66.0)) {
        return false;
    }
    let r = touch_as(ui, cover, "portada").on_hover_cursor(CursorIcon::PointingHand);
    r.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, &item.desc));
    let v = &item.video;
    let photos = v.kind == VideoKind::Images;
    let p = ui.painter().clone();
    match cx.images.cover(&v.cover, cover.size()) {
        Img::Ready(tex) => paint::image(&p, cover, 12.0, tex.texture.id(), tex.texture.size_vec2(), Color32::WHITE),
        _ => _ = p.rect_filled(cover, 12.0, t.surface_hi),
    }
    if r.hovered() && !photos && !v.play_url.is_empty() && cx.play_allowed() {
        preview.play(ui, r.id, 0.35, (cover, 12.0), || Input::Url(v.play_url.clone()), cx);
    }
    let shade = Rect::from_min_max(pos2(cover.left(), cover.bottom() - 64.0), cover.max);
    paint::gradient(&p, shade, [0.0, 0.0, 12.0, 12.0], Color32::TRANSPARENT, argb(0x99000000), false);
    if photos {
        paint_photos(&p, pos2(cover.right() - 18.5, cover.top() + 18.5), 17.0, Color32::WHITE);
    }
    let y = cover.bottom() - 10.0 - line(13.0) / 2.0;
    Icon::new("heart").size(15.0).color(Color32::WHITE).paint(&p, pos2(cover.left() + 19.5, y));
    text::draw(
        &p,
        pos2(cover.left() + 32.0, y),
        Align2::LEFT_CENTER,
        &format_count(item.stats.likes),
        text::font(13.0, Bold),
        Color32::WHITE,
    );

    let mut y = cover.bottom() + 8.0;
    if !item.desc.is_empty() {
        y += text::paragraph(&p, pos2(cover.left(), y), &item.desc, text::font(13.0, SemiBold), t.text, cover.width(), 2).height() + 3.0;
    }
    let a = &item.author;
    let who = if a.nickname.is_empty() { &a.username } else { &a.nickname };
    if !who.is_empty() {
        let (_, r) = touch_text(
            ui,
            "autor",
            pos2(cover.left(), y),
            Align2::LEFT_TOP,
            who,
            text::font(12.0, Regular),
            [t.text_dim, t.text],
            cover.width(),
        );
        if r.clicked() {
            cx.go(Go::user(a));
        }
    }
    r.clicked()
}
