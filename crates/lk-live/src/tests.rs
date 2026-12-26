use crate::chat::Room;
use crate::types::*;
use crate::{Live, api, pb, room};
use lk_model::{LiveRoom, User};
use lk_net::{Account, AccountEvent, BoxFuture, Response};
use serde_json::{Value, json};
use std::collections::HashMap;
use std::sync::Arc;

fn badge(b: &Option<Badge>) -> Value {
    b.as_ref().map_or(json!({}), |b| json!({ "text": b.text, "icon": b.icon, "color": b.color }))
}

fn user(u: &LiveUser, full: bool, ranked: bool) -> Value {
    let mut v = json!({ "id": u.user.uid, "nickname": u.user.nickname, "username": u.user.username, "secUid": u.user.sec_uid, "avatar": u.user.avatar });
    if full {
        v["level"] = badge(&u.level);
        v["fans"] = badge(&u.fans);
    }
    if ranked {
        v["rank"] = u.rank.into();
        v["score"] = u.score.into();
    }
    v
}

fn chat_event(e: &ChatEvent) -> Value {
    let mut v = json!({ "kind": e.kind, "id": e.id, "time": e.time });
    let mut set = |k: &str, x: Value| v[k] = x;
    if e.kind != ChatKind::System {
        set("user", user(&e.user, true, false));
    }
    match e.kind {
        ChatKind::Chat | ChatKind::System => set("text", json!(e.text)),
        ChatKind::Like => set("count", json!(e.count)),
        ChatKind::Emote => set("image", json!(e.image)),
        ChatKind::Gift => {
            set("gift", json!(e.gift));
            set("describe", json!(e.describe));
            set("image", json!(e.image));
            set("count", json!(e.count));
            set("diamonds", json!(e.diamonds));
            set("done", json!(e.done));
            set("combo", json!(e.combo));
        }
        _ => {}
    }
    v
}

fn live_room(r: &LiveRoom) -> Value {
    let index = |i: usize| if r.streams.is_empty() { -1 } else { i as i64 };
    let stream = |s: &lk_model::LiveStream| {
        let mut v = json!({ "key": s.key, "label": s.label, "url": s.url, "height": s.height, "codec": s.codec });
        if s.key.ends_with(['1', '2']) {
            v.as_object_mut().unwrap().remove("codec");
        }
        v
    };
    json!({
        "kind": "live", "id": r.id, "title": r.title, "viewers": r.viewers, "likes": r.likes, "status": r.status,
        "cover": r.cover, "hashtag": r.hashtag, "landscape": r.landscape,
        "stream": index(r.stream), "previewStream": index(r.preview_stream),
        "streams": r.streams.iter().map(stream).collect::<Vec<_>>(),
        "owner": {
            "id": r.owner.uid, "username": r.owner.username, "nickname": r.owner.nickname, "secUid": r.owner.sec_uid,
            "avatar": r.owner.avatar, "following": r.owner.relation > 0,
        },
    })
}

fn split<T>(r: &Result<T, String>, f: impl Fn(&T) -> Value) -> (Value, String) {
    match r {
        Ok(v) => (f(v), String::new()),
        Err(e) => (json!({}), e.clone()),
    }
}

