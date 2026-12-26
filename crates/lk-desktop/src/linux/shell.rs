use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

fn execute(target: String) {
    std::thread::spawn(move || {
        for program in ["xdg-open", "gio"] {
            let mut c = Command::new(program);
            if program == "gio" {
                c.arg("open");
            }
            match c.arg(&target).stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null()).status() {
                Ok(s) if s.success() => return,
                Ok(s) => log::warn!("{program}: {s}"),
                Err(e) => log::warn!("{program}: {e}"),
            }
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

fn file_url(path: &Path) -> String {
    use std::os::unix::ffi::OsStrExt;
    let mut out = String::from("file://");
    for &b in path.as_os_str().as_bytes() {
        if b.is_ascii_alphanumeric() || b"/-_.~".contains(&b) {
            out.push(b as char);
        } else {
            out += &format!("%{b:02X}");
        }
    }
    out
}

pub fn show_in_folder(file: &Path) -> bool {
    let Ok(file) = std::path::absolute(file) else { return false };
    if !file.exists() {
        return false;
    }
    std::thread::spawn(move || {
        let name = "org.freedesktop.FileManager1";
        let shown = super::bus().is_some_and(|b| {
            let what = (vec![file_url(&file)], "");
            b.call_method(Some(name), "/org/freedesktop/FileManager1", Some(name), "ShowItems", &what).is_ok()
        });
        if !shown && let Some(folder) = file.parent() {
            open_folder(folder);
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
    fn solo_enlaces_web() {
        assert!(is_web_link("https://www.tiktok.com/@a") && is_web_link(" HTTP://x"));
        for bad in ["", "file:///etc/passwd", "/bin/sh", "javascript:1", "--help"] {
            assert!(!open_url(bad), "{bad}");
        }
        assert!(!open_folder(Path::new("/no/existe")) && !show_in_folder(Path::new("/no/existe.txt")));
        assert_eq!(file_url(Path::new("/a b/ñ#.mp4")), "file:///a%20b/%C3%B1%23.mp4");
    }
}
