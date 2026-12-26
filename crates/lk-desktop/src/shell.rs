use crate::wide;
use std::path::{Path, PathBuf};
use windows::Win32::System::Com::{COINIT_APARTMENTTHREADED, COINIT_DISABLE_OLE1DDE, CoInitializeEx, CoTaskMemFree, CoUninitialize};
use windows::Win32::UI::Shell::{SHOpenFolderAndSelectItems, SHParseDisplayName, ShellExecuteW};
use windows::Win32::UI::WindowsAndMessaging::SW_SHOWNORMAL;
use windows::core::{PCWSTR, w};

fn in_background(run: impl FnOnce() + Send + 'static) {
    std::thread::spawn(move || unsafe {
        let com = CoInitializeEx(None, COINIT_APARTMENTTHREADED | COINIT_DISABLE_OLE1DDE).is_ok();
        run();
        if com {
            CoUninitialize();
        }
    });
}

fn execute(target: String) {
    in_background(move || {
        let target = wide(&target);
        let result = unsafe { ShellExecuteW(None, w!("open"), PCWSTR(target.as_ptr()), None, None, SW_SHOWNORMAL) };
        if result.0 as usize <= 32 {
            log::warn!("no se pudo abrir (código {})", result.0 as usize);
        }
    });
}

fn is_web_link(url: &str) -> bool {
    let lower = url.trim_start().to_ascii_lowercase();
    lower.starts_with("https://") || lower.starts_with("http://")
}

pub fn open_url(url: &str) -> bool {
    let ok = is_web_link(url);
    if ok {
        execute(url.trim().to_owned());
    }
    ok
}

pub fn open_folder(folder: &Path) -> bool {
    let ok = folder.is_dir();
    if ok {
        execute(folder.to_string_lossy().into_owned());
    }
    ok
}

pub fn show_in_folder(file: &Path) -> bool {
    let Ok(file) = std::path::absolute(file) else { return false };
    if !file.exists() {
        return false;
    }
    in_background(move || unsafe {
        let path = wide(&file.to_string_lossy());
        let mut item = std::ptr::null_mut();
        if SHParseDisplayName(PCWSTR(path.as_ptr()), None, &mut item, 0, None).is_ok() {
            let _ = SHOpenFolderAndSelectItems(item, None, 0);
            CoTaskMemFree(Some(item.cast()));
        }
    });
    true
}

pub fn cache_dir() -> PathBuf {
    lk_data::cache_dir().into()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_web_links() {
        assert!(is_web_link("https://www.tiktok.com/@a") && is_web_link(" HTTP://x"));
        for bad in ["", "file:///C:/Windows/System32/calc.exe", "calc.exe", "ms-settings:", "javascript:1", r"\\servidor\x"] {
            assert!(!open_url(bad), "{bad}");
        }
        assert!(!open_folder(Path::new(r"C:\no\existe")) && !show_in_folder(Path::new(r"C:\no\existe.txt")));
    }
}
