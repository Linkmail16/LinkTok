use std::collections::VecDeque;

#[derive(Default)]
pub(crate) struct Pcm {
    pub rate: u32,
    base: i64,
    data: VecDeque<[f32; 2]>,
    exact: bool,
}

impl Pcm {
    pub fn restart(&mut self, at_us: i64) {
        self.data.clear();
        self.base = self.index(at_us);
        self.exact = true;
    }

    pub fn index(&self, us: i64) -> i64 {
        (us as i128 * self.rate as i128 + 500_000).div_euclid(1_000_000) as i64
    }

    pub fn time(&self, index: f64) -> i64 {
        if self.rate == 0 { 0 } else { (index * 1e6 / self.rate as f64) as i64 }
    }

    pub fn end(&self) -> i64 {
        self.base + self.data.len() as i64
    }

    pub fn exact(&mut self) {
        self.exact = true;
    }

    pub fn push(&mut self, at: i64, data: &[f32], until: i64) {
        let end = self.end();
        let near = (at - end).abs() <= self.rate as i64 / 50;
        let at = if near && !self.exact { end } else { at };
        let frames = data.len() as i64 / 2;
        if at + frames <= end {
            return;
        }
        self.exact = false;
        self.silence(at.min(until));
        let skip = (self.end() - at).max(0) as usize;
        let room = (until - self.end()).max(0) as usize;
        self.data.extend(data.as_chunks::<2>().0.iter().skip(skip).take(room));
    }

    pub fn silence(&mut self, at: i64) {
        let n = (at - self.end()).clamp(0, self.rate as i64 * 30);
        self.data.extend(std::iter::repeat_n([0.0; 2], n as usize));
    }

    pub fn forget(&mut self, at: i64) {
        let n = (at - self.base).clamp(0, self.data.len() as i64);
        self.data.drain(..n as usize);
        self.base += n;
    }

    pub fn clear(&mut self) {
        *self = Self::default();
    }

    pub fn copy(&self, at: i64, n: usize, out: &mut Vec<[f32; 2]>) {
        out.clear();
        let lead = (self.base - at).clamp(0, n as i64) as usize;
        out.resize(lead, [0.0; 2]);
        let from = (at + lead as i64 - self.base).min(self.data.len() as i64) as usize;
        let to = (from + n - lead).min(self.data.len());
        out.extend(self.data.range(from..to));
        out.resize(n, [0.0; 2]);
    }
}

#[derive(Clone, Copy, Debug)]
pub(crate) struct Piece {
    pub frames: usize,
    pub from: f64,
    pub to: f64,
}

pub(crate) struct Stretch {
    pos: f64,
    tail: i64,
    out: VecDeque<([f32; 2], f64)>,
    a: Vec<[f32; 2]>,
    b: Vec<[f32; 2]>,
}

const HOP_MS: usize = 24;
const SEEK_MS: usize = 14;

impl Stretch {
    pub fn new() -> Self {
        Self { pos: 0.0, tail: 0, out: VecDeque::new(), a: Vec::new(), b: Vec::new() }
    }

    pub fn restart(&mut self, index: i64) {
        self.pos = index as f64;
        self.tail = index;
        self.out.clear();
    }

    pub fn needs_from(&self, rate: u32) -> i64 {
        self.pos.min(self.tail as f64) as i64 - (rate as usize * (HOP_MS + SEEK_MS) / 1000) as i64
    }

    pub fn pull(&mut self, pcm: &Pcm, want: usize, speed: f64, last: bool, out: &mut Vec<[f32; 2]>, pieces: &mut Vec<Piece>) {
        let mut left = want;
        while left > 0 {
            if !self.out.is_empty() {
                let n = left.min(self.out.len());
                let from = self.out[0].1;
                let to = self.out.get(n).map_or(self.pos, |s| s.1);
                out.extend(self.out.drain(..n).map(|s| s.0));
                pieces.push(Piece { frames: n, from, to });
                left -= n;
                continue;
            }
            if speed == 1.0 && self.tail == self.pos.round() as i64 {
                let at = self.tail;
                let n = (left as i64).min(pcm.end() - at);
                if n <= 0 {
                    return;
                }
                pcm.copy(at, n as usize, &mut self.a);
                out.extend_from_slice(&self.a);
                pieces.push(Piece { frames: n as usize, from: at as f64, to: (at + n) as f64 });
                self.tail += n;
                self.pos = self.tail as f64;
                left -= n as usize;
                continue;
            }
            if !self.hop(pcm, speed, last) {
                return;
            }
        }
    }

    fn hop(&mut self, pcm: &Pcm, speed: f64, last: bool) -> bool {
        let hop = pcm.rate as usize * HOP_MS / 1000;
        let step = hop as f64 * speed;
        let seek = if speed == 1.0 { 0 } else { pcm.rate as usize * SEEK_MS / 1000 };
        let next = (self.pos + step).round() as i64;
        let ideal = next - hop as i64;
        if ideal + (seek + hop) as i64 > pcm.end() && !(last && self.pos < pcm.end() as f64) {
            return false;
        }
        pcm.copy(self.tail, hop, &mut self.a);
        pcm.copy(ideal - seek as i64, hop + 2 * seek, &mut self.b);
        let shift = if seek > 0 { best_match(&self.a, &self.b, 2 * seek) } else { 0 };
        for i in 0..hop {
            let k = 0.5 - 0.5 * (std::f32::consts::PI * (i as f32 + 0.5) / hop as f32).cos();
            let (a, b) = (self.a[i], self.b[shift + i]);
            let mix = [a[0] + (b[0] - a[0]) * k, a[1] + (b[1] - a[1]) * k];
            self.out.push_back((mix, self.pos + step * i as f64 / hop as f64));
        }
        self.tail = ideal - seek as i64 + (shift + hop) as i64;
        self.pos = if speed == 1.0 { next as f64 } else { self.pos + step };
        true
    }
}

