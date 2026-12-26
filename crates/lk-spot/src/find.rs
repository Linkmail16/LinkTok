use crate::edges::{Edges, Fits, Picture, fast, part, pile};
use crate::glyphs::{Face, Mark, marks};
use crate::layout::Block;
use std::sync::OnceLock;

const STEP: usize = 2;
const SMALLEST: f32 = 11.0;
pub(crate) const SIZES: usize = 8;
const MANY: usize = 60;
const GLANCE: usize = 20;
const FEW: usize = 28;
const SPOTS: usize = 6;
const LEADING: (f32, f32) = (0.98, 1.75);
const CHANCE: f32 = 0.66;

const WORTH: f32 = 0.10;

#[derive(Clone, Copy)]
struct Dot {
    x: i16,
    y: i16,
    part: u8,
}

struct Drawn {
    all: Vec<Mark>,
    few: Vec<Dot>,
}

fn thin(all: &[Mark], n: usize) -> Vec<Dot> {
    let k = all.len().min(n);
    (0..k).map(|i| all[i * all.len() / k]).map(|m| Dot { x: m.x.round() as i16, y: m.y.round() as i16, part: part(m.u, m.v) }).collect()
}

pub(crate) fn size(i: usize) -> f32 {
    SMALLEST * 2f32.powf(i as f32 / SIZES as f32)
}

pub(crate) struct Target {
    pub block: Block,
    faces: Vec<Face>,
    drawn: Vec<Vec<OnceLock<Drawn>>>,
    pub anchors: Vec<(usize, usize)>,
}

#[derive(Default)]
pub(crate) struct Field {
    pub edges: Edges,
    pub last: Edges,
    fits: Fits,
    tiles: Vec<[f32; 3]>,
    pub fresh: Vec<u32>,
}

const BAND: usize = 8;
const ACROSS: usize = 8;
impl Field {
    fn compare(&mut self, now: u32) {
        let e = &self.edges;
        let bands = e.h / BAND;
        if self.fresh.len() != bands {
            self.fresh = vec![now; bands];
            self.tiles = vec![[f32::MAX; 3]; bands * ACROSS];
        }
        let wide = e.w / ACROSS;
        for (b, fresh) in self.fresh.iter_mut().enumerate() {
            for (t, old) in self.tiles[b * ACROSS..][..ACROSS].iter_mut().enumerate() {
                let mut sum = [0.0f32; 3];
                for y in b * BAND..(b + 1) * BAND {
                    let from = y * e.w + t * wide;
                    total(&mut sum, &e.u[from..from + wide], &e.v[from..from + wide]);
                }
                let gap = (0..3).map(|i| (sum[i] - old[i]).abs()).fold(0.0, f32::max);
                if gap > 5.0 + 0.2 * old[2] {
                    *old = sum;
                    *fresh = now;
                }
            }
        }
    }

    pub fn add(&mut self, p: &Picture, k: f32, now: u32) {
        self.last.set(p);
        if self.edges.u.len() == self.last.u.len() && k < 1.0 {
            self.edges.blend(&self.last, k);
        } else {
            self.edges.clone_from(&self.last);
        }
        self.fits.set(&self.edges, 0.22);
        self.compare(now);
    }
}

fast! {
fn total(sum: &mut [f32; 3], u: &[f32], v: &[f32]) {
    let mut lanes = [[0.0f32; 8]; 3];
    for (u, v) in u.as_chunks::<8>().0.iter().zip(v.as_chunks::<8>().0) {
        for i in 0..8 {
            lanes[0][i] += u[i];
            lanes[1][i] += v[i];
            lanes[2][i] += u[i] * u[i] + v[i] * v[i];
        }
    }
    for (s, l) in sum.iter_mut().zip(&lanes) {
        *s += l.iter().sum::<f32>();
    }
}
}

#[derive(Clone, Copy, Debug)]
pub(crate) struct Put {
    piece: usize,
    x: f32,
    y: f32,
}

#[derive(Clone, Debug, Default)]
pub(crate) struct Place {
    pub size: usize,
    pub px: f32,
    pub lines: Vec<Vec<Put>>,
    pub gain: f32,
}

