use lk_data::Settings;
use rusqlite::Connection;
use serde_json::{Map, Value, json};
use std::path::{Path, PathBuf};
use std::time::Duration;

const DONE: &str = "app/imported";

pub struct Source {
    pub data: PathBuf,
    pub settings: Map<String, Value>,
}

impl Source {
    pub fn find() -> Option<Self> {
        let base = |var: &str| std::env::var_os(var).map(PathBuf::from).filter(|p| p.is_absolute());
        if cfg!(windows) {
            let data = base("APPDATA")?.join("LK").join("LKTiktok");
            return data.is_dir().then(|| Self { data, settings: qt::registry(r"Software\LK\LKTiktok") });
        }
        let dir = |var: &str, home: &str| base(var).or_else(|| Some(base("HOME")?.join(home)));
        let data = dir("XDG_DATA_HOME", ".local/share")?.join("LK").join("LKTiktok");
        let conf = dir("XDG_CONFIG_HOME", ".config")?.join("LK").join("LKTiktok.conf");
        data.is_dir().then(|| Self { data, settings: qt::ini(&std::fs::read_to_string(conf).unwrap_or_default()) })
    }

    pub fn session(&self) -> Option<PathBuf> {
        let files = std::fs::read_dir(self.data.join("sessions")).into_iter().flatten().flatten().map(|e| e.path());
        let ours = files.filter(|p| p.extension().is_some_and(|x| x.eq_ignore_ascii_case("json")));
        let mut found: Vec<_> = ours.map(|p| (p.metadata().and_then(|m| m.modified()).ok(), p)).collect();
        found.sort();
        found.into_iter().rev().map(|(_, p)| p).find(|p| lk_net::WebSession::load(p).is_ok_and(|w| !w.cookie("sessionid").is_empty()))
    }
}

#[derive(Debug, Default, PartialEq)]
pub struct Imported {
    pub session: bool,
    pub settings: usize,
    pub stickers: usize,
    pub messages: bool,
    pub videos: bool,
}

pub fn import_once(from: impl FnOnce() -> Option<Source>, to: &Path, settings: &Settings) -> Option<Imported> {
    if settings.get(DONE).is_some() {
        return None;
    }
    let done = from().map(|s| import(&s, to, settings));
    settings.set(DONE, true);
    if let Some(done) = &done {
        log::info!("se copió lo de la versión anterior: {done:?}");
    }
    done
}

fn import(from: &Source, to: &Path, settings: &Settings) -> Imported {
    let mut new = from.settings.clone();
    settings.all().keys().for_each(|k| _ = new.remove(k));
    let count = new.len();
    settings.extend(new);

    let session = to.join(lk_data::SESSION_FILE);
    let copy_session = || {
        let file = from.session().filter(|_| !session.exists())?;
        let web = lk_net::WebSession::load(&file).ok()?;
        lk_data::vault::save(&session, &web.to_json(&file.file_stem()?.to_string_lossy())).ok()
    };
    Imported {
        session: copy_session().is_some(),
        settings: count,
        stickers: copy_files(&from.data.join("stickers"), &to.join("stickers")),
        messages: copy_database(&from.data.join("mensajes.db"), &to.join("mensajes.db")),
        videos: copy_database(&from.data.join("lktiktok.db"), &to.join("videos.db")),
    }
}

fn copy_files(from: &Path, to: &Path) -> usize {
    let files = std::fs::read_dir(from).into_iter().flatten().flatten().map(|e| e.path()).filter(|p| p.is_file());
    let copy = |p: &PathBuf| {
        p.file_name().map(|n| to.join(n)).is_some_and(|t| !t.exists() && std::fs::read(p).is_ok_and(|d| lk_data::write(&t, &d).is_ok()))
    };
    files.filter(copy).count()
}

