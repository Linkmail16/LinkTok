use std::ffi::OsString;
use std::io::Cursor;
use std::os::windows::ffi::OsStringExt;
use std::path::{Path, PathBuf};
use windows::Win32::Foundation::HGLOBAL;
use windows::Win32::System::DataExchange::{
    CloseClipboard, GetClipboardData, IsClipboardFormatAvailable, OpenClipboard, RegisterClipboardFormatW,
};
use windows::Win32::System::Memory::{GlobalLock, GlobalSize, GlobalUnlock};
use windows::Win32::System::Ole::{CF_DIB, CF_HDROP, CF_UNICODETEXT};
use windows::Win32::UI::Shell::{DragQueryFileW, HDROP};
use windows::core::w;

pub use crate::attach::{Attachment, MediaKind, attachable};

fn has(format: u16) -> bool {
    unsafe { IsClipboardFormatAvailable(format.into()) }.is_ok()
}

fn png_format() -> u32 {
    unsafe { RegisterClipboardFormatW(w!("PNG")) }
}

pub fn has_media() -> bool {
    has(CF_HDROP.0) || !has(CF_UNICODETEXT.0) && (has(CF_DIB.0) || has(png_format() as u16))
}

struct Open;
impl Open {
    fn new() -> Option<Self> {
        (0..10).find_map(|i| {
            if i > 0 {
                std::thread::sleep(std::time::Duration::from_millis(20));
            }
            unsafe { OpenClipboard(None) }.is_ok().then_some(Self)
        })
    }

    fn bytes(&self, format: u32) -> Option<Vec<u8>> {
        unsafe {
            let memory = HGLOBAL(GetClipboardData(format).ok()?.0);
            let data = GlobalLock(memory).cast::<u8>();
            if data.is_null() {
                return None;
            }
            let out = std::slice::from_raw_parts(data, GlobalSize(memory)).to_vec();
            let _ = GlobalUnlock(memory);
            Some(out)
        }
    }

    fn files(&self) -> Vec<PathBuf> {
        let Ok(handle) = (unsafe { GetClipboardData(CF_HDROP.0.into()) }) else { return Vec::new() };
        let drop = HDROP(handle.0);
        let count = unsafe { DragQueryFileW(drop, u32::MAX, None) };
        (0..count)
            .map(|i| unsafe {
                let mut name = vec![0u16; DragQueryFileW(drop, i, None) as usize + 1];
                let len = DragQueryFileW(drop, i, Some(&mut name)) as usize;
                OsString::from_wide(&name[..len]).into()
            })
            .collect()
    }
}

impl Drop for Open {
    fn drop(&mut self) {
        let _ = unsafe { CloseClipboard() };
    }
}

fn dib_to_png(dib: &[u8]) -> Option<Vec<u8>> {
    let bmp = image::codecs::bmp::BmpDecoder::new_without_file_header(Cursor::new(dib)).ok()?;
    let picture = image::DynamicImage::from_decoder(bmp).ok()?;
    let mut out = Vec::new();
    picture.to_rgb8().write_to(&mut Cursor::new(&mut out), image::ImageFormat::Png).ok()?;
    Some(out)
}

pub fn media(folder: &Path) -> Vec<PathBuf> {
    if !has_media() {
        return Vec::new();
    }
    let Some(clipboard) = Open::new() else { return Vec::new() };
    let files = clipboard.files();
    if !files.is_empty() || has(CF_UNICODETEXT.0) {
        return files;
    }
    let png = clipboard.bytes(png_format()).filter(|b| b.starts_with(b"\x89PNG"));
    let dib = if png.is_none() { clipboard.bytes(CF_DIB.0.into()) } else { None };
    drop(clipboard);
    let Some(png) = png.or_else(|| dib_to_png(&dib?)) else { return Vec::new() };
    let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap_or_default();
    let path = folder.join(format!("{}.png", now.as_nanos()));
    let saved = std::fs::create_dir_all(folder).and_then(|()| std::fs::write(&path, png));
    match saved {
        Ok(()) => vec![path],
        Err(e) => {
            log::warn!("no se pudo guardar la imagen pegada: {e}");
            Vec::new()
        }
    }
}

pub fn pasted_dir() -> PathBuf {
    crate::shell::cache_dir().join("pasted")
}

