use crate::demux::{self, Demux, Track, VideoInfo};
use crate::os::{self, AudioDecoder};
use crate::source::Source;
use crate::stretch::Pcm;
use std::sync::Arc;
use std::sync::atomic::AtomicBool;

fn open(path: &str) -> Result<Box<dyn Demux>, String> {
    os::init_thread();
    let source = Source::open_file(path.as_ref()).map_err(|e| format!("{e:?}"))?;
    demux::open(Arc::new(source), false, &AtomicBool::new(false)).map_err(|e| format!("{e:?}"))
}

pub fn video(path: &str, copy: bool, mut each: impl FnMut(i64, u32, u32, &[u8])) -> Result<(), String> {
    let stop = AtomicBool::new(false);
    let mut d = open(path)?;
    let info = d.video().cloned().ok_or("sin video")?;
    let mut decoder = os::video_decoder(&VideoInfo { rotation: 0, ..info })?;
    let (mut out, mut img) = (Vec::new(), Vec::new());
    loop {
        let packet = d.next(Track::Video, &stop).map_err(|e| format!("{e:?}"))?;
        let end = packet.is_none();
        match packet {
            Some(p) => decoder.send(&p.data, p.pts, p.key, &mut out)?,
            None => decoder.drain(&mut out)?,
        }
        for f in out.drain(..) {
            img.clear();
            if copy {
                let copy = f.to_cpu()?;
                let Some(n) = f.plain(&copy) else { continue };
                let (x, y, w, h) = (f.x as usize, f.y as usize, f.width as usize, f.height as usize);
                for row in (y..y + h).chain(n.height + y / 2..n.height + (y + h) / 2) {
                    let at = row * n.stride + x;
                    img.extend_from_slice(&n.data[at..at + w]);
                }
            }
            each(f.pts, f.width, f.height, &img);
        }
        if end {
            return Ok(());
        }
    }
}

pub fn sound(path: &str) -> Result<(u32, Vec<[f32; 2]>), String> {
    let stop = AtomicBool::new(false);
    let mut d = open(path)?;
    let codec = d.audio().cloned().ok_or("sin sonido")?;
    let mut decoder = AudioDecoder::new(&codec)?;
    let (mut sounds, mut pcm) = (Vec::new(), Pcm::default());
    while let Some(p) = d.next(Track::Audio, &stop).map_err(|e| format!("{e:?}"))? {
        decoder.send(&p.data, p.pts, &mut sounds)?;
        for s in sounds.drain(..) {
            if pcm.rate == 0 {
                pcm.rate = s.rate;
                pcm.restart(0);
            }
            pcm.push(pcm.index(s.pts), &s.data, i64::MAX);
        }
    }
    let mut out = Vec::new();
    pcm.copy(0, pcm.end() as usize, &mut out);
    Ok((pcm.rate, out))
}

pub fn gpu_name() -> String {
    os::gpu_name()
}

pub fn gpu() -> impl Sized {
    os::warm_up()
}
