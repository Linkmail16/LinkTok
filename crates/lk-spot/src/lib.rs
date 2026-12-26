mod edges;
mod find;
mod glyphs;
mod layout;

pub use edges::Picture;
pub use glyphs::{Face, draw};

use edges::Edges;
use find::{Field, Place, SIZES, Score, Target, overlap};
use std::time::{Duration, Instant};

pub type Style = Vec<Face>;

const LEVELS: usize = 3;
const PARTS: [(usize, std::ops::Range<usize>); 4] = [(1, 0..SIZES), (2, 0..SIZES), (0, SIZES / 2..SIZES), (0, 0..SIZES / 2)];
const ANCHORS: usize = 3;
const GONE: u32 = 3;

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Spot {
    pub area: [f32; 4],
    pub lines: usize,
}

struct Found {
    spot: Spot,
    score: f32,
    level: usize,
    rect: [usize; 4],
    dots: Vec<(u32, f32, f32)>,
    visible: bool,
    missing: u32,
}

struct Doubt {
    target: usize,
    level: usize,
    place: Place,
    left: u32,
}

struct Hunt {
    text: String,
    targets: Vec<Target>,
    done: Vec<u32>,
    found: Option<Found>,
    doubt: Option<Doubt>,
    empty: bool,
}

#[doc(hidden)]
#[derive(Clone, Debug)]
pub struct Trace {
    pub text: usize,
    pub area: [f32; 4],
    pub alike: f32,
    pub worst: f32,
    pub found: f32,
    pub marks: usize,
    pub style: usize,
    pub px: f32,
    pub taken: bool,
    pub odd: f32,
    pub fresh: f32,
    pub spill: f32,
}

#[derive(Clone, Copy, Debug)]
pub enum Budget {
    Time(Duration),
    Turns(usize),
}

impl Budget {
    fn over(self, start: Instant, turns: usize) -> bool {
        match self {
            Budget::Time(t) => start.elapsed() >= t,
            Budget::Turns(n) => turns >= n,
        }
    }
}

pub struct Finder {
    threads: usize,
    styles: Vec<Style>,
    hunts: Vec<Hunt>,
    levels: Vec<Field>,
    seen: u32,
    next: usize,
    hint: Option<(usize, usize, usize)>,
    #[doc(hidden)]
    pub trace: Option<Vec<Trace>>,
}

fn sure(s: &Score) -> u8 {
    let size = (0.05 * (s.marks as f32 / 400.0).log2()).clamp(-0.06, 0.08);
    let doubt = ((0.60 - s.alike) / 0.1).clamp(0.0, 1.0);
    let trust = s.alike + size - 0.25 * doubt * (s.spill - 0.45).max(0.0) - 0.5 * (s.odd - 0.1).max(0.0);
    if s.worst < 0.25 || s.worst < 0.66 * s.alike || s.odd > 0.3 {
        0
    } else if trust >= SURE {
        2
    } else {
        u8::from(trust >= LIKELY)
    }
}

const SURE: f32 = 0.50;
const LIKELY: f32 = 0.44;

impl Finder {
    pub fn new(texts: &[String], styles: Vec<Style>) -> Self {
        let hunt = |t: &String| Hunt {
            text: t.clone(),
            targets: Vec::new(),
            done: Vec::new(),
            found: None,
            doubt: None,
            empty: !t.chars().any(char::is_alphanumeric),
        };
        let hunts = texts.iter().map(hunt).collect();
        let threads = std::thread::available_parallelism().map_or(1, |n| (n.get() / 3).clamp(1, 3));
        Self { threads, styles, hunts, levels: Vec::new(), seen: 0, next: 0, hint: None, trace: None }
    }

    pub fn spot(&self, text: usize) -> Option<Spot> {
        self.hunts.get(text)?.found.as_ref().filter(|f| f.visible).map(|f| f.spot)
    }

    pub fn ever(&self, text: usize) -> bool {
        self.hunts.get(text).is_some_and(|h| h.found.is_some())
    }

    pub fn settled(&self) -> bool {
        self.hunts.iter().all(|h| h.empty || h.found.as_ref().is_some_and(|f| f.visible))
    }

