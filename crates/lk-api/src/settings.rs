use crate::http::{FORM, SETTING, error_of, message_or, query, split, split_list, status_of};
use crate::json::{self, Json, enc};
use crate::parse::{parse_history_item, web_user};
use crate::{Api, Event};
use chrono::{Datelike, Local, NaiveDate};
use lk_lang::tr;
use lk_model::{AccountSettings, MutedWord, ScreenDay, Wellbeing};
use serde_json::{Value, json};

const FILTER_HEADER: [(&str, &str); 1] = [("X-KYFILTERING-CSRF", "1")];

fn today_number() -> i64 {
    Local::now().date_naive().signed_duration_since(NaiveDate::default()).num_days()
}

fn map_of(v: &Value) -> serde_json::Map<String, Value> {
    v.as_object().cloned().unwrap_or_default()
}

impl Api {
    pub fn fetch_account_settings(&self) {
        self.run(|api| async move {
            match api.account_settings().await {
                Ok(s) => api.emit(Event::AccountSettingsReceived(s)),
                Err(e) => api.emit(Event::AccountSettingsError(e)),
            }
        });
    }

    async fn account_settings(&self) -> lk_net::Result<AccountSettings> {
        let web = self.web();
        let user = json::object(&web.get(&web.unsigned_url("/api/user/settings/", &query!["enable_v2" => 1]), SETTING).await?);
        if !user.at("settings").is_object() {
            return Err(message_or(&user, || format!("status_code={}", status_of(&user, -1))));
        }
        let privacy = json::object(&web.get(&web.unsigned_url("/api/privacy/setting/restriction/v1", &[]), SETTING).await?);
        Ok(AccountSettings {
            private_account: user.at("settings").flag("privateAccount"),
            push: map_of(user.at("settings").at("pushSettings")),
            privacy: map_of(privacy.at("privacy_settings")),
            restriction: map_of(privacy.at("privacy_restriction").at("account")),
        })
    }

    pub fn set_privacy_setting(&self, field: &str, value: i32) {
        let field = field.to_owned();
        self.run(move |api| async move {
            let (web, path) = (api.web(), "/api/privacy/user/settings/update/v1");
            let q = query!["field" => field, "value" => value, "tt_csrf_token" => web.cookie("tt_csrf_token")];
            let (o, message) = split(web.account_post(path, &web.unsigned_url(path, &q), SETTING, FORM, Vec::new()).await);
            let privacy = map_of(o.at("privacy_settings"));
            api.emit(Event::PrivacySettingResult { field, value, ok: message.is_empty(), message, privacy });
        });
    }

    pub fn set_push_setting(&self, field: &str, value: i32) {
        let field = field.to_owned();
        self.run(move |api| async move {
            let (web, path) = (api.web(), "/api/user/set/settings/");
            let q = query!["field" => field, "value" => value, "from_page" => "setting"];
            let message = error_of(web.account_post(path, &web.unsigned_url(path, &q), SETTING, FORM, Vec::new()).await);
            api.emit(Event::PushSettingResult { field, value, ok: message.is_empty(), message });
        });
    }

    pub fn fetch_watch_history(&self, request: i32, cursor: &str, keyword: &str) {
        let filters = if keyword.is_empty() { json!({}) } else { json!({ "keyword": keyword }) };
        let offset = Local::now().offset().local_minus_utc();
        let mut q = query!["scene" => 1, "count" => 15, "timezone_offset" => offset, "filters" => enc(&json::compact(&filters))];
        if !cursor.is_empty() {
            q.push(("max_cursor", cursor.into()));
        }
        self.run(move |api| async move {
            let (o, mut error) = split(api.signed("GET", "/tiktok/watch/history/list/v1/", &q, SETTING).await);
            let status = o.int_or("status_code", -1);
            if error.is_empty() && status != 0 {
                error = message_or(&o, || tr!("código %1", status));
            }
            let times = o.list("aweme_watch_history");
            let list = o.list("aweme_list").iter().enumerate();
            let items = list.filter_map(|(i, a)| parse_history_item(a, times.get(i).unwrap_or(&Value::Null))).collect();
            let (cursor, more) = (o.any_text("min_cursor"), o.int("has_more") == 1);
            api.emit(Event::WatchHistoryReceived { request, items, cursor, more, error });
        });
    }

    pub fn fetch_screen_time(&self) {
        self.run(|api| async move {
            let count = 21 + Local::now().weekday().number_from_monday();
            let q = query!["count" => count, "date" => today_number()];
            let (o, error) = split_list(api.signed("GET", "/tiktok/v1/screen_time/list/", &q, SETTING).await);
            let days = o.list("time_usage").iter().map(|v| ScreenDay { day: v.int("day_usage"), night: v.int("night_usage") }).collect();
            api.emit(Event::ScreenTimeReceived { days, error });
        });
    }

