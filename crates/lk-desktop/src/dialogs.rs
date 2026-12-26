use crate::HWND;
use lk_lang::key;
#[cfg(windows)]
use raw_window_handle::{DisplayHandle, HandleError, HasDisplayHandle, HasWindowHandle, RawWindowHandle, Win32WindowHandle, WindowHandle};
#[cfg(windows)]
use std::num::NonZeroIsize;
use std::path::PathBuf;

pub const MEDIA: Filter =
    Filter { name: key!("Fotos y videos"), extensions: &["jpg", "jpeg", "png", "webp", "bmp", "gif", "mp4", "mov", "m4v", "webm", "mkv"] };
pub const IMAGES: Filter = Filter { name: key!("Imágenes"), extensions: &["jpg", "jpeg", "png", "webp", "bmp"] };

#[derive(Clone, Copy, Debug)]
pub struct Filter {
    pub name: &'static str,
    pub extensions: &'static [&'static str],
}

#[cfg(windows)]
struct Parent(NonZeroIsize);
#[cfg(windows)]
impl HasWindowHandle for Parent {
    fn window_handle(&self) -> Result<WindowHandle<'_>, HandleError> {
        Ok(unsafe { WindowHandle::borrow_raw(RawWindowHandle::Win32(Win32WindowHandle::new(self.0))) })
    }
}

#[cfg(windows)]
impl HasDisplayHandle for Parent {
    fn display_handle(&self) -> Result<DisplayHandle<'_>, HandleError> {
        Ok(DisplayHandle::windows())
    }
}

#[cfg(windows)]
fn open(parent: Option<HWND>, title: &str, filter: Filter, run: impl FnOnce(rfd::FileDialog) + Send + 'static) {
    let (title, parent) = (title.to_owned(), parent.and_then(|h| NonZeroIsize::new(h.0 as isize)));
    std::thread::spawn(move || {
        let mut dialog = rfd::FileDialog::new().set_title(title).add_filter(lk_lang::text(filter.name), filter.extensions);
        if let Some(parent) = parent {
            dialog = dialog.set_parent(&Parent(parent));
        }
        run(dialog);
    });
}

#[cfg(not(windows))]
fn open(_: Option<HWND>, title: &str, filter: Filter, run: impl FnOnce(rfd::FileDialog) + Send + 'static) {
    let title = title.to_owned();
    let list: Vec<String> = filter.extensions.iter().flat_map(|e| [e.to_string(), e.to_uppercase()]).collect();
    std::thread::spawn(move || run(rfd::FileDialog::new().set_title(title).add_filter(lk_lang::text(filter.name), &list)));
}

pub fn pick_files(parent: Option<HWND>, title: &str, filter: Filter, done: impl FnOnce(Vec<PathBuf>) + Send + 'static) {
    open(parent, title, filter, |d| {
        if let Some(files) = d.pick_files() {
            done(files)
        }
    });
}

pub fn pick_file(parent: Option<HWND>, title: &str, filter: Filter, done: impl FnOnce(PathBuf) + Send + 'static) {
    open(parent, title, filter, |d| {
        if let Some(file) = d.pick_file() {
            done(file)
        }
    });
}
