use lk_api::{Api, Config, Event, Prefs, compat::item_to_map};
use lk_model::*;
use lk_net::{Account, Request, Response};
use parking_lot::Mutex;
use regex::Regex;
use serde_json::{Map, Value, json};
use std::collections::HashMap;
use std::sync::Arc;
use std::time::{Duration, Instant};

fn row(name: &str, args: Vec<Value>) -> Value {
    let mut r = vec![name.into()];
    r.extend(args);
    r.into()
}

fn user(u: &User) -> Value {
    json!({ "uid": u.uid, "username": u.username, "nickname": u.nickname, "avatar": u.avatar })
}

fn with(mut v: Value, more: Value) -> Value {
    for (k, x) in more.as_object().unwrap() {
        v[k] = x.clone();
    }
    v
}

fn by_id(u: &User) -> Value {
    json!({ "id": u.uid, "username": u.username, "nickname": u.nickname, "avatar": u.avatar })
}

fn items(l: &[Item]) -> Value {
    l.iter().map(item_to_map).collect()
}

fn me(u: &User) -> Value {
    if *u == User::default() { json!({}) } else { with(user(u), json!({ "secUid": u.sec_uid })) }
}

fn comment(c: &Comment) -> Value {
    let or_null = |s: &str| if s.is_empty() { Value::Null } else { s.into() };
    json!({
        "replyTo": c.reply_to, "replyToNick": c.reply_to_nick, "replyId": c.reply_id, "replyToCid": c.reply_to_cid,
        "preview": c.preview.iter().map(comment).collect::<Value>(), "authorLiked": c.author_liked, "pinned": c.pinned, "isCreator": c.is_creator,
        "id": c.id, "text": c.text, "likes": c.likes, "replies": c.replies, "time": c.time, "liked": c.liked,
        "mentions": c.mentions.iter().map(|m| json!({ "start": m.start, "end": m.end, "uid": m.uid, "secUid": m.sec_uid })).collect::<Value>(),
        "sticker": or_null(&c.sticker), "stickerJson": or_null(&c.sticker_json), "image": or_null(&c.image), "imageFull": or_null(&c.image_full),
        "mediaW": c.media_w, "mediaH": c.media_h, "user": user(&c.user),
    })
}

fn comments(l: &[Comment]) -> Value {
    l.iter().map(comment).collect()
}

fn profile(p: &Profile) -> Value {
    let mut v = with(
        by_id(&p.user),
        json!({
            "avatarThumb": p.avatar_thumb, "signature": p.signature, "verified": p.user.verified, "private": p.private, "secUid": p.user.sec_uid,
            "bioLink": p.bio_link, "followers": p.followers, "following": p.following, "likes": p.likes, "videos": p.videos, "friends": p.friends,
            "partial": p.partial,
        }),
    );
    if p.partial {
        v["partialReason"] = p.partial_reason.clone().into();
    } else {
        v = with(v, json!({ "relation": p.user.relation, "story": p.story, "artist": p.artist }));
    }
    v
}

fn entry(u: &UserEntry) -> Value {
    let mut v = with(
        by_id(&u.user),
        json!({ "relation": u.user.relation, "verified": u.user.verified, "private": u.private, "secUid": u.user.sec_uid, "signature": u.signature, "followers": u.followers }),
    );
    if let Some(l) = u.likes {
        v["likes"] = l.into();
    }
    v
}

fn notice(n: &Notice) -> Value {
    let person = n.user.as_ref().map_or(json!({}), |u| {
        with(user(&u.user), json!({ "secUid": u.user.sec_uid, "followsMe": u.follows_me, "following": u.following }))
    });
    let video = n.video.as_ref().map_or(json!({}), |v| json!({ "id": v.id, "desc": v.desc, "cover": v.cover, "author": v.author }));
    let mut v = json!({
        "nid": n.nid, "type": n.code, "time": n.time, "read": n.read, "kind": n.kind, "user": person, "usersCount": n.users_count, "aweme": video,
        "comment": n.comment, "what": n.what, "text": n.text,
    });
    if n.kind == NoticeKind::System {
        v["title"] = n.title.clone().into();
    }
    v
}

fn history(i: &Item) -> Value {
    let full = item_to_map(i);
    let mut video = json!({ "cover": i.video.cover, "duration": i.video.duration });
    if i.video.kind == VideoKind::Images {
        video["type"] = "images".into();
    }
    json!({
        "id": i.id, "desc": i.desc, "at": i.extra["viewed_at"], "video": video, "music": {}, "stats": full["stats"], "liked": i.liked, "saved": i.saved,
        "author": with(by_id(&i.author), json!({ "secUid": i.author.sec_uid })),
    })
}

