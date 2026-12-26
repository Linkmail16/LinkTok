#[derive(Clone, Copy, Debug, Default)]
pub struct Field<'a> {
    pub num: i32,
    pub wt: u8,
    pub v: u64,
    pub b: &'a [u8],
}

#[derive(Clone, Debug, Default)]
pub struct Fields<'a>(pub Vec<Field<'a>>);

pub fn read_varint(b: &[u8], p: &mut usize) -> Option<u64> {
    let (mut v, mut shift) = (0u64, 0);
    while *p < b.len() && shift < 64 {
        let c = b[*p];
        *p += 1;
        v |= u64::from(c & 0x7f) << shift;
        if c & 0x80 == 0 {
            return Some(v);
        }
        shift += 7;
    }
    None
}

fn read<'a>(b: &'a [u8], out: &mut Vec<Field<'a>>) -> bool {
    let mut p = 0;
    while p < b.len() {
        let Some(tag) = read_varint(b, &mut p) else { return false };
        let mut f = Field { num: (tag >> 3) as i32, wt: (tag & 7) as u8, ..Default::default() };
        if f.num <= 0 {
            return false;
        }
        match f.wt {
            0 => match read_varint(b, &mut p) {
                Some(v) => f.v = v,
                None => return false,
            },
            2 => match read_varint(b, &mut p) {
                Some(len) if len <= (b.len() - p) as u64 => {
                    f.b = &b[p..p + len as usize];
                    p += len as usize;
                }
                _ => return false,
            },
            1 | 5 => {
                let n = if f.wt == 1 { 8 } else { 4 };
                if p + n > b.len() {
                    return false;
                }
                p += n;
            }
            _ => return false,
        }
        out.push(f);
    }
    true
}

pub fn utf8(b: &[u8]) -> String {
    String::from_utf8_lossy(b.strip_prefix(b"\xef\xbb\xbf").unwrap_or(b)).into_owned()
}

impl<'a> Fields<'a> {
    pub fn parse(b: &'a [u8]) -> Self {
        let mut f = Vec::new();
        read(b, &mut f);
        Self(f)
    }

    pub fn try_parse(b: &'a [u8]) -> Option<Self> {
        let mut f = Vec::new();
        read(b, &mut f).then_some(Self(f))
    }

    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }

    pub fn bytes(&self, num: i32) -> &'a [u8] {
        self.0.iter().find(|f| f.num == num && f.wt == 2).map_or(&[], |f| f.b)
    }

    pub fn varint_or(&self, num: i32, def: u64) -> u64 {
        self.0.iter().find(|f| f.num == num && f.wt == 0).map_or(def, |f| f.v)
    }

    pub fn varint(&self, num: i32) -> u64 {
        self.varint_or(num, 0)
    }

    pub fn int(&self, num: i32) -> i64 {
        self.varint(num) as i64
    }

    pub fn str(&self, num: i32) -> String {
        utf8(self.bytes(num))
    }

    pub fn sub(&self, num: i32) -> Fields<'a> {
        Fields::parse(self.bytes(num))
    }

    pub fn at(&self, path: &[i32]) -> Fields<'a> {
        let mut f = self.clone();
        for n in path {
            f = f.sub(*n);
        }
        f
    }

    pub fn all(&self, num: i32) -> impl Iterator<Item = &'a [u8]> + '_ {
        self.0.iter().filter(move |f| f.num == num && f.wt == 2).map(|f| f.b)
    }

    pub fn ext(&self, num: i32, key: &str) -> String {
        self.all(num).map(Fields::parse).find(|e| e.bytes(1) == key.as_bytes()).map(|e| e.str(2)).unwrap_or_default()
    }
}

#[derive(Clone, Debug, Default)]
pub struct Pb(pub Vec<u8>);

impl Pb {
    pub fn new() -> Self {
        Self::default()
    }

    fn raw_varint(&mut self, mut v: u64) {
        loop {
            let byte = (v & 0x7f) as u8;
            v >>= 7;
            self.0.push(if v != 0 { byte | 0x80 } else { byte });
            if v == 0 {
                break;
            }
        }
    }

