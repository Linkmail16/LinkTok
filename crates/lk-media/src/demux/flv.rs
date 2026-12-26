use super::*;
use std::collections::VecDeque;

const JUMP_MS: i64 = 3000;

pub(super) struct Flv {
    source: Arc<Source>,
    at: u64,
    buf: Vec<u8>,
    used: usize,
    video: Option<VideoInfo>,
    audio: Option<AudioCodec>,
    video_wait: VecDeque<Packet>,
    audio_wait: VecDeque<Packet>,
    new_video: Option<Arc<[u8]>>,
    new_audio: Option<Arc<[u8]>>,
    base: Option<i64>,
    last: i64,
    last_video: i64,
    last_audio: i64,
    live: bool,
    end: bool,
    no_video: bool,
    no_audio: bool,
}

fn u24(d: &[u8]) -> i64 {
    (d[0] as i64) << 16 | (d[1] as i64) << 8 | d[2] as i64
}

impl Flv {
    pub fn open(source: Arc<Source>, stop: &AtomicBool) -> Result<Self, OpenError> {
        let live = source.len().is_none();
        let mut me = Flv {
            source,
            at: 0,
            buf: Vec::new(),
            used: 0,
            video: None,
            audio: None,
            video_wait: VecDeque::new(),
            audio_wait: VecDeque::new(),
            new_video: None,
            new_audio: None,
            base: None,
            last: 0,
            last_video: 0,
            last_audio: 0,
            live,
            end: false,
            no_video: false,
            no_audio: false,
        };
        if !me.fill(13, stop)? {
            return Err(OpenError::Format("El LIVE no manda nada".into()));
        }
        let head = me.buf[..13].to_vec();
        me.used = 13;
        if !head.starts_with(b"FLV") {
            return Err(OpenError::Format("Formato de LIVE desconocido".into()));
        }
        let (says_audio, says_video) = (head[4] & 4 != 0, head[4] & 1 != 0);
        for _ in 0..2000 {
            let have = (me.audio.is_some() || !says_audio) && (me.video.is_some() || !says_video);
            if (have && (me.audio.is_some() || me.video.is_some())) || me.last > 1500 || !me.pull(stop)? {
                break;
            }
        }
        if me.audio.is_none() && me.video.is_none() {
            return Err(OpenError::Format("Este LIVE usa un formato que no se puede reproducir aquí".into()));
        }
        Ok(me)
    }

    fn fill(&mut self, n: usize, stop: &AtomicBool) -> Result<bool, ReadError> {
        while self.buf.len() - self.used < n {
            self.buf.drain(..self.used);
            self.used = 0;
            let have = self.buf.len();
            self.buf.resize(have + (n - have).max(32 * 1024), 0);
            let got = self.source.read_at(self.at, &mut self.buf[have..], stop);
            self.buf.truncate(have + *got.as_ref().unwrap_or(&0));
            match got? {
                0 => return Ok(false),
                k => self.at += k as u64,
            }
        }
        Ok(true)
    }

    fn pull(&mut self, stop: &AtomicBool) -> Result<bool, ReadError> {
        let whole = self.fill(11, stop)? && {
            let size = u24(&self.buf[self.used + 1..]) as usize;
            self.fill(11 + size + 4, stop)?
        };
        if !whole {
            self.end = true;
            return Ok(false);
        }
        let d = &self.buf[self.used..];
        let size = u24(&d[1..]) as usize;
        let (kind, ts) = (d[0] & 0x1f, u24(&d[4..]) | (d[7] as i64) << 24);
        let body = d[11..11 + size].to_vec();
        self.used += 11 + size + 4;
        match kind {
            8 if !self.no_audio => self.sound(ts, &body),
            9 if !self.no_video => self.picture(ts, &body),
            _ => {}
        }
        Ok(true)
    }

    fn time(&mut self, ts: i64) -> i64 {
        let mut base = *self.base.get_or_insert(ts);
        if (ts - base - self.last).abs() > JUMP_MS {
            base = ts - self.last - 20;
            self.base = Some(base);
        }
        self.last = ts - base;
        self.last
    }

