pub use crate::attach::{Attachment, MediaKind, attachable};
use arboard::Clipboard;
use std::path::{Path, PathBuf};

fn open() -> Option<Clipboard> {
    Clipboard::new().inspect_err(|e| log::debug!("portapapeles: {e}")).ok()
}

pub fn has_media() -> bool {
    let Some(mut c) = open() else { return false };
    c.get().file_list().is_ok_and(|l| !l.is_empty()) || c.get_text().map_or(true, |t| t.is_empty()) && c.get_image().is_ok()
}

pub fn media(folder: &Path) -> Vec<PathBuf> {
    let Some(mut c) = open() else { return Vec::new() };
    if let Ok(files) = c.get().file_list()
        && !files.is_empty()
    {
        return files;
    }
    if c.get_text().is_ok_and(|t| !t.is_empty()) {
        return Vec::new();
    }
    let Some(image) = c.get_image().ok().and_then(|i| image::RgbaImage::from_raw(i.width as u32, i.height as u32, i.bytes.into_owned()))
    else {
        return Vec::new();
    };
    let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_nanos());
    let path = folder.join(format!("pegado-{now:x}.png"));
    let saved = std::fs::create_dir_all(folder).is_ok() && image.save(&path).is_ok();
    if saved { vec![path] } else { Vec::new() }
}

pub fn pasted_dir() -> PathBuf {
    lk_data::cache_dir().join("pasted")
}
