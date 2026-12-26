use crate::Error;
use flate2::Crc;
use flate2::read::{DeflateDecoder, GzDecoder};
use std::collections::HashSet;
use std::fs::{self, File};
use std::io::{BufReader, Read, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};

fn corrupt(e: impl std::fmt::Display) -> Error {
    Error::Corrupt(format!("paquete: {e}"))
}

pub fn safe(name: &str) -> Result<PathBuf, Error> {
    let bad = || corrupt(format!("ruta no permitida: {name:?}"));
    if name.is_empty() || name.len() > 200 {
        return Err(bad());
    }
    let mut out = PathBuf::new();
    for part in name.split('/') {
        let stem = part.split('.').next().unwrap_or_default().trim_end().to_ascii_uppercase();
        let device = matches!(stem.as_str(), "CON" | "PRN" | "AUX" | "NUL" | "CONIN$" | "CONOUT$")
            || (stem.starts_with("COM") || stem.starts_with("LPT")) && stem.chars().count() == 4;
        if part.is_empty() || part.ends_with(['.', ' ']) || device || part.chars().any(|c| c.is_control() || "\\:*?\"<>|".contains(c)) {
            return Err(bad());
        }
        out.push(part);
    }
    Ok(out)
}

struct Out<'a> {
    dir: &'a Path,
    left: u64,
    seen: HashSet<String>,
    each: &'a mut dyn FnMut(u64) -> bool,
}

impl Out<'_> {
    fn file(&mut self, name: &str, size: u64, exec: bool, mut from: impl Read) -> Result<u32, Error> {
        let path = self.dir.join(safe(name)?);
        if !self.seen.insert(name.to_lowercase()) {
            return Err(corrupt(format!("repetido: {name:?}")));
        }
        self.left = self.left.checked_sub(size).ok_or_else(|| corrupt("ocupa más de lo que dice"))?;
        fs::create_dir_all(path.parent().expect("está dentro de dir"))?;
        let mut f = File::options().write(true).create_new(true).open(&path)?;
        let (mut crc, mut n, mut buf) = (Crc::new(), 0, vec![0; 128 << 10]);
        loop {
            let got = from.read(&mut buf).map_err(corrupt)?;
            if got == 0 {
                break;
            }
            n += got as u64;
            if n > size {
                return Err(corrupt(format!("{name:?} es más grande de lo que dice")));
            }
            crc.update(&buf[..got]);
            f.write_all(&buf[..got])?;
            if !(self.each)(got as u64) {
                return Err(Error::Cancelled);
            }
        }
        if n != size {
            return Err(corrupt(format!("{name:?} está cortado")));
        }

        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            f.set_permissions(fs::Permissions::from_mode(if exec { 0o755 } else { 0o644 }))?;
        }
        let _ = exec;
        f.sync_all()?;
        Ok(crc.sum())
    }
}

pub fn unpack(file: &Path, dir: &Path, max: u64, each: &mut dyn FnMut(u64) -> bool) -> Result<(), Error> {
    fs::create_dir_all(dir)?;
    if fs::read_dir(dir)?.next().is_some() {
        return Err(Error::Disk(format!("{} no está vacía", dir.display())));
    }
    let out = Out { dir, left: max, seen: HashSet::new(), each };
    if file.extension().is_some_and(|e| e == "zip") { zip(file, out) } else { tar_gz(file, out) }
}

fn u16_at(b: &[u8], i: usize) -> u64 {
    u16::from_le_bytes([b[i], b[i + 1]]) as u64
}

fn u32_at(b: &[u8], i: usize) -> u64 {
    u16_at(b, i) | u16_at(b, i + 2) << 16
}

