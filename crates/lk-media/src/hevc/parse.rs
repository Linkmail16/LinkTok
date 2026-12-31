use crate::bits::{Bits, unescape};
use std::sync::Arc;

#[derive(Clone, Default, Debug, PartialEq)]
pub struct Rps {
    pub before: Vec<(i32, bool)>,
    pub after: Vec<(i32, bool)>,
    pub ref_count: u8,
}

#[derive(Clone, PartialEq)]
pub struct ScalingLists {
    pub s0: [[u8; 16]; 6],
    pub s1: [[u8; 64]; 6],
    pub s2: [[u8; 64]; 6],
    pub s3: [[u8; 64]; 2],
    pub dc2: [u8; 6],
    pub dc3: [u8; 2],
}

#[rustfmt::skip]
const INTRA: [u8; 64] = [
    16, 16, 16, 16, 16, 16, 16, 16, 16, 16, 17, 16, 17, 16, 17, 18, 17, 18, 18, 17, 18, 21, 19, 20, 21, 20, 19, 21, 24, 22, 22, 24,
    24, 22, 22, 24, 25, 25, 27, 30, 27, 25, 25, 29, 31, 35, 35, 31, 29, 36, 41, 44, 41, 36, 47, 54, 54, 47, 65, 70, 65, 88, 88, 115,
];
#[rustfmt::skip]
const INTER: [u8; 64] = [
    16, 16, 16, 16, 16, 16, 16, 16, 16, 16, 17, 17, 17, 17, 17, 18, 18, 18, 18, 18, 18, 20, 20, 20, 20, 20, 20, 20, 24, 24, 24, 24,
    24, 24, 24, 24, 25, 25, 25, 25, 25, 25, 25, 28, 28, 28, 28, 28, 28, 33, 33, 33, 33, 33, 41, 41, 41, 41, 54, 54, 54, 71, 71, 91,
];

impl Default for ScalingLists {
    fn default() -> Self {
        let six = [INTRA, INTRA, INTRA, INTER, INTER, INTER];
        Self { s0: [[16; 16]; 6], s1: six, s2: six, s3: [INTRA, INTER], dc2: [16; 6], dc3: [16; 2] }
    }
}

impl ScalingLists {
    fn read(r: &mut Bits) -> Self {
        let mut me = Self::default();
        let standard = Self::default();
        for size in 0..4usize {
            for m in 0..if size == 3 { 2 } else { 6usize } {
                if !r.bit() {
                    let delta = r.ue() as usize;
                    let from = m.saturating_sub(delta);
                    let src = if delta == 0 { standard.clone() } else { me.clone() };
                    match size {
                        0 => me.s0[m] = src.s0[from],
                        1 => me.s1[m] = src.s1[from],
                        2 => (me.s2[m], me.dc2[m]) = (src.s2[from], src.dc2[from]),
                        _ => (me.s3[m], me.dc3[m]) = (src.s3[from], src.dc3[from]),
                    }
                    continue;
                }
                let mut next = 8i32;
                if size > 1 {
                    next = (r.se() + 8) & 255;
                    if size == 2 { me.dc2[m] = next as u8 } else { me.dc3[m] = next as u8 }
                }
                for i in 0..if size == 0 { 16 } else { 64 } {
                    next = (next + r.se()) & 255;
                    match size {
                        0 => me.s0[m][i] = next as u8,
                        1 => me.s1[m][i] = next as u8,
                        2 => me.s2[m][i] = next as u8,
                        _ => me.s3[m][i] = next as u8,
                    }
                }
            }
        }
        me
    }
}

