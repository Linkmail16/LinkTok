use super::{Avatar, IconButton, at};
use crate::anim::{self, Ease};
use crate::app::{AppCtx, Go};
use crate::icons::{Icon, paint_photos};
use crate::images::Img;
use crate::paint;
use crate::state::{format_count, format_time};
use crate::text::{self, Bold, Regular, SemiBold};
use crate::theme::{argb, theme};
use egui::{Align2, Color32, CursorIcon, Rect, Response, Sense, Ui, Vec2, pos2, vec2};
use lk_model::{Item, VideoKind};

#[must_use]
pub struct VideoThumb<'a> {
    item: &'a Item,
    aspect: f32,
    author: bool,
    desc: bool,
    unsave: bool,
}

pub struct ThumbOut {
    pub response: Response,
    pub unsave: bool,
}

impl<'a> VideoThumb<'a> {
    pub fn new(item: &'a Item) -> Self {
        Self { item, aspect: 16.0 / 9.0, author: true, desc: true, unsave: false }
    }

    pub fn aspect(mut self, k: f32) -> Self {
        self.aspect = k;
        self
    }

    pub fn bare(mut self) -> Self {
        (self.author, self.desc) = (false, false);
        self
    }

    pub fn author(mut self, on: bool) -> Self {
        self.author = on;
        self
    }

    pub fn unsave(mut self, on: bool) -> Self {
        self.unsave = on;
        self
    }

    pub fn height(&self, width: f32) -> f32 {
        let meta = if self.desc { 17.0 + if self.author { 25.0 } else { 0.0 } + 8.0 } else { 0.0 };
        ((width - 16.0) * self.aspect).round() + 16.0 + meta
    }