fn results(r: &SearchResults) -> Value {
    match r {
        SearchResults::Videos(l) => items(l),
        SearchResults::Users(l) => l.iter().map(entry).collect(),
        SearchResults::Live(l) => l.iter().map(lk_api::compat::room_to_map).collect(),
    }
}

fn signal(e: &Event) -> Value {
    macro_rules! s { ($name:literal $(, $x:expr)*) => { row($name, vec![$(json!($x)),*]) }; }
    match e {
        Event::HasSessionChanged => s!("hasSessionChanged"),
        Event::AccountRemoved(uid, _) => s!("accountRemoved", uid),
        Event::AccountForgotten(uid) => s!("accountForgotten", uid),
        Event::AccountError(why) => s!("accountError", why),
        Event::LoggedOut => s!("loggedOut"),
        Event::SessionExpired { title, message } => s!("sessionExpired", title, message),
        Event::QrLoginQr { png, url } => s!("qrLoginQr", pixels(png), url),
        Event::QrLoginStatus(t) => s!("qrLoginStatus", t),
        Event::QrLoginTwoFactor(t) => s!("qrLoginTwoFactor", t),
        Event::QrLoginTwoFactorResult { ok, message } => s!("qrLoginTwoFactorResult", ok, message),
        Event::QrLoginTwoFactorMethods(l) => s!(
            "qrLoginTwoFactorMethods",
            l.iter()
                .map(|m| json!({ "type": m.kind, "info": m.info, "pseudoId": m.pseudo_id, "label": m.label, "rateLimited": m.rate_limited, "isDefault": m.is_default }))
                .collect::<Value>()
        ),
        Event::QrLoginTwoFactorCodeSent { contact, retry_seconds } => s!("qrLoginTwoFactorCodeSent", contact, retry_seconds),
        Event::QrLoginTwoFactorPassword => s!("qrLoginTwoFactorPassword"),
        Event::QrLoginTwoFactorError(t) => s!("qrLoginTwoFactorError", t),
        Event::LoginSuccess { user } => s!("loginSuccess", me(user)),
        Event::LoginError(t) => s!("loginError", t),
        Event::FeedReceived { items: l, next_cursor, has_more } => s!("feedReceived", items(l), next_cursor, has_more),
        Event::FeedError(t) => s!("feedError", t),
        Event::ListFeedReceived { kind, items: l, has_more } => s!("listFeedReceived", kind, items(l), has_more),
        Event::ListFeedError { kind, message } => s!("listFeedError", kind, message),
        Event::ExploreTabs(l) => s!("exploreTabs", l.iter().map(|t| json!({ "type": t.kind, "label": t.label })).collect::<Value>()),
        Event::ExploreReceived { category, hero, items: l, has_more, topics } => s!(
            "exploreReceived",
            category,
            hero,
            items(l),
            has_more,
            topics.iter().map(|t| json!({ "title": t.title, "videos": items(&t.videos) })).collect::<Value>()
        ),
        Event::ExploreError { category, hero, message } => s!("exploreError", category, hero, message),
        Event::StoryUsersReceived(l) => s!("storyUsersReceived", l.iter().map(user).collect::<Value>()),
        Event::ItemReceived(v) => s!("itemReceived", v),
        Event::ItemError(t) => s!("itemError", t),
        Event::ItemDetailReceived { item_id, item } => s!("itemDetailReceived", item_id, item_to_map(item)),
        Event::ItemDetailError { item_id, message } => s!("itemDetailError", item_id, message),
        Event::LikeResult { item_id, liked, ok } => s!("likeResult", item_id, liked, ok),
        Event::DislikeResult { item_id, ok } => s!("dislikeResult", item_id, ok),
        Event::FollowResult { user_id, ok, follow_status, error } => s!("followResult", user_id, ok, follow_status, error),
        Event::SaveResult { item_id, saved, ok } => s!("saveResult", item_id, saved, ok),
        Event::RepostResult { item_id, reposted, ok, error } => s!("repostResult", item_id, reposted, ok, error),
        Event::CommentsReceived { item_id, comments: l, next_cursor, has_more } => s!("commentsReceived", item_id, comments(l), next_cursor, has_more),
        Event::CommentHistoryReceived { request, items, offset, more, error } => {
            let l: Value = items
                .iter()
                .map(|c| {
                    json!({
                        "cid": c.cid, "videoId": c.video_id, "at": c.at, "text": c.text, "extra": c.extra, "gone": c.gone, "cover": c.cover,
                        "desc": c.desc, "author": c.author, "replyTo": c.reply_to, "replyText": c.reply_text,
                    })
                })
                .collect();
            s!("commentHistoryReceived", request, l, offset, more, error)
        }
        Event::CommentsError { item_id, message } => s!("commentsError", item_id, message),
        Event::CommentPosted { item_id, comment: c } => s!("commentPosted", item_id, comment(c)),
        Event::CommentPostError { item_id, message } => s!("commentPostError", item_id, message),
        Event::MentionCandidatesReceived(l) => s!("mentionCandidatesReceived", l.iter().map(by_id).collect::<Value>()),
        Event::CommentLikeResult { cid, liked, ok, error } => s!("commentLikeResult", cid, liked, ok, error),
        Event::CommentDeleted { cid, ok, error } => s!("commentDeleted", cid, ok, error),
        Event::RepliesReceived { comment_id, replies, next_cursor, has_more } => s!("repliesReceived", comment_id, comments(replies), next_cursor, has_more),
        Event::RepliesError { comment_id, message } => s!("repliesError", comment_id, message),
        Event::ProfileReceived { username, profile: p } => s!("profileReceived", username, profile(p)),
        Event::ProfileError { username, message } => s!("profileError", username, message),
        Event::UserVideosReceived { sec_uid, kind, items: l, next_cursor, has_more } => s!("userVideosReceived", sec_uid, kind, items(l), next_cursor, has_more),
        Event::UserVideosError { sec_uid, kind, message } => s!("userVideosError", sec_uid, kind, message),
        Event::StoriesKnown(m) => s!("storiesKnown", m),
        Event::StoriesReceived { user_id, items: l, error } => s!("storiesReceived", user_id, items(l), error),
        Event::UserListReceived { sec_uid, kind, users, next_cursor, has_more, total } => {
            s!("userListReceived", sec_uid, kind, users.iter().map(entry).collect::<Value>(), next_cursor, has_more, total)
        }
        Event::UserListError { sec_uid, kind, message } => s!("userListError", sec_uid, kind, message),
        Event::SearchReceived { keyword, kind, results: r, next_cursor, has_more, search_id } => {
            s!("searchReceived", keyword, kind, results(r), next_cursor, has_more, search_id)
        }
        Event::SearchError { keyword, kind, message } => s!("searchError", keyword, kind, message),
        Event::SearchTopUser { keyword, user } => s!("searchTopUser", keyword, user.as_ref().map_or(json!({}), entry)),
        Event::SuggestionsReceived { keyword, suggestions } => s!("suggestionsReceived", keyword, suggestions),
        Event::SearchGuideReceived(l) => {
            s!("searchGuideReceived", l.iter().map(|w| json!({ "word": w.word, "groupId": w.group_id, "hot": w.hot })).collect::<Value>())
        }
        Event::VideoSearchReceived { item_id, word } => s!("videoSearchReceived", item_id, word),
        Event::Translated { text, to, result } => s!("translated", text, to, result),
        Event::CaptionsReceived { url, cues, error } => s!("captionsReceived", url, cues, error),
        Event::ArtistMusicReceived { uid, songs, error } => {
            let song = |s: &Song| {
                let m = &s.music;
                json!({ "musicId": m.id, "title": m.title, "author": m.author, "cover": m.cover, "playUrl": m.play_url, "uses": m.video_count, "duration": m.duration, "saved": s.saved })
            };
            s!("artistMusicReceived", uid, songs.iter().map(song).collect::<Value>(), error)
        }
        Event::StickersFound { query, stickers, cursor, more, error } => {
            let sticker = |s: &ProfileSticker| json!({ "id": s.id, "type": s.kind, "uri": s.uri, "creator": s.creator, "set": s.set, "w": s.w, "h": s.h, "reco": s.reco, "url": s.url, "file": s.url });
            s!("stickersFound", query, stickers.iter().map(sticker).collect::<Value>(), cursor, more, error)
        }
        Event::ProfileStickersReceived { sec_uid, stickers, cursor, more, error } => {
            let sticker = |s: &ProfileSticker| json!({ "id": s.id, "type": s.kind, "uri": s.uri, "creator": s.creator, "set": "0", "w": s.w, "h": s.h, "url": s.url, "videoId": s.video_id });
            s!("profileStickersReceived", sec_uid, stickers.iter().map(sticker).collect::<Value>(), cursor, more, error)
        }
        Event::SavedMusicReceived { songs, next_cursor, has_more, error } => s!("savedMusicReceived", songs.len(), next_cursor, has_more, error),
        Event::MusicSaved { music_id, saved, error } => s!("musicSaved", music_id, saved, error),
        Event::MusicReceived { music_id, music: m } => s!(
            "musicReceived",
            music_id,
            json!({
                "id": m.id, "title": m.title, "author": m.author, "cover": m.cover, "playUrl": m.play_url, "duration": m.duration, "original": m.original,
                "videoCount": m.video_count, "authorUsername": m.author_username, "authorNickname": m.author_nickname, "authorAvatar": m.author_avatar,
            })
        ),
        Event::MusicVideosReceived { music_id, items: l, cursor, has_more } => s!("musicVideosReceived", music_id, items(l), cursor, has_more),
        Event::MusicError { music_id, message } => s!("musicError", music_id, message),
        Event::MeReceived(u) => s!("meReceived", me(u)),
        Event::MeError(t) => s!("meError", t),
        Event::AccountSettingsReceived(a) => {
            s!("accountSettingsReceived", json!({ "privateAccount": a.private_account, "push": a.push, "privacy": a.privacy, "restriction": a.restriction }))
        }
        Event::AccountSettingsError(t) => s!("accountSettingsError", t),
        Event::ScreenTimeReceived { days, error } => s!("screenTimeReceived", days, error),
        Event::WellbeingReceived(w) => {
            s!("wellbeingReceived", json!({ "limit": w.limit, "sleepOn": w.sleep_on, "sleepStart": w.sleep_start, "sleepEnd": w.sleep_end, "weekly": w.weekly }))
        }
        Event::WellbeingSaved { what, ok, error } => s!("wellbeingSaved", what, ok, error),
        Event::MutedWordsReceived { words, error } => s!("mutedWordsReceived", words, error),
        Event::MutedWordSaved { text, added, ok, error } => s!("mutedWordSaved", text, added, ok, error),
        Event::WatchHistoryReceived { request, items, cursor, more, error } => {
            s!("watchHistoryReceived", request, items.iter().map(history).collect::<Value>(), cursor, more, error)
        }
        Event::BlockedReceived { users, next_offset, more, error } => {
            let l: Value = users.iter().map(|u| with(user(u), json!({ "secUid": u.sec_uid }))).collect();
            s!("blockedReceived", l, next_offset, more, error)
        }
        Event::UserBlockResult { uid, blocked, ok, error } => s!("userBlockResult", uid, blocked, ok, error),
        Event::PrivacySettingResult { field, value, ok, message, privacy } => s!("privacySettingResult", field, value, ok, message, privacy),
        Event::PushSettingResult { field, value, ok, message } => s!("pushSettingResult", field, value, ok, message),
        Event::ProfileUpdateResult { ok, message } => s!("profileUpdateResult", ok, message),
        Event::NoticeCountReceived(m) => s!("noticeCountReceived", m),
        Event::NotificationsReceived { group, tag, items, has_more, max_time } => {
            s!("notificationsReceived", group, tag, items.iter().map(notice).collect::<Value>(), has_more, max_time)
        }
        Event::NotificationsError { group, tag, message } => s!("notificationsError", group, tag, message),
        Event::CaptchaRequired(t) => s!("captchaRequired", t),
    }
}

