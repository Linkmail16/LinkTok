use crate::win;
use lk_update::http::Client;
use lk_update::install::{self, Installed};
use lk_update::manifest::Package;
use lk_update::release::{self, Release, Seen};
use lk_update::system::{System, registry};
use lk_update::{Error, VERSION, download, test_var, webview2};
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::OnceLock;
use windows_sys::Win32::UI::Shell::{
    FOLDERID_Desktop, FOLDERID_LocalAppData, FOLDERID_Programs, FOLDERID_RoamingAppData, FOLDERID_UserProgramFiles,
};

pub const UNINSTALLER: &str = "Desinstalar.exe";
const LNK: &str = "LinkTok.lnk";

#[derive(Clone)]
pub struct Place {
    pub dir: PathBuf,
    menu: PathBuf,
    desktop: PathBuf,
    data: Vec<PathBuf>,
}

impl Place {
    pub fn here() -> Option<Self> {
        if cfg!(feature = "pruebas") {
            let root = PathBuf::from(test_var("CARPETA")?);
            return Some(Self {
                dir: root.join("LinkTok"),
                menu: root.join("menu"),
                desktop: root.join("escritorio"),
                data: vec![root.join("datos")],
            });
        }
        let local = win::folder(&FOLDERID_LocalAppData)?;
        let programs = win::folder(&FOLDERID_UserProgramFiles).unwrap_or_else(|| local.join("Programs"));
        let data = data_dirs(&win::folder(&FOLDERID_RoamingAppData)?, &local);
        Some(Self { dir: programs.join("LinkTok"), menu: win::folder(&FOLDERID_Programs)?, desktop: win::folder(&FOLDERID_Desktop)?, data })
    }

    pub fn installed(&self) -> Option<Installed> {
        Installed::read(&self.dir)
    }

    pub fn on_desktop(&self) -> bool {
        self.desktop.join(LNK).exists()
    }

    pub fn exe(&self) -> PathBuf {
        self.dir.join(self.installed().map_or("LinkTok.exe".into(), |i| i.exe))
    }
}

fn data_dirs(roaming: &Path, local: &Path) -> Vec<PathBuf> {
    vec![roaming.join("LinkTok"), local.join("LinkTok")]
}

fn of_cpp(p: &Path) -> bool {
    let p = p.to_string_lossy().to_lowercase().replace('/', "\\");
    p.contains("lk\\lktiktok") || p.ends_with("\\lk")
}

pub struct Plan {
    release: Release,
    pub package: Package,
    client: Client,
}

impl Plan {
    pub fn version(&self) -> &str {
        &self.release.manifest.version
    }
}

