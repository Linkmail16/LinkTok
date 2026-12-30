use lk_data::Settings;
use parking_lot::Mutex;
use serde_json::Value;
use std::sync::Arc;

const RECENT_SEARCHES: usize = 20;

#[derive(Clone, Debug, PartialEq)]
pub enum PrefValue {
    Bool(bool),
    Int(i32),
    Long(i64),
    Text(String),
    List(Vec<String>),
}

macro_rules! convert {
    ($($t:ty => $v:ident),*) => { $(impl From<$t> for PrefValue { fn from(x: $t) -> Self { Self::$v(x.into()) } })* };
}
convert!(bool => Bool, i32 => Int, i64 => Long, &str => Text, String => Text, Vec<String> => List);

impl From<PrefValue> for Value {
    fn from(v: PrefValue) -> Self {
        match v {
            PrefValue::Bool(b) => b.into(),
            PrefValue::Int(n) => n.into(),
            PrefValue::Long(n) => n.into(),
            PrefValue::Text(t) => t.into(),
            PrefValue::List(l) => l.into(),
        }
    }
}

type Listener = Box<dyn Fn(&str) + Send + Sync>;

struct Inner {
    store: Settings,
    listeners: Mutex<Vec<Arc<Listener>>>,
}

#[derive(Clone)]
pub struct Prefs(Arc<Inner>);

impl Default for Prefs {
    fn default() -> Self {
        Self::new()
    }
}

macro_rules! read {
    ($p:expr, $k:expr, $d:expr, bool) => {
        $p.bool($k, $d)
    };
    ($p:expr, $k:expr, $d:expr, i32) => {
        $p.int($k, $d)
    };
    ($p:expr, $k:expr, $d:expr, String) => {
        $p.text($k, $d)
    };
}