fn signal(e: &Event, room: &Room) -> Value {
    match e {
        Event::ChatReadyChanged => json!(["ready", room.chat_ready]),
        Event::StatsChanged => json!(["stats"]),
        Event::RoomEnded { room_id } => json!(["ended", room_id]),
        Event::ChatEvents { room_id, events, history } => {
            json!(["chat", room_id, events.iter().map(chat_event).collect::<Vec<_>>(), history])
        }
        Event::HistoryDone { room_id, has_more } => json!(["history", room_id, has_more]),
        Event::ViewersReceived { room_id, users, total } => {
            let full = users.iter().any(|u| u.level.is_some() || u.fans.is_some());
            json!(["viewers", room_id, users.iter().map(|u| user(u, full, true)).collect::<Vec<_>>(), total])
        }
        Event::FeedReceived { key, rooms, max_time, has_more } => {
            json!(["feed", key, rooms.iter().map(live_room).collect::<Vec<_>>(), max_time, has_more])
        }
        Event::FeedError { key, message } => json!(["feedError", key, message]),
        Event::CategoriesReceived { scene, groups } => {
            let item = |c: &Category| json!({ "name": c.name, "tag": c.tag, "cover": c.cover, "viewers": c.viewers, "game": c.game });
            let group = |g: &CategoryGroup| json!({ "name": g.name, "type": g.kind, "hidden": g.hidden, "items": g.items.iter().map(item).collect::<Vec<_>>() });
            json!(["categories", scene, groups.iter().map(group).collect::<Vec<_>>()])
        }
        Event::UserCardReceived { uid, result } => {
            let (card, error) = split(result, |c| {
                json!({
                    "id": c.user.uid, "username": c.user.username, "nickname": c.user.nickname, "avatar": c.user.avatar,
                    "verified": c.user.verified, "bio": c.bio, "followers": c.followers, "following": c.following, "likes": c.likes,
                    "badges": c.badges,
                })
            });
            json!(["card", uid, card, error])
        }
        Event::CreatorReceived { uid, subscription } => json!(["creator", uid, subscription]),
        Event::SubscriptionReceived { uid, result } => {
            let (info, error) = split(result, |s| json!(s));
            json!(["subscription", uid, info, error])
        }
        Event::UserRoomReceived { username, result } => {
            let (room, error) = split(result, |r| live_room(r));
            json!(["userRoom", username, room, error])
        }
        other => panic!("aviso inesperado: {other:?}"),
    }
}

fn unhex(s: &str) -> Vec<u8> {
    (0..s.len()).step_by(2).map(|i| u8::from_str_radix(&s[i..i + 2], 16).unwrap()).collect()
}

fn hex(b: &[u8]) -> String {
    b.iter().map(|b| format!("{b:02x}")).collect()
}

#[test]
fn same_as_cpp() {
    lk_lang::place::pretend("CO", "America/Bogota", -18000);
    let cases: Vec<Value> = serde_json::from_str(include_str!("../tests/fixtures/cpp.json")).unwrap();
    let mut r = Room::default();
    r.fetch_interval = 1000;
    r.gifts.lock().start("es");
    let gift = |id: &str, name: &str, coins, image: &str| (id.to_owned(), (name.to_owned(), coins, image.to_owned()));
    let known = [gift("5655", "Flor", 1, "https://p/flor.webp"), gift("12853", "Nave", 21000, "https://p/nave.webp")];
    r.gifts.lock().finish("es", Some(known.into()));
    for c in &cases {
        let name = c["name"].as_str().unwrap();
        let raw = unhex(c["hex"].as_str().unwrap_or_default());
        let body = c["body"].as_str().map_or_else(|| c["body"].to_string(), str::to_owned);
        let response = Response { status: 200, body: body.into(), ..Default::default() };
        let read = || api::read_json(&response);
        let (mut out, mut sent) = (Vec::new(), Vec::new());
        match c["op"].as_str().unwrap() {
            "enter" => {
                r.id = c["id"].as_str().unwrap().into();
                r.push_server = c["state"][4].as_str().unwrap().into();
                let query = room::ws_query(lk_net::USER_AGENT, &r.id);
                assert_eq!(format!("{}?{query}", r.push_server), c["url"]);
                sent = vec![r.enter_frame(), r.heartbeat_frame()];
            }
            "im" => r.handle_im(&raw, c["history"].as_bool().unwrap(), &mut out),
            "ws" => sent.extend(r.on_frame(&raw, &mut out).1),
            "feed" => out.push(match read() {
                Ok(o) => api::parse_feed("k".into(), &o),
                Err(message) => Event::FeedError { key: "k".into(), message },
            }),
            "categories" => out.push(Event::CategoriesReceived { scene: 1, groups: api::parse_categories(&read().unwrap()) }),
            "card" => out.push(Event::UserCardReceived { uid: "99".into(), result: read().map(|o| Box::new(api::parse_card(&o))) }),
            "creator" => out.push(Event::CreatorReceived {
                uid: "7".into(),
                subscription: read().unwrap()["data"]["subscribe_info"]["qualification"] == true,
            }),
            "subscription" => {
                out.push(Event::SubscriptionReceived { uid: "7".into(), result: read().map(|o| api::parse_subscription(&o)) })
            }
            "userRoom" => {
                let result = api::parse_user_room(&serde_json::from_slice(&response.body).unwrap()).map(Box::new);
                out.push(Event::UserRoomReceived { username: "ana".into(), result });
            }
            "viewers" => {
                let (users, total) = api::parse_viewers(&read().unwrap(), r.viewers);
                out.push(Event::ViewersReceived { room_id: r.id.clone(), users, total });
            }
            "imQuery" => {
                (r.cursor, r.internal_ext) = ("a b/ñ".into(), "x:1|y=2".into());
                let query = |extra| room::im_query(lk_net::USER_AGENT, &r.id, &r.cursor, &r.internal_ext, extra);
                assert_eq!(query(vec![("last_rtt", "-1".into())]), c["query"][0]);
                let history =
                    vec![("history_comment_count", "20".into()), ("history_comment_cursor", api::enc("7_1/=")), ("last_rtt", "0".into())];
                assert_eq!(query(history), c["query"][1]);
            }
            op => panic!("{op}"),
        }
        let signals: Vec<_> = out.iter().map(|e| signal(e, &r)).collect();
        assert_eq!(json!(signals), c["signals"], "{name}: señales");
        assert_eq!(json!(sent.iter().map(|b| hex(b)).collect::<Vec<_>>()), c["sent"], "{name}: frames");
        let state = json!([r.viewers, r.likes, r.cursor, r.internal_ext, r.push_server, r.history_cursor, r.fetch_interval, r.chat_ready]);
        assert_eq!(state, c["state"], "{name}: estado");
    }
}