fn pixels(png: &[u8]) -> Value {
    let img = image::load_from_memory(png).unwrap().into_luma8();
    let dark: String = img.pixels().map(|p| if p.0[0] < 128 { '#' } else { '.' }).collect();
    json!([img.width(), img.height(), dark])
}

struct Net {
    replies: Value,
    used: HashMap<String, usize>,
    requests: Vec<Value>,
    pending: usize,
    last: Instant,
}

fn answer(net: &Mutex<Net>, r: &Request) -> lk_net::Result<Response> {
    let mut n = net.lock();
    let base = r.url.split('?').next().unwrap();
    let path = base.strip_prefix("https://www.tiktok.com").unwrap_or(base);
    let headers: Map<String, Value> = r.headers.iter().map(|(k, v)| (k.to_lowercase(), v.clone().into())).collect();
    n.requests.push(
        json!({ "method": r.method, "url": r.url, "headers": headers, "cookie": r.cookie, "body": String::from_utf8_lossy(&r.body) }),
    );
    let keyed = format!("{} {path}", r.method);
    let key = if n.replies.get(&keyed).is_some() { keyed } else { path.to_owned() };
    let i = n.used.entry(key.clone()).or_default();
    let at = *i;
    *i += 1;
    let Some(list) = n.replies[&key].as_array().filter(|l| !l.is_empty()) else {
        return Ok(Response { status: 200, ..Default::default() });
    };
    let o = &list[at.min(list.len() - 1)];
    if o["fail"] == true {
        return Err("sin red".into());
    }
    let body = o.get("json").map_or_else(|| o["body"].as_str().unwrap_or("").to_owned(), Value::to_string);
    Ok(Response {
        status: o["status"].as_u64().unwrap_or(200) as u16,
        body: body.into(),
        headers: o["headers"].as_object().into_iter().flatten().map(|(k, v)| (k.clone(), v.as_str().unwrap().into())).collect(),
        set_cookies: o["cookies"].as_array().into_iter().flatten().map(|v| v.as_str().unwrap().into()).collect(),
    })
}

