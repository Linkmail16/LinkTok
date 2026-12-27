use rusqlite::{Connection, ErrorCode, OptionalExtension, Params, Row as SqlRow, params};
use std::cell::Cell;
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::time::Duration;

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Row {
    pub id: String,
    pub idx: i64,
    pub blob: Vec<u8>,
    pub reactions: Vec<u8>,
    pub recalled: bool,
    pub recalled_by: String,
}

impl Row {
    pub fn new(id: &str, idx: i64, blob: &[u8]) -> Self {
        Self { id: id.to_owned(), idx, blob: blob.to_vec(), ..Default::default() }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Chat {
    pub known: bool,
    pub top: i64,
    pub floor: i64,
    pub more: bool,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Item {
    pub available: bool,
    pub checked: i64,
}

#[derive(Default)]
pub struct MessageStore {
    db: Option<Connection>,
    path: PathBuf,
    owner: String,
    broken: Cell<bool>,
}

fn damaged(e: &rusqlite::Error) -> bool {
    matches!(e.sqlite_error_code(), Some(ErrorCode::DatabaseCorrupt | ErrorCode::NotADatabase))
}

fn raw(r: &SqlRow, i: usize) -> rusqlite::Result<Vec<u8>> {
    Ok(match r.get_ref(i)? {
        rusqlite::types::ValueRef::Blob(b) | rusqlite::types::ValueRef::Text(b) => b.to_vec(),
        _ => Vec::new(),
    })
}

impl MessageStore {
    pub fn open(&mut self, path: &Path) -> bool {
        self.path = path.to_owned();
        self.db = None;
        self.broken.set(false);
        let mut db = Self::connect(path);
        if db.as_ref().is_err_and(damaged) {
            log::warn!("mensajes.db está dañado: se empieza otro");
            self.erase();
            db = Self::connect(path);
        }
        self.db = db.inspect_err(|e| log::warn!("mensajes.db: {e}")).ok();
        self.db.is_some()
    }

    fn connect(path: &Path) -> rusqlite::Result<Connection> {
        let db = Connection::open(path)?;
        db.busy_timeout(Duration::from_secs(2))?;
        db.execute_batch(
            "PRAGMA journal_mode=WAL; PRAGMA synchronous=NORMAL; PRAGMA secure_delete=ON;
             CREATE TABLE IF NOT EXISTS chats (owner TEXT, conv TEXT, top INTEGER, floor INTEGER, more INTEGER, PRIMARY KEY (owner, conv)) WITHOUT ROWID;
             CREATE TABLE IF NOT EXISTS messages (owner TEXT, conv TEXT, id TEXT, idx INTEGER, blob BLOB, recalled INTEGER DEFAULT 0, recalled_by TEXT, PRIMARY KEY (owner, conv, id));
             CREATE INDEX IF NOT EXISTS by_idx ON messages (owner, conv, idx);
             CREATE TABLE IF NOT EXISTS reactions (owner TEXT, conv TEXT, id TEXT, at INTEGER, json BLOB, PRIMARY KEY (owner, conv, id)) WITHOUT ROWID;
             CREATE TABLE IF NOT EXISTS items (id TEXT PRIMARY KEY, available INTEGER, checked INTEGER) WITHOUT ROWID;",
        )?;
        db.set_prepared_statement_cache_capacity(32);
        Ok(db)
    }

    fn files(&self) -> [PathBuf; 3] {
        ["", "-wal", "-shm"].map(|end| {
            let mut f = self.path.clone().into_os_string();
            f.push(end);
            f.into()
        })
    }

    fn erase(&mut self) {
        self.db = None;
        for f in self.files() {
            let _ = std::fs::remove_file(f);
        }
    }

    pub fn mend(&mut self) -> bool {
        if !self.broken.take() {
            return false;
        }
        log::warn!("mensajes.db está dañado: se empieza otro");
        self.erase();
        let path = self.path.clone();
        path.exists() || self.open(&path)
    }

    pub fn ready(&self) -> bool {
        self.db.is_some()
    }

    pub fn set_owner(&mut self, uid: &str) {
        self.owner = uid.to_owned();
    }

    pub fn usable(&self) -> bool {
        self.db.is_some() && !self.owner.is_empty()
    }

    fn mine(&self) -> Option<&Connection> {
        self.db.as_ref().filter(|_| !self.owner.is_empty())
    }

    fn failed(&self, e: &rusqlite::Error) {
        log::warn!("mensajes.db: {e}");
        if damaged(e) {
            self.broken.set(true);
        }
    }

    fn run(&self, db: &Connection, sql: &str, p: impl Params) -> Option<usize> {
        db.prepare_cached(sql).and_then(|mut q| q.execute(p)).inspect_err(|e| self.failed(e)).ok()
    }

    fn rows<T>(&self, db: &Connection, sql: &str, p: impl Params, f: impl FnMut(&SqlRow) -> rusqlite::Result<T>) -> Vec<T> {
        db.prepare_cached(sql).and_then(|mut q| q.query_map(p, f)?.collect()).inspect_err(|e| self.failed(e)).unwrap_or_default()
    }

    fn one<T>(&self, db: &Connection, sql: &str, p: impl Params, f: impl FnOnce(&SqlRow) -> rusqlite::Result<T>) -> Option<T> {
        db.prepare_cached(sql).and_then(|mut q| q.query_row(p, f).optional()).inspect_err(|e| self.failed(e)).ok().flatten()
    }

    pub fn chat(&self, conv: &str) -> Chat {
        self.mine()
            .and_then(|db| {
                self.one(db, "SELECT top, floor, more FROM chats WHERE owner = ? AND conv = ?", [&self.owner, conv], |r| {
                    Ok(Chat { known: true, top: r.get(0)?, floor: r.get(1)?, more: r.get::<_, i64>(2)? != 0 })
                })
            })
            .unwrap_or_default()
    }

    pub fn set_chat(&self, conv: &str, c: &Chat) {
        if let Some(db) = self.mine() {
            self.run(
                db,
                "INSERT OR REPLACE INTO chats (owner, conv, top, floor, more) VALUES (?, ?, ?, ?, ?)",
                params![self.owner, conv, c.top, c.floor, i64::from(c.more)],
            );
        }
    }

    pub fn page(&self, conv: &str, before: i64, limit: usize) -> Vec<Row> {
        let Some(db) = self.mine() else { return Vec::new() };
        self.rows(
            db,
            "SELECT m.id, m.idx, m.blob, m.recalled, m.recalled_by, r.json FROM messages m \
             LEFT JOIN reactions r ON r.owner = m.owner AND r.conv = m.conv AND r.id = m.id \
             WHERE m.owner = ? AND m.conv = ? AND m.idx < ? ORDER BY m.idx DESC LIMIT ?",
            params![self.owner, conv, if before > 0 { before } else { i64::MAX }, limit as i64],
            |r| {
                Ok(Row {
                    id: r.get(0)?,
                    idx: r.get(1)?,
                    blob: raw(r, 2)?,
                    recalled: r.get::<_, Option<i64>>(3)?.unwrap_or(0) != 0,
                    recalled_by: r.get::<_, Option<String>>(4)?.unwrap_or_default(),
                    reactions: raw(r, 5)?,
                })
            },
        )
    }

    pub fn has(&self, conv: &str, id: &str) -> bool {
        self.mine().is_some_and(|db| {
            self.one(db, "SELECT 1 FROM messages WHERE owner = ? AND conv = ? AND id = ?", [&self.owner, conv, id], |_| Ok(())).is_some()
        })
    }

    pub fn intact(&self, conv: &str, id: &str) -> bool {
        let sql = "SELECT 1 FROM messages WHERE owner = ? AND conv = ? AND id = ? AND recalled = 0";
        self.mine().is_some_and(|db| self.one(db, sql, [&self.owner, conv, id], |_| Ok(())).is_some())
    }

    pub fn put(&self, conv: &str, rows: &[Row]) -> bool {
        let Some(db) = self.mine() else { return false };
        if rows.is_empty() {
            return true;
        }
        let Ok(tx) = db.unchecked_transaction().inspect_err(|e| self.failed(e)) else { return false };
        for r in rows {
            let done = self.run(
                &tx,
                "INSERT INTO messages (owner, conv, id, idx, blob, recalled, recalled_by) VALUES (?, ?, ?, ?, ?, ?, ?) \
                 ON CONFLICT (owner, conv, id) DO UPDATE SET idx = excluded.idx, blob = excluded.blob, \
                 recalled = excluded.recalled, recalled_by = excluded.recalled_by WHERE recalled = 0",
                params![self.owner, conv, r.id, r.idx, r.blob, i64::from(r.recalled), r.recalled_by],
            );
            if done.is_none() {
                return false;
            }
        }
        tx.commit().inspect_err(|e| self.failed(e)).is_ok()
    }

    pub fn set_reactions(&self, conv: &str, id: &str, at: i64, json: &[u8]) -> bool {
        self.mine().is_some_and(|db| {
            self.run(
                db,
                "INSERT INTO reactions (owner, conv, id, at, json) VALUES (?, ?, ?, ?, ?) \
                 ON CONFLICT (owner, conv, id) DO UPDATE SET at = excluded.at, json = excluded.json WHERE excluded.at > at",
                params![self.owner, conv, id, at, json],
            )
            .is_some_and(|n| n > 0)
        })
    }

    pub fn blob(&self, conv: &str, id: &str) -> Vec<u8> {
        self.mine()
            .and_then(|db| {
                self.one(db, "SELECT blob FROM messages WHERE owner = ? AND conv = ? AND id = ?", [&self.owner, conv, id], |r| raw(r, 0))
            })
            .unwrap_or_default()
    }

    pub fn set_recalled(&self, conv: &str, id: &str, by: &str, left: &[u8]) {
        if let Some(db) = self.mine() {
            self.run(
                db,
                "UPDATE messages SET recalled = 1, recalled_by = ?, blob = ? WHERE owner = ? AND conv = ? AND id = ?",
                params![by, left, self.owner, conv, id],
            );
        }
    }

    pub fn ids(&self, conv: &str, after: i64, up_to: i64) -> Vec<String> {
        let Some(db) = self.mine() else { return Vec::new() };
        self.rows(
            db,
            "SELECT id FROM messages WHERE owner = ? AND conv = ? AND idx > ? AND idx <= ?",
            params![self.owner, conv, after, up_to],
            |r| r.get(0),
        )
    }

    pub fn remove(&self, conv: &str, ids: &[String]) {
        let Some(db) = self.mine() else { return };
        for id in ids {
            self.run(db, "DELETE FROM messages WHERE owner = ? AND conv = ? AND id = ?", [&self.owner, conv, id]);
            self.run(db, "DELETE FROM reactions WHERE owner = ? AND conv = ? AND id = ?", [&self.owner, conv, id]);
        }
    }

    pub fn drop_below(&self, conv: &str, idx: i64) {
        if let Some(db) = self.mine() {
            self.run(db, "DELETE FROM messages WHERE owner = ? AND conv = ? AND idx < ?", params![self.owner, conv, idx]);
        }
    }

    pub fn remove_chat(&self, conv: &str) {
        let Some(db) = self.mine() else { return };
        for t in ["messages", "reactions", "chats"] {
            self.run(db, &format!("DELETE FROM {t} WHERE owner = ? AND conv = ?"), [&self.owner, conv]);
        }
    }

    pub fn clear(&mut self) {
        let done = self.db.as_ref().is_some_and(|db| {
            db.execute_batch(
                "DELETE FROM messages; DELETE FROM reactions; DELETE FROM chats; DELETE FROM items; VACUUM; PRAGMA wal_checkpoint(TRUNCATE);",
            )
            .inspect_err(|e| self.failed(e))
            .is_ok()
        });
        if !done && !self.path.as_os_str().is_empty() {
            self.erase();
            let path = self.path.clone();
            self.open(&path);
        }
    }

    pub fn clear_of(&mut self, uid: &str) {
        let Some(db) = &self.db else { return };
        for t in ["messages", "reactions", "chats"] {
            self.run(db, &format!("DELETE FROM {t} WHERE owner = ?"), [uid]);
        }
        let _ = db.execute_batch("VACUUM; PRAGMA wal_checkpoint(TRUNCATE);").inspect_err(|e| self.failed(e));
    }

    pub fn has_of(&self, uid: &str) -> bool {
        let Some(db) = &self.db else { return false };
        let sql = "SELECT (SELECT COUNT(*) FROM messages WHERE owner = ?1) + (SELECT COUNT(*) FROM reactions WHERE owner = ?1)
            + (SELECT COUNT(*) FROM chats WHERE owner = ?1)";
        db.query_row(sql, [uid], |r| r.get::<_, i64>(0)) != Ok(0)
    }

    pub fn is_empty(&self) -> bool {
        let Some(db) = &self.db else { return !self.path.exists() };
        let sql = "SELECT (SELECT COUNT(*) FROM messages) + (SELECT COUNT(*) FROM reactions) + (SELECT COUNT(*) FROM chats)";
        db.query_row(sql, [], |r| r.get::<_, i64>(0)) == Ok(0)
    }

    pub fn bytes(&self) -> u64 {
        let size = |p: &Path| std::fs::metadata(p).map_or(0, |m| m.len());
        let [db, wal, _] = self.files();
        size(&db) + size(&wal)
    }

    pub fn items<'a>(&self, ids: impl IntoIterator<Item = &'a str>) -> HashMap<String, Item> {
        let Some(db) = &self.db else { return HashMap::new() };
        ids.into_iter()
            .filter_map(|id| {
                let it = self.one(db, "SELECT available, checked FROM items WHERE id = ?", [id], |r| {
                    Ok(Item { available: r.get::<_, i64>(0)? != 0, checked: r.get(1)? })
                })?;
                Some((id.to_owned(), it))
            })
            .collect()
    }

    pub fn set_items(&self, states: &HashMap<String, bool>, now: i64) {
        let Some(db) = &self.db else { return };
        let Ok(tx) = db.unchecked_transaction() else { return };
        for (id, up) in states {
            self.run(&tx, "INSERT OR REPLACE INTO items (id, available, checked) VALUES (?, ?, ?)", params![id, i64::from(*up), now]);
        }
        if let Err(e) = tx.commit() {
            log::warn!("mensajes.db: {e}");
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp() -> MessageStore {
        let mut s = MessageStore::default();
        assert!(s.open(Path::new(":memory:")));
        s.set_owner("1");
        s
    }

    #[test]
    fn quitar_una_cuenta_no_toca_las_otras() {
        let mut s = temp();
        s.put("c", &[Row::new("4", 4, b"uno")]);
        s.set_owner("2");
        assert!(!s.has("c", "4"));
        s.put("c", &[Row::new("5", 5, b"dos")]);
        s.clear_of("1");
        assert!(!s.has_of("1") && s.has_of("2") && s.has("c", "5"));
    }

    #[test]
    fn paginas_y_anulados() {
        let s = temp();
        assert!(!s.chat("c").known);
        s.set_chat("c", &Chat { known: true, top: 5, floor: 1, more: true });
        assert_eq!(s.chat("c"), Chat { known: true, top: 5, floor: 1, more: true });
        let rows: Vec<Row> = (1..=5).map(|i| Row::new(&i.to_string(), i, &[i as u8])).collect();
        s.put("c", &rows);
        let ids = |v: Vec<Row>| v.into_iter().map(|r| r.idx).collect::<Vec<_>>();
        assert_eq!(ids(s.page("c", 0, 3)), [5, 4, 3]);
        assert_eq!(ids(s.page("c", 3, 9)), [2, 1]);
        s.set_recalled("c", "4", "9", b"x");
        s.put("c", &[Row::new("4", 4, b"otra copia")]);
        let r = &s.page("c", 5, 1)[0];
        assert!(r.recalled && r.blob == b"x" && r.recalled_by == "9");
        assert!(s.has("c", "4") && !s.intact("c", "4") && s.intact("c", "3") && !s.intact("c", "99"));
        assert_eq!(s.ids("c", 2, 4), ["3", "4"]);
        s.drop_below("c", 3);
        s.remove("c", &["5".into()]);
        assert_eq!(ids(s.page("c", 0, 9)), [4, 3]);
        s.remove_chat("c");
        assert!(s.page("c", 0, 9).is_empty() && !s.chat("c").known);
    }

    #[test]
    fn reacciones_solo_mas_nuevas() {
        let s = temp();
        s.put("c", &[Row::new("1", 1, b"m")]);
        assert!(s.set_reactions("c", "1", 10, b"[1]"));
        assert!(!s.set_reactions("c", "1", 9, b"[0]"));
        assert!(!s.set_reactions("c", "1", 10, b"[0]"));
        assert!(s.set_reactions("c", "1", 11, b"[2]"));
        assert_eq!(s.page("c", 0, 1)[0].reactions, b"[2]");
    }

    #[test]
    fn cada_cuenta_lo_suyo() {
        let mut s = temp();
        s.put("c", &[Row::new("1", 1, b"m")]);
        s.set_owner("2");
        assert!(!s.has("c", "1"));
        assert!(!s.is_empty());
        s.clear();
        assert!(s.is_empty());
        s.set_owner("1");
        assert!(!s.has("c", "1"));
        s.set_owner("");
        assert!(!s.usable() && !s.set_reactions("c", "1", 1, b"") && s.page("c", 0, 1).is_empty());
    }

    #[test]
    fn publicados() {
        let mut s = temp();
        s.set_items(&HashMap::from([("7".to_owned(), false)]), 100);
        assert_eq!(s.items(["7", "8"]), HashMap::from([("7".to_owned(), Item { available: false, checked: 100 })]));
        s.clear();
        assert!(s.items(["7"]).is_empty());
    }

    fn file() -> PathBuf {
        std::env::temp_dir().join(format!("lkdm-{}.db", crate::util::uuid()))
    }

    fn full(path: &Path) -> MessageStore {
        let mut s = MessageStore::default();
        assert!(s.open(path));
        s.set_owner("1");
        let rows: Vec<Row> = (1..=400).map(|i| Row::new(&i.to_string(), i, &[b'x'; 900])).collect();
        assert!(s.put("c", &rows));
        s.set_chat("c", &Chat { known: true, top: 400, floor: 1, more: false });
        s
    }

    #[test]
    fn un_archivo_que_no_es_una_base() {
        let path = file();
        std::fs::write(&path, "esto no es una base de datos".repeat(500)).unwrap();
        let mut s = MessageStore::default();
        assert!(s.open(&path));
        s.set_owner("1");
        assert!(s.put("c", &[Row::new("1", 1, b"m")]) && s.has("c", "1"));
        s.erase();
    }

    #[test]
    fn danado_por_dentro_se_empieza_otro() {
        let path = file();
        drop(full(&path));
        let mut raw = std::fs::read(&path).unwrap();
        raw[4096..].fill(0xa5);
        std::fs::write(&path, raw).unwrap();
        let mut s = MessageStore::default();
        assert!(s.open(&path));
        s.set_owner("1");
        assert!(s.page("c", 0, 20).is_empty());
        assert!(s.mend() && !s.chat("c").known && s.put("c", &[Row::new("1", 1, b"m")]) && s.has("c", "1"));
        assert!(!s.mend());
        s.erase();
    }

    #[test]
    fn al_cerrar_sesion_tampoco_queda_uno_danado() {
        let path = file();
        drop(full(&path));
        let mut raw = std::fs::read(&path).unwrap();
        raw[4096..].iter_mut().step_by(7).for_each(|b| *b = 0xa5);
        std::fs::write(&path, raw).unwrap();
        let mut s = MessageStore::default();
        s.open(&path);
        s.clear();
        assert!(s.is_empty() && !std::fs::read(&path).unwrap().windows(4).any(|w| w == b"xxxx"));
        s.erase();
    }

    #[test]
    fn con_el_disco_lleno_no_se_guarda_a_medias() {
        let path = file();
        let mut s = full(&path);
        let db = s.db.as_ref().unwrap();
        let pages: i64 = db.query_row("PRAGMA page_count", [], |r| r.get(0)).unwrap();
        db.query_row(&format!("PRAGMA max_page_count={}", pages + 4), [], |_| Ok(())).unwrap();
        let rows: Vec<Row> = (401..=500).map(|i| Row::new(&i.to_string(), i, &[b'y'; 900])).collect();
        assert!(!s.put("c", &rows));
        assert_eq!(s.page("c", 0, 1)[0].idx, 400);
        s.erase();
    }
}
