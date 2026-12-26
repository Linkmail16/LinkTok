#![cfg_attr(not(windows), allow(dead_code))]

pub(crate) struct Bits<'a> {
    data: &'a [u8],
    pos: usize,
}

impl<'a> Bits<'a> {
    pub fn new(data: &'a [u8]) -> Self {
        Self { data, pos: 0 }
    }

    pub fn pos(&self) -> usize {
        self.pos
    }

    pub fn overrun(&self) -> bool {
        self.pos > self.data.len() * 8
    }

    pub fn bit(&mut self) -> bool {
        let b = self.data.get(self.pos / 8).copied().unwrap_or(0);
        self.pos += 1;
        b >> (7 - (self.pos - 1) % 8) & 1 != 0
    }

    pub fn u(&mut self, n: u32) -> u32 {
        (0..n).fold(0, |v, _| v << 1 | self.bit() as u32)
    }

    pub fn skip(&mut self, n: usize) {
        self.pos += n;
    }

    pub fn ue(&mut self) -> u32 {
        let mut zeros = 0;
        while !self.bit() {
            zeros += 1;
            if zeros > 32 || self.overrun() {
                return 0;
            }
        }
        if zeros == 32 { u32::MAX } else { (1 << zeros) - 1 + self.u(zeros) }
    }

    pub fn se(&mut self) -> i32 {
        let v = self.ue() as i64;
        (if v & 1 != 0 { (v + 1) / 2 } else { -(v / 2) }) as i32
    }
}

pub(crate) fn unescape(nal: &[u8], limit: usize) -> Vec<u8> {
    let nal = &nal[..nal.len().min(limit)];
    let mut out = Vec::with_capacity(nal.len());
    let mut zeros = 0;
    for &b in nal {
        if zeros >= 2 && b == 3 {
            zeros = 0;
            continue;
        }
        zeros = if b == 0 { zeros + 1 } else { 0 };
        out.push(b);
    }
    out
}

pub(crate) fn nals(data: &[u8], len_size: usize) -> impl Iterator<Item = &[u8]> {
    let mut at = 0;
    std::iter::from_fn(move || {
        let head = data.get(at..at + len_size)?;
        let n = head.iter().fold(0usize, |v, b| v << 8 | *b as usize);
        let nal = data.get(at + len_size..(at + len_size + n).min(data.len()))?;
        at += len_size + n;
        Some(nal)
    })
}

const SEI_KIND: usize = 100;

pub(crate) fn sei(nal: &[u8], head: usize, out: &mut Vec<Vec<u8>>) {
    let d = unescape(nal.get(head..).unwrap_or(&[]), usize::MAX);
    let mut at = 0;
    let number = |at: &mut usize| {
        let mut n = 0usize;
        loop {
            let b = *d.get(*at)?;
            *at += 1;
            n += b as usize;
            if b != 0xff {
                return Some(n);
            }
        }
    };
    while at + 2 < d.len() {
        let (Some(kind), Some(size)) = (number(&mut at), number(&mut at)) else { return };
        let Some(body) = d.get(at..at + size) else { return };
        if kind == SEI_KIND {
            out.push(body.to_vec());
        }
        at += size;
    }
}

#[derive(Clone, Copy, Default, Debug, PartialEq)]
pub(crate) struct AvcSps {
    pub size: (u32, u32),
    pub crop: [u32; 4],
    pub matrix: u8,
    pub full_range: bool,
}

