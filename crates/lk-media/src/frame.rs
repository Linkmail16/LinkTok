#[cfg(windows)]
use crate::gpu::Gpu;
#[cfg(windows)]
use std::sync::Arc;
#[cfg(windows)]
use windows::Win32::Graphics::Direct3D11::ID3D11Texture2D;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum Matrix {
    Bt601,
    Bt709,
    Bt2020,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum Curve {
    Normal,
    Hlg,
    Pq,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) struct Color {
    pub matrix: Matrix,
    pub full: bool,
    pub curve: Curve,
}

impl Color {
    pub fn new(code: u8, full: bool, height: u32) -> Self {
        let matrix = match code {
            1 => Matrix::Bt709,
            4..=7 => Matrix::Bt601,
            9 | 10 => Matrix::Bt2020,
            _ if height > 576 => Matrix::Bt709,
            _ => Matrix::Bt601,
        };
        Self { matrix, full, curve: Curve::Normal }
    }

    pub fn with_curve(mut self, code: u8) -> Self {
        self.curve = match code {
            18 if self.matrix == Matrix::Bt2020 => Curve::Hlg,
            16 if self.matrix == Matrix::Bt2020 => Curve::Pq,
            _ => Curve::Normal,
        };
        self
    }

    pub fn to_screen(self, rgb: [f32; 3]) -> [f32; 3] {
        let e = rgb.map(|v| v.clamp(0.0, 1.0));
        let (light, peak) = match self.curve {
            Curve::Normal => return rgb,
            Curve::Hlg => {
                let scene =
                    e.map(|v| if v <= 0.5 { v * v / 3.0 } else { (((v - 0.559_910_7) / 0.178_832_77).exp() + 0.284_668_92) / 12.0 });
                let y = scene[0] * 0.2627 + scene[1] * 0.678 + scene[2] * 0.0593;
                let k = 1000.0 / 203.0 * y.max(1e-6).powf(0.2);
                (scene.map(|v| v * k), 1000.0 / 203.0)
            }
            Curve::Pq => {
                let one = |v: f32| {
                    let p = v.powf(1.0 / 78.84375);
                    10000.0 / 203.0 * ((p - 0.8359375).max(0.0) / (18.851_563 - 18.6875 * p)).powf(1.0 / 0.159_301_76)
                };
                (e.map(one), 1000.0 / 203.0)
            }
        };
        let top = light[0].max(light[1]).max(light[2]);
        let k = (1.0 + top / (peak * peak)) / (1.0 + top);
        let [r, g, b] = light.map(|v| v * k);
        let row = |x: f32, y: f32, z: f32| (x * r + y * g + z * b).clamp(0.0, 1.0).powf(1.0 / 2.2);
        [row(1.660_491, -0.587_641, -0.072_85), row(-0.124_55, 1.1329, -0.008_349), row(-0.018_151, -0.100_579, 1.11873)]
    }

    pub fn to_rgb(self) -> [[f32; 4]; 3] {
        let (kr, kb) = match self.matrix {
            Matrix::Bt601 => (0.299, 0.114),
            Matrix::Bt709 => (0.2126, 0.0722),
            Matrix::Bt2020 => (0.2627, 0.0593),
        };
        let kg = 1.0 - kr - kb;
        let (ys, y0, cs) = if self.full { (1.0, 0.0, 1.0) } else { (255.0 / 219.0, 16.0 / 255.0, 255.0 / 224.0) };
        let (rv, bu) = (2.0 * (1.0 - kr) * cs, 2.0 * (1.0 - kb) * cs);
        let (gu, gv) = (-bu * kb / kg, -rv * kr / kg);
        let mid = 128.0 / 255.0;
        let row = |u: f64, v: f64| [ys as f32, u as f32, v as f32, (-ys * y0 - (u + v) * mid) as f32];
        [row(0.0, rv), row(gu, gv), row(bu, 0.0)]
    }
}

pub(crate) type Notes = Vec<Vec<u8>>;

pub(crate) struct Nv12 {
    pub data: Vec<u8>,
    pub stride: usize,
    pub height: usize,
}

pub(crate) enum Pixels {
    #[cfg(windows)]
    Gpu { gpu: Arc<Gpu>, texture: ID3D11Texture2D, slice: u32, _hold: Box<dyn Send + Sync> },
    #[cfg(windows)]
    Cpu(Nv12),
    #[cfg(not(windows))]
    Av(crate::os::Picture),
}

pub(crate) struct Frame {
    #[cfg_attr(not(windows), allow(dead_code))]
    pub id: u64,
    pub pts: i64,
    pub pixels: Pixels,
    pub x: u32,
    pub y: u32,
    pub width: u32,
    pub height: u32,
    pub color: Color,
    pub rotation: u16,
    pub notes: Notes,
    pub hardware: bool,
}

impl Frame {
    pub fn new_id() -> u64 {
        static NEXT: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(1);
        NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed)
    }

    pub fn size(&self) -> (u32, u32) {
        if self.rotation % 180 == 90 { (self.height, self.width) } else { (self.width, self.height) }
    }

    pub fn to_cpu(&self) -> Result<Option<Nv12>, String> {
        match &self.pixels {
            #[cfg(windows)]
            Pixels::Gpu { gpu, texture, slice, .. } => gpu.read_back(texture, *slice, &mut None).map(Some).map_err(|e| e.to_string()),
            #[cfg(windows)]
            Pixels::Cpu(_) => Ok(None),
            #[cfg(not(windows))]
            Pixels::Av(p) => p.nv12().map(Some),
        }
    }

    pub fn plain<'a>(&'a self, copy: &'a Option<Nv12>) -> Option<&'a Nv12> {
        match (copy, &self.pixels) {
            (Some(n), _) => Some(n),
            #[cfg(windows)]
            (None, Pixels::Cpu(n)) => Some(n),
            _ => None,
        }
    }
}

