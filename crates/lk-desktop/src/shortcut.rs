use std::path::{Path, PathBuf};
use windows::Win32::System::Com::{
    CLSCTX_INPROC_SERVER, COINIT_APARTMENTTHREADED, CoCreateInstance, CoInitializeEx, CoTaskMemFree, CoUninitialize, IPersistFile,
};
use windows::Win32::UI::Shell::{FOLDERID_Desktop, FOLDERID_Programs, IShellLinkW, KF_FLAG_CREATE, SHGetKnownFolderPath, ShellLink};
use windows::core::{GUID, HSTRING, Interface, Result};

const NAME: &str = "LinkTok.lnk";

fn places() -> impl Iterator<Item = PathBuf> {
    let of = |id: GUID| unsafe {
        let p = SHGetKnownFolderPath(&id, KF_FLAG_CREATE, None).ok()?;
        let path = p.to_string().ok().map(|p| PathBuf::from(p).join(NAME));
        CoTaskMemFree(Some(p.as_ptr().cast()));
        path
    };
    [FOLDERID_Programs, FOLDERID_Desktop].into_iter().filter_map(of)
}

pub fn missing() -> bool {
    !places().any(|p| p.exists())
}

pub fn create() -> bool {
    let Ok(exe) = std::env::current_exe() else { return false };
    let made = places().filter(|lnk| link(lnk, &exe).inspect_err(|e| log::warn!("acceso directo: {e}")).is_ok());
    made.count() > 0
}

fn link(lnk: &Path, exe: &Path) -> Result<()> {
    unsafe {
        let com = CoInitializeEx(None, COINIT_APARTMENTTHREADED).is_ok();
        let make = || -> Result<()> {
            let link: IShellLinkW = CoCreateInstance(&ShellLink, None, CLSCTX_INPROC_SERVER)?;
            link.SetPath(&HSTRING::from(exe))?;
            link.SetWorkingDirectory(&HSTRING::from(exe.parent().unwrap_or(exe)))?;
            link.SetIconLocation(&HSTRING::from(exe), 0)?;
            link.cast::<IPersistFile>()?.Save(&HSTRING::from(lnk), true)
        };
        let made = make();
        if com {
            CoUninitialize();
        }
        made
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn se_crea() {
        let lnk = std::env::temp_dir().join(format!("lk_acceso_ñ_{}.lnk", std::process::id()));
        link(&lnk, &std::env::current_exe().unwrap()).unwrap();
        let size = std::fs::metadata(&lnk).unwrap().len();
        std::fs::remove_file(&lnk).unwrap();
        assert!(size > 200, "{size}");
        assert_eq!(places().count(), 2);
    }
}
