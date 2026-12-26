mod attach;
#[cfg(windows)]
pub mod clipboard;
pub mod dialogs;
pub mod icon;
#[cfg(windows)]
pub mod instance;
#[cfg(windows)]
pub mod memory;
#[cfg(windows)]
pub mod shell;
#[cfg(windows)]
pub mod shortcut;
#[cfg(windows)]
pub mod tray;
#[cfg(windows)]
pub mod window;

#[cfg(not(windows))]
mod linux;
#[cfg(not(windows))]
pub use linux::{clipboard, instance, libraries, memory, shell, shortcut, tray, window};

#[cfg(windows)]
pub use windows::Win32::Foundation::HWND;

#[cfg(not(windows))]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct HWND(pub isize);

pub fn hwnd(raw: isize) -> HWND {
    HWND(raw as _)
}

#[cfg(windows)]
fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain([0]).collect()
}
