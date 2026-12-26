use crate::http::{NO_SESSION, query};
use crate::json::{self, Json, enc};
use crate::parse::parse_notice;
use crate::{Api, Event};
use serde_json::json;

const PAGE: &str = "https://www.tiktok.com/activity";

impl Api {
    pub fn fetch_notice_count(&self) {
        self.run(|api| async move {
            let Ok(obj) = api.get_json("/api/inbox/notice_count/", &[], PAGE).await else { return };
            let counts = obj.list("notice_count").iter().map(|c| (c.int("group"), c.int("count")));
            api.emit(Event::NoticeCountReceived(counts.filter(|c| c.0 != 5).collect()));
        });
    }

    pub fn fetch_notifications(&self, group: i32, max_time: i64, min_time: i64, mark_read: bool, tag: &str) {
        let tag = tag.to_owned();
        if !self.has_session() {
            return self.emit(Event::NotificationsError { group, tag, message: lk_lang::text(NO_SESSION).into() });
        }
        self.run(move |api| async move {
            let list =
                json!([{ "count": 20, "is_mark_read": i32::from(mark_read), "group": group, "max_time": max_time, "min_time": min_time }]);
            let path = if group == 661 { "/api/inbox/notice_list/" } else { "/api/notice/multi/" };
            let obj = match api.get_json(path, &query!["group_list" => enc(&json::compact(&list))], PAGE).await {
                Ok(o) => o,
                Err(message) => return api.emit(Event::NotificationsError { group, tag, message }),
            };
            if obj.int("status_code") != 0 {
                return api.emit(Event::NotificationsError { group, tag, message: obj.text("status_msg") });
            }
            let Some(nl) = obj.list("notice_lists").first() else {
                return api.emit(Event::NotificationsReceived { group, tag, items: Vec::new(), has_more: false, max_time: 0 });
            };
            let raw = Some(nl.list("notice_list_v2")).filter(|l| !l.is_empty()).unwrap_or(nl.list("notice_list"));
            let items = raw.iter().map(parse_notice).collect();
            api.emit(Event::NotificationsReceived { group, tag, items, has_more: nl.int("has_more") == 1, max_time: nl.num("max_time") });
        });
    }
}
