use crate::icon;
use lk_lang::tr;
use std::cell::RefCell;
use std::sync::mpsc;
use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, WPARAM};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::Shell::*;
use windows::Win32::UI::WindowsAndMessaging::*;
use windows::core::{HSTRING, w};

const WM_ICON: u32 = WM_APP + 1;
const WM_COMMANDS: u32 = WM_APP + 2;
const NIN_KEYSELECT: u32 = NIN_SELECT | 1;
const RETRY: usize = 1;
const MENU_OPEN: usize = 1;
const MENU_QUIT: usize = 2;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TrayEvent {
    OpenRequested,
    Activated,
    QuitRequested,
}

enum Command {
    Notify(String, String),
    Tooltip(String),
    Close,
}

pub struct Tray {
    window: isize,
    commands: mpsc::Sender<Command>,
}

struct Icon {
    window: HWND,
    small: HICON,
    large: HICON,
    tooltip: String,
    commands: mpsc::Receiver<Command>,
    events: Box<dyn Fn(TrayEvent)>,
    restarted: u32,
}

thread_local!(static ICON: RefCell<Option<std::rc::Rc<RefCell<Icon>>>> = const { RefCell::new(None) });

fn copy_text<const N: usize>(text: &str) -> [u16; N] {
    let mut to = [0; N];
    let mut len = 0;
    for c in text.chars() {
        if len + c.len_utf16() >= N {
            break;
        }
        len += c.encode_utf16(&mut to[len..]).len();
    }
    to
}

impl Icon {
    fn data(&self, flags: NOTIFY_ICON_DATA_FLAGS) -> NOTIFYICONDATAW {
        let mut d = NOTIFYICONDATAW {
            cbSize: size_of::<NOTIFYICONDATAW>() as u32,
            hWnd: self.window,
            uID: 1,
            uFlags: flags,
            uCallbackMessage: WM_ICON,
            hIcon: self.small,
            ..Default::default()
        };
        d.szTip = copy_text(&self.tooltip);
        d
    }

    fn add(&self) -> bool {
        let mut d = self.data(NIF_MESSAGE | NIF_ICON | NIF_TIP | NIF_SHOWTIP);
        d.Anonymous.uVersion = NOTIFYICON_VERSION_4;
        let put = unsafe { Shell_NotifyIconW(NIM_ADD, &d).as_bool() || Shell_NotifyIconW(NIM_MODIFY, &d).as_bool() };
        put && unsafe { Shell_NotifyIconW(NIM_SETVERSION, &d) }.as_bool()
    }

    fn keep_adding(&self) {
        unsafe {
            if self.add() {
                let _ = KillTimer(Some(self.window), RETRY);
            } else if SetTimer(Some(self.window), RETRY, 3000, None) == 0 {
                log::warn!("bandeja: sin ícono");
            }
        }
    }

    fn run(&mut self, command: Command) {
        match command {
            Command::Tooltip(text) => {
                self.tooltip = text;
                let _ = unsafe { Shell_NotifyIconW(NIM_MODIFY, &self.data(NIF_TIP | NIF_SHOWTIP)) };
            }
            Command::Notify(title, message) => {
                let mut d = self.data(NIF_INFO);
                d.szInfoTitle = copy_text(&title);
                d.szInfo = copy_text(&message);
                d.dwInfoFlags = NIIF_USER | NIIF_LARGE_ICON;
                d.hBalloonIcon = self.large;
                let _ = unsafe { Shell_NotifyIconW(NIM_MODIFY, &d) };
            }
            Command::Close => {}
        }
    }
}

fn show_menu(window: HWND, x: i32, y: i32) -> Option<TrayEvent> {
    unsafe {
        let menu = CreatePopupMenu().ok()?;
        let _ = AppendMenuW(menu, MF_STRING, MENU_OPEN, &HSTRING::from(tr!("Abrir LinkTok")));
        let _ = AppendMenuW(menu, MF_SEPARATOR, 0, None);
        let _ = AppendMenuW(menu, MF_STRING, MENU_QUIT, &HSTRING::from(tr!("Salir")));
        let _ = SetForegroundWindow(window);
        let picked = TrackPopupMenu(menu, TPM_RETURNCMD | TPM_NONOTIFY | TPM_RIGHTBUTTON, x, y, None, window, None);
        let _ = PostMessageW(Some(window), WM_NULL, WPARAM(0), LPARAM(0));
        let _ = DestroyMenu(menu);
        match picked.0 as usize {
            MENU_OPEN => Some(TrayEvent::OpenRequested),
            MENU_QUIT => Some(TrayEvent::QuitRequested),
            _ => None,
        }
    }
}

