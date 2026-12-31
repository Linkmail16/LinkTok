use crate::http::{CLIENT_AB, HOME, NO_SESSION, Query, query, split, status_of};
use crate::json::{self, Json, enc};
use crate::parse::{parse_item, parse_items};
use crate::{Api, Event, now_ms};
use chrono::{Datelike, Timelike};
use lk_lang::tr;
use lk_model::{ExploreTab, ExploreTopic, User};
use serde_json::Value;

const EXPLORE: &str = "https://www.tiktok.com/explore";
const TRENDING: i32 = 125;
const LOCAL: i32 = 124;

#[derive(Clone)]
pub(crate) struct ListCursor {
    cursor: String,
    viewed: String,
    unviewed: String,
    level: i32,
}

impl Default for ListCursor {
    fn default() -> Self {
        Self { cursor: "0".into(), viewed: "0".into(), unviewed: "0".into(), level: 1 }
    }
}

fn failure(obj: &Value, err: String) -> Option<String> {
    let status = status_of(obj, -1);
    if err.is_empty() && status != 0 { Some(format!("statusCode={status}")) } else { Some(err).filter(|e| !e.is_empty()) }
}

fn category_name(kind: i32) -> Option<&'static str> {
    Some(match kind {
        120 => "Todo",
        101 => "Espectáculos",
        104 => "Comedia",
        100 => "Animes y cómics",
        103 => "Juegos",
        105 => "Vida cotidiana",
        112 => "Deportes",
        116 => "Educación",
        111 => "Comida",
        114 => "Sociedad",
        107 => "Relaciones",
        102 => "Cuidados de belleza",
        113 => "Animales",
        115 => "Autos",
        106 => "Familia",
        109 => "Moda",
        118 => "Tecnología",
        108 => "Drama",
        117 => "Salud y ejercicio",
        119 => "Canto y baile",
        110 => "Lipsync",
        _ => return None,
    })
}

impl Api {
    pub fn fetch_feed(&self, cursor: i32) {
        let (first, pulls) = {
            let mut s = self.state();
            if !s.has_session {
                drop(s);
                return self.emit(Event::FeedError(lk_lang::text(NO_SESSION).into()));
            }
            let first = cursor == 0 || s.feed_pulls == 0;
            s.feed_pulls += 1;
            (first, s.feed_pulls)
        };
        self.run(move |api| async move {
            let web = api.web();
            let path = "/api/recommend/item_list/";
            let r = if web.captured().is_empty() {
                web.signed_json("GET", path, &api.feed_query(first, pulls), HOME).await
            } else {
                let url = format!("https://www.tiktok.com{path}?{}&msToken={}", web.captured(), web.ms_token());
                let url = lk_net::sign::sign_url(&url, lk_net::USER_AGENT, Default::default()).url;
                web.get(&url, HOME).await.map(|b| json::object(&b))
            };
            let obj = match r {
                Ok(o) => o,
                Err(e) => return api.emit(Event::FeedError(e)),
            };
            if obj.int_or("statusCode", -1) != 0 {
                return api.emit(Event::FeedError(format!("TikTok statusCode={}", obj.int("statusCode"))));
            }
            api.emit(Event::FeedReceived {
                items: api.feed_items(obj.list("itemList")),
                next_cursor: obj.num("cursor").to_string(),
                has_more: obj.flag("hasMore"),
            });
        });
    }