#[derive(Clone, Copy)]
struct End {
    fit: f32,
    n: usize,
    x: f32,
    y: f32,
    step: f32,
}

#[derive(Clone, Copy, Debug, Default)]
pub(crate) struct Score {
    pub alike: f32,
    pub worst: f32,
    pub found: f32,
    pub odd: f32,
    pub spill: f32,
    pub marks: usize,
}

impl Target {
    pub fn new(text: &str, faces: &[Face]) -> Self {
        let block = Block::new(text, faces);
        let drawn = (0..SIZES).map(|_| (0..block.pieces.len()).map(|_| OnceLock::new()).collect()).collect();
        let anchors = block.anchors();
        Self { block, faces: faces.to_vec(), drawn, anchors }
    }

    fn drawn(&self, size_: usize, piece: usize) -> &Drawn {
        self.drawn[size_][piece].get_or_init(|| {
            let all = marks(&self.faces, &self.block.pieces[piece].run, size(size_));
            Drawn { few: thin(&all, FEW), all }
        })
    }

    fn try_at(&self, f: &Field, size: usize, piece: usize, x: f32, y: f32, loose: i32) -> (f32, f32, f32) {
        let dots = &self.drawn(size, piece).few;
        if dots.is_empty() {
            return (CHANCE, x, y);
        }
        let (w, h) = (f.fits.w as i32, f.fits.h as i32);
        let mut best = (-1.0f32, x, y);
        let (bx, by) = (x.round() as i32, y.round() as i32);
        for dy in [0, -1, 1] {
            for dx in -loose..=loose {
                let mut sum = 0u32;
                for d in dots {
                    let (x, y) = (bx + dx * 2 + i32::from(d.x), by + dy * 2 + i32::from(d.y));
                    if x >= 0 && y >= 0 && x < w && y < h {
                        sum += u32::from(f.fits.at(d.part, x as usize, y as usize));
                    }
                }
                let s = sum as f32 / (4 * dots.len()) as f32 - 0.004 * (dx.abs() + dy.abs()) as f32;
                if s > best.0 {
                    best = (s, (bx + dx * 2) as f32, (by + dy * 2) as f32);
                }
            }
        }
        best
    }

    pub fn same(&self, other: &Target) -> bool {
        let of = |t: &Target| -> Vec<(usize, u32)> {
            t.block
                .pieces
                .iter()
                .filter(|p| !p.run.glyphs.is_empty())
                .map(|p| &t.faces[p.run.face])
                .map(|f| ((*f.data).as_ref().as_ptr() as usize, f.index))
                .collect()
        };
        of(self) == of(other)
    }

    fn glance(&self, f: &Field, size: usize, piece: usize, x: f32, y: f32) -> f32 {
        let dots = &self.drawn(size, piece).few;
        let (w, h) = (f.fits.w as i32, f.fits.h as i32);
        let (bx, by) = (x.round() as i32, y.round() as i32);
        let mut best = 0;
        for dx in [-2, 0, 2] {
            let mut sum = 0u32;
            for d in dots.iter().step_by(2) {
                let (x, y) = (bx + dx + i32::from(d.x), by + i32::from(d.y));
                if x >= 0 && y >= 0 && x < w && y < h {
                    sum += u32::from(f.fits.at(d.part, x as usize, y as usize));
                }
            }
            best = best.max(sum);
        }
        if dots.is_empty() { CHANCE } else { best as f32 / (4 * dots.len().div_ceil(2)) as f32 }
    }

