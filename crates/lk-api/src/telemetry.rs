use crate::http::{CLIENT_AB, owned};
use crate::json;
use crate::{Api, env_set, now_ms};
use lk_model::{Item, VideoKind};
use rand::Rng;
use serde_json::{Map, Value, json};
use std::collections::HashMap;
use std::sync::LazyLock;
use std::time::Duration;

type Params = Map<String, Value>;

const BATCH: usize = 8;

static QUIET: LazyLock<bool> = LazyLock::new(|| env_set("LK_TEA_OFF"));

struct Playing {
    params: Params,
    first_start: i64,
    seg_start: i64,
    focus_acc: i64,
    focus_since: i64,
    paused: bool,
    hidden: bool,
    finished: bool,
}

pub(crate) struct Tea {
    events: Vec<Value>,
    timer: Option<u64>,
    turn: u64,
    session: String,
    app_start: i64,
    event_index: i64,
    num_played: i32,
    playing: HashMap<String, Playing>,
    visible: bool,
    focused: bool,
    first_sent: bool,
    page: &'static Section,
    previous: &'static Section,
}

struct Section {
    key: &'static str,
    name: &'static str,
    url: &'static str,
    path: &'static str,
}

static SECTIONS: [Section; 4] = [
    Section { key: "hot", name: "homepage_hot", url: "https://www.tiktok.com/", path: "/" },
    Section { key: "following", name: "homepage_follow", url: "https://www.tiktok.com/following", path: "/following" },
    Section { key: "friends", name: "friends_page", url: "https://www.tiktok.com/friends", path: "/friends" },
    Section { key: "explore", name: "explore_page", url: "https://www.tiktok.com/explore", path: "/explore" },
];

fn uuid() -> String {
    let mut b: [u8; 16] = rand::rng().random();
    b[6] = b[6] & 0x0f | 0x40;
    b[8] = b[8] & 0x3f | 0x80;
    let hex: String = b.iter().map(|x| format!("{x:02x}")).collect();
    [&hex[..8], &hex[8..12], &hex[12..16], &hex[16..20], &hex[20..]].join("-")
}

impl Default for Tea {
    fn default() -> Self {
        Self {
            events: Vec::new(),
            timer: None,
            turn: 0,
            session: uuid(),
            app_start: now_ms(),
            event_index: now_ms(),
            num_played: 0,
            playing: HashMap::new(),
            visible: true,
            focused: true,
            first_sent: false,
            page: &SECTIONS[0],
            previous: &SECTIONS[0],
        }
    }
}

macro_rules! put {
    ($p:expr, { $($k:literal: $v:expr),* $(,)? }) => {{ $($p.insert($k.into(), json!($v));)* }};
}

fn ab_versions() -> String {
    CLIENT_AB.replace("%2C", ",")
}

impl Tea {
    fn base(&self) -> Params {
        let mut p = Params::new();
        put!(p, {
            "page_name": self.page.name, "enter_from": self.page.name, "time_from_origin": now_ms() - self.app_start,
            "is_landing_page": 0, "previous_page": self.previous.name, "page_url": self.page.url, "userAgent": lk_net::USER_AGENT,
            "user_type_alias": "user", "domain_name": "www.tiktok.com", "page_path": self.page.path, "vidab": ab_versions(),
            "seo_vidab": "", "router_version": "7.18.4", "router_build": "react-v18", "router_render_mode": "csr",
            "router_assignment": "unassigned", "is_non_personalized": "0", "data_collection_enabled": 1, "is_dark": "1",
        });
        p
    }

    fn stamp(&self, p: &mut Params) {
        put!(p, { "time_from_origin": now_ms() - self.app_start });
    }

    fn comment(&self, item_id: &str) -> Option<Params> {
        let st = self.playing.get(item_id)?;
        let mut p = self.base();
        put!(p, { "group_id": item_id, "author_id": st.params["author_id"], "play_mode": st.params["play_mode"] });
        Some(p)
    }

    fn open_segment(&self, st: &mut Playing) {
        st.seg_start = now_ms();
        st.focus_acc = 0;
        st.focus_since = if self.focused { st.seg_start } else { 0 };
        put!(st.params, { "is_visible": if self.visible { "1" } else { "0" } });
    }
}