fn call(api: &Api, c: &[Value], log: &dyn Fn(Value)) {
    let t = |i: usize| c.get(i).and_then(Value::as_str).unwrap_or("");
    let n = |i: usize| c.get(i).and_then(Value::as_i64).unwrap_or(0);
    let d = |i: usize| n(i) as i32;
    let b = |i: usize| c.get(i).and_then(Value::as_bool).unwrap_or(false);
    let texts = |v: &Value| v.as_array().unwrap().iter().map(|x| x.as_str().unwrap().to_owned()).collect::<Vec<_>>();
    let wait = |f| lk_net::rt().block_on(f);
    let done = |r: lk_net::Result<()>| r.err().unwrap_or_default();
    match t(0) {
        "wait" => std::thread::sleep(Duration::from_millis(n(1) as u64)),
        "setWindowSize" => api.set_window_size(d(1), d(2)),
        "fetchFeed" => api.fetch_feed(d(1)),
        "noteVideoView" => api.note_video_view(b(1)),
        "fetchListFeed" => api.fetch_list_feed(t(1), b(2)),
        "fetchExploreTabs" => api.fetch_explore_tabs(),
        "fetchExplore" => api.fetch_explore(d(1), b(2), b(3)),
        "fetchStoryUsers" => api.fetch_story_users(),
        "fetchItemDetail" => api.fetch_item_detail(t(1)),
        "fetchComments" => api.fetch_comments(t(1), d(2), t(3)),
        "fetchReplies" => api.fetch_replies(t(1), t(2), d(3), d(4)),
        "postComment" => {
            let l = c.get(3).and_then(Value::as_array).cloned().unwrap_or_default();
            let at = |m: &Value, k: &str| m[k].as_u64().unwrap() as usize;
            let l: Vec<_> = l
                .iter()
                .map(|m| Mention { uid: m["id"].as_str().unwrap().into(), start: at(m, "start"), end: at(m, "end"), ..Default::default() })
                .collect();
            api.post_comment(t(1), t(2), &l, t(4), t(5));
        }
        "likeComment" => api.like_comment(t(1), t(2), b(3)),
        "deleteComment" => api.delete_comment(t(1), t(2)),
        "fetchMentionCandidates" => api.fetch_mention_candidates(),
        "setFollow" => api.set_follow(t(1), t(2), b(3)),
        "fetchUserVideos" => api.fetch_user_videos(t(1), t(2), t(3)),
        "fetchUserList" => api.fetch_user_list(t(1), t(2), t(3)),
        "fetchSearch" => api.fetch_search(t(1), t(2), d(3), t(4)),
        "fetchSuggestions" => api.fetch_suggestions(t(1)),
        "fetchSearchGuide" => api.fetch_search_guide(&texts(&c[1])),
        "fetchStories" => api.fetch_stories(t(1)),
        "askStories" => api.ask_stories(t(1)),
        "fetchNoticeCount" => api.fetch_notice_count(),
        "fetchNotifications" => api.fetch_notifications(d(1), n(2), n(3), b(4), t(5)),
        "setLike" => api.set_like(t(1), b(2)),
        "dislikeVideo" => api.dislike_video(t(1), t(2)),
        "setSave" => api.set_save(t(1), t(2), b(3)),
        "fetchMe" => api.fetch_me(),
        "fetchProfile" => api.fetch_profile(t(1)),
        "fetchMusic" => api.fetch_music(t(1)),
        "fetchArtistMusic" => api.fetch_artist_music(t(1), t(2)),
        "fetchProfileStickers" => api.fetch_profile_stickers(t(1), t(2)),
        "saveMusic" => api.save_music(t(1), b(2)),
        "fetchMusicVideos" => api.fetch_music_videos(t(1), t(2)),
        "fetchCaptions" => api.fetch_captions(t(1)),
        "fetchWatchHistory" => api.fetch_watch_history(d(1), t(2), t(3)),
        "fetchCommentHistory" => api.fetch_comment_history(d(1), d(2), b(3)),
        "fetchAccountSettings" => api.fetch_account_settings(),
        "fetchScreenTime" => api.fetch_screen_time(),
        "fetchWellbeing" => api.fetch_wellbeing(),
        "fetchMutedWords" => api.fetch_muted_words(),
        "fetchBlocked" => api.fetch_blocked(d(1)),
        "setDailyLimit" => api.set_daily_limit(d(1)),
        "setSleepHours" => api.set_sleep_hours(b(1), d(2), d(3)),
        "setWeeklyReport" => api.set_weekly_report(b(1)),
        "addMutedWord" => {
            api.add_muted_word(t(1), &c[2].as_array().unwrap().iter().map(|s| s.as_i64().unwrap() as i32).collect::<Vec<_>>())
        }
        "removeMutedWord" => api.remove_muted_word(t(1)),
        "setUserBlocked" => api.set_user_blocked(t(1), b(2)),
        "setPrivacySetting" => api.set_privacy_setting(t(1), d(2)),
        "setPushSetting" => api.set_push_setting(t(1), d(2)),
        "updateProfile" => {
            let text = |k: &str| c[1][k].as_str().map(str::to_owned);
            api.update_profile(ProfileChanges {
                username: text("username").unwrap(),
                nickname: text("nickname"),
                signature: text("signature"),
                avatar_file: text("avatarFile").map(Into::into),
            });
        }
        "checkSessionAlive" => api.check_session_alive(),
        "dropExpiredSession" => api.drop_expired_session(),
        "logout" => api.logout(),
        "importBrowserSession" => log(json!(["importBrowserSession", api.import_browser_session(t(1)).err().unwrap_or_default()])),
        "cookieHeader" => log(json!(["cookieHeader", api.cookie_header()])),
        "webQuery" => {
            let q: Vec<_> = c[1].as_array().unwrap().iter().map(|p| (p[0].as_str().unwrap(), p[1].as_str().unwrap().to_owned())).collect();
            log(json!(["webQuery", api.web_query(&q)]));
        }
        "checkItems" => {
            let (states, e) = wait(api.check_items(&texts(&c[1]))).map_or_else(|e| (json!({}), e), |s| (json!(s), String::new()));
            log(json!(["checkItems", states, e]));
        }
        "acceptMessageRequest" => log(json!(["acceptMessageRequest", done(lk_net::rt().block_on(api.accept_message_request(t(1), t(2))))])),
        "blockUser" => log(json!(["blockUser", done(lk_net::rt().block_on(api.block_user(t(1), b(2))))])),
        "translate" => {
            let (text, e) = lk_net::rt().block_on(api.translate(t(1), t(2))).map_or_else(|e| (String::new(), e), |s| (s, String::new()));
            log(json!(["translate", text, e]));
        }
        "startQrLogin" => api.start_qr_login(),
        "chooseTwoFactorMethod" => api.choose_two_factor_method(t(1)),
        "resendTwoFactorCode" => api.resend_two_factor_code(),
        "submitTwoFactorCode" => api.submit_two_factor_code(t(1)),
        "submitTwoFactorPassword" => api.submit_two_factor_password(t(1)),
        "videoStarted" => api.video_started(&lk_api::compat::item_from_map(&c[1]), d(2)),
        "commentsOpened" => api.comments_opened(t(1)),
        "commentsShown" => api.comments_shown(d(1)),
        "commentsLoaded" => api.comments_loaded(t(1), d(2)),
        "commentsScrolled" => api.comments_scrolled(t(1)),
        "commentsMoreReplies" => api.comments_more_replies(t(1), t(2)),
        "commentsMediaSeen" => api.comments_media_seen(t(1), t(2), t(3)),
        "commentsClosed" => api.comments_closed(t(1), t(2)),
        "videoPaused" => api.video_paused(t(1), t(2)),
        "videoResumed" => api.video_resumed(t(1)),
        "videoHidden" => api.video_hidden(t(1)),
        "videoShown" => api.video_shown(t(1)),
        "videoFinished" => api.video_finished(t(1)),
        "videoSlide" => api.video_slide(b(1), t(2), t(3), t(4)),
        "videoLeft" => api.video_left(t(1), d(2)),
        "setPage" => api.set_page(t(1)),
        "setWindowState" => api.set_window_state(b(1), b(2)),
        other => panic!("falta {other}"),
    }
}