#[cfg(test)]
mod tests {
    use super::*;
    use windows::Win32::Foundation::HANDLE;
    use windows::Win32::System::DataExchange::{EmptyClipboard, SetClipboardData};
    use windows::Win32::System::Memory::{GMEM_MOVEABLE, GlobalAlloc};

    fn dib(bits: u16) -> Vec<u8> {
        let mut d = Vec::new();
        for v in [40u32, 2, 2, 1 | u32::from(bits) << 16, 0, 0, 0, 0, 0, 0] {
            d.extend(v.to_le_bytes());
        }
        for row in [[[0, 0, 255], [0, 255, 0]], [[255, 0, 0], [255, 255, 255]]] {
            for px in row {
                d.extend(px);
                d.extend(vec![0; usize::from(bits / 8 - 3)]);
            }
            if bits == 24 {
                d.extend([0, 0]);
            }
        }
        d
    }

    #[test]
    fn copied_image_becomes_png() {
        for bits in [24, 32] {
            let picture = image::load_from_memory(&dib_to_png(&dib(bits)).unwrap()).unwrap().to_rgba8();
            assert_eq!(picture.get_pixel(0, 1).0, [255, 0, 0, 255], "{bits}");
            assert_eq!(picture.get_pixel(1, 1).0, [0, 255, 0, 255]);
            assert_eq!(picture.get_pixel(0, 0).0, [0, 0, 255, 255]);
            assert_eq!(picture.get_pixel(1, 0).0, [255; 4]);
        }
        assert!(dib_to_png(b"nada").is_none());
    }

    #[test]
    fn only_photos_and_videos() {
        let dir = std::env::temp_dir().join(format!("lk-desktop-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let files: Vec<_> = ["a.JPG", "b.mp4", "c.txt", "sin"].iter().map(|n| dir.join(n)).collect();
        files.iter().for_each(|f| std::fs::write(f, "x").unwrap());
        let mut all = files.clone();
        all.push(dir.join("no_existe.png"));
        let got: Vec<_> = attachable(&all).into_iter().map(|a| (a.name, a.kind)).collect();
        assert_eq!(got, [("a.JPG".into(), MediaKind::Image), ("b.mp4".into(), MediaKind::Clip)]);
        std::fs::remove_dir_all(dir).unwrap();
    }

    fn put(items: &[(u32, &[u8])]) {
        unsafe {
            let _open = Open::new().unwrap();
            EmptyClipboard().unwrap();
            for (format, data) in items {
                let memory = GlobalAlloc(GMEM_MOVEABLE, data.len()).unwrap();
                std::ptr::copy_nonoverlapping(data.as_ptr(), GlobalLock(memory).cast(), data.len());
                let _ = GlobalUnlock(memory);
                SetClipboardData(*format, Some(HANDLE(memory.0))).unwrap();
            }
        }
    }

    #[test]
    #[ignore = "cambia lo que haya copiado en el PC"]
    fn from_the_real_clipboard() {
        let dir = std::env::temp_dir().join(format!("lk-pegado-{}", std::process::id()));
        let text: Vec<u8> = "hola\0".encode_utf16().flat_map(u16::to_le_bytes).collect();
        put(&[(CF_DIB.0.into(), &dib(32))]);
        assert!(has_media());
        let saved = media(&dir);
        assert_eq!(image::open(&saved[0]).unwrap().to_rgba8().get_pixel(0, 1).0, [255, 0, 0, 255]);
        put(&[(CF_DIB.0.into(), &dib(32)), (CF_UNICODETEXT.0.into(), &text)]);
        assert!(!has_media() && media(&dir).is_empty());
        let mut drop: Vec<u8> = [20u32, 0, 0, 0, 1].iter().flat_map(|v| v.to_le_bytes()).collect();
        drop.extend("C:\\ñ\\a.png\0D:\\b.mp4\0\0".encode_utf16().flat_map(u16::to_le_bytes));
        put(&[(CF_HDROP.0.into(), &drop)]);
        assert!(has_media());
        assert_eq!(media(&dir), [PathBuf::from("C:\\ñ\\a.png"), PathBuf::from("D:\\b.mp4")]);
        put(&[(CF_UNICODETEXT.0.into(), &text)]);
        assert!(!has_media());
        std::fs::remove_dir_all(dir).unwrap();
    }
}