    pub fn search(&self, f: &Field, size_: usize, anchor: (usize, usize), since: u32, out: &mut Vec<Place>) {
        let px = size(size_);
        let mut all = Vec::new();
        let mut offsets = Vec::new();
        let mut x = 0.0;
        let order: Vec<usize> = if self.block.rtl { (anchor.0..anchor.1).rev().collect() } else { (anchor.0..anchor.1).collect() };
        for (k, i) in order.iter().enumerate() {
            if k > 0 {
                x += self.block.pieces[(*i).max(order[k - 1])].gap * px;
            }
            offsets.push((*i, x));
            all.extend(self.drawn(size_, *i).all.iter().map(|m| Mark { x: m.x + x, ..*m }));
            x += self.block.pieces[*i].width * px;
        }
        let mut dots = thin(&all, MANY);
        dots = (0..3).flat_map(|k| dots.iter().skip(k).step_by(3).copied().collect::<Vec<_>>()).collect();
        if dots.is_empty() || x > f.fits.w as f32 * 1.05 {
            return;
        }
        for (sum, gx, gy) in self.sweep(f, &dots, all.len() as u32 / 2, since) {
            if f32::from(sum) < 4.0 * dots.len() as f32 * CHANCE {
                break;
            }
            let (x, y) = ((gx * STEP) as f32, (gy * STEP) as f32);
            let mut line: Vec<Put> = offsets.iter().map(|(i, dx)| Put { piece: *i, x: x + dx, y }).collect();
            let mut gain = 0.0;
            for p in &mut line {
                let (s, x, y) = self.try_at(f, size_, p.piece, p.x, p.y, 1);
                (p.x, p.y) = (x, y);
                gain += (s - CHANCE) * self.weight(size_, p.piece);
            }
            if gain < WORTH * all.len() as f32 {
                continue;
            }
            let mut place = Place { size: size_, px, gain, lines: vec![line] };
            self.widen(f, &mut place, anchor);
            out.push(place);
        }
    }

    fn weight(&self, size: usize, piece: usize) -> f32 {
        self.drawn(size, piece).all.len() as f32
    }

    fn sweep(&self, f: &Field, dots: &[Dot], least: u32, since: u32) -> Vec<(u8, usize, usize)> {
        let (gw, gh) = (f.fits.w / STEP, f.fits.h / STEP);
        let keep = SPOTS;
        let mut row = vec![0u8; gw];
        let mut tops: Vec<(u8, usize, usize)> = Vec::new();
        let (up, down) = dots.iter().fold((0, 0), |a, d| (a.0.min(i32::from(d.y)), a.1.max(i32::from(d.y))));
        let width = dots.iter().map(|d| i32::from(d.x)).max().unwrap_or(0);
        for gy in 0..gh {
            let band = |y: i32| ((gy * STEP) as i32 + y).clamp(0, f.fits.h as i32 - 1) as usize;
            let new = f.fresh.iter().take(band(down) / BAND + 1).skip(band(up) / BAND).any(|n| *n > since);
            if !new {
                continue;
            }
            let busy: u32 = f.fits.busy[band(up)..=band(down)].iter().sum();
            if busy < least {
                continue;
            }
            row.fill(0);
            for (k, d) in dots.iter().enumerate() {
                if k == GLANCE && f32::from(row.iter().copied().max().unwrap_or(0)) < (4 * GLANCE) as f32 * (CHANCE + 0.04) {
                    row.fill(0);
                    break;
                }
                let y = (gy * STEP) as i32 + i32::from(d.y);
                if y < 0 || y >= f.fits.h as i32 {
                    continue;
                }
                let from = f.fits.row(d.part, y as usize, d.x & 1 == 1);
                let dx = i32::from(d.x >> 1);
                let (to, from) = if dx >= 0 {
                    let dx = (dx as usize).min(gw);
                    (&mut row[..gw - dx], &from[dx..])
                } else {
                    let dx = ((-dx) as usize).min(gw);
                    (&mut row[dx..], &from[..gw - dx])
                };
                pile(to, from);
            }
            for (k, part) in row.chunks(8).enumerate() {
                let most = part.iter().copied().max().unwrap_or(0);
                if tops.len() < 4 * keep || most > tops[tops.len() - 1].0 {
                    let x = part.iter().position(|v| *v == most).unwrap_or(0) + k * 8;
                    if (x * STEP) as i32 + width > f.fits.w as i32 + 12 {
                        continue;
                    }
                    let close = tops.iter().position(|t| t.1.abs_diff(x) * STEP < 12 && t.2.abs_diff(gy) * STEP < 9);
                    match close {
                        Some(i) if tops[i].0 >= most => continue,
                        Some(i) => _ = tops.remove(i),
                        None => {}
                    }
                    let at = tops.partition_point(|t| t.0 >= most);
                    tops.insert(at, (most, x, gy));
                    tops.truncate(4 * keep);
                }
            }
        }
        tops.truncate(keep);
        tops
    }

