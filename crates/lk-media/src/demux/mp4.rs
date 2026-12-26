use super::*;
use crate::mp4fix::u32_at;

struct Sample {
    offset: u64,
    pts: i64,
    size: u32,
    key: bool,
}

struct TrackData {
    scale: u32,
    samples: Vec<Sample>,
    keys: Vec<u32>,
    end: i64,
    next: usize,
}

impl TrackData {
    fn us(&self, t: i64) -> i64 {
        (t as i128 * 1_000_000 + self.scale as i128 / 2).div_euclid(self.scale as i128) as i64
    }
}

pub(super) struct Mp4 {
    source: Arc<Source>,
    video: Option<(VideoInfo, TrackData)>,
    audio: Option<(AudioCodec, TrackData)>,
    duration: i64,
}

type Atom<'a> = (&'a [u8; 4], &'a [u8]);

fn atoms(mut d: &[u8]) -> impl Iterator<Item = Atom<'_>> {
    std::iter::from_fn(move || {
        let mut n = u32_at(d, 0) as usize;
        let kind: &[u8; 4] = d.get(4..8)?.try_into().ok()?;
        let mut head = 8;
        if n == 1 {
            n = u64::from_be_bytes(d.get(8..16)?.try_into().ok()?).try_into().ok()?;
            head = 16;
        } else if n == 0 {
            n = d.len();
        }
        if n < head {
            return None;
        }
        let body = d.get(head..n.min(d.len()))?;
        d = &d[n.min(d.len())..];
        Some((kind, body))
    })
}

fn find<'a>(d: &'a [u8], path: &[&[u8; 4]]) -> Option<&'a [u8]> {
    path.iter().try_fold(d, |d, name| atoms(d).find(|(k, _)| k == name).map(|(_, b)| b))
}

fn u64_at(d: &[u8], i: usize) -> u64 {
    (u32_at(d, i) as u64) << 32 | u32_at(d, i + 4) as u64
}

fn u16_at(d: &[u8], i: usize) -> u16 {
    d.get(i..i + 2).map_or(0, |b| u16::from_be_bytes([b[0], b[1]]))
}

fn table(d: Option<&[u8]>, size: usize) -> impl Iterator<Item = &[u8]> {
    let d = d.unwrap_or(&[]);
    let n = u32_at(d, 4) as usize;
    d.get(8..).unwrap_or(&[]).chunks_exact(size).take(n)
}

fn samples(stbl: &[u8]) -> (Vec<Sample>, Vec<u32>, i64) {
    let part = |name: &[u8; 4]| find(stbl, &[name]);
    let sizes = part(b"stsz").unwrap_or(&[]);
    let fixed = u32_at(sizes, 4);
    let count = (u32_at(sizes, 8) as usize).min(if fixed > 0 { 50_000_000 } else { sizes.len().saturating_sub(12) / 4 });
    let chunks: Vec<u64> = if let Some(d) = part(b"stco") {
        table(Some(d), 4).map(|e| u32_at(e, 0) as u64).collect()
    } else {
        table(part(b"co64"), 8).map(|e| u64_at(e, 0)).collect()
    };
    let runs: Vec<(u32, u32)> = table(part(b"stsc"), 12).map(|e| (u32_at(e, 0), u32_at(e, 4))).collect();

    let mut out: Vec<Sample> = Vec::with_capacity(count.min(1_000_000));
    'all: for (r, &(first, per)) in runs.iter().enumerate() {
        let until = runs.get(r + 1).map_or(chunks.len() as u32 + 1, |n| n.0);
        for chunk in first..until {
            let Some(&at) = chunks.get((chunk as usize).wrapping_sub(1)) else { break 'all };
            let mut offset = at;
            for _ in 0..per {
                if out.len() >= count {
                    break 'all;
                }
                let size = if fixed > 0 { fixed } else { u32_at(sizes, 12 + out.len() * 4) };
                out.push(Sample { offset, pts: 0, size, key: true });
                offset += size as u64;
            }
        }
    }
    let mut dts = 0i64;
    let mut i = 0;
    for e in table(part(b"stts"), 8) {
        let (n, delta) = (u32_at(e, 0), u32_at(e, 4));
        for _ in 0..n {
            let Some(s) = out.get_mut(i) else { break };
            s.pts = dts;
            dts += delta as i64;
            i += 1;
        }
    }
    let mut i = 0;
    for e in table(part(b"ctts"), 8) {
        let (n, shift) = (u32_at(e, 0), u32_at(e, 4) as i32);
        for _ in 0..n {
            let Some(s) = out.get_mut(i) else { break };
            s.pts += shift as i64;
            i += 1;
        }
    }
    let mut keys = Vec::new();
    if let Some(d) = part(b"stss") {
        out.iter_mut().for_each(|s| s.key = false);
        for e in table(Some(d), 4) {
            let k = u32_at(e, 0).wrapping_sub(1);
            if let Some(s) = out.get_mut(k as usize) {
                s.key = true;
                keys.push(k);
            }
        }
    }
    let mut end = 0;
    let mut i = 0;
    for e in table(part(b"stts"), 8) {
        let (n, delta) = (u32_at(e, 0) as usize, u32_at(e, 4) as i64);
        let run = out.get(i..(i + n).min(out.len())).unwrap_or(&[]);
        end = run.iter().map(|s| s.pts + delta).fold(end, i64::max);
        i += n;
    }
    (out, keys, end)
}

