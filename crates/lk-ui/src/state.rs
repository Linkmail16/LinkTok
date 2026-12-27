use lk_lang::tr;
use lk_model::{User, UserEntry};
use std::collections::{HashMap, HashSet};
use std::time::{Duration, Instant};

pub const BLOCKED: i32 = 4;

pub struct AppState {
    pub volume: f32,
    pub muted: bool,
    pub captions: bool,
    pub uncovered: HashSet<String>,
    pub speed: f32,
    pub floating: bool,
    pub ambient_cover: String,
    pub suggestions: (String, Vec<String>),
    pub guide: Vec<(String, bool)>,
    pub guide_at: Option<Instant>,
    pub story_loading: String,
    pub story_users: Vec<User>,
    relations: HashMap<String, i32>,
    before: HashMap<String, Option<i32>>,
    stories: HashMap<String, Vec<String>>,
    seen: HashSet<String>,
    lists: HashMap<String, UserList>,
    pub downloads: Option<HashSet<String>>,
}

#[derive(Clone, Debug, Default)]
pub struct UserList {
    pub at: Option<Instant>,
    pub users: Vec<UserEntry>,
    pub cursor: String,
    pub has_more: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Story {
    None,
    New,
    Seen,
}

impl Default for AppState {
    fn default() -> Self {
        Self {
            volume: 0.8,
            muted: false,
            captions: false,
            uncovered: HashSet::new(),
            speed: 1.0,
            floating: false,
            ambient_cover: String::new(),
            suggestions: Default::default(),
            guide: Vec::new(),
            guide_at: None,
            story_loading: String::new(),
            story_users: Vec::new(),
            relations: HashMap::new(),
            before: HashMap::new(),
            stories: HashMap::new(),
            seen: HashSet::new(),
            lists: HashMap::new(),
            downloads: None,
        }
    }
}

impl AppState {
    pub fn relation_of(&self, uid: &str, fallback: i32) -> i32 {
        self.relations.get(uid).copied().unwrap_or(fallback)
    }

    pub fn is_following(relation: i32) -> bool {
        matches!(relation, 1..=3)
    }

    pub fn set_relation(&mut self, uid: &str, value: i32) {
        self.before.remove(uid);
        self.relations.insert(uid.into(), value);
    }

    pub fn try_relation(&mut self, uid: &str, value: i32) {
        let old = self.relations.insert(uid.into(), value);
        self.before.entry(uid.into()).or_insert(old);
    }

    pub fn undo_relation(&mut self, uid: &str) {
        match self.before.remove(uid) {
            Some(Some(old)) => _ = self.relations.insert(uid.into(), old),
            Some(None) => _ = self.relations.remove(uid),
            None => {}
        }
    }

    pub fn story_of(&self, uid: &str) -> Story {
        match self.stories.get(uid) {
            Some(ids) if ids.iter().any(|i| !self.seen.contains(i)) => Story::New,
            Some(ids) if !ids.is_empty() => Story::Seen,
            _ => Story::None,
        }
    }

    pub fn stories_known(&mut self, found: impl IntoIterator<Item = (String, Vec<String>)>) {
        self.stories.extend(found);
    }

    pub fn story_seen(&self, id: &str) -> bool {
        self.seen.contains(id)
    }

    pub fn mark_stories_seen(&mut self, ids: impl IntoIterator<Item = String>) {
        self.seen.extend(ids);
    }

    pub fn output_volume(&self) -> f32 {
        if self.muted || crate::dev::hooks().silent { 0.0 } else { self.volume * self.volume }
    }

    pub fn toggle_mute(&mut self) {
        if self.muted || self.volume == 0.0 {
            self.muted = false;
            if self.volume == 0.0 {
                self.volume = 0.5;
            }
        } else {
            self.muted = true;
        }
    }

    pub fn nudge_volume(&mut self, delta: f32) {
        self.volume = (self.volume + delta).clamp(0.0, 1.0);
        self.muted = self.volume == 0.0;
    }

    pub fn cached_user_list(&self, key: &str) -> Option<&UserList> {
        self.lists.get(key).filter(|l| l.at.is_some_and(|t| t.elapsed() < Duration::from_secs(300)))
    }