macro_rules! group {
    ($(#[$doc:meta])* $name:ident $get:ident $set:ident $cat:literal { $($(#[$fd:meta])* $field:ident $key:literal: $t:tt = $def:expr),* $(,)? }) => {
        $(#[$doc])*
        #[derive(Clone, Debug, PartialEq)]
        pub struct $name { $($(#[$fd])* pub $field: $t),* }
        impl Default for $name {
            fn default() -> Self { Self { $($field: $def.into()),* } }
        }

        impl Prefs {
            pub fn $get(&self) -> $name {
                $name { $($field: read!(self, concat!($cat, "/", $key), $def, $t)),* }
            }

            pub fn $set(&self, v: &$name) {
                let now = self.$get();
                $(if now.$field != v.$field { self.set(concat!($cat, "/", $key), v.$field.clone()); })*
            }
        }
    };
}

group!(Playback playback set_playback "playback" {
    afk_minutes "afkMinutes": i32 = 3,
    auto_next "autoNext": bool = false,
    quality "quality": i32 = 0,
    skip_flashing "skipFlashing": bool = false,
    hide_lives "hideLives": bool = false,
    translate "translateVideos": bool = false,
    volume "volume": i32 = 80,
    muted "muted": bool = false,
});
group!(AppPrefs app set_app "app" {
    close_to_tray "closeToTray": bool = false,
    tray_told "trayTold": bool = false,
    check_updates "checkUpdates": bool = true,
    cache_mb "cacheMb": i32 = 1024,
    download_quality "downloadQuality": i32 = 0,
    guard_country "guardCountry": bool = true,
    shortcuts_told "shortcutsTold": bool = false,
});
group!(Notify notify set_notify "notify" {
    messages "messages": bool = true,
    requests "requests": bool = true,
    comments "comments": bool = true,
    mentions "mentions": bool = true,
    likes "likes": bool = false,
    follows "follows": bool = true,
    system "system": bool = false,
    streaks "streaks": bool = true,
    preview "preview": bool = true,
    sound "sound": bool = true,
    when_active "whenActive": bool = true,
});
group!(Look look set_look "look" {
    dark "dark": String = "linktok",
    light "light": String = "claro",
    mode "mode": String = "dark",
    accent "accent": String = "",
    ambient "ambient": bool = true,
});

const ACTIVE: &str = "accounts/active";
const PARKED: &str = "accounts/parked/";
fn of_account(key: &str) -> bool {
    ["account/", "search/", "feed/", "dm/"].iter().any(|g| key.starts_with(g))
}

impl Prefs {
    pub fn new() -> Self {
        Self::over(lk_data::settings().clone())
    }

    pub fn over(store: Settings) -> Self {
        Self(Arc::new(Inner { store, listeners: Mutex::default() }))
    }

    pub fn memory() -> Self {
        Self::over(Settings::memory(Default::default()))
    }

    pub fn frozen() -> Self {
        Self::over(lk_data::settings().detached())
    }

    pub fn subscribe(&self, listener: impl Fn(&str) + Send + Sync + 'static) {
        self.0.listeners.lock().push(Arc::new(Box::new(listener)));
    }

    pub(crate) fn get(&self, key: &str) -> Option<Value> {
        self.0.store.get(key)
    }

    pub fn set(&self, key: &str, value: impl Into<PrefValue>) {
        self.put(key, value.into().into());
    }

    pub fn countries(&self) -> (Option<String>, Option<String>) {
        let of = |key| Some(self.text(key, "")).filter(|c| !c.is_empty());
        (of("account/country"), of("account/home"))
    }

    pub fn set_countries(&self, last: &str, home: &str) {
        self.put("account/country", last.into());
        self.put("account/home", home.into());
    }

    pub(crate) fn put(&self, key: &str, value: Value) {
        if self.0.store.set(key, value) {
            let listeners = self.0.listeners.lock().clone();
            listeners.iter().for_each(|l| l(key));
        }
    }

    pub(crate) fn forget_account(&self) {
        self.0.store.remove(|k| of_account(k) || k == ACTIVE);
    }

    pub(crate) fn active(&self) -> String {
        self.text(ACTIVE, "")
    }

    pub(crate) fn adopt(&self, uid: &str) -> bool {
        let mut changed = false;
        self.0.store.edit(|all| {
            let was = all.get(ACTIVE).and_then(Value::as_str).unwrap_or_default().to_owned();
            if was == uid {
                return false;
            }
            if !was.is_empty() {
                let keys: Vec<String> = all.keys().filter(|k| of_account(k)).cloned().collect();
                let theirs = keys.into_iter().filter_map(|k| Some((k.clone(), all.remove(&k)?))).collect();
                all.insert(format!("{PARKED}{was}"), Value::Object(theirs));
                changed = true;
            }
            if let Some(Value::Object(mine)) = all.remove(&format!("{PARKED}{uid}")) {
                all.extend(mine);
                changed = true;
            }
            all.insert(ACTIVE.into(), uid.into());
            true
        });
        changed
    }

    pub(crate) fn forget_all_accounts(&self) {
        self.0.store.remove(|k| k.starts_with("accounts/"));
    }

    pub(crate) fn drop_parked(&self, uid: &str) {
        self.0.store.remove(|k| k.strip_prefix(PARKED) == Some(uid));
    }

    pub fn bool(&self, key: &str, or: bool) -> bool {
        self.get(key).and_then(|v| v.as_bool()).unwrap_or(or)
    }

    pub fn long(&self, key: &str, or: i64) -> i64 {
        self.get(key).and_then(|v| v.as_i64()).unwrap_or(or)
    }

    pub fn int(&self, key: &str, or: i32) -> i32 {
        i32::try_from(self.long(key, or.into())).unwrap_or(or)
    }

    pub fn text(&self, key: &str, or: &str) -> String {
        self.get(key).and_then(|v| Some(v.as_str()?.to_owned())).unwrap_or_else(|| or.into())
    }

    pub fn list(&self, key: &str) -> Vec<String> {
        match self.get(key) {
            Some(Value::Array(l)) => l.iter().filter_map(|v| Some(v.as_str()?.to_owned())).collect(),
            _ => Vec::new(),
        }
    }

    pub(crate) fn map_field(&self, key: &str, field: &str) -> String {
        self.get(key).and_then(|m| Some(m.get(field)?.as_str()?.to_owned())).unwrap_or_default()
    }

    pub fn search_history(&self) -> Vec<String> {
        serde_json::from_str(&self.text("search/history", "[]")).unwrap_or_default()
    }

    fn save_searches(&self, list: &[String]) {
        self.set("search/history", serde_json::to_string(list).unwrap_or_default());
    }

    pub fn add_search(&self, query: &str) {
        let query = query.trim();
        if query.is_empty() {
            return;
        }
        let mut list = vec![query.to_owned()];
        list.extend(self.search_history().into_iter().filter(|w| w.to_lowercase() != query.to_lowercase()));
        list.truncate(RECENT_SEARCHES);
        self.save_searches(&list);
    }

    pub fn remove_search(&self, query: &str) {
        let list: Vec<_> = self.search_history().into_iter().filter(|w| w != query).collect();
        self.save_searches(&list);
    }

    pub fn clear_searches(&self) {
        self.save_searches(&[]);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    use std::sync::atomic::{AtomicUsize, Ordering};

    #[test]
    fn ida_y_vuelta() {
        let p = Prefs::memory();
        assert_eq!((p.playback(), p.notify(), p.look(), p.app()), Default::default());
        let changes = Arc::new(AtomicUsize::new(0));
        let seen = changes.clone();
        p.subscribe(move |_| {
            seen.fetch_add(1, Ordering::Relaxed);
        });
        p.set_playback(&Playback { afk_minutes: 10, auto_next: true, ..Default::default() });
        assert_eq!(changes.load(Ordering::Relaxed), 2);
        p.set("playback/autoNext", true);
        assert_eq!(changes.load(Ordering::Relaxed), 2);
        p.set("feed/vv_count", 1i64 << 40);
        p.set("dm/recentStickers", vec!["1".to_owned(), "2".to_owned()]);
        p.put("account/7", json!({ "nickname": "Ana" }));
        p.add_search("Gatos");
        p.add_search("perros");
        p.add_search(" gatos ");
        assert_eq!((p.long("feed/vv_count", 0), p.map_field("account/7", "nickname")), (1 << 40, "Ana".into()));
        assert_eq!(
            (p.list("dm/recentStickers"), p.search_history()),
            (vec!["1".into(), "2".into()], vec!["gatos".into(), "perros".into()])
        );

        p.forget_account();
        assert!(p.search_history().is_empty() && p.list("dm/recentStickers").is_empty() && p.get("account/7").is_none());
        assert_eq!((p.long("feed/vv_count", 0), p.playback().afk_minutes), (0, 10));
    }
}