fn zip(file: &Path, mut out: Out) -> Result<(), Error> {
    let mut f = File::open(file)?;
    let len = f.metadata()?.len();
    let tail = len.min(22 + 0xffff);
    f.seek(SeekFrom::End(-(tail as i64)))?;
    let mut b = Vec::new();
    (&mut f).take(tail).read_to_end(&mut b)?;
    let end = (0..=b.len().checked_sub(22).ok_or_else(|| corrupt("no es un .zip"))?).rev().find(|&i| b[i..].starts_with(b"PK\x05\x06"));
    let end = &b[end.ok_or_else(|| corrupt("no es un .zip o está cortado"))?..];
    let (count, size, start) = (u16_at(end, 10), u32_at(end, 12), u32_at(end, 16));
    if size > 16 << 20 || start + size > len {
        return Err(corrupt("índice raro"));
    }
    let mut index = vec![0; size as usize];
    f.seek(SeekFrom::Start(start))?;
    f.read_exact(&mut index).map_err(corrupt)?;
    let mut rest = &index[..];
    for _ in 0..count {
        if rest.len() < 46 || !rest.starts_with(b"PK\x01\x02") {
            return Err(corrupt("índice raro"));
        }
        let (flags, method, crc) = (u16_at(rest, 8), u16_at(rest, 10), u32_at(rest, 16));
        let (packed, size, at) = (u32_at(rest, 20), u32_at(rest, 24), u32_at(rest, 42));
        let mode = u32_at(rest, 38) >> 16;
        let n = u16_at(rest, 28) as usize;
        let next = 46 + n + (u16_at(rest, 30) + u16_at(rest, 32)) as usize;
        if next > rest.len() {
            return Err(corrupt("índice raro"));
        }
        let name = std::str::from_utf8(&rest[46..46 + n]).map_err(corrupt)?;
        rest = &rest[next..];
        if flags & 1 != 0 || !matches!(mode & 0o170000, 0 | 0o100000 | 0o040000) {
            return Err(corrupt(format!("{name:?} no es un archivo normal")));
        }
        if let Some(d) = name.strip_suffix('/') {
            fs::create_dir_all(out.dir.join(safe(d)?))?;
            continue;
        }
        let mut local = [0; 30];
        f.seek(SeekFrom::Start(at))?;
        f.read_exact(&mut local).map_err(corrupt)?;
        if !local.starts_with(b"PK\x03\x04") {
            return Err(corrupt("índice raro"));
        }
        f.seek(SeekFrom::Start(at + 30 + u16_at(&local, 26) + u16_at(&local, 28)))?;
        let data = BufReader::with_capacity(128 << 10, (&mut f).take(packed));
        let got = match method {
            0 => out.file(name, size, mode & 0o100 != 0, data)?,
            8 => out.file(name, size, mode & 0o100 != 0, DeflateDecoder::new(data))?,
            m => return Err(corrupt(format!("compresión {m}"))),
        };
        if got as u64 != crc {
            return Err(corrupt(format!("{name:?} está dañado")));
        }
    }
    Ok(())
}

fn tar_gz(file: &Path, mut out: Out) -> Result<(), Error> {
    let mut r = GzDecoder::new(BufReader::with_capacity(128 << 10, File::open(file)?));
    let mut h = [0u8; 512];
    loop {
        r.read_exact(&mut h).map_err(corrupt)?;
        if h.iter().all(|b| *b == 0) {
            std::io::copy(&mut r, &mut std::io::sink()).map_err(corrupt)?;
            return Ok(());
        }
        let text =
            |a: usize, n: usize| std::str::from_utf8(&h[a..a + n]).map(|s| s.split('\0').next().unwrap_or_default()).map_err(corrupt);
        let octal = |a: usize, n: usize| u64::from_str_radix(text(a, n)?.trim(), 8).map_err(corrupt);
        let sum: u64 = h.iter().enumerate().map(|(i, b)| if (148..156).contains(&i) { 32 } else { *b as u64 }).sum();
        if sum != octal(148, 8)? {
            return Err(corrupt("cabecera dañada"));
        }
        let (size, mode) = (octal(124, 12)?, octal(100, 8)?);
        let mut name = text(0, 100)?.to_string();
        if &h[257..262] == b"ustar" && h[345] != 0 {
            name = format!("{}/{name}", text(345, 155)?);
        }
        match h[156] {
            b'0' | 0 => {
                out.file(&name, size, mode & 0o100 != 0, (&mut r).take(size))?;
                std::io::copy(&mut (&mut r).take(size.next_multiple_of(512) - size), &mut std::io::sink()).map_err(corrupt)?;
            }
            b'5' => fs::create_dir_all(out.dir.join(safe(name.trim_end_matches('/'))?))?,
            _ => return Err(corrupt(format!("{name:?} no es un archivo normal"))),
        }
    }
}

