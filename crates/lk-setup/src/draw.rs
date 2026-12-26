use std::ptr::{null, null_mut};
use windows_sys::Win32::Foundation::{RECT, SIZE};
use windows_sys::Win32::Graphics::Gdi::*;

pub type Rgb = u32;
pub const BG: Rgb = 0x09090b;
pub const SURFACE: Rgb = 0x1b1b1d;
pub const HOVER: Rgb = 0x242426;
pub const LINE: Rgb = 0x3a3a3c;
pub const TEXT: Rgb = 0xf4f4f5;
pub const DIM: Rgb = 0xa2a2a3;
pub const MUTE: Rgb = 0x757577;
pub const RED: Rgb = 0xfe2c55;
pub const RED_HOVER: Rgb = 0xfe4569;

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Rect {
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
}

impl Rect {
    pub fn new(x: f32, y: f32, w: f32, h: f32) -> Self {
        Self { x, y, w, h }
    }

    pub fn has(&self, x: f32, y: f32) -> bool {
        x >= self.x && x < self.x + self.w && y >= self.y && y < self.y + self.h
    }
}

#[derive(Clone, Copy, PartialEq)]
pub enum Weight {
    Regular,
    Semi,
}

pub struct Canvas {
    pub w: i32,
    pub h: i32,
    pub scale: f32,
    pub dc: HDC,
    bitmap: HBITMAP,
    old: HGDIOBJ,
    px: *mut u32,
    fonts: Vec<(i32, Weight, HFONT)>,
}

pub fn load_fonts() {
    for f in [include_bytes!("../assets/letra-Regular.ttf").as_slice(), include_bytes!("../assets/letra-SemiBold.ttf")] {
        let n = 0;
        unsafe { AddFontMemResourceEx(f.as_ptr().cast(), f.len() as u32, null(), &n) };
    }
}

impl Canvas {
    pub fn new(w: i32, h: i32, scale: f32) -> Self {
        unsafe {
            let dc = CreateCompatibleDC(null_mut());
            let bmi = BITMAPINFOHEADER {
                biSize: size_of::<BITMAPINFOHEADER>() as u32,
                biWidth: w,
                biHeight: -h,
                biPlanes: 1,
                biBitCount: 32,
                ..Default::default()
            };
            let i = BITMAPINFO { bmiHeader: bmi, ..Default::default() };
            let mut px = null_mut();
            let bitmap = CreateDIBSection(dc, &i, DIB_RGB_COLORS, &mut px, null_mut(), 0);
            let old = SelectObject(dc, bitmap);
            SetBkMode(dc, TRANSPARENT as i32);
            Self { w, h, scale, dc, bitmap, old, px: px.cast(), fonts: Vec::new() }
        }
    }

    pub fn pixels(&mut self) -> &mut [u32] {
        if self.px.is_null() {
            return &mut [];
        }
        unsafe {
            GdiFlush();
            std::slice::from_raw_parts_mut(self.px, (self.w * self.h) as usize)
        }
    }

    pub fn clear(&mut self, c: Rgb) {
        self.pixels().fill(c);
    }

    fn fill(&mut self, points: &[(f32, f32)], color: Rgb, alpha: f32) {
        let (w, h) = (self.w, self.h);
        let edge = |f: fn(f32, f32) -> f32, g: fn(&(f32, f32)) -> f32, start| points.iter().map(g).fold(start, f);
        let x0 = (edge(f32::min, |p| p.0, f32::MAX).floor() as i32).clamp(0, w);
        let y0 = (edge(f32::min, |p| p.1, f32::MAX).floor() as i32).clamp(0, h);
        let x1 = (edge(f32::max, |p| p.0, f32::MIN).ceil() as i32).clamp(x0, w);
        let y1 = (edge(f32::max, |p| p.1, f32::MIN).ceil() as i32).clamp(y0, h);
        let (bw, bh) = ((x1 - x0) as usize, (y1 - y0) as usize);
        let row = bw + 2;
        let mut area = vec![0f32; row * bh];
        for (i, a) in points.iter().enumerate() {
            let b = points[(i + 1) % points.len()];
            line(&mut area, row, bh, (a.0 - x0 as f32, a.1 - y0 as f32), (b.0 - x0 as f32, b.1 - y0 as f32));
        }
        let px = self.pixels();
        if px.is_empty() {
            return;
        }
        for y in 0..bh {
            let mut sum = 0.0;
            for x in 0..bw {
                sum += area[y * row + x];
                let k = sum.abs().min(1.0) * alpha;
                if k > 0.002 {
                    let p = &mut px[(y0 as usize + y) * w as usize + x0 as usize + x];
                    *p = mix(*p, color, k);
                }
            }
        }
    }