fn best_match(a: &[[f32; 2]], b: &[[f32; 2]], range: usize) -> usize {
    const D: usize = 4;
    let mono = |s: &[[f32; 2]]| s.iter().map(|f| f[0] + f[1]).collect::<Vec<f32>>();
    let small = |s: &[f32]| s.as_chunks::<D>().0.iter().map(|c| c.iter().sum()).collect::<Vec<f32>>();
    let (a, b) = (mono(a), mono(b));
    let (sa, sb) = (small(&a), small(&b));
    let score = |a: &[f32], b: &[f32]| {
        let (mut dot, mut power) = (0f32, 1e-6f32);
        for (x, y) in a.iter().zip(b) {
            dot += x * y;
            power += y * y;
        }
        dot / power.sqrt()
    };
    let top = |from: usize, to: usize, a: &[f32], b: &[f32]| {
        (from..=to).map(|i| (i, score(a, &b[i..i + a.len()]))).max_by(|x, y| x.1.total_cmp(&y.1)).map_or(from, |x| x.0)
    };
    let last = (range / D).min(sb.len().saturating_sub(sa.len()));
    let rough = top(0, last, &sa, &sb) * D;
    top(rough.saturating_sub(D), (rough + D).min(range), &a, &b)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tone(rate: u32, hz: f32, seconds: f32) -> Vec<f32> {
        (0..(rate as f32 * seconds) as usize)
            .flat_map(|i| {
                let v = (i as f32 * hz * std::f32::consts::TAU / rate as f32).sin() * 0.5;
                [v, v]
            })
            .collect()
    }

    #[test]
    fn huecos_y_repetidos() {
        let mut p = Pcm { rate: 1000, ..Default::default() };
        p.restart(0);
        p.push(-2, &[1., 1., 2., 2., 3., 3., 4., 4.], i64::MAX);
        assert_eq!(p.end(), 2);
        assert_eq!(p.data[0], [3., 3.]);
        p.push(10, &[5., 5.], i64::MAX);
        assert_eq!((p.end(), p.data[2]), (3, [5., 5.]));
        p.push(100, &[6., 6.], i64::MAX);
        assert_eq!((p.end(), p.data[50], p.data[100]), (101, [0., 0.], [6., 6.]));
        p.push(101, &[7.; 20], 105);
        assert_eq!(p.end(), 105);
        p.forget(100);
        let mut out = Vec::new();
        p.copy(99, 8, &mut out);
        assert_eq!(out, [[0.; 2], [6.; 2], [7.; 2], [7.; 2], [7.; 2], [7.; 2], [0.; 2], [0.; 2]]);
    }

    #[test]
    fn velocidad_sin_cambiar_el_tono() {
        let rate = 44100;
        let mut pcm = Pcm { rate, ..Default::default() };
        pcm.restart(0);
        pcm.push(0, &tone(rate, 440.0, 4.0), i64::MAX);
        for speed in [0.75, 1.0, 1.25, 1.5, 2.0] {
            let mut s = Stretch::new();
            let (mut out, mut pieces) = (Vec::new(), Vec::new());
            while out.len() < rate as usize {
                let before = out.len();
                s.pull(&pcm, 441, speed, false, &mut out, &mut pieces);
                assert!(out.len() > before);
            }
            let (mut frames, mut at) = (0, 0.0);
            for p in &pieces {
                assert!((p.from - at).abs() < 1.5, "{speed}: {} {at}", p.from);
                (at, frames) = (p.to, frames + p.frames);
            }
            assert!((at / frames as f64 - speed).abs() < 0.01, "{speed}: {}", at / frames as f64);
            let crossings = out[2000..].windows(2).filter(|w| w[0][0] <= 0.0 && w[1][0] > 0.0).count() as f64;
            let hz = crossings / ((out.len() - 2000) as f64 / rate as f64);
            assert!((hz - 440.0).abs() < 4.0, "{speed}: {hz} Hz");
            let jump = out.windows(2).map(|w| (w[1][0] - w[0][0]).abs()).fold(0.0, f32::max);
            assert!(jump < 0.05, "{speed}: salto {jump}");
        }
    }

    #[test]
    fn de_una_velocidad_a_otra() {
        let mut pcm = Pcm { rate: 48000, ..Default::default() };
        pcm.restart(0);
        pcm.push(0, &tone(48000, 200.0, 3.0), i64::MAX);
        let mut s = Stretch::new();
        let (mut out, mut pieces) = (Vec::new(), Vec::new());
        for speed in [1.0, 1.5, 1.0, 0.75, 1.0] {
            s.pull(&pcm, 10_000, speed, false, &mut out, &mut pieces);
        }
        assert_eq!(out.len(), 50_000);
        assert_eq!(s.tail, s.pos.round() as i64);
        let jump = out.windows(2).map(|w| (w[1][0] - w[0][0]).abs()).fold(0.0, f32::max);
        assert!(jump < 0.03, "salto {jump}");
    }
}