#[test]
fn forgets_old_ids() {
    let mut r = Room::default();
    assert!((0..5001).all(|i| r.remember_seen(&i.to_string())));
    assert!(!r.remember_seen("1") && r.remember_seen("0") && r.remember_seen("1"));
}

#[test]
fn error_texts() {
    let read = |status, body: &'static str| api::read_json(&Response { status, body: body.into(), ..Default::default() });
    assert_eq!(read(403, "{}"), Err("HTTP 403".into()));
    assert_eq!(read(200, ""), Err("Respuesta vacía de TikTok".into()));
    assert_eq!(read(200, r#"{"data":{}}"#), Err("Error 0 de TikTok".into()));
    assert_eq!(read(200, r#"{"status_code":1,"status_msg":"no"}"#), Err("no".into()));
}

struct Nobody(&'static str);
impl Account for Nobody {
    fn has_session(&self) -> bool {
        false
    }

    fn me(&self) -> User {
        User::default()
    }

    fn cookie_header(&self) -> String {
        String::new()
    }

    fn cookie(&self, name: &str) -> String {
        if name == lk_net::web::COUNTRY { self.0.into() } else { String::new() }
    }

    fn device_id(&self) -> String {
        String::new()
    }

    fn verify_fp(&self) -> String {
        String::new()
    }

    fn user_agent(&self) -> String {
        lk_net::USER_AGENT.into()
    }

    fn web_query(&self, _: &[(&str, String)]) -> String {
        String::new()
    }

    fn ms_token(&self) -> String {
        String::new()
    }

    fn absorb_set_cookies(&self, _: &[String]) {}
    fn subscribe(&self, _: Box<dyn Fn(AccountEvent) + Send + Sync>) {}
    fn signed_json<'a>(
        &'a self,
        _: &'static str,
        _: &'a str,
        _: &'a [(&'a str, String)],
        _: &'a str,
    ) -> BoxFuture<'a, lk_net::Result<Value>> {
        unimplemented!()
    }

    fn check_items<'a>(&'a self, _: &'a [String]) -> BoxFuture<'a, lk_net::Result<HashMap<String, bool>>> {
        unimplemented!()
    }

    fn accept_message_request<'a>(&'a self, _: &'a str, _: &'a str) -> BoxFuture<'a, lk_net::Result<()>> {
        unimplemented!()
    }

    fn block_user<'a>(&'a self, _: &'a str, _: bool) -> BoxFuture<'a, lk_net::Result<()>> {
        unimplemented!()
    }

    fn translate<'a>(&'a self, _: &'a str, _: &'a str) -> BoxFuture<'a, lk_net::Result<String>> {
        unimplemented!()
    }

    fn upload_image<'a>(&'a self, _: &'a std::path::Path, _: &'a str) -> BoxFuture<'a, lk_net::Result<String>> {
        unimplemented!()
    }
}

