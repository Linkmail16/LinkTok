use crate::{Error, archive};
use serde::{Deserialize, Serialize};
use std::fs::{self, File, TryLockError};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, ExitStatus};
use std::sync::Mutex;
use std::time::{Duration, Instant};

pub const PACKAGE: &str = "paquete.json";
pub const WORK: &str = "actualizacion";
const PATIENCE: Duration = Duration::from_secs(90);
const TRIAL: &str = "LINKTOK_ESTRENO";
const WAIT: &str = "LINKTOK_ESPERA";

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Installed {
    pub id: String,
    pub version: String,
    pub exe: String,
    pub files: Vec<String>,
}

impl Installed {
    pub fn read(dir: &Path) -> Option<Self> {
        let i: Self = read_json(&dir.join(PACKAGE))?;
        let fine = i.files.contains(&i.exe) && i.files.iter().all(|f| archive::safe(f).is_ok());
        fine.then_some(i)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
enum Phase {
    Moving,
    Trial,
}

#[derive(Debug, Serialize, Deserialize)]
struct Change {
    from: String,
    to: String,
    phase: Phase,
    tries: u32,
    exe: String,
    files: Vec<String>,
    added: Vec<String>,
}

fn staged(dir: &Path) -> PathBuf {
    dir.join(WORK).join("lista")
}

fn previous(dir: &Path) -> PathBuf {
    dir.join(WORK).join("anterior")
}

fn change_file(dir: &Path) -> PathBuf {
    dir.join(WORK).join("cambio.json")
}

fn ready_file(dir: &Path) -> PathBuf {
    dir.join(WORK).join("lista.json")
}

fn state_file(dir: &Path) -> PathBuf {
    dir.join(WORK).join("estado.json")
}

pub(crate) fn read_json<T: serde::de::DeserializeOwned>(p: &Path) -> Option<T> {
    serde_json::from_slice(&fs::read(p).ok()?).ok()
}

pub(crate) fn write_json(p: &Path, v: &impl Serialize) -> Result<(), Error> {
    fs::create_dir_all(p.parent().expect("con carpeta"))?;
    let tmp = p.with_extension("nuevo");
    let mut f = File::create(&tmp)?;
    f.write_all(&serde_json::to_vec_pretty(v).expect("datos sencillos"))?;
    f.sync_all()?;
    drop(f);
    Ok(retry(|| fs::rename(&tmp, p))?)
}

fn retry<T>(mut f: impl FnMut() -> std::io::Result<T>) -> std::io::Result<T> {
    let mut left = if cfg!(windows) { 20 } else { 0 };
    loop {
        match f() {
            Err(e) if left > 0 && e.kind() != std::io::ErrorKind::NotFound => {
                left -= 1;
                std::thread::sleep(Duration::from_millis(100));
            }
            r => return r,
        }
    }
}

fn shift(from: &Path, to: &Path) -> std::io::Result<()> {
    fs::create_dir_all(to.parent().expect("con carpeta"))?;
    retry(|| fs::rename(from, to))
}

pub fn prune(dir: &Path, files: &[String]) {
    for f in files {
        for d in Path::new(f).ancestors().skip(1).take_while(|d| !d.as_os_str().is_empty()) {
            if fs::remove_dir(dir.join(d)).is_err() {
                break;
            }
        }
    }
}

fn wipe(p: &Path) -> std::io::Result<()> {
    if p.is_dir() { retry(|| fs::remove_dir_all(p)) } else { Ok(()) }
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(default)]
pub(crate) struct Memory {
    pub seen: crate::release::Seen,
    pub bad: Vec<String>,
    pub failed: Option<String>,
}

impl Memory {
    pub fn read(dir: &Path) -> Self {
        read_json(&state_file(dir)).unwrap_or_default()
    }

    pub fn write(&self, dir: &Path) {
        if let Err(e) = write_json(&state_file(dir), self) {
            log::warn!("estado de las actualizaciones: {e}");
        }
    }
}

pub fn stage(dir: &Path, package: &Path, unpacked: u64, each: &mut dyn FnMut(u64) -> bool) -> Result<Installed, Error> {
    unstage(dir)?;
    let to = staged(dir);
    archive::unpack(package, &to, unpacked, each).inspect_err(|_| drop(wipe(&to)))?;
    let new = Installed::read(&to).ok_or_else(|| Error::Corrupt(format!("sin {PACKAGE} o con uno raro")))?;
    if let Some(f) = new.files.iter().find(|f| !to.join(f).is_file()) {
        return Err(Error::Corrupt(format!("falta {f}")));
    }
    write_json(&ready_file(dir), &new.version)?;
    Ok(new)
}

pub fn unstage(dir: &Path) -> Result<(), Error> {
    let _ = fs::remove_file(ready_file(dir));
    Ok(wipe(&staged(dir))?)
}

pub fn ready(dir: &Path) -> Option<Installed> {
    let version: String = read_json(&ready_file(dir))?;
    Installed::read(&staged(dir)).filter(|i| i.version == version)
}

pub fn swap(dir: &Path) -> Result<Installed, Error> {
    let new = ready(dir).ok_or_else(|| Error::Corrupt("no hay nada listo".into()))?;
    let old = Installed::read(dir).unwrap_or_default();
    wipe(&previous(dir))?;
    let mut files: Vec<String> = new.files.iter().filter(|f| **f != new.exe && *f != PACKAGE).cloned().collect();
    files.extend([PACKAGE.to_string(), new.exe.clone()]);
    let mut change = Change {
        from: old.version.clone(),
        to: new.version.clone(),
        phase: Phase::Moving,
        tries: 0,
        exe: new.exe.clone(),
        added: files.iter().filter(|f| !dir.join(f).exists()).cloned().collect(),
        files,
    };
    write_json(&change_file(dir), &change)?;
    let moving = || -> std::io::Result<()> {
        for f in old.files.iter().filter(|f| !change.files.contains(f) && dir.join(f).is_file()) {
            shift(&dir.join(f), &previous(dir).join(f))?;
        }
        for f in &change.files {
            let at = dir.join(f);
            if at.exists() {
                shift(&at, &previous(dir).join(f))?;
            }
            shift(&staged(dir).join(f), &at)?;
        }
        Ok(())
    };
    if let Err(e) = moving() {
        undo(dir)?;
        return Err(e.into());
    }
    prune(dir, &old.files);
    change.phase = Phase::Trial;
    write_json(&change_file(dir), &change)?;
    let _ = unstage(dir);
    Ok(new)
}

pub fn undo(dir: &Path) -> Result<(), Error> {
    let Some(change) = read_json::<Change>(&change_file(dir)) else { return Ok(()) };
    let trash = dir.join(WORK).join("descartada");
    let _ = wipe(&trash);
    let out = |f: &str| if dir.join(f).exists() { shift(&dir.join(f), &trash.join(f)) } else { Ok(()) };
    for f in change.added.iter().filter(|f| archive::safe(f).is_ok()) {
        out(f)?;
    }
    prune(dir, &change.added);
    for f in walk(&previous(dir)) {
        out(&f)?;
        shift(&previous(dir).join(&f), &dir.join(&f))?;
    }
    fs::remove_file(change_file(dir))?;
    let _ = wipe(&previous(dir));
    let _ = wipe(&trash);
    unstage(dir)
}

pub fn keep(dir: &Path) {
    let _ = retry(|| fs::remove_file(change_file(dir)));
    let _ = fs::remove_dir_all(previous(dir));
}

pub(crate) fn tidy(dir: &Path) {
    if !change_file(dir).exists() {
        let _ = fs::remove_dir_all(previous(dir));
    }
}

fn walk(dir: &Path) -> Vec<String> {
    let mut out = Vec::new();
    let mut todo = vec![String::new()];
    while let Some(d) = todo.pop() {
        for e in fs::read_dir(dir.join(&d)).into_iter().flatten().flatten() {
            let name = format!("{d}{}", e.file_name().to_string_lossy());
            if e.path().is_dir() { todo.push(name + "/") } else { out.push(name) }
        }
    }
    out
}

fn mark(dir: &Path, name: &str) -> std::io::Result<File> {
    fs::create_dir_all(dir.join(WORK))?;
    File::options().read(true).write(true).create(true).truncate(false).open(dir.join(WORK).join(name))
}

fn exclusive(f: &File, wait: Duration) -> bool {
    let limit = Instant::now() + wait;
    loop {
        match f.try_lock() {
            Ok(()) => return true,
            Err(TryLockError::WouldBlock) if Instant::now() < limit => std::thread::sleep(Duration::from_millis(100)),
            Err(_) => return false,
        }
    }
}

pub fn hold(dir: &Path) -> Option<File> {
    mark(dir, "cambio.lock").ok().filter(|f| exclusive(f, Duration::from_secs(5)))
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[must_use]
pub enum Boot {
    Continue,
    Exit,
}

static HERE: Mutex<Option<(File, PathBuf)>> = Mutex::new(None);

pub(crate) fn home() -> Option<(PathBuf, Installed)> {
    let exe = std::env::current_exe().ok()?;
    let dir = exe.parent()?.to_path_buf();
    let i = Installed::read(&dir)?;
    Some((dir, i))
}

pub fn boot() -> Boot {
    let var = |k: &str| {
        let on = std::env::var_os(k);
        unsafe { std::env::remove_var(k) };
        on
    };
    let (trial, asked) = (var(TRIAL).is_some(), var(WAIT));
    let wait = asked.is_some();
    let Some((dir, here)) = home() else { return Boot::Continue };
    let Ok(in_use) = mark(&dir, "en-uso.lock") else { return Boot::Continue };
    let go_on = |in_use: File| {
        let _ = in_use.try_lock_shared();
        *HERE.lock().unwrap() = Some((in_use, dir.clone()));
        Boot::Continue
    };
    if trial {
        dismiss_leftovers(&dir);
        return go_on(in_use);
    }
    let mine = asked.and_then(|v| v.into_string().ok()).filter(|v| crate::Version::parse(v).is_some()).unwrap_or(here.version.clone());
    let replaced = || Installed::read(&dir).is_some_and(|i| i.version != mine);
    let limit = Instant::now() + if wait { Duration::from_secs(30) } else { Duration::ZERO };
    let alone = loop {
        if exclusive(&in_use, Duration::ZERO) {
            break true;
        }
        if replaced() {
            return Boot::Exit;
        }
        if Instant::now() >= limit {
            break false;
        }
        std::thread::sleep(Duration::from_millis(100));
    };
    let Some(_changing) = mark(&dir, "cambio.lock").ok().filter(|f| alone && exclusive(f, Duration::ZERO)) else {
        let _ = in_use.unlock();
        if alone && (wait || change_file(&dir).exists()) {
            return Boot::Exit;
        }
        return go_on(in_use);
    };
    if replaced() {
        let _ = in_use.unlock();
        drop(in_use);
        return if open(&dir.join(&here.exe), false).is_ok() { Boot::Exit } else { Boot::Continue };
    }
    if let Some(mut change) = read_json::<Change>(&change_file(&dir)) {
        let finished = !staged(&dir).join(&change.exe).exists() && dir.join(&change.exe).exists();
        change.tries += 1;
        if finished && change.tries < 2 {
            change.phase = Phase::Trial;
            let _ = write_json(&change_file(&dir), &change);
            let _ = in_use.unlock();
            return go_on(in_use);
        }
        log::warn!("se deshace el cambio a {} ({:?})", change.to, change.phase);
        if finished {
            blame(&dir, &change.to);
        }
        if undo(&dir).is_ok() && finished {
            let _ = in_use.unlock();
            drop(in_use);
            return if open(&dir.join(&here.exe), false).is_ok() { Boot::Exit } else { Boot::Continue };
        }
    }
    let _ = wipe(&previous(&dir));
    let _ = wipe(&dir.join(WORK).join("descartada"));
    let newer = |v: &str| crate::Version::parse(v) > crate::Version::parse(&here.version);
    if let Some(new) = ready(&dir) {
        if !newer(&new.version) || Memory::read(&dir).bad.contains(&new.version) {
            let _ = unstage(&dir);
        } else {
            match swap(&dir) {
                Ok(new) => {
                    let _ = in_use.unlock();
                    if watch(&dir, &new) {
                        return Boot::Exit;
                    }
                    log::warn!("la versión {} no arrancó: se vuelve a la {}", new.version, here.version);
                    blame(&dir, &new.version);
                    if let Err(e) = undo(&dir) {
                        log::error!("no se pudo volver atrás: {e}");
                    }
                }
                Err(e) => log::warn!("no se pudo poner la versión {}: {e}", new.version),
            }
        }
    }
    let _ = in_use.unlock();
    go_on(in_use)
}

fn dismiss_leftovers(dir: &Path) {
    let old = previous(dir);
    #[cfg(windows)]
    unsafe {
        use windows_sys::Win32::Foundation::{CloseHandle, INVALID_HANDLE_VALUE};
        use windows_sys::Win32::System::Diagnostics::ToolHelp::*;
        use windows_sys::Win32::System::Threading::*;
        let list = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0);
        if list == INVALID_HANDLE_VALUE {
            return;
        }
        let mut e: PROCESSENTRY32W = std::mem::zeroed();
        e.dwSize = size_of::<PROCESSENTRY32W>() as u32;
        let mut all = Vec::new();
        let mut more = Process32FirstW(list, &mut e);
        while more != 0 {
            all.push((e.th32ProcessID, e.th32ParentProcessID));
            more = Process32NextW(list, &mut e);
        }
        CloseHandle(list);
        let me = std::process::id();
        let Some(watcher) = all.iter().find(|p| p.0 == me).map(|p| p.1) else { return };
        for (id, _) in all.into_iter().filter(|p| p.0 != me && p.0 != watcher && p.0 != 0) {
            let p = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION | PROCESS_TERMINATE | PROCESS_SYNCHRONIZE, 0, id);
            if p.is_null() {
                continue;
            }
            let mut name = [0u16; 1024];
            let mut n = name.len() as u32;
            if QueryFullProcessImageNameW(p, PROCESS_NAME_WIN32, name.as_mut_ptr(), &mut n) != 0
                && Path::new(&String::from_utf16_lossy(&name[..n as usize])).starts_with(&old)
            {
                log::warn!("se cierra una copia vieja que sobraba");
                TerminateProcess(p, 0);
                WaitForSingleObject(p, 2000);
            }
            CloseHandle(p);
        }
    }

    #[cfg(target_os = "linux")]
    {
        let watcher = unsafe { libc::getppid() };
        for e in fs::read_dir("/proc").into_iter().flatten().flatten() {
            let Some(id) = e.file_name().to_str().and_then(|s| s.parse::<i32>().ok()).filter(|id| *id != watcher) else { continue };
            if fs::read_link(e.path().join("exe")).is_ok_and(|p| p.starts_with(&old)) {
                log::warn!("se cierra una copia vieja que sobraba");
                unsafe { libc::kill(id, libc::SIGKILL) };
            }
        }
    }
}

fn blame(dir: &Path, version: &str) {
    let mut m = Memory::read(dir);
    m.failed = Some(version.into());
    if !m.bad.iter().any(|v| v == version) {
        m.bad.push(version.into());
    }
    m.write(dir);
}

fn open(exe: &Path, trial: bool) -> std::io::Result<Child> {
    let mut c = Command::new(exe);
    c.args(std::env::args_os().skip(1));
    if trial {
        c.env(TRIAL, "1");
    }

    #[cfg(windows)]
    let old = unsafe { windows_sys::Win32::System::Diagnostics::Debug::SetErrorMode(1) };
    let r = c.spawn();
    #[cfg(windows)]
    unsafe {
        windows_sys::Win32::System::Diagnostics::Debug::SetErrorMode(old);
    }
    r
}

fn watch(dir: &Path, new: &Installed) -> bool {
    let mut child = match open(&dir.join(&new.exe), true) {
        Ok(c) => c,
        Err(e) => {
            log::warn!("no se pudo abrir: {e}");
            return false;
        }
    };
    let patience = crate::test_var("PACIENCIA").and_then(|s| s.parse().ok()).map_or(PATIENCE, Duration::from_secs);
    let limit = Instant::now() + patience;
    let exited = |s: ExitStatus| {
        log::info!("se cerró sin confirmar: {s}");
        s.success()
    };
    loop {
        if !change_file(dir).exists() {
            return true;
        }
        match child.try_wait() {
            Ok(Some(s)) => return !change_file(dir).exists() || exited(s),
            _ if Instant::now() > limit => {
                log::warn!("no contesta");
                let _ = child.kill();
                let _ = child.wait();
                return false;
            }
            _ => std::thread::sleep(Duration::from_millis(100)),
        }
    }
}

pub fn started_ok() {
    static ONCE: std::sync::Once = std::sync::Once::new();
    ONCE.call_once(confirm);
}

fn confirm() {
    let Some(dir) = HERE.lock().unwrap().as_ref().map(|h| h.1.clone()) else { return };
    if !change_file(&dir).exists() {
        return;
    }
    keep(&dir);
    #[cfg(windows)]
    if let Some(i) = Installed::read(&dir) {
        windows_entry(&dir, &i.version);
    }
}

#[cfg(windows)]
pub fn uninstall_key() -> String {
    let name = crate::test_var("CLAVE").unwrap_or_else(|| "LinkTok".into());
    format!(r"Software\Microsoft\Windows\CurrentVersion\Uninstall\{name}")
}

#[cfg(windows)]
fn windows_entry(dir: &Path, version: &str) {
    use crate::system::registry;
    let key = uninstall_key();
    if registry::text(&key, "InstallLocation").is_some_and(|d| Path::new(&d) == dir) {
        registry::set_text(&key, "DisplayVersion", version);
    }
}

pub(crate) fn relaunch() -> std::io::Result<()> {
    let version = home().map_or("1".into(), |h| h.1.version);
    Command::new(std::env::current_exe()?).env(WAIT, version).spawn().map(drop)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::archive::pack::{self, Entry};

    struct Tmp(PathBuf);
    impl Drop for Tmp {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    fn tmp(name: &str) -> Tmp {
        let d = std::env::temp_dir().join(format!("lk-install-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&d);
        fs::create_dir_all(&d).unwrap();
        Tmp(d)
    }

    fn package(version: &str, files: &[(&str, &str)]) -> Vec<u8> {
        let names = files.iter().map(|f| f.0.to_string()).collect();
        let i = Installed { id: "x".into(), version: version.into(), exe: "app.exe".into(), files: names };
        let mut e: Vec<Entry> = files.iter().map(|f| Entry { name: f.0.into(), data: f.1.into(), exec: true }).collect();
        e.push(Entry { name: PACKAGE.into(), data: serde_json::to_vec(&i).unwrap(), exec: false });
        pack::zip(&e)
    }

    fn put(dir: &Path, version: &str, files: &[(&str, &str)]) -> Result<Installed, Error> {
        let z = dir.join("p.zip");
        fs::write(&z, package(version, files)).unwrap();
        stage(dir, &z, 1 << 20, &mut |_| true)?;
        swap(dir)
    }

    fn text(dir: &Path, f: &str) -> String {
        fs::read_to_string(dir.join(f)).unwrap_or_default()
    }

    #[test]
    fn swap_and_undo_leave_everything_as_it_was() {
        let t = tmp("cambio");
        let d = &t.0;
        put(d, "1.0.0", &[("app.exe", "uno"), ("st/a", "a1"), ("st/viejo", "v")]).unwrap();
        keep(d);
        fs::write(d.join("mio.txt"), "del usuario").unwrap();
        put(d, "2.0.0", &[("app.exe", "dos"), ("st/a", "a2"), ("st/nuevo", "n")]).unwrap();
        assert_eq!((text(d, "app.exe"), text(d, "st/a"), text(d, "st/nuevo")), ("dos".into(), "a2".into(), "n".into()));
        assert!(!d.join("st/viejo").exists() && change_file(d).exists());
        assert_eq!(Installed::read(d).unwrap().version, "2.0.0");
        undo(d).unwrap();
        assert_eq!((text(d, "app.exe"), text(d, "st/a"), text(d, "st/viejo")), ("uno".into(), "a1".into(), "v".into()));
        assert!(!d.join("st/nuevo").exists() && !change_file(d).exists() && !previous(d).exists());
        assert_eq!(Installed::read(d).unwrap().version, "1.0.0");
        assert_eq!(text(d, "mio.txt"), "del usuario");
    }

    #[test]
    fn a_folder_that_is_no_longer_used_goes_away() {
        let t = tmp("carpeta");
        let d = &t.0;
        put(d, "1.0.0", &[("app.exe", "uno"), ("stickers/a.webp", "a"), ("stickers/x/b.webp", "b"), ("otra/c", "c")]).unwrap();
        keep(d);
        fs::write(d.join("otra/mio.txt"), "del usuario").unwrap();
        put(d, "2.0.0", &[("app.exe", "dos")]).unwrap();
        assert!(!d.join("stickers").exists() && !d.join("otra/c").exists());
        assert_eq!(text(d, "otra/mio.txt"), "del usuario");
        undo(d).unwrap();
        assert_eq!((text(d, "stickers/a.webp"), text(d, "stickers/x/b.webp"), text(d, "otra/c")), ("a".into(), "b".into(), "c".into()));
        put(d, "2.0.0", &[("app.exe", "dos"), ("nueva/n", "n")]).unwrap();
        undo(d).unwrap();
        assert!(!d.join("nueva").exists());
    }

    #[test]
    fn a_change_cut_anywhere_can_be_undone() {
        for n in 0..=4 {
            let t = tmp(&format!("luz{n}"));
            let d = &t.0;
            put(d, "1.0.0", &[("app.exe", "uno"), ("b", "b1"), ("c", "c1")]).unwrap();
            keep(d);
            fs::write(d.join("p.zip"), package("2.0.0", &[("app.exe", "dos"), ("b", "b2"), ("nuevo", "n")])).unwrap();
            stage(d, &d.join("p.zip"), 1 << 20, &mut |_| true).unwrap();
            let files: Vec<String> = ["b", "nuevo", PACKAGE, "app.exe"].map(String::from).into();
            let c = Change {
                from: "1.0.0".into(),
                to: "2.0.0".into(),
                phase: Phase::Moving,
                tries: 0,
                exe: "app.exe".into(),
                added: vec!["nuevo".into()],
                files,
            };
            write_json(&change_file(d), &c).unwrap();
            shift(&d.join("c"), &previous(d).join("c")).unwrap();
            for f in &c.files[..n] {
                if d.join(f).exists() {
                    shift(&d.join(f), &previous(d).join(f)).unwrap();
                }
                shift(&staged(d).join(f), &d.join(f)).unwrap();
            }
            undo(d).unwrap();
            assert_eq!((text(d, "app.exe"), text(d, "b"), text(d, "c")), ("uno".into(), "b1".into(), "c1".into()), "{n}");
            assert!(!d.join("nuevo").exists());
            assert_eq!(Installed::read(d).unwrap().version, "1.0.0");
        }
    }

    #[test]
    fn a_file_in_use_cancels_the_change() {
        let t = tmp("en-uso");
        let d = &t.0;
        put(d, "1.0.0", &[("app.exe", "uno"), ("b", "b1")]).unwrap();
        keep(d);
        fs::write(d.join("p.zip"), package("2.0.0", &[("app.exe", "dos"), ("b", "b2")])).unwrap();
        stage(d, &d.join("p.zip"), 1 << 20, &mut |_| true).unwrap();
        fs::remove_file(staged(d).join("app.exe")).unwrap();
        fs::create_dir_all(staged(d).join("app.exe.d")).unwrap();
        assert!(ready(d).is_some());
        assert!(swap(d).is_err());
        assert_eq!((text(d, "app.exe"), text(d, "b")), ("uno".into(), "b1".into()));
        assert_eq!(Installed::read(d).unwrap().version, "1.0.0");
    }

    #[test]
    fn half_a_package_is_not_ready() {
        let t = tmp("medio");
        let d = &t.0;
        let z = d.join("p.zip");
        fs::write(&z, package("2.0.0", &[("app.exe", "dos")])).unwrap();
        assert_eq!(stage(d, &z, 1 << 20, &mut |_| false).unwrap_err(), Error::Cancelled);
        assert!(ready(d).is_none() && !staged(d).exists());
        fs::write(&z, pack::zip(&[Entry { name: "app.exe".into(), data: vec![1], exec: true }])).unwrap();
        assert!(matches!(stage(d, &z, 1 << 20, &mut |_| true), Err(Error::Corrupt(_))));
        assert!(ready(d).is_none());
        let evil =
            Installed { id: "x".into(), version: "2.0.0".into(), exe: "app.exe".into(), files: vec!["app.exe".into(), "../../x".into()] };
        fs::write(d.join(PACKAGE), serde_json::to_vec(&evil).unwrap()).unwrap();
        assert_eq!(Installed::read(d), None);
    }
}