    pub fn store_user_list(&mut self, key: &str, users: Vec<UserEntry>, cursor: String, has_more: bool, first: bool) {
        self.lists.retain(|_, l| l.at.is_some_and(|t| t.elapsed() < Duration::from_secs(300)));
        let l = self.lists.entry(key.into()).or_default();
        if first || l.at.is_none() {
            *l = UserList { at: Some(Instant::now()), ..Default::default() };
        }
        l.users.extend(users);
        (l.cursor, l.has_more) = (cursor, has_more);
    }

    pub fn forget_account(&mut self) {
        let (volume, muted, captions, speed) = (self.volume, self.muted, self.captions, self.speed);
        let uncovered = std::mem::take(&mut self.uncovered);
        *self = Self { volume, muted, captions, speed, uncovered, ..Default::default() };
    }
}

pub fn format_count(n: i64) -> String {
    let short = |v: f64, unit: &str| {
        let s = format!("{v:.1}");
        format!("{}{unit}", s.strip_suffix(".0").unwrap_or(&s))
    };
    match n {
        1_000_000.. => short(n as f64 / 1e6, "M"),
        1000.. => short(n as f64 / 1e3, "K"),
        _ => n.to_string(),
    }
}

pub fn format_time(secs: f64) -> String {
    let s = secs.max(0.0) as u64;
    format!("{}:{:02}", s / 60, s % 60)
}

pub fn format_left(ms: i64) -> String {
    let m = ms / 60_000;
    match (m / 60, m % 60) {
        _ if m < 1 => tr!("menos de 1 min").into(),
        (0, m) => tr!("%1 min", m),
        (h, 0) => tr!("%1 h", h),
        (h, m) => tr!("%1 h %2 min", h, m),
    }
}

pub fn format_when(ms: i64) -> String {
    use chrono::{DateTime, Days, Local};
    let Some(at) = DateTime::from_timestamp_millis(ms).map(|t| t.with_timezone(&Local)) else { return String::new() };
    let (day, today) = (at.date_naive(), Local::now().date_naive());
    let time = lk_lang::time(ms);
    if day <= today {
        tr!("hoy a las %1", time)
    } else if Some(day) == today.checked_add_days(Days::new(1)) {
        tr!("mañana a las %1", time)
    } else {
        tr!("el %1 a las %2", lk_lang::day_month(ms, false), time)
    }
}

pub fn format_clock(ms: i64) -> String {
    lk_lang::time(ms)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cuentas_y_tiempos() {
        assert_eq!([0, 999, 1000, 1234, 15_000, 2_500_000].map(format_count), ["0", "999", "1K", "1.2K", "15K", "2.5M"]);
        assert_eq!([0.0, 9.9, 75.0, 3600.0].map(format_time), ["0:00", "0:09", "1:15", "60:00"]);
        assert_eq!([30_000, 2_700_000, 7_200_000, 11_520_000].map(format_left), ["menos de 1 min", "45 min", "2 h", "3 h 12 min"]);
    }

    #[test]
    fn seguir_se_deshace() {
        let mut s = AppState::default();
        s.try_relation("1", 1);
        s.undo_relation("1");
        assert_eq!(s.relation_of("1", 0), 0);
        s.try_relation("1", 1);
        s.set_relation("1", 2);
        s.try_relation("1", 0);
        s.undo_relation("1");
        assert_eq!(s.relation_of("1", 0), 2);
    }

    #[test]
    fn historias_y_volumen() {
        let mut s = AppState::default();
        assert_eq!(s.story_of("1"), Story::None);
        s.stories_known([("1".into(), vec!["a".into(), "b".into()])]);
        s.mark_stories_seen(["a".into()]);
        assert_eq!(s.story_of("1"), Story::New);
        s.mark_stories_seen(["b".into()]);
        assert_eq!(s.story_of("1"), Story::Seen);
        s.nudge_volume(-2.0);
        assert!(s.muted);
        s.toggle_mute();
        assert_eq!((s.muted, s.volume), (false, 0.5));
    }
}
