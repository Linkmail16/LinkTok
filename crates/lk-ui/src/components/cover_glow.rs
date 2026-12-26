use crate::anim::{self, Ease};
use crate::decode::Fit;
use crate::images::{Images, Img};
use egui::{Color32, ColorImage, Id, Painter, Rect, TextureHandle, TextureOptions, pos2, vec2};
use std::f32::consts::TAU;
use std::sync::Arc;
use std::time::Duration;

pub struct CoverGlow {
    id: Id,
    shown: String,
    small: Option<Arc<ColorImage>>,
    texture: Option<TextureHandle>,
    time: f32,
    last: f64,
}

const W: usize = 44;
const H: usize = 18;

impl CoverGlow {
    pub fn new(name: &str) -> Self {
        Self { id: Id::unique(("brillo", name)), shown: String::new(), small: None, texture: None, time: 0.0, last: 0.0 }
    }

    pub fn paint(&mut self, p: &Painter, rect: Rect, images: &Images, cover: &str, running: bool) {
        let ctx = p.ctx().clone();
        if self.shown != cover {
            self.shown = cover.to_owned();
            self.small = None;
        }
        let mut dirty = false;
        if self.small.is_none()
            && !cover.is_empty()
            && let Img::Ready(r) = images.get(cover, Fit::Width(24))
        {
            self.small = r.pixels;
            dirty = self.small.is_some();
        }
        let show = anim::toggle(&ctx, self.id, !cover.is_empty() && (self.small.is_some() || self.texture.is_some()), 600, Ease::Linear);
        if show <= 0.0 && !dirty {
            return;
        }
        let now = ctx.time();
        if running {
            if now - self.last >= 0.039 {
                self.time += ((now - self.last) as f32).min(0.1);
                self.last = now;
                dirty = true;
            }
            ctx.request_repaint_after(Duration::from_millis(40));
        }
        if dirty && let Some(small) = &self.small {
            let image = render(small, self.time);
            match &mut self.texture {
                Some(t) => t.set(image, TextureOptions::LINEAR),
                None => self.texture = Some(ctx.load_texture("brillo", image, TextureOptions::LINEAR)),
            }
        }
        if let Some(t) = &self.texture {
            let uv = Rect::from_min_max(pos2(0.08 / 1.16, 0.15 / 1.3), pos2(1.08 / 1.16, 1.15 / 1.3));
            p.image(t.id(), rect, uv, Color32::WHITE.gamma_multiply(show));
        }
    }
}

fn render(cover: &ColorImage, time: f32) -> ColorImage {
    let mut px = [[0f32; 4]; W * H];
    for (cx, cy, turn, alpha) in [(30.0, 40.0, 38.0, 1.0f32), (146.0, 34.0, -31.0, 1.0), (88.0, 30.0, 47.0, 0.6)] {
        let cx = cx + 16.0 * (time * TAU / (turn * 0.7)).sin();
        let cy = cy + 6.0 * (time * TAU / (turn * 0.9)).cos();
        let (sin, cos) = (time * TAU / turn).sin_cos();
        for y in 0..H {
            for x in 0..W {
                let d = vec2((x as f32 + 0.5) * 4.0 - cx, (y as f32 + 0.5) * 4.0 - cy);
                let q = vec2(d.x * cos + d.y * sin, d.y * cos - d.x * sin);
                if q.x.abs() < 60.0 && q.y.abs() < 60.0 {
                    let c = sample(cover, (q.x + 60.0) / 120.0, (q.y + 60.0) / 120.0);
                    let o = &mut px[y * W + x];
                    for i in 0..4 {
                        o[i] = c[i] * alpha + o[i] * (1.0 - c[3] * alpha);
                    }
                }
            }
        }
    }
    for _ in 0..3 {
        blur(&mut px, W, H, 1, 5);
        blur(&mut px, H, W, W, 5);
    }
    let pixels = px
        .iter()
        .map(|c| {
            let gray = c[0] * 0.299 + c[1] * 0.587 + c[2] * 0.114;
            let v = |i: usize| ((gray + (c[i] - gray) * 1.8).clamp(0.0, c[3]) * 255.0).round() as u8;
            Color32::from_rgba_premultiplied(v(0), v(1), v(2), (c[3] * 255.0).round() as u8)
        })
        .collect();
    ColorImage::new([W, H], pixels)
}

fn sample(img: &ColorImage, u: f32, v: f32) -> [f32; 4] {
    let [w, h] = img.size;
    let uv = crate::paint::crop_uv(vec2(w as f32, h as f32), vec2(1.0, 1.0));
    let x = (uv.left() + uv.width() * u) * w as f32 - 0.5;
    let y = (uv.top() + uv.height() * v) * h as f32 - 0.5;
    let (fx, fy) = (x - x.floor(), y - y.floor());
    let at = |dx: i32, dy: i32| {
        let px = (x.floor() as i32 + dx).clamp(0, w as i32 - 1) as usize;
        let py = (y.floor() as i32 + dy).clamp(0, h as i32 - 1) as usize;
        img.pixels[py * w + px].to_array().map(|v| v as f32 / 255.0)
    };
    let (a, b, c, d) = (at(0, 0), at(1, 0), at(0, 1), at(1, 1));
    std::array::from_fn(|i| (a[i] * (1.0 - fx) + b[i] * fx) * (1.0 - fy) + (c[i] * (1.0 - fx) + d[i] * fx) * fy)
}

fn blur(px: &mut [[f32; 4]], len: usize, lines: usize, step: usize, r: i32) {
    let across = if step == 1 { W } else { 1 };
    let mut row = vec![[0f32; 4]; len];
    for l in 0..lines {
        let at = |i: usize| l * across + i * step;
        for (i, o) in row.iter_mut().enumerate() {
            *o = [0.0; 4];
            for d in -r..=r {
                let c = px[at((i as i32 + d).clamp(0, len as i32 - 1) as usize)];
                (0..4).for_each(|k| o[k] += c[k] / (2 * r + 1) as f32);
            }
        }
        for (i, c) in row.iter().enumerate() {
            px[at(i)] = *c;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn colores_de_la_portada() {
        let red = ColorImage::filled([24, 42], Color32::from_rgb(200, 30, 40));
        let out = render(&red, 0.0);
        assert_eq!(out.size, [W, H]);
        let c = out.pixels[W * H / 2 + W / 2];
        assert!(c.r() > 120 && c.g() < 60 && c.a() > 200, "{c:?}");
    }
}
