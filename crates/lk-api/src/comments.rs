use crate::http::{HOME, NO_SESSION, SETTING, message_or, query, split};
use crate::json::{self, Json, enc};
use crate::parse::{parse_comment, parse_comments, parse_history_comment, pick_image, web_user};
use crate::{Api, Event};
use lk_lang::tr;
use lk_model::{Mention, User};
use serde_json::{Value, json};

fn video_page(item_id: &str) -> String {
    format!("https://www.tiktok.com/video/{item_id}")
}

fn has_more(o: &Value) -> bool {
    o.int("has_more") == 1 || o.flag("has_more")
}

impl Api {
    pub fn fetch_comments(&self, item_id: &str, cursor: i32, first: &str) {
        let item_id = item_id.to_owned();
        if !self.has_session() {
            return self.emit(Event::CommentsError { item_id, message: lk_lang::text(NO_SESSION).into() });
        }
        let mut q = query!["aweme_id" => item_id, "count" => 20, "cursor" => cursor];
        if !first.is_empty() {
            q.push(("insert_ids", first.into()));
        }
        self.run(move |api| async move {
            let obj = match api.signed("GET", "/api/comment/list/", &q, &video_page(&item_id)).await {
                Ok(o) => o,
                Err(message) => return api.emit(Event::CommentsError { item_id, message }),
            };
            if obj.int_or("status_code", -1) != 0 {
                let message = format!("TikTok status_code={} {}", obj.int("status_code"), obj.str_or("status_msg", ""));
                return api.emit(Event::CommentsError { item_id, message });
            }
            let comments = parse_comments(obj.list("comments"));
            api.emit(Event::CommentsReceived { item_id, comments, next_cursor: obj.num("cursor") as i32, has_more: has_more(&obj) });
        });
    }

    pub fn fetch_replies(&self, item_id: &str, comment_id: &str, cursor: i32, count: i32) {
        let (item_id, comment_id) = (item_id.to_owned(), comment_id.to_owned());
        if !self.has_session() {
            return self.emit(Event::RepliesError { comment_id, message: lk_lang::text(NO_SESSION).into() });
        }
        self.run(move |api| async move {
            let q = query!["comment_id" => comment_id, "count" => count, "cursor" => cursor, "item_id" => item_id, "root_referer" => ""];
            let obj = match api.signed("GET", "/api/comment/list/reply/", &q, &video_page(&item_id)).await {
                Ok(o) => o,
                Err(message) => return api.emit(Event::RepliesError { comment_id, message }),
            };
            if obj.int_or("status_code", -1) != 0 {
                return api.emit(Event::RepliesError { comment_id, message: format!("status_code={}", obj.int("status_code")) });
            }
            let replies = parse_comments(obj.list("comments"));
            api.emit(Event::RepliesReceived { comment_id, replies, next_cursor: obj.num("cursor") as i32, has_more: has_more(&obj) });
        });
    }

    pub fn post_comment(&self, item_id: &str, text: &str, mentions: &[Mention], reply_id: &str, reply_to_reply_id: &str) {
        self.post_comment_with(item_id, text, mentions, reply_id, reply_to_reply_id, async { Ok(None) });
    }

    pub fn post_comment_with(
        &self,
        item_id: &str,
        text: &str,
        mentions: &[Mention],
        reply_id: &str,
        reply_to_reply_id: &str,
        media: impl Future<Output = lk_net::Result<Option<(&'static str, Value)>>> + Send + 'static,
    ) {
        let item_id = item_id.to_owned();
        if !self.has_session() {
            return self.emit(Event::CommentPostError { item_id, message: lk_lang::text(NO_SESSION).into() });
        }
        let extra: Value = mentions.iter().map(|m| json!({ "user_id": m.uid, "type": 0, "start": m.start, "end": m.end })).collect();
        let mut q = query!["aweme_id" => item_id, "text" => enc(text), "text_extra" => enc(&json::compact(&extra))];
        if !reply_id.is_empty() {
            let inner = if reply_to_reply_id.is_empty() { "0" } else { reply_to_reply_id };
            q.extend(query!["reply_id" => reply_id, "reply_to_reply_id" => inner]);
        }
        self.run(move |api| async move {
            match media.await {
                Ok(Some((field, value))) => q.push((field, enc(&json::compact(&value)))),
                Ok(None) => {}
                Err(message) => return api.emit(Event::CommentPostError { item_id, message }),
            }
            api.emit(match api.sec_post("/api/comment/publish/", &q, &video_page(&item_id)).await {
                Ok(o) => Event::CommentPosted { item_id, comment: parse_comment(o.at("comment")).into() },
                Err((_, message)) => Event::CommentPostError { item_id, message },
            });
        });
    }

    pub fn like_comment(&self, item_id: &str, cid: &str, liked: bool) {
        let (page, cid) = (video_page(item_id), cid.to_owned());
        let q = query!["aweme_id" => item_id, "channel_id" => 0, "cid" => cid, "digg_type" => i32::from(liked)];
        self.run(move |api| async move {
            let error = api.sec_post("/api/comment/digg/", &q, &page).await.err().map(|e| e.1).unwrap_or_default();
            api.emit(Event::CommentLikeResult { cid, liked, ok: error.is_empty(), error });
        });
    }

    pub fn delete_comment(&self, item_id: &str, cid: &str) {
        let (page, cid) = (video_page(item_id), cid.to_owned());
        self.run(move |api| async move {
            let error = api.sec_post("/api/comment/delete/", &query!["cid" => cid], &page).await.err().map(|e| e.1).unwrap_or_default();
            api.emit(Event::CommentDeleted { cid, ok: error.is_empty(), error });
        });
    }

    pub fn fetch_mention_candidates(&self) {
        self.run(|api| async move {
            let q = query!["mentionType" => 3, "secUid" => api.me().sec_uid];
            let (recent, _) = split(api.signed("GET", "/api/mention/recent/contact/list/v1/", &q, HOME).await);
            let (friends, _) = split(api.signed("GET", "/api/at/default/list/", &query!["count" => 25, "cursor" => 0], HOME).await);
            let friends = friends.list("user_list").iter().map(|u| User {
                uid: u.text("uid"),
                username: u.text("unique_id"),
                nickname: u.text("nickname"),
                avatar: pick_image(u.at("avatar_thumb")),
                sec_uid: u.text("sec_uid"),
                ..Default::default()
            });
            let mut users: Vec<User> = Vec::new();
            for u in recent.list("userList").iter().map(web_user).chain(friends) {
                if !u.uid.is_empty() && users.iter().all(|o| o.uid != u.uid) {
                    users.push(u);
                }
            }
            api.emit(Event::MentionCandidatesReceived(users));
        });
    }

    pub fn fetch_comment_history(&self, request: i32, offset: i32, oldest: bool) {
        self.run(move |api| async move {
            let q = query!["offset" => offset, "count" => 15, "sort_type" => i32::from(oldest)];
            let url = "https://api16-normal-c-useast1a.tiktokv.com/tiktok/comment/history/list/v2/";
            let (o, mut error) = split(api.signed("GET", url, &q, SETTING).await);
            let status = o.int_or("status_code", -1);
            if error.is_empty() && status != 0 {
                error = message_or(&o, || tr!("código %1", status));
            }
            let items = o.list("comment_list").iter().filter_map(parse_history_comment).collect();
            api.emit(Event::CommentHistoryReceived { request, items, offset: o.int_or("offset", offset), more: has_more(&o), error });
        });
    }
}
