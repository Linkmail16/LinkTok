use crate::chat::GiftList;
use crate::types::*;
use crate::{Core, Event};
use lk_lang::tr;
use lk_model::{LiveRoom, User, live_room};
use lk_net::{Request, Response};
use serde_json::{Value, json};
use std::collections::HashMap;
use std::sync::atomic::Ordering;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

const WWW: &str = "https://www.tiktok.com";
const ENTER: &str = "/webcast/room/enter/";
const CAPTCHA: [&str; 2] = ["x-vc-bdturing-parameters", "bdturing-verify"];
const JSON: &str = "application/json; charset=UTF-8";

pub fn enc(v: &str) -> String {
    let mut out = String::with_capacity(v.len());
    for b in v.bytes() {
        if b.is_ascii_alphanumeric() || b"-._~".contains(&b) {
            out.push(b.into());
        } else {
            out += &format!("%{b:02X}");
        }
    }
    out
}

pub fn headers(list: &[(&str, &str)]) -> Vec<(String, String)> {
    list.iter().map(|&(k, v)| (k.into(), v.into())).collect()
}

fn now_ms() -> i64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_millis() as i64)
}

fn text(v: &Value) -> String {
    v.as_str().unwrap_or_default().to_owned()
}

fn int(v: &Value) -> i64 {
    int_or(v, 0)
}

fn int_or(v: &Value, or: i64) -> i64 {
    v.as_i64().or_else(|| v.as_f64().map(|f| f as i64)).unwrap_or(or)
}

fn list(v: &Value) -> &[Value] {
    v.as_array().map_or(&[], Vec::as_slice)
}

fn flag(v: &Value) -> bool {
    v.as_bool().unwrap_or(false)
}

pub fn signed_url(base: &str, user_agent: &str, body: &[u8]) -> String {
    let options = lk_net::sign::SignOptions::default();
    let query = base.split_once('?').map_or("", |(_, q)| q);
    let query: Vec<_> = query.split('&').filter(|p| !p.starts_with("msToken=")).collect();
    let dyno = lk_net::sign::dynosaur(&query.join("&"), body, user_agent, &options);
    let url = format!("{base}&X-Dynosaur={}&X-Bogus=1", enc(&dyno));
    let gnarly = lk_net::sign::gnarly(&url, body, user_agent, &options);
    format!("{url}&X-Gnarly={}", enc(&gnarly))
}

pub fn read_json(r: &Response) -> Result<Value, String> {
    if r.status != 200 {
        return Err(format!("HTTP {}", r.status));
    }
    let o: Value = serde_json::from_slice(&r.body).unwrap_or_default();
    if o.as_object().is_none_or(|m| m.is_empty()) {
        return Err(tr!("Respuesta vacía de TikTok").into());
    }
    if int_or(&o["status_code"], -1) == 0 {
        return Ok(o);
    }
    let messages = [&o["data"]["message"], &o["data"]["prompts"], &o["status_msg"]];
    let message = messages.iter().filter_map(|m| m.as_str()).find(|m| !m.is_empty());
    Err(message.map_or_else(|| tr!("Error %1 de TikTok", int(&o["status_code"])), str::to_owned))
}

fn user_from_json(u: &Value) -> User {
    User {
        uid: text(&u["id_str"]),
        nickname: text(&u["nickname"]),
        username: text(&u["display_id"]),
        sec_uid: text(&u["sec_uid"]),
        avatar: live_room::first_url(&u["avatar_thumb"]),
        ..Default::default()
    }
}

pub fn parse_feed(key: String, o: &Value) -> Event {
    let rooms: Vec<LiveRoom> = list(&o["data"])
        .iter()
        .filter(|it| int(&it["type"]) == 1)
        .map(|it| live_room::from_json(&it["data"]))
        .filter(|r| !r.id.is_empty() && !r.streams.is_empty())
        .collect();
    let extra = &o["extra"];
    let more = extra.get("has_more").is_none_or(flag);
    Event::FeedReceived { key, max_time: int(&extra["max_time"]).to_string(), has_more: more && !rooms.is_empty(), rooms }
}