#[derive(Clone, Default, PartialEq)]
pub struct Sps {
    pub id: u32,
    pub chroma: u32,
    pub separate_planes: bool,
    pub width: u32,
    pub height: u32,
    pub crop: [u32; 4],
    pub depth_luma: u32,
    pub depth_chroma: u32,
    pub poc_bits: u32,
    pub max_dec: u32,
    pub reorder: u32,
    pub min_cb: u32,
    pub diff_cb: u32,
    pub min_tb: u32,
    pub diff_tb: u32,
    pub depth_inter: u32,
    pub depth_intra: u32,
    pub scaling: Option<Arc<ScalingLists>>,
    pub amp: bool,
    pub sao: bool,
    pub pcm: Option<Pcm>,
    pub rps: Vec<Rps>,
    pub long_term: bool,
    pub lt_sps: Vec<(u32, bool)>,
    pub temporal_mvp: bool,
    pub strong_intra: bool,
    pub matrix: u8,
    pub transfer: u8,
    pub full_range: bool,
}

#[derive(Clone, Default, PartialEq)]
pub struct Pcm {
    pub luma: u32,
    pub chroma: u32,
    pub min_cb: u32,
    pub diff_cb: u32,
    pub no_filter: bool,
}

fn profile_tier_level(r: &mut Bits, layers: u32) {
    r.skip(88 + 8);
    let present: Vec<(bool, bool)> = (0..layers).map(|_| (r.bit(), r.bit())).collect();
    if layers > 0 {
        r.skip(2 * (8 - layers as usize));
    }
    for (profile, level) in present {
        r.skip(if profile { 88 } else { 0 } + if level { 8 } else { 0 });
    }
}

fn read_rps(r: &mut Bits, index: usize, sets: &[Rps], in_slice: bool) -> Option<Rps> {
    let mut out = Rps::default();
    if index > 0 && r.bit() {
        let back = if in_slice { r.ue() as usize + 1 } else { 1 };
        let negative = r.bit();
        let abs = r.ue() as i32 + 1;
        let delta = if negative { -abs } else { abs };
        let base = sets.get(index.checked_sub(back)?)?;
        let count = base.before.len() + base.after.len();
        out.ref_count = count as u8;
        let flags: Vec<(bool, bool)> = (0..=count)
            .map(|_| {
                let used = r.bit();
                (used, used || r.bit())
            })
            .collect();
        let neg = base.before.len();
        let mut put = |poc: i32, (used, keep): (bool, bool), want: i32| {
            if keep && poc.signum() == want {
                if want < 0 { out.before.push((poc, used)) } else { out.after.push((poc, used)) }
            }
        };
        for (j, p) in base.after.iter().enumerate().rev() {
            put(p.0 + delta, flags[neg + j], -1);
        }
        put(delta, flags[count], -1);
        for (j, p) in base.before.iter().enumerate() {
            put(p.0 + delta, flags[j], -1);
        }
        for (j, p) in base.before.iter().enumerate().rev() {
            put(p.0 + delta, flags[j], 1);
        }
        put(delta, flags[count], 1);
        for (j, p) in base.after.iter().enumerate() {
            put(p.0 + delta, flags[neg + j], 1);
        }
    } else {
        let (n0, n1) = (r.ue(), r.ue());
        if n0 > 16 || n1 > 16 {
            return None;
        }
        let mut list = |n: u32, sign: i32| {
            let mut poc = 0;
            (0..n)
                .map(|_| {
                    poc += sign * (r.ue() as i32 + 1);
                    (poc, r.bit())
                })
                .collect()
        };
        out.before = list(n0, -1);
        out.after = list(n1, 1);
    }
    (out.before.len() + out.after.len() <= 16).then_some(out)
}

