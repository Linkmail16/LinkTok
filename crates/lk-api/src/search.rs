use crate::http::{CLIENT_AB, HOME, NO_SESSION, Query, message_or, query};
use crate::json::{self, Json, enc};
use crate::parse::{parse_items, parse_search_user};
use crate::{Api, Event, now_ms};
use lk_model::{GuideWord, SearchResults, UserEntry, live_room};
use regex::Regex;
use serde_json::{Value, json};
use std::collections::HashSet;
use std::sync::LazyLock;

const WEB_SEARCH_CODE: &str = r#"{"tiktok":{"client_params_x":{"search_engine":{"ies_mt_user_live_video_card_use_libra":1,"mt_search_general_user_live_card":1}},"search_server":{}}}"#;

fn user_blocks(obj: &Value) -> impl Iterator<Item = &Value> {
    obj.list("data").iter().filter(|e| e.int("type") == 4)
}

fn search_page(tab: &str, keyword: &str) -> String {
    format!("https://www.tiktok.com/search{tab}?q={keyword}")
}

impl Api {
    fn search_query(&self, keyword: &str, offset: i32) -> Query<'static> {
        let web = self.web();
        let captured = web.captured().split('&').find_map(|p| p.strip_prefix("clientABVersions="));
        query![
            "client_ab_versions" => captured.unwrap_or(CLIENT_AB),
            "count" => 12,
            "cursor" => offset,
            "from_page" => "search",
            "is_non_personalized_search" => 0,
            "keyword" => keyword,
            "offset" => offset,
            "referer" => enc(HOME),
            "root_referer" => enc(HOME),
            "web_search_code" => enc(WEB_SEARCH_CODE),
        ]
    }

    pub fn fetch_search(&self, keyword: &str, kind: &str, offset: i32, search_id: &str) {
        let (keyword, kind) = (keyword.to_owned(), kind.to_owned());
        if !self.has_session() {
            return self.emit(Event::SearchError { keyword, kind, message: lk_lang::text(NO_SESSION).into() });
        }
        let kw = enc(&keyword);
        let mut q = self.search_query(&kw, offset);
        if kind != "users" {
            q.push(("device_type", "web_h264".into()));
        }
        if !search_id.is_empty() {
            q.push(("search_id", search_id.into()));
        }
        let (path, tab) = match kind.as_str() {
            "users" => ("/api/search/user/full/", "/user"),
            "item" => ("/api/search/item/full/", "/video"),
            "photo" => ("/api/search/photo/full/", "/photo"),
            "live" => ("/api/search/live/full/", "/live"),
            _ => ("/api/search/general/full/", ""),
        };
        self.run(move |api| async move {
            let page = format!("{}&t={}", search_page(tab, &kw), now_ms());
            let obj = match api.get_json(path, &q, &page).await {
                Ok(o) => o,
                Err(e) if kind == "users" && offset == 0 && e == lk_lang::text(lk_net::web::REJECTED) => {
                    return api.search_users_fallback(keyword).await;
                }
                Err(message) => return api.emit(Event::SearchError { keyword, kind, message }),
            };
            let status = obj.int("status_code");
            if status != 0 {
                let message = message_or(&obj, || format!("status_code={status}"));
                return api.emit(Event::SearchError { keyword, kind, message });
            }
            let results = match kind.as_str() {
                "users" => {
                    SearchResults::Users(obj.list("user_list").iter().filter_map(|u| parse_search_user(u.at("user_info"))).collect())
                }
                "item" | "photo" => SearchResults::Videos(parse_items(obj.list("item_list"), false)),
                "live" => {
                    let raw = obj.list("data").iter().map(|v| json::object(v.at("live_info").str_or("raw_data", "").as_bytes()));
                    SearchResults::Live(
                        raw.map(|r| live_room::from_json(&r)).filter(|r| !r.id.is_empty() && !r.streams.is_empty()).collect(),
                    )
                }
                _ => {
                    if offset == 0 {
                        let block = user_blocks(&obj).next();
                        let user = block.and_then(|b| b.list("user_list").iter().find_map(|u| parse_search_user(u.at("user_info"))));
                        api.emit(Event::SearchTopUser { keyword: keyword.clone(), user });
                    }
                    let videos = obj.list("data").iter().filter(|e| e.int("type") == 1 && e.has("item"));
                    SearchResults::Videos(videos.filter_map(|e| crate::parse_item(e.at("item"), false)).collect())
                }
            };
            let mut search_id = obj.at("log_pb").text("impr_id");
            if search_id.is_empty() {
                search_id = obj.text("rid");
            }
            let (next_cursor, has_more) = (obj.int("cursor"), obj.int("has_more") == 1);
            api.emit(Event::SearchReceived { keyword, kind, results, next_cursor, has_more, search_id });
        });
    }

    async fn search_users_fallback(&self, keyword: String) {
        static HANDLE: LazyLock<Regex> = LazyLock::new(|| Regex::new("^[A-Za-z0-9_.]{2,24}$").unwrap());
        let kw = enc(&keyword);
        let general = async {
            let mut q = self.search_query(&kw, 0);
            q.push(("language", lk_lang::server().into()));
            let page = format!("{}&t={}", search_page("", &kw), now_ms());
            let obj = self.get_json("/api/search/general/full/", &q, &page).await.unwrap_or_default();
            let found = user_blocks(&obj).flat_map(|b| b.list("user_list")).filter_map(|u| parse_search_user(u.at("user_info")));
            found.collect::<Vec<UserEntry>>()
        };
        let typed = Some(keyword.trim()).map(|k| k.strip_prefix('@').unwrap_or(k)).filter(|k| HANDLE.is_match(k)).map(str::to_owned);
        let (general, suggested) = tokio::join!(general, self.suggest(&kw));
        let accounts = suggested.iter().filter(|s| s.str_or("sug_type", "") == "account").take(6).map(|s| s.text("content"));
        let known: HashSet<String> = general.iter().map(|u| u.user.username.to_lowercase()).collect();
        let mut seen = HashSet::new();
        let mut names: Vec<String> =
            typed.clone().into_iter().chain(accounts).filter(|n| !n.is_empty() && seen.insert(n.to_lowercase())).collect();
        names.retain(|n| typed.as_ref() == Some(n) || !known.contains(&n.to_lowercase()));
        let profiles = futures_util::future::join_all(names.iter().map(|n| self.profile_via_api(n, ""))).await;
        let (mut exact, mut others) = (Vec::new(), Vec::new());
        for (name, p) in names.iter().zip(profiles) {
            let Some(mut p) = p.ok().filter(|p| !p.user.username.is_empty()) else { continue };
            if !p.avatar_thumb.is_empty() {
                p.user.avatar = p.avatar_thumb;
            }
            let entry = UserEntry { user: p.user, private: p.private, signature: p.signature, followers: p.followers, likes: None };
            if typed.as_ref() == Some(name) { &mut exact } else { &mut others }.push(entry);
        }
        let mut seen = HashSet::new();
        let results: Vec<UserEntry> =
            exact.into_iter().chain(general).chain(others).filter(|u| seen.insert(u.user.username.to_lowercase())).collect();
        let kind = "users".to_owned();
        self.emit(if results.is_empty() {
            Event::SearchError { keyword, kind, message: lk_lang::tr!("No se encontraron cuentas").into() }
        } else {
            let next_cursor = results.len() as i32;
            Event::SearchReceived {
                keyword,
                kind,
                results: SearchResults::Users(results),
                next_cursor,
                has_more: false,
                search_id: String::new(),
            }
        });
    }

    async fn suggest(&self, kw: &str) -> Vec<Value> {
        let q = query!["from_page" => "search", "keyword" => kw, "root_referer" => ""];
        let obj = self.get_json("/api/search/general/preview/", &q, &search_page("", kw)).await.unwrap_or_default();
        obj.list("sug_list").to_vec()
    }

    pub fn fetch_suggestions(&self, keyword: &str) {
        if !self.has_session() || keyword.trim().is_empty() {
            return;
        }
        let keyword = keyword.to_owned();
        self.run(move |api| async move {
            let kw = enc(&keyword);
            let q = query!["from_page" => "search", "keyword" => kw, "root_referer" => ""];
            let Ok(obj) = api.get_json("/api/search/general/preview/", &q, &search_page("", &kw)).await else { return };
            let suggestions = obj.list("sug_list").iter().map(|s| s.text("content")).collect();
            api.emit(Event::SuggestionsReceived { keyword, suggestions });
        });
    }

    pub fn fetch_search_guide(&self, history: &[String]) {
        if !self.has_session() {
            return;
        }
        let list = json::compact(&json!(history.iter().take(10).collect::<Vec<_>>()));
        let q = query!["count" => 10, "history_list_v2" => enc(&enc(&list)), "req_source" => "web_blank_page"];
        self.run(move |api| async move {
            let Ok(obj) = api.get_json("/api/search/suggest/guide/", &q, HOME).await else { return };
            let words = obj.list("data").iter().filter(|o| !o.str_or("word", "").is_empty()).map(|o| GuideWord {
                word: o.text("word"),
                group_id: o.text("group_id"),
                hot: o.str_or("word_type", "") == "2",
            });
            api.emit(Event::SearchGuideReceived(words.collect()));
        });
    }
}
