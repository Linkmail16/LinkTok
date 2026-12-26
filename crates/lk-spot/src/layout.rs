use crate::glyphs::{Face, Run, has, shape};

#[derive(Clone, Default)]
pub(crate) struct Piece {
    pub run: Run,
    pub width: f32,
    pub gap: f32,
}

pub(crate) struct Block {
    pub pieces: Vec<Piece>,
    paragraphs: Vec<(usize, usize)>,
    pub rtl: bool,
}

pub(crate) fn is_rtl(c: char) -> bool {
    matches!(c as u32, 0x590..=0x8FF | 0xFB1D..=0xFDFF | 0xFE70..=0xFEFE)
}

fn is_dense(c: char) -> bool {
    matches!(c as u32, 0xE00..=0xEFF | 0x1000..=0x109F | 0x1780..=0x17FF | 0x2E80..=0x9FFF | 0xF900..=0xFAFF | 0xFE30..=0xFE4F | 0xFF00..=0xFFEF | 0x20000..=0x3FFFF)
}

pub(crate) fn is_emoji(c: char) -> bool {
    matches!(c as u32, 0x1F000..=0x1FAFF | 0x2600..=0x27BF | 0x2B00..=0x2BFF | 0x2300..=0x23FF | 0xE0020..=0xE007F)
}

fn is_mark(c: char) -> bool {
    matches!(c as u32, 0x200B..=0x200F | 0xFE00..=0xFE0F | 0x20E3 | 0x1F3FB..=0x1F3FF | 0xE0020..=0xE007F
        | 0x300..=0x36F | 0xE31 | 0xE33..=0xE3A | 0xE45..=0xE4E | 0xEB1 | 0xEB3..=0xEBC | 0xEC8..=0xECE | 0x102B..=0x103E | 0x17B4..=0x17D3 | 0x3099 | 0x309A)
}

fn is_leading(c: char) -> bool {
    matches!(c as u32, 0xE40..=0xE44 | 0xEC0..=0xEC4)
}

fn stays(c: char) -> bool {
    "、。，．！？：；）」』】〉》”’…ー!?,.:;)".contains(c)
}

fn cut(word: &str) -> Vec<(String, bool)> {
    let mut out: Vec<(String, bool)> = Vec::new();
    let mut joined = false;
    let mut last = '\0';
    for c in word.chars() {
        let flag = |c: char| matches!(c as u32, 0x1F1E6..=0x1F1FF);
        let pair = flag(c) && flag(last) && out.last().is_some_and(|(s, _)| s.chars().count() % 2 == 1);
        let glue = match out.last() {
            None => false,
            Some((_, emoji)) => {
                joined || is_mark(c) || pair || !*emoji && !is_emoji(c) && (stays(c) || is_leading(last) || !is_dense(c) && !is_dense(last))
            }
        };
        match out.last_mut().filter(|_| glue) {
            Some((s, _)) => s.push(c),
            None => out.push((c.into(), is_emoji(c))),
        }
        joined = c == '\u{200D}';
        last = c;
    }
    out.retain(|(s, _)| s.chars().any(|c| !is_mark(c)));
    out
}

impl Block {
    pub fn new(text: &str, faces: &[Face]) -> Self {
        let first = text.chars().find(|c| c.is_alphabetic());
        let mut b = Block { pieces: Vec::new(), paragraphs: Vec::new(), rtl: first.is_some_and(is_rtl) };
        for line in text.trim().lines() {
            let from = b.pieces.len();
            let mut words: Vec<(String, usize)> = Vec::new();
            let mut spaces = 0;
            for part in line.split(char::is_whitespace) {
                spaces += 1;
                if !part.is_empty() {
                    words.push((part.into(), std::mem::take(&mut spaces)));
                }
            }
            if b.rtl {
                let latin = |w: &(String, usize)| w.0.chars().any(|c| c.is_alphanumeric()) && !w.0.chars().any(is_rtl);
                let join = |c: &[(String, usize)]| (c.iter().map(|w| w.0.as_str()).collect::<Vec<_>>().join(" "), c[0].1);
                words = words.chunk_by(|a, b| latin(a) && latin(b)).map(join).collect();
            }
            for (w, (word, spaces)) in words.iter().enumerate() {
                for (i, (text, emoji)) in cut(word).into_iter().enumerate() {
                    let gap = if i == 0 && w > 0 { 0.26 * (*spaces).min(4) as f32 } else { 0.0 };
                    let mut p = Piece { gap, width: 1.2, ..Default::default() };
                    if !emoji {
                        let count = |f: &Face| text.chars().filter(|c| has(f, *c)).count();
                        let best = (0..faces.len()).rev().max_by_key(|i| count(&faces[*i])).unwrap_or(0);
                        p.run = shape(faces, best, &text).unwrap_or_default();
                        p.width = p.run.width;
                    }
                    b.pieces.push(p);
                }
            }
            b.paragraphs.push((from, b.pieces.len()));
        }
        b
    }

    pub fn paragraph(&self, piece: usize) -> (usize, usize) {
        self.paragraphs.iter().copied().find(|p| (p.0..p.1).contains(&piece)).unwrap_or((0, self.pieces.len()))
    }

    pub fn beyond(&self, from: usize, down: bool) -> (f32, usize) {
        if down {
            let i = self.paragraphs.iter().position(|p| (p.0..p.1).contains(&from)).unwrap_or(0);
            let p = self.paragraphs[i];
            let empty = if from == p.0 { self.paragraphs[..i].iter().rev().take_while(|p| p.0 == p.1).count() } else { 0 };
            (1.0 + empty as f32, p.1)
        } else {
            let i = self.paragraphs.iter().position(|p| (p.0..p.1).contains(&(from - 1))).unwrap_or(0);
            let p = self.paragraphs[i];
            let empty = if from == p.1 { self.paragraphs[i + 1..].iter().take_while(|p| p.0 == p.1).count() } else { 0 };
            (1.0 + empty as f32, p.0)
        }
    }

    pub fn anchors(&self) -> Vec<(usize, usize)> {
        const ENOUGH: f32 = 3.6;
        let mut out: Vec<(usize, usize, f32)> = Vec::new();
        for (from, to) in &self.paragraphs {
            let mut i = *from;
            while i < *to {
                if self.pieces[i].run.glyphs.is_empty() {
                    i += 1;
                    continue;
                }
                let (mut end, mut width) = (i + 1, self.pieces[i].width);
                while width < ENOUGH && end < *to && !self.pieces[end].run.glyphs.is_empty() {
                    width += self.pieces[end].gap + self.pieces[end].width;
                    end += 1;
                }
                let one = end == i + 1;
                let sure = if one {
                    1.3
                } else if i == *from {
                    1.1
                } else {
                    0.7
                };
                out.push((i, end, width.min(6.0) * sure));
                i = end;
            }
        }
        out.sort_by(|a, b| b.2.total_cmp(&a.2));
        out.truncate(4);
        out.into_iter().map(|a| (a.0, a.1)).collect()
    }
}
