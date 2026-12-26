use crate::core::Dm;
use crate::message::Kind;
use crate::util::{Dirs, suffix, uuid};
use std::path::{Path, PathBuf};

#[derive(Clone, Debug, PartialEq)]
pub struct Attachment {
    pub path: PathBuf,
    pub kind: Kind,
    pub name: String,
}

fn attachable<P: AsRef<Path>>(files: &[P]) -> Vec<Attachment> {
    let kind = |p: &Path| match suffix(p).as_str() {
        "jpg" | "jpeg" | "png" | "webp" | "bmp" | "gif" | "jfif" => Some(Kind::Image),
        "mp4" | "mov" | "m4v" | "webm" | "mkv" => Some(Kind::Clip),
        _ => None,
    };
    files
        .iter()
        .map(AsRef::as_ref)
        .filter(|p| p.is_file())
        .filter_map(|p| Some(Attachment { path: p.to_owned(), kind: kind(p)?, name: p.file_name()?.to_string_lossy().into_owned() }))
        .collect()
}

impl Dm {
    pub fn attachable<P: AsRef<Path>>(&self, files: &[P]) -> Vec<Attachment> {
        attachable(files)
    }

    pub fn clipboard_media(&self) -> Vec<PathBuf> {
        clipboard_media(&self.0.dirs)
    }
}

#[derive(Default)]
struct Copied {
    files: Vec<PathBuf>,
    png: Option<Vec<u8>>,
    image: Option<image::DynamicImage>,
}

fn clipboard_media(dirs: &Dirs) -> Vec<PathBuf> {
    let Copied { files, png, image } = system::copied();
    if !files.is_empty() {
        return files;
    }
    let path = dirs.cache.join("pasted").join(format!("{}.png", uuid()));
    if let Some(png) = png.filter(|b| image::guess_format(b).is_ok_and(|f| f == image::ImageFormat::Png)) {
        return if crate::util::write_file(&path, &png) { vec![path] } else { Vec::new() };
    }
    let saved = image.is_some_and(|i| std::fs::create_dir_all(dirs.cache.join("pasted")).is_ok() && i.to_rgb8().save(&path).is_ok());
    if saved { vec![path] } else { Vec::new() }
}

#[cfg(windows)]
mod system {
    use super::Copied;
    use std::path::PathBuf;
    use windows::Win32::Foundation::{HANDLE, HGLOBAL};
    use windows::Win32::System::DataExchange::{
        CloseClipboard, GetClipboardData, IsClipboardFormatAvailable, OpenClipboard, RegisterClipboardFormatW,
    };
    use windows::Win32::System::Memory::{GlobalLock, GlobalSize, GlobalUnlock};
    use windows::Win32::System::Ole::{CF_DIB, CF_HDROP, CF_UNICODETEXT};
    use windows::Win32::UI::Shell::{DragQueryFileW, HDROP};
    use windows::core::w;

    struct Open;
    impl Drop for Open {
        fn drop(&mut self) {
            let _ = unsafe { CloseClipboard() };
        }
    }

    fn bytes(format: u32) -> Option<Vec<u8>> {
        unsafe {
            let h: HANDLE = GetClipboardData(format).ok()?;
            let mem = HGLOBAL(h.0);
            let p = GlobalLock(mem);
            if p.is_null() {
                return None;
            }
            let data = std::slice::from_raw_parts(p.cast::<u8>(), GlobalSize(mem)).to_vec();
            let _ = GlobalUnlock(mem);
            Some(data)
        }
    }

    fn dropped() -> Vec<PathBuf> {
        unsafe {
            let Ok(h) = GetClipboardData(u32::from(CF_HDROP.0)) else { return Vec::new() };
            let drop = HDROP(h.0);
            (0..DragQueryFileW(drop, u32::MAX, None))
                .map(|i| {
                    let mut buf = vec![0u16; DragQueryFileW(drop, i, None) as usize + 1];
                    let n = DragQueryFileW(drop, i, Some(&mut buf)) as usize;
                    PathBuf::from(String::from_utf16_lossy(&buf[..n]))
                })
                .collect()
        }
    }

    pub fn copied() -> Copied {
        if unsafe { OpenClipboard(None) }.is_err() {
            return Copied::default();
        }
        let _open = Open;
        let files = dropped();
        if !files.is_empty() || unsafe { IsClipboardFormatAvailable(u32::from(CF_UNICODETEXT.0)) }.is_ok() {
            return Copied { files, ..Default::default() };
        }
        let png = bytes(unsafe { RegisterClipboardFormatW(w!("PNG")) });
        let image = bytes(u32::from(CF_DIB.0))
            .and_then(|b| image::codecs::bmp::BmpDecoder::new_without_file_header(std::io::Cursor::new(b)).ok())
            .and_then(|d| image::DynamicImage::from_decoder(d).ok());
        Copied { png, image, ..Default::default() }
    }
}

#[cfg(not(windows))]
mod system {
    use super::Copied;

    pub fn copied() -> Copied {
        let Ok(mut c) = arboard::Clipboard::new() else { return Copied::default() };
        let files = c.get().file_list().unwrap_or_default();
        if !files.is_empty() || c.get_text().is_ok_and(|t| !t.is_empty()) {
            return Copied { files, ..Default::default() };
        }
        let image = c.get_image().ok().and_then(|i| image::RgbaImage::from_raw(i.width as u32, i.height as u32, i.bytes.into_owned()));
        Copied { image: image.map(Into::into), ..Default::default() }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    #[ignore = "lee el portapapeles: LK_COPIADO dice qué tiene (imagen, archivos o texto)"]
    fn copiado() {
        let dirs = Dirs { cache: std::env::temp_dir().join(format!("lkdm-{}", uuid())), ..Default::default() };
        let got = clipboard_media(&dirs);
        let size = got.first().and_then(|p| image::image_dimensions(p).ok());
        let _ = std::fs::remove_dir_all(&dirs.cache);
        match std::env::var("LK_COPIADO").unwrap().as_str() {
            "imagen" => assert_eq!(size, Some((37, 21))),
            "archivos" => assert_eq!(got.len(), 2),
            _ => assert!(got.is_empty()),
        }
    }

    #[test]
    fn adjuntos() {
        let dir = std::env::temp_dir().join(format!("lkdm-{}", uuid()));
        std::fs::create_dir_all(dir.join("carpeta.png")).unwrap();
        let files: Vec<PathBuf> = ["a.JPG", "b.mp4", "c.txt", "carpeta.png", "no-existe.png"].iter().map(|n| dir.join(n)).collect();
        files[..3].iter().for_each(|f| std::fs::write(f, "x").unwrap());
        let got: Vec<(Kind, String)> = attachable(&files).into_iter().map(|a| (a.kind, a.name)).collect();
        let _ = std::fs::remove_dir_all(dir);
        assert_eq!(got, [(Kind::Image, "a.JPG".to_owned()), (Kind::Clip, "b.mp4".to_owned())]);
    }
}
