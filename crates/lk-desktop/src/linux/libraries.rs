use std::ffi::CString;
use std::process::{Command, Stdio};

type Need = (&'static str, &'static str, &'static str, &'static str);
#[rustfmt::skip]
const X11: [Need; 7] = [
    ("libX11.so.6", "libx11-6", "libX11", "libx11"),
    ("libX11-xcb.so.1", "libx11-xcb1", "libX11-xcb", "libx11"),
    ("libXcursor.so.1", "libxcursor1", "libXcursor", "libxcursor"),
    ("libXi.so.6", "libxi6", "libXi", "libxi"),
    ("libxkbcommon.so.0", "libxkbcommon0", "libxkbcommon", "libxkbcommon"),
    ("libxkbcommon-x11.so.0", "libxkbcommon-x11-0", "libxkbcommon-x11", "libxkbcommon-x11"),
    ("libGL.so.1", "libgl1", "libglvnd-glx", "libglvnd"),
];
#[rustfmt::skip]
const WAYLAND: [Need; 4] = [
    ("libwayland-client.so.0", "libwayland-client0", "libwayland-client", "wayland"),
    ("libwayland-egl.so.1", "libwayland-egl1", "libwayland-egl", "wayland"),
    ("libxkbcommon.so.0", "libxkbcommon0", "libxkbcommon", "libxkbcommon"),
    ("libEGL.so.1", "libegl1", "libglvnd-egl", "libglvnd"),
];

fn there(name: &str) -> bool {
    let Ok(name) = CString::new(name) else { return false };
    unsafe { !libc::dlopen(name.as_ptr(), libc::RTLD_NOW | libc::RTLD_LOCAL).is_null() }
}

fn problem(x11: bool, wayland: bool, there: impl Fn(&str) -> bool, system: &str) -> Option<String> {
    let needs: &[Need] = match (wayland, x11) {
        (true, _) => &WAYLAND,
        (_, true) => &X11,
        _ => return Some("LinkTok necesita un escritorio: no hay ninguna pantalla (DISPLAY o WAYLAND_DISPLAY).\nLinkTok needs a desktop session: no display was found.".into()),
    };
    let gone: Vec<&Need> = needs.iter().filter(|n| !there(n.0)).collect();
    if gone.is_empty() {
        return None;
    }
    let is = |names: &[&str]| system.split_whitespace().any(|s| names.contains(&s));
    let list = |pick: fn(&Need) -> &'static str| {
        let mut all: Vec<_> = gone.iter().map(|n| pick(n)).collect();
        all.dedup();
        all.join(" ")
    };
    let fix = if is(&["debian", "ubuntu"]) {
        format!("sudo apt install {}", list(|n| n.1))
    } else if is(&["fedora", "rhel"]) {
        format!("sudo dnf install {}", list(|n| n.2))
    } else if is(&["arch"]) {
        format!("sudo pacman -S {}", list(|n| n.3))
    } else {
        String::new()
    };
    let gone = list(|n| n.0);
    Some(format!("LinkTok no puede abrirse: faltan bibliotecas del sistema.\nLinkTok can't start: some system libraries are missing.\n\n{gone}\n\n{fix}").trim_end().into())
}

pub fn check() -> bool {
    let set = |name: &str| std::env::var_os(name).is_some_and(|v| !v.is_empty());
    let text = std::fs::read_to_string("/etc/os-release").unwrap_or_default();
    let system: Vec<&str> =
        text.lines().filter_map(|l| l.strip_prefix("ID=").or_else(|| l.strip_prefix("ID_LIKE="))).map(|v| v.trim_matches('"')).collect();
    match problem(set("DISPLAY"), set("WAYLAND_DISPLAY") || set("WAYLAND_SOCKET"), there, &system.join(" ")) {
        None => true,
        Some(why) => {
            tell(&why);
            false
        }
    }
}

pub fn tell(text: &str) {
    eprintln!("{text}");
    let asks: [(&str, &[&str]); 3] = [
        ("zenity", &["--error", "--no-markup", "--title=LinkTok", "--text"]),
        ("kdialog", &["--title", "LinkTok", "--error"]),
        ("xmessage", &["-center"]),
    ];
    for (program, args) in asks {
        let mut c = Command::new(program);
        c.args(args).arg(text).stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null());
        if c.status().is_ok_and(|s| matches!(s.code(), Some(0 | 1))) {
            return;
        }
    }
    super::tray::notify("LinkTok", text);
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn dice_que_falta() {
        let all = |_: &str| true;
        assert_eq!(problem(true, false, all, "ubuntu debian"), None);
        assert_eq!(problem(true, true, all, ""), None);
        assert!(problem(false, false, all, "").is_some_and(|t| t.contains("escritorio")));
        let no_xkb = |n: &str| !n.contains("xkbcommon");
        let t = problem(true, false, no_xkb, "ubuntu debian").unwrap();
        assert!(t.contains("libxkbcommon-x11.so.0") && t.ends_with("sudo apt install libxkbcommon0 libxkbcommon-x11-0"), "{t}");
        assert!(problem(false, true, no_xkb, "fedora").unwrap().ends_with("sudo dnf install libxkbcommon"));
        assert!(problem(false, true, |n: &str| !n.contains("wayland"), "arch").unwrap().ends_with("sudo pacman -S wayland"));
        assert!(problem(true, false, no_xkb, "nixos").unwrap().ends_with("libxkbcommon-x11.so.0"));
    }
}