    pub fn push(&mut self, picture: &Picture, budget: Budget) {
        let start = Instant::now();
        for h in &mut self.hunts {
            if let Some(f) = &mut h.found {
                f.visible = f.still(picture);
                f.missing = if f.visible { 0 } else { f.missing + 1 };
            }
        }
        if !self.hunts.iter().any(Hunt::wanted) {
            self.levels.clear();
            self.seen = 0;
            for h in &mut self.hunts {
                h.done.clear();
                h.doubt = None;
            }
            return;
        }
        self.seen += 1;
        let k = (1.0 / self.seen as f32).max(0.3);
        self.levels.resize_with(LEVELS, Field::default);
        let mut small;
        let mut p = picture;
        for l in &mut self.levels {
            l.add(p, k, self.seen);
            small = p.half();
            p = &small;
        }
        let levels = std::mem::take(&mut self.levels);
        for i in 0..self.hunts.len() {
            self.again(i, &levels, picture);
        }
        let mut idle = 0;
        let mut turns = 0;
        while !budget.over(start, turns) && idle < self.hunts.len() * 2 {
            let mut batch = Vec::new();
            for _ in 0..self.hunts.len() * 2 {
                if batch.len() == self.threads {
                    break;
                }
                let Some(i) = self.whose() else { break };
                if batch.iter().any(|(j, _)| *j == i) {
                    continue;
                }
                match self.hunts[i].plan(&self.styles, self.hint, &levels, self.seen) {
                    Some(job) => batch.push((i, job)),
                    None => idle += 1,
                }
            }
            if batch.is_empty() {
                idle += 1;
                continue;
            }
            idle = 0;
            turns += batch.len();
            let hunts = &self.hunts;
            let look = |(i, job): &(usize, Job)| hunts[*i].look(job, &levels[job.level]);
            let found: Vec<Option<(Score, Place)>> = std::thread::scope(|s| {
                let others: Vec<_> = batch[1..].iter().map(|b| s.spawn(move || look(b))).collect();
                let first = look(&batch[0]);
                std::iter::once(first).chain(others.into_iter().map(|t| t.join().unwrap_or_default())).collect()
            });
            for ((i, job), found) in batch.into_iter().zip(found) {
                if let Some((score, place)) = found {
                    self.decide(i, job.target, job.level, place, score, None, &levels, picture);
                }
            }
        }
        self.levels = levels;
    }

    fn whose(&mut self) -> Option<usize> {
        let n = self.hunts.len();
        self.next += 1;
        let after = self.hunts.iter().rposition(|h| h.found.is_some()).map_or(0, |i| i + 1) as isize;
        let near = [0, 1, 0, -1, 1, 0, 2].get(self.next % 8).map(|k| after + k);
        let near = near.filter(|i| *i >= 0).map(|i| i as usize).filter(|i| self.hunts.get(*i).is_some_and(Hunt::wanted));
        near.or_else(|| (0..n).map(|k| (self.next / 8 * 3 + self.next % 8 + k) % n).find(|i| self.hunts[*i].wanted()))
    }

    fn again(&mut self, i: usize, fields: &[Field], picture: &Picture) {
        let h = &mut self.hunts[i];
        let Some(mut d) = h.doubt.take().filter(|_| h.found.as_ref().is_none_or(|f| !f.visible)) else { return };
        let t = &h.targets[d.target];
        t.fit(&fields[d.level].edges, &mut d.place);
        let score = t.measure(&fields[d.level].edges, &d.place);
        self.decide(i, d.target, d.level, d.place, score, Some(d.left), fields, picture);
    }

    #[allow(clippy::too_many_arguments)]
    fn decide(
        &mut self,
        i: usize,
        target: usize,
        level: usize,
        place: Place,
        score: Score,
        left: Option<u32>,
        fields: &[Field],
        picture: &Picture,
    ) {
        let h = &mut self.hunts[i];
        let t = &h.targets[target];
        let e = &fields[level].edges;
        let a = place.area(t);
        let area = [a[0] / e.w as f32, a[1] / e.h as f32, a[2] / e.w as f32, a[3] / e.h as f32];
        let now = t.measure(&fields[level].last, &place).alike;
        let mut sure = if now < 0.6 * score.alike { 0 } else { sure(&score) };
        if sure == 1 && left == Some(0) {
            sure = 2;
        }
        let (dots, size, px) = (t.dots(&place), place.size, place.px);
        let spot = Spot { area, lines: place.lines.len() };
        if sure == 1 && (left.is_some() || h.doubt.is_none()) {
            h.doubt = Some(Doubt { target, level, place, left: left.map_or(1, |l| l - 1) });
        }
        if sure == 2 {
            for other in &mut self.hunts {
                if let Some(f) = other.found.as_mut().filter(|f| f.visible && overlap(f.spot.area, area) > 0.3) {
                    if f.score >= score.alike {
                        sure = 0;
                    } else {
                        other.found = None;
                    }
                }
            }
        }
        if let Some(trace) = &mut self.trace {
            let Score { alike, worst, found, marks, odd, spill } = score;
            let px = px * (1 << level) as f32;
            trace.push(Trace { text: i, area, alike, worst, found, marks, style: target, px, taken: sure == 2, odd, fresh: now, spill });
        }
        if sure == 2 {
            let mut f = Found { spot, score: score.alike, level, rect: [0; 4], dots: Vec::new(), visible: true, missing: 0 };
            f.remember(e, a, &dots);
            if f.still(picture) {
                self.hunts[i].found = Some(f);
                self.hunts[i].doubt = None;
                self.hint = Some((target, level, size));
            }
        }
    }
}