    fn widen(&self, f: &Field, p: &mut Place, anchor: (usize, usize)) {
        let paragraph = self.block.paragraph(anchor.0);
        let mut line = p.lines.pop().unwrap_or_default();
        if self.block.rtl {
            line.reverse();
        }
        let after = self.along(f, p.size, &line, paragraph.1, true);
        let before = self.along(f, p.size, &line, paragraph.0, false);
        p.gain += after.0 + before.0;
        let mut full: Vec<Put> = before.1.into_iter().rev().collect();
        full.extend(line);
        full.extend(after.1);
        p.lines = vec![full];
    }

    pub fn grow(&self, f: &Field, p: &mut Place) {
        let full = &p.lines[0];
        let (mut first, mut last) = (full[0].piece, full[full.len() - 1].piece + 1);
        let mut leading = None;
        while last < self.block.pieces.len() {
            let (gain, line, step) = self.next_line(f, p, last, true, leading);
            last = line[line.len() - 1].piece + 1;
            p.gain += gain;
            p.lines.push(line);
            leading = leading.or(step);
            if !self.worth(p) {
                return;
            }
        }
        while first > 0 {
            let (gain, line, step) = self.next_line(f, p, first, false, leading);
            first = line[0].piece;
            p.gain += gain;
            p.lines.insert(0, line);
            leading = leading.or(step);
            if !self.worth(p) {
                return;
            }
        }
    }

    fn along(&self, f: &Field, size_: usize, line: &[Put], end: usize, forward: bool) -> (f32, Vec<Put>) {
        let (px, pieces) = (size(size_), &self.block.pieces);
        let mut at = if forward { line[line.len() - 1] } else { line[0] };
        let (mut gain, mut best, mut keep) = (0.0f32, 0.0f32, 0usize);
        let mut out = Vec::new();
        let mut loose = 1;
        loop {
            let next = if forward { at.piece + 1 } else { at.piece.wrapping_sub(1) };
            if if forward { next >= end } else { at.piece == end } {
                break;
            }
            let gap = pieces[at.piece.max(next)].gap * px;
            let x = if forward != self.block.rtl { at.x + pieces[at.piece].width * px + gap } else { at.x - gap - pieces[next].width * px };
            let (s, x, y) = self.try_at(f, size_, next, x, at.y, loose);
            if x < -0.5 * px || x + pieces[next].width * px > f.fits.w as f32 + 0.5 * px {
                break;
            }
            loose = if pieces[next].run.glyphs.is_empty() { 4 } else { 1 };
            at = Put { piece: next, x, y };
            out.push(at);
            gain += (s - CHANCE) * self.weight(size_, next);
            if gain >= best {
                (best, keep) = (gain, out.len());
            } else if gain < best - 40.0 {
                break;
            }
        }
        out.truncate(keep);
        (best, out)
    }