    pub fn round(&mut self, r: Rect, radius: f32, color: Rgb, alpha: f32) {
        let k = self.scale;
        let (x, y, w, h) = (r.x * k, r.y * k, r.w * k, r.h * k);
        let rad = (radius * k).min(w / 2.0).min(h / 2.0);
        let mut p = Vec::new();
        for (cx, cy, from) in
            [(x + w - rad, y + rad, -90f32), (x + w - rad, y + h - rad, 0.0), (x + rad, y + h - rad, 90.0), (x + rad, y + rad, 180.0)]
        {
            for i in 0..=16 {
                let a = (from + 90.0 * i as f32 / 16.0).to_radians();
                p.push((cx + rad * a.cos(), cy + rad * a.sin()));
            }
        }
        self.fill(&p, color, alpha);
    }

    pub fn stroke(&mut self, points: &[(f32, f32)], width: f32, color: Rgb) {
        let k = self.scale;
        for s in points.windows(2) {
            let (a, b) = ((s[0].0 * k, s[0].1 * k), (s[1].0 * k, s[1].1 * k));
            let (dx, dy) = (b.0 - a.0, b.1 - a.1);
            let base = dy.atan2(dx);
            let mut p = Vec::new();
            for (c, from) in [(b, -90f32), (a, 90.0)] {
                for i in 0..=8 {
                    let t = base + (from + 180.0 * i as f32 / 8.0).to_radians();
                    p.push((c.0 + width * k / 2.0 * t.cos(), c.1 + width * k / 2.0 * t.sin()));
                }
            }
            self.fill(&p, color, 1.0);
        }
    }

    pub fn logo(&mut self, r: Rect) {
        const SVG: &str = include_str!("../../../assets/app/marca_sola.svg");
        let after = |s: &'static str, k: &str| s.split_once(k).and_then(|(_, r)| r.split_once('"')).map_or("", |r| r.0);
        let numbers = |s: &str| s.split(['M', 'L', 'Z', ' ']).filter_map(|n| n.parse().ok()).collect::<Vec<f32>>();
        let view = numbers(after(SVG, "viewBox=\""));
        let [vx, vy, vw, _] = view[..] else { return };
        let k = r.w * self.scale / vw;
        for path in SVG.split("<path").skip(1) {
            let points: Vec<_> = numbers(after(path, "d=\""))
                .as_chunks::<2>()
                .0
                .iter()
                .map(|c| ((c[0] - vx) * k + r.x * self.scale, (c[1] - vy) * k + r.y * self.scale))
                .collect();
            let color = u32::from_str_radix(after(path, "fill=\"#"), 16).unwrap_or(RED);
            self.fill(&points, color, 1.0);
        }
    }

    fn font(&mut self, size: f32, weight: Weight) -> HFONT {
        let px = (size * self.scale).round() as i32;
        if let Some(f) = self.fonts.iter().find(|f| f.0 == px && f.1 == weight) {
            return f.2;
        }
        let name: Vec<u16> = match weight {
            Weight::Regular => "TikTok Sans 16pt\0",
            Weight::Semi => "TikTok Sans 16pt SemiBold\0",
        }
        .encode_utf16()
        .collect();
        let f = unsafe {
            CreateFontW(
                -px,
                0,
                0,
                0,
                400,
                0,
                0,
                0,
                DEFAULT_CHARSET as u32,
                OUT_TT_PRECIS as u32,
                0,
                ANTIALIASED_QUALITY as u32,
                0,
                name.as_ptr(),
            )
        };
        self.fonts.push((px, weight, f));
        f
    }

    pub fn text(&mut self, s: &str, r: Rect, size: f32, weight: Weight, color: Rgb, center: bool) -> (f32, f32) {
        let k = self.scale;
        let mut w: Vec<u16> = s.encode_utf16().collect();
        let n = w.len() as i32;
        w.push(0);
        let mut b = RECT {
            left: (r.x * k).round() as i32,
            top: (r.y * k).round() as i32,
            right: ((r.x + r.w) * k).round() as i32,
            bottom: ((r.y + r.h) * k).round() as i32,
        };
        let flags = DT_WORDBREAK | DT_NOPREFIX | if center { DT_CENTER } else { DT_LEFT };
        unsafe {
            SelectObject(self.dc, self.font(size, weight));
            SetTextColor(self.dc, (color & 0xff) << 16 | color & 0xff00 | color >> 16);
            DrawTextW(self.dc, w.as_ptr(), n, &mut b, flags | DT_NOCLIP);
            DrawTextW(self.dc, w.as_ptr(), n, &mut b, flags | DT_CALCRECT);
        }
        ((b.right - b.left) as f32 / k, (b.bottom - b.top) as f32 / k)
    }

