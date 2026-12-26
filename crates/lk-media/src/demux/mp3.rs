use super::*;
use crate::mp4fix::u32_at;

pub(super) struct Mp3 {
    source: Arc<Source>,
    codec: AudioCodec,
    rate: u32,
    first: u64,
    at: u64,
    done: i64,
    delay: i64,
    duration: i64,
    buf: Vec<u8>,
    buf_at: u64,
}

struct Frame {
    size: usize,
    samples: i64,
    rate: u32,
    channels: u16,
    bitrate: u32,
}

fn header(h: u32) -> Option<Frame> {
    const V1: [u32; 15] = [0, 32, 40, 48, 56, 64, 80, 96, 112, 128, 160, 192, 224, 256, 320];
    const V2: [u32; 15] = [0, 8, 16, 24, 32, 40, 48, 56, 64, 80, 96, 112, 128, 144, 160];
    let (version, layer) = (h >> 19 & 3, h >> 17 & 3);
    if h >> 21 != 0x7ff || version == 1 || layer != 1 {
        return None;
    }
    let (b, r) = ((h >> 12 & 15) as usize, (h >> 10 & 3) as usize);
    if b == 0 || b == 15 || r == 3 {
        return None;
    }
    let one = version == 3;
    let rate = [44100, 48000, 32000][r]
        >> if one {
            0
        } else if version == 2 {
            1
        } else {
            2
        };
    let bitrate = if one { V1[b] } else { V2[b] } * 1000;
    let samples = if one { 1152 } else { 576 };
    let size = samples / 8 * bitrate / rate + (h >> 9 & 1);
    Some(Frame { size: size as usize, samples: samples as i64, rate, channels: if h >> 6 & 3 == 3 { 1 } else { 2 }, bitrate })
}

impl Mp3 {
    pub fn open(source: Arc<Source>, stop: &AtomicBool) -> Result<Self, OpenError> {
        let head = source.read_exact(0, 10, stop)?.unwrap_or_default();
        let mut at = 0u64;
        if head.starts_with(b"ID3") {
            let n = head[6..10].iter().fold(0u64, |v, b| v << 7 | (b & 0x7f) as u64);
            at = 10 + n + if head[5] & 0x10 != 0 { 10 } else { 0 };
        }
        let mut me = Mp3 {
            source,
            codec: AudioCodec::Mp3 { rate: 44100, channels: 2 },
            rate: 44100,
            first: at,
            at,
            done: 0,
            delay: 0,
            duration: 0,
            buf: Vec::new(),
            buf_at: 0,
        };
        let frame = me.find_frame(stop)?.ok_or_else(|| OpenError::Format("Formato de audio desconocido".into()))?;
        me.first = me.at;
        me.rate = frame.rate;
        me.codec = AudioCodec::Mp3 { rate: frame.rate, channels: frame.channels };
        let body = me.peek(me.at, frame.size, stop)?.to_vec();
        let tag = body.windows(4).take(48).position(|w| w == b"Xing" || w == b"Info");
        let mut total = 0i64;
        if let Some(t) = tag {
            let flags = u32_at(&body, t + 4);
            if flags & 1 != 0 {
                total = u32_at(&body, t + 8) as i64 * frame.samples;
            }
            let extra = t
                + 8
                + 4 * (flags & 1) as usize
                + 4 * (flags >> 1 & 1) as usize
                + 100 * (flags >> 2 & 1) as usize
                + 4 * (flags >> 3 & 1) as usize;
            if let Some(d) = body.get(extra + 21..extra + 24).filter(|_| body.get(extra..extra + 4).is_some_and(|n| n != [0; 4])) {
                let (start, end) = ((d[0] as i64) << 4 | (d[1] >> 4) as i64, ((d[1] & 15) as i64) << 8 | d[2] as i64);
                me.delay = start + 529;
                total = (total - start - end).max(0);
            }
            me.first += frame.size as u64;
            me.at = me.first;
        }
        me.duration = if total > 0 {
            total * 1_000_000 / me.rate as i64
        } else {
            me.source.len().map_or(0, |n| (n.saturating_sub(me.first) * 8_000_000 / frame.bitrate as u64) as i64)
        };
        if me.duration <= 0 {
            return Err(OpenError::Format("Formato de audio desconocido".into()));
        }
        Ok(me)
    }

    fn peek(&mut self, at: u64, n: usize, stop: &AtomicBool) -> Result<&[u8], ReadError> {
        if at < self.buf_at || at + n as u64 > self.buf_at + self.buf.len() as u64 {
            let mut buf = vec![0; n.max(8192)];
            let mut got = 0;
            while got < n {
                match self.source.read_at(at + got as u64, &mut buf[got..], stop)? {
                    0 => break,
                    k => got += k,
                }
            }
            buf.truncate(got);
            (self.buf, self.buf_at) = (buf, at);
        }
        let from = (at - self.buf_at) as usize;
        Ok(&self.buf[from.min(self.buf.len())..(from + n).min(self.buf.len())])
    }

    fn find_frame(&mut self, stop: &AtomicBool) -> Result<Option<Frame>, ReadError> {
        for _ in 0..64 * 1024 {
            let head = self.peek(self.at, 4, stop)?;
            if head.len() < 4 {
                return Ok(None);
            }
            if let Some(f) = header(u32_at(head, 0)) {
                return Ok(Some(f));
            }
            self.at += 1;
        }
        Ok(None)
    }
}

impl Demux for Mp3 {
    fn video(&self) -> Option<&VideoInfo> {
        None
    }

    fn audio(&self) -> Option<&AudioCodec> {
        Some(&self.codec)
    }

    fn duration(&self) -> i64 {
        self.duration
    }

    fn next(&mut self, track: Track, stop: &AtomicBool) -> Result<Option<Packet>, ReadError> {
        if track == Track::Video {
            return Ok(None);
        }
        let Some(frame) = self.find_frame(stop)? else { return Ok(None) };
        let data = self.peek(self.at, frame.size, stop)?.to_vec();
        if data.len() < frame.size {
            return Ok(None);
        }
        let pts = (self.done - self.delay) * 1_000_000 / self.rate as i64;
        self.at += frame.size as u64;
        self.done += frame.samples;
        Ok(Some(Packet { pts, key: true, data, config: None }))
    }

    fn seek(&mut self, _: Track, at: i64, stop: &AtomicBool) -> Result<(), ReadError> {
        let to = at * self.rate as i64 / 1_000_000 + self.delay - 1152 * 5;
        if to < self.done {
            (self.at, self.done) = (self.first, 0);
        }
        while self.done < to {
            let Some(f) = self.find_frame(stop)? else { break };
            self.at += f.size as u64;
            self.done += f.samples;
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn cabecera() {
        let f = header(0xfffb_9064).unwrap();
        assert_eq!((f.size, f.samples, f.rate, f.channels), (417, 1152, 44100, 2));
        assert!(header(0xfff1_5080).is_none());
    }
}