    fn next_line(&self, f: &Field, p: &Place, from: usize, down: bool, leading: Option<f32>) -> (f32, Vec<Put>, Option<f32>) {
        let (px, pieces) = (p.px, &self.block.pieces);
        let near = if down { &p.lines[p.lines.len() - 1] } else { &p.lines[0] };
        let y0 = near.iter().map(|q| q.y).sum::<f32>() / near.len() as f32;
        let area = p.area(self);
        let (blank, limit) = self.block.beyond(from, down);
        let span = |l: &[Put]| {
            let (mut a, mut b) = (f32::MAX, f32::MIN);
            for q in l {
                (a, b) = (a.min(q.x), b.max(q.x + pieces[q.piece].width * px));
            }
            (a, b)
        };
        let (left, right) = span(near);
        let middle = p.lines.iter().map(|l| span(l)).map(|s| (s.0 + s.1) / 2.0).sum::<f32>() / p.lines.len() as f32;
        let widest = (f.fits.w as f32).min((area[2] - area[0]).max(px * 4.0) * 3.0);
        let mut best: (f32, Vec<Put>, Option<f32>) = (f32::MIN, Vec::new(), None);
        let steps: Vec<f32> = match leading {
            Some(l) => vec![l - 0.05, l, l + 0.05],
            None => (0..).map(|i| LEADING.0 + i as f32 * 2.0 / px / blank).take_while(|l| *l <= LEADING.1).collect(),
        };
        let mut ends: Vec<End> = Vec::new();
        let mut width = 0.0;
        for n in 1.. {
            let piece = if down { from + n - 1 } else { from.wrapping_sub(n) };
            if if down { piece >= limit } else { from < n || piece < limit } {
                break;
            }
            if n > 1 {
                width += pieces[if down { piece } else { piece + 1 }].gap * px;
            }
            width += pieces[piece].width * px;
            if n > 1 && width > widest {
                break;
            }
            let (a, b) = if down == self.block.rtl { (piece, from) } else { (from, piece) };
            let (a, b) = if down { (a.min(from + n - 1), b.min(from + n - 1)) } else { (a.min(from - 1), b.min(from - 1)) };
            let sides = [middle - width / 2.0, left, right - width];
            for (k, x) in sides.iter().enumerate() {
                if k > 0 && (x - sides[0]).abs() < 4.0 {
                    continue;
                }
                let mut top = End { fit: f32::MIN, n, x: *x, y: 0.0, step: 0.0 };
                for step in &steps {
                    let y = y0 + if down { step * px * blank } else { -step * px * blank };
                    if y < 0.0 || y > f.fits.h as f32 + px {
                        continue;
                    }
                    let (wa, wb) = (self.weight(p.size, a), self.weight(p.size, b));
                    let mut fit = (self.glance(f, p.size, a, *x, y) - CHANCE) * wa;
                    if n > 1 {
                        fit += (self.glance(f, p.size, b, x + width - pieces[b].width * px, y) - CHANCE) * wb;
                    }
                    fit = fit / (wa + wb + 1.0) - if k > 0 { 0.02 } else { 0.0 };
                    if fit > top.fit {
                        top = End { fit, y, step: *step, ..top };
                    }
                }
                if top.fit > f32::MIN {
                    ends.push(top);
                }
            }
        }
        ends.sort_by(|a, b| b.fit.total_cmp(&a.fit));
        for end in ends.iter().take(6) {
            let mut row: Vec<usize> = if down { (from..from + end.n).collect() } else { (from - end.n..from).collect() };
            if self.block.rtl {
                row.reverse();
            }
            let mut x = end.x;
            let mut gain = 0.0;
            let mut line = Vec::with_capacity(row.len());
            for (j, i) in row.iter().enumerate() {
                if j > 0 {
                    x += pieces[(*i).max(row[j - 1])].gap * px;
                }
                let (s, fx, fy) = self.try_at(f, p.size, *i, x, end.y, if j == 0 { 2 } else { 1 });
                line.push(Put { piece: *i, x: fx, y: fy });
                gain += (s - CHANCE) * self.weight(p.size, *i);
                x = fx + pieces[*i].width * px;
            }
            if gain > best.0 {
                if self.block.rtl {
                    line.reverse();
                }
                best = (gain, line, (gain > 0.0 && row.len() > 1).then_some(end.step));
            }
        }
        if best.1.is_empty() {
            let piece = if down { from } else { from - 1 };
            let y = y0 + if down { px * 1.25 } else { -px * 1.25 };
            best = (-CHANCE * self.weight(p.size, piece), vec![Put { piece, x: left, y }], None);
        }
        best
    }

