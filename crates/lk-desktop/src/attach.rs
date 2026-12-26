use std::path::PathBuf;

const PHOTOS: [&str; 7] = ["jpg", "jpeg", "png", "webp", "bmp", "gif", "jfif"];
const VIDEOS: [&str; 5] = ["mp4", "mov", "m4v", "webm", "mkv"];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MediaKind {
    Image,
    Clip,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Attachment {
    pub path: PathBuf,
    pub kind: MediaKind,
    pub name: String,
}

pub fn attachable(files: &[PathBuf]) -> Vec<Attachment> {
    let one = |path: &PathBuf| {
        let ext = path.extension()?.to_str()?.to_ascii_lowercase();
        let kind = if PHOTOS.contains(&ext.as_str()) {
            MediaKind::Image
        } else if VIDEOS.contains(&ext.as_str()) {
            MediaKind::Clip
        } else {
            return None;
        };
        path.is_file().then(|| Attachment {
            path: path.clone(),
            kind,
            name: path.file_name().unwrap_or_default().to_string_lossy().into_owned(),
        })
    };
    files.iter().filter_map(one).collect()
}