pub fn parse_categories(o: &Value) -> Vec<CategoryGroup> {
    let item = |s: &Value| Category {
        name: text(&s["tab_name"]),
        tag: text(&s["tab_type"]),
        cover: text(&s["cover_url"]),
        viewers: int(&s["viewer_count"]),
        game: matches!(s["rank_type"].as_str(), Some("hot_game" | "operation")),
    };
    let group = |g: &Value| CategoryGroup {
        name: text(&g["tab_name"]),
        kind: text(&g["tab_type"]),
        hidden: flag(&g["is_not_show_tab"]),
        items: list(&g["sub_tabs"]).iter().map(item).collect(),
    };
    list(&o["data"]).iter().map(group).collect()
}

pub fn parse_subscription(o: &Value) -> Subscription {
    let mut out = Subscription::default();
    for p in list(&o["data"]["package_privilege_list"]) {
        let (sum, price) = (&p["package_summary"], &p["package_summary"]["price_info"]);
        if flag(&sum["is_hidden"]) {
            continue;
        }
        let amount = price["local_price_amount_micros"].as_f64().unwrap_or(0.0) / 1e6;
        let name = text(&sum["name"]);
        out.plans.push(Plan {
            name: if name.is_empty() { tr!("Mensual").into() } else { name },
            price: if amount > 0.0 {
                format!("{}{amount:.2} {}", text(&price["local_currency_symbol"]), text(&price["local_currency"]))
            } else {
                String::new()
            },
        });
        for perk in list(&p["smb_perks_combination"]).iter().flat_map(|g| list(&g["perk_list"])) {
            let title = text(&perk["perk_title"]);
            if !title.is_empty() && !out.perks.contains(&title) {
                out.perks.push(title);
            }
        }
    }
    out
}

pub fn parse_card(o: &Value) -> UserCard {
    let (u, follow) = (&o["data"], &o["data"]["follow_info"]);
    let badge = |b: &Value| {
        let combine = &b["combine"];
        let badge = CardBadge {
            scene: int(&b["scene_type"]) as i32,
            text: text(&combine["str"]),
            icon: live_room::first_url(&combine["icon"]),
            color: text(&combine["background"]["background_color_code"]),
            level: text(&b["privilege_log_extra"]["level"]),
        };
        (!badge.icon.is_empty() || !badge.text.is_empty()).then_some(badge)
    };
    UserCard {
        user: User { verified: flag(&u["verified"]), sec_uid: String::new(), ..user_from_json(u) },
        bio: text(&u["bio_description"]),
        followers: int_or(&follow["follower_count"], -1),
        following: int_or(&follow["following_count"], -1),
        likes: int_or(&u["author_stats"]["video_total_favorite_count"], -1),
        badges: list(&u["badge_list"]).iter().filter_map(badge).collect(),
    }
}

pub fn parse_user_room(o: &Value) -> Result<LiveRoom, String> {
    let (u, room) = (&o["data"]["user"], &o["data"]["liveRoom"]);
    if text(&u["roomId"]).is_empty() || int(&room["status"]) != 2 {
        return Err(tr!("No está en vivo").into());
    }
    Ok(live_room::from_json(&json!({
        "id_str": u["roomId"], "title": room["title"], "status": 2,
        "user_count": room["liveRoomStats"]["userCount"],
        "cover": { "url_list": [room["coverUrl"]] },
        "stream_url": { "live_core_sdk_data": { "pull_data": room["streamData"]["pull_data"] } },
        "owner": {
            "id_str": u["id"], "nickname": u["nickname"], "display_id": u["uniqueId"], "sec_uid": u["secUid"],
            "avatar_thumb": { "url_list": [u["avatarThumb"]] },
        },
    })))
}

pub fn parse_viewers(o: &Value, viewers: i64) -> (Vec<LiveUser>, i64) {
    let d = &o["data"];
    let user = |r: &Value| LiveUser {
        user: user_from_json(&r["user"]),
        rank: int(&r["rank"]) as i32,
        score: int(&r["score"]) as i32,
        ..Default::default()
    };
    (list(&d["ranks"]).iter().map(user).collect(), int_or(&d["total"], viewers))
}