impl Sps {
    pub fn parse(nal: &[u8]) -> Option<Self> {
        let d = unescape(nal, usize::MAX);
        let mut r = Bits::new(&d);
        let mut s = Sps { matrix: 2, transfer: 2, ..Default::default() };
        r.skip(16 + 4);
        let layers = r.u(3);
        r.skip(1);
        profile_tier_level(&mut r, layers);
        s.id = r.ue();
        s.chroma = r.ue();
        if s.chroma == 3 {
            s.separate_planes = r.bit();
        }
        s.width = r.ue();
        s.height = r.ue();
        if r.bit() {
            let (x, y) = (if matches!(s.chroma, 1 | 2) { 2 } else { 1 }, if s.chroma == 1 { 2 } else { 1 });
            for (i, k) in [x, x, y, y].into_iter().enumerate() {
                s.crop[i] = r.ue().checked_mul(k)?;
            }
        }
        s.depth_luma = r.ue() + 8;
        s.depth_chroma = r.ue() + 8;
        s.poc_bits = r.ue() + 4;
        for _ in if r.bit() { 0 } else { layers }..=layers {
            s.max_dec = r.ue() + 1;
            s.reorder = r.ue();
            r.ue();
        }
        s.min_cb = r.ue() + 3;
        s.diff_cb = r.ue();
        s.min_tb = r.ue() + 2;
        s.diff_tb = r.ue();
        s.depth_inter = r.ue();
        s.depth_intra = r.ue();
        if r.bit() {
            s.scaling = Some(Arc::new(if r.bit() { ScalingLists::read(&mut r) } else { Default::default() }));
        }
        s.amp = r.bit();
        s.sao = r.bit();
        if r.bit() {
            s.pcm = Some(Pcm { luma: r.u(4) + 1, chroma: r.u(4) + 1, min_cb: r.ue() + 3, diff_cb: r.ue(), no_filter: r.bit() });
        }
        let sets = r.ue();
        if sets > 64 {
            return None;
        }
        for i in 0..sets as usize {
            let mut set = read_rps(&mut r, i, &s.rps, false)?;
            set.ref_count = 0;
            s.rps.push(set);
        }
        s.long_term = r.bit();
        if s.long_term {
            let n = r.ue();
            if n > 32 {
                return None;
            }
            s.lt_sps = (0..n).map(|_| (r.u(s.poc_bits), r.bit())).collect();
        }
        s.temporal_mvp = r.bit();
        s.strong_intra = r.bit();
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
                    r.skip(8);
                    s.transfer = r.u(8) as u8;
                    s.matrix = r.u(8) as u8;
                }
            }
        }
        let sane = !r.overrun()
            && s.id < 16
            && (16..=8192).contains(&s.width)
            && (16..=8192).contains(&s.height)
            && s.min_cb + s.diff_cb <= 6
            && s.max_dec <= 16
            && s.poc_bits <= 16
            && s.crop[0] + s.crop[1] < s.width
            && s.crop[2] + s.crop[3] < s.height;
        sane.then_some(s)
    }

    pub fn deep(&self) -> bool {
        self.depth_luma == 10
    }

    pub fn visible(&self) -> (u32, u32) {
        (self.width - self.crop[0] - self.crop[1], self.height - self.crop[2] - self.crop[3])
    }

    fn ctbs(&self) -> u32 {
        let k = self.min_cb + self.diff_cb;
        self.width.div_ceil(1 << k) * self.height.div_ceil(1 << k)
    }
}

#[derive(Clone, Default)]
pub struct Pps {
    pub id: u32,
    pub sps: u32,
    pub dependent_slices: bool,
    pub output_flag: bool,
    pub extra_bits: u32,
    pub sign_hiding: bool,
    pub cabac_init: bool,
    pub l0: u32,
    pub l1: u32,
    pub init_qp: i32,
    pub constrained_intra: bool,
    pub transform_skip: bool,
    pub cu_qp_delta: bool,
    pub cu_qp_depth: u32,
    pub cb_qp: i32,
    pub cr_qp: i32,
    pub slice_chroma_qp: bool,
    pub weighted: bool,
    pub weighted_bi: bool,
    pub transquant_bypass: bool,
    pub tiles: Option<Tiles>,
    pub wavefront: bool,
    pub filter_across_slices: bool,
    pub deblock_override: bool,
    pub deblock_off: bool,
    pub beta: i32,
    pub tc: i32,
    pub scaling: Option<Arc<ScalingLists>>,
    pub lists_modification: bool,
    pub merge_level: u32,
    pub header_extension: bool,
}