#[cfg(any(feature = "herramientas", test))]
pub mod pack {
    use super::*;
    use flate2::Compression;
    use flate2::write::{DeflateEncoder, GzEncoder};

    pub struct Entry {
        pub name: String,
        pub data: Vec<u8>,
        pub exec: bool,
    }

    const DATE: [u8; 4] = [0, 0, 0x21, 0];

    pub fn zip(entries: &[Entry]) -> Vec<u8> {
        let (mut out, mut index) = (Vec::new(), Vec::new());
        for e in entries {
            let mut z = DeflateEncoder::new(Vec::new(), Compression::best());
            z.write_all(&e.data).unwrap();
            let packed = z.finish().unwrap();
            let (method, body) = if packed.len() < e.data.len() { (8u16, &packed) } else { (0, &e.data) };
            let mut crc = Crc::new();
            crc.update(&e.data);
            let mut common = vec![20, 0, 0, 8];
            common.extend(method.to_le_bytes());
            common.extend(DATE);
            for n in [crc.sum(), body.len() as u32, e.data.len() as u32] {
                common.extend(n.to_le_bytes());
            }
            common.extend((e.name.len() as u16).to_le_bytes());
            common.extend([0, 0]);
            index.extend(b"PK\x01\x02\x14\x03");
            index.extend(&common);
            index.extend([0; 6]);
            let mode: u32 = if e.exec { 0o100755 } else { 0o100644 };
            index.extend((mode << 16).to_le_bytes());
            index.extend((out.len() as u32).to_le_bytes());
            index.extend(e.name.as_bytes());
            out.extend(b"PK\x03\x04");
            out.extend(&common);
            out.extend(e.name.as_bytes());
            out.extend(body);
        }
        let (start, size) = (out.len() as u32, index.len() as u32);
        out.extend(index);
        out.extend(b"PK\x05\x06\0\0\0\0");
        for _ in 0..2 {
            out.extend((entries.len() as u16).to_le_bytes());
        }
        out.extend(size.to_le_bytes());
        out.extend(start.to_le_bytes());
        out.extend([0, 0]);
        out
    }

    pub fn tar_gz(entries: &[Entry]) -> Vec<u8> {
        let mut z = GzEncoder::new(Vec::new(), Compression::best());
        for e in entries {
            z.write_all(&header(&e.name, e.data.len(), if e.exec { 0o755 } else { 0o644 }, b'0')).unwrap();
            z.write_all(&e.data).unwrap();
            z.write_all(&vec![0; e.data.len().next_multiple_of(512) - e.data.len()]).unwrap();
        }
        z.write_all(&[0; 1024]).unwrap();
        z.finish().unwrap()
    }

    pub fn header(name: &str, size: usize, mode: u32, kind: u8) -> [u8; 512] {
        let mut h = [0u8; 512];
        assert!(name.len() <= 100, "nombre largo: {name}");
        let mut put = |at: usize, s: &[u8]| h[at..at + s.len()].copy_from_slice(s);
        put(0, name.as_bytes());
        put(100, format!("{mode:07o}").as_bytes());
        put(108, b"0000000\x000000000\0");
        put(124, format!("{size:011o}").as_bytes());
        put(136, b"00000000000\0        ");
        put(156, &[kind]);
        put(257, b"ustar\x0000");
        let sum: u32 = h.iter().map(|b| *b as u32).sum();
        h[148..156].copy_from_slice(format!("{sum:06o}\0 ").as_bytes());
        h
    }
}

#[cfg(test)]
mod tests {
    use super::pack::{Entry, header};
    use super::*;

    struct Tmp(PathBuf);
    impl Tmp {
        fn new(name: &str) -> Self {
            let d = std::env::temp_dir().join(format!("lk-update-{name}-{}", std::process::id()));
            let _ = fs::remove_dir_all(&d);
            fs::create_dir_all(&d).unwrap();
            Self(d)
        }

        fn open(&self, ext: &str, data: &[u8], max: u64) -> Result<(), Error> {
            let _ = fs::remove_dir_all(self.0.join("d"));
            let f = self.0.join(format!("p.{ext}"));
            fs::write(&f, data).unwrap();
            unpack(&f, &self.0.join("d"), max, &mut |_| true)
        }
    }