fn edits(trak: &[u8], movie_scale: u32, scale: u32) -> (i64, Option<i64>) {
    let Some(d) = find(trak, &[b"edts", b"elst"]) else { return (0, None) };
    let long = d.first() == Some(&1);
    let mut wait = 0i64;
    for e in table(Some(d), if long { 20 } else { 12 }) {
        let (len, from) = if long { (u64_at(e, 0) as i64, u64_at(e, 8) as i64) } else { (u32_at(e, 0) as i64, u32_at(e, 4) as i32 as i64) };
        let len = (len as i128 * scale as i128 / movie_scale.max(1) as i128) as i64;
        if from < 0 {
            wait += len;
        } else {
            return (wait - from, (len > 0).then_some(wait + len));
        }
    }
    (wait, None)
}

fn rotation(tkhd: &[u8]) -> u16 {
    let m = if tkhd.first() == Some(&1) { 52 } else { 40 };
    let one = |i: usize| (u32_at(tkhd, m + i * 4) as i32).signum();
    match (one(0), one(1), one(3), one(4)) {
        (0, 1, -1, 0) => 90,
        (-1, 0, 0, -1) => 180,
        (0, -1, 1, 0) => 270,
        _ => 0,
    }
}

fn sound_config(entry: &[u8]) -> Option<AudioCodec> {
    let at = entry.windows(4).position(|w| w == b"esds")? + 8;
    let (mut kind, mut p) = (0, at);
    let length = |p: &mut usize| {
        let mut n = 0usize;
        while let Some(b) = entry.get(*p) {
            *p += 1;
            n = n << 7 | (b & 0x7f) as usize;
            if b & 0x80 == 0 {
                break;
            }
        }
        n
    };
    while let Some(&tag) = entry.get(p) {
        p += 1;
        let n = length(&mut p);
        match tag {
            0x03 => {
                let flags = *entry.get(p + 2)?;
                p += 3;
                p += if flags & 0x80 != 0 { 2 } else { 0 };
                p += if flags & 0x40 != 0 { 1 + *entry.get(p)? as usize } else { 0 };
                p += if flags & 0x20 != 0 { 2 } else { 0 };
            }
            0x04 => {
                kind = *entry.get(p)?;
                if matches!(kind, 0x69 | 0x6b) {
                    break;
                }
                p += 13;
            }
            0x05 => return Some(AudioCodec::Aac(entry.get(p..p + n)?.into())),
            _ => break,
        }
    }
    matches!(kind, 0x69 | 0x6b).then(|| AudioCodec::Mp3 { rate: u32_at(entry, 24) >> 16, channels: u16_at(entry, 16).clamp(1, 2) })
}