fn plain_url(url: &str, get: bool) -> String {
    let (base, qs) = url.split_once('?').unwrap_or((url, ""));
    let videos = get && (base.contains("/item") || base.contains("/api/search/"));
    let now = ["day_of_week", "time_of_day", "date", "timezone_offset"];
    let params =
        qs.split('&').filter(|p| !p.starts_with("X-") && !(videos && p.starts_with("device_id="))).map(|p| match p.split_once('=') {
            Some((k, _)) if now.contains(&k) => format!("{k}=*"),
            Some(("filters", v)) => format!(
                "filters={}",
                v.replace("%7B", "{")
                    .replace("%7D", "}")
                    .replace("%22", "\"")
                    .replace("%3A", ":")
                    .replace("%20", " ")
                    .replace("%C3%B1", "ñ")
            ),
            Some(("count", _)) if base.ends_with("/screen_time/list/") => "count=*".into(),
            _ => p.to_owned(),
        });
    format!("{base}?{}", params.collect::<Vec<_>>().join("&"))
}

fn plain_text(text: &str) -> String {
    static RANDOM: std::sync::LazyLock<Vec<(Regex, &str)>> = std::sync::LazyLock::new(|| {
        [
            (r"verify_[A-Za-z0-9]{8}_[A-Za-z0-9]{8}(_[A-Za-z0-9]{4}){3}_[A-Za-z0-9]{12}", "FP"),
            (r"(did=|device_id=|device_id%22%3A%22)7\d{18}", "${1}DID"),
            (r"passport_csrf_token(_default)?=[0-9a-f]{32}", "passport_csrf_token$1=CSRF"),
            (r"([?&]t=)\d{13}", "${1}T"),
            (r#"("user_real_timestamp":)\d+"#, "${1}T"),
            (r"(WebIdLastTime=)\d{10}", "${1}T"),
            (r"(client_secret%253D)[0-9A-Z]{8}", "${1}S"),
        ]
        .map(|(rx, to)| (Regex::new(rx).unwrap(), to))
        .into()
    });
    RANDOM.iter().fold(text.to_owned(), |s, (rx, to)| rx.replace_all(&s, *to).into_owned())
}

fn plain_request(r: &Value, tea: bool) -> Value {
    let mut headers: Map<String, Value> = r["headers"].as_object().unwrap().clone();
    for k in ["accept-encoding", "sec-ch-ua", "sec-ch-ua-mobile", "sec-ch-ua-platform", "content-length"] {
        headers.remove(k);
    }
    headers.retain(|k, v| v != "" || !["tt-csrf-token", "x-secsdk-csrf-token", "x-tt-passport-csrf-token"].contains(&k.as_str()));
    for v in headers.values_mut() {
        *v = plain_text(v.as_str().unwrap()).into();
        if v.as_str().unwrap().len() == 32 && v.as_str().unwrap().bytes().all(|b| b.is_ascii_hexdigit()) {
            *v = "CSRF".into();
        }
    }
    let url = r["url"].as_str().unwrap();
    let body = r["body"].as_str().unwrap_or("");
    let body = if tea { plain_tea(body) } else { plain_text(body).into() };
    json!({ "method": r["method"], "url": plain_text(&plain_url(url, r["method"] == "GET")), "headers": headers, "cookie": plain_text(r["cookie"].as_str().unwrap()), "body": body })
}

fn plain_tea(body: &str) -> Value {
    fn clean(v: &mut Value) {
        let changing =
            ["time_from_origin", "event_index", "local_time_ms", "local_time", "session_id", "page_session_id", "webid_created_time"];
        let clocks = ["duration", "focus_time"];
        match v {
            Value::Object(m) => {
                let of_video = m.contains_key("author_id");
                for (k, x) in m.iter_mut() {
                    if changing.contains(&k.as_str()) {
                        *x = if x.is_null() { Value::Null } else { "*".into() };
                    } else if clocks.contains(&k.as_str()) && of_video && x.is_number() {
                        *x = (x.as_i64() >= Some(0)).into();
                    }
                    if let Some(inner) = x.as_str().filter(|s| s.starts_with('{')).and_then(|s| serde_json::from_str::<Value>(s).ok()) {
                        *x = inner;
                    }
                    clean(x);
                }
            }
            Value::Array(l) => l.iter_mut().for_each(clean),
            _ => {}
        }
    }
    let mut v: Value = serde_json::from_str(body).unwrap_or_default();
    clean(&mut v);
    v
}

fn same(a: &Value, b: &Value, path: &str, out: &mut Vec<String>) {
    match (a, b) {
        (Value::Object(x), Value::Object(y)) => {
            for k in x.keys().chain(y.keys().filter(|k| !x.contains_key(*k))) {
                same(x.get(k).unwrap_or(&json!("<falta>")), y.get(k).unwrap_or(&json!("<falta>")), &format!("{path}.{k}"), out);
            }
        }
        (Value::Array(x), Value::Array(y)) if x.len() == y.len() => {
            x.iter().zip(y).enumerate().for_each(|(i, (p, q))| same(p, q, &format!("{path}[{i}]"), out));
        }
        (Value::Number(x), Value::Number(y)) if x.as_f64() == y.as_f64() => {}
        (Value::String(x), Value::String(y)) if path.ends_with(".nid") && x.parse::<f64>().ok() == y.parse::<f64>().ok() => {}
        _ if a == b => {}
        _ => out.push(format!("{path}\n    rust {}\n    c++  {}", short(a), short(b))),
    }
}

fn short(v: &Value) -> String {
    v.to_string().chars().take(400).collect()
}

fn sorted(mut l: Vec<Value>) -> Vec<Value> {
    l.sort_by_key(Value::to_string);
    l
}

fn run(case: &Value) -> (Vec<Value>, Vec<Value>, Vec<String>) {
    let dir = std::env::temp_dir().join(format!("lk-api-golden-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let file = dir.join("prueba.json");
    std::fs::write(&file, case["session"].to_string()).unwrap();
    let net = Arc::new(Mutex::new(Net {
        replies: case["replies"].clone(),
        used: HashMap::new(),
        requests: Vec::new(),
        pending: 0,
        last: Instant::now(),
    }));
    let shared = net.clone();
    let transport = Arc::new(move |r: Request| {
        let net = shared.clone();
        net.lock().pending += 1;
        let answer = answer(&net, &r);
        Box::pin(async move {
            tokio::time::sleep(Duration::from_millis(5)).await;
            let mut n = net.lock();
            n.pending -= 1;
            n.last = Instant::now();
            answer
        }) as lk_net::BoxFuture<'static, _>
    });
    let (tx, rx) = crossbeam_channel::unbounded();
    let signals = Mutex::new(Vec::new());
    let api = Api::with(tx, Arc::new(|| ()), Config { session_dir: dir.clone(), prefs: Prefs::memory(), transport });
    api.load_session(&file);
    let logs_in = !case["login"].is_null() || case["calls"].as_array().unwrap().iter().any(|c| c[0] == "importBrowserSession");
    let calm = Duration::from_millis(if logs_in { 500 } else { 60 });
    let drain = || signals.lock().extend(rx.try_iter().map(|e| signal(&e)));
    for c in case["calls"].as_array().unwrap() {
        call(&api, c.as_array().unwrap(), &|v| {
            drain();
            signals.lock().push(v);
        });
        net.lock().last = Instant::now();
        loop {
            std::thread::sleep(Duration::from_millis(5));
            let n = net.lock();
            if n.pending == 0 && n.last.elapsed() > calm {
                break;
            }
        }
        drain();
    }
    let files = std::fs::read_dir(&dir).unwrap().map(|e| e.unwrap().file_name().into_string().unwrap()).collect();
    let _ = std::fs::remove_dir_all(&dir);
    let requests = std::mem::take(&mut net.lock().requests);
    (requests, signals.into_inner(), files)
}

#[test]
fn igual_que_la_version_en_cpp() {
    unsafe { std::env::remove_var("LK_TEA_OFF") };
    lk_lang::place::pretend("CO", "America/Bogota", -18000);
    let path = |name: &str| {
        std::env::var(format!("LK_{}", name.to_uppercase()))
            .unwrap_or_else(|_| format!("{}/tests/golden/{name}.json", env!("CARGO_MANIFEST_DIR")))
    };
    let load = |name: &str| -> Vec<Value> { serde_json::from_slice(&std::fs::read(path(name)).unwrap()).unwrap() };
    let only = std::env::var("LK_CASO").unwrap_or_default();
    let mut bad = Vec::new();
    for (case, want) in load("casos").iter().zip(&load("esperado")) {
        let name = case["name"].as_str().unwrap();
        assert_eq!(case["name"], want["name"]);
        if !name.contains(&only) {
            continue;
        }
        let (requests, signals, mut files) = run(case);
        let mut diff = Vec::new();
        let mut want_signals = want["signals"].as_array().unwrap().clone();
        let mut signals = signals;
        want_signals.iter_mut().filter(|s| s[0] == "loginSuccess").for_each(|s| s.as_array_mut().unwrap().truncate(2));
        if case["sort"] == "results" {
            let by_name = |l: &mut Vec<Value>| {
                for s in l.iter_mut().filter(|s| s[0] == "searchReceived") {
                    s[3].as_array_mut().unwrap().sort_by_key(|u| u["username"].to_string());
                }
            };
            by_name(&mut signals);
            by_name(&mut want_signals);
        }
        for s in want_signals.iter_mut().filter(|s| s[0] == "qrLoginQr") {
            use base64::Engine;
            let png = s[1].as_str().unwrap().split_once(',').unwrap().1;
            s[1] = pixels(&base64::engine::general_purpose::STANDARD.decode(png).unwrap());
        }
        same(&sorted(signals).into(), &sorted(want_signals).into(), "avisos", &mut diff);
        if case["requests"] != false {
            let tea = case["tea"] == true;
            let new = |r: &&Value| {
                let url = r["url"].as_str().unwrap();
                url == "https://www.tiktok.com/foryou" || ["us", "eu"].iter().any(|s| url.starts_with(&format!("https://login-{s}.www.")))
            };
            let clean = |l: &[Value]| -> Value { sorted(l.iter().filter(|r| !new(r)).map(|r| plain_request(r, tea)).collect()).into() };
            same(&clean(&requests), &clean(want["requests"].as_array().unwrap()), "pedidos", &mut diff);
        }
        let logged = want["files"].as_array().unwrap().iter().any(|f| f != "prueba.json");
        files.retain(|f| f != "prueba.json");
        same(&json!(files), &if logged { json!(["cuenta.sesion"]) } else { json!([]) }, "archivos", &mut diff);
        println!("{} {name}", if diff.is_empty() { "ok " } else { "MAL" });
        bad.extend(diff.into_iter().map(|d| format!("[{name}] {d}")));
    }
    assert!(bad.is_empty(), "{} diferencias\n{}", bad.len(), bad[..bad.len().min(60)].join("\n"));
}