#[derive(Clone, Default)]
pub struct Tiles {
    pub cols: u32,
    pub rows: u32,
    pub uniform: bool,
    pub widths: Vec<u32>,
    pub heights: Vec<u32>,
    pub filter_across: bool,
}

impl Pps {
    pub fn parse(nal: &[u8]) -> Option<Self> {
        let d = unescape(nal, usize::MAX);
        let mut r = Bits::new(&d);
        r.skip(16);
        let mut p = Pps { id: r.ue(), sps: r.ue(), ..Default::default() };
        p.dependent_slices = r.bit();
        p.output_flag = r.bit();
        p.extra_bits = r.u(3);
        p.sign_hiding = r.bit();
        p.cabac_init = r.bit();
        p.l0 = r.ue();
        p.l1 = r.ue();
        p.init_qp = r.se();
        p.constrained_intra = r.bit();
        p.transform_skip = r.bit();
        p.cu_qp_delta = r.bit();
        if p.cu_qp_delta {
            p.cu_qp_depth = r.ue();
        }
        p.cb_qp = r.se();
        p.cr_qp = r.se();
        p.slice_chroma_qp = r.bit();
        p.weighted = r.bit();
        p.weighted_bi = r.bit();
        p.transquant_bypass = r.bit();
        let tiles = r.bit();
        p.wavefront = r.bit();
        if tiles {
            let mut t = Tiles { cols: r.ue() + 1, rows: r.ue() + 1, ..Default::default() };
            if t.cols > 20 || t.rows > 22 {
                return None;
            }
            t.uniform = r.bit();
            if !t.uniform {
                t.widths = (1..t.cols).map(|_| r.ue()).collect();
                t.heights = (1..t.rows).map(|_| r.ue()).collect();
            }
            t.filter_across = r.bit();
            p.tiles = Some(t);
        }
        p.filter_across_slices = r.bit();
        if r.bit() {
            p.deblock_override = r.bit();
            p.deblock_off = r.bit();
            if !p.deblock_off {
                p.beta = r.se();
                p.tc = r.se();
            }
        }
        if r.bit() {
            p.scaling = Some(Arc::new(ScalingLists::read(&mut r)));
        }
        p.lists_modification = r.bit();
        p.merge_level = r.ue();
        p.header_extension = r.bit();
        (!r.overrun() && p.id < 64 && p.sps < 16).then_some(p)
    }
}

#[derive(Default, Clone)]
pub struct SliceHead {
    pub first: bool,
    pub pps: u32,
    pub output: bool,
    pub poc_lsb: u32,
    pub rps: Rps,
    pub rps_bits: u32,
    pub long: Vec<LongRef>,
}

#[derive(Default, Clone)]
pub struct LongRef {
    pub lsb: u32,
    pub msb_cycle: Option<u32>,
    pub used: bool,
}

pub fn is_irap(kind: u8) -> bool {
    (16..=23).contains(&kind)
}

pub fn is_idr(kind: u8) -> bool {
    kind == 19 || kind == 20
}

fn log2_up(n: u32) -> u32 {
    if n <= 1 { 0 } else { 32 - (n - 1).leading_zeros() }
}

