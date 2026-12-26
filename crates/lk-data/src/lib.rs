mod settings;
pub mod vault;

pub use settings::Settings;
use std::path::{Path, PathBuf};
use std::sync::LazyLock;

pub struct Dirs {
    pub data: PathBuf,
    pub cache: PathBuf,
}

impl Dirs {
    pub fn inside(root: &Path) -> Self {
        Self { data: root.join("datos"), cache: root.join("cache") }
    }

    fn find(env: impl Fn(&str) -> Option<PathBuf>) -> Self {
        if let Some(root) = env("LINKTOK_CARPETA") {
            return Self::inside(&root);
        }
        let base = |name: &str| env(name).filter(|p| p.is_absolute());
        if cfg!(windows) {
            let dir = |name| base(name).unwrap_or_else(std::env::temp_dir).join("LinkTok");
            return Self { data: dir("APPDATA"), cache: dir("LOCALAPPDATA").join("cache") };
        }
        let dir =
            |name, home: &str| base(name).or_else(|| Some(base("HOME")?.join(home))).unwrap_or_else(std::env::temp_dir).join("linktok");
        Self { data: dir("XDG_DATA_HOME", ".local/share"), cache: dir("XDG_CACHE_HOME", ".cache") }
    }
}

static DIRS: LazyLock<Dirs> = LazyLock::new(|| Dirs::find(|k| std::env::var_os(k).filter(|v| !v.is_empty()).map(PathBuf::from)));

pub fn data_dir() -> &'static Path {
    &DIRS.data
}

pub fn cache_dir() -> &'static Path {
    &DIRS.cache
}

#[derive(Clone, Copy, Debug)]
pub enum Cache {
    Videos,
    Images,
    Chats,
}

pub fn cache_limit(what: Cache) -> u64 {
    let all = settings().get("app/cacheMb").and_then(|v| v.as_u64()).unwrap_or(1024).max(100) << 20;
    match what {
        Cache::Videos | Cache::Chats => all * 2 / 5,
        Cache::Images => all / 5,
    }
}

pub fn folder_bytes(dir: &Path) -> u64 {
    std::fs::read_dir(dir).into_iter().flatten().flatten().filter_map(|f| f.metadata().ok()).filter(|m| m.is_file()).map(|m| m.len()).sum()
}

pub fn empty_folder(dir: &Path) {
    std::fs::read_dir(dir).into_iter().flatten().flatten().for_each(|f| _ = std::fs::remove_file(f.path()));
}

pub const SESSION_FILE: &str = "cuenta.sesion";

pub fn settings() -> &'static Settings {
    static ALL: LazyLock<Settings> = LazyLock::new(|| Settings::open(&data_dir().join("ajustes.json")));
    &ALL
}

pub fn make_dir(dir: &Path) -> std::io::Result<()> {
    let mut make = std::fs::DirBuilder::new();
    make.recursive(true);
    #[cfg(unix)]
    std::os::unix::fs::DirBuilderExt::mode(&mut make, 0o700);
    make.create(dir)
}

pub(crate) fn insist<T>(mut f: impl FnMut() -> std::io::Result<T>) -> std::io::Result<T> {
    for _ in 0..5 {
        match f() {
            Err(e) if cfg!(windows) && matches!(e.raw_os_error(), Some(5 | 32 | 33)) => {
                std::thread::sleep(std::time::Duration::from_millis(40));
            }
            r => return r,
        }
    }
    f()
}

pub fn write(path: &Path, data: &[u8]) -> std::io::Result<()> {
    use std::io::Write;
    make_dir(path.parent().unwrap_or(Path::new(".")))?;
    let mut part = path.as_os_str().to_owned();
    part.push(format!(".{}.parte", std::process::id()));
    let part = PathBuf::from(part);
    let mut open = std::fs::OpenOptions::new();
    open.write(true).create(true).truncate(true);
    #[cfg(unix)]
    std::os::unix::fs::OpenOptionsExt::mode(&mut open, 0o600);
    let done = open
        .open(&part)
        .and_then(|mut f| f.write_all(data).and_then(|()| f.sync_all()))
        .and_then(|()| insist(|| std::fs::rename(&part, path)));
    if done.is_err() {
        let _ = std::fs::remove_file(&part);
    }
    done
}

pub fn no_dumps() {
    #[cfg(windows)]
    unsafe {
        use windows::Win32::System::ErrorReporting::{WER_FAULT_REPORTING_FLAG_NOHEAP, WerSetFlags};
        let _ = WerSetFlags(WER_FAULT_REPORTING_FLAG_NOHEAP);
    }

    #[cfg(target_os = "linux")]
    unsafe {
        libc::prctl(libc::PR_SET_DUMPABLE, 0, 0, 0, 0);
    }
}

#[cfg(test)]
pub(crate) struct Temp(pub PathBuf);
#[cfg(test)]
impl Temp {
    pub fn new(name: &str) -> Self {
        let dir = std::env::temp_dir().join(format!("lk-data-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        Self(dir)
    }
}

#[cfg(test)]
impl Drop for Temp {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn carpetas() {
        let root = if cfg!(windows) { r"C:\u" } else { "/u" };
        let at = |list: &'static [&'static str]| Dirs::find(move |k| list.contains(&k).then(|| Path::new(root).join(k)));
        let d = at(&["LINKTOK_CARPETA", "APPDATA", "HOME"]);
        assert_eq!(
            (d.data, d.cache),
            (Path::new(root).join("LINKTOK_CARPETA").join("datos"), Path::new(root).join("LINKTOK_CARPETA").join("cache"))
        );
        if cfg!(windows) {
            let d = at(&["APPDATA", "LOCALAPPDATA"]);
            assert_eq!((d.data, d.cache), (r"C:\u\APPDATA\LinkTok".into(), r"C:\u\LOCALAPPDATA\LinkTok\cache".into()));
        } else {
            let d = at(&["HOME", "XDG_CACHE_HOME"]);
            assert_eq!((d.data, d.cache), ("/u/HOME/.local/share/linktok".into(), "/u/XDG_CACHE_HOME/linktok".into()));
        }
        let d = Dirs::find(|k| (k != "LINKTOK_CARPETA").then(|| "relativa".into()));
        assert!(d.data.is_absolute() && d.cache.is_absolute());
    }

    #[test]
    fn escribe_entero() {
        let t = Temp::new("escribe");
        let file = t.0.join("a").join("b.json");
        write(&file, b"uno").unwrap();
        write(&file, b"dos").unwrap();
        assert_eq!(std::fs::read(&file).unwrap(), b"dos");
        assert_eq!(std::fs::read_dir(t.0.join("a")).unwrap().count(), 1);
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let mode = |p: &Path| std::fs::metadata(p).unwrap().permissions().mode() & 0o777;
            assert_eq!((mode(&file), mode(&t.0.join("a"))), (0o600, 0o700));
        }
    }
}
