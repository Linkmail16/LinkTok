use crate::HWND;
use std::process::{Command, Stdio};
use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};
use x11rb::connection::Connection;
use x11rb::protocol::xproto::{AtomEnum, ConnectionExt};

pub fn set_title_bar(_window: HWND, _back: [u8; 3], _text: [u8; 3], _dark: bool) {}
pub fn bring_to_front(_window: HWND) {}
pub fn set_icons(_window: HWND) {}
pub fn flash(_window: HWND) {}
pub fn fit_to_screen(_window: HWND) {}
pub fn make_overlay(_window: HWND) {}
pub fn bare_window(_window: HWND) {}
#[doc(hidden)]
pub fn force_frame(_window: HWND) -> String {
    "en Linux el marco es del gestor de ventanas".into()
}

pub(super) fn on_wayland() -> bool {
    ["WAYLAND_DISPLAY", "WAYLAND_SOCKET"].iter().any(|k| std::env::var_os(k).is_some_and(|v| !v.is_empty()))
}

pub fn find_own(_title: &str) -> Option<HWND> {
    Some(HWND(0))
}

pub fn in_front() -> Option<HWND> {
    None
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct WorkArea {
    pub x: i32,
    pub y: i32,
    pub width: i32,
    pub height: i32,
    pub scale: f32,
}

pub fn work_area(_window: Option<HWND>) -> WorkArea {
    static LAST: Mutex<Option<(Instant, WorkArea)>> = Mutex::new(None);
    let mut last = LAST.lock().unwrap_or_else(|e| e.into_inner());
    if let Some((_, area)) = last.filter(|(at, _)| at.elapsed() < Duration::from_secs(5)) {
        return area;
    }
    let area = x11_area().unwrap_or(WorkArea { x: 0, y: 0, width: 1280, height: 720, scale: 1.0 });
    *last = Some((Instant::now(), area));
    area
}

fn x11_area() -> Option<WorkArea> {
    let (c, screen) = x11rb::connect(None).ok()?;
    let screen = c.setup().roots.get(screen)?;
    let atom = |name: &[u8]| Some(c.intern_atom(true, name).ok()?.reply().ok()?.atom).filter(|a| *a != 0);
    let list = |name: &[u8]| -> Option<Vec<u32>> {
        let r = c.get_property(false, screen.root, atom(name)?, AtomEnum::CARDINAL, 0, 256).ok()?.reply().ok()?;
        Some(r.value32()?.collect())
    };
    let desk = list(b"_NET_CURRENT_DESKTOP").and_then(|l| l.first().copied()).unwrap_or(0) as usize;
    let whole = [0, 0, screen.width_in_pixels as u32, screen.height_in_pixels as u32];
    let area = list(b"_NET_WORKAREA").and_then(|l| <[u32; 4]>::try_from(l.get(desk * 4..desk * 4 + 4)?).ok()).unwrap_or(whole);
    let main = first_monitor(&c, screen.root).unwrap_or(whole);
    let (x0, y0) = (area[0].max(main[0]), area[1].max(main[1]));
    let (x1, y1) = ((area[0] + area[2]).min(main[0] + main[2]), (area[1] + area[3]).min(main[1] + main[3]));
    let area = if x1 > x0 && y1 > y0 { [x0, y0, x1 - x0, y1 - y0] } else { main };
    Some(WorkArea { x: area[0] as i32, y: area[1] as i32, width: area[2] as i32, height: area[3] as i32, scale: scale(&c) })
}

fn first_monitor(c: &impl Connection, root: u32) -> Option<[u32; 4]> {
    use x11rb::protocol::randr::ConnectionExt as _;
    let r = c.randr_get_monitors(root, true).ok()?.reply().ok()?;
    let m = r.monitors.iter().find(|m| m.primary).or(r.monitors.first())?;
    Some([m.x.max(0) as u32, m.y.max(0) as u32, m.width as u32, m.height as u32])
}

fn scale(c: &impl Connection) -> f32 {
    let forced = std::env::var("WINIT_X11_SCALE_FACTOR").ok().and_then(|v| v.parse().ok());
    let dpi = || x11rb::resource_manager::new_from_default(c).ok()?.get_value::<f32>("Xft.dpi", "").ok()?;
    forced.or_else(|| dpi().map(|d| d / 96.0)).filter(|s| (0.5..=5.0).contains(s)).unwrap_or(1.0)
}

pub fn idle_ms() -> u32 {
    static KNOWN: Mutex<Option<(Instant, u32)>> = Mutex::new(None);
    static ASKING: AtomicBool = AtomicBool::new(false);
    let known = *KNOWN.lock().unwrap_or_else(|e| e.into_inner());
    if known.is_none_or(|(at, _)| at.elapsed() > Duration::from_secs(2)) && !ASKING.swap(true, Ordering::AcqRel) {
        std::thread::spawn(|| {
            let ms = ask_idle();
            *KNOWN.lock().unwrap_or_else(|e| e.into_inner()) = Some((Instant::now(), ms));
            ASKING.store(false, Ordering::Release);
        });
    }
    known.map_or(0, |(_, ms)| ms)
}

fn ask_idle() -> u32 {
    let ask = |name: &str, path: &str, method: &str| {
        let interface = name.strip_suffix(".Core").unwrap_or(name);
        let m = super::bus()?.call_method(Some(name), path, Some(interface), method, &()).ok()?;
        let body = m.body();
        body.deserialize::<u64>().ok().or_else(|| Some(body.deserialize::<u32>().ok()? as u64))
    };
    ask("org.gnome.Mutter.IdleMonitor", "/org/gnome/Mutter/IdleMonitor/Core", "GetIdletime")
        .or_else(x11_idle)
        .or_else(|| ask("org.freedesktop.ScreenSaver", "/org/freedesktop/ScreenSaver", "GetSessionIdleTime"))
        .unwrap_or(0)
        .min(u32::MAX as u64) as u32
}

fn x11_idle() -> Option<u64> {
    use x11rb::protocol::screensaver::ConnectionExt as _;
    if std::env::var_os("WAYLAND_DISPLAY").is_some() {
        return None;
    }
    let (c, screen) = x11rb::connect(None).ok()?;
    let root = c.setup().roots.get(screen)?.root;
    Some(c.screensaver_query_info(root).ok()?.reply().ok()?.ms_since_user_input as u64)
}

pub fn play_sound() {
    const FOLDER: &str = "/usr/share/sounds/freedesktop/stereo";
    std::thread::spawn(|| {
        let Some(file) =
            ["message-new-instant.oga", "message.oga"].iter().map(|f| format!("{FOLDER}/{f}")).find(|f| std::path::Path::new(f).exists())
        else {
            return;
        };
        for player in ["pw-play", "paplay"] {
            if Command::new(player)
                .arg(&file)
                .stdin(Stdio::null())
                .stdout(Stdio::null())
                .stderr(Stdio::null())
                .status()
                .is_ok_and(|s| s.success())
            {
                return;
            }
        }
    });
}

pub fn clear_type() -> Option<bool> {
    None
}
