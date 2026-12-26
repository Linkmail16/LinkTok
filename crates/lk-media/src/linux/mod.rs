mod audio;
#[rustfmt::skip]
mod av;
mod decode;
mod egl;
mod gl;
mod va;

use crate::demux::VideoInfo;
use crate::frame::VideoDecoder;
use parking_lot::{Condvar, Mutex};
use std::ffi::{CStr, c_void};
use std::fs::File;
use std::os::unix::fs::{FileExt, OpenOptionsExt};
use std::path::{Path, PathBuf};
use std::time::Duration;

pub(crate) use crate::frame::Sound;
pub(crate) use audio::Output;
pub(crate) use decode::{AudioDecoder, Picture};
pub(crate) use gl::View;
pub(crate) type Result<T> = std::result::Result<T, String>;

pub(crate) fn init_thread() {}

pub(crate) fn video_decoder(info: &VideoInfo) -> Result<Box<dyn VideoDecoder>> {
    Ok(Box::new(decode::Decoder::new(info)?))
}

pub(crate) fn hardware_hevc() -> bool {
    va::card().is_some_and(|c| c.hevc)
}

pub(crate) fn warm_up() -> bool {
    va::card().is_some()
}

pub(crate) fn gpu_name() -> String {
    va::card().map_or_else(|| "ninguna".into(), |c| c.name.clone())
}

pub(crate) struct Alive(());
impl Alive {
    pub fn new() -> Self {
        Alive(())
    }
}

#[derive(Clone, Copy)]
struct Library(*mut c_void);
unsafe impl Send for Library {}
unsafe impl Sync for Library {}
impl Library {
    fn open(name: &CStr) -> Option<Self> {
        let lib = unsafe { libc::dlopen(name.as_ptr(), libc::RTLD_NOW | libc::RTLD_LOCAL) };
        (!lib.is_null()).then_some(Self(lib))
    }

    fn find(self, name: &CStr) -> Option<*mut c_void> {
        let at = unsafe { libc::dlsym(self.0, name.as_ptr()) };
        (!at.is_null()).then_some(at)
    }
}

macro_rules! functions {
    ($(#[$doc:meta])* struct $name:ident { $($f:ident: fn($($a:ty),*) $(-> $r:ty)?,)* }) => {
        $(#[$doc])*
        #[allow(non_snake_case)]
        struct $name { $($f: unsafe extern "C" fn($($a),*) $(-> $r)?,)* }
        impl $name {
            fn load(lib: $crate::os::Library) -> Option<Self> {
                Some(Self { $($f: {
                    let name = std::ffi::CStr::from_bytes_with_nul(concat!(stringify!($f), "\0").as_bytes()).ok()?;
                    unsafe { std::mem::transmute::<*mut std::ffi::c_void, unsafe extern "C" fn($($a),*) $(-> $r)?>(lib.find(name)?) }
                },)* })
            }
        }
    };
}
use functions;

pub(crate) struct Tick(Mutex<bool>, Condvar);
impl Tick {
    pub fn new() -> Self {
        Self(Mutex::new(false), Condvar::new())
    }

    pub fn set(&self) {
        *self.0.lock() = true;
        self.1.notify_one();
    }
}

pub(crate) struct Timer(());
impl Timer {
    pub fn new() -> Self {
        Self(())
    }

    pub fn wait(&self, tick: &Tick, out: Option<&Output>, us: Option<i64>) {
        let mut set = tick.0.lock();
        if !*set {
            match us.or(out.map(|_| 1_000_000)) {
                Some(us) => {
                    let us = us.clamp(300, out.map_or(1_000_000, Output::patience));
                    tick.1.wait_for(&mut set, Duration::from_micros(us as u64));
                }
                None => tick.1.wait(&mut set),
            }
        }
        *set = false;
    }
}

pub(crate) fn urgent_thread() {
    unsafe { libc::setpriority(libc::PRIO_PROCESS, 0, -5) };
}

pub(crate) fn read_at(file: &File, buf: &mut [u8], at: u64) -> std::io::Result<usize> {
    file.read_at(buf, at)
}

pub(crate) fn write_at(file: &File, data: &[u8], at: u64) -> std::io::Result<usize> {
    file.write_at(data, at)
}

pub(crate) fn part_file(path: &Path, total: u64) -> std::io::Result<File> {
    let file = File::options().read(true).write(true).create_new(true).mode(0o600).open(path)?;
    let _ = file.set_len(total);
    Ok(file)
}

pub(crate) fn temp_dir() -> PathBuf {
    lk_data::cache_dir().to_owned()
}

pub(crate) fn downloads() -> PathBuf {
    let home = PathBuf::from(std::env::var_os("HOME").unwrap_or_default());
    let config = std::env::var_os("XDG_CONFIG_HOME").map(PathBuf::from).filter(|p| p.is_absolute()).unwrap_or_else(|| home.join(".config"));
    let text = std::fs::read_to_string(config.join("user-dirs.dirs")).unwrap_or_default();
    user_dir(&text, &home).unwrap_or_else(|| home.join("Downloads"))
}

fn user_dir(text: &str, home: &Path) -> Option<PathBuf> {
    let line = text.lines().find_map(|l| l.trim().strip_prefix("XDG_DOWNLOAD_DIR="))?;
    let value = line.trim().trim_matches('"');
    let dir = match value.strip_prefix("$HOME") {
        Some(rest) => home.join(rest.trim_start_matches('/')),
        None => PathBuf::from(value),
    };
    (dir.is_absolute() && dir != home).then_some(dir)
}

pub(crate) fn open_folder(dir: &Path) {
    let dir = dir.to_owned();
    std::thread::spawn(move || {
        if let Err(e) =
            std::process::Command::new("xdg-open").arg(dir).stdout(std::process::Stdio::null()).stderr(std::process::Stdio::null()).status()
        {
            log::warn!("no se pudo abrir la carpeta: {e}");
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn carpeta_de_descargas() {
        let home = Path::new("/home/a");
        let of = |t: &str| user_dir(t, home);
        assert_eq!(
            of("# x\nXDG_DESKTOP_DIR=\"$HOME/Escritorio\"\nXDG_DOWNLOAD_DIR=\"$HOME/Descargas\"\n"),
            Some("/home/a/Descargas".into())
        );
        assert_eq!(of("XDG_DOWNLOAD_DIR=\"/datos/bajadas\""), Some("/datos/bajadas".into()));
        assert_eq!(of("XDG_DOWNLOAD_DIR=\"$HOME/\""), None);
        assert_eq!(of(""), None);
    }
}
