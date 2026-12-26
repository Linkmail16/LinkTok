use crate::Error;
use crate::http::Client;
use crate::manifest::{Package, hex};
use ring::digest::{Context, SHA256};
use std::fs::{self, File, OpenOptions};
use std::io::{Read, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};
use std::time::Duration;

const TRIES: u32 = 5;

pub fn package(c: &Client, url: &str, p: &Package, dir: &Path, mut progress: impl FnMut(u64, u64) -> bool) -> Result<PathBuf, Error> {
    let done = dir.join(&p.file);
    if done.metadata().is_ok_and(|m| m.len() == p.size) && sha256(&done)? == p.sha256 {
        progress(p.size, p.size);
        return Ok(done);
    }
    fs::create_dir_all(dir)?;
    let part = dir.join(format!("{}.parte", p.file));
    let have = part.metadata().map_or(0, |m| m.len());
    if free_space(dir).is_some_and(|f| f < p.size.saturating_sub(have) + (8 << 20)) {
        return Err(Error::NoSpace(p.size - have.min(p.size) + (8 << 20)));
    }
    let mut again = false;
    loop {
        fetch(c, url, p, &part, &mut progress)?;
        if sha256(&part)? == p.sha256 {
            break;
        }
        fs::remove_file(&part)?;
        if again {
            return Err(Error::Corrupt(format!("{} no coincide con su SHA-256", p.file)));
        }
        again = true;
    }
    fs::rename(&part, &done)?;
    Ok(done)
}

fn fetch(c: &Client, url: &str, p: &Package, part: &Path, progress: &mut impl FnMut(u64, u64) -> bool) -> Result<(), Error> {
    let mut f = OpenOptions::new().create(true).write(true).truncate(false).open(part)?;
    let mut at = f.metadata()?.len();
    let mut tries = 0;
    let wait = |at: u64, tries: &mut u32, e: Error, progress: &mut dyn FnMut(u64, u64) -> bool| {
        *tries += 1;
        log::info!("descarga cortada en {at}: {e}");
        if *tries >= TRIES {
            return Err(e);
        }
        for _ in 0..(5u32 << *tries) {
            if !progress(at, p.size) {
                return Err(Error::Cancelled);
            }
            std::thread::sleep(Duration::from_millis(100));
        }
        Ok(())
    };
    loop {
        if at > p.size {
            (at, _) = (0, f.set_len(0)?);
        }
        if at == p.size {
            f.sync_all()?;
            return Ok(());
        }
        let range = format!("bytes={at}-");
        let headers = [("Range", range.as_str())];
        let mut r = match c.get(url, if at > 0 { &headers } else { &[] }) {
            Ok(r) => r,
            Err(e @ Error::Offline(_)) => {
                wait(at, &mut tries, e, progress)?;
                continue;
            }
            Err(e) => return Err(e),
        };
        match r.status {
            206 if r.header("content-range").is_some_and(|v| v.starts_with(&format!("bytes {at}-"))) => {}
            200 => (at, _) = (0, f.set_len(0)?),
            206 | 416 => {
                f.set_len(0)?;
                at = 0;
                wait(at, &mut tries, Error::Server(r.status), progress)?;
                continue;
            }
            404 => return Err(Error::NoRelease),
            c @ (408 | 429 | 500..=599) => {
                wait(at, &mut tries, Error::Server(c), progress)?;
                continue;
            }
            c => return Err(Error::Server(c)),
        }
        f.seek(SeekFrom::Start(at))?;
        let mut buf = vec![0; 128 << 10];
        let cut = loop {
            if !progress(at, p.size) {
                return Err(Error::Cancelled);
            }
            match r.read(&mut buf) {
                Ok(0) => break "se acabó antes de tiempo".to_string(),
                Ok(n) => {
                    if at + n as u64 > p.size {
                        return Err(Error::Corrupt(format!("{} es más grande de lo que debe", p.file)));
                    }
                    f.write_all(&buf[..n])?;
                    at += n as u64;
                    tries = 0;
                }
                Err(e) => break e.to_string(),
            }
            if at == p.size {
                progress(at, p.size);
                break String::new();
            }
        };
        if at < p.size {
            wait(at, &mut tries, Error::Offline(cut), progress)?;
        }
    }
}

pub fn sha256(path: &Path) -> Result<String, Error> {
    let mut f = File::open(path)?;
    let mut h = Context::new(&SHA256);
    let mut buf = vec![0; 256 << 10];
    loop {
        match f.read(&mut buf)? {
            0 => return Ok(hex(h.finish().as_ref())),
            n => h.update(&buf[..n]),
        }
    }
}

pub fn free_space(dir: &Path) -> Option<u64> {
    let dir = dir.ancestors().find(|d| d.is_dir())?;
    #[cfg(windows)]
    {
        use std::os::windows::ffi::OsStrExt;
        let w: Vec<u16> = dir.as_os_str().encode_wide().chain([0]).collect();
        let mut free = 0;
        let ok = unsafe {
            windows_sys::Win32::Storage::FileSystem::GetDiskFreeSpaceExW(w.as_ptr(), &mut free, std::ptr::null_mut(), std::ptr::null_mut())
        };
        (ok != 0).then_some(free)
    }

    #[cfg(unix)]
    {
        use std::os::unix::ffi::OsStrExt;
        let c = std::ffi::CString::new(dir.as_os_str().as_bytes()).ok()?;
        let mut s: libc::statvfs = unsafe { std::mem::zeroed() };
        #[allow(clippy::unnecessary_cast)]
        (unsafe { libc::statvfs(c.as_ptr(), &mut s) } == 0).then(|| s.f_bavail as u64 * s.f_frsize as u64)
    }
}