unsafe extern "system" fn window_proc(window: HWND, message: u32, w: WPARAM, l: LPARAM) -> LRESULT {
    let icon = ICON.with(|i| i.try_borrow().ok().and_then(|i| i.clone()));
    let Some(icon) = icon else { return unsafe { DefWindowProcW(window, message, w, l) } };
    match message {
        WM_COMMANDS => {
            while let Some(command) = icon.try_borrow().ok().and_then(|i| i.commands.try_recv().ok()) {
                if matches!(command, Command::Close) {
                    let _ = unsafe { DestroyWindow(window) };
                    break;
                }
                if let Ok(mut i) = icon.try_borrow_mut() {
                    i.run(command);
                }
            }
        }
        WM_ICON => {
            let event = match l.0 as u32 & 0xffff {
                NIN_SELECT | NIN_KEYSELECT => Some(TrayEvent::OpenRequested),
                NIN_BALLOONUSERCLICK => Some(TrayEvent::Activated),
                WM_CONTEXTMENU => show_menu(window, w.0 as i16 as i32, (w.0 >> 16) as i16 as i32),
                _ => None,
            };
            if let (Some(event), Ok(i)) = (event, icon.try_borrow()) {
                (i.events)(event);
            }
        }
        WM_TIMER if w.0 == RETRY => {
            if let Ok(i) = icon.try_borrow() {
                i.keep_adding();
            }
        }
        WM_DESTROY => {
            if let Ok(i) = icon.try_borrow() {
                let _ = unsafe { Shell_NotifyIconW(NIM_DELETE, &i.data(Default::default())) };
            }
            unsafe { PostQuitMessage(0) };
        }
        _ => {
            if let Ok(i) = icon.try_borrow()
                && message == i.restarted
            {
                i.keep_adding();
            }
            return unsafe { DefWindowProcW(window, message, w, l) };
        }
    }
    LRESULT(0)
}

fn create_window() -> windows::core::Result<HWND> {
    unsafe {
        let module = GetModuleHandleW(None)?;
        let class =
            WNDCLASSW { lpfnWndProc: Some(window_proc), hInstance: module.into(), lpszClassName: w!("LinkTokTray"), ..Default::default() };
        RegisterClassW(&class);
        CreateWindowExW(WS_EX_TOOLWINDOW, w!("LinkTokTray"), w!("LinkTok"), WS_POPUP, 0, 0, 0, 0, None, None, Some(module.into()), None)
    }
}

pub fn possible() -> bool {
    true
}

impl Tray {
    pub fn new(events: impl Fn(TrayEvent) + Send + 'static) -> Option<Self> {
        let (commands, queue) = mpsc::channel();
        let (ready, wait) = mpsc::channel();
        let run = move || {
            let window = match create_window() {
                Ok(w) => w,
                Err(e) => return log::warn!("bandeja: {e}"),
            };
            let size = |metric| unsafe { GetSystemMetrics(metric) }.clamp(16, 256) as u32;
            let make = |metric| icon::app_hicon(size(metric)).unwrap_or_default();
            let icon = Icon {
                window,
                small: make(SM_CXSMICON),
                large: make(SM_CXICON),
                tooltip: "LinkTok".into(),
                commands: queue,
                events: Box::new(events),
                restarted: unsafe { RegisterWindowMessageW(w!("TaskbarCreated")) },
            };
            icon.keep_adding();
            let (small, large) = (icon.small, icon.large);
            ICON.with(|i| *i.borrow_mut() = Some(std::rc::Rc::new(RefCell::new(icon))));
            let _ = ready.send(window.0 as isize);
            let mut message = MSG::default();
            unsafe {
                while GetMessageW(&mut message, None, 0, 0).0 > 0 {
                    let _ = TranslateMessage(&message);
                    DispatchMessageW(&message);
                }
                ICON.with(|i| i.borrow_mut().take());
                let _ = DestroyIcon(small);
                let _ = DestroyIcon(large);
            }
        };
        std::thread::Builder::new().name("bandeja".into()).spawn(run).ok()?;
        wait.recv().ok().map(|window| Self { window, commands })
    }

    fn send(&self, command: Command) {
        if self.commands.send(command).is_ok() {
            let _ = unsafe { PostMessageW(Some(crate::hwnd(self.window)), WM_COMMANDS, WPARAM(0), LPARAM(0)) };
        }
    }

    pub fn visible(&self) -> bool {
        true
    }

    pub fn notify(&self, title: &str, message: &str) {
        self.send(Command::Notify(title.into(), message.into()));
    }

    pub fn set_unread(&self, count: usize) {
        self.send(Command::Tooltip(if count > 0 { tr!("LinkTok — %n notificación(es) nueva(s)", n = count) } else { "LinkTok".into() }));
    }
}

impl Drop for Tray {
    fn drop(&mut self) {
        self.send(Command::Close);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn long_texts_are_cut_between_letters() {
        let field: [u16; 6] = copy_text("abcd🎁");
        assert_eq!(field, [97, 98, 99, 100, 0, 0]);
        let field: [u16; 6] = copy_text("ñ");
        assert_eq!(field, [0xf1, 0, 0, 0, 0, 0]);
        let field: [u16; 6] = copy_text("abcdefgh");
        assert_eq!(field, [97, 98, 99, 100, 101, 0]);
    }
}