pub fn parse_guests(o: &Value) -> HashMap<String, Guest> {
    let guest = |g: &Value| (text(&g["linkmic_id_str"]), Guest { user: user_from_json(&g["user"]), coins: int(&g["fan_ticket"]) });
    list(&o["data"]["multi_guest_linkmic_info"]["linked_users"]).iter().map(guest).collect()
}

pub fn parse_gift_list(o: &Value) -> GiftList {
    let gift =
        |g: &Value| (int(&g["id"]).to_string(), (text(&g["name"]), int(&g["diamond_count"]) as i32, text(&g["image"]["url_list"][0])));
    list(&o["data"]["gifts"]).iter().map(gift).filter(|(_, g)| !g.0.is_empty()).collect()
}

pub fn parse_ended(o: &Value, room_id: &str) -> bool {
    list(&o["data"]).iter().any(|r| r["room_id_str"] == room_id && !flag(&r["alive"]))
}

#[derive(Clone, Default)]
pub struct Call<'a> {
    pub host: Option<&'a str>,
    pub params: &'a [(&'a str, String)],
    pub body: Option<(&'a str, Vec<u8>)>,
    pub headers: Vec<(String, String)>,
}

impl Core {
    pub fn is_anonymous(&self) -> bool {
        self.anonymous.load(Ordering::Relaxed)
    }

    pub fn cookies(&self) -> String {
        if self.is_anonymous() && self.account.has_session() { String::new() } else { self.account.cookie_header() }
    }

    pub fn server(&self, host: Option<&str>) -> String {
        host.map_or_else(|| self.account.servers().webcast, Into::into)
    }

    pub fn absorb(&self, r: &Response) {
        if !r.set_cookies.is_empty() && !(self.is_anonymous() && self.account.has_session()) {
            self.account.absorb_set_cookies(&r.set_cookies);
        }
    }

    async fn webcast(&self, path: &str, call: Call<'_>) -> Result<Response, String> {
        self.account.servers_ready().await;
        let reads = call.body.is_none() || path == ENTER;
        let r = self.webcast_as(path, call.clone(), false).await?;
        let captcha = CAPTCHA.iter().any(|h| !r.header(h).is_empty());
        if reads && r.status == 200 && r.body.is_empty() && !captcha { self.webcast_as(path, call, true).await } else { Ok(r) }
    }

    async fn webcast_as(&self, path: &str, call: Call<'_>, fresh: bool) -> Result<Response, String> {
        let mut params = call.params.to_vec();
        if !params.iter().any(|p| p.0 == "device_type") {
            params.push(("device_type", "web_h264".into()));
        }
        if self.is_anonymous() {
            params.push(("user_is_login", "false".into()));
        }
        let token = if fresh { String::new() } else { self.account.ms_token() };
        let query = self.account.web_query(&params);
        let base = format!("{}{path}?{query}&msToken={token}", self.server(call.host));
        let user_agent = self.account.user_agent();
        let method = if call.body.is_some() { "POST" } else { "GET" };
        let (content_type, body) = call.body.unwrap_or_default();
        let mut list = headers(&[
            ("User-Agent", &user_agent),
            ("Accept", "application/json, text/plain, */*"),
            ("Accept-Language", lk_lang::accept_language()),
            ("Origin", WWW),
            ("Referer", "https://www.tiktok.com/"),
            ("Sec-Fetch-Site", if call.host.is_none() { "same-site" } else { "same-origin" }),
            ("Sec-Fetch-Mode", "cors"),
            ("Sec-Fetch-Dest", "empty"),
        ]);
        if !content_type.is_empty() {
            list.push(("Content-Type".into(), content_type.into()));
        }
        list.extend(call.headers);
        log::debug!("{method} {path}");
        let request = Request {
            method,
            url: signed_url(&base, &user_agent, &body),
            headers: list,
            cookie: if fresh { lk_net::web::without_token(&self.cookies()) } else { self.cookies() },
            body,
            timeout: Duration::from_secs(30),
            progress: None,
        };
        let r = lk_net::send(request).await?;
        self.absorb(&r);
        let captcha = CAPTCHA.map(|h| r.header(h));
        if let Some(c) = captcha.iter().find(|c| !c.is_empty()) {
            self.emit(vec![Event::CaptchaRequired((*c).to_owned())]);
        }
        Ok(r)
    }

