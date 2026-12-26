macro_rules! fast {
    ($(#[$doc:meta])* $vis:vis fn $name:ident($($a:ident: $t:ty),* $(,)?) $body:block) => {
        $(#[$doc])*
        $vis fn $name($($a: $t),*) {
            #[inline(always)]
            fn plain($($a: $t),*) $body
            #[cfg(target_arch = "x86_64")]
            {
                #[target_feature(enable = "avx2,fma")]
                fn wide($($a: $t),*) {
                    plain($($a),*)
                }
                if std::arch::is_x86_feature_detected!("avx2") && std::arch::is_x86_feature_detected!("fma") {
                    return unsafe { wide($($a),*) };
                }
            }
            plain($($a),*)
        }
    };
}
pub(crate) use fast;

#[derive(Clone, Default)]
pub struct Picture {
    pub width: usize,
    pub height: usize,
    pub rgb: Vec<u8>,
}

impl Picture {
    pub(crate) fn crop(&self, x0: usize, y0: usize, x1: usize, y1: usize) -> Picture {
        let mut rgb = Vec::with_capacity((x1 - x0) * (y1 - y0) * 3);
        for y in y0..y1 {
            rgb.extend(&self.rgb[(y * self.width + x0) * 3..(y * self.width + x1) * 3]);
        }
        Picture { width: x1 - x0, height: y1 - y0, rgb }
    }

    pub(crate) fn half(&self) -> Picture {
        let (w, h) = (self.width / 2, self.height / 2);
        let mut rgb = Vec::with_capacity(w * h * 3);
        for y in 0..h {
            let a = &self.rgb[2 * y * self.width * 3..][..self.width * 3];
            let b = &self.rgb[(2 * y + 1) * self.width * 3..][..self.width * 3];
            for (a, b) in a.as_chunks::<6>().0.iter().zip(b.as_chunks::<6>().0).take(w) {
                for c in 0..3 {
                    let sum = u16::from(a[c]) + u16::from(a[c + 3]) + u16::from(b[c]) + u16::from(b[c + 3]);
                    rgb.push(((sum + 2) / 4) as u8);
                }
            }
        }
        Picture { width: w, height: h, rgb }
    }
}

#[derive(Clone, Default)]
pub(crate) struct Edges {
    pub w: usize,
    pub h: usize,
    pub u: Vec<f32>,
    pub v: Vec<f32>,
}

const SOFT: f32 = 22.0;

fast! {
fn slopes(up: &[i16], here: &[i16], down: &[i16], strong: &mut [f32], gx: &mut [f32], gy: &mut [f32]) {
    let n = strong.len();
    let (gx, gy) = (&mut gx[..n], &mut gy[..n]);
    let (ul, uc, ur) = (&up[..n], &up[1..][..n], &up[2..][..n]);
    let (l, r) = (&here[..n], &here[2..][..n]);
    let (dl, dc, dr) = (&down[..n], &down[1..][..n], &down[2..][..n]);
    for i in 0..n {
        let dx = f32::from(2 * (r[i] - l[i]) + ur[i] - ul[i] + dr[i] - dl[i]) * 0.25;
        let dy = f32::from(2 * (dc[i] - uc[i]) + dl[i] - ul[i] + dr[i] - ur[i]) * 0.25;
        let m = dx * dx + dy * dy;
        let more = m > strong[i];
        gx[i] = if more { dx } else { gx[i] };
        gy[i] = if more { dy } else { gy[i] };
        strong[i] = if more { m } else { strong[i] };
    }
}
}

fast! {
fn double(strong: &[f32], gx: &[f32], gy: &[f32], u: &mut [f32], v: &mut [f32]) {
    for ((((u, v), m), x), y) in u.iter_mut().zip(v).zip(strong).zip(gx).zip(gy) {
        let k = 1.0 / (m + SOFT * m.sqrt() + 1e-3);
        *u = (x * x - y * y) * k;
        *v = 2.0 * x * y * k;
    }
}
}

fast! {
fn toward(a: &mut [f32], b: &[f32], k: f32) {
    for (a, b) in a.iter_mut().zip(b) {
        *a += (b - *a) * k;
    }
}
}

fast! {
fn mark(own: &mut [u8], u: &[f32], v: &[f32], least: f32) {
    for ((o, u), v) in own.iter_mut().zip(u).zip(v) {
        *o = if u * u + v * v > least { 1 << part(*u, *v) } else { 0 };
    }
}
}

fast! {
fn join(to: &mut [u8], a: &[u8], b: &[u8], c: &[u8]) {
    for (((t, a), b), c) in to.iter_mut().zip(a).zip(b).zip(c) {
        *t = a | b | c;
    }
}
}

fast! {
fn grade(to: &mut [u8], bits: &[u8], same: u8, near: u8) {
    for (t, b) in to.iter_mut().zip(bits) {
        *t = (u8::from(b & same != 0) + u8::from(b & near != 0)) * 2;
    }
}
}

fast! {
pub(crate) fn pile(to: &mut [u8], from: &[u8]) {
    for (t, b) in to.iter_mut().zip(from) {
        *t = t.wrapping_add(*b);
    }
}
}

impl Edges {
    pub fn of(p: &Picture) -> Self {
        let mut out = Self::default();
        out.set(p);
        out
    }

    pub fn set(&mut self, p: &Picture) {
        let (w, h) = (p.width, p.height);
        (self.w, self.h) = (w, h);
        for v in [&mut self.u, &mut self.v] {
            v.resize(w * h, 0.0);
        }
        if w < 3 || h < 3 {
            return;
        }
        let mut planes: [Vec<i16>; 9] = std::array::from_fn(|_| vec![0; w]);
        let load = |to: &mut [Vec<i16>], y: usize| {
            for (i, px) in p.rgb[y * w * 3..][..w * 3].as_chunks::<3>().0.iter().enumerate() {
                for c in 0..3 {
                    to[c][i] = i16::from(px[c]);
                }
            }
        };
        load(&mut planes[0..3], 0);
        load(&mut planes[3..6], 1);
        let mut strong = vec![0.0f32; w - 2];
        let (mut gx, mut gy) = (vec![0.0f32; w - 2], vec![0.0f32; w - 2]);
        for y in 1..h - 1 {
            load(&mut planes[6..9], y + 1);
            for row in [&mut strong, &mut gx, &mut gy] {
                row.fill(0.0);
            }
            for c in 0..3 {
                slopes(&planes[c], &planes[3 + c], &planes[6 + c], &mut strong, &mut gx, &mut gy);
            }
            double(&strong, &gx, &gy, &mut self.u[y * w + 1..][..w - 2], &mut self.v[y * w + 1..][..w - 2]);
            planes.rotate_left(3);
        }
    }

    pub fn blend(&mut self, new: &Edges, k: f32) {
        toward(&mut self.u, &new.u, k);
        toward(&mut self.v, &new.v, k);
    }
}

#[inline(always)]
pub(crate) fn part(u: f32, v: f32) -> u8 {
    const T: f32 = 0.414_213_57;
    let (a, b) = (u.abs(), v.abs());
    let flat = if u > 0.0 { 0 } else { 4 };
    let tall = if v > 0.0 { 2 } else { 6 };
    let slant = match (u > 0.0, v > 0.0) {
        (true, true) => 1,
        (false, true) => 3,
        (false, false) => 5,
        (true, false) => 7,
    };
    if b <= T * a {
        flat
    } else if a <= T * b {
        tall
    } else {
        slant
    }
}

#[derive(Clone, Default)]
pub(crate) struct Fits {
    pub w: usize,
    pub h: usize,
    maps: Vec<u8>,
    pub busy: Vec<u32>,
}

impl Fits {
    pub fn set(&mut self, e: &Edges, least: f32) {
        let (w, h) = (e.w & !1, e.h);
        (self.w, self.h) = (w, h);
        self.maps.resize(8 * w * h, 0);
        self.busy.clear();
        let mut rows: [Vec<u8>; 3] = std::array::from_fn(|_| vec![0; w]);
        let mut own = vec![0u8; w];
        let (mut wide, mut split) = (vec![0u8; w], vec![0u8; w]);
        for y in 0..h {
            let next = &mut rows[2];
            mark(&mut own, &e.u[y * e.w..][..w], &e.v[y * e.w..][..w], least * least);
            self.busy.push(own.iter().map(|b| u32::from(*b != 0)).sum());
            join(&mut next[1..w - 1], &own[..w - 2], &own[1..w - 1], &own[2..]);
            if y > 1 {
                join(&mut wide, &rows[0], &rows[1], &rows[2]);
                let (even, odd) = split.split_at_mut(w / 2);
                for ((two, a), b) in wide.as_chunks::<2>().0.iter().zip(even).zip(odd) {
                    (*a, *b) = (two[0], two[1]);
                }
                for p in 0..8u32 {
                    let (same, near) = (1u8 << p, 1u8 << ((p + 1) & 7) | 1u8 << ((p + 7) & 7) | 1u8 << p);
                    grade(&mut self.maps[(p as usize * h + y - 1) * w..][..w], &split, same, near);
                }
            }
            rows.rotate_left(1);
        }
    }

    pub fn at(&self, part: u8, x: usize, y: usize) -> u8 {
        self.maps[(usize::from(part) * self.h + y) * self.w + (x >> 1) + (x & 1) * (self.w / 2)]
    }

    pub fn row(&self, part: u8, y: usize, odd: bool) -> &[u8] {
        &self.maps[(usize::from(part) * self.h + y) * self.w + if odd { self.w / 2 } else { 0 }..][..self.w / 2]
    }
}