pub fn look() -> Result<Plan, Error> {
    let client = Client::new();
    let floor = if cfg!(feature = "pruebas") { "0.0.0" } else { VERSION };
    let release = release::latest(&client, &mut Seen::default(), None, floor)?.ok_or(Error::NoRelease)?;
    let package = System::here().pick(&release.manifest)?.clone();
    Ok(Plan { release, package, client })
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Step {
    Downloading { done: u64, total: u64 },
    Unpacking { done: u64, total: u64 },
    Placing,
    Component,
}

pub fn needs_component() -> bool {
    System::here().windows.is_some_and(|v| v >= (10, 0, 17763)) && webview2::installed().is_none()
}

pub fn component(each: &mut dyn FnMut(Step) -> bool) -> Result<(), Error> {
    webview2::install(&mut |_| each(Step::Component))
}

pub fn install(plan: &Plan, at: &Place, desktop: bool, each: &mut dyn FnMut(Step) -> bool) -> Result<Installed, Error> {
    let fresh = at.installed().is_none();
    let r = place(plan, at, desktop, each);
    if r == Err(Error::Cancelled) {
        let _ = fs::remove_dir_all(at.dir.join(install::WORK).join("descarga"));
        let _ = install::unstage(&at.dir);
        if fresh {
            let _ = fs::remove_dir_all(at.dir.join(install::WORK));
            let _ = fs::remove_dir(&at.dir);
        }
    }
    r
}

fn place(plan: &Plan, at: &Place, desktop: bool, each: &mut dyn FnMut(Step) -> bool) -> Result<Installed, Error> {
    let (dir, p) = (&at.dir, &plan.package);
    let work = dir.join(install::WORK);
    let need = p.size + p.unpacked + (16 << 20);
    let down = work.join("descarga");
    let have = fs::metadata(down.join(format!("{}.parte", p.file))).or_else(|_| fs::metadata(down.join(&p.file))).map_or(0, |m| m.len());
    if download::free_space(dir).is_some_and(|f| f + have < need) {
        return Err(Error::NoSpace(need));
    }
    let _hold = install::hold(dir).ok_or_else(|| Error::Disk("otro instalador o una actualización en marcha".into()))?;
    install::undo(dir)?;
    let file = download::package(&plan.client, &plan.release.url(p), p, &down, |done, total| each(Step::Downloading { done, total }))?;
    let mut done = 0;
    let new = install::stage(dir, &file, p.unpacked, &mut |n| {
        done += n;
        each(Step::Unpacking { done, total: p.unpacked })
    })?;
    if new.version != plan.version() || new.id != p.id {
        return Err(Error::Corrupt(format!("el paquete dice ser {} {}", new.id, new.version)));
    }
    if !each(Step::Placing) {
        return Err(Error::Cancelled);
    }
    if !win::close(&win::running(dir)) {
        return Err(Error::Disk("LinkTok sigue abierto".into()));
    }
    let new = install::swap(dir)?;
    install::keep(dir);
    let _ = fs::remove_file(work.join("estado.json"));
    let _ = fs::remove_dir_all(&down);

    let me = std::env::current_exe()?;
    let copy = dir.join(UNINSTALLER);
    if !same(&me, &copy) {
        fs::copy(&me, &copy)?;
    }
    if !register(dir, &new, p.unpacked) {
        return Err(Error::Disk("registro de Windows".into()));
    }
    let exe = dir.join(&new.exe);
    win::shortcut(&at.menu.join(LNK), &exe)?;
    let icon = at.desktop.join(LNK);
    let _ = if desktop { win::shortcut(&icon, &exe) } else { fs::remove_file(&icon) };
    Ok(new)
}

fn same(a: &Path, b: &Path) -> bool {
    a.to_string_lossy().eq_ignore_ascii_case(&b.to_string_lossy())
}

fn register(dir: &Path, i: &Installed, size: u64) -> bool {
    let key = install::uninstall_key();
    let path = |f: &str| dir.join(f).to_string_lossy().into_owned();
    let un = format!("\"{}\" /desinstalar", path(UNINSTALLER));
    let texts = [
        ("DisplayName", "LinkTok".to_string()),
        ("DisplayVersion", i.version.clone()),
        ("DisplayIcon", path(&i.exe)),
        ("Publisher", "LinkTok".into()),
        ("InstallLocation", dir.to_string_lossy().into_owned()),
        ("UninstallString", un.clone()),
        ("QuietUninstallString", un + " /S"),
        ("URLInfoAbout", format!("https://github.com/{}", lk_update::REPO)),
    ];
    let numbers = [("NoModify", 1), ("NoRepair", 1), ("EstimatedSize", (size / 1024) as u32)];
    texts.iter().all(|(k, v)| registry::set_text(&key, k, v)) && numbers.iter().all(|(k, v)| registry::set_dword(&key, k, *v))
}

pub fn uninstall(at: &Place, data: bool) -> Result<(), Error> {
    let dir = &at.dir;
    if !win::close(&win::running(dir)) {
        return Err(Error::Disk("LinkTok sigue abierto".into()));
    }
    {
        let _hold = install::hold(dir).ok_or_else(|| Error::Disk("una actualización en marcha".into()))?;
        install::undo(dir)?;
    }
    if let Some(i) = at.installed() {
        for f in std::iter::once(&i.exe).chain(i.files.iter().filter(|f| **f != i.exe)) {
            let p = dir.join(f);
            if p.is_file() {
                fs::remove_file(&p)?;
            }
        }
        install::prune(dir, &i.files);
    }
    for l in [at.menu.join(LNK), at.desktop.join(LNK)] {
        let _ = fs::remove_file(l);
    }
    if data {
        for d in at.data.iter().filter(|d| d.is_dir() && !of_cpp(d)) {
            fs::remove_dir_all(d)?;
        }
    }
    fs::remove_dir_all(dir.join(install::WORK))?;
    let _ = fs::remove_file(dir.join(install::PACKAGE));
    registry::remove(&install::uninstall_key());
    let un = dir.join(UNINSTALLER);
    if std::env::current_exe().is_ok_and(|me| same(&me, &un)) {
        let _ = MYSELF.set(un);
    } else {
        let _ = fs::remove_file(un);
        let _ = fs::remove_dir(dir);
    }
    Ok(())
}

static MYSELF: OnceLock<PathBuf> = OnceLock::new();

pub fn finish() {
    if let Some(un) = MYSELF.get() {
        let _ = win::remove_self(un);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_data_of_the_cpp_version_is_never_wiped() {
        let dirs = data_dirs(Path::new(r"C:\Users\Ana\AppData\Roaming"), Path::new(r"C:\Users\Ana\AppData\Local"));
        assert_eq!(dirs, [Path::new(r"C:\Users\Ana\AppData\Roaming\LinkTok"), Path::new(r"C:\Users\Ana\AppData\Local\LinkTok")]);
        let real = data_dirs(&win::folder(&FOLDERID_RoamingAppData).unwrap(), &win::folder(&FOLDERID_LocalAppData).unwrap());
        assert!(dirs.iter().chain(&real).all(|d| !of_cpp(d) && d.ends_with("LinkTok")));
        assert!(
            of_cpp(Path::new(r"C:\Users\Ana\AppData\Roaming\LK"))
                && of_cpp(Path::new(r"C:\x\LK\LKTiktok"))
                && of_cpp(Path::new("C:/x/lk/lktiktok/cache"))
        );
        let code = include_str!("work.rs").split("#[cfg(test)]").next().unwrap();
        let used = code
            .lines()
            .filter(|l| !l.trim_start().starts_with("///") && !l.contains(".contains("))
            .any(|l| l.to_lowercase().contains("lktiktok"));
        assert!(!used);
    }
}
