use crate::decode::Fit;
use crate::images::{Images, Img};
use crate::paint;
use egui::{Color32, ColorImage, Painter, Rect, TextureHandle, TextureOptions, vec2};

const CELL: f32 = 8.0;
const SOURCE: u16 = 32;

#[derive(Default)]
pub(crate) struct Backdrop {
    shown: String,
    size: [usize; 2],
    texture: Option<TextureHandle>,
}

impl Backdrop {
    pub fn paint(&mut self, p: &Painter, rect: Rect, radius: f32, images: &Images, cover: &str, dark: f32) {
        let cells = |v: f32| ((v / CELL).round() as usize).clamp(8, 160);
        let size = [cells(rect.width()), cells(rect.height())];
        if (self.shown != cover || self.size != size)
            && let Img::Ready(r) = images.get(cover, Fit::Width(SOURCE))
            && let Some(px) = r.pixels
        {
            let image = render(&px, size, rect.width() / size[0] as f32, dark);
            match &mut self.texture {
                Some(t) => t.set(image, TextureOptions::LINEAR),
                None => self.texture = Some(p.ctx().load_texture("fondo", image, TextureOptions::LINEAR)),
            }
            (self.shown, self.size) = (cover.to_owned(), size);
        }
        if let Some(t) = self.texture.as_ref().filter(|_| self.shown == cover) {
            paint::image(p, rect, radius, t.id(), rect.size(), Color32::WHITE);
        }
    }
}

fn render(cover: &ColorImage, [w, h]: [usize; 2], cell: f32, dark: f32) -> ColorImage {
    let [cw, ch] = cover.size;
    let uv = paint::crop_uv(vec2(cw as f32, ch as f32), vec2(w as f32, h as f32));
    let at = |x: f32, y: f32| {
        let (x, y) = ((x * cw as f32 - 0.5).clamp(0.0, cw as f32 - 1.0), (y * ch as f32 - 0.5).clamp(0.0, ch as f32 - 1.0));
        let (x0, y0) = (x as usize, y as usize);
        let (x1, y1) = ((x0 + 1).min(cw - 1), (y0 + 1).min(ch - 1));
        let (fx, fy) = (x.fract(), y.fract());
        let px = |x: usize, y: usize| cover.pixels[y * cw + x].to_array();
        let (a, b, c, d) = (px(x0, y0), px(x1, y0), px(x0, y1), px(x1, y1));
        let mix = |i: usize| {
            (f32::from(a[i]) * (1.0 - fx) + f32::from(b[i]) * fx) * (1.0 - fy) + (f32::from(c[i]) * (1.0 - fx) + f32::from(d[i]) * fx) * fy
        };
        [mix(0), mix(1), mix(2), 255.0]
    };
    let mut px: Vec<[f32; 4]> = Vec::with_capacity(w * h);
    for y in 0..h {
        for x in 0..w {
            px.push(at(uv.left() + uv.width() * (x as f32 + 0.5) / w as f32, uv.top() + uv.height() * (y as f32 + 0.5) / h as f32));
        }
    }
    let grown = 0.41 * cell * w as f32 / (cw as f32 * uv.width());
    let near = blur(&px, w, h, (13.0f32.powi(2) - grown.powi(2)).max(1.0).sqrt() / cell);
    let far = blur(&px, w, h, (30.0f32.powi(2) - grown.powi(2)).max(1.0).sqrt() / cell);
    let pixels = near.iter().zip(&far).map(|(a, b)| {
        let c: [f32; 4] = std::array::from_fn(|i| (a[i] + b[i]) / 2.0);
        let v = |i: usize| (c[i] - dark * c[3]).clamp(0.0, 255.0).round() as u8;
        Color32::from_rgba_premultiplied(v(0), v(1), v(2), c[3].round() as u8)
    });
    ColorImage::new([w, h], pixels.collect())
}

fn blur(from: &[[f32; 4]], w: usize, h: usize, sigma: f32) -> Vec<[f32; 4]> {
    let r = (sigma * 3.0).ceil() as i32;
    let kernel: Vec<f32> = (-r..=r).map(|i| (-(i * i) as f32 / (2.0 * sigma * sigma)).exp()).collect();
    let sum: f32 = kernel.iter().sum();
    let mut px = from.to_vec();
    for (len, lines, step, across) in [(w, h, 1, w), (h, w, w, 1)] {
        let old = px.clone();
        for l in 0..lines {
            for i in 0..len {
                let mut o = [0.0; 4];
                for (k, d) in kernel.iter().zip(-r..=r) {
                    if let Some(n) = usize::try_from(i as i32 + d).ok().filter(|n| *n < len) {
                        let c = old[l * across + n * step];
                        (0..4).for_each(|n| o[n] += c[n] * k / sum);
                    }
                }
                px[l * across + i * step] = o;
            }
        }
    }
    px
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn difumina_oscurece_y_se_transparenta_en_el_borde() {
        let mut cover = ColorImage::filled([32, 56], Color32::WHITE);
        cover.pixels[..32 * 28].fill(Color32::BLACK);
        let out = render(&cover, [80, 60], 8.0, 0.4);
        let v = |x: usize, y: usize| out.pixels[y * 80 + x];
        assert!(v(40, 14).r() == 0 && (150..=153).contains(&v(40, 44).r()), "{:?}", v(40, 44));
        assert!(v(40, 31).r() > v(40, 28).r() && v(40, 31).r() < 153);
        assert!((115..=165).contains(&v(0, 44).a()), "{:?}", v(0, 44));
    }
}