    async fn json(&self, path: &str, params: &[(&str, String)]) -> Result<Value, String> {
        read_json(&self.webcast(path, Call { params, ..Default::default() }).await?)
    }

    pub async fn feed(&self, key: String, channel_id: i32, req_from: String, tag: String, max_time: String) {
        let params = [
            ("channel_id", channel_id.to_string()),
            ("content_type", "0".into()),
            ("cpu_number", "12".into()),
            ("device_type", "web_h264".into()),
            ("from_page", String::new()),
            ("is_non_personalized", "0".into()),
            ("max_time", if max_time.is_empty() { "0".into() } else { max_time }),
            ("related_live_tag", enc(&tag)),
            ("req_from", req_from),
        ];
        self.emit(vec![match self.json("/webcast/feed/", &params).await {
            Ok(o) => parse_feed(key, &o),
            Err(message) => Event::FeedError { key, message },
        }]);
    }

    pub async fn categories(&self, scene: i32) {
        let o = self.json("/webcast/feed/drawer_tabs/", &[("scene", scene.to_string())]).await;
        let groups = o.map(|o| parse_categories(&o)).unwrap_or_default();
        self.emit(vec![Event::CategoriesReceived { scene, groups }]);
    }

    pub async fn enter_info(&self, room_id: &str) -> Result<LiveRoom, String> {
        let form = format!("enter_source={}&room_id={room_id}", enc("homepage_hot-live_cell"));
        let body = Some(("application/x-www-form-urlencoded; charset=UTF-8", form.into_bytes()));
        let o = read_json(&self.webcast(ENTER, Call { body, ..Default::default() }).await?)?;
        Ok(live_room::from_json(&o["data"]))
    }

    pub async fn user_room(&self, username: &str) -> Result<LiveRoom, String> {
        let params = [("sourceType", "54".into()), ("uniqueId", enc(username))];
        let r = self.webcast("/api-live/user/room", Call { host: Some(WWW), params: &params, ..Default::default() }).await?;
        if r.status != 200 {
            return Err(format!("HTTP {}", r.status));
        }
        parse_user_room(&serde_json::from_slice::<Value>(&r.body).map_err(|_| tr!("Respuesta vacía de TikTok"))?)
    }

    pub async fn guests(&self, room_id: &str) -> Result<HashMap<String, Guest>, String> {
        let params = [("room_id", room_id.to_owned()), ("live_id", "12".into()), ("app_id", "1988".into())];
        Ok(parse_guests(&self.json("/webcast/linkmic_multi_guest/webapp/audience_room_enter_backup/", &params).await?))
    }

    pub async fn gift_list(&self, room_id: &str) -> Result<GiftList, String> {
        Ok(parse_gift_list(&self.json("/webcast/gift/list/", &[("room_id", room_id.to_owned())]).await?))
    }

    pub async fn room_owner(&self, room_id: &str) -> Result<User, String> {
        let o = self.json("/webcast/room/info/", &[("room_id", room_id.to_owned())]).await?;
        Ok(user_from_json(&o["data"]["owner"]))
    }

    pub async fn ended(&self, room_id: &str) -> Result<bool, String> {
        let params = [("room_ids", room_id.to_owned()), ("live_id", "12".into()), ("app_id", "1988".into())];
        Ok(parse_ended(&self.json("/webcast/room/check_alive/", &params).await?, room_id))
    }