    fn sound(&mut self, ts: i64, d: &[u8]) {
        if d.len() < 2 {
            return;
        }
        match d[0] >> 4 {
            10 if d[1] == 0 => {
                if parse_asc(&d[2..]).is_none() {
                    return;
                }
                let config: Arc<[u8]> = d[2..].into();
                match &self.audio {
                    None => self.audio = Some(AudioCodec::Aac(config)),
                    Some(AudioCodec::Aac(old)) if *old != config => {
                        self.audio = Some(AudioCodec::Aac(config.clone()));
                        self.new_audio = Some(config);
                    }
                    _ => {}
                }
            }
            10 if self.audio.is_some() => {
                let ms = self.time(ts);
                self.last_audio = ms;
                let config = self.new_audio.take();
                self.audio_wait.push_back(Packet { pts: ms * 1000, key: true, data: d[2..].to_vec(), config });
            }
            _ => {}
        }
    }

    fn picture(&mut self, ts: i64, d: &[u8]) {
        if d.len() < 5 {
            return;
        }
        let key = d[0] >> 4 & 7 == 1;
        let shift = |d: &[u8]| (u24(d) << 40) >> 40;
        let (codec, kind, cts, body) = if d[0] & 0x80 != 0 {
            let codec = match &d[1..5] {
                b"avc1" => VideoCodec::H264,
                b"hvc1" => VideoCodec::Hevc,
                _ => return,
            };
            match d[0] & 15 {
                0 => (codec, 0, 0, &d[5..]),
                1 if d.len() > 8 => (codec, 1, shift(&d[5..]), &d[8..]),
                3 => (codec, 1, 0, &d[5..]),
                _ => return,
            }
        } else {
            let codec = match d[0] & 15 {
                7 => VideoCodec::H264,
                12 => VideoCodec::Hevc,
                _ => return,
            };
            (codec, d[1], shift(&d[2..]), &d[5..])
        };
        if kind == 0 {
            if body.len() < 7 {
                return;
            }
            match &self.video {
                Some(v) if v.codec == codec && *v.config == *body => {}
                old => {
                    let config: Arc<[u8]> = body.into();
                    if old.is_some() {
                        self.new_video = Some(config.clone());
                    }
                    self.video = Some(VideoInfo { codec, config, rotation: 0 });
                }
            }
        } else if kind == 1 && self.video.is_some() {
            let ms = self.time(ts);
            self.last_video = ms;
            let config = self.new_video.take();
            self.video_wait.push_back(Packet { pts: (ms + cts) * 1000, key, data: body.to_vec(), config });
        }
    }
}

impl Demux for Flv {
    fn video(&self) -> Option<&VideoInfo> {
        self.video.as_ref()
    }

    fn audio(&self) -> Option<&AudioCodec> {
        self.audio.as_ref()
    }

    fn duration(&self) -> i64 {
        0
    }

    fn next(&mut self, track: Track, stop: &AtomicBool) -> Result<Option<Packet>, ReadError> {
        loop {
            let (mine, last_mine, last_other) = match track {
                Track::Video => (&mut self.video_wait, self.last_video, self.last_audio),
                Track::Audio => (&mut self.audio_wait, self.last_audio, self.last_video),
            };
            if let Some(p) = mine.pop_front() {
                return Ok(Some(p));
            }
            if last_other - last_mine > 1500 {
                let ms = last_other - 1000;
                match track {
                    Track::Video => self.last_video = ms,
                    Track::Audio => self.last_audio = ms,
                }
                return Ok(Some(Packet { pts: ms * 1000, key: false, data: Vec::new(), config: None }));
            }
            if self.end || !self.pull(stop)? {
                return Ok(None);
            }
        }
    }

    fn seek(&mut self, track: Track, _: i64, _: &AtomicBool) -> Result<(), ReadError> {
        if !self.live && track == Track::Video {
            (self.at, self.used, self.last, self.last_video, self.last_audio) = (13, 0, 0, 0, 0);
            self.base = None;
            self.end = false;
            self.buf.clear();
            self.video_wait.clear();
            self.audio_wait.clear();
        }
        Ok(())
    }

    fn ignore(&mut self, track: Track) {
        match track {
            Track::Video => (self.no_video, self.video_wait) = (true, VecDeque::new()),
            Track::Audio => (self.no_audio, self.audio_wait) = (true, VecDeque::new()),
        }
    }

    fn seekable(&self) -> bool {
        false
    }
}