impl SliceHead {
    pub fn parse(nal: &[u8], sps: &[Option<Arc<Sps>>; 16], pps: &[Option<Arc<Pps>>; 64]) -> Option<Self> {
        let kind = nal[0] >> 1 & 63;
        let d = unescape(nal, 512);
        let mut r = Bits::new(&d);
        r.skip(16);
        let mut h = SliceHead { first: r.bit(), output: true, ..Default::default() };
        if is_irap(kind) {
            r.skip(1);
        }
        h.pps = r.ue();
        let p = pps.get(h.pps as usize)?.as_ref()?;
        let s = sps.get(p.sps as usize)?.as_ref()?;
        if !h.first {
            let dependent = p.dependent_slices && r.bit();
            r.skip(log2_up(s.ctbs()) as usize);
            if dependent {
                return Some(h);
            }
        }
        r.skip(p.extra_bits as usize);
        if r.ue() > 2 {
            return None;
        }
        if p.output_flag {
            h.output = r.bit();
        }
        if s.separate_planes {
            r.skip(2);
        }
        if !is_idr(kind) {
            h.poc_lsb = r.u(s.poc_bits);
            if !r.bit() {
                let from = r.pos();
                h.rps = read_rps(&mut r, s.rps.len(), &s.rps, true)?;
                h.rps_bits = (r.pos() - from) as u32;
            } else {
                let i = r.u(log2_up(s.rps.len() as u32));
                h.rps = s.rps.get(i as usize)?.clone();
            }
            if s.long_term {
                let from_sps = if s.lt_sps.is_empty() { 0 } else { r.ue() };
                let n = from_sps.checked_add(r.ue())?;
                if n > 16 {
                    return None;
                }
                let mut cycle = 0;
                for i in 0..n {
                    let (lsb, used) = if i < from_sps {
                        *s.lt_sps.get(r.u(log2_up(s.lt_sps.len() as u32)) as usize)?
                    } else {
                        (r.u(s.poc_bits), r.bit())
                    };
                    let msb = r.bit();
                    let delta = if msb { r.ue() } else { 0 };
                    cycle = if i == 0 || i == from_sps { delta } else { cycle + delta };
                    h.long.push(LongRef { lsb, msb_cycle: msb.then_some(cycle), used });
                }
            }
        }
        (!r.overrun()).then_some(h)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SPS: &[u8] = &[
        0x42, 0x01, 0x01, 0x01, 0x60, 0x00, 0x00, 0x03, 0x00, 0x90, 0x00, 0x00, 0x03, 0x00, 0x00, 0x03, 0x00, 0x3c, 0xa0, 0x0a, 0x08, 0x0f,
        0x16, 0x59, 0x59, 0xa4, 0x93, 0x2b, 0xc0, 0x5a, 0x02, 0x00, 0x00, 0x03, 0x00, 0x02, 0x00, 0x00, 0x03, 0x00, 0x3c, 0x10,
    ];
    const PPS: &[u8] = &[0x44, 0x01, 0xc1, 0x72, 0xb4, 0x62, 0x40];

    #[test]
    fn cabeceras_de_un_video() {
        let s = Sps::parse(SPS).unwrap();
        assert_eq!((s.visible(), s.chroma, s.depth_luma, s.depth_chroma), ((320, 240), 1, 8, 8));
        assert_eq!((s.matrix, s.transfer, s.full_range), (2, 2, false));
        assert!(Pps::parse(PPS).is_some());
    }

    #[test]
    fn cabeceras_rotas() {
        let mut seed = 5u64;
        let mut roll = |n: usize| {
            seed = seed.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
            (seed >> 33) as usize % n
        };
        for _ in 0..200_000 {
            let (mut s, mut p) = (SPS.to_vec(), PPS.to_vec());
            for _ in 0..1 + roll(3) {
                let i = 2 + roll(s.len() - 2);
                s[i] ^= 1 << roll(8);
                let i = 2 + roll(p.len() - 2);
                p[i] ^= 1 << roll(8);
            }
            let (mut all_s, mut all_p) = (<[Option<Arc<Sps>>; 16]>::default(), [const { None }; 64]);
            if let Some(s) = Sps::parse(&s) {
                let i = s.id as usize;
                all_s[i] = Some(Arc::new(s));
            }
            if let Some(p) = Pps::parse(&p) {
                let i = p.id as usize;
                all_p[i] = Some(Arc::new(p));
            }
            let slice: Vec<u8> = (0..40).map(|i| if i == 0 { (roll(32) as u8) << 1 } else { roll(256) as u8 }).collect();
            let _ = SliceHead::parse(&slice, &all_s, &all_p);
        }
    }
}