#[test]
fn without_a_room() {
    let (tx, rx) = crossbeam_channel::unbounded();
    let live = Live::new(Arc::new(Nobody("")), tx, Arc::new(|| {}));
    live.set_anonymous(true);
    live.leave_room();
    live.send_chat("hola");
    live.send_likes(3);
    live.fetch_history();
    assert_eq!(rx.try_iter().collect::<Vec<_>>(), [Event::HistoryDone { room_id: String::new(), has_more: false }]);
    fn shared<T: Clone + Send + Sync>(_: &T) {}
    shared(&live);
}

#[test]
fn cada_pais_a_su_servidor() {
    lk_lang::place::pretend("CO", "America/Bogota", -18000);
    let server = |country| Live::new(Arc::new(Nobody(country)), crossbeam_channel::unbounded().0, Arc::new(|| {})).core().server(None);
    assert_eq!(
        [server("us"), server("fr"), server("")].map(|s| s[8..].to_owned()),
        ["webcast.us.tiktok.com", "webcast.tiktok.com", "webcast.tiktok.com"]
    );
    let queries = [room::ws_query(lk_net::USER_AGENT, "9"), room::im_query(lk_net::USER_AGENT, "9", "", "", Vec::new())];
    assert!(queries.iter().all(|q| q.contains("&tz_name=America%2FBogota&")));
}

#[path = "../tests/comun/mod.rs"]
mod comun;

#[test]
#[ignore = "usa la red"]
fn chat_without_websocket() {
    let (tx, rx) = crossbeam_channel::unbounded();
    let live = Live::new(comun::visitor(), tx, Arc::new(|| {}));
    live.set_anonymous(true);
    live.fetch_feed("rec", 87, "live_mt_pc_web_rec_tab_refresh", "", "0");
    let Ok(Event::FeedReceived { rooms, .. }) = rx.recv_timeout(std::time::Duration::from_secs(30)) else { panic!() };
    let room = rooms.iter().max_by_key(|r| r.viewers).unwrap();
    let core = live.core();
    {
        let mut state = core.state.lock();
        (state.room.id, state.room.push_server) = (room.id.clone(), "wss://no-existe.tiktok.com/".into());
        let task = lk_net::rt().spawn(core.clone().run_ws(state.generation));
        state.tasks.push(task);
    }
    std::thread::sleep(std::time::Duration::from_secs(30));
    let events: Vec<_> = rx.try_iter().collect();
    assert_eq!(events[0], Event::RoomError { room_id: room.id.clone(), message: "No se pudo conectar al chat".into() });
    assert_eq!(events.iter().filter(|e| matches!(e, Event::RoomError { .. })).count(), 1);
    let kinds: Vec<_> =
        events.iter().flat_map(|e| if let Event::ChatEvents { events, .. } = e { &events[..] } else { &[] }).map(|e| e.kind).collect();
    println!("sala de {}: {kinds:?}, listo: {}", room.viewers, live.chat_ready());
    assert!(live.chat_ready() && !kinds.is_empty());
    live.leave_room();
    assert!(!core.state.lock().polling && core.state.lock().tasks.is_empty());
}

