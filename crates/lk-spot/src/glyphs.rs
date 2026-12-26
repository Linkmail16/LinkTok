use crate::edges::{Edges, Picture};
use skrifa::MetadataProvider;
use skrifa::instance::{LocationRef, Size};
use skrifa::outline::{DrawSettings, OutlinePen};
use std::sync::Arc;

#[derive(Clone)]
pub struct Face {
    pub data: Arc<dyn AsRef<[u8]> + Send + Sync>,
    pub index: u32,
}

struct Canvas {
    w: usize,
    h: usize,
    acc: Vec<f32>,
}

impl Canvas {
    fn line(&mut self, (x0, y0): (f32, f32), (x1, y1): (f32, f32)) {
        if y0 == y1 {
            return;
        }
        let (dir, x0, y0, x1, y1) = if y0 < y1 { (1.0, x0, y0, x1, y1) } else { (-1.0, x1, y1, x0, y0) };
        let dxdy = (x1 - x0) / (y1 - y0);
        let mut x = if y0 < 0.0 { x0 - y0 * dxdy } else { x0 };
        for y in y0.max(0.0) as usize..self.h.min(y1.max(0.0).ceil() as usize) {
            let line = y * self.w;
            let dy = ((y + 1) as f32).min(y1) - (y as f32).max(y0);
            let next = x + dxdy * dy;
            let d = dy * dir;
            let (a, b) = if x < next { (x, next) } else { (next, x) };
            let (a, b) = (a.clamp(0.0, self.w as f32 - 2.0), b.clamp(0.0, self.w as f32 - 2.0));
            let (first, end) = (a.floor(), b.ceil());
            let i = first as usize;
            if end <= first + 1.0 {
                let mid = 0.5 * (a + b) - first;
                self.acc[line + i] += d - d * mid;
                self.acc[line + i + 1] += d * mid;
            } else {
                let s = 1.0 / (b - a);
                let from = a - first;
                let one = 0.5 * s * (1.0 - from) * (1.0 - from);
                let to = b - end + 1.0;
                let last = 0.5 * s * to * to;
                self.acc[line + i] += d * one;
                if end == first + 2.0 {
                    self.acc[line + i + 1] += d * (1.0 - one - last);
                } else {
                    let two = s * (1.5 - from);
                    self.acc[line + i + 1] += d * (two - one);
                    for k in i + 2..end as usize - 1 {
                        self.acc[line + k] += d * s;
                    }
                    let before = two + (end - first - 3.0) * s;
                    self.acc[line + end as usize - 1] += d * (1.0 - before - last);
                }
                self.acc[line + end as usize] += d * last;
            }
            x = next;
        }
    }

    fn picture(self) -> Picture {
        let mut rgb = Vec::with_capacity(self.w * self.h * 3);
        for row in self.acc.chunks_exact(self.w) {
            let mut sum = 0.0;
            for v in row {
                sum += v;
                rgb.extend([(sum.abs().min(1.0) * 255.0) as u8; 3]);
            }
        }
        Picture { width: self.w, height: self.h, rgb }
    }
}

struct Pen<'a> {
    to: &'a mut Canvas,
    x: f32,
    y: f32,
    start: (f32, f32),
    at: (f32, f32),
}

impl Pen<'_> {
    fn p(&self, x: f32, y: f32) -> (f32, f32) {
        (self.x + x, self.y - y)
    }
}

impl OutlinePen for Pen<'_> {
    fn move_to(&mut self, x: f32, y: f32) {
        self.close();
        self.start = self.p(x, y);
        self.at = self.start;
    }

    fn line_to(&mut self, x: f32, y: f32) {
        let b = self.p(x, y);
        self.to.line(self.at, b);
        self.at = b;
    }

    fn quad_to(&mut self, cx: f32, cy: f32, x: f32, y: f32) {
        let (a, c, b) = (self.at, self.p(cx, cy), self.p(x, y));
        for i in 1..=4 {
            let t = i as f32 / 4.0;
            let k = [(1.0 - t) * (1.0 - t), 2.0 * t * (1.0 - t), t * t];
            let q = (k[0] * a.0 + k[1] * c.0 + k[2] * b.0, k[0] * a.1 + k[1] * c.1 + k[2] * b.1);
            self.to.line(self.at, q);
            self.at = q;
        }
    }

    fn curve_to(&mut self, cx: f32, cy: f32, dx: f32, dy: f32, x: f32, y: f32) {
        let (a, c, d, b) = (self.at, self.p(cx, cy), self.p(dx, dy), self.p(x, y));
        for i in 1..=6 {
            let t = i as f32 / 6.0;
            let s = 1.0 - t;
            let k = [s * s * s, 3.0 * s * s * t, 3.0 * s * t * t, t * t * t];
            let f = |a: f32, c: f32, d: f32, b: f32| k[0] * a + k[1] * c + k[2] * d + k[3] * b;
            let q = (f(a.0, c.0, d.0, b.0), f(a.1, c.1, d.1, b.1));
            self.to.line(self.at, q);
            self.at = q;
        }
    }

    fn close(&mut self) {
        self.to.line(self.at, self.start);
        self.at = self.start;
    }
}

#[derive(Clone, Default)]
pub(crate) struct Run {
    pub face: usize,
    pub glyphs: Vec<(u32, f32, f32)>,
    pub width: f32,
}

