use crate::http::{HOME, NO_SESSION, query, split, status_of};
use crate::json::Json;
use crate::parse::parse_item;
use crate::{Api, Event, now_ms};
use lk_model::Item;
use serde_json::Value;
use std::collections::HashMap;
use std::time::Duration;

const REPEAT_MS: i64 = 10 * 60_000;
const PAUSE_MS: i64 = 5 * 60_000;
const BATCH: usize = 30;

#[derive(Default)]
pub(crate) struct Asked {
    queue: Vec<String>,
    at: HashMap<String, i64>,
    pause: i64,
    waiting: bool,
}

impl Api {
    pub fn ask_stories(&self, user_id: &str) {
        let now = now_ms();
        {
            let mut s = self.state();
            let alive = s.has_session;
            let a = &mut s.stories;
            if !alive || now < a.pause || now - a.at.get(user_id).copied().unwrap_or(0) < REPEAT_MS {
                return;
            }
            a.at.insert(user_id.into(), now);
            a.queue.push(user_id.into());
            if std::mem::replace(&mut a.waiting, true) {
                return;
            }
        }
        self.send_story_ask(700);
    }

    fn send_story_ask(&self, delay: u64) {
        self.run(move |api| async move {
            let mut delay = delay;
            loop {
                tokio::time::sleep(Duration::from_millis(delay)).await;
                delay = 1500;
                let ids: Vec<String> = {
                    let a = &mut api.state().stories;
                    a.waiting = false;
                    let n = a.queue.len().min(BATCH);
                    a.queue.drain(..n).collect()
                };
                if ids.is_empty() {
                    return;
                }
                let (obj, err) =
                    split(api.signed("GET", "/api/story/user/story_list/", &query!["authorIds" => ids.join("%2C")], HOME).await);
                if !err.is_empty() || status_of(&obj, -1) != 0 {
                    let a = &mut api.state().stories;
                    a.pause = now_ms() + PAUSE_MS;
                    let left = std::mem::take(&mut a.queue);
                    a.at.retain(|id, _| !ids.contains(id) && !left.contains(id));
                    return;
                }
                let mut found: HashMap<String, Vec<String>> = ids.into_iter().map(|id| (id, Vec::new())).collect();
                for o in obj.list("storyIdListStructs") {
                    let stories = o.list("storyIds").iter().map(|s| s.as_str().unwrap_or_default().to_owned()).collect();
                    found.insert(o.text("authorId"), stories);
                }
                api.emit(Event::StoriesKnown(found));
                let a = &mut api.state().stories;
                if a.queue.is_empty() || std::mem::replace(&mut a.waiting, true) {
                    return;
                }
            }
        });
    }

    pub fn fetch_stories(&self, user_id: &str) {
        let user_id = user_id.to_owned();
        if user_id.is_empty() || !self.has_session() {
            return self.emit(Event::StoriesReceived { user_id, items: Vec::new(), error: lk_lang::text(NO_SESSION).into() });
        }
        self.run(move |api| async move {
            let mut got: Vec<Item> = Vec::new();
            let mut cursor = "0".to_owned();
            let mut error = String::new();
            for _ in 0..6 {
                let q = query!["authorId" => user_id, "count" => 20, "cursor" => cursor, "loadBackward" => false];
                let obj: Value;
                (obj, error) = split(api.signed("GET", "/api/story/item_list/", &q, HOME).await);
                let status = status_of(&obj, -1);
                if error.is_empty() && status != 0 {
                    error = format!("statusCode={status}");
                }
                for item in obj.list("itemList").iter().filter_map(|v| parse_item(v, false)) {
                    if got.iter().all(|g| g.id != item.id) {
                        got.push(item);
                    }
                }
                let next = obj.text("MaxCursor");
                if !error.is_empty() || !obj.flag("HasMoreAfter") || next.is_empty() || next == cursor {
                    break;
                }
                cursor = next;
            }
            if !got.is_empty() {
                error.clear();
            }
            api.emit(Event::StoriesReceived { user_id, items: got, error });
        });
    }
}
