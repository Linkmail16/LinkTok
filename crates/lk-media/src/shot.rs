#[cfg(any(windows, test))]
use crate::frame::Pixels;
use crate::frame::{Frame, Nv12};
use crate::player::Player;
use std::sync::Arc;

pub(crate) type Want = Box<dyn FnOnce(Shot) + Send>;

pub struct Shot(pub(crate) Arc<Frame>);

impl Player {
    pub fn shot(&self, want: impl FnOnce(Shot) + Send + 'static) {
        self.want(Box::new(want));
    }
}

impl Shot {
    pub fn picture(&self, short: usize) -> Result<(usize, usize, Vec<u8>), String> {
        #[cfg(windows)]
        if let Pixels::Gpu { gpu, texture, slice, .. } = &self.0.pixels {
            thread_local!(static KEEP: std::cell::RefCell<Option<windows::Win32::Graphics::Direct3D11::ID3D11Texture2D>> = const { std::cell::RefCell::new(None) });
            let copy = KEEP.with_borrow_mut(|keep| gpu.read_back(texture, *slice, keep)).map_err(|e| e.to_string())?;
            return Ok(small(&self.0, &copy, short));
        }
        let copy = self.0.to_cpu()?;
        Ok(small(&self.0, self.0.plain(&copy).ok_or("cuadro sin datos")?, short))
    }
}

fn small(f: &Frame, n: &Nv12, short: usize) -> (usize, usize, Vec<u8>) {
    let (sw, sh) = (f.width as usize, f.height as usize);
    let k = (short as f32 / sw.min(sh).max(1) as f32).min(1.0);
    let (w, h) = (((sw as f32 * k) as usize & !1).max(2), ((sh as f32 * k) as usize & !1).max(2));
    let (fx, fy) = (f.x as usize, f.y as usize);
    let cols: Vec<(usize, usize)> = (0..w).map(|x| (fx + x * sw / w, fx + ((x + 1) * sw / w).max(x * sw / w + 1))).collect();
    let m = f.color.to_rgb();
    let (ow, oh) = if f.rotation % 180 == 90 { (h, w) } else { (w, h) };
    let mut rgb = vec![0u8; ow * oh * 3];
    let mut sums = vec![0u32; w];
    for y in 0..h {
        let (y0, y1) = (y * sh / h, ((y + 1) * sh / h).max(y * sh / h + 1));
        sums.fill(0);
        for sy in y0..y1 {
            let row = &n.data[(fy + sy) * n.stride..][..n.stride];
            if sw == 2 * w {
                for (s, two) in sums.iter_mut().zip(row[fx..].as_chunks::<2>().0) {
                    *s += u32::from(two[0]) + u32::from(two[1]);
                }
                continue;
            }
            for (s, (a, b)) in sums.iter_mut().zip(&cols) {
                *s += row[*a..*b].iter().map(|v| u32::from(*v)).sum::<u32>();
            }
        }
        let chroma = &n.data[(n.height + (fy + (y0 + y1) / 2) / 2) * n.stride..][..n.stride];
        for (x, (s, (a, b))) in sums.iter().zip(&cols).enumerate() {
            let l = *s as f32 / (((y1 - y0) * (b - a)) as f32 * 255.0);
            let c = ((a + b) / 2) & !1;
            let (u, v) = (f32::from(chroma[c]) / 255.0, f32::from(chroma[c + 1]) / 255.0);
            let (ox, oy) = match f.rotation {
                90 => (h - 1 - y, x),
                180 => (w - 1 - x, h - 1 - y),
                270 => (y, w - 1 - x),
                _ => (x, y),
            };
            let screen = f.color.to_screen(m.map(|r| r[0] * l + r[1] * u + r[2] * v + r[3]));
            for (o, c) in rgb[(oy * ow + ox) * 3..].iter_mut().zip(screen) {
                *o = (c * 255.0 + 0.5) as u8;
            }
        }
    }
    (ow, oh, rgb)
}

#[cfg(all(test, windows))]
mod tests {
    use super::*;
    use crate::frame::Color;

    #[test]
    fn reduce_gira_y_convierte() {
        let (w, h, stride) = (8usize, 4usize, 10usize);
        let mut data = vec![0u8; stride * h * 3 / 2];
        for y in 0..h {
            for x in 0..w {
                data[y * stride + x] = if x < 4 { 235 } else { 63 };
            }
        }
        for y in 0..h / 2 {
            for x in 0..w / 2 {
                let c = if x < 2 { [128, 128] } else { [102, 240] };
                data[(h + y) * stride + 2 * x..][..2].copy_from_slice(&c);
            }
        }
        let frame = |rotation| Frame {
            id: 0,
            pts: 0,
            pixels: Pixels::Cpu(Nv12 { data: data.clone(), stride, height: h }),
            x: 0,
            y: 0,
            width: w as u32,
            height: h as u32,
            color: Color::new(1, false, 1080),
            rotation,
            notes: Vec::new(),
            hardware: false,
        };
        let at = |p: &(usize, usize, Vec<u8>), x: usize, y: usize| [0, 1, 2].map(|c| p.2[(y * p.0 + x) * 3 + c]);
        let p = Shot(Arc::new(frame(0))).picture(2).unwrap();
        assert_eq!((p.0, p.1), (4, 2));
        assert_eq!((at(&p, 0, 0), at(&p, 3, 1)), ([255; 3], [255, 1, 0]));
        let p = Shot(Arc::new(frame(90))).picture(2).unwrap();
        assert_eq!((p.0, p.1), (2, 4));
        assert_eq!((at(&p, 0, 0), at(&p, 1, 3)), ([255; 3], [255, 1, 0]));
        assert_eq!(Shot(Arc::new(frame(0))).picture(99).map(|p| (p.0, p.1)), Ok((8, 4)));
    }
}