impl Api {
    fn track(&self, f: impl FnOnce(&mut Tea) -> Vec<(&'static str, Params)>) {
        let mut tea = self.inner().tea.lock();
        for (event, params) in f(&mut tea) {
            self.queue_tea(&mut tea, event, params);
        }
    }

    fn queue_tea(&self, tea: &mut Tea, event: &str, mut params: Params) {
        if *QUIET {
            return;
        }
        if env_set("LK_TEA_DEBUG") {
            log::info!(
                "tea {event} {} {}",
                params.get("group_id").unwrap_or(&Value::Null),
                params.get("trigger_from").unwrap_or(&Value::Null)
            );
        }
        tea.event_index += 1;
        put!(params, { "event_index": tea.event_index });
        tea.events.push(json!({
            "event": event, "params": json::compact(&params.into()), "local_time_ms": now_ms(), "is_bav": 1, "session_id": tea.session,
        }));
        if tea.events.len() >= BATCH {
            self.flush_tea(tea);
        } else if tea.timer.is_none() {
            tea.turn += 1;
            let turn = tea.turn;
            tea.timer = Some(turn);
            let weak = self.weak();
            lk_net::rt().spawn(async move {
                tokio::time::sleep(Duration::from_secs(5)).await;
                if let Some(api) = Api::upgrade(&weak) {
                    let mut tea = api.inner().tea.lock();
                    if tea.timer == Some(turn) {
                        api.flush_tea(&mut tea);
                    }
                }
            });
        }
    }

    fn flush_tea(&self, tea: &mut Tea) {
        tea.timer = None;
        if tea.events.is_empty() {
            return;
        }
        let (web, uid) = (self.web(), self.me().uid);
        let (did, web_id) = (web.device_id(), web.web_id_last_time());
        let (region, offset) = (web.region(), lk_lang::place::utc_offset());
        let page_session = format!("{did}{}", tea.app_start);
        let custom = json!({
            "session_id": page_session, "webid_created_time": web_id, "app_language": lk_lang::server(), "page_name": "homepage_hot", "device": "pc",
            "launch_mode": "direct", "traffic_type": "no_referrer", "source": "", "browserName": "google", "hevcSupported": 1, "cpu_core": 12,
            "user_is_live_new": 0, "page_session_id": page_session, "release": "1.5.1.808", "user_is_login": 1, "priority_region": region,
            "landing_page": "homepage_hot", "is_kids_mode": 0, "region": region, "extraData": "{}", "is_downgrade": false, "is_sharing": 0,
            "vidab": ab_versions(), "seo_vidab": "", "b_c": "0", "max_touch_points": 0,
        });
        let batch = json!([{
            "events": std::mem::take(&mut tea.events),
            "user": { "user_unique_id": did, "user_type": 12, "user_id": uid, "user_is_login": true, "device_id": did },
            "header": {
                "app_id": 1988, "os_name": "windows", "os_version": "10", "device_model": "Windows NT 10.0", "network_type": "4g",
                "language": lk_lang::browser(), "region": region, "platform": "web", "sdk_version": "5.3.17", "sdk_lib": "js", "timezone": offset / 3600,
                "tz_offset": -offset, "resolution": "1920x1080", "browser": "Chrome", "browser_version": "150.0.0.0",
                "referrer": "https://www.tiktok.com/", "referrer_host": "www.tiktok.com", "width": 1920, "height": 1080,
                "screen_width": 1920, "screen_height": 1080, "custom": json::compact(&custom),
            },
            "local_time": now_ms() / 1000,
            "verbose": 1,
        }]);
        let headers = [
            ("User-Agent", lk_net::USER_AGENT),
            ("Accept", "*/*"),
            ("Accept-Language", lk_lang::accept_language()),
            ("Content-Type", "application/json; charset=UTF-8"),
            ("Origin", "https://www.tiktok.com"),
            ("Referer", "https://www.tiktok.com/"),
            ("Sec-Fetch-Site", "cross-site"),
            ("Sec-Fetch-Mode", "cors"),
            ("Sec-Fetch-Dest", "empty"),
        ];
        let body = json::compact(&batch);
        let url = format!("{}/v1/list", web.servers().tea);
        self.run(move |api| async move {
            let r = api.send("POST", &url, owned(&headers), String::new(), body).await;
            if env_set("LK_TEA_DEBUG") {
                log::info!("tea: {:?}", r.map(|r| r.status));
            }
        });
    }

    pub fn set_page(&self, page: &str) {
        self.track(|t| {
            let Some(next) = SECTIONS.iter().find(|s| s.key == page && s.key != t.page.key) else { return Vec::new() };
            let mut out = Vec::new();
            if page != "hot" {
                let mut p = t.base();
                put!(p, { "target": page });
                out.push(("click_navigation_bar", p));
            }
            if page == "following" {
                let mut p = t.base();
                put!(p, { "enter_method": "navigation_bar", "is_nav_avatar_shown": "true" });
                out.push(("enter_homepage_follow", p));
            }
            t.previous = std::mem::replace(&mut t.page, next);
            out
        });
    }

    pub fn comments_opened(&self, item_id: &str) {
        self.track(|t| {
            let Some(base) = t.comment(item_id) else { return Vec::new() };
            let mut p = base.clone();
            put!(p, { "enter_method": "click_comment", "panel_tab": "comment", "drama_id": "", "is_short_drama": "0" });
            vec![("side_panel_show", p), ("click_comment_button", base)]
        });
    }

    pub fn comments_shown(&self, ms: i32) {
        self.track(|t| {
            let mut p = t.base();
            put!(p, { "duration": ms });
            vec![("comment_panel_opening_latency", p)]
        });
    }

    fn comment_event(&self, item_id: &str, event: &'static str, edit: impl FnOnce(&mut Params)) {
        self.track(|t| {
            let Some(mut p) = t.comment(item_id) else { return Vec::new() };
            edit(&mut p);
            vec![(event, p)]
        });
    }

    pub fn comments_loaded(&self, item_id: &str, ms: i32) {
        self.comment_event(item_id, "comments_load_complete", |p| {
            p.remove("author_id");
            put!(p, { "duration": ms, "fetch_type": "load_by_current" });
        });
    }

    pub fn comments_scrolled(&self, item_id: &str) {
        self.track(|t| if t.playing.contains_key(item_id) { vec![("common_scroll", t.base())] } else { Vec::new() });
    }

    pub fn comments_more_replies(&self, item_id: &str, comment_id: &str) {
        self.comment_event(item_id, "show_more_reply", |p| {
            p.remove("author_id");
            p.remove("play_mode");
            put!(p, { "parent_comment_id": comment_id });
        });
    }

    pub fn comments_media_seen(&self, item_id: &str, comment_id: &str, kind: &str) {
        self.comment_event(item_id, "photo_comment_expose", |p| put!(p, { "comment_id": comment_id, "comment_type": kind }));
    }

    pub fn comments_closed(&self, item_id: &str, method: &str) {
        self.comment_event(item_id, "side_panel_close", |p| put!(p, { "enter_method": method, "panel_tab": "comment", "drama_id": "" }));
    }

    pub fn video_started(&self, item: &Item, index: i32) {
        if item.id.is_empty() || item.id.starts_with("live_") {
            return;
        }
        self.note_video_view(true);
        let (video, stats) = (&item.video, &item.stats);
        self.track(|t| {
            let mut p = t.base();
            put!(p, {
                "group_id": item.id, "author_id": item.author.uid, "play_mode": if t.page.key == "explore" { "browser_mode" } else { "one_column" },
                "autoplay_status": 1, "enter_method": "", "search_id": "", "aweme_type": if video.kind == VideoKind::Images { 150 } else { 0 },
                "playlist_id": "", "popup_type": "", "is_reposted": 0, "is_short_drama": "0", "is_from_webapp": "0", "video_width": video.width,
                "video_height": video.height, "video_duration": video.duration, "item_list_index": index, "is_mute": "0", "is_autoscroll": "0",
            });
            t.num_played += 1;
            let mut play = p.clone();
            put!(play, {
                "is_copyright_muted": false, "render_state": "active", "ready_state": 4, "player_type": "NEW_TT", "self_view": 0,
                "like_cnt": stats.likes, "comment_cnt": stats.comments, "share_cnt": stats.shares, "play_cnt": stats.plays,
                "collect_cnt": stats.collects, "num_video_played": t.num_played,
                "trigger_from": if t.first_sent { "playing" } else { "timeupdate" },
            });
            t.first_sent = true;
            let mut st = Playing {
                params: p,
                first_start: now_ms(),
                seg_start: 0,
                focus_acc: 0,
                focus_since: 0,
                paused: false,
                hidden: false,
                finished: false,
            };
            t.open_segment(&mut st);
            t.playing.insert(item.id.clone(), st);
            vec![("video_play", play)]
        });
    }

    fn close_segment(&self, t: &Tea, st: &mut Playing, trigger: &str) -> Option<(&'static str, Params)> {
        if st.seg_start == 0 {
            return None;
        }
        let now = now_ms();
        let live = if !st.paused && st.focus_since > 0 { now - st.focus_since } else { 0 };
        let (width, height) = self.state().window;
        let mut p = st.params.clone();
        t.stamp(&mut p);
        put!(p, {
            "duration": (now - st.seg_start).max(0), "focus_time": (st.focus_acc + live).max(0), "trigger_from": trigger, "width": width,
            "height": height, "width_max": 1920, "height_max": 1080,
        });
        (st.seg_start, st.focus_acc, st.focus_since) = (0, 0, 0);
        Some(("play_time", p))
    }

    fn with_playing(&self, item_id: &str, f: impl FnOnce(&Tea, &mut Playing, &mut Vec<(&'static str, Params)>) -> bool) {
        self.track(|t| {
            let mut out = Vec::new();
            if let Some(mut st) = t.playing.remove(item_id)
                && f(t, &mut st, &mut out)
            {
                t.playing.insert(item_id.into(), st);
            }
            out
        });
    }

    pub fn video_left(&self, item_id: &str, position_ms: i32) {
        self.with_playing(item_id, |t, st, out| {
            out.extend(self.close_segment(t, st, "default"));
            let mut p = std::mem::take(&mut st.params);
            t.stamp(&mut p);
            put!(p, {
                "player_type": "NEW_TT", "render_state": "active", "is_success": "1", "duration": now_ms() - st.first_start,
                "play_duration": position_ms.max(0), "local_time_ms": now_ms(),
            });
            out.push(("video_play_end", p));
            false
        });
    }

    pub fn video_paused(&self, item_id: &str, enter_method: &str) {
        self.with_playing(item_id, |t, st, out| {
            if !st.paused {
                let mut p = t.base();
                for k in ["page_name", "enter_from", "page_url", "page_path", "previous_page", "play_mode", "aweme_type"] {
                    p.insert(k.into(), st.params[k].clone());
                }
                put!(p, { "enter_method": enter_method });
                out.push(("video_pause", p));
                out.extend(self.close_segment(t, st, "pause"));
                st.paused = true;
            }
            true
        });
    }

    pub fn video_resumed(&self, item_id: &str) {
        self.with_playing(item_id, |t, st, out| {
            if st.paused {
                st.paused = false;
                let mut p = st.params.clone();
                t.stamp(&mut p);
                out.push(("video_resume", p));
                if !st.hidden {
                    t.open_segment(st);
                }
            }
            true
        });
    }

    pub fn video_hidden(&self, item_id: &str) {
        self.with_playing(item_id, |t, st, out| {
            if !std::mem::replace(&mut st.hidden, true) {
                out.extend(self.close_segment(t, st, "visibility_hidden"));
            }
            true
        });
    }

    pub fn video_shown(&self, item_id: &str) {
        self.with_playing(item_id, |t, st, _| {
            if std::mem::replace(&mut st.hidden, false) && !st.paused {
                t.open_segment(st);
            }
            true
        });
    }

    pub fn video_finished(&self, item_id: &str) {
        self.with_playing(item_id, |t, st, out| {
            if !std::mem::replace(&mut st.finished, true) {
                let mut p = st.params.clone();
                p.remove("item_list_index");
                p.remove("is_visible");
                t.stamp(&mut p);
                out.push(("video_play_finish", p));
            }
            true
        });
    }

    pub fn video_slide(&self, next: bool, item_id: &str, author_id: &str, enter_method: &str) {
        if item_id.is_empty() {
            return;
        }
        self.track(|t| {
            let mut p = t.base();
            put!(p, { "enter_method": enter_method, "play_mode": "one_column", "group_id": item_id, "skipped_group_num": 0, "skipped_group_ids": "" });
            if !author_id.is_empty() {
                put!(p, { "author_id": author_id });
            }
            if next {
                put!(p, { "scroll_method": "manual_scroll" });
            }
            vec![(if next { "video_slide_up" } else { "video_slide_down" }, p)]
        });
    }

    pub fn set_window_state(&self, visible: bool, focused: bool) {
        let t = &mut *self.inner().tea.lock();
        let now = now_ms();
        if focused != t.focused {
            for st in t.playing.values_mut().filter(|s| s.seg_start != 0 && !s.paused) {
                if focused {
                    st.focus_since = now;
                } else if st.focus_since > 0 {
                    st.focus_acc += now - st.focus_since;
                    st.focus_since = 0;
                }
            }
        }
        (t.visible, t.focused) = (visible, focused);
    }
}