impl Mp4 {
    pub fn open(source: Arc<Source>, stop: &AtomicBool) -> Result<Self, OpenError> {
        let mut at = 0u64;
        let moov = loop {
            let Some(head) = source.read_exact(at, 8, stop)? else {
                return Err(OpenError::Format("El video no tiene cabecera".into()));
            };
            let mut n = u32_at(&head, 0) as u64;
            let mut skip = 8;
            if n == 1 {
                let long = source.read_exact(at + 8, 8, stop)?.unwrap_or_else(|| vec![0; 8]);
                n = u64_at(&long, 0);
                skip = 16;
            } else if n == 0 {
                n = source.len().unwrap_or(0).saturating_sub(at);
            }
            if n < skip {
                return Err(OpenError::Format("El video está dañado".into()));
            }
            if &head[4..8] == b"moov" {
                if n > 64 * 1024 * 1024 {
                    return Err(OpenError::Format("El video está dañado".into()));
                }
                break source
                    .read_exact(at + skip, (n - skip) as usize, stop)?
                    .ok_or_else(|| OpenError::Format("El video está incompleto".into()))?;
            }
            at = at.saturating_add(n);
        };
        let mvhd = find(&moov, &[b"mvhd"]).unwrap_or(&[]);
        let long = mvhd.first() == Some(&1);
        let movie_scale = u32_at(mvhd, if long { 20 } else { 12 });

        let mut me = Mp4 { source, video: None, audio: None, duration: 0 };
        for (_, trak) in atoms(&moov).filter(|(k, _)| *k == b"trak") {
            let Some(mdia) = find(trak, &[b"mdia"]) else { continue };
            let mdhd = find(mdia, &[b"mdhd"]).unwrap_or(&[]);
            let scale = u32_at(mdhd, if mdhd.first() == Some(&1) { 20 } else { 12 });
            let handler = find(mdia, &[b"hdlr"]).and_then(|h| h.get(8..12)).unwrap_or(&[]);
            let Some(stbl) = find(mdia, &[b"minf", b"stbl"]).filter(|_| scale > 0) else { continue };
            let Some((kind, entry)) = find(stbl, &[b"stsd"]).and_then(|d| atoms(d.get(8..)?).next()) else { continue };
            let load = || {
                let (mut list, keys, mut end) = samples(stbl);
                let (shift, limit) = edits(trak, movie_scale, scale);
                list.iter_mut().for_each(|s| s.pts += shift);
                end += shift;
                if let Some(limit) = limit.filter(|l| *l < end) {
                    end = limit;
                }
                TrackData { scale, samples: list, keys, end, next: 0 }
            };
            if handler == b"vide" && me.video.is_none() {
                let inner = entry.get(78..).unwrap_or(&[]);
                let (codec, name) = match kind {
                    b"avc1" | b"avc3" => (VideoCodec::H264, b"avcC"),
                    b"hvc1" | b"hev1" => (VideoCodec::Hevc, b"hvcC"),
                    _ => continue,
                };
                let Some(config) = find(inner, &[name]) else { continue };
                let rotation = find(trak, &[b"tkhd"]).map_or(0, rotation);
                let data = load();
                if !data.samples.is_empty() {
                    me.video = Some((VideoInfo { codec, config: config.into(), rotation }, data));
                }
            } else if handler == b"soun" && me.audio.is_none() {
                let config = match kind {
                    b"mp4a" => sound_config(entry),
                    b".mp3" => Some(AudioCodec::Mp3 { rate: u32_at(entry, 24) >> 16, channels: u16_at(entry, 16).clamp(1, 2) }),
                    _ => None,
                };
                let Some(config) = config else { continue };
                let data = load();
                if !data.samples.is_empty() {
                    me.audio = Some((config, data));
                }
            }
        }
        let ends = [me.video.as_ref().map(|(_, t)| t.us(t.end)), me.audio.as_ref().map(|(_, t)| t.us(t.end))];
        me.duration = ends.into_iter().flatten().max().unwrap_or(0);
        if me.duration <= 0 {
            return Err(OpenError::Format("Este formato de video no se puede reproducir aquí".into()));
        }
        Ok(me)
    }
}

impl Demux for Mp4 {
    fn video(&self) -> Option<&VideoInfo> {
        self.video.as_ref().map(|(i, _)| i)
    }

    fn audio(&self) -> Option<&AudioCodec> {
        self.audio.as_ref().map(|(i, _)| i)
    }

    fn duration(&self) -> i64 {
        self.duration
    }

    fn next(&mut self, track: Track, stop: &AtomicBool) -> Result<Option<Packet>, ReadError> {
        let t = match track {
            Track::Video => self.video.as_mut().map(|(_, t)| t),
            Track::Audio => self.audio.as_mut().map(|(_, t)| t),
        };
        let Some(t) = t else { return Ok(None) };
        let Some(s) = t.samples.get(t.next) else { return Ok(None) };
        let Some(data) = self.source.read_exact(s.offset, s.size as usize, stop)? else { return Ok(None) };
        let packet = Packet { pts: t.us(s.pts), key: s.key, data, config: None };
        t.next += 1;
        Ok(Some(packet))
    }

    fn gather(&self, us: i64, stop: &AtomicBool) -> Result<(), ReadError> {
        let tracks = [self.video.as_ref().map(|(_, t)| t), self.audio.as_ref().map(|(_, t)| t)];
        for t in tracks.into_iter().flatten() {
            let Some(first) = t.samples.get(t.next) else { continue };
            let until = first.pts + (us as i128 * t.scale as i128 / 1_000_000) as i64;
            for s in t.samples[t.next..].iter().take_while(|s| s.pts <= until) {
                self.source.wait(s.offset, s.size as u64, stop)?;
            }
        }
        Ok(())
    }

    fn seek(&mut self, track: Track, at: i64, _: &AtomicBool) -> Result<(), ReadError> {
        if let Some((_, t)) = self.video.as_mut().filter(|_| track == Track::Video) {
            let to = at as i128 * t.scale as i128 / 1_000_000;
            let before = |i: u32| t.samples[i as usize].pts as i128 <= to;
            t.next = if t.keys.is_empty() {
                t.samples.partition_point(|s| s.pts as i128 <= to).saturating_sub(1)
            } else {
                let n = t.keys.partition_point(|k| before(*k));
                t.keys[n.saturating_sub(1)] as usize
            };
        }
        if let Some((_, t)) = self.audio.as_mut().filter(|_| track == Track::Audio) {
            let to = at as i128 * t.scale as i128 / 1_000_000;
            t.next = t.samples.partition_point(|s| (s.pts as i128) <= to).saturating_sub(4);
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn giro() {
        let mut d = vec![0u8; 84];
        let mut set = |i: usize, v: i32| d[40 + i * 4..44 + i * 4].copy_from_slice(&v.to_be_bytes());
        set(1, 0x10000);
        set(3, -0x10000);
        assert_eq!(rotation(&d), 90);
    }
}