fn copy_database(from: &Path, to: &Path) -> bool {
    let beside = |p: &Path, tail: &str| {
        let mut p = p.as_os_str().to_owned();
        p.push(tail);
        PathBuf::from(p)
    };
    if !from.is_file() || to.exists() {
        return false;
    }
    let part = beside(to, ".parte");
    let stamp = || ["", "-wal", "-journal"].map(|t| beside(from, t).metadata().ok().map(|m| (m.len(), m.modified().ok())));
    let copy = |tail: &str| match std::fs::read(beside(from, tail)) {
        Ok(data) => lk_data::write(&beside(&part, tail), &data).is_ok(),
        Err(e) => e.kind() == std::io::ErrorKind::NotFound,
    };
    let clean = || ["", "-wal", "-shm", "-journal"].iter().for_each(|t| _ = std::fs::remove_file(beside(&part, t)));
    for _ in 0..3 {
        clean();
        let before = stamp();
        if copy("") && copy("-wal") && copy("-journal") && stamp() == before && settle(&part).unwrap_or(false) {
            let ok = std::fs::rename(&part, to).is_ok();
            clean();
            return ok;
        }
        std::thread::sleep(Duration::from_millis(200));
    }
    clean();
    log::warn!("no se pudo copiar {}", from.file_name().unwrap_or_default().display());
    false
}

fn settle(file: &Path) -> rusqlite::Result<bool> {
    let db = Connection::open(file)?;
    db.query_row("PRAGMA journal_mode = DELETE", [], |r| r.get::<_, String>(0))?;
    Ok(db.query_row("PRAGMA quick_check", [], |r| r.get::<_, String>(0))? == "ok")
}

mod qt {
    use super::{Map, Value, json};

    fn value(s: String) -> Option<Value> {
        match s.as_str() {
            "true" => return Some(true.into()),
            "false" => return Some(false.into()),
            "@Invalid()" => return None,
            _ => {}
        }
        match s.strip_prefix('@') {
            Some(rest) if rest.starts_with('@') => Some(rest.into()),
            Some(rest) => {
                let data = rest.strip_prefix("Variant(")?.strip_suffix(')')?;
                map(&data.chars().map(|c| c as u32 as u8).collect::<Vec<u8>>())
            }
            None => Some(s.into()),
        }
    }

    fn map(mut b: &[u8]) -> Option<Value> {
        fn number(b: &mut &[u8]) -> Option<u32> {
            let (head, rest) = b.split_first_chunk::<4>()?;
            *b = rest;
            Some(u32::from_be_bytes(*head))
        }

        fn text(b: &mut &[u8]) -> Option<String> {
            let len = number(b)?;
            if len == u32::MAX {
                return Some(String::new());
            }
            let (head, rest) = b.split_at_checked(len as usize)?;
            *b = rest;
            let units: Vec<u16> = head.as_chunks().0.iter().map(|c| u16::from_be_bytes(*c)).collect();
            Some(String::from_utf16_lossy(&units))
        }
        if number(&mut b)? != 8 {
            return None;
        }
        let mut out = Map::new();
        for _ in 0..number(&mut b)? {
            let key = text(&mut b)?;
            if number(&mut b)? != 10 {
                return None;
            }
            out.insert(key, text(&mut b)?.into());
        }
        Some(out.into())
    }

    pub fn ini(text: &str) -> Map<String, Value> {
        let mut out = Map::new();
        let mut group = String::new();
        for line in text.lines().map(str::trim) {
            if let Some(name) = line.strip_prefix('[').and_then(|l| l.strip_suffix(']')) {
                group = if name == "General" { String::new() } else { format!("{name}/") };
            } else if let Some((key, raw)) = line.split_once('=').filter(|_| !line.starts_with(';')) {
                let mut parts = ini_parts(raw);
                let v = if parts.len() == 1 { number(parts.remove(0)) } else { Some(json!(parts)) };
                if let Some(v) = v {
                    out.insert(format!("{group}{}", key.replace('\\', "/")), v);
                }
            }
        }
        out
    }

    fn number(s: String) -> Option<Value> {
        s.parse::<i64>().map_or_else(|_| value(s), |n| Some(n.into()))
    }

    fn ini_parts(raw: &str) -> Vec<String> {
        let (mut out, mut quoted) = (vec![String::new()], false);
        let mut chars = raw.chars().peekable();
        while let Some(c) = chars.next() {
            let last = out.last_mut().unwrap();
            match c {
                '"' => quoted = !quoted,
                ',' if !quoted => out.push(String::new()),
                ' ' if !quoted && last.is_empty() => {}
                '\\' => match chars.next() {
                    Some('x') => {
                        let mut n = 0;
                        while let Some(d) = chars.peek().and_then(|c| c.to_digit(16)) {
                            n = n * 16 + d;
                            chars.next();
                        }
                        last.push(char::from_u32(n).unwrap_or('\u{fffd}'));
                    }
                    Some('0') => last.push('\0'),
                    Some('n') => last.push('\n'),
                    Some('r') => last.push('\r'),
                    Some('t') => last.push('\t'),
                    Some('a') => last.push('\x07'),
                    Some('b') => last.push('\x08'),
                    Some('f') => last.push('\x0c'),
                    Some('v') => last.push('\x0b'),
                    Some(c) => last.push(c),
                    None => {}
                },
                c => last.push(c),
            }
        }
        out
    }