    pub fn label(&mut self, s: &str, r: Rect, size: f32, weight: Weight, color: Rgb) {
        let h = self.height(size, weight);
        self.text(s, Rect { y: r.y + (r.h - h) / 2.0 - size * 0.06, h, ..r }, size, weight, color, true);
    }

    pub fn width(&mut self, s: &str, size: f32, weight: Weight) -> f32 {
        let w: Vec<u16> = s.encode_utf16().collect();
        let mut z = SIZE::default();
        unsafe {
            SelectObject(self.dc, self.font(size, weight));
            GetTextExtentPoint32W(self.dc, w.as_ptr(), w.len() as i32, &mut z);
        }
        z.cx as f32 / self.scale
    }

    pub fn height(&mut self, size: f32, weight: Weight) -> f32 {
        let mut z = SIZE::default();
        unsafe {
            SelectObject(self.dc, self.font(size, weight));
            GetTextExtentPoint32W(self.dc, [b'x' as u16].as_ptr(), 1, &mut z);
        }
        z.cy as f32 / self.scale
    }

    #[cfg(feature = "pruebas")]
    pub fn save(&mut self, to: &str) {
        let (w, h) = (self.w, self.h);
        let mut b = b"BM".to_vec();
        for n in [54 + (w * h * 4) as u32, 0, 54, 40, w as u32, -h as u32, 1 | 32 << 16, 0, 0, 0, 0, 0, 0] {
            b.extend(n.to_le_bytes());
        }
        b.extend(self.pixels().iter().flat_map(|p| p.to_le_bytes()));
        let _ = std::fs::write(to, b);
    }
}

impl Drop for Canvas {
    fn drop(&mut self) {
        unsafe {
            SelectObject(self.dc, self.old);
            for f in &self.fonts {
                DeleteObject(f.2);
            }
            DeleteObject(self.bitmap);
            DeleteDC(self.dc);
        }
    }
}

pub fn mix(a: Rgb, b: Rgb, k: f32) -> Rgb {
    let c = |s: u32| {
        let (a, b) = ((a >> s & 255) as f32, (b >> s & 255) as f32);
        ((a + (b - a) * k).round() as u32) << s
    };
    c(16) | c(8) | c(0)
}

fn line(area: &mut [f32], row: usize, h: usize, a: (f32, f32), b: (f32, f32)) {
    let (dir, a, b) = if a.1 < b.1 { (1.0, a, b) } else { (-1.0, b, a) };
    if b.1 - a.1 < 1e-6 {
        return;
    }
    let slope = (b.0 - a.0) / (b.1 - a.1);
    let limit = (row - 2) as f32;
    let x_at = |y: f32| (a.0 + (y - a.1) * slope).clamp(0.0, limit);
    for y in a.1.max(0.0) as usize..h.min(b.1.max(0.0).ceil() as usize) {
        let (top, low) = (a.1.max(y as f32), b.1.min(y as f32 + 1.0));
        let d = (low - top) * dir;
        if low <= top {
            continue;
        }
        let (p, q) = (x_at(top), x_at(low));
        let (l, r) = (p.min(q), p.max(q));
        let (first, last) = (l as usize, r as usize);
        let (mut sum, mut prev) = (0.0, 0.0);
        for x in first..=last {
            let (from, to) = (l.max(x as f32), r.min(x as f32 + 1.0));
            let part = if first == last { d } else { d * (to - from) / (r - l) };
            let covered = sum + part * (1.0 - ((from + to) / 2.0 - x as f32));
            area[y * row + x] += covered - prev;
            (sum, prev) = (sum + part, covered);
        }
        area[y * row + last + 1] += d - prev;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn covered_area_is_exact() {
        let (w, h) = (12usize, 5usize);
        let mut a = vec![0f32; (w + 2) * h];
        let p = [(1.0, 0.5), (11.0, 2.5), (3.0, 4.5)];
        for i in 0..3 {
            line(&mut a, w + 2, h, p[i], p[(i + 1) % 3]);
        }
        let mut total = 0.0;
        for y in 0..h {
            let mut sum = 0.0;
            for x in 0..w {
                sum += a[y * (w + 2) + x];
                assert!(sum.abs() < 1.0001, "{x},{y}: {sum}");
                total += sum.abs();
            }
            sum += a[y * (w + 2) + w];
            assert!(sum.abs() < 1e-3, "la fila {y} no cierra: {sum}");
        }
        let real: f32 = ((11.0 - 1.0) * (4.5 - 0.5) - (3.0 - 1.0) * (2.5 - 0.5)) / 2.0;
        assert!((total - real.abs()).abs() < 1e-3, "{total} y no {real}");
    }

    #[test]
    fn mixes_colors() {
        assert_eq!(mix(0x000000, 0xffffff, 0.5), 0x808080);
        assert_eq!(mix(BG, RED, 1.0), RED);
    }
}
