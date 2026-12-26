use crate::anim::mix;
use crate::decode::Fit;
use crate::images::{Images, Img};
use egui::{Color32, ColorImage, Painter, Rect, TextureHandle, TextureOptions, pos2};
use std::sync::Arc;

#[derive(Default)]
pub(super) struct Backdrop {
    shown: String,
    texture: Option<TextureHandle>,
    cover: Option<TextureHandle>,
}

const W: usize = 64;

impl Backdrop {
    pub fn paint(&mut self, p: &Painter, rect: Rect, images: &Images, cover: &str) {
        if self.shown != cover {
            (self.shown, self.texture, self.cover) = (cover.to_owned(), None, None);
        }
        if self.texture.is_none()
            && !cover.is_empty()
            && let Img::Ready(r) = images.get(cover, Fit::Width(32))
            && let Some(small) = r.pixels
        {
            self.texture = Some(p.ctx().load_texture("fondo", blurred(&small, 2, 1.15, -0.15), TextureOptions::LINEAR));
        }
        if let Some(t) = &self.texture {
            let uv = crate::paint::crop_uv(t.size_vec2(), rect.size());
            let k = (rect.width() / (rect.width() + 120.0)).min(1.0);
            let uv = Rect::from_center_size(pos2(0.5, 0.5), uv.size() * k);
            p.image(t.id(), rect, uv, Color32::WHITE);
        }
        p.rect_filled(rect, 0.0, Color32::from_black_alpha(0xb3));
    }

    pub fn paint_cover(&mut self, p: &Painter, rect: Rect, radius: f32, images: &Images, cover: &str) {
        if self.cover.is_none()
            && !cover.is_empty()
            && let Img::Ready(r) = images.get(cover, Fit::Width(32))
            && let Some(small) = r.pixels
        {
            self.cover = Some(p.ctx().load_texture("tapa", blurred(&small, 5, 1.0, 0.0), TextureOptions::LINEAR));
        }
        if let Some(t) = &self.cover {
            crate::paint::image(p, rect, radius, t.id(), t.size_vec2(), Color32::WHITE);
        }
    }
}

fn blurred(cover: &Arc<ColorImage>, passes: usize, color: f32, light: f32) -> ColorImage {
    let [w, h] = cover.size;
    let height = (W * h / w.max(1)).clamp(8, 256);
    let mut px = Vec::with_capacity(W * height);
    for y in 0..height {
        for x in 0..W {
            let at = |v: usize, n: usize, of: usize| ((v as f32 + 0.5) * of as f32 / n as f32 - 0.5).clamp(0.0, of as f32 - 1.0);
            let (u, v) = (at(x, W, w), at(y, height, h));
            let (x0, y0) = (u as usize, v as usize);
            let get = |dx: usize, dy: usize| cover.pixels[(y0 + dy).min(h - 1) * w + (x0 + dx).min(w - 1)];
            let (fx, fy) = (u.fract(), v.fract());
            let c = mix(mix(get(0, 0), get(1, 0), fx), mix(get(0, 1), get(1, 1), fx), fy).to_array();
            px.push([c[0], c[1], c[2]].map(|v| v as f32 / 255.0));
        }
    }
    for _ in 0..passes {
        px = pass(&px, W, height, 1, 0);
        px = pass(&px, W, height, 0, 1);
    }
    let pixels = px.iter().map(|c| {
        let gray = c[0] * 0.299 + c[1] * 0.587 + c[2] * 0.114;
        let [r, g, b] = c.map(|v| ((gray + (v - gray) * color + light).clamp(0.0, 1.0) * 255.0).round() as u8);
        Color32::from_rgb(r, g, b)
    });
    ColorImage::new([W, height], pixels.collect())
}

fn pass(px: &[[f32; 3]], w: usize, h: usize, dx: i32, dy: i32) -> Vec<[f32; 3]> {
    let get = |x: i32, y: i32| px[y.clamp(0, h as i32 - 1) as usize * w + x.clamp(0, w as i32 - 1) as usize];
    let mut out = Vec::with_capacity(px.len());
    for y in 0..h as i32 {
        for x in 0..w as i32 {
            let mut sum = [0.0; 3];
            for k in -1..=1 {
                let c = get(x + dx * k, y + dy * k);
                (0..3).for_each(|i| sum[i] += c[i] / 3.0);
            }
            out.push(sum);
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn un_color_liso_queda_liso_y_mas_oscuro() {
        let out = blurred(&Arc::new(ColorImage::filled([24, 42], Color32::from_rgb(120, 120, 120))), 2, 1.15, -0.15);
        assert_eq!(out.size[0], W);
        assert!(out.pixels.iter().all(|c| *c == Color32::from_rgb(82, 82, 82)), "{:?}", out.pixels[0]);
    }
}
