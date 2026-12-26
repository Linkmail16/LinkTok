use lk_lang::tr;
use lk_model::Music;
use std::collections::HashSet;
use std::path::Path;

pub(crate) fn link(id: &str) -> String {
    format!("https://www.tiktok.com/music/sound-{id}")
}

pub(crate) fn file_name(m: &Music) -> String {
    let cut = |s: &str, n: usize| {
        let end = s.char_indices().take(n).map(|(i, c)| i + c.len_utf8()).take_while(|end| *end <= 2 * n).last();
        s[..end.unwrap_or(0)].to_owned()
    };
    let title = if m.title.is_empty() { tr!("Sonido") } else { &m.title };
    let name = [cut(title, 50), cut(&m.author, 40)].into_iter().filter(|s| !s.is_empty()).collect::<Vec<_>>().join(" - ");
    format!("{name}_{}", m.id)
}

pub(crate) fn downloaded(dir: &Path) -> HashSet<String> {
    let names = std::fs::read_dir(dir).into_iter().flatten().flatten().filter_map(|f| f.file_name().into_string().ok());
    names.filter_map(|n| id_in(&n).map(Into::into)).collect()
}

fn id_in(name: &str) -> Option<&str> {
    let (stem, extension) = name.rsplit_once('.')?;
    let id = stem.rsplit_once('_')?.1.split(' ').next()?;
    let sound = matches!(extension, "mp3" | "m4a" | "aac");
    (sound && id.len() > 5 && id.bytes().all(|b| b.is_ascii_digit())).then_some(id)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn el_nombre_lleva_y_trae_el_id() {
        let m = Music { id: "7123456789".into(), title: "Mi_canción".into(), author: "Ana".into(), ..Default::default() };
        assert_eq!(id_in(&(file_name(&m) + ".mp3")), Some("7123456789"));
        assert_eq!(id_in("Mi_canción - Ana_7123456789 (1).m4a"), Some("7123456789"));
        let long = Music { title: "あ".repeat(90), author: "😀".repeat(90), ..m };
        let name = file_name(&long);
        assert!(name.len() < 240 && id_in(&(name + ".mp3")) == Some("7123456789"));
        assert!(["video_7123456789.mp4", "notas.mp3", "a_b.mp3", "sin punto_7123456789"].iter().all(|n| id_in(n).is_none()));
    }
}
