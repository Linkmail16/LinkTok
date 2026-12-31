use crate::demux::{self, Track};
use crate::frame::Frame;
use crate::media::Media;
use crate::os;
use crate::player::{Input, open_input};
use std::sync::atomic::AtomicBool;

#[derive(Clone, Debug, PartialEq)]
pub struct Still {
    pub width: u32,
    pub height: u32,
    pub rgba: Vec<u8>,
    pub video_size: (u32, u32),
    pub duration: i64,
}

impl Media {
    pub fn peek(&self, input: Input, max_side: u32, done: impl FnOnce(Result<Still, String>) + Send + 'static) {
        let media = self.clone();
        let made = std::thread::Builder::new().name("portada".into()).stack_size(1 << 20).spawn(move || {
            let still = media.first_frame(&input, max_side);
            done(still);
            (media.0.wake)();
        });
        if let Err(e) = made {
            log::error!("no se pudo sacar la portada: {e}");
        }
    }

    pub fn first_frame(&self, input: &Input, max_side: u32) -> Result<Still, String> {
        os::init_thread();
        let stop = AtomicBool::new(false);
        let source = open_input(&self.0, input).map_err(|e| format!("{e:?}"))?;
        let mut demux = demux::open(source, false, &stop).map_err(|e| match e {
            demux::OpenError::Format(m) => m,
            demux::OpenError::Read(e) => format!("{e:?}"),
        })?;
        let info = demux.video().cloned().ok_or("No tiene video")?;
        let mut decoder = os::video_decoder(&info)?;
        let mut out: Vec<Frame> = Vec::new();
        while out.is_empty() {
            match demux.next(Track::Video, &stop).map_err(|e| format!("{e:?}"))? {
                Some(p) => decoder.send(&p.data, p.pts, p.key, &mut out)?,
                None => {
                    decoder.drain(&mut out)?;
                    break;
                }
            }
        }
        let frame = out.first().ok_or("No se pudo sacar una imagen del video")?;
        let (width, height, rgba) = to_rgba(frame, max_side)?;
        Ok(Still { width, height, rgba, video_size: frame.size(), duration: demux.duration() / 1000 })
    }
}

pub(crate) fn to_rgba(frame: &Frame, max_side: u32) -> Result<(u32, u32, Vec<u8>), String> {
    let copy = frame.to_cpu()?;
    let n = frame.plain(&copy).ok_or("cuadro sin datos")?;
    let (sw, sh) = (frame.width as usize, frame.height as usize);
    let side = sw.max(sh);
    let limit = if max_side == 0 { side } else { side.min(max_side as usize) };
    let (w, h) = ((sw * limit / side).max(1), (sh * limit / side).max(1));
    let k = frame.color.to_rgb();
    let (fx, fy) = (frame.x as usize, frame.y as usize);
    let luma = |x: usize, y: usize| n.data[(fy + y) * n.stride + fx + x] as f32;
    let chroma = |x: usize, y: usize| {
        let i = (n.height + (fy + y) / 2) * n.stride + ((fx + x) & !1);
        (n.data[i] as f32, n.data[i + 1] as f32)
    };
    let (ow, oh) = if frame.rotation % 180 == 90 { (h, w) } else { (w, h) };
    let mut rgba = vec![255u8; ow * oh * 4];
    for y in 0..h {
        let (y0, y1) = (y * sh / h, ((y + 1) * sh / h).max(y * sh / h + 1));
        for x in 0..w {
            let (x0, x1) = (x * sw / w, ((x + 1) * sw / w).max(x * sw / w + 1));
            let (mut l, mut u, mut v) = (0.0, 0.0, 0.0);
            for sy in y0..y1 {
                for sx in x0..x1 {
                    let c = chroma(sx, sy);
                    (l, u, v) = (l + luma(sx, sy), u + c.0, v + c.1);
                }
            }
            let area = ((y1 - y0) * (x1 - x0)) as f32 * 255.0;
            let (ox, oy) = match frame.rotation {
                90 => (h - 1 - y, x),
                180 => (w - 1 - x, h - 1 - y),
                270 => (y, w - 1 - x),
                _ => (x, y),
            };
            let screen = frame.color.to_screen(k.map(|r| (r[0] * l + r[1] * u + r[2] * v) / area + r[3]));
            for (o, c) in rgba[(oy * ow + ox) * 4..].iter_mut().zip(screen) {
                *o = (c * 255.0 + 0.5) as u8;
            }
        }
    }
    Ok((ow as u32, oh as u32, rgba))
}