    pub fn fit(&self, e: &Edges, p: &mut Place) {
        let at = |x: f32, y: f32| {
            let (x, y) = (x.round(), y.round());
            if x >= 0.0 && y >= 0.0 && (x as usize) < e.w && (y as usize) < e.h { Some(y as usize * e.w + x as usize) } else { None }
        };
        let base = size(p.size);
        let area = p.area(self);
        let middle = (area[0] + area[2]) / 2.0;
        let mut best = (f32::MIN, 1.0, p.lines.clone());
        for step in -2..=2 {
            let k = 1.0 + step as f32 * 0.025;
            let mut sum = 0.0;
            let mut lines = p.lines.clone();
            for q in lines.iter_mut().flatten() {
                let all = &self.drawn(p.size, q.piece).all;
                let skip = (all.len() / 40).max(1);
                let x0 = middle + (q.x - middle) * (1.0 + (k - 1.0) * 0.5) - self.block.pieces[q.piece].width * base * (k - 1.0) * 0.5;
                let mut top = (f32::MIN, x0, q.y);
                for dy in -1..=1 {
                    for dx in -2..=2 {
                        let (x, y) = (x0 + dx as f32, q.y + dy as f32);
                        let s: f32 = all
                            .iter()
                            .step_by(skip)
                            .filter_map(|m| at(x + m.x * k, y + m.y * k).map(|i| e.u[i] * m.u + e.v[i] * m.v))
                            .sum();
                        if s > top.0 {
                            top = (s, x, y);
                        }
                    }
                }
                if !all.is_empty() {
                    sum += top.0 * skip as f32;
                    (q.x, q.y) = (top.1, top.2);
                }
            }
            if sum > best.0 {
                best = (sum, k, lines);
            }
        }
        p.lines = best.2;
        p.px = base * best.1;
    }

    pub fn measure(&self, e: &Edges, p: &Place) -> Score {
        let k = p.px / size(p.size);
        let at = |x: f32, y: f32| {
            if x >= 0.0 && y >= 0.0 && (x as usize) < e.w && (y as usize) < e.h { Some(y as usize * e.w + x as usize) } else { None }
        };
        let mut words: Vec<(f32, usize)> = Vec::new();
        let mut score = Score { worst: 1.0, ..Default::default() };
        let (mut a, mut b, mut c, mut hit) = (0.0f32, 0.0f32, 0.0f32, 0usize);
        let (mut inner, mut outer) = ((0.0f32, 1.0f32), (0.0f32, 1.0f32));
        for line in &p.lines {
            let letters = || line.iter().filter(|q| !self.block.pieces[q.piece].run.glyphs.is_empty());
            if letters().next().is_none() {
                continue;
            }
            let pad = 0.15 * p.px;
            let left = letters().map(|q| q.x).fold(f32::MAX, f32::min) - pad;
            let right = letters().map(|q| q.x + self.block.pieces[q.piece].width * p.px).fold(f32::MIN, f32::max) + pad;
            let y = letters().map(|q| q.y).sum::<f32>() / letters().count() as f32;
            let (x0, x1) = (left.max(0.0) as usize, (right.max(0.0) as usize).min(e.w));
            let (y0, y1) = ((y - p.px * 0.95).max(0.0) as usize, ((y + p.px * 0.3).max(0.0) as usize).min(e.h));
            if x1 <= x0 || y1 <= y0 {
                continue;
            }
            let w = x1 - x0;
            let mut t = vec![(0.0f32, 0.0f32); w * (y1 - y0)];
            for q in line {
                let all = &self.drawn(p.size, q.piece).all;
                score.marks += all.len();
                for m in all {
                    let (mx, my) = ((q.x + m.x * k).round(), (q.y + m.y * k).round());
                    for (dx, dy, s) in [(0, 0, 1.0), (1, 0, 0.5), (-1, 0, 0.5), (0, 1, 0.5), (0, -1, 0.5)] {
                        let (x, y) = (mx as i32 + dx - x0 as i32, my as i32 + dy - y0 as i32);
                        if x >= 0 && y >= 0 && (x as usize) < w && (y as usize) < y1 - y0 {
                            let o = &mut t[y as usize * w + x as usize];
                            if o.0 * o.0 + o.1 * o.1 < s * s {
                                *o = (m.u * s, m.v * s);
                            }
                        }
                    }
                    hit += usize::from(at(mx, my).is_some_and(|i| e.u[i] * m.u + e.v[i] * m.v > 0.2));
                }
                if self.block.pieces[q.piece].run.glyphs.is_empty() {
                    let from = (q.x.max(x0 as f32) as usize - x0).min(w);
                    let to = ((q.x + self.block.pieces[q.piece].width * p.px).max(x0 as f32) as usize - x0).min(w);
                    for row in t.chunks_exact_mut(w) {
                        row[from..to].fill((f32::NAN, 0.0));
                    }
                }
            }
            let mut cols = vec![(0.0f32, 0.0f32, 0.0f32); w];
            for (row, y) in t.chunks_exact(w).zip(y0..y1) {
                let i = y * e.w + x0;
                for (((c, t), u), v) in cols.iter_mut().zip(row).zip(&e.u[i..i + w]).zip(&e.v[i..i + w]) {
                    if !t.0.is_nan() {
                        c.0 += t.0 * u + t.1 * v;
                        c.1 += t.0 * t.0 + t.1 * t.1;
                        c.2 += u * u + v * v;
                    }
                }
            }
            let sum = |c: &[(f32, f32, f32)]| c.iter().fold((0.0, 0.0, 0.0), |a, b| (a.0 + b.0, a.1 + b.1, a.2 + b.2));
            let (la, lb, lc) = sum(&cols);
            let edge = |from: usize, to: usize| -> (f32, f32) {
                let (from, to) = (from.min(e.w), to.min(e.w));
                let sum = (y0..y1).flat_map(|y| y * e.w + from..y * e.w + to.max(from)).map(|i| e.u[i] * e.u[i] + e.v[i] * e.v[i]).sum();
                (sum, (to.max(from) - from) as f32 * (y1 - y0) as f32)
            };
            let near = (p.px * 0.7) as usize;
            for (sum, n) in [edge(x0.saturating_sub(near), x0), edge(x1, x1 + near)] {
                outer = (outer.0 + sum, outer.1 + n);
            }
            inner = (inner.0 + lc, inner.1 + (w * (y1 - y0)) as f32);
            for q in line {
                let from = (q.x.max(x0 as f32) as usize - x0).min(w);
                let to = ((q.x + self.block.pieces[q.piece].width * p.px).max(x0 as f32) as usize - x0).clamp(from, w);
                let one = sum(&cols[from..to]);
                if one.1 > 20.0 {
                    words.push((one.0 / (one.1 * one.2).sqrt().max(1e-3), self.drawn(p.size, q.piece).all.len()));
                }
            }
            if lb > 40.0 {
                score.worst = score.worst.min(la / (lb * lc).sqrt().max(1e-3));
            }
            (a, b, c) = (a + la, b + lb, c + lc);
        }
        score.alike = a / (b * c).sqrt().max(1e-3);
        score.found = hit as f32 / score.marks.max(1) as f32;
        score.spill = (outer.0 / outer.1) / (inner.0 / inner.1).max(1e-4);
        let odd: usize = words.iter().filter(|w| w.0 < 0.55 * score.alike).map(|w| w.1).sum();
        score.odd = odd as f32 / score.marks.max(1) as f32;
        score
    }
}

