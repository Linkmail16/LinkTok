use lk_data::Settings;
use rusqlite::Connection;
use std::path::{Path, PathBuf};

const PENDING: &str = "app/logoutPending";
const OF: &str = "app/logoutUid";

#[derive(Clone, Copy, PartialEq)]
pub(crate) enum Pending {
    Nothing = 0,
    All = 1,
    AllButSession = 2,
    One = 3,
    OneButSession = 4,
}

pub(crate) fn mark(prefs: &crate::Prefs, what: Pending) {
    prefs.set(PENDING, what as i32);
}

pub(crate) fn mark_one(prefs: &crate::Prefs, uid: &str) {
    prefs.set(OF, uid.to_owned());
    mark(prefs, Pending::One);
}

pub(crate) fn relogged(prefs: &crate::Prefs) {
    match prefs.int(PENDING, 0) {
        0 => {}
        1 | 2 => mark(prefs, Pending::AllButSession),
        _ => mark(prefs, Pending::OneButSession),
    }
}

fn account_files(data: &Path, cache: &Path) -> Vec<PathBuf> {
    let in_data =
        [lk_data::SESSION_FILE, "mensajes.db", "mensajes.db-wal", "mensajes.db-shm", "videos.db", "videos.db-journal", "backgrounds"];
    in_data.iter().map(|f| data.join(f)).chain([cache.to_owned()]).collect()
}

const SHARED: [(&str, &[&str]); 2] = [("mensajes.db", &["messages", "reactions", "chats"]), ("videos.db", &["saved", "disliked"])];

fn erase_rows(data: &Path, uid: &str) -> bool {
    SHARED.iter().all(|(file, tables)| {
        let path = data.join(file);
        if !path.exists() {
            return true;
        }
        let Ok(db) = Connection::open(&path) else { return false };
        let _ = db.pragma_update(None, "secure_delete", true);
        tables.iter().all(|t| {
            let there = db.query_row("SELECT COUNT(*) FROM sqlite_master WHERE name = ?", [t], |r| r.get::<_, i64>(0));
            there == Ok(0) || db.execute(&format!("DELETE FROM {t} WHERE owner = ?"), [uid]).is_ok()
        })
    })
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
    let keep = pending == Pending::AllButSession as i64 || pending == Pending::OneButSession as i64;
    let one = pending >= Pending::One as i64;
    if !keep {
        let _ = lk_data::vault::remove(&session);
    }
    let of = settings.get(OF).and_then(|v| v.as_str().map(str::to_owned)).unwrap_or_default();
    let rows = !one || erase_rows(data, &of);
    let shared = |p: &Path| one && p.file_name().is_some_and(|n| SHARED.iter().any(|(f, _)| n.to_string_lossy().starts_with(f)));
    let left: Vec<_> = account_files(data, cache).into_iter().filter(|p| !(keep && *p == session) && !shared(p) && !erase(p)).collect();
    if left.is_empty() && rows {
        settings.set(PENDING, 0);
    } else {
        log::warn!("no se pudieron borrar {} archivos de la cuenta anterior", left.len());
    }
    left.is_empty() && rows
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

    #[test]
    fn con_otras_cuentas_solo_lo_suyo() {
        let root = std::env::temp_dir().join(format!("lk-api-salir-una-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let (data, cache) = (root.join("datos"), root.join("cache"));
        std::fs::create_dir_all(cache.join("dmmedia")).unwrap();
        std::fs::create_dir_all(data.join("cuentas")).unwrap();
        let other = data.join("cuentas/2.sesion");
        for f in [&data.join("cuenta.sesion"), &other, &cache.join("dmmedia/x.img")] {
            std::fs::write(f, "x").unwrap();
        }
        let db = Connection::open(data.join("mensajes.db")).unwrap();
        db.execute_batch("CREATE TABLE messages (owner TEXT, id TEXT); INSERT INTO messages VALUES ('1', 'a'), ('2', 'b'), ('1', 'c');")
            .unwrap();
        drop(db);
        let prefs = crate::Prefs::memory();
        mark_one(&prefs, "1");
        let settings = Settings::memory(serde_json::Map::from_iter([(PENDING.into(), 3.into()), (OF.into(), "1".into())]));
        assert_eq!((prefs.int(PENDING, 0), prefs.text(OF, "")), (3, "1".into()));
        assert!(finish(&data, &cache, &settings));
        assert!(!data.join("cuenta.sesion").exists() && other.exists() && !cache.exists());
        let db = Connection::open(data.join("mensajes.db")).unwrap();
        let left: Vec<String> =
            db.prepare("SELECT owner FROM messages").unwrap().query_map([], |r| r.get(0)).unwrap().map(Result::unwrap).collect();
        assert_eq!(left, ["2"]);
        drop(db);
        std::fs::write(data.join("cuenta.sesion"), "x").unwrap();
        settings.set(PENDING, 4);
        assert!(finish(&data, &cache, &settings) && data.join("cuenta.sesion").exists());
        std::fs::remove_dir_all(&root).unwrap();
    }
}
