use parking_lot::Mutex;
use serde_json::{Map, Value};
use std::path::{Path, PathBuf};
use std::sync::Arc;

struct Inner {
    file: Option<PathBuf>,
    values: Mutex<Map<String, Value>>,
}

#[derive(Clone)]
pub struct Settings(Arc<Inner>);

impl Settings {
    pub fn open(file: &Path) -> Self {
        let values = match crate::insist(|| std::fs::read(file)) {
            Ok(data) => serde_json::from_slice(&data).unwrap_or_else(|e| {
                log::warn!("ajustes ilegibles: {e}");
                let _ = std::fs::rename(file, file.with_extension("roto.json"));
                Map::new()
            }),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Map::new(),
            Err(e) => {
                log::warn!("no se pudieron leer los ajustes, y lo que cambie no se guarda: {e}");
                return Self::memory(Map::new());
            }
        };
        Self(Arc::new(Inner { file: Some(file.into()), values: Mutex::new(values) }))
    }

    pub fn memory(values: Map<String, Value>) -> Self {
        Self(Arc::new(Inner { file: None, values: Mutex::new(values) }))
    }

    pub fn detached(&self) -> Self {
        Self::memory(self.all())
    }

    pub fn all(&self) -> Map<String, Value> {
        self.0.values.lock().clone()
    }

    pub fn get(&self, key: &str) -> Option<Value> {
        self.0.values.lock().get(key).cloned()
    }

    pub fn set(&self, key: &str, value: impl Into<Value>) -> bool {
        let value = value.into();
        self.change(|all| {
            let new = all.get(key) != Some(&value);
            if new {
                all.insert(key.into(), value);
            }
            new
        })
    }

    pub fn extend(&self, values: Map<String, Value>) {
        self.change(|all| {
            all.extend(values);
            true
        });
    }

    pub fn edit(&self, f: impl FnOnce(&mut Map<String, Value>) -> bool) {
        self.change(f);
    }

    pub fn remove(&self, gone: impl Fn(&str) -> bool) {
        self.change(|all| {
            let before = all.len();
            all.retain(|k, _| !gone(k));
            all.len() != before
        });
    }

    fn change(&self, f: impl FnOnce(&mut Map<String, Value>) -> bool) -> bool {
        let mut all = self.0.values.lock();
        let changed = f(&mut all);
        if let Some(file) = self.0.file.as_ref().filter(|_| changed) {
            let text = serde_json::to_vec_pretty(&*all).unwrap_or_default();
            if let Err(e) = crate::write(file, &text) {
                log::warn!("no se pudieron guardar los ajustes: {e}");
            }
        }
        changed
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn ida_y_vuelta() {
        let t = crate::Temp::new("ajustes");
        let file = t.0.join("ajustes.json");
        let s = Settings::open(&file);
        assert!(!file.exists());
        assert!(s.set("look/mode", "dark") && !s.set("look/mode", "dark"));
        s.set("account/1", json!({ "nickname": "ñ" }));
        let loose = s.detached();
        loose.set("look/mode", "light");
        let again = Settings::open(&file);
        assert_eq!((again.get("look/mode"), loose.get("look/mode")), (Some("dark".into()), Some("light".into())));
        again.remove(|k| k.starts_with("account/"));
        assert_eq!(Settings::open(&file).all().len(), 1);
        #[cfg(windows)]
        {
            use std::os::windows::fs::OpenOptionsExt;
            let busy = std::fs::File::options().read(true).share_mode(0).open(&file).unwrap();
            let blind = Settings::open(&file);
            drop(busy);
            blind.set("look/mode", "light");
            assert_eq!(Settings::open(&file).get("look/mode"), Some("dark".into()));
        }
        std::fs::write(&file, "{roto").unwrap();
        assert!(Settings::open(&file).all().is_empty() && t.0.join("ajustes.roto.json").exists());
    }

    #[cfg(windows)]
    #[test]
    fn con_el_archivo_ocupado() {
        use std::os::windows::fs::OpenOptionsExt;
        let t = crate::Temp::new("ocupado");
        let file = t.0.join("ajustes.json");
        Settings::open(&file).set("look/mode", "light");
        let busy = || std::fs::OpenOptions::new().read(true).share_mode(0).open(&file).unwrap();
        let a_while = || {
            let held = busy();
            std::thread::spawn(move || {
                std::thread::sleep(std::time::Duration::from_millis(60));
                drop(held);
            })
        };
        let other = a_while();
        let s = Settings::open(&file);
        assert_eq!(s.get("look/mode"), Some("light".into()));
        other.join().unwrap();
        let other = a_while();
        s.set("look/accent", "#fff");
        other.join().unwrap();
        assert_eq!(Settings::open(&file).all().len(), 2);

        let held = busy();
        Settings::open(&file).set("look/mode", "dark");
        drop(held);
        assert_eq!(Settings::open(&file).get("look/mode"), Some("light".into()));
    }
}
