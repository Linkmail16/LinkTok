#[derive(Clone, Copy)]
pub(crate) struct Atom {
    pub body: usize,
    pub end: usize,
}

pub(crate) fn u32_at(d: &[u8], i: usize) -> u32 {
    d.get(i..i + 4).map_or(0, |b| u32::from_be_bytes([b[0], b[1], b[2], b[3]]))
}

fn put(d: &mut [u8], i: usize, v: u32) {
    if let Some(b) = d.get_mut(i..i + 4) {
        b.copy_from_slice(&v.to_be_bytes());
    }
}

fn byte(d: &[u8], i: usize) -> u8 {
    d.get(i).copied().unwrap_or(0xff)
}

fn children(d: &[u8], mut from: usize, to: usize, kind: &[u8; 4]) -> Vec<Atom> {
    let mut out = Vec::new();
    while from + 8 <= to {
        let n = u32_at(d, from) as usize;
        if n < 8 || from + n > to {
            break;
        }
        if &d[from + 4..from + 8] == kind {
            out.push(Atom { body: from + 8, end: from + n });
        }
        from += n;
    }
    out
}

fn child(d: &[u8], b: Option<Atom>, kind: &[u8; 4]) -> Option<Atom> {
    let b = b?;
    children(d, b.body, b.end, kind).into_iter().next()
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Head {
    Partial,
    Elsewhere,
    Size(usize),
}

pub fn head_size(d: &[u8]) -> Head {
    let mut at = 0;
    while at + 8 <= d.len() {
        let n = u32_at(d, at) as usize;
        let kind = &d[at + 4..at + 8];
        if n < 8 || !matches!(kind, b"ftyp" | b"moov" | b"free" | b"skip") {
            return Head::Elsewhere;
        }
        if kind == b"moov" {
            return if at + n <= d.len() { Head::Size(at + n) } else { Head::Partial };
        }
        at += n;
    }
    Head::Partial
}

fn packet_ticks(d: &[u8], stbl: Option<Atom>, scale: u32) -> f64 {
    const RATES: [u32; 13] = [96000, 88200, 64000, 48000, 44100, 32000, 24000, 22050, 16000, 12000, 11025, 8000, 7350];
    let Some(stsd) = child(d, stbl, b"stsd") else { return 0.0 };
    let Some(es) = d[stsd.body..stsd.end].windows(4).position(|w| w == b"esds").map(|i| i + stsd.body) else { return 0.0 };
    for i in es + 8..stsd.end.saturating_sub(3) {
        if d[i] != 0x04 {
            continue;
        }
        let mut p = i + 1;
        while p < stsd.end && d[p] & 0x80 != 0 {
            p += 1;
        }
        p += 1 + 13;
        if p + 4 >= stsd.end || d[p] != 0x05 {
            continue;
        }
        p += 1;
        while p < stsd.end && d[p] & 0x80 != 0 {
            p += 1;
        }
        p += 1;
        let bits = u32_at(d, p);
        let (kind, freq, ext) = (bits >> 27, (bits >> 23) & 15, (bits >> 15) & 15);
        let sbr = kind == 5 || kind == 29;
        let index = if sbr { ext } else { freq } as usize;
        if (kind != 2 && !sbr) || index > 12 {
            return 0.0;
        }
        return if sbr { 2048.0 } else { 1024.0 } * scale as f64 / RATES[index] as f64;
    }
    0.0
}

pub fn fix(d: &mut [u8]) -> bool {
    let Some(moov) = children(d, 0, d.len(), b"moov").into_iter().next() else { return false };
    let traks = children(d, moov.body, moov.end, b"trak");
    let Some(mvhd) = child(d, Some(moov), b"mvhd") else { return false };
    if byte(d, mvhd.body) != 0 {
        return false;
    }
    let mdia = |d: &[u8], t: Atom| child(d, Some(t), b"mdia");
    let is_sound =
        |d: &[u8], t: Atom| child(d, mdia(d, t), b"hdlr").is_some_and(|h| d.get(h.body + 8..h.body + 12) == Some(b"soun".as_slice()));

    let (mut ratio, mut nominal, mut audios) = (0f64, 0f64, 0);
    let mut stts = None;
    for &t in &traks {
        let (Some(mdhd), Some(tkhd)) = (child(d, mdia(d, t), b"mdhd"), child(d, Some(t), b"tkhd")) else { return false };
        if byte(d, mdhd.body) != 0 || byte(d, tkhd.body) != 0 {
            return false;
        }
        if !is_sound(d, t) {
            continue;
        }
        audios += 1;
        if audios > 1 {
            return false;
        }
        let stbl = child(d, child(d, mdia(d, t), b"minf"), b"stbl");
        nominal = packet_ticks(d, stbl, u32_at(d, mdhd.body + 12));
        let Some(s) = child(d, stbl, b"stts") else { return false };
        if nominal <= 0.0 {
            return false;
        }
        let n = u32_at(d, s.body + 4) as usize;
        if s.body + 8 + n * 8 > s.end {
            return false;
        }
        let (mut sum, mut far, mut all) = (0f64, 0i64, 0i64);
        for i in 0..n {
            let (k, delta) = (u32_at(d, s.body + 8 + i * 8), u32_at(d, s.body + 12 + i * 8));
            all += k as i64;
            if delta as f64 > nominal * 1.15 {
                far += k as i64;
                sum += k as f64 * delta as f64;
            }
        }
        if all < 20 || (far as f64) < all as f64 * 0.8 {
            return false;
        }
        ratio = sum / far as f64 / nominal;
        if (ratio - ratio.round()).abs() < 0.03 * ratio {
            ratio = ratio.round();
        }
        stts = Some(s);
    }
    let Some(stts) = stts else { return false };
    if !(1.15..=8.0).contains(&ratio) {
        return false;
    }

    let shorten = |d: &mut [u8], at: usize| put(d, at, (u32_at(d, at) as f64 / ratio).round() as u32);
    for i in 0..u32_at(d, stts.body + 4) as usize {
        let at = stts.body + 12 + i * 8;
        if u32_at(d, at) as f64 > nominal * 1.15 {
            put(d, at, nominal.round() as u32);
        }
    }
    for &t in &traks {
        let Some(mdhd) = child(d, mdia(d, t), b"mdhd") else { continue };
        if is_sound(d, t) {
            shorten(d, mdhd.body + 16);
        } else {
            put(d, mdhd.body + 12, (u32_at(d, mdhd.body + 12) as f64 * ratio).round() as u32);
        }
        if let Some(tkhd) = child(d, Some(t), b"tkhd") {
            shorten(d, tkhd.body + 20);
        }
        if let Some(elst) = child(d, child(d, Some(t), b"edts"), b"elst").filter(|e| byte(d, e.body) == 0) {
            for i in 0..u32_at(d, elst.body + 4) as usize {
                if elst.body + 8 + (i + 1) * 12 > elst.end {
                    break;
                }
                shorten(d, elst.body + 8 + i * 12);
            }
        }
    }
    shorten(d, mvhd.body + 16);
    true
}