    fn feed_query(&self, first: bool, pulls: i32) -> Query<'static> {
        let now = chrono::Local::now();
        let s = self.state();
        query![
            "clientABVersions" => CLIENT_AB,
            "count" => if first { 6 } else { 14 },
            "coverFormat" => 2,
            "cpu_core_number" => 12,
            "dark_mode" => false,
            "day_of_week" => now.weekday().num_days_from_sunday(),
            "device_score" => "8.72",
            "device_type" => "web_h265",
            "enable_cache" => false,
            "from_page" => "fyp",
            "referer" => enc(HOME),
            "root_referer" => enc(HOME),
            "user_is_login" => "<omit>",
            "history_len" => (2 + pulls).min(50),
            "isNonPersonalized" => false,
            "is_new_user" => false,
            "itemID" => "",
            "language" => lk_lang::server(),
            "launch_mode" => "direct",
            "network" => 10,
            "pullType" => if first { 1 } else { 2 },
            "showAboutThisAd" => true,
            "showAds" => false,
            "store_region" => self.web().region(),
            "time_of_day" => now.hour(),
            "video_encoding" => "mp4",
            "vv_count" => s.vv_count,
            "vv_count_fyp" => s.vv_count_fyp,
            "watchLiveLastTime" => if s.last_live_watch > 0 { s.last_live_watch.to_string() } else { String::new() },
            "window_height" => s.window.1,
            "window_width" => s.window.0,
        ]
    }

    pub fn fetch_list_feed(&self, kind: &str, first: bool) {
        let kind = kind.to_owned();
        let friends = kind == "friends";
        let c = {
            let mut s = self.state();
            if !s.has_session {
                drop(s);
                return self.emit(Event::ListFeedError { kind, message: lk_lang::text(NO_SESSION).into() });
            }
            let c = s.list_cursors.entry(kind.clone()).or_default();
            if first {
                *c = ListCursor::default();
            }
            c.clone()
        };
        let mut q = query![
            "clientABVersions" => CLIENT_AB, "count" => 9, "coverFormat" => 2, "from_page" => if friends { "friend" } else { "following" },
            "isNonPersonalized" => false, "isResetCounterUsed" => true, "language" => lk_lang::server(), "level" => c.level,
            "pullType" => if first { 1 } else { 2 }, "root_referer" => "",
        ];
        if friends {
            q.extend(query!["unviewedCursor" => c.unviewed, "viewedCursor" => c.viewed]);
        } else {
            q.push(("cursor", c.cursor));
        }
        let (path, referer) = if friends {
            ("/api/friends/item_list/", "https://www.tiktok.com/friends")
        } else {
            ("/api/following/item_list/", "https://www.tiktok.com/following")
        };
        self.run(move |api| async move {
            let (obj, err) = split(api.signed("GET", path, &q, referer).await);
            if let Some(message) = failure(&obj, err) {
                return api.emit(Event::ListFeedError { kind, message });
            }
            {
                let mut s = api.state();
                let now = s.list_cursors.entry(kind.clone()).or_default();
                for (key, field) in [("cursor", &mut now.cursor), ("viewedCursor", &mut now.viewed), ("unviewedCursor", &mut now.unviewed)]
                {
                    let v = obj.any_text(key);
                    if !v.is_empty() {
                        *field = v;
                    }
                }
                now.level = obj.int_or("level", now.level);
            }
            api.emit(Event::ListFeedReceived {
                kind,
                items: api.wanted(parse_items(obj.list("itemList"), false)),
                has_more: obj.flag("hasMore"),
            });
        });
    }

    pub fn fetch_explore_tabs(&self) {
        self.run(|api| async move {
            let (obj, _) = split(api.signed("GET", "/api/explore/category_list/", &query!["isNonPersonalized" => false], EXPLORE).await);
            let tab = |kind: i32, label: &str| ExploreTab { kind, label: label.into() };
            let mut tabs = vec![tab(120, "Todo"), tab(TRENDING, "En tendencia")];
            for c in obj.list("categoryList") {
                let kind = c.int("type");
                if kind != 120 {
                    tabs.push(tab(kind, category_name(kind).unwrap_or(c.str_or("name", ""))));
                }
            }
            api.emit(Event::ExploreTabs(tabs.clone()));
            let q = query!["from_page" => "", "language" => lk_lang::server(), "limit" => 5, "root_referer" => ""];
            let (r, _) = split(api.signed("GET", "/api/explore/local/regions/", &q, EXPLORE).await);
            let name = r.at("current_location").str_or("name", "");
            if !name.is_empty() {
                tabs.insert(2, tab(LOCAL, name));
                api.emit(Event::ExploreTabs(tabs));
            }
        });
    }

    pub fn fetch_explore(&self, category: i32, first: bool, hero: bool) {
        if !self.has_session() {
            return self.emit(Event::ExploreError { category, hero, message: lk_lang::text(NO_SESSION).into() });
        }
        let trending = category == TRENDING;
        let count = match (hero, trending) {
            (true, true) => 5,
            (true, false) => 10,
            (false, true) => 12,
            (false, false) => 8,
        };
        let mut q = query![
            "categoryType" => category, "clientABVersions" => CLIENT_AB, "count" => count, "from_page" => "", "is_new_user" => false,
            "language" => lk_lang::server(), "pullType" => if first { 1 } else { 2 }, "root_referer" => "", "store_region" => self.web().region(), "video_encoding" => "mp4",
        ];
        q.extend(if hero || trending { query!["is_boost_horizontal" => hero] } else { query!["enable_cache" => false] });
        if category == LOCAL {
            q.extend(query!["isNonPersonalized" => true]);
        }
        self.run(move |api| async move {
            let (obj, err) = split(api.signed("GET", "/api/explore/item_list/", &q, EXPLORE).await);
            if let Some(message) = failure(&obj, err) {
                return api.emit(Event::ExploreError { category, hero, message });
            }
            let topics = obj
                .list("trending_topics")
                .iter()
                .map(|t| ExploreTopic { title: t.text("trending_short_title"), videos: api.feed_items(t.list("itemList")) })
                .filter(|t| !t.videos.is_empty())
                .collect();
            let items = api.feed_items(obj.list("itemList"));
            api.emit(Event::ExploreReceived { category, hero, items, has_more: obj.flag("hasMore"), topics });
        });
    }

    pub fn fetch_story_users(&self) {
        if !self.has_session() {
            return;
        }
        self.run(|api| async move {
            let q = query!["count" => 10, "cursor" => 0, "from_page" => "following", "isNonPersonalized" => false, "root_referer" => "", "storyFeedScene" => 3];
            let Ok(obj) = api.signed("GET", "/api/story/user_list/", &q, "https://www.tiktok.com/following").await else { return };
            let users = obj.list("storyUsers").iter().map(|v| crate::parse::web_user(v.at("user"))).filter(|u| !u.uid.is_empty());
            api.emit(Event::StoryUsersReceived(users.collect::<Vec<User>>()));
        });
    }

    pub fn note_video_view(&self, fyp: bool) {
        let (all, fyp) = {
            let mut s = self.state();
            s.vv_count += 1;
            s.vv_count_fyp += i64::from(fyp);
            (s.vv_count, s.vv_count_fyp)
        };
        self.prefs().set("feed/vv_count", all);
        self.prefs().set("feed/vv_count_fyp", fyp);
    }

    pub fn note_live_watched(&self) {
        let now = now_ms();
        self.state().last_live_watch = now;
        self.prefs().set("feed/watch_live_last", now);
    }

    pub fn set_window_size(&self, w: i32, h: i32) {
        let mut s = self.state();
        if w > 0 {
            s.window.0 = w;
        }
        if h > 0 {
            s.window.1 = h;
        }
    }

    pub async fn item(&self, item_id: &str) -> Result<lk_model::Item, String> {
        let q = query!["coverFormat" => 2, "itemId" => item_id, "language" => lk_lang::server(), "video_encoding" => "mp4"];
        let obj = self.get_json("/api/item/detail/", &q, HOME).await?;
        match status_of(&obj, -1) {
            0 => parse_item(obj.at("itemInfo").at("itemStruct"), false).ok_or_else(|| tr!("Video no disponible").into()),
            _ => Err(tr!("Video no disponible").into()),
        }
    }

    pub fn fetch_item_detail(&self, item_id: &str) {
        let item_id = item_id.to_owned();
        if !self.has_session() {
            return self.emit(Event::ItemDetailError { item_id, message: lk_lang::text(NO_SESSION).into() });
        }
        self.run(move |api| async move {
            let fail = |message: String| {
                api.emit(Event::ItemError(message.clone()));
                api.emit(Event::ItemDetailError { item_id: item_id.clone(), message });
            };
            let encoding = std::env::var("LK_ITEM_ENCODING").unwrap_or_else(|_| "mp4".into());
            let mut q = query!["coverFormat" => 2, "itemId" => item_id, "language" => lk_lang::server()];
            if encoding != "none" {
                q.push(("video_encoding", encoding));
            }
            let obj = match api.get_json("/api/item/detail/", &q, HOME).await {
                Ok(o) => o,
                Err(e) => return fail(e),
            };
            match status_of(&obj, -1) {
                0 => {}
                10204 | 10216 => return fail(tr!("Video no disponible").into()),
                status => return fail(format!("statusCode={status}")),
            }
            let raw = obj.at("itemInfo").at("itemStruct");
            api.emit(Event::ItemReceived(raw.clone()));
            api.emit(match parse_item(raw, false) {
                Some(item) => Event::ItemDetailReceived { item_id: item_id.clone(), item: item.into() },
                None => Event::ItemDetailError { item_id: item_id.clone(), message: tr!("Video no disponible").into() },
            });
        });
    }

    async fn commit(&self, path: &str, q: &[(&str, String)]) -> bool {
        self.signed("POST", path, q, HOME).await.is_ok_and(|o| o.int_or("status_code", -1) == 0)
    }

    pub fn set_like(&self, item_id: &str, liked: bool) {
        let item_id = item_id.to_owned();
        self.run(move |api| async move {
            let ok = api.commit("/api/commit/item/digg/", &query!["aweme_id" => item_id, "type" => i32::from(liked)]).await;
            api.emit(Event::LikeResult { item_id, liked, ok });
        });
    }

    pub fn dislike_video(&self, item_id: &str, author_id: &str) {
        let (item_id, author) = (item_id.to_owned(), author_id.to_owned());
        self.run(move |api| async move {
            let ok = api.commit("/api/dislike/item/", &query!["item_author_id" => author, "item_id" => item_id]).await;
            api.emit(Event::DislikeResult { item_id, ok });
        });
    }

    pub fn set_save(&self, item_id: &str, sec_uid: &str, saved: bool) {
        let (item_id, sec_uid) = (item_id.to_owned(), enc(sec_uid));
        self.run(move |api| async move {
            let q = query!["action" => if saved { 1 } else { 2 }, "itemId" => item_id, "secUid" => sec_uid];
            let ok = api.commit("/api/item/collect/", &q).await;
            api.emit(Event::SaveResult { item_id, saved, ok });
        });
    }

    pub fn set_repost(&self, item_id: &str, reposted: bool) {
        let item_id = item_id.to_owned();
        self.run(move |api| async move {
            let path = if reposted { "/tiktok/v1/upvote/publish" } else { "/tiktok/v1/upvote/delete" };
            let error = api.sec_post(path, &query!["item_id" => item_id], HOME).await.err().map(|e| e.1);
            api.emit(Event::RepostResult { item_id, reposted, ok: error.is_none(), error: error.unwrap_or_default() });
        });
    }
}