impl Target {
    pub fn worth(&self, p: &Place) -> bool {
        p.gain > WORTH * p.lines.iter().flatten().map(|q| self.weight(p.size, q.piece)).sum::<f32>()
    }

    pub fn dots(&self, p: &Place) -> Vec<(u32, u32)> {
        let k = p.px / size(p.size);
        let mut out = Vec::new();
        for q in p.lines.iter().flatten() {
            let all = &self.drawn(p.size, q.piece).all;
            out.extend(
                all.iter()
                    .map(|m| (q.x + m.x * k, q.y + m.y * k))
                    .filter(|p| p.0 >= 0.0 && p.1 >= 0.0)
                    .map(|p| (p.0.round() as u32, p.1.round() as u32)),
            );
        }
        out
    }
}

impl Place {
    pub fn area(&self, t: &Target) -> [f32; 4] {
        let mut r = [f32::MAX, f32::MAX, f32::MIN, f32::MIN];
        for q in self.lines.iter().flatten() {
            let w = t.block.pieces[q.piece].width * self.px;
            r = [r[0].min(q.x), r[1].min(q.y - self.px * 0.95), r[2].max(q.x + w), r[3].max(q.y + self.px * 0.28)];
        }
        r
    }
}

pub(crate) fn overlap(a: [f32; 4], b: [f32; 4]) -> f32 {
    let w = (a[2].min(b[2]) - a[0].max(b[0])).max(0.0);
    let h = (a[3].min(b[3]) - a[1].max(b[1])).max(0.0);
    let area = |r: [f32; 4]| (r[2] - r[0]).max(0.0) * (r[3] - r[1]).max(0.0);
    w * h / (area(a) + area(b) - w * h).max(1e-6)
}
