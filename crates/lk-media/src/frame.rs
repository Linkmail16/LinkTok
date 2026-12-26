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
pub(crate) struct Color {
    pub matrix: Matrix,
    pub full: bool,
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
        Self { matrix, full }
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
}