unsafe impl Send for Frame {}
unsafe impl Sync for Frame {}

#[cfg(windows)]
pub(crate) struct Slots {
    free: parking_lot::Mutex<Vec<u8>>,
}

#[cfg(windows)]
pub(crate) struct Slot {
    pub index: u8,
    slots: Arc<Slots>,
}

#[cfg(windows)]
impl Slots {
    pub fn new(n: u8) -> Arc<Self> {
        Arc::new(Self { free: parking_lot::Mutex::new((0..n).rev().collect()) })
    }

    pub fn take(self: &Arc<Self>) -> Option<Arc<Slot>> {
        let index = self.free.lock().pop()?;
        Some(Arc::new(Slot { index, slots: self.clone() }))
    }
}

#[cfg(windows)]
impl Drop for Slot {
    fn drop(&mut self) {
        self.slots.free.lock().push(self.index);
    }
}

pub(crate) struct Sound {
    pub pts: i64,
    pub rate: u32,
    pub data: Vec<f32>,
}

pub(crate) fn stereo(v: Vec<f32>, channels: usize) -> Vec<f32> {
    match channels {
        2 => v,
        1 => v.into_iter().flat_map(|s| [s, s]).collect(),
        n => v
            .chunks_exact(n)
            .flat_map(|c| {
                const K: f32 = std::f32::consts::FRAC_1_SQRT_2;
                let (mut l, mut r) = (c[0] + K * c[2], c[1] + K * c[2]);
                let back = if n >= 6 { 4 } else { 3 };
                if n > back + 1 {
                    l += K * c[back];
                    r += K * c[back + 1];
                }
                [l / (1.0 + 2.0 * K), r / (1.0 + 2.0 * K)]
            })
            .collect(),
    }
}

pub(crate) trait VideoDecoder: Send {
    fn send(&mut self, data: &[u8], pts: i64, key: bool, out: &mut Vec<Frame>) -> Result<(), String>;
    fn drain(&mut self, out: &mut Vec<Frame>) -> Result<(), String>;
    fn flush(&mut self);
    fn set_config(&mut self, config: &[u8]) -> Result<(), String>;
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn colores() {
        let apply = |c: Color, yuv: [f32; 3]| {
            c.to_rgb()
                .map(|r| ((r[0] * yuv[0] + r[1] * yuv[1] + r[2] * yuv[2]) / 255.0 + r[3]) * 255.0)
                .map(|v| v.round().clamp(0.0, 255.0) as i32)
        };
        let hd = Color::new(1, false, 1080);
        assert_eq!(apply(hd, [16.0, 128.0, 128.0]), [0, 0, 0]);
        assert_eq!(apply(hd, [235.0, 128.0, 128.0]), [255, 255, 255]);
        assert_eq!(apply(hd, [63.0, 102.0, 240.0]), [255, 1, 0]);
        assert_eq!(Color::new(2, false, 1024).matrix, Matrix::Bt709);
        assert_eq!(Color::new(2, false, 576).matrix, Matrix::Bt601);
        assert_eq!(Color::new(6, false, 1920).matrix, Matrix::Bt601);
    }

    #[test]
    fn hdr_a_pantalla_normal() {
        let screen = |c: Color, v: [f32; 3]| c.to_screen(v).map(|v| (v * 255.0).round() as i32);
        let hdr = Color::new(9, false, 2560);
        let (hlg, pq) = (hdr.with_curve(18), hdr.with_curve(16));
        assert_eq!((hlg.curve, pq.curve, hdr.with_curve(1).curve), (Curve::Hlg, Curve::Pq, Curve::Normal));
        assert_eq!(Color::new(1, false, 2560).with_curve(18).curve, Curve::Normal);
        assert_eq!(hdr.to_screen([0.3, 1.5, -0.2]), [0.3, 1.5, -0.2]);
        for c in [hlg, pq] {
            assert_eq!(screen(c, [0.0; 3]), [0; 3]);
            let mut last = 0;
            for i in 1..=20 {
                let [r, g, b] = screen(c, [i as f32 / 20.0; 3]);
                assert!(r >= last && (r - g).abs() <= 1 && (r - b).abs() <= 1, "{c:?} {i}: {r} {g} {b}");
                last = r;
            }
            assert_eq!(last, 255);
        }
        let (a, b) = (screen(hlg, [0.75; 3])[0], screen(pq, [0.5807; 3])[0]);
        assert!((a - b).abs() <= 2 && (185..=195).contains(&a), "{a} {b}");
    }
}