    pub async fn creator(&self, uid: &str, sec_uid: &str) -> Result<bool, String> {
        let params = [("anchor_id", uid.into()), ("sec_target_uid", enc(sec_uid)), ("target_uid", uid.into())];
        Ok(flag(&self.json("/webcast/user/", &params).await?["data"]["subscribe_info"]["qualification"]))
    }

    pub async fn subscription(&self, uid: &str, sec_uid: &str) -> Result<Subscription, String> {
        let params = [("anchor_id", uid.into()), ("sec_anchor_id", enc(sec_uid))];
        Ok(parse_subscription(&self.json("/webcast/sub/privilege/get_sub_privilege_detail", &params).await?))
    }

    pub async fn user_card(&self, uid: &str) -> Result<UserCard, String> {
        if uid.is_empty() || uid == "0" {
            return Err(tr!("Usuario desconocido").into());
        }
        let params = [
            ("current_room_id", self.state.lock().room.id.clone()),
            ("owner_user_id", self.account.me().uid),
            ("request_from", "profile_card_v2".into()),
            ("target_uid", uid.into()),
        ];
        Ok(parse_card(&self.json("/webcast/user/", &params).await?))
    }

    pub async fn viewers(&self, generation: u64) {
        let Some((room_id, anchor_id)) = self.with_room(generation, |s, _| (s.room.id.clone(), s.anchor_id.clone())) else { return };
        if room_id.is_empty() || anchor_id.is_empty() {
            return;
        }
        let params = [("anchor_id", anchor_id), ("room_id", room_id.clone()), ("source", "0".into())];
        let Ok(o) = self.json("/webcast/ranklist/online_audience/", &params).await else { return };
        self.with_room(generation, |s, out| {
            let (users, total) = parse_viewers(&o, s.room.viewers);
            out.push(Event::ViewersReceived { room_id, users, total });
        });
    }

    pub async fn chat(&self, room_id: &str, content: &str) -> Result<ChatEvent, String> {
        let head = Request {
            method: "HEAD",
            url: format!("{}/webcast/room/chat/", self.server(None)),
            headers: headers(&[
                ("User-Agent", &self.account.user_agent()),
                ("Accept", "*/*"),
                ("Origin", WWW),
                ("Referer", "https://www.tiktok.com/"),
                ("x-secsdk-csrf-request", "1"),
                ("x-secsdk-csrf-version", "1.2.22"),
            ]),
            cookie: self.cookies(),
            body: Vec::new(),
            timeout: Duration::from_secs(30),
            progress: None,
        };
        let head = lk_net::send(head).await.unwrap_or_default();
        let token = head.header("x-ware-csrf-token").split(',').nth(1).unwrap_or_default();
        let now = now_ms();
        let body = json!({
            "client_start_timestamp_millisecond": now, "content": content, "emotes_with_index": "",
            "input_type": 0, "room_id": room_id,
        });
        let params = [
            ("client_start_timestamp_millisecond", now.to_string()),
            ("content", enc(content)),
            ("emotes_with_index", String::new()),
            ("input_type", "0".into()),
            ("room_id", room_id.into()),
        ];
        let headers = if token.is_empty() { Vec::new() } else { headers(&[("x-secsdk-csrf-token", token)]) };
        let call = Call { host: None, params: &params, body: Some((JSON, body.to_string().into_bytes())), headers };
        let o = read_json(&self.webcast("/webcast/room/chat/", call).await?)?;
        let d = &o["data"];
        let id = text(&d["msg_id_str"]);
        if !id.is_empty() {
            self.state.lock().room.remember_seen(&id);
        }
        Ok(ChatEvent {
            id,
            text: text(&d["content"]),
            user: LiveUser { user: user_from_json(&d["user"]), ..Default::default() },
            mine: true,
            time: now_ms(),
            ..Default::default()
        })
    }

    pub async fn like(&self, room_id: &str, anchor_id: &str, count: i32) {
        let body = json!({ "count": count, "enter_from": "live", "room_id": room_id, "to_uid": anchor_id });
        let body = Some((JSON, body.to_string().into_bytes()));
        let _ = self.webcast("/webcast/room/like/", Call { body, ..Default::default() }).await;
    }
}