#[test]
fn invitados() {
    let o = json!({ "data": { "multi_guest_linkmic_info": { "linked_users": [
        { "linkmic_id_str": "5_1", "fan_ticket": 1200, "user": { "id_str": "7", "nickname": "Leo", "display_id": "leo" } },
    ] } } });
    let people = api::parse_guests(&o);
    assert_eq!((people["5_1"].user.username.as_str(), people["5_1"].coins), ("leo", 1200));
    assert!(api::parse_guests(&json!({ "data": {} })).is_empty());

    let alive = json!({ "data": [{ "room_id_str": "1", "alive": true }, { "room_id_str": "2", "alive": false }] });
    assert_eq!(["1", "2", "3"].map(|r| api::parse_ended(&alive, r)), [false, true, false]);

    let w = pb::Writer::default;
    let list = w().bytes(1, &w().varint(1, 7).varint(2, 1300).0).bytes(1, &w().varint(1, 8).varint(2, 5).0).0;
    let message = w().bytes(1, b"WebcastLinkMicFanTicketMethod").bytes(2, &w().bytes(2, &list).0).0;
    let body = w().bytes(1, &message).0;
    let mut room = Room::default();
    room.id = "9".into();
    let mut out = Vec::new();
    room.handle_im(&body, false, &mut out);
    assert!(out.contains(&Event::GuestCoins { room_id: "9".into(), coins: [("7".into(), 1300), ("8".into(), 5)].into() }), "{out:?}");
}

#[test]
fn de_paso_no_se_entra() {
    let (tx, rx) = crossbeam_channel::unbounded();
    let live = Live::new(Arc::new(Nobody("")), tx, Arc::new(|| {}));
    live.set_anonymous(true);
    let entered = || rx.try_iter().filter(|e| matches!(e, Event::RoomEntered { .. })).count();
    let tasks = || live.0.0.state.lock().tasks.len();
    let long = std::time::Duration::from_secs(3);
    for id in ["1", "2", "3"] {
        live.enter_room(id, Some(&LiveRoom { owner: User { uid: "7".into(), ..Default::default() }, ..Default::default() }), long);
    }
    assert_eq!((entered(), tasks(), live.room_id().as_str()), (0, 1, "3"));
    live.stop_waiting();
    live.stop_waiting();
    assert_eq!((entered(), tasks()), (1, 3));
    live.enter_room("4", None, std::time::Duration::ZERO);
    assert_eq!((entered(), tasks()), (1, 1));
    live.enter_room("5", None, std::time::Duration::from_millis(30));
    std::thread::sleep(std::time::Duration::from_millis(400));
    assert_eq!(entered(), 1);
    live.leave_room();
}

#[test]
fn lista_de_regalos() {
    let image = |u: &str| json!({ "url_list": [u] });
    let o = json!({ "data": { "gifts": [
        { "id": 7, "name": "Flower", "diamond_count": 5, "image": image("https://p/a.webp") },
        { "id": 1, "name": "" },
    ] } });
    let list = api::parse_gift_list(&o);
    assert_eq!(list, [("7".to_owned(), ("Flower".to_owned(), 5, "https://p/a.webp".to_owned()))].into());
    let w = pb::Writer::default;
    let shown = |r: &Room| {
        let gift = w().bytes(1, &w().bytes(1, b"https://p/b.webp").0).varint(12, 9).bytes(16, b"Enviada").0;
        let payload = w().varint(2, 7).bytes(15, &gift).0;
        let message = w().bytes(1, b"WebcastGiftMessage").bytes(2, &payload).0;
        let mut room = Room::default();
        room.gifts = r.gifts.clone();
        let mut out = Vec::new();
        room.handle_im(&w().bytes(1, &message).0, false, &mut out);
        let sent = |e: &ChatEvent| (e.gift.clone(), e.diamonds, e.image.clone());
        out.iter().find_map(|e| if let Event::ChatEvents { events, .. } = e { Some(sent(&events[0])) } else { None }).unwrap()
    };
    let r = Room::default();
    assert!(r.gifts.lock().start("es") && !r.gifts.lock().start("es"));
    assert_eq!(shown(&r), ("Enviada".into(), 9, "https://p/b.webp".into()));
    assert_eq!(r.gifts.lock().info("7"), None);
    r.gifts.lock().finish("es", Some(list));
    assert_eq!(shown(&r), ("Flower".into(), 5, "https://p/a.webp".into()));
    assert!(r.gifts.lock().start("de"));
    r.gifts.lock().finish("de", None);
    assert!(r.gifts.lock().start("de"));
}
