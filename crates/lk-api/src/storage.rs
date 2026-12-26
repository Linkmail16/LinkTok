use crate::compat::{item_from_map, item_to_map};
use crate::json;
use lk_model::Item;
use parking_lot::Mutex;
use rusqlite::{Connection, params};
use std::path::Path;
use std::sync::Arc;

#[derive(Clone)]
pub struct Storage(Arc<Mutex<Connection>>);

impl Storage {
    pub fn open(path: &Path) -> rusqlite::Result<Self> {
        let db = Connection::open(path)?;
        db.pragma_update(None, "secure_delete", true)?;
        db.execute_batch(
            "CREATE TABLE IF NOT EXISTS saved_videos (
                id          TEXT PRIMARY KEY,
                data_json   TEXT NOT NULL,
                saved_at    INTEGER NOT NULL DEFAULT (strftime('%s','now'))
            );
            CREATE TABLE IF NOT EXISTS disliked_videos (
                id          TEXT PRIMARY KEY,
                disliked_at INTEGER NOT NULL DEFAULT (strftime('%s','now'))
            );",
        )?;
        Ok(Self(Arc::new(Mutex::new(db))))
    }

    fn run(&self, sql: &str, values: impl rusqlite::Params) {
        if let Err(e) = self.0.lock().execute(sql, values) {
            log::warn!("videos.db: {e}");
        }
    }

    pub fn clear(&self) -> bool {
        let db = self.0.lock();
        let done = db.execute_batch("DELETE FROM saved_videos; DELETE FROM disliked_videos; VACUUM;");
        let left =
            db.query_row("SELECT (SELECT COUNT(*) FROM saved_videos) + (SELECT COUNT(*) FROM disliked_videos)", [], |r| r.get::<_, i64>(0));
        done.is_ok() && left == Ok(0)
    }

    fn exists(&self, sql: &str, id: &str) -> bool {
        self.0.lock().prepare_cached(sql).and_then(|mut q| q.exists([id])).unwrap_or(false)
    }

    pub fn save_video(&self, item: &Item) {
        if !item.id.is_empty() {
            self.run(
                "INSERT OR REPLACE INTO saved_videos (id, data_json) VALUES (?, ?)",
                params![item.id, json::compact(&item_to_map(item))],
            );
        }
    }

    pub fn unsave_video(&self, video_id: &str) {
        self.run("DELETE FROM saved_videos WHERE id = ?", [video_id]);
    }

    pub fn update_saved(&self, video_id: &str, item: &Item) {
        self.run("UPDATE saved_videos SET data_json = ? WHERE id = ?", params![json::compact(&item_to_map(item)), video_id]);
    }

    pub fn is_saved(&self, video_id: &str) -> bool {
        self.exists("SELECT 1 FROM saved_videos WHERE id = ?", video_id)
    }

    pub fn saved_videos(&self) -> Vec<Item> {
        let db = self.0.lock();
        let rows = db
            .prepare("SELECT data_json FROM saved_videos ORDER BY saved_at DESC")
            .and_then(|mut q| q.query_map([], |r| r.get::<_, String>(0))?.collect::<rusqlite::Result<Vec<_>>>());
        rows.unwrap_or_default().iter().map(|text| item_from_map(&json::object(text.as_bytes()))).collect()
    }

    pub fn dislike_video(&self, video_id: &str) {
        self.run("INSERT OR IGNORE INTO disliked_videos (id) VALUES (?)", [video_id]);
    }

    pub fn is_disliked(&self, video_id: &str) -> bool {
        self.exists("SELECT 1 FROM disliked_videos WHERE id = ?", video_id)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn guardados() {
        let s = Storage::open(Path::new(":memory:")).unwrap();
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
}
