mod flv;
mod mp3;
mod mp4;

use crate::source::{ReadError, Source};
use std::sync::Arc;
use std::sync::atomic::AtomicBool;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum VideoCodec {
    H264,
    Hevc,
}

#[derive(Clone, Debug)]
pub(crate) struct VideoInfo {
    pub codec: VideoCodec,
    pub config: Arc<[u8]>,
    pub rotation: u16,
}

#[derive(Clone, Debug, PartialEq)]
pub(crate) enum AudioCodec {
    Aac(Arc<[u8]>),
    Mp3 { rate: u32, channels: u16 },
}

pub(crate) struct Packet {
    pub pts: i64,
    pub key: bool,
    pub data: Vec<u8>,
    pub config: Option<Arc<[u8]>>,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum Track {
    Video,
    Audio,
}

#[derive(Debug, Clone, PartialEq)]
pub(crate) enum OpenError {
    Read(ReadError),
    Format(String),
}

impl From<ReadError> for OpenError {
    fn from(e: ReadError) -> Self {
        OpenError::Read(e)
    }
}

pub(crate) trait Demux: Send {
    fn video(&self) -> Option<&VideoInfo>;
    fn audio(&self) -> Option<&AudioCodec>;
    fn duration(&self) -> i64;
    fn next(&mut self, track: Track, stop: &AtomicBool) -> Result<Option<Packet>, ReadError>;
    fn seek(&mut self, track: Track, at: i64, stop: &AtomicBool) -> Result<(), ReadError>;
    fn gather(&self, _us: i64, _stop: &AtomicBool) -> Result<(), ReadError> {
        Ok(())
    }

    fn ignore(&mut self, _: Track) {}
    fn seekable(&self) -> bool {
        true
    }
}

pub(crate) fn open(source: Arc<Source>, live: bool, stop: &AtomicBool) -> Result<Box<dyn Demux>, OpenError> {
    if live {
        return Ok(Box::new(flv::Flv::open(source, stop)?));
    }
    let head = source.read_exact(0, 12, stop)?.ok_or_else(|| OpenError::Format("El archivo está vacío".into()))?;
    match &head[4..8] {
        b"ftyp" | b"moov" | b"mdat" | b"free" | b"wide" | b"skip" | b"pnot" => return Ok(Box::new(mp4::Mp4::open(source, stop)?)),
        _ => {}
    }
    if head.starts_with(b"FLV") {
        return Ok(Box::new(flv::Flv::open(source, stop)?));
    }
    if head.starts_with(b"ID3") || (head[0] == 0xff && head[1] & 0xe0 == 0xe0) {
        return Ok(Box::new(mp3::Mp3::open(source, stop)?));
    }
    Err(OpenError::Format("Formato desconocido".into()))
}

pub(crate) fn parse_asc(asc: &[u8]) -> Option<(u32, u16)> {
    const RATES: [u32; 13] = [96000, 88200, 64000, 48000, 44100, 32000, 24000, 22050, 16000, 12000, 11025, 8000, 7350];
    let mut r = crate::bits::Bits::new(asc);
    let mut kind = r.u(5);
    if kind == 31 {
        kind = 32 + r.u(6);
    }
    let rate = |r: &mut crate::bits::Bits| {
        let i = r.u(4) as usize;
        if i == 15 { Some(r.u(24)) } else { RATES.get(i).copied() }
    };
    let mut hz = rate(&mut r)?;
    let mut channels = match r.u(4) {
        7 => 8,
        n => n as u16,
    };
    if kind == 5 || kind == 29 {
        hz = rate(&mut r)?;
        if kind == 29 {
            channels = 2;
        }
    }
    (hz > 0).then_some((hz, channels.max(1)))
}

#[cfg(test)]
mod tests {
    use super::*;

    struct Dice(u64);
    impl Dice {
        fn roll(&mut self, n: usize) -> usize {
            self.0 = self.0.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
            (self.0 >> 33) as usize % n
        }
    }

    #[test]
    fn archivos_rotos() {
        let whole: [&[u8]; 4] = [
            include_bytes!("../../tests/datos/clip.mp4"),
            include_bytes!("../../tests/datos/clip_alfinal.mp4"),
            include_bytes!("../../tests/datos/clip.flv"),
            include_bytes!("../../tests/datos/60fps.moov"),
        ];
        let stop = AtomicBool::new(false);
        let mut dice = Dice(7);
        let mut opened = 0;
        for i in 0..4000 {
            let mut d = whole[i % 4].to_vec();
            let span = if i % 3 == 0 { d.len() } else { d.len().min(9000) };
            let from = if i % 4 == 1 && i % 3 != 0 { d.len() - span } else { 0 };
            for _ in 0..1 + dice.roll(6) {
                let at = from + dice.roll(span);
                d[at] = if dice.roll(3) == 0 { 0xff } else { dice.roll(256) as u8 };
            }
            if dice.roll(10) == 0 {
                d.truncate(dice.roll(d.len()) + 1);
            }
            let Ok(mut demux) = open(Arc::new(Source::Memory(d)), false, &stop) else { continue };
            opened += 1;
            for track in [Track::Video, Track::Audio] {
                for _ in 0..400 {
                    if !matches!(demux.next(track, &stop), Ok(Some(_))) {
                        break;
                    }
                }
                let _ = demux.seek(track, 3_000_000, &stop);
                let _ = demux.next(track, &stop);
            }
        }
        assert!(opened > 1000, "{opened}");
    }

    #[test]
    fn config_de_audio() {
        assert_eq!(parse_asc(&[0x12, 0x10]), Some((44100, 2)));
        assert_eq!(parse_asc(&[0xeb, 0x8a, 0x08, 0x00]), Some((44100, 2)));
        assert_eq!(parse_asc(&[0x2b, 0x92, 0x08, 0x00]), Some((44100, 2)));
        assert_eq!(parse_asc(&[0x15, 0x88]), Some((8000, 1)));
    }
}