pub(crate) fn has(face: &Face, c: char) -> bool {
    skrifa::FontRef::from_index((*face.data).as_ref(), face.index).is_ok_and(|f| f.charmap().map(c).is_some())
}

pub(crate) fn shape(faces: &[Face], face: usize, text: &str) -> Option<Run> {
    let font = harfrust::FontRef::from_index((*faces[face].data).as_ref(), faces[face].index).ok()?;
    let data = harfrust::ShaperData::new(&font);
    let mut buffer = harfrust::UnicodeBuffer::new();
    buffer.push_str(text);
    buffer.guess_segment_properties();
    let shaper = data.shaper(&font).build();
    let k = 1.0 / shaper.units_per_em() as f32;
    let out = shaper.shape(buffer, harfrust::ShapeOptions::new());
    let mut run = Run { face, ..Default::default() };
    for (i, p) in out.glyph_infos().iter().zip(out.glyph_positions()) {
        run.glyphs.push((i.glyph_id, run.width + p.x_offset as f32 * k, p.y_offset as f32 * k));
        run.width += p.x_advance as f32 * k;
    }
    Some(run)
}

#[derive(Clone, Copy, Debug)]
pub(crate) struct Mark {
    pub x: f32,
    pub y: f32,
    pub u: f32,
    pub v: f32,
}

pub(crate) fn marks(faces: &[Face], run: &Run, px: f32) -> Vec<Mark> {
    const PAD: f32 = 4.0;
    let (left, up) = (PAD + px * 0.3, PAD + px * 1.25);
    let mut c = Canvas { w: (run.width * px + 2.0 * left).ceil() as usize + 2, h: (px * 1.9 + 2.0 * PAD).ceil() as usize, acc: Vec::new() };
    c.acc = vec![0.0; c.w * c.h + 4];
    let Ok(font) = skrifa::FontRef::from_index((*faces[run.face].data).as_ref(), faces[run.face].index) else { return Vec::new() };
    let outlines = font.outline_glyphs();
    for (id, x, y) in &run.glyphs {
        if let Some(g) = outlines.get(skrifa::GlyphId::new(*id)) {
            let mut pen = Pen { x: left + x * px, y: up - y * px, start: (0.0, 0.0), at: (0.0, 0.0), to: &mut c };
            let _ = g.draw(DrawSettings::unhinted(Size::new(px), LocationRef::default()), &mut pen);
            pen.close();
        }
    }
    let n = c.w * c.h;
    c.acc.truncate(n);
    let e = Edges::of(&c.picture());
    let mut out = Vec::new();
    for y in 1..e.h - 1 {
        for x in 1..e.w - 1 {
            let i = y * e.w + x;
            let (u, v) = (e.u[i], e.v[i]);
            let m = u * u + v * v;
            let step = if u > 0.0 { 1 } else { e.w };
            let side = |i: usize| e.u[i] * e.u[i] + e.v[i] * e.v[i];
            if m > 0.35 && m >= side(i - step) && m > side(i + step) {
                let m = m.sqrt();
                out.push(Mark { x: x as f32 - left, y: y as f32 - up, u: u / m, v: v / m });
            }
        }
    }
    out
}

#[doc(hidden)]
pub fn draw(to: &mut Picture, faces: &[Face], text: &str, px: f32, at: (f32, f32), color: [u8; 3], border: Option<[u8; 3]>) -> f32 {
    let Some(run) = shape(faces, 0, text) else { return 0.0 };
    let mut c = Canvas { w: to.width, h: to.height, acc: vec![0.0; to.width * to.height + 4] };
    let Ok(font) = skrifa::FontRef::from_index((*faces[0].data).as_ref(), faces[0].index) else { return 0.0 };
    for (id, x, y) in &run.glyphs {
        if let Some(g) = font.outline_glyphs().get(skrifa::GlyphId::new(*id)) {
            let mut pen = Pen { x: at.0 + x * px, y: at.1 - y * px, start: (0.0, 0.0), at: (0.0, 0.0), to: &mut c };
            let _ = g.draw(DrawSettings::unhinted(Size::new(px), LocationRef::default()), &mut pen);
            pen.close();
        }
    }
    let n = c.w * c.h;
    c.acc.truncate(n);
    let ink = c.picture();
    let cover = |x: usize, y: usize| f32::from(ink.rgb[(y * ink.width + x) * 3]) / 255.0;
    let mut put = |x: usize, y: usize, color: [u8; 3], k: f32| {
        for (to, c) in to.rgb[(y * ink.width + x) * 3..][..3].iter_mut().zip(color) {
            *to = (f32::from(*to) * (1.0 - k) + f32::from(c) * k).round() as u8;
        }
    };
    if let Some(border) = border {
        let r = (px * 0.08).ceil() as usize;
        for y in r..ink.height - r {
            for x in r..ink.width - r {
                let most = (y - r..=y + r).flat_map(|b| (x - r..=x + r).map(move |a| (a, b))).map(|(a, b)| cover(a, b)).fold(0.0, f32::max);
                if most > 0.0 {
                    put(x, y, border, most);
                }
            }
        }
    }
    for y in 0..ink.height {
        for x in 0..ink.width {
            let k = cover(x, y);
            if k > 0.0 {
                put(x, y, color, k);
            }
        }
    }
    run.width * px
}