    pub fn fetch_wellbeing(&self) {
        self.run(|api| async move {
            let q = query!["date" => today_number()];
            let (o, error) = split_list(api.signed("GET", "/tiktok/v1/compliance/guadig/settings/", &q, SETTING).await);
            if !error.is_empty() {
                return;
            }
            let dw = o.at("dw");
            let s = dw.at("sleep_time_settings");
            api.emit(Event::WellbeingReceived(Wellbeing {
                limit: if dw.int("screen_time_management_status") == 1 { dw.int("screen_time_management") } else { 0 },
                sleep_on: s.flag("sleep_reminder_enabled"),
                sleep_start: s.int_or("sleep_time_start_hour", 22) * 60 + s.int("sleep_time_start_minute"),
                sleep_end: s.int_or("sleep_time_end_hour", 6) * 60 + s.int("sleep_time_end_minute"),
                weekly: dw.int("screen_time_update") == 1,
            }));
        });
    }

    fn save_wellbeing(&self, what: &'static str, path: &'static str, body: String, json: bool) {
        self.run(move |api| async move {
            let error = error_of(api.post_body(path, body, json, &[]).await);
            api.emit(Event::WellbeingSaved { what: what.into(), ok: error.is_empty(), error });
        });
    }

    pub fn set_daily_limit(&self, minutes: i32) {
        let body = json!({
            "screen_time_management": minutes, "screen_time_management_status": i32::from(minutes > 0), "screen_time_management_type": 0,
            "screen_time_management_repeat_type": 1, "screen_time_management_week_settings": [],
        });
        self.save_wellbeing("limit", "/tiktok/v1/screen_time/settings/", json::compact(&body), true);
    }

    pub fn set_sleep_hours(&self, on: bool, start_minute: i32, end_minute: i32) {
        let body = json!({
            "sleep_time_settings": {
                "sleep_time_start_hour": start_minute / 60, "sleep_time_start_minute": start_minute % 60,
                "sleep_time_end_hour": end_minute / 60, "sleep_time_end_minute": end_minute % 60,
                "sleep_reminder_enabled": on, "sleep_time_ab_test_started": false, "skip_sleep_hours": false, "sleep_time_type": 2,
            },
            "user_real_timestamp": crate::now_ms() / 1000,
        });
        self.save_wellbeing("sleep", "/tiktok/v1/night_screen_time/settings/", json::compact(&body), true);
    }

    pub fn set_weekly_report(&self, on: bool) {
        let value = format!(r#"[{{"event_type":4,"event_value":"{}"}}]"#, i32::from(on));
        self.save_wellbeing("weekly", "/aweme/v1/minor/user/set/settings/", format!("settings={}", enc(&value)), false);
    }

    pub fn fetch_muted_words(&self) {
        self.run(|api| async move {
            let (o, error) = split_list(api.signed("GET", "/tiktok/v1/mute/query", &query!["count" => 200, "cursor" => 0], SETTING).await);
            let scenes = |w: &Value| w.list("scenes").iter().map(|s| json::any_num(s) as i32).collect();
            let words = o.list("word_list").iter().map(|w| MutedWord { text: w.text("text"), scenes: scenes(w) }).collect();
            api.emit(Event::MutedWordsReceived { words, error });
        });
    }

    fn save_muted_word(&self, text: &str, added: bool, path: &'static str, body: String) {
        let text = text.to_owned();
        self.run(move |api| async move {
            let error = error_of(api.post_body(path, body, added, &FILTER_HEADER).await);
            api.emit(Event::MutedWordSaved { text, added, ok: error.is_empty(), error });
        });
    }

    pub fn add_muted_word(&self, text: &str, scenes: &[i32]) {
        let body = json!({ "mute_words": [{ "text": text, "scenes": scenes }] });
        self.save_muted_word(text, true, "/tiktok/v1/mute/create/multi", json::compact(&body));
    }

    pub fn remove_muted_word(&self, text: &str) {
        self.save_muted_word(text, false, "/tiktok/v1/mute/delete", format!("text={}", enc(text)));
    }

    pub fn fetch_blocked(&self, offset: i32) {
        self.run(move |api| async move {
            let (o, error) =
                split_list(api.signed("GET", "/api/block/user_list/", &query!["count" => 20, "offset" => offset], SETTING).await);
            let users = o.list("userList").iter().map(|v| web_user(v.at("user"))).filter(|u| !u.uid.is_empty()).collect();
            api.emit(Event::BlockedReceived { users, next_offset: o.any_num("offset") as i32, more: o.flag("hasMore"), error });
        });
    }

    pub fn set_user_blocked(&self, uid: &str, blocked: bool) {
        let uid = uid.to_owned();
        self.run(move |api| async move {
            let error = error_of(api.web().block_user(&uid, blocked).await);
            api.emit(Event::UserBlockResult { uid, blocked, ok: error.is_empty(), error });
        });
    }
}
