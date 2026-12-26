use crate::wide;
use windows::Win32::Foundation::{COLORREF, HWND, LPARAM, LRESULT, POINT, RECT, WPARAM};
use windows::Win32::Graphics::Dwm::{
    DWMNCRP_DISABLED, DWMWA_BORDER_COLOR, DWMWA_CAPTION_COLOR, DWMWA_COLOR_NONE, DWMWA_NCRENDERING_ENABLED, DWMWA_NCRENDERING_POLICY,
    DWMWA_TEXT_COLOR, DWMWA_USE_IMMERSIVE_DARK_MODE, DwmGetWindowAttribute, DwmSetWindowAttribute,
};
use windows::Win32::Graphics::Gdi::{
    GetMonitorInfoW, MONITOR_DEFAULTTONEAREST, MONITOR_DEFAULTTOPRIMARY, MONITORINFO, MonitorFromPoint, MonitorFromWindow,
};
use windows::Win32::Media::Audio::{PlaySoundW, SND_ALIAS, SND_ASYNC, SND_NODEFAULT};
use windows::Win32::System::SystemInformation::GetTickCount;
use windows::Win32::System::Threading::GetCurrentThreadId;
use windows::Win32::UI::HiDpi::{GetDpiForMonitor, GetDpiForWindow, GetSystemMetricsForDpi, MDT_EFFECTIVE_DPI};
use windows::Win32::UI::Input::KeyboardAndMouse::{GetLastInputInfo, LASTINPUTINFO};
use windows::Win32::UI::Shell::{DefSubclassProc, RemoveWindowSubclass, SetWindowSubclass};
use windows::Win32::UI::WindowsAndMessaging::*;
use windows::core::{BOOL, PCWSTR};

pub fn set_title_bar(window: HWND, back: [u8; 3], text: [u8; 3], dark: bool) {
    let color = |[r, g, b]: [u8; 3]| COLORREF(u32::from_le_bytes([r, g, b, 0]));
    let (on, back, text) = (u32::from(dark), color(back), color(text));
    unsafe {
        let _ = DwmSetWindowAttribute(window, DWMWA_USE_IMMERSIVE_DARK_MODE, (&raw const on).cast(), 4);
        let _ = DwmSetWindowAttribute(window, DWMWA_CAPTION_COLOR, (&raw const back).cast(), 4);
        let _ = DwmSetWindowAttribute(window, DWMWA_TEXT_COLOR, (&raw const text).cast(), 4);
    }
}

pub fn bring_to_front(window: HWND) {
    unsafe {
        let _ = ShowWindow(window, if IsIconic(window).as_bool() { SW_RESTORE } else { SW_SHOW });
        let _ = BringWindowToTop(window);
        let _ = SetForegroundWindow(window);
    }
}

pub fn set_icons(window: HWND) {
    unsafe {
        let dpi = GetDpiForWindow(window).max(96);
        for (kind, metric) in [(ICON_SMALL, SM_CXSMICON), (ICON_BIG, SM_CXICON)] {
            match crate::icon::app_hicon(GetSystemMetricsForDpi(metric, dpi).clamp(16, 256) as u32) {
                Ok(icon) => _ = SendMessageW(window, WM_SETICON, Some(WPARAM(kind as usize)), Some(LPARAM(icon.0 as isize))),
                Err(e) => log::warn!("ícono de la ventana: {e}"),
            }
        }
    }
}

pub fn flash(window: HWND) {
    let info = FLASHWINFO {
        cbSize: size_of::<FLASHWINFO>() as u32,
        hwnd: window,
        dwFlags: FLASHW_TRAY | FLASHW_TIMERNOFG,
        uCount: 0,
        dwTimeout: 0,
    };
    let _ = unsafe { FlashWindowEx(&info) };
}

pub fn make_overlay(window: HWND) {
    unsafe {
        let style = GetWindowLongPtrW(window, GWL_EXSTYLE) | (WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE).0 as Long;
        SetWindowLongPtrW(window, GWL_EXSTYLE, style & !(WS_EX_APPWINDOW.0 as Long));
        let _ = SetWindowPos(window, Some(HWND_TOPMOST), 0, 0, 0, 0, SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE | SWP_FRAMECHANGED);
    }
}

#[cfg(target_pointer_width = "32")]
type Long = i32;
#[cfg(target_pointer_width = "64")]
type Long = isize;

const FRAME_STYLES: u32 = WS_CAPTION.0 | WS_SYSMENU.0 | WS_THICKFRAME.0;
const BARE: usize = 1;