struct Job {
    target: usize,
    anchor: (usize, usize),
    level: usize,
    sizes: std::ops::Range<usize>,
    since: u32,
}

impl Hunt {
    fn plan(&mut self, styles: &[Style], hint: Option<(usize, usize, usize)>, fields: &[Field], now: u32) -> Option<Job> {
        if self.targets.is_empty() {
            for s in styles {
                let t = Target::new(&self.text, s);
                if !t.anchors.is_empty() && !self.targets.iter().any(|o| o.same(&t)) {
                    self.targets.push(t);
                }
            }
            if self.targets.is_empty() {
                self.empty = true;
                return None;
            }
        }
        let parts = PARTS.len() + 1;
        self.done.resize(self.targets.len() * ANCHORS * parts, 0);
        let news: [u32; LEVELS] = std::array::from_fn(|l| fields[l].fresh.iter().copied().max().unwrap_or(0));
        let mut best: Option<(f32, usize, Job)> = None;
        for (i, done) in self.done.iter().enumerate() {
            let (target, anchor, part) = (i / parts / ANCHORS, i / parts % ANCHORS, i % parts);
            let Some(word) = self.targets[target].anchors.get(anchor) else { continue };
            let (rank, level, sizes) = match PARTS.get(part) {
                Some((level, sizes)) => ((target * 2 + anchor) * PARTS.len() + part, *level, sizes.clone()),
                None => match hint {
                    Some((t, level, size)) if t == target => (anchor * 4, level, size.saturating_sub(1)..(size + 2).min(SIZES)),
                    _ => continue,
                },
            };
            let rank = rank as f32 - 1.5 * (now - done) as f32;
            if news[level] > *done && best.as_ref().is_none_or(|b| rank < b.0) {
                best = Some((rank, i, Job { target, anchor: *word, level, sizes, since: *done }));
            }
        }
        let (_, i, job) = best?;
        self.done[i] = now;
        Some(job)
    }

    fn look(&self, job: &Job, f: &Field) -> Option<(Score, Place)> {
        let t = &self.targets[job.target];
        let mut places = Vec::new();
        for size in job.sizes.clone() {
            t.search(f, size, job.anchor, job.since, &mut places);
        }
        places.sort_by(|a, b| b.gain.total_cmp(&a.gain));
        places.truncate(4);
        for p in &mut places {
            t.grow(f, p);
        }
        places.sort_by(|a, b| b.gain.total_cmp(&a.gain));
        let mut best: Option<(Score, Place)> = None;
        for mut p in places.into_iter().filter(|p| t.worth(p)).take(2) {
            t.fit(&f.edges, &mut p);
            t.fit(&f.edges, &mut p);
            let s = t.measure(&f.edges, &p);
            let rank = |s: &Score| s.alike.min(s.worst + 0.2);
            if best.as_ref().is_none_or(|b| rank(&s) > rank(&b.0)) {
                best = Some((s, p));
            }
        }
        best
    }

    fn wanted(&self) -> bool {
        !self.empty && self.found.as_ref().is_none_or(|f| f.missing >= GONE)
    }
}

impl Found {
    fn remember(&mut self, e: &Edges, a: [f32; 4], dots: &[(u32, u32)]) {
        let clamp = |v: f32, max: usize| (v.max(0.0) as usize).min(max);
        self.rect = [clamp(a[0] - 3.0, e.w), clamp(a[1] - 3.0, e.h), clamp(a[2] + 3.0, e.w), clamp(a[3] + 3.0, e.h)];
        let [x0, y0, x1, y1] = self.rect.map(|v| v as u32);
        let inside = dots.iter().filter(|d| d.0 > x0 && d.1 > y0 && d.0 + 1 < x1 && d.1 + 1 < y1);
        self.dots = inside
            .map(|(x, y)| {
                let i = *y as usize * e.w + *x as usize;
                ((y - y0) * (x1 - x0) + x - x0, e.u[i], e.v[i])
            })
            .collect();
    }

    fn still(&self, p: &Picture) -> bool {
        let s = 1 << self.level;
        let [x0, y0, x1, y1] = self.rect;
        if x1 * s > p.width || y1 * s > p.height || x1 < x0 + 4 || y1 < y0 + 4 {
            return false;
        }
        let mut c = p.crop(x0 * s, y0 * s, x1 * s, y1 * s);
        for _ in 0..self.level {
            c = c.half();
        }
        let e = Edges::of(&c);
        let (mut a, mut b, mut d) = (0.0f32, 1e-3f32, 1e-3f32);
        for (i, u, v) in &self.dots {
            let i = *i as usize;
            a += e.u[i] * u + e.v[i] * v;
            b += u * u + v * v;
            d += e.u[i] * e.u[i] + e.v[i] * e.v[i];
        }
        a / (b * d).sqrt() > 0.5 && d > b * 0.1
    }
}