    #[cfg(not(windows))]
    pub fn registry(_: &str) -> Map<String, Value> {
        Map::new()
    }

    #[cfg(windows)]
    pub fn registry(root: &str) -> Map<String, Value> {
        let mut out = Map::new();
        win::walk(root, "", &mut out);
        if let Some(Value::String(one)) = out.get("dm/recentStickers").cloned() {
            out.insert("dm/recentStickers".into(), json!([one]));
        }
        out
    }

    #[cfg(windows)]
    mod win {
        use super::{Map, Value, json, value};
        use windows::Win32::Foundation::ERROR_SUCCESS;
        use windows::Win32::System::Registry::*;
        use windows::core::{HSTRING, PWSTR};

        struct Key(HKEY);
        impl Drop for Key {
            fn drop(&mut self) {
                let _ = unsafe { RegCloseKey(self.0) };
            }
        }

        pub fn walk(path: &str, group: &str, out: &mut Map<String, Value>) {
            let mut key = Key(HKEY::default());
            if unsafe { RegOpenKeyExW(HKEY_CURRENT_USER, &HSTRING::from(path), None, KEY_READ, &mut key.0) } != ERROR_SUCCESS {
                return;
            }
            let mut name = vec![0u16; 16384];
            for i in 0.. {
                let (mut len, mut kind, mut size) = (name.len() as u32, 0, 0);
                let buf = PWSTR(name.as_mut_ptr());
                if unsafe { RegEnumValueW(key.0, i, Some(buf), &mut len, None, Some(&mut kind), None, Some(&mut size)) } != ERROR_SUCCESS {
                    break;
                }
                let title = HSTRING::from_wide(&name[..len as usize]);
                let mut data = vec![0u8; size as usize];
                let read = unsafe { RegQueryValueExW(key.0, &title, None, None, Some(data.as_mut_ptr()), Some(&mut size)) };
                data.truncate(size as usize);
                if read == ERROR_SUCCESS
                    && let Some(v) = decode(REG_VALUE_TYPE(kind), &data)
                {
                    out.insert(format!("{group}{title}"), v);
                }
            }
            for i in 0.. {
                let mut len = name.len() as u32;
                if unsafe { RegEnumKeyExW(key.0, i, Some(PWSTR(name.as_mut_ptr())), &mut len, None, None, None, None) } != ERROR_SUCCESS {
                    break;
                }
                let sub = String::from_utf16_lossy(&name[..len as usize]);
                walk(&format!(r"{path}\{sub}"), &format!("{group}{sub}/"), out);
            }
        }

        fn decode(kind: REG_VALUE_TYPE, data: &[u8]) -> Option<Value> {
            let units: Vec<u16> = data.as_chunks().0.iter().map(|c| u16::from_le_bytes(*c)).collect();
            match kind {
                REG_DWORD => Some((u32::from_le_bytes(data.get(..4)?.try_into().ok()?) as i32).into()),
                REG_QWORD => Some(i64::from_le_bytes(data.get(..8)?.try_into().ok()?).into()),
                REG_SZ | REG_EXPAND_SZ => value(String::from_utf16_lossy(&units).trim_end_matches('\0').into()),
                REG_BINARY => value(String::from_utf16_lossy(&units)),
                REG_MULTI_SZ => {
                    let list = units.split(|&u| u == 0).filter(|s| !s.is_empty()).map(String::from_utf16_lossy);
                    Some(json!(list.map(|s| s.strip_prefix("@@").map_or(s.clone(), |r| format!("@{r}"))).collect::<Vec<_>>()))
                }
                _ => None,
            }
        }
    }

    #[cfg(test)]
    mod tests {
        use super::*;