pub fn bare_window(window: HWND) {
    unsafe {
        if !SetWindowSubclass(window, Some(keep_bare), BARE, 0).as_bool() {
            log::warn!("ventana sin marco: no se pudo vigilar su estilo");
        }
        let style = GetWindowLongPtrW(window, GWL_STYLE);
        SetWindowLongPtrW(window, GWL_STYLE, style & !(FRAME_STYLES as Long));
        let _ = SetWindowPos(window, None, 0, 0, 0, 0, SWP_NOMOVE | SWP_NOSIZE | SWP_NOZORDER | SWP_NOACTIVATE | SWP_FRAMECHANGED);
        let (policy, none) = (DWMNCRP_DISABLED.0, DWMWA_COLOR_NONE);
        let _ = DwmSetWindowAttribute(window, DWMWA_NCRENDERING_POLICY, (&raw const policy).cast(), 4);
        let _ = DwmSetWindowAttribute(window, DWMWA_BORDER_COLOR, (&raw const none).cast(), 4);
    }
}

unsafe extern "system" fn keep_bare(window: HWND, message: u32, w: WPARAM, l: LPARAM, _: usize, _: usize) -> LRESULT {
    unsafe {
        match message {
            WM_STYLECHANGING if w.0 as i32 == GWL_STYLE.0 => (*(l.0 as *mut STYLESTRUCT)).styleNew &= !FRAME_STYLES,
            WM_NCCALCSIZE if w.0 != 0 => return LRESULT(0),
            WM_NCDESTROY => _ = RemoveWindowSubclass(window, Some(keep_bare), BARE),
            _ => {}
        }
        DefSubclassProc(window, message, w, l)
    }
}

#[doc(hidden)]
pub fn force_frame(window: HWND) -> String {
    let (mut outer, mut inner, mut rendering) = (RECT::default(), RECT::default(), BOOL(0));
    unsafe {
        let before = GetWindowLongPtrW(window, GWL_STYLE) as u32;
        SetWindowLongPtrW(window, GWL_STYLE, (before | FRAME_STYLES) as Long);
        let _ = SetWindowPos(window, None, 0, 0, 0, 0, SWP_NOMOVE | SWP_NOSIZE | SWP_NOZORDER | SWP_NOACTIVATE | SWP_FRAMECHANGED);
        let after = GetWindowLongPtrW(window, GWL_STYLE) as u32;
        let _ = GetWindowRect(window, &mut outer);
        let _ = GetClientRect(window, &mut inner);
        let _ = DwmGetWindowAttribute(window, DWMWA_NCRENDERING_ENABLED, (&raw mut rendering).cast(), 4);
        format!(
            "estilo {before:08x} -> {after:08x} (marco {:08x}), por fuera {}x{}, por dentro {}x{}, marco de DWM {}",
            after & FRAME_STYLES,
            outer.right - outer.left,
            outer.bottom - outer.top,
            inner.right,
            inner.bottom,
            rendering.as_bool()
        )
    }
}

pub fn find_own(title: &str) -> Option<HWND> {
    struct Search {
        title: Vec<u16>,
        found: Option<HWND>,
    }

    unsafe extern "system" fn each(window: HWND, l: LPARAM) -> BOOL {
        let s = unsafe { &mut *(l.0 as *mut Search) };
        let mut text = [0u16; 256];
        let n = unsafe { GetWindowTextW(window, &mut text) } as usize;
        if text[..n] == s.title[..] {
            s.found = Some(window);
        }
        s.found.is_none().into()
    }
    let mut s = Search { title: title.encode_utf16().collect(), found: None };
    let _ = unsafe { EnumThreadWindows(GetCurrentThreadId(), Some(each), LPARAM((&raw mut s) as isize)) };
    s.found
}