    impl Drop for Tmp {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    fn entries() -> Vec<Entry> {
        let mut x = 1u32;
        let mut next = || {
            x ^= x << 13;
            x ^= x >> 17;
            x ^= x << 5;
            x as u8
        };
        let noise = (0..70_000).map(|_| next()).collect();
        vec![
            Entry { name: "LinkTok.exe".into(), data: noise, exec: true },
            Entry { name: "stickers/uno.webp".into(), data: vec![7; 5000], exec: false },
            Entry { name: "vacío.txt".into(), data: vec![], exec: false },
        ]
    }

    type Pack = fn(&[Entry]) -> Vec<u8>;
    const FORMATS: [(&str, Pack); 2] = [("zip", pack::zip), ("tar.gz", pack::tar_gz)];

    #[test]
    fn go_and_come() {
        let t = Tmp::new("ida");
        for (ext, pack) in FORMATS {
            t.open(ext, &pack(&entries()), 75_000).unwrap();
            for e in entries() {
                assert_eq!(fs::read(t.0.join("d").join(&e.name)).unwrap(), e.data, "{ext}: {}", e.name);
            }
        }
    }

    #[test]
    fn hostile_paths_stay_out() {
        for n in [
            "../x",
            "a/../../x",
            "/x",
            "C:/x",
            "c:x",
            "..",
            ".",
            "a/./b",
            "a\\..\\x",
            "\\\\srv\\x",
            "a//b",
            "a/",
            "",
            "x:flujo",
            "nul",
            "a/CON.txt",
            "com1",
            "LPT9.x",
            "a.",
            "a ",
            "..\u{0}",
            "a\nb",
            "x?",
            "x*",
        ] {
            assert!(safe(n).is_err(), "{n:?}");
        }
        for n in ["a", "a/b.txt", ".oculto", "..a", "a..b/c", "común.txt", "comida"] {
            assert!(safe(n).is_ok(), "{n:?}");
        }
        let t = Tmp::new("rutas");
        for (ext, pack) in FORMATS {
            for name in ["../fuera.txt", "a/../../fuera.txt", "C:/fuera.txt", "/fuera.txt"] {
                let e = t.open(ext, &pack(&[Entry { name: name.into(), data: vec![1], exec: false }]), 100);
                assert!(matches!(e, Err(Error::Corrupt(_))), "{ext} {name}");
                assert!(!t.0.join("fuera.txt").exists());
            }
        }
    }

    #[test]
    fn cut_touched_or_too_big() {
        let t = Tmp::new("cortado");
        for (ext, pack) in FORMATS {
            let good = pack(&entries());
            for n in [0, 10, 21, 600, good.len() / 2, good.len() - 30, good.len() - 1] {
                assert!(t.open(ext, &good[..n], 75_000).is_err(), "{ext} cortado en {n}");
            }
            assert!(t.open(ext, &good, 74_999).is_err(), "{ext}: ocupa más de lo dicho");
            let mut touched = good.clone();
            touched[40_000] ^= 1;
            assert!(t.open(ext, &touched, 75_000).is_err(), "{ext} tocado");
            let twice =
                pack(&[Entry { name: "a".into(), data: vec![1], exec: false }, Entry { name: "A".into(), data: vec![2], exec: false }]);
            assert!(t.open(ext, &twice, 75_000).is_err(), "{ext} repetido");
        }
    }

    #[test]
    fn links_are_refused() {
        use flate2::{Compression, write::GzEncoder};
        let t = Tmp::new("enlaces");
        for kind in *b"1236" {
            let mut z = GzEncoder::new(Vec::new(), Compression::fast());
            z.write_all(&header("enlace", 0, 0o777, kind)).unwrap();
            z.write_all(&[0; 1024]).unwrap();
            assert!(t.open("tar.gz", &z.finish().unwrap(), 100).is_err());
        }
        let mut z = pack::zip(&[Entry { name: "enlace".into(), data: b"/etc/passwd".to_vec(), exec: false }]);
        let at = z.windows(4).position(|w| w == b"PK\x01\x02").unwrap() + 38;
        z[at..at + 4].copy_from_slice(&(0o120777u32 << 16).to_le_bytes());
        assert!(t.open("zip", &z, 100).is_err());
    }
}