impl AvcSps {
    pub fn parse(nal: &[u8]) -> Option<Self> {
        let d = unescape(nal, usize::MAX);
        let mut r = Bits::new(&d);
        let mut s = AvcSps { matrix: 2, ..Default::default() };
        r.skip(8);
        let profile = r.u(8);
        r.skip(16);
        r.ue();
        if matches!(profile, 100 | 110 | 122 | 244 | 44 | 83 | 86 | 118 | 128 | 138 | 139 | 134 | 135) {
            let chroma = r.ue();
            if chroma == 3 {
                r.skip(1);
            }
            r.ue();
            r.ue();
            r.skip(1);
            if r.bit() {
                for i in 0..if chroma == 3 { 12 } else { 8 } {
                    if r.bit() {
                        let (mut last, mut next) = (8i32, 8i32);
                        for _ in 0..if i < 6 { 16 } else { 64 } {
                            if next != 0 {
                                next = (last + r.se()) & 255;
                            }
                            last = if next == 0 { last } else { next };
                        }
                    }
                }
            }
        }
        r.ue();
        match r.ue() {
            0 => {
                r.ue();
            }
            1 => {
                r.skip(1);
                r.se();
                r.se();
                for _ in 0..r.ue().min(255) {
                    r.se();
                }
            }
            _ => {}
        }
        r.ue();
        r.skip(1);
        s.size = (r.ue() + 1, r.ue() + 1);
        if !r.bit() {
            s.size.1 *= 2;
            r.skip(1);
        }
        r.skip(1);
        if r.bit() {
            s.crop = [r.ue(), r.ue(), r.ue(), r.ue()];
        }
        if r.bit() {
            if r.bit() && r.u(8) == 255 {
                r.skip(32);
            }
            if r.bit() {
                r.skip(1);
            }
            if r.bit() {
                r.skip(3);
                s.full_range = r.bit();
                if r.bit() {
                    r.skip(16);
                    s.matrix = r.u(8) as u8;
                }
            }
        }
        (!r.overrun()).then_some(s)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn mensajes_sei() {
        let long: Vec<u8> = (0..300).map(|i| if i % 50 < 3 { 0 } else { 7 }).collect();
        let mut raw = vec![5, 2, 1, 1, 100, 255, 45];
        raw.extend_from_slice(&long);
        raw.extend_from_slice(&[100, 2, b'{', b'}', 0x80]);
        let mut nal = vec![6u8];
        let mut zeros = 0;
        for b in raw {
            if zeros >= 2 && b <= 3 {
                nal.push(3);
                zeros = 0;
            }
            zeros = if b == 0 { zeros + 1 } else { 0 };
            nal.push(b);
        }
        let mut out = Vec::new();
        sei(&nal, 1, &mut out);
        assert_eq!(out, [long, b"{}".to_vec()]);
        for n in 0..nal.len() {
            sei(&nal[..n], 1, &mut out);
        }
    }

    #[test]
    fn sps_de_h264() {
        let nal = &[
            0x67, 0x64, 0x00, 0x0b, 0xac, 0xd9, 0x42, 0x84, 0x7e, 0x5c, 0x04, 0x40, 0x00, 0x00, 0x03, 0x00, 0x40, 0x00, 0x00, 0x0f, 0x03,
            0xc5, 0x0a, 0x65, 0x80,
        ];
        let s = AvcSps::parse(nal).unwrap();
        assert_eq!((s.size, s.crop, s.matrix, s.full_range), ((10, 8), [0, 0, 0, 4], 2, false));
    }

    #[test]
    fn golomb() {
        let mut r = Bits::new(&[0b1010_0110, 0b0100_0010, 0b1000_0000]);
        assert_eq!((r.ue(), r.ue(), r.ue(), r.ue(), r.ue()), (0, 1, 2, 3, 4));
        let mut r = Bits::new(&[0b0100_1100, 0b1000_0101]);
        assert_eq!((r.se(), r.se(), r.se(), r.se()), (1, -1, 2, -2));
    }

    #[test]
    fn escapes() {
        assert_eq!(unescape(&[1, 0, 0, 3, 1, 0, 0, 3], 99), [1, 0, 0, 1, 0, 0]);
        assert_eq!(nals(&[0, 1, 7, 0, 2, 8, 9], 2).collect::<Vec<_>>(), [&[7][..], &[8, 9]]);
    }
}