    pub fn varint(mut self, field: u32, v: u64) -> Self {
        self.raw_varint(u64::from(field) << 3);
        self.raw_varint(v);
        self
    }

    pub fn bytes(mut self, field: u32, b: impl AsRef<[u8]>) -> Self {
        let b = b.as_ref();
        self.raw_varint(u64::from(field) << 3 | 2);
        self.raw_varint(b.len() as u64);
        self.0.extend_from_slice(b);
        self
    }

    pub fn str(self, field: u32, s: &str) -> Self {
        self.bytes(field, s)
    }

    pub fn double(mut self, field: u32, v: f64) -> Self {
        self.raw_varint(u64::from(field) << 3 | 1);
        self.0.extend_from_slice(&v.to_le_bytes());
        self
    }

    pub fn kv(self, field: u32, k: &str, v: &str) -> Self {
        self.bytes(field, Pb::new().str(1, k).str(2, v))
    }

    pub fn text(self, field: u32, s: &str) -> Self {
        self.bytes(field, Pb::new().str(1, s))
    }

    pub fn raw(mut self, b: impl AsRef<[u8]>) -> Self {
        self.0.extend_from_slice(b.as_ref());
        self
    }
}

impl AsRef<[u8]> for Pb {
    fn as_ref(&self) -> &[u8] {
        &self.0
    }
}

pub fn lz4_block(b: &[u8]) -> Vec<u8> {
    fn length(b: &[u8], p: &mut usize, base: usize) -> Option<usize> {
        let mut n = base;
        if base == 15 {
            loop {
                let c = *b.get(*p)?;
                *p += 1;
                n += usize::from(c);
                if c != 255 {
                    break;
                }
            }
        }
        Some(n)
    }

    fn run(b: &[u8]) -> Option<Vec<u8>> {
        let (mut out, mut p) = (Vec::with_capacity(b.len() * 3), 0);
        while p < b.len() {
            let token = usize::from(b[p]);
            p += 1;
            let lit = length(b, &mut p, token >> 4)?;
            out.extend_from_slice(b.get(p..p.checked_add(lit)?)?);
            p += lit;
            if p >= b.len() {
                break;
            }
            let off = usize::from(*b.get(p)?) | usize::from(*b.get(p + 1)?) << 8;
            p += 2;
            if off == 0 || off > out.len() {
                return None;
            }
            let n = length(b, &mut p, token & 15)? + 4;
            let start = out.len() - off;
            for i in 0..n {
                out.push(out[start + i]);
            }
        }
        Some(out)
    }
    run(b).unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ida_y_vuelta() {
        let b = Pb::new().varint(1, u64::MAX).str(2, "hola").double(3, 0.5).kv(9, "s:a", "b").varint(300, 0);
        let f = Fields::try_parse(&b.0).unwrap();
        assert_eq!((f.varint(1), f.str(2), f.ext(9, "s:a"), f.0.len()), (u64::MAX, "hola".into(), "b".into(), 5));
        assert_eq!(f.0[4].num, 300);
        assert_eq!(f.varint_or(8, 7), 7);
    }

    #[test]
    fn danado_conserva_lo_leido() {
        let mut b = Pb::new().varint(1, 5).str(2, "hola").0;
        b.truncate(b.len() - 1);
        assert!(Fields::try_parse(&b).is_none());
        assert_eq!(Fields::parse(&b).varint(1), 5);
        for n in 0..=255u8 {
            Fields::parse(&[n, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 1]);
        }
    }

    #[test]
    fn lz4() {
        assert_eq!(lz4_block(&[0x44, b'a', b'b', b'c', b'd', 4, 0, 0x10, b'!']), b"abcdabcdabcd!");
        assert_eq!(lz4_block(&[0x1f, b'a', 1, 0, 3, 0x10, b'z']), [vec![b'a'; 23], vec![b'z']].concat());
        assert!(lz4_block(&[0x10, b'a', 9, 0]).is_empty());
        assert!(lz4_block(&[0xf0, 255]).is_empty());
    }
}
