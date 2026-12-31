use crate::http::{CLIENT_AB, FORM, HOME, NO_SESSION, Query, error_of, message_or, query, split, split_list, status_of};
use crate::json::{self, Json, enc};
use crate::parse::{
    parse_app_item, parse_found_sticker, parse_item, parse_items, parse_list_user, parse_profile_sticker, parse_user_info, parse_vtt,
};
use crate::{Api, Event, now_ms};
use base64::Engine;
use base64::engine::general_purpose::STANDARD as B64;
use lk_lang::{key, tr};
use lk_model::{Item, Music, Profile, ProfileChanges, Song, User, VideoKind};
use lk_net::web::REJECTED;
use regex::{Regex, bytes};
use serde_json::Value;
use sha2::{Digest, Sha256};
use std::sync::LazyLock;
use std::time::Duration;

const POSTS_PAUSE: i64 = 10 * 60 * 1000;

const NOT_FOUND: &str = key!("Esta cuenta no existe");
const PHONE: &str = "https://api16-normal-c-useast1a.tiktokv.com/aweme/v1";

const PHONE_REPOSTS: &str = "https://api16-normal-c-useast1a.tiktokv.com/tiktok/v1/upvote/item/list/";
const PHONE_CURSOR: &str = "app:";
const PHONE_PAGE: i64 = 20;
const PRIVATE: i32 = 10222;

pub(crate) struct ProfileFail {
    message: String,
    definitive: bool,
}

fn profile_from(status: i32, info: &Value) -> Result<Profile, Option<&'static str>> {
    if status == 10221 || status == 10202 {
        return Err(Some(lk_lang::text(NOT_FOUND)));
    }
    if (status != 0 && status != 10222) || info.at("user").as_object().is_none_or(|u| u.is_empty()) {
        return Err(None);
    }
    let mut p = parse_user_info(info);
    p.private |= status == 10222;
    Ok(p)
}

