use lk_data::Settings;
use std::path::{Path, PathBuf};

const PENDING: &str = "app/logoutPending";

#[derive(Clone, Copy, PartialEq)]
pub(crate) enum Pending {
    Nothing = 0,
    All = 1,
    AllButSession = 2,
}

pub(crate) fn mark(prefs: &crate::Prefs, what: Pending) {
    prefs.set(PENDING, what as i32);
}

pub(crate) fn relogged(prefs: &crate::Prefs) {
    if prefs.int(PENDING, 0) != 0 {
        mark(prefs, Pending::AllButSession);
    }
}

fn account_files(data: &Path, cache: &Path) -> Vec<PathBuf> {
    let in_data =
        [lk_data::SESSION_FILE, "mensajes.db", "mensajes.db-wal", "mensajes.db-shm", "videos.db", "videos.db-journal", "backgrounds"];
    in_data.iter().map(|f| data.join(f)).chain([cache.to_owned()]).collect()
}

fn erase(path: &Path) -> bool {
    let _ = if path.is_dir() { std::fs::remove_dir_all(path) } else { std::fs::remove_file(path) };
    !path.exists()
}

pub fn finish(data: &Path, cache: &Path, settings: &Settings) -> bool {
    let _ = std::fs::remove_dir_all(cache.join(crate::captcha::PROFILES));
    let pending = settings.get(PENDING).and_then(|v| v.as_i64()).unwrap_or(0);
    if pending == 0 {
        return true;
    }
    let session = data.join(lk_data::SESSION_FILE);
    let keep = pending == Pending::AllButSession as i64;
    if !keep {
        let _ = lk_data::vault::remove(&session);
    }
    let left: Vec<_> = account_files(data, cache).into_iter().filter(|p| !(keep && *p == session) && !erase(p)).collect();
    if left.is_empty() {
        settings.set(PENDING, 0);
    } else {
        log::warn!("no se pudieron borrar {} archivos de la cuenta anterior", left.len());
    }
    left.is_empty()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn termina_lo_que_quedo_a_medias() {
        let root = std::env::temp_dir().join(format!("lk-api-salir-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let (data, cache) = (root.join("datos"), root.join("cache"));
        std::fs::create_dir_all(cache.join("dmmedia")).unwrap();
        for dir in ["backgrounds", "stickers"] {
            std::fs::create_dir_all(data.join(dir)).unwrap();
        }
        let ours = ["cuenta.sesion", "mensajes.db", "mensajes.db-wal", "videos.db", "backgrounds/a.img"].map(|f| data.join(f));
        let keep = ["stickers/a.webp", "ajustes.json"].map(|f| data.join(f));
        let write = || ours.iter().chain(&keep).chain([&cache.join("dmmedia/x.img")]).for_each(|f| std::fs::write(f, "x").unwrap());
        write();
        let settings = Settings::memory(Default::default());
        let profile = cache.join(crate::captcha::PROFILES);
        std::fs::create_dir_all(profile.join("1-1")).unwrap();
        assert!(finish(&data, &cache, &settings) && ours.iter().all(|f| f.exists()), "sin la marca no se borra nada más");
        assert!(!profile.exists());
        settings.set(PENDING, 1);
        assert!(finish(&data, &cache, &settings));
        assert!(!ours.iter().any(|f| f.exists()) && !cache.exists() && keep.iter().all(|f| f.exists()));
        for dir in [&cache.join("dmmedia"), &data.join("backgrounds")] {
            std::fs::create_dir_all(dir).unwrap();
        }
        write();
        settings.set(PENDING, 2);
        assert!(finish(&data, &cache, &settings) && ours[0].exists() && !ours[1..].iter().any(|f| f.exists()));
        assert_eq!(settings.get(PENDING), Some(0.into()));
        std::fs::remove_dir_all(&root).unwrap();
    }
}