    pub fn show(self, ui: &mut Ui, cx: &mut AppCtx) -> ThumbOut {
        let t = theme();
        let width = ui.available_width();
        let (cell, _) = ui.allocate_exact_size(vec2(width, self.height(width)), Sense::hover());
        let full = Rect::from_min_size(cell.min + vec2(8.0, 8.0), vec2(width - 16.0, ((width - 16.0) * self.aspect).round()));
        let r = super::touch_as(ui, full, "video").on_hover_cursor(CursorIcon::PointingHand);
        r.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, &self.item.desc));
        let mut out = ThumbOut { response: r, unsave: false };
        if !ui.is_rect_visible(cell) {
            return out;
        }
        let ctx = ui.ctx().clone();
        let id = out.response.id;
        let hot = out.response.contains_pointer();
        let v = &self.item.video;
        let photos = v.kind == VideoKind::Images;
        let k = anim::value(&ctx, id.with("s"), if out.response.is_pointer_button_down_on() { 0.98 } else { 1.0 }, 100, Ease::Linear);
        let zoom = anim::value(&ctx, id.with("z"), if hot { 1.05 } else { 1.0 }, 260, Ease::OutCubic);
        let over = anim::toggle(&ctx, id.with("o"), hot, 150, Ease::Linear);
        let grow = anim::toggle(&ctx, id.with("p"), hot, 180, Ease::OutBack);
        let rect = Rect::from_center_size(full.center(), full.size() * k);
        let p = ui.painter().clone();

        match cx.images.cover(&v.cover, full.size()) {
            Img::Ready(tex) => {
                let uv = paint::crop_uv(tex.texture.size_vec2(), rect.size());
                let uv = Rect::from_center_size(uv.center(), uv.size() / zoom);
                paint::image_uv(&p, rect, 12.0, tex.texture.id(), uv, Color32::WHITE);
            }
            _ => {
                p.rect_filled(rect, 12.0, t.surface_hi);
            }
        }
        let shade = Rect::from_min_max(pos2(rect.left(), rect.bottom() - 72.0), rect.max);
        paint::gradient(&p, shade, [0.0, 0.0, 12.0, 12.0], Color32::TRANSPARENT, argb(0xb3000000), false);
        if over > 0.0 {
            p.rect_filled(rect, 12.0, argb(0x33000000).gamma_multiply(over));
        }

        if self.item.pinned && !self.unsave {
            let g = text::galley(&p, lk_lang::tr!("Anclado"), text::font(11.0, Bold), Color32::WHITE, f32::INFINITY, 1);
            let b = Rect::from_min_size(rect.min + vec2(8.0, 8.0), vec2(g.size().x + 12.0, 20.0));
            p.rect_filled(b, 3.0, t.accent);
            text::put(&p, b.center(), Align2::CENTER_CENTER, g);
        }
        if photos {
            let c = pos2(rect.right() - 18.5, rect.top() + 18.5);
            for (d, a) in [(1.6, 0x26), (0.8, 0x40)] {
                paint_photos(&p, c + vec2(0.0, 1.0), 17.0 + d, Color32::from_black_alpha(a));
            }
            paint_photos(&p, c, 17.0, Color32::WHITE);
        }
        let font = text::font(12.0, SemiBold);
        let y = rect.bottom() - 9.0 - 7.8;
        Icon::new("play").size(13.0).color(Color32::WHITE).paint(&p, pos2(rect.left() + 16.5, y));
        text::draw(
            &p,
            pos2(rect.left() + 28.0, y),
            Align2::LEFT_CENTER,
            &format_count(self.item.stats.plays),
            font.clone(),
            Color32::WHITE,
        );
        if v.duration > 0 && !photos {
            text::draw(&p, pos2(rect.right() - 10.0, y), Align2::RIGHT_CENTER, &format_time(v.duration as f64), font, Color32::WHITE);
        }
        if over > 0.0 {
            let mut p = p.clone();
            p.multiply_opacity(over);
            let (c, k) = (rect.center(), 0.85 + 0.15 * grow);
            p.circle_filled(c, 26.0 * k, t.glass_dark);
            if photos {
                paint_photos(&p, c, 20.0, Color32::WHITE);
            } else {
                Icon::new("play").size(24.0).color(Color32::WHITE).scale(k).paint(&p, c + vec2(2.0, 0.0));
            }
        }
        if self.unsave && over > 0.0 {
            let b = Rect::from_min_size(rect.min + vec2(8.0, 8.0), Vec2::splat(32.0));
            out.unsave = at(ui, b, |ui| {
                ui.set_opacity(over);
                ui.add(
                    IconButton::new("bookmark").size(32.0).icon_size(16.0).color(t.gold).filled(true).fill(t.glass_dark, argb(0xa6000000)),
                )
            })
            .clicked();
        }

        if self.desc {
            let y = full.bottom() + 8.0;
            let empty = self.item.desc.is_empty();
            let (s, color) = if empty { (lk_lang::tr!("Sin descripción"), t.text_mute) } else { (self.item.desc.as_str(), t.text) };
            text::elide(&p, pos2(full.left(), y), Align2::LEFT_TOP, s, text::font(13.0, Regular), color, full.width());
            if self.author {
                let a = &self.item.author;
                let y = y + 17.0 + 5.0 + 10.0;
                let who = if a.username.is_empty() { a.nickname.clone() } else { format!("@{}", a.username) };
                let who = text::galley(&p, &who, text::font(12.0, Regular), t.text_dim, full.width() - 26.0, 1);
                let link = Rect::from_min_size(pos2(full.left(), y - 13.0), vec2(26.0 + who.size().x + 6.0, 26.0));
                let r = (!a.username.is_empty()).then(|| super::touch_as(ui, link, "autor").on_hover_cursor(CursorIcon::PointingHand));
                let hot = r.as_ref().is_some_and(|r| r.hovered());
                Avatar::new(&a.avatar).size(20.0).paint(&p, pos2(full.left() + 10.0, y), cx);
                let at = Rect::from_min_size(pos2(full.left() + 26.0, y - who.size().y / 2.0), who.size());
                p.galley_with_override_text_color(at.min, who, if hot { t.text } else { t.text_dim });
                if let Some(r) = r {
                    r.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Link, true, &a.username));
                    if r.clicked() {
                        cx.go(Go::user(a));
                    }
                }
            }
        }
        out
    }
}