fn solve_waf(html: &[u8]) -> Option<(String, String)> {
    static WCI: LazyLock<bytes::Regex> = LazyLock::new(|| bytes::Regex::new(r#"<p id="wci" class="([^"]+)""#).unwrap());
    static CS: LazyLock<bytes::Regex> = LazyLock::new(|| bytes::Regex::new(r#"<p id="cs" class="([^"]+)""#).unwrap());
    let first = |rx: &bytes::Regex| rx.captures(html).map(|c| String::from_utf8_lossy(&c[1]).into_owned());
    let (name, mut cs) = (first(&WCI)?, first(&CS)?);
    while cs.len() % 4 != 0 {
        cs.push('=');
    }
    let mut challenge = json::object(&B64.decode(cs).ok()?);
    let field = |key: &str| B64.decode(challenge.at("v").str_or(key, "")).unwrap_or_default();
    let base = Sha256::new_with_prefix(field("a"));
    let expect = field("c");
    let n = (0..=1_000_000u32).map(|i| i.to_string()).find(|n| base.clone().chain_update(n).finalize().as_slice() == expect)?;
    challenge["d"] = B64.encode(n).into();
    Some((name, B64.encode(json::compact(&challenge))))
}

impl Api {
    async fn html_page(&self, url: &str) -> lk_net::Result<::bytes::Bytes> {
        for retried in [false, true] {
            let mut headers = vec![
                ("User-Agent", lk_net::USER_AGENT),
                ("Accept", "text/html,application/xhtml+xml,application/xml;q=0.9,*/*;q=0.8"),
                ("Accept-Language", lk_lang::accept_language()),
                ("Sec-Fetch-Site", if retried { "same-origin" } else { "none" }),
                ("Sec-Fetch-Mode", "navigate"),
                ("Sec-Fetch-Dest", "document"),
                ("Upgrade-Insecure-Requests", "1"),
            ];
            if retried {
                headers.push(("Referer", url));
            }
            let r = self.send_page(url, &headers).await?;
            if r.status != 200 {
                log::warn!("página {url}: HTTP {}", r.status);
                return Err(format!("HTTP {} (Chrome)", r.status));
            }
            let body = r.body;
            if memchr::memmem::find(&body, b"SlardarWAF").is_none() {
                return Ok(body);
            }
            if !retried {
                let cookie = tokio::task::spawn_blocking(move || solve_waf(&body)).await.ok().flatten();
                let (name, value) = cookie.ok_or(tr!("No se pudo resolver la verificación de TikTok (WAF, Chrome)"))?;
                self.web().set_cookie(&name, &value);
            }
        }
        Err(tr!("TikTok sigue pidiendo verificación (WAF, Chrome)").into())
    }

    pub(crate) async fn profile_via_api(&self, username: &str, sec_uid: &str) -> Result<Profile, ProfileFail> {
        let mut q = query!["root_referer" => "", "uniqueId" => enc(username)];
        if !sec_uid.is_empty() {
            q.push(("secUid", enc(sec_uid)));
        }
        let fail = |message: String| ProfileFail { message, definitive: false };
        let mut retries = 2;
        loop {
            let obj = match self.get_object("/api/user/detail/", &q, &format!("https://www.tiktok.com/@{username}")).await {
                Ok(o) => o,
                Err(e) => return Err(fail(format!("user/detail: {e}"))),
            };
            let status = status_of(&obj, -1);
            if status == -1 && retries > 0 {
                retries -= 1;
                tokio::time::sleep(Duration::from_millis(1500)).await;
                continue;
            }
            return profile_from(status, obj.at("userInfo")).map_err(|e| match e {
                Some(m) => ProfileFail { message: m.into(), definitive: true },
                None => fail(format!("user/detail statusCode={status}")),
            });
        }
    }

    async fn profile_via_html(&self, username: &str) -> Result<Profile, String> {
        static DATA: LazyLock<Regex> = LazyLock::new(|| {
            Regex::new(r#"(?s)<script id="__UNIVERSAL_DATA_FOR_REHYDRATION__" type="application/json">(.*?)</script>"#).unwrap()
        });
        let html = self.html_page(&format!("https://www.tiktok.com/@{}", enc(username))).await?;
        let html = String::from_utf8_lossy(&html);
        let data = DATA.captures(&html).ok_or(tr!("La página del perfil no trae datos"))?;
        let scope = json::object(data[1].as_bytes());
        let detail = scope.at("__DEFAULT_SCOPE__").at("webapp.user-detail");
        let status = detail.int_or("statusCode", -1);
        profile_from(status, detail.at("userInfo")).map_err(|e| e.map_or_else(|| format!("statusCode={status}"), str::to_owned))
    }

    pub fn fetch_profile(&self, username: &str) {
        let username = username.to_owned();
        self.run(move |api| async move {
            let me = Some(api.me()).filter(|m| !m.username.is_empty() && same_name(&m.username, &username));
            let first = match api.profile_via_api(&username, me.as_ref().map_or("", |m| &m.sec_uid)).await {
                Ok(profile) => {
                    api.update_me(&profile);
                    return api.emit(Event::ProfileReceived { username, profile });
                }
                Err(e) if e.definitive => return api.emit(Event::ProfileError { username, message: e.message }),
                Err(e) => e.message,
            };
            log::warn!("perfil: user/detail falló ({first}), probando HTML");
            let second = match api.profile_via_html(&username).await {
                Ok(profile) => {
                    api.update_me(&profile);
                    return api.emit(Event::ProfileReceived { username, profile });
                }
                Err(e) => e,
            };
            let reason = format!("{first} / {second}");
            api.emit(match me {
                Some(user) => {
                    let avatar_thumb = user.avatar.clone();
                    let unknown = -1;
                    let profile = Profile {
                        user,
                        avatar_thumb,
                        followers: unknown,
                        following: unknown,
                        likes: unknown,
                        videos: unknown,
                        friends: unknown,
                        partial: true,
                        partial_reason: reason,
                        ..Default::default()
                    };
                    Event::ProfileReceived { username, profile }
                }
                None => Event::ProfileError { username, message: reason },
            });
        });
    }

    fn update_me(&self, p: &Profile) {
        let me = {
            let mut s = self.state();
            if s.me == User::default() || !same_name(&p.user.username, &s.me.username) {
                return;
            }
            let avatar = if p.avatar_thumb.is_empty() { &p.user.avatar } else { &p.avatar_thumb };
            let mut me = s.me.clone();
            if !avatar.is_empty() {
                me.avatar.clone_from(avatar);
            }
            if !p.user.nickname.is_empty() {
                me.nickname.clone_from(&p.user.nickname);
            }
            if me == s.me {
                return;
            }
            s.me = me.clone();
            me
        };
        self.prefs().put(&format!("account/{}", me.uid), serde_json::json!({ "avatar": me.avatar, "nickname": me.nickname }));
        self.remember_account(&me);
        self.emit(Event::MeReceived(me));
    }

    async fn own_profile(&self, me: &User, page: bool) -> Result<Profile, String> {
        let first = match self.profile_via_api(&me.username, &me.sec_uid).await {
            Ok(p) => return Ok(p),
            Err(e) => e.message,
        };
        if !page {
            return Err(first);
        }
        self.profile_via_html(&me.username).await.map_err(|e| format!("{first} / {e}"))
    }

    pub(crate) async fn refresh_me(&self, me: &User, old_avatar: &str) {
        for left in (0..=3).rev() {
            lk_net::online().await;
            let r = self.own_profile(me, left < 3).await;
            if self.me().username != me.username {
                return;
            }
            match r {
                Ok(p) => return self.update_me(&p),
                Err(e) => log::warn!("cuenta: no llegó la foto actual ({e})"),
            }
            if left > 0 {
                tokio::time::sleep(Duration::from_secs(15)).await;
                if self.me().username != me.username {
                    return;
                }
            }
        }
        let me = {
            let mut s = self.state();
            if !s.me.avatar.is_empty() || old_avatar.is_empty() {
                return;
            }
            s.me.avatar = old_avatar.into();
            s.me.clone()
        };
        self.emit(Event::MeReceived(me));
    }

    async fn creator_videos(&self, sec_uid: &str, cursor: &str, count: i32) -> Result<Value, String> {
        let start = cursor.parse().ok().filter(|c| *c > 0).unwrap_or_else(now_ms);
        let q = query!["count" => count.min(15), "cursor" => start, "language" => lk_lang::server(), "secUid" => enc(sec_uid), "type" => 1];
        let mut o = self.get_json("/api/creator/item_list/", &q, HOME).await?;
        let last = o.list("itemList").iter().map(|i| i.num("createTime")).filter(|t| *t > 0).min();
        o["hasMore"] = (last.is_some() && o.flag("hasMorePrevious")).into();
        o["cursor"] = last.map_or(-1, |t| t * 1000).to_string().into();
        Ok(o)
    }

    async fn posts(&self, path: &str, q: &Query<'_>, sec_uid: &str, cursor: &str, count: i32) -> Result<Value, String> {
        if now_ms() >= self.state().posts_blocked {
            match self.get_json(path, q, HOME).await {
                Err(e) if e == lk_lang::text(REJECTED) => self.state().posts_blocked = now_ms() + POSTS_PAUSE,
                r => return r,
            }
        }
        self.creator_videos(sec_uid, cursor, count).await.inspect_err(|_| self.state().posts_blocked = 0)
    }

    pub fn fetch_user_videos(&self, sec_uid: &str, cursor: &str, kind: &str) {
        let (sec_uid, kind, cursor) = (sec_uid.to_owned(), kind.to_owned(), cursor.to_owned());
        if !self.has_session() {
            return self.emit(Event::UserVideosError { sec_uid, kind, message: lk_lang::text(NO_SESSION).into() });
        }
        let (path, count) = match kind.as_str() {
            "saved" => ("/api/user/collect/item_list/", 24),
            "liked" => ("/api/favorite/item_list/", 24),
            "reposts" => ("/api/repost/item_list/", 30),
            "search" => ("/api/post/item_list/", 10),
            _ => ("/api/post/item_list/", 16),
        };
        let q = query![
            "count" => count, "coverFormat" => 2, "cursor" => if cursor.is_empty() { "0" } else { &cursor },
            "language" => lk_lang::server(), "needPinnedItemIds" => kind != "search",
            "post_item_list_request_type" => 0, "secUid" => enc(&sec_uid), "video_encoding" => "mp4",
        ];
        self.run(move |api| async move {
            let r = match kind.as_str() {
                "saved" | "liked" | "reposts" => api.get_json(path, &q, HOME).await,
                _ => api.posts(path, &q, &sec_uid, &cursor, count).await,
            };
            let obj = match r {
                Ok(o) => o,
                Err(message) => return api.emit(Event::UserVideosError { sec_uid, kind, message }),
            };
            let status = status_of(&obj, 0);
            if status != 0 {
                return api.emit(Event::UserVideosError { sec_uid, kind, message: format!("statusCode={status}") });
            }
            let mut items = parse_items(obj.list("itemList"), false);
            if kind == "saved" {
                items.iter_mut().for_each(|i| i.saved = true);
            }
            if kind == "reposts" {
                api.mark_own(&sec_uid, &mut items);
            }
            api.emit(Event::UserVideosReceived {
                sec_uid,
                kind,
                items,
                next_cursor: cursor_text(&obj, "cursor"),
                has_more: obj.flag("hasMore"),
            });
        });
    }

    pub fn fetch_reposts(&self, uid: &str, sec_uid: &str, cursor: &str) {
        let (uid, sec_uid, cursor) = (uid.to_owned(), sec_uid.to_owned(), cursor.to_owned());
        if !self.has_session() || uid.is_empty() {
            return self.fetch_user_videos(&sec_uid, &cursor, "reposts");
        }
        self.run(move |api| async move {
            let kind = "reposts".to_owned();
            let page = match cursor.strip_prefix(PHONE_CURSOR) {
                Some(at) => api.phone_reposts(&uid, &sec_uid, at.parse().unwrap_or(0)).await,
                None => {
                    let q = query![
                        "count" => 30, "coverFormat" => 2, "cursor" => if cursor.is_empty() { "0" } else { &cursor },
                        "language" => lk_lang::server(), "needPinnedItemIds" => true, "post_item_list_request_type" => 0,
                        "secUid" => enc(&sec_uid), "video_encoding" => "mp4",
                    ];
                    match api.get_json("/api/repost/item_list/", &q, HOME).await {
                        Ok(o) => match status_of(&o, 0) {
                            0 => Ok((parse_items(o.list("itemList"), false), cursor_text(&o, "cursor"), o.flag("hasMore"))),
                            PRIVATE => api.phone_reposts(&uid, &sec_uid, 0).await,
                            status => Err(format!("statusCode={status}")),
                        },
                        Err(e) => Err(e),
                    }
                }
            };
            api.emit(match page {
                Ok((mut items, next_cursor, has_more)) => {
                    api.mark_own(&sec_uid, &mut items);
                    Event::UserVideosReceived { sec_uid, kind, items, next_cursor, has_more }
                }
                Err(message) => Event::UserVideosError { sec_uid, kind, message },
            });
        });
    }

    fn mark_own(&self, sec_uid: &str, items: &mut [Item]) {
        if !sec_uid.is_empty() && self.me().sec_uid == sec_uid {
            for i in items.iter_mut().filter(|i| !i.reposters.iter().any(|u| u == sec_uid)) {
                i.reposters.push(sec_uid.into());
            }
        }
    }

    async fn phone_reposts(&self, uid: &str, sec_uid: &str, offset: i64) -> Result<(Vec<Item>, String, bool), String> {
        let q = query!["user_id" => uid, "sec_user_id" => enc(sec_uid), "offset" => offset, "count" => PHONE_PAGE, "scene" => 0];
        let o = self.signed("GET", PHONE_REPOSTS, &q, HOME).await?;
        let status = o.int_or("status_code", -1);
        if status != 0 {
            return Err(message_or(&o, || format!("status_code={status}")));
        }
        let mut items: Vec<Item> = o.list("aweme_list").iter().filter_map(parse_app_item).collect();
        let silent = items.iter_mut().filter(|i| i.video.kind == VideoKind::Images && i.video.play_url.is_empty());
        futures_util::future::join_all(silent.map(|item| async move {
            let q = query!["itemId" => item.id];
            let Ok(o) = self.get_json("/api/item/detail/", &q, HOME).await else { return };
            if let Some(whole) = parse_item(o.at("itemInfo").at("itemStruct"), false) {
                *item = whole;
            }
        }))
        .await;
        Ok((items, format!("{PHONE_CURSOR}{}", offset + PHONE_PAGE), o.flag("has_more") || o.int("has_more") == 1))
    }

    pub fn fetch_user_list(&self, sec_uid: &str, kind: &str, min_cursor: &str) {
        let (sec_uid, kind) = (sec_uid.to_owned(), kind.to_owned());
        if !self.has_session() {
            return self.emit(Event::UserListError { sec_uid, kind, message: lk_lang::text(NO_SESSION).into() });
        }
        let q = query![
            "count" => 30, "maxCursor" => 0, "minCursor" => if min_cursor.is_empty() { "0" } else { min_cursor }, "root_referer" => "",
            "scene" => if kind == "followers" { 67 } else { 21 }, "secUid" => enc(&sec_uid),
        ];
        self.run(move |api| async move {
            let obj = match api.get_json("/api/user/list/", &q, HOME).await {
                Ok(o) => o,
                Err(message) => return api.emit(Event::UserListError { sec_uid, kind, message }),
            };
            let status = obj.int_or("status_code", obj.int("statusCode"));
            if status != 0 {
                let message = message_or(&obj, || format!("status_code={status}"));
                return api.emit(Event::UserListError { sec_uid, kind, message });
            }
            let users = obj.list("userList").iter().filter_map(parse_list_user).collect();
            api.emit(Event::UserListReceived {
                sec_uid,
                kind,
                users,
                next_cursor: cursor_text(&obj, "minCursor"),
                has_more: obj.flag("hasMore"),
                total: obj.num("total") as i32,
            });
        });
    }

    pub fn set_follow(&self, user_id: &str, sec_uid: &str, follow: bool) {
        let user_id = user_id.to_owned();
        if !self.has_session() || user_id.is_empty() {
            let error = tr!("No hay sesión o usuario desconocido").into();
            return self.emit(Event::FollowResult { user_id, ok: false, follow_status: i32::from(!follow), error });
        }
        let t = i32::from(follow);
        let q = query![
            "action_type" => t, "channel_id" => 0, "from" => 18, "fromWeb" => 1, "from_pre" => 0, "sec_user_id" => enc(sec_uid), "type" => t,
            "user_id" => user_id,
        ];
        self.run(move |api| async move {
            api.emit(match api.sec_post("/api/commit/follow/user/", &q, HOME).await {
                Ok(o) => {
                    let status = o.int_or("follow_status", t);
                    Event::FollowResult { user_id, ok: true, follow_status: if status == 4 { 3 } else { status }, error: String::new() }
                }
                Err((code, e)) => {
                    let error = if code == 24 { tr!("TikTok no te deja seguir más cuentas por ahora").into() } else { e };
                    Event::FollowResult { user_id, ok: false, follow_status: -1, error }
                }
            });
        });
    }

    pub fn update_profile(&self, changes: ProfileChanges) {
        self.run(move |api| async move {
            let error = error_of(api.save_profile(changes).await);
            api.emit(Event::ProfileUpdateResult { ok: error.is_empty(), message: error });
        });
    }

    async fn save_profile(&self, changes: ProfileChanges) -> lk_net::Result<()> {
        let web = self.web();
        let referer = format!("https://www.tiktok.com/@{}", changes.username);
        let uri = match &changes.avatar_file {
            Some(file) => web.upload_image(file, &referer).await?,
            None => String::new(),
        };
        let fields = [
            ("signature", changes.signature),
            ("nickname", changes.nickname),
            ("avatar_uri", Some(uri).filter(|u| !u.is_empty())),
            ("tt_csrf_token", Some(web.cookie("tt_csrf_token"))),
        ];
        let form: Vec<String> = fields.into_iter().filter_map(|(k, v)| Some(format!("{k}={}", enc(&v?)))).collect();
        let path = "/api/update/profile/";
        web.account_post(path, &web.signed_url(path, &[]), &referer, FORM, form.join("&").into()).await.map(drop)
    }

    pub fn fetch_captions(&self, url: &str) {
        if url.is_empty() {
            return;
        }
        let url = url.to_owned();
        self.run(move |api| async move {
            let body = match api.web().request("GET", &url, HOME, &[], Vec::new()).await {
                Ok(r) if r.status == 200 => r.body,
                r => {
                    let error = r.map_or_else(|e| e, |r| format!("HTTP {}", r.status));
                    return api.emit(Event::CaptionsReceived { url, cues: Vec::new(), error });
                }
            };
            let cues = parse_vtt(&String::from_utf8_lossy(&body));
            let error = if cues.is_empty() { tr!("Sin subtítulos").into() } else { String::new() };
            api.emit(Event::CaptionsReceived { url, cues, error });
        });
    }

    pub fn fetch_music(&self, music_id: &str) {
        let music_id = music_id.to_owned();
        self.run(move |api| async move {
            api.emit(match api.music(&music_id).await {
                Ok(music) => Event::MusicReceived { music_id, music },
                Err(message) => Event::MusicError { music_id, message },
            });
        });
    }

    pub async fn music(&self, music_id: &str) -> Result<Music, String> {
        let q = query!["language" => lk_lang::server(), "musicId" => music_id];
        let page = format!("https://www.tiktok.com/music/sound-{music_id}");
        let obj = self.signed("GET", "/api/music/detail/", &q, &page).await?;
        if status_of(&obj, 0) != 0 {
            return Err(obj.str_or("status_msg", tr!("No se pudo cargar el sonido")).into());
        }
        let info = obj.at("musicInfo");
        let (m, a) = (info.at("music"), info.at("author"));
        let cover = m.str_or("coverLarge", m.str_or("coverMedium", "")).to_owned();
        Ok(Music {
            id: m.str_or("id", music_id).into(),
            title: m.text("title"),
            author: m.text("authorName"),
            cover_large: cover.clone(),
            cover,
            play_url: m.text("playUrl"),
            duration: m.int("duration").max(0) as u32,
            original: m.flag("original"),
            video_count: info.at("stats").num("videoCount"),
            author_username: a.text("uniqueId"),
            author_nickname: a.text("nickname"),
            author_avatar: a.text("avatarThumb"),
        })
    }

    pub async fn profile(&self, username: &str) -> Result<Profile, String> {
        self.profile_via_api(username, "").await.map_err(|e| e.message)
    }

    pub fn fetch_artist_music(&self, uid: &str, sec_uid: &str) {
        let (uid, sec_uid) = (uid.to_owned(), sec_uid.to_owned());
        self.run(move |api| async move {
            let mut songs: Vec<Song> = Vec::new();
            let mut cursor = "0".to_owned();
            for _ in 0..10 {
                let q = query!["aid" => 1233, "count" => 100, "cursor" => cursor, "user_id" => uid, "sec_user_id" => enc(&sec_uid)];
                let (o, mut error) = split(api.signed("GET", &format!("{PHONE}/original/music/list/"), &q, HOME).await);
                if error.is_empty() && o.int_or("status_code", -1) != 0 {
                    error = o.str_or("status_msg", tr!("No se pudo cargar la música")).into();
                }
                if !error.is_empty() {
                    let error = if songs.is_empty() { error } else { String::new() };
                    return api.emit(Event::ArtistMusicReceived { uid, songs, error });
                }
                for m in o.list("music") {
                    let song = parse_song(m);
                    if !song.music.id.is_empty() && !song.music.play_url.is_empty() && songs.iter().all(|s| s.music.id != song.music.id) {
                        songs.push(song);
                    }
                }
                cursor = o.num("cursor").to_string();
                if o.int("has_more") != 1 || cursor == "0" {
                    break;
                }
            }
            api.emit(Event::ArtistMusicReceived { uid, songs, error: String::new() });
        });
    }

    pub fn fetch_saved_music(&self, cursor: &str) {
        let q = query!["aid" => 1233, "count" => 30, "cursor" => if cursor.is_empty() { "0" } else { cursor }];
        self.run(move |api| async move {
            let (o, mut error) = split(api.signed("GET", &format!("{PHONE}/user/music/collect/"), &q, HOME).await);
            if error.is_empty() && o.int_or("status_code", -1) != 0 {
                error = o.str_or("status_msg", tr!("No se pudo cargar la música")).into();
            }
            let songs = o.list("mc_list").iter().map(|m| Song { saved: true, ..parse_song(m) });
            let songs = songs.filter(|s| !s.music.id.is_empty()).collect();
            let has_more = error.is_empty() && (o.flag("has_more") || o.int("has_more") == 1);
            api.emit(Event::SavedMusicReceived { songs, next_cursor: cursor_text(&o, "cursor"), has_more, error });
        });
    }

    pub fn find_stickers(&self, query: &str, cursor: i32) {
        const NONE: &str = "%7B%7D";
        let (query, word) = (query.to_owned(), query.trim().to_owned());
        let (path, q) = if word.is_empty() {
            ("sticker/popular", query!["aid" => 1233, "all_type" => true, "count" => 20, "cursor" => cursor])
        } else {
            let q = query![
                "ab_field_overrides" => NONE, "aid" => 1233, "chat_type" => 1, "effect_ab_json" => NONE, "in_house_tenor" => true, "is_search" => true,
                "language" => lk_lang::server(), "raw_keyword" => enc(&word), "scene" => 0, "sticker_ab_json" => NONE,
            ];
            ("typing_recommendation", q)
        };
        self.run(move |api| async move {
            let url = format!("https://api16-normal-c-useast1a.tiktokv.com/tiktok/v2/im/{path}");
            let (o, mut error) = split(api.signed("GET", &url, &q, HOME).await);
            if error.is_empty() && o.int_or("status_code", -1) != 0 {
                error = o.str_or("status_msg", tr!("No se pudieron cargar los stickers")).into();
            }
            let stickers = o.list("stickers").iter().filter_map(parse_found_sticker).collect();
            api.emit(Event::StickersFound { query, stickers, cursor: o.int("next_cursor"), more: o.flag("has_more"), error });
        });
    }

    pub fn fetch_profile_stickers(&self, sec_uid: &str, cursor: &str) {
        let sec_uid = sec_uid.to_owned();
        let cursor = if cursor.is_empty() { "0" } else { cursor };
        let q = query!["aid" => 1233, "count" => 20, "cursor" => cursor, "sec_user_id" => enc(&sec_uid)];
        self.run(move |api| async move {
            let url = "https://api16-normal-c-useast1a.tiktokv.com/tiktok/v1/im/video2sticker/profile/list/";
            let (o, mut error) = split(api.signed("GET", url, &q, HOME).await);
            if error.is_empty() && o.int_or("status_code", -1) != 0 {
                error = o.str_or("status_msg", tr!("No se pudieron cargar los stickers")).into();
            }
            let stickers = o.list("video_stickers").iter().filter_map(parse_profile_sticker).collect();
            api.emit(Event::ProfileStickersReceived {
                sec_uid,
                stickers,
                cursor: o.big("cursor").to_string(),
                more: o.flag("has_more"),
                error,
            });
        });
    }

    pub fn save_music(&self, music_id: &str, save: bool) {
        let music_id = music_id.to_owned();
        self.run(move |api| async move {
            let q = query!["aid" => 1233, "music_id" => music_id, "action" => i32::from(save)];
            let (o, mut error) = split(api.web().signed_json_retry("GET", &format!("{PHONE}/music/collect/"), &q, HOME, 0).await);
            if error.is_empty() && o.int_or("status_code", -1) != 0 {
                error = o.str_or("status_msg", tr!("TikTok no guardó el sonido")).into();
            }
            api.emit(Event::MusicSaved { music_id, saved: save, error });
        });
    }

    pub fn fetch_music_videos(&self, music_id: &str, cursor: &str) {
        let music_id = music_id.to_owned();
        let q = query![
            "clientABVersions" => CLIENT_AB, "count" => 30, "coverFormat" => 2, "cursor" => if cursor.is_empty() { "0" } else { cursor },
            "language" => lk_lang::server(), "musicID" => music_id,
        ];
        self.run(move |api| async move {
            let page = format!("https://www.tiktok.com/music/sound-{music_id}");
            let (o, message) = split_list(api.signed("GET", "/api/music/item_list/", &q, &page).await);
            api.emit(if message.is_empty() {
                Event::MusicVideosReceived {
                    music_id,
                    items: parse_items(o.list("itemList"), false),
                    cursor: o.any_text("cursor"),
                    has_more: o.flag("hasMore"),
                }
            } else {
                Event::MusicError { music_id, message }
            });
        });
    }
}

fn parse_song(m: &Value) -> Song {
    let url = |key: &str| m.at(key).list("url_list").first().and_then(Value::as_str).unwrap_or_default().to_owned();
    let medium = url("cover_medium");
    let music = Music {
        id: m.text("id_str"),
        title: m.str_or("title", "").trim().into(),
        author: m.text("author"),
        cover: if medium.is_empty() { url("cover_thumb") } else { medium },
        play_url: url("play_url"),
        duration: m.int("duration").max(0) as u32,
        video_count: m.int("user_count").into(),
        ..Default::default()
    };
    Song { music, saved: m.int("collect_stat") == 1 }
}

fn same_name(a: &str, b: &str) -> bool {
    a.to_lowercase() == b.to_lowercase()
}

fn cursor_text(o: &Value, key: &str) -> String {
    if o.at(key).is_string() { o.text(key) } else { o.num(key).to_string() }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn waf() {
        let (a, n) = (b"semilla", "4321");
        let c = Sha256::new_with_prefix(a).chain_update(n).finalize();
        let cs = B64.encode(json::compact(&json!({ "v": { "a": B64.encode(a), "c": B64.encode(c) }, "s": "x" })));
        let html = format!(r#"<p id="wci" class="_wafchallengeid"></p><p id="cs" class="{}"></p>SlardarWAF"#, cs.trim_end_matches('='));
        let cookie = solve_waf(html.as_bytes()).unwrap();
        assert_eq!(cookie.0, "_wafchallengeid");
        let back = json::object(&B64.decode(cookie.1).unwrap());
        assert_eq!(back.str_or("d", ""), B64.encode(n));
        assert!(solve_waf(b"<p id=\"wci\" class=\"x\"></p>").is_none());
    }

    #[test]
    fn de_la_pagina_si_no_hay_user_detail() {
        let page = r#"<script id="__UNIVERSAL_DATA_FOR_REHYDRATION__" type="application/json">{"__DEFAULT_SCOPE__":{"webapp.user-detail":{"statusCode":0,
            "userInfo":{"user":{"id":"7","uniqueId":"ana","nickname":"Ana","avatarThumb":"https://p/nueva.jpg"},"stats":{"followerCount":12}}}}}</script>"#;
        let transport: lk_net::web::Transport = std::sync::Arc::new(move |r: lk_net::Request| {
            let body = if r.url.starts_with("https://www.tiktok.com/@") { page } else { "" };
            Box::pin(async move { Ok(lk_net::Response { status: 200, body: body.into(), headers: Vec::new(), set_cookies: Vec::new() }) })
        });
        let (tx, rx) = crossbeam_channel::unbounded();
        let config = crate::Config { session_dir: std::env::temp_dir().join("lk-api-nada"), prefs: crate::Prefs::memory(), transport };
        let api = Api::with(tx, std::sync::Arc::new(|| ()), config);
        let me = User { uid: "7".into(), username: "Ana".into(), avatar: "https://p/vieja.jpg".into(), ..Default::default() };
        api.set_me(&me);
        assert!(lk_net::rt().block_on(api.own_profile(&me, false)).is_err());
        api.update_me(&lk_net::rt().block_on(api.own_profile(&me, true)).unwrap());
        assert!(matches!(rx.try_recv(), Ok(Event::MeReceived(m)) if m.avatar == "https://p/nueva.jpg" && m.nickname == "Ana"));
        api.fetch_profile("ana");
        let e = rx.recv_timeout(Duration::from_secs(10)).unwrap();
        assert!(matches!(e, Event::ProfileReceived { profile, .. } if profile.followers == 12 && !profile.partial));
    }

    #[test]
    fn los_reposts_de_un_amigo_privado() {
        let addr = |key: &str| json!({ "url_list": ["https://cdn/x", format!("https://www.tiktok.com/aweme/v1/play/?{key}")], "width": 576, "height": 1024, "url_key": key });
        let video = json!({ "aweme_id": "1", "desc": "hola", "create_time": 5, "author": { "uid": "9", "unique_id": "eva" }, "statistics": { "digg_count": 3 },
            "video": { "duration": 9776, "width": 720, "height": 1280, "play_addr": addr("a"), "play_addr_h264": addr("b"), "bit_rate": [
                { "bit_rate": 190_000, "is_bytevc1": 1, "is_h265": 1, "play_addr": addr("v_bytevc1_720p_1") },
                { "bit_rate": 460_000, "is_bytevc1": 0, "is_h265": 0, "play_addr": addr("v_h264_540p_2") },
                { "bit_rate": 90_000, "is_bytevc1": 2, "is_h265": 0, "play_addr": addr("v_bytevc2_720p_3") } ] },
            "music": { "id_str": "4", "title": "son" } });
        let photo = json!({ "aweme_id": "2", "image_post_info": { "images": [{ "display_image": { "url_list": ["https://p/1.heic", "https://p/1.jpeg"], "width": 12, "height": 14 } }] } });
        let whole = json!({ "itemInfo": { "itemStruct": { "id": "2", "music": { "playUrl": "https://m/2.mp3" },
            "imagePost": { "images": [{ "imageURL": { "urlList": ["https://p/1.jpeg"] }, "imageWidth": 12, "imageHeight": 14 }] } } } });
        let asked = std::sync::Arc::new(parking_lot::Mutex::new(Vec::new()));
        let log = asked.clone();
        let transport: lk_net::web::Transport = std::sync::Arc::new(move |r: lk_net::Request| {
            let body = if r.url.contains("/api/repost/item_list/") {
                json!({ "statusCode": 10222 })
            } else if r.url.contains("/upvote/item/list/") {
                let first = r.url.contains("offset=0&");
                log.lock().push(first);
                json!({ "status_code": 0, "has_more": first, "aweme_list": if first { json!([video, photo]) } else { json!([]) } })
            } else if r.url.contains("/api/item/detail/") {
                whole.clone()
            } else {
                json!({})
            };
            Box::pin(async move { Ok(lk_net::Response { status: 200, body: body.to_string().into(), ..Default::default() }) })
        });
        let (tx, rx) = crossbeam_channel::unbounded();
        let config = crate::Config { session_dir: std::env::temp_dir().join("lk-api-nada"), prefs: crate::Prefs::memory(), transport };
        let api = Api::with(tx, std::sync::Arc::new(|| ()), config);
        api.state().has_session = true;
        let page = |cursor: &str| {
            api.fetch_reposts("8", "s8", cursor);
            loop {
                match rx.recv_timeout(Duration::from_secs(10)).unwrap() {
                    Event::UserVideosReceived { kind, items, next_cursor, has_more, .. } if kind == "reposts" => {
                        return (items, next_cursor, has_more);
                    }
                    Event::UserVideosError { message, .. } => panic!("{message}"),
                    _ => {}
                }
            }
        };
        let (items, next, more) = page("0");
        assert_eq!((items.len(), next.as_str(), more), (2, "app:20", true));
        let v = &items[0];
        assert_eq!((v.author.username.as_str(), v.time, v.stats.likes, v.video.duration, v.music.id.as_str()), ("eva", 5, 3, 9, "4"));
        assert!(v.video.play_url.ends_with("/play/?b"));
        assert_eq!(v.video.qualities.iter().map(|q| (q.p, q.hevc)).collect::<Vec<_>>(), [(720, true), (540, false)]);
        assert_eq!((items[1].video.images.len(), items[1].video.play_url.as_str()), (1, "https://m/2.mp3"));
        let (items, _, more) = page(&next);
        assert!(items.is_empty() && !more);
        assert_eq!(*asked.lock(), [true, false]);
    }

    #[test]
    fn repostear() {
        let asked = std::sync::Arc::new(parking_lot::Mutex::new(Vec::new()));
        let log = asked.clone();
        let transport: lk_net::web::Transport = std::sync::Arc::new(move |r: lk_net::Request| {
            if r.method == "POST" {
                log.lock().push(
                    r.url.split('&').next().unwrap().replace("https://www.tiktok.com", "")
                        + if r.url.contains("item_id=5") { " 5" } else { "" },
                );
            }
            let video = |id: &str| json!({ "id": id, "video": { "playAddr": "https://v/1", "duration": 5 }, "item_control": { "can_repost": id == "1" } });
            let body = if r.url.contains("/api/repost/item_list/") {
                json!({ "statusCode": 0, "itemList": [video("1"), video("2")] })
            } else if r.url.contains("/upvote/delete") {
                json!({ "status_code": 4, "status_msg": "no" })
            } else {
                json!({ "status_code": 0 })
            };
            Box::pin(async move { Ok(lk_net::Response { status: 200, body: body.to_string().into(), ..Default::default() }) })
        });
        let (tx, rx) = crossbeam_channel::unbounded();
        let config = crate::Config { session_dir: std::env::temp_dir().join("lk-api-nada"), prefs: crate::Prefs::memory(), transport };
        let api = Api::with(tx, std::sync::Arc::new(|| ()), config);
        api.set_me(&User { uid: "7".into(), sec_uid: "yo".into(), ..Default::default() });
        api.state().has_session = true;
        let wait = || loop {
            match rx.recv_timeout(Duration::from_secs(10)).unwrap() {
                Event::RepostResult { item_id, reposted, ok, error } => return (item_id, reposted, ok, error),
                _ => continue,
            }
        };
        api.set_repost("5", true);
        assert_eq!(wait(), ("5".into(), true, true, String::new()));
        api.set_repost("5", false);
        assert_eq!(wait(), ("5".into(), false, false, "no".into()));
        let asked = asked.lock().clone();
        assert!(asked[0].starts_with("/tiktok/v1/upvote/publish?") && asked[1].starts_with("/tiktok/v1/upvote/delete?"), "{asked:?}");
        assert!(asked.iter().all(|a| a.ends_with(" 5")), "{asked:?}");

        for (uid, sec_uid, mine) in [("7", "yo", true), ("8", "otro", false)] {
            api.fetch_reposts(uid, sec_uid, "0");
            let items = loop {
                if let Event::UserVideosReceived { items, .. } = rx.recv_timeout(Duration::from_secs(10)).unwrap() {
                    break items;
                }
            };
            assert_eq!(items.iter().map(|i| i.no_repost).collect::<Vec<_>>(), [false, true]);
            assert!(items.iter().all(|i| (i.reposters == ["yo"]) == mine));
            let again = crate::compat::item_from_map(&crate::compat::item_to_map(&items[1]));
            assert_eq!((&again.reposters, again.no_repost), (&items[1].reposters, true));
        }
        let raw = json!({ "id": "1", "video": { "playAddr": "https://v/1" }, "repostList": [{ "secUid": "a" }, { "secUid": "yo" }] });
        assert_eq!(crate::parse_item(&raw, false).unwrap().reposters, ["a", "yo"]);
    }

    #[test]
    fn la_cuenta_insiste() {
        let asked = std::sync::Arc::new(std::sync::atomic::AtomicUsize::new(0));
        let count = asked.clone();
        let transport: lk_net::web::Transport = std::sync::Arc::new(move |r: lk_net::Request| {
            let info = r.url.contains("/passport/web/account/info/");
            let down = info && count.fetch_add(1, std::sync::atomic::Ordering::SeqCst) < 1;
            let body = if info { r#"{"message":"success","data":{"user_id_str":"7","username":"ana","screen_name":"Ana"}}"# } else { "" };
            Box::pin(async move {
                if down { Err("sin red".into()) } else { Ok(lk_net::Response { status: 200, body: body.into(), ..Default::default() }) }
            })
        });
        let (tx, rx) = crossbeam_channel::unbounded();
        let config = crate::Config { session_dir: std::env::temp_dir().join("lk-api-nada"), prefs: crate::Prefs::memory(), transport };
        let api = Api::with(tx, std::sync::Arc::new(|| ()), config);
        api.fetch_me();
        assert!(matches!(rx.recv_timeout(Duration::from_secs(5)), Ok(Event::MeError(_))));
        assert!(matches!(rx.recv_timeout(Duration::from_secs(10)), Ok(Event::MeReceived(m)) if m.username == "ana"));
        asked.store(0, std::sync::atomic::Ordering::SeqCst);
        api.fetch_me();
        assert!(matches!(rx.recv_timeout(Duration::from_secs(5)), Ok(Event::MeError(_))));
        api.drop_expired_session();
        std::thread::sleep(Duration::from_secs(5));
        assert!(!rx.try_iter().any(|e| matches!(e, Event::MeReceived(m) if !m.uid.is_empty())));
    }
}