        #[test]
        fn conf_de_linux() {
            let text = "[General]\nsuelto=1\n\n[account]\n7=@Variant(\\0\\0\\0\\b\\0\\0\\0\\x1\\0\\0\\0\\x4\\0n\\0i\\0\\0\\0\\n\\0\\0\\0\\x4\\0\\xf1\\0!)\n\n\
                        [dm]\nrecentStickers=11, 22\n\n[look]\nmode=dark\nambient=true\n\n[search]\nhistory=\"[\\\"gatos\\\",\\\"a, b\\\"]\"\n";
            let all = ini(text);
            assert_eq!(
                (all["suelto"].clone(), all["look/mode"].clone(), all["look/ambient"].clone()),
                (1.into(), "dark".into(), true.into())
            );
            assert_eq!(all["dm/recentStickers"], json!(["11", "22"]));
            assert_eq!(all["search/history"], r#"["gatos","a, b"]"#);
            assert_eq!(all["account/7"]["ni"], "ñ!");
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    struct Temp(PathBuf);
    impl Drop for Temp {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    fn snapshot(dir: &Path) -> Vec<(PathBuf, Vec<u8>)> {
        let mut out = Vec::new();
        for p in std::fs::read_dir(dir).unwrap().map(|e| e.unwrap().path()) {
            if p.is_dir() { out.extend(snapshot(&p)) } else { out.push((p.clone(), std::fs::read(&p).unwrap())) }
        }
        out.sort();
        out
    }

    #[test]
    fn copia_sin_tocar_el_original() {
        let root = Temp(std::env::temp_dir().join(format!("lk-api-importar-{}", std::process::id())));
        let _ = std::fs::remove_dir_all(&root.0);
        let (old, new) = (root.0.join("LK"), root.0.join("LinkTok"));
        for dir in ["sessions", "stickers", "backgrounds"] {
            std::fs::create_dir_all(old.join(dir)).unwrap();
        }
        std::fs::write(old.join("sessions/ana.json"), r#"{"sessionid":"galleta-inventada","_meta":{"device_id":"7123"}}"#).unwrap();
        std::fs::write(old.join("sessions/vacia.json"), "{}").unwrap();
        std::fs::write(old.join("stickers/favorites.json"), "[]").unwrap();
        std::fs::write(old.join("stickers/1.webp"), "x").unwrap();
        let live = Connection::open(old.join("mensajes.db")).unwrap();
        live.execute_batch(
            "PRAGMA journal_mode=WAL; PRAGMA wal_autocheckpoint=0; CREATE TABLE messages (id TEXT); INSERT INTO messages VALUES ('1');",
        )
        .unwrap();
        std::fs::write(old.join("lktiktok.db"), "esto no es una base").unwrap();
        let before = snapshot(&old);

        let settings = Settings::memory(Map::from_iter([("look/mode".to_owned(), "light".into())]));
        let source = || {
            let settings = json!({ "look/mode": "dark", "playback/afkMinutes": 5 });
            Some(Source { data: old.clone(), settings: settings.as_object().unwrap().clone() })
        };
        let done = import_once(source, &new, &settings).unwrap();
        assert_eq!(done, Imported { session: true, settings: 1, stickers: 2, messages: true, videos: false });
        assert_eq!(snapshot(&old), before);
        assert_eq!((settings.get("look/mode"), settings.get("playback/afkMinutes")), (Some("light".into()), Some(5.into())));
        let web = lk_net::WebSession::load(&new.join("cuenta.sesion")).unwrap();
        assert_eq!((web.cookie("sessionid"), web.name(), web.device_id()), ("galleta-inventada".into(), "ana", "7123"));
        let copy = Connection::open(new.join("mensajes.db")).unwrap();
        assert_eq!(copy.query_row("SELECT id FROM messages", [], |r| r.get::<_, String>(0)).unwrap(), "1");
        drop(copy);
        let names: Vec<_> =
            snapshot(&new).into_iter().map(|(p, _)| p.strip_prefix(&new).unwrap().to_string_lossy().replace('\\', "/")).collect();
        assert_eq!(names, ["cuenta.sesion", "mensajes.db", "stickers/1.webp", "stickers/favorites.json"]);

        lk_data::vault::remove(&new.join("cuenta.sesion")).unwrap();
        assert!(import_once(source, &new, &settings).is_none() && !new.join("cuenta.sesion").exists());
    }

    #[test]
    #[ignore = "lee los ajustes de este equipo"]
    fn ajustes_de_este_equipo() {
        let s = Source::find().expect("no está la versión en C++");
        println!("{} ajustes, sesión: {}", s.settings.len(), s.session().is_some());
        assert!(s.settings["playback/afkMinutes"].is_i64() && s.settings["look/ambient"].is_boolean());
        assert!(s.settings.iter().any(|(k, v)| k.starts_with("account/") && v["nickname"].is_string()));
    }
}
