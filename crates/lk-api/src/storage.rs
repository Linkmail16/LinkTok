use crate::compat::{item_from_map, item_to_map};
use crate::json;
use lk_model::Item;
use parking_lot::Mutex;
use rusqlite::{Connection, params};
use std::path::Path;
use std::sync::Arc;

#[derive(Clone)]
pub struct Storage(Arc<Mutex<Inner>>);

struct Inner {
    db: Connection,
    owner: String,
}

impl Storage {
    pub fn open(path: &Path) -> rusqlite::Result<Self> {
        let db = Connection::open(path)?;
        db.pragma_update(None, "secure_delete", true)?;
        db.execute_batch(
            "CREATE TABLE IF NOT EXISTS saved (
                owner       TEXT NOT NULL,
                id          TEXT NOT NULL,
                data_json   TEXT NOT NULL,
                saved_at    INTEGER NOT NULL DEFAULT (strftime('%s','now')),
                PRIMARY KEY (owner, id)
            );
            CREATE TABLE IF NOT EXISTS disliked (
                owner       TEXT NOT NULL,
                id          TEXT NOT NULL,
                disliked_at INTEGER NOT NULL DEFAULT (strftime('%s','now')),
                PRIMARY KEY (owner, id)
            );",
        )?;
        for (old, new, columns) in
            [("saved_videos", "saved", "id, data_json, saved_at"), ("disliked_videos", "disliked", "id, disliked_at")]
        {
            if db.query_row("SELECT COUNT(*) FROM sqlite_master WHERE name = ?", [old], |r| r.get::<_, i64>(0))? > 0 {
                db.execute_batch(&format!(
                    "BEGIN; INSERT OR IGNORE INTO {new} (owner, {columns}) SELECT '', {columns} FROM {old}; DROP TABLE {old}; COMMIT;"
                ))?;
            }
        }
        Ok(Self(Arc::new(Mutex::new(Inner { db, owner: String::new() }))))
    }

    pub fn set_owner(&self, uid: &str) {
        let mut s = self.0.lock();
        if s.owner == uid {
            return;
        }
        s.owner = uid.to_owned();
        if !uid.is_empty() {
            for t in ["saved", "disliked"] {
                if let Err(e) = s.db.execute(&format!("UPDATE OR REPLACE {t} SET owner = ? WHERE owner = ''"), [uid]) {
                    log::warn!("videos.db: {e}");
                }
            }
        }
    }

    fn run(&self, sql: &str, id: &str, data: Option<&str>) {
        let s = self.0.lock();
        if s.owner.is_empty() || id.is_empty() {
            return;
        }
        let done = match data {
            Some(d) => s.db.execute(sql, params![s.owner, id, d]),
            None => s.db.execute(sql, params![s.owner, id]),
        };
        if let Err(e) = done {
            log::warn!("videos.db: {e}");
        }
    }

    pub fn clear(&self) -> bool {
        self.wipe("1 = 1", "")
    }

    pub fn clear_of(&self, uid: &str) -> bool {
        self.wipe("owner = ?1", uid)
    }

    fn wipe(&self, which: &str, uid: &str) -> bool {
        let s = self.0.lock();
        let values = || if which.contains("?1") { vec![uid] } else { vec![] };
        let clean = ["saved", "disliked"].iter().all(|t| {
            let done = s.db.execute(&format!("DELETE FROM {t} WHERE {which}"), rusqlite::params_from_iter(values()));
            let sql = format!("SELECT COUNT(*) FROM {t} WHERE {which}");
            done.is_ok() && s.db.query_row(&sql, rusqlite::params_from_iter(values()), |r| r.get::<_, i64>(0)) == Ok(0)
        });
        clean && s.db.execute_batch("VACUUM;").is_ok()
    }

    fn exists(&self, sql: &str, id: &str) -> bool {
        let s = self.0.lock();
        s.db.prepare_cached(sql).and_then(|mut q| q.exists([s.owner.as_str(), id])).unwrap_or(false)
    }

    pub fn save_video(&self, item: &Item) {
        self.run(
            "INSERT OR REPLACE INTO saved (owner, id, data_json) VALUES (?, ?, ?)",
            &item.id,
            Some(&json::compact(&item_to_map(item))),
        );
    }

    pub fn unsave_video(&self, video_id: &str) {
        self.run("DELETE FROM saved WHERE owner = ? AND id = ?", video_id, None);
    }

    pub fn update_saved(&self, video_id: &str, item: &Item) {
        self.run("UPDATE saved SET data_json = ?3 WHERE owner = ?1 AND id = ?2", video_id, Some(&json::compact(&item_to_map(item))));
    }

    pub fn is_saved(&self, video_id: &str) -> bool {
        self.exists("SELECT 1 FROM saved WHERE owner = ? AND id = ?", video_id)
    }

    pub fn saved_videos(&self) -> Vec<Item> {
        let s = self.0.lock();
        let rows =
            s.db.prepare("SELECT data_json FROM saved WHERE owner = ? ORDER BY saved_at DESC")
                .and_then(|mut q| q.query_map([&s.owner], |r| r.get::<_, String>(0))?.collect::<rusqlite::Result<Vec<_>>>());
        rows.unwrap_or_default().iter().map(|text| item_from_map(&json::object(text.as_bytes()))).collect()
    }

    pub fn dislike_video(&self, video_id: &str) {
        self.run("INSERT OR IGNORE INTO disliked (owner, id) VALUES (?, ?)", video_id, None);
    }

    pub fn is_disliked(&self, video_id: &str) -> bool {
        self.exists("SELECT 1 FROM disliked WHERE owner = ? AND id = ?", video_id)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn guardados() {
        let s = Storage::open(Path::new(":memory:")).unwrap();
        s.dislike_video("8");
        s.set_owner("1001");
        assert!(!s.is_disliked("8"), "sin cuenta no se guarda nada");
        let mut item = Item { id: "1".into(), desc: "ñ".into(), ..Default::default() };
        s.save_video(&item);
        s.save_video(&Item::default());
        assert!(s.is_saved("1") && !s.is_saved("2") && !s.is_saved(""));
        item.desc = "otro".into();
        s.update_saved("1", &item);
        assert_eq!(s.saved_videos(), [item]);
        s.unsave_video("1");
        s.dislike_video("9");
        s.dislike_video("9");
        assert!(s.saved_videos().is_empty() && s.is_disliked("9") && !s.is_disliked("1"));
        assert!(s.clear() && !s.is_disliked("9"));
    }

    #[test]
    fn cada_cuenta_lo_suyo() {
        let file = std::env::temp_dir().join(format!("lk-api-videos-{}.db", std::process::id()));
        let _ = std::fs::remove_file(&file);
        let old = Connection::open(&file).unwrap();
        old.execute_batch(
            "CREATE TABLE saved_videos (id TEXT PRIMARY KEY, data_json TEXT NOT NULL, saved_at INTEGER NOT NULL DEFAULT 1);
             CREATE TABLE disliked_videos (id TEXT PRIMARY KEY, disliked_at INTEGER NOT NULL DEFAULT 1);
             INSERT INTO disliked_videos (id) VALUES ('5');",
        )
        .unwrap();
        drop(old);
        let s = Storage::open(&file).unwrap();
        s.set_owner("1");
        assert!(s.is_disliked("5"));
        s.set_owner("2");
        assert!(!s.is_disliked("5"));
        s.dislike_video("6");
        s.dislike_video("5");
        assert!(s.clear_of("2") && !s.is_disliked("6"));
        s.set_owner("1");
        assert!(s.is_disliked("5") && !s.is_disliked("6"));
        drop(s);
        let s = Storage::open(&file).unwrap();
        s.set_owner("2");
        assert!(!s.is_disliked("5"));
        drop(s);
        std::fs::remove_file(&file).unwrap();
    }
}