pub fn in_front() -> Option<HWND> {
    let w = unsafe { GetForegroundWindow() };
    (!w.is_invalid()).then_some(w)
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct WorkArea {
    pub x: i32,
    pub y: i32,
    pub width: i32,
    pub height: i32,
    pub scale: f32,
}

pub fn work_area(window: Option<HWND>) -> WorkArea {
    let mut info = MONITORINFO { cbSize: size_of::<MONITORINFO>() as u32, ..Default::default() };
    let (mut dpi, mut dpi_y) = (96, 96);
    unsafe {
        let monitor = match window {
            Some(w) => MonitorFromWindow(w, MONITOR_DEFAULTTONEAREST),
            None => MonitorFromPoint(POINT::default(), MONITOR_DEFAULTTOPRIMARY),
        };
        if !GetMonitorInfoW(monitor, &mut info).as_bool() {
            info.rcWork = RECT { left: 0, top: 0, right: 1280, bottom: 720 };
        }
        if GetDpiForMonitor(monitor, MDT_EFFECTIVE_DPI, &mut dpi, &mut dpi_y).is_err() {
            dpi = 96;
        }
    }
    let RECT { left, top, right, bottom } = info.rcWork;
    WorkArea { x: left, y: top, width: right - left, height: bottom - top, scale: dpi as f32 / 96.0 }
}

pub fn fit_to_screen(window: HWND) {
    let (area, mut r) = (work_area(Some(window)), RECT::default());
    if unsafe { GetWindowRect(window, &mut r) }.is_err() {
        return;
    }
    let now = [r.left, r.top, r.right - r.left, r.bottom - r.top];
    let [x, y, w, h] = fit(now, &area);
    if [x, y, w, h] != now {
        let _ = unsafe { SetWindowPos(window, None, x, y, w, h, SWP_NOZORDER | SWP_NOACTIVATE) };
    }
}

fn fit([x, y, w, h]: [i32; 4], area: &WorkArea) -> [i32; 4] {
    let (w, h) = (w.min(area.width), h.min(area.height));
    [x.clamp(area.x, area.x + area.width - w), y.clamp(area.y, area.y + area.height - h), w, h]
}

pub fn idle_ms() -> u32 {
    let mut last = LASTINPUTINFO { cbSize: size_of::<LASTINPUTINFO>() as u32, dwTime: 0 };
    unsafe { if GetLastInputInfo(&mut last).as_bool() { GetTickCount().wrapping_sub(last.dwTime) } else { 0 } }
}

pub fn play_sound() {
    for alias in ["Notification.IM", "Notification.Default"] {
        let name = wide(alias);
        if unsafe { PlaySoundW(PCWSTR(name.as_ptr()), None, SND_ALIAS | SND_ASYNC | SND_NODEFAULT) }.as_bool() {
            break;
        }
    }
}

pub fn clear_type() -> Option<bool> {
    use windows::Win32::UI::WindowsAndMessaging::*;
    let ask = |what| {
        let mut v = 0u32;
        unsafe { SystemParametersInfoW(what, 0, Some((&raw mut v).cast()), Default::default()) }.ok().map(|()| v)
    };
    let on = ask(SPI_GETFONTSMOOTHING)? != 0 && ask(SPI_GETFONTSMOOTHINGTYPE)? == FE_FONTSMOOTHINGCLEARTYPE;
    on.then(|| ask(SPI_GETFONTSMOOTHINGORIENTATION) != Some(FE_FONTSMOOTHINGORIENTATIONBGR))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cabe_en_la_pantalla() {
        let laptop = WorkArea { x: 0, y: 0, width: 1920, height: 1032, scale: 1.5 };
        assert_eq!(fit([78, 78, 1942, 1136], &laptop), [0, 0, 1920, 1032]);
        assert_eq!(fit([100, 50, 900, 600], &laptop), [100, 50, 900, 600]);
        let left = WorkArea { x: -2560, y: -300, width: 2560, height: 1400, scale: 1.0 };
        assert_eq!(fit([-600, 900, 1280, 800], &left), [-1280, 300, 1280, 800]);
        use windows::core::w;
        unsafe {
            let window =
                CreateWindowExW(WS_EX_TOOLWINDOW, w!("STATIC"), w!(""), WS_POPUP, 9000, 9000, 90, 90, None, None, None, None).unwrap();
            fit_to_screen(window);
            let (area, mut r) = (work_area(Some(window)), RECT::default());
            GetWindowRect(window, &mut r).unwrap();
            assert_eq!((r.right, r.bottom), (area.x + area.width, area.y + area.height));
            DestroyWindow(window).unwrap();
        }
    }

    #[test]
    fn el_marco_no_vuelve_aunque_lo_fuercen() {
        use windows::core::w;
        const TITLE: &str = "LinkTok prueba sin marco";
        let title = wide(TITLE);
        let framed = WS_POPUP | WINDOW_STYLE(FRAME_STYLES);
        unsafe {
            let window =
                CreateWindowExW(WS_EX_TOOLWINDOW, w!("STATIC"), PCWSTR(title.as_ptr()), framed, 0, 0, 40, 40, None, None, None, None)
                    .unwrap();
            let style = || GetWindowLongPtrW(window, GWL_STYLE) as u32;
            assert_eq!(style() & FRAME_STYLES, FRAME_STYLES);
            assert_eq!(find_own(TITLE), Some(window));
            assert_eq!(std::thread::spawn(|| find_own(TITLE).is_none()).join().ok(), Some(true));
            bare_window(window);
            assert_eq!(style() & FRAME_STYLES, 0);
            let mut inside = RECT::default();
            GetClientRect(window, &mut inside).unwrap();
            assert_eq!((inside.right, inside.bottom), (40, 40));
            SetWindowLongPtrW(window, GWL_STYLE, (framed.0 | WS_VISIBLE.0) as Long);
            assert_eq!(style() & FRAME_STYLES, 0);
            assert_ne!(style() & WS_VISIBLE.0, 0);
            DestroyWindow(window).unwrap();
        }
    }
}
