#![recursion_limit = "256"]
mod comun;
#[path = "comun/datos.rs"]
mod datos;

use comun::{FakeAccount, FakeNet, b64, norm, unb64};
use lk_dm::pb::Fields;
use lk_dm::{Dirs, Dm, Event, GroupInvite, MentionTarget, Message, Role, SendOptions, crypto};
use lk_model::{Item, LiveRoom, Music, User, Video, VideoKind};
use lk_net::{AccountEvent, Request, WsMessage};
use parking_lot::Mutex;
use serde_json::{Value, json};
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

fn folder() -> PathBuf {
    std::env::var_os("LK_DM_REF").map_or_else(|| Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/datos"), PathBuf::from)
}

fn load(name: &str) -> Value {
    serde_json::from_slice(&std::fs::read(folder().join(name)).unwrap()).unwrap()
}

#[test]
#[ignore = "vuelve a escribir entradas.json; después hay que pasarlo por la versión en C++"]
fn genera() {
    let list: Vec<Value> = datos::sueltos().into_iter().map(|(name, own, b)| json!({ "name": name, "own": own, "blob": b64(b) })).collect();
    let all = json!({ "own": datos::YO, "parse": list, "steps": datos::pasos() });
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/datos");
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("entradas.json"), all.to_string()).unwrap();
    let frame = |c: u8| image::Frame::new(image::RgbaImage::from_pixel(8, 6, image::Rgba([c, 0, 0, 255])));
    let mut gif = image::codecs::gif::GifEncoder::new(std::fs::File::create(dir.join("animado.gif")).unwrap());
    gif.encode_frames([frame(10), frame(200)]).unwrap();
}

#[test]
#[ignore = "escribe en LK_DM_AZAR mensajes dañados al azar para compararlos"]
fn genera_azar() {
    let mut seed = 0x9e37_79b9_7f4a_7c15u64;
    let mut rnd = |n: usize| {
        seed ^= seed << 13;
        seed ^= seed >> 7;
        seed ^= seed << 17;
        (seed % n as u64) as usize
    };
    let mut list = Vec::new();
    for (name, own, b) in datos::sueltos().into_iter().filter(|x| x.2.len() > 4) {
        for i in 0..60 {
            let mut b = b.clone();
            for _ in 0..=rnd(3) {
                let at = rnd(b.len());
                match rnd(4) {
                    0 => b.truncate(at.max(1)),
                    1 => _ = b.remove(at),
                    _ => b[at] = (b[at] ^ (1 << rnd(7))) & if b[at] < 0x80 { 0x7f } else { 0xff },
                }
                if b.is_empty() {
                    break;
                }
            }
            list.push(json!({ "name": format!("{name} #{i}"), "own": own, "blob": b64(b) }));
        }
    }
    let dir = PathBuf::from(std::env::var_os("LK_DM_AZAR").unwrap());
    std::fs::write(dir.join("entradas.json"), json!({ "own": datos::YO, "parse": list }).to_string()).unwrap();
}

fn differences(path: &str, a: &Value, b: &Value, out: &mut Vec<String>) {
    match (a, b) {
        (Value::Object(x), Value::Object(y)) => {
            let mut keys: Vec<&String> = x.keys().chain(y.keys()).collect();
            keys.sort();
            keys.dedup();
            for k in keys {
                differences(&format!("{path}.{k}"), a.get(k).unwrap_or(&Value::Null), b.get(k).unwrap_or(&Value::Null), out);
            }
        }
        (Value::Array(x), Value::Array(y)) if x.len() == y.len() => {
            for (i, (p, q)) in x.iter().zip(y).enumerate() {
                differences(&format!("{path}[{i}]"), p, q, out);
            }
        }
        _ if a == b => {}
        _ if std::env::var_os("LK_DM_REF").is_some() && std::env::var_os("LK_DM_VER").is_none() => out.push(path.to_owned()),
        _ => out.push(format!("{path}: C++ {a} / Rust {b}")),
    }
}

#[test]
fn cada_mensaje_como_en_cpp() {
    let (input, expected) = (load("entradas.json"), load("esperado.json"));
    let (list, want) = (input["parse"].as_array().unwrap(), expected["parse"].as_array().unwrap());
    assert_eq!(list.len(), want.len());
    let (mut bad, mut fields, mut kinds) = (Vec::new(), 0, std::collections::BTreeMap::<String, usize>::new());
    for (i, w) in list.iter().zip(want) {
        let m = lk_dm::parse_message(&unb64(&i["blob"]), i["own"].as_str().unwrap());
        let mut got = comun::message(&m);
        got["_preview"] = m.preview_text().into();
        if let Some(s) = lk_dm::sticker_from_card(&m.sticker_card) {
            got["_card"] = serde_json::to_value(s).unwrap();
        }
        let mut w = w.clone();
        w.as_object_mut().unwrap().remove("_expired");
        let (w, got) = (norm(&w), norm(&got));
        fields += w.as_object().map_or(0, |o| o.len());
        *kinds.entry(m.kind.as_str().into()).or_default() += 1;
        differences(i["name"].as_str().unwrap_or("?"), &w, &got, &mut bad);
    }
    println!("{} mensajes, {fields} campos con valor, {} distintos; por tipo: {kinds:?}", list.len(), bad.len());
    assert!(bad.is_empty(), "{} diferencias:\n{}", bad.len(), bad[..bad.len().min(40)].join("\n"));
}

fn clean(b: &[u8]) -> String {
    let id = regex::bytes::Regex::new("[0-9a-f]{8}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{12}|[0-9a-f]{64}").unwrap();
    b64(id.replace_all(b, |c: &regex::bytes::Captures| vec![b'0'; c[0].len()]))
}

fn request(body: &[u8]) -> Value {
    let r = Fields::parse(body);
    let boxed = r.sub(8);
    let mut env = Vec::new();
    for f in r.0.iter().filter(|f| ![1, 2, 6, 8].contains(&f.num)) {
        env.extend([format!("{}:{}:", f.num, f.v).as_bytes(), f.b, b"\n"].concat());
    }
    let (field, mut inner) = boxed.0.first().map_or((0, Vec::new()), |f| (f.num, f.b.to_vec()));
    if r.varint(1) == 902 && !Fields::parse(&inner).bytes(14).is_empty() {
        let change = Fields::parse(&inner).at(&[14, 1]);
        let hour: &[u8] = if change.varint(3) > 1_000_000_000_000_000 { b"hora" } else { b"?" };
        inner = [change.bytes(2), hour].concat();
    }
    json!({ "cmd": r.varint(1), "inbox": r.varint(6), "field": field, "inner": clean(&inner), "env": crypto::md5_hex(&String::from_utf8_lossy(&env)) })
}

fn frame(b: &[u8]) -> Value {
    let f = Fields::parse(b);
    let mut o = request(f.bytes(8));
    let (mut env, mut signed) = (String::new(), false);
    for h in f.all(5).map(Fields::parse) {
        if h.str(1) == "X-Bogus" {
            signed = h.str(2).len() == 16;
        } else {
            env += &format!("{}={}\n", h.str(1), h.str(2));
        }
    }
    env += &format!("{},{},{}", f.varint(3), f.varint(4), f.str(7));
    o["frame"] = crypto::md5_hex(&env).into();
    o["signed"] = signed.into();
    o["sameSeq"] = (f.varint(1) == f.sub(8).varint(2)).into();
    o
}

fn uploads(asked: &[Request]) -> Vec<Value> {
    let mine = |r: &&Request| r.url.starts_with("https://subida");
    asked
        .iter()
        .filter(mine)
        .map(|r| {
            let mut names: Vec<&str> = r.headers.iter().map(|h| h.0.as_str()).collect();
            names.sort();
            json!({ "method": r.method, "url": nonce(&r.url), "headers": names, "size": size(&r.url, r.body.len()) })
        })
        .collect()
}

fn size(url: &str, n: usize) -> usize {
    if url.contains("tos-g/") { usize::from(n > 0) } else { n }
}

fn nonce(url: &str) -> String {
    let url = regex::Regex::new("&s=[0-9a-f]{10}").unwrap().replace(url, "&s=*").into_owned();
    if url.contains("ServiceId=portadas") {
        regex::Regex::new("FileSize=[0-9]+").unwrap().replace(&url, "FileSize=*").into_owned()
    } else {
        url
    }
}

fn hours(v: &mut Value) {
    match v {
        Value::Object(o) => {
            for (k, x) in o.iter_mut() {
                if matches!(k.as_str(), "peerSeen" | "lastTime") && x.as_f64().is_some_and(|t| t > 1.75e12) {
                    *x = "ahora".into();
                }
                if k == "background" && x.as_str().is_some_and(|s| !s.is_empty()) {
                    *x = "file".into();
                }
                hours(x);
            }
        }
        Value::Array(a) => a.iter_mut().for_each(hours),
        _ => {}
    }
}

fn cursor_free(o: &mut Value) {
    if o["cmd"] == 204 {
        let inner = unb64(&o["inner"]);
        let f = Fields::parse(&inner).sub(1);
        o["inner"] = format!("{}, {}, {}", f.varint(1), f.varint(3), f.varint(4)).into();
    }
}

fn bag(list: impl IntoIterator<Item = Value>) -> Vec<String> {
    let mut out: Vec<String> = list
        .into_iter()
        .map(|mut v| {
            hours(&mut v);
            norm(&v).to_string()
        })
        .collect();
    out.sort();
    out
}

struct Play {
    dm: Dm,
    net: Arc<FakeNet>,
    events: crossbeam_channel::Receiver<Event>,
    seen: HashMap<String, Message>,
    frames: Vec<Vec<u8>>,
    got: Vec<Event>,
    store: lk_dm::store::MessageStore,
    account: Arc<FakeAccount>,
}

fn sleep(ms: u64) {
    std::thread::sleep(Duration::from_millis(ms));
}

impl Play {
    fn options(v: &Value) -> SendOptions {
        let list = |k: &str| v[k].as_array().into_iter().flatten().map(|u| u.as_str().unwrap().to_owned()).collect();
        let text = |v: &Value| v.as_str().unwrap_or_default().to_owned();
        SendOptions {
            client_id: text(&v["clientId"]),
            visible_to: list("visibleTo"),
            hidden_from: list("hiddenFrom"),
            mentions: v["mentions"]
                .as_array()
                .into_iter()
                .flatten()
                .map(|m| MentionTarget { name: text(&m["name"]), uid: text(&m["uid"]) })
                .collect(),
        }
    }

    fn drain(&mut self) {
        self.frames.extend(self.net.frames());
        while let Ok(e) = self.events.try_recv() {
            for m in comun::messages_of(&e) {
                self.seen.insert(m.id.clone(), m);
            }
            self.got.push(e);
        }
    }

    fn push(&self, r: lk_net::Result<WsMessage>) {
        let tx = self.net.push.lock().clone().unwrap();
        lk_net::rt().block_on(tx.send(r)).unwrap();
        sleep(15);
    }

    fn act(&mut self, a: &Value) -> Option<Value> {
        let s = |i: usize| a[i].as_str().unwrap_or_default();
        let on = |i: usize| a[i].as_bool().unwrap_or_default();
        let list = |i: usize| -> Vec<String> { a[i].as_array().unwrap().iter().map(|u| u.as_str().unwrap().to_owned()).collect() };
        let text = |v: &Value| v.as_str().unwrap_or_default().to_owned();
        let user = |v: &Value| User {
            uid: text(&v["id"]),
            username: text(&v["username"]),
            nickname: text(&v["nickname"]),
            avatar: text(&v["avatar"]),
            sec_uid: text(&v["secUid"]),
            ..Default::default()
        };
        let dm = self.dm.clone();
        match s(0) {
            "start" => dm.start(),
            "items" => self.store.set_items(&HashMap::from([(s(1).to_owned(), on(2))]), if on(3) { i64::MAX / 2 } else { 0 }),
            "push" => self.push(Ok(WsMessage::Binary(unb64(&a[1]).into()))),
            "closed" => self.push(Err("prueba".into())),
            "opened" => {
                self.net.push.lock().take();
                sleep(60);
                dm.start_socket();
            }
            "answer" => {
                sleep(50);
                self.drain();
                let last = self.frames.last().unwrap().clone();
                let r = Fields::parse(&last).sub(8);
                let cmd = r.varint(1);
                let body = lk_dm::pb::Pb::new().bytes(cmd as u32, unb64(&a[2]));
                let resp = lk_dm::pb::Pb::new()
                    .varint(1, cmd)
                    .varint(2, r.varint(2))
                    .varint(3, a[1].as_u64().unwrap())
                    .str(4, s(3))
                    .bytes(6, body);
                self.push(Ok(WsMessage::Binary(lk_dm::pb::Pb::new().bytes(8, resp).0.into())));
            }
            "fetchMessages" => dm.fetch_messages(s(1), s(2), a[3].as_i64().unwrap() as i32),
            "scanHistory" => dm.scan_history(s(1), s(2)),
            "setActiveConversation" => dm.set_active_conversation(s(1)),
            "markRead" => dm.mark_read(s(1)),
            "react" => dm.react(s(1), s(2), s(3), s(4), on(5)),
            "fetchReadIndex" => dm.fetch_read_index(s(1)),
            "fetchReaders" => dm.fetch_readers(s(1), s(2), s(3).parse().unwrap()),
            "sendTyping" => dm.send_typing(s(1), on(2)),
            "fetchGroupMembers" => dm.fetch_group_members(s(1)),
            "setGroupName" => dm.set_group_name(s(1), s(2)),
            "setGroupPhoto" => dm.set_group_photo(s(1), &folder().join(s(2))),
            "setGroupDescription" => dm.set_group_description(s(1), s(2)),
            "addMembers" => dm.add_members(s(1), &list(2)),
            "removeMember" => dm.remove_member(s(1), s(2)),
            "setMemberRole" => {
                dm.set_member_role(s(1), s(2), [Role::Owner, Role::Admin, Role::Member].into_iter().find(|r| r.as_str() == s(3)).unwrap())
            }
            "setGroupNickname" => dm.set_group_nickname(s(1), s(2)),
            "setJoinApproval" => dm.set_join_approval(s(1), on(2)),
            "fetchJoinRequests" => dm.fetch_join_requests(s(1)),
            "answerJoinRequest" => dm.answer_join_request(s(1), s(2), on(3)),
            "leaveGroup" => dm.leave_group(s(1)),
            "deleteChat" => dm.delete_chat(s(1)),
            "createGroup" => dm.create_group(&list(1), s(2)),
            "openChatWith" => dm.open_chat_with(s(1)),
            "setBackground" => dm.set_background(s(1), None),
            "fetchPins" => dm.fetch_pins(s(1)),
            "setMessagePinned" => dm.set_message_pinned(s(1), s(2), on(3)),
            "deleteMessage" => dm.delete_message(s(1), s(2)),
            "recallMessage" => dm.recall_message(s(1), s(2)),
            "setPinned" => dm.set_pinned(s(1), on(2)),
            "setMuted" => dm.set_muted(s(1), on(2)),
            "setStarred" => dm.set_starred(s(1), on(2)),
            "setBubble" => dm.set_bubble(s(1)),
            "liveState" => return Some(json!(dm.live_state(s(1)))),
            "typingNames" => return Some(json!(dm.typing_names(s(1)))),
            "sendText" => {
                self.drain();
                _ = dm.send_text(s(1), s(2), self.seen.get(s(3)), &Self::options(&a[4]));
            }
            "sendCard" => _ = dm.send_card(s(1), s(2), s(3), s(4), s(5)),
            "sendBanner" => _ = dm.send_banner(s(1), s(2), s(3)),
            "sendPetInvite" => _ = dm.send_pet_invite(s(1)),
            "shareComment" => _ = dm.share_comment(s(1), s(2), s(3)),
            "shareMusic" => {
                let m = Music {
                    id: text(&a[2]["id"]),
                    title: text(&a[2]["title"]),
                    cover: text(&a[2]["cover"]),
                    video_count: a[2]["videoCount"].as_i64().unwrap_or(0),
                    ..Default::default()
                };
                _ = dm.share_music(s(1), &m);
            }
            "shareLive" => {
                _ = dm.share_live(
                    s(1),
                    &LiveRoom { id: text(&a[2]["id"]), cover: text(&a[2]["cover"]), owner: user(&a[2]["owner"]), ..Default::default() },
                )
            }
            "shareProfile" => _ = dm.share_profile(s(1), &user(&a[2])),
            "shareVideo" => {
                let v = &a[2]["video"];
                let n = |k: &str| v[k].as_u64().unwrap_or(0) as u32;
                let kind = if v["type"] == "images" { VideoKind::Images } else { VideoKind::Video };
                let video = Video { kind, cover: text(&v["cover"]), width: n("width"), height: n("height"), ..Default::default() };
                _ = dm.share_video(
                    s(1),
                    &Item { id: text(&a[2]["id"]), desc: text(&a[2]["desc"]), author: user(&a[2]["author"]), video, ..Default::default() },
                );
            }
            "sendGif" => _ = dm.send_gif(s(1), s(2), a[3].as_i64().unwrap() as i32, a[4].as_i64().unwrap() as i32),
            "sendGroupInvite" => {
                let g = &a[2];
                let invite = GroupInvite {
                    conv_id: text(&g["convId"]),
                    invite_id: text(&g["inviteId"]),
                    name: text(&g["name"]),
                    avatar: text(&g["avatar"]),
                    members: g["members"].as_i64().unwrap_or(0) as i32,
                };
                _ = dm.send_group_invite(s(1), &invite);
            }
            "sendPhoto" => _ = dm.send_photo(s(1), &folder().join(s(2)), &Self::options(&a[3])),
            "sendVideoFile" => _ = dm.send_video_file(s(1), &folder().join(s(2)), &Self::options(&a[3])),
            "forward" => _ = dm.forward(s(1), self.seen.get(s(2)).unwrap_or(&Message::default())),
            other => panic!("paso desconocido: {other}"),
        }
        None
    }
}

fn play() -> (Play, tempdir::Temp) {
    play_from("", None)
}

fn play_from(country: &'static str, slow: Option<Duration>) -> (Play, tempdir::Temp) {
    lk_lang::place::pretend("CO", "America/Bogota", -18000);
    let temp = tempdir::Temp::new();
    let net = Arc::new(FakeNet::default());
    let me = User { uid: datos::YO.into(), nickname: "Yo Mismo".into(), username: "yo".into(), ..Default::default() };
    let account = Arc::new(FakeAccount { me, net: net.clone(), listeners: Mutex::default(), country, slow, servers: Mutex::default() });
    let (tx, events) = crossbeam_channel::unbounded();
    let dirs = Dirs { data: temp.0.join("datos"), cache: temp.0.join("cache"), settings: false };
    let dm = Dm::with(account.clone(), tx, Arc::new(|| {}), dirs, net.clone());
    let db = temp.0.join("mensajes.db");
    assert!(dm.open_store(&db));
    let mut store = lk_dm::store::MessageStore::default();
    assert!(store.open(&db));
    (Play { dm, net, events, seen: HashMap::new(), frames: Vec::new(), got: Vec::new(), store, account }, temp)
}

mod tempdir {
    pub struct Temp(pub std::path::PathBuf);
    impl Temp {
        pub fn new() -> Self {
            let p = std::env::temp_dir().join(format!("lkdm-prueba-{:016x}", rand::random::<u64>()));
            std::fs::create_dir_all(&p).unwrap();
            Self(p)
        }
    }

    impl Drop for Temp {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }
}

#[test]
fn la_historia_como_en_cpp() {
    let (input, expected) = (load("entradas.json"), load("esperado.json"));
    let Some(steps) = input["steps"].as_array() else { return };
    let (mut p, temp) = play();
    let (mut bad, mut compared, mut unconfirmed) = (Vec::new(), [0; 4], 0);
    for (step, want) in steps.iter().zip(expected["steps"].as_array().unwrap()) {
        let name = step["name"].as_str().unwrap();
        *p.net.rules.lock() = step["http"].as_array().unwrap().clone();
        p.net.asked.lock().clear();
        p.frames.clear();
        p.got.clear();
        let mut returned = Vec::new();
        for a in step["do"].as_array().unwrap() {
            returned.extend(p.act(a));
            if a.as_array().unwrap().last().is_some_and(|l| l == "…") {
                sleep(400);
            }
        }
        sleep(step["wait"].as_u64().unwrap());
        p.drain();
        let told = |p: &Play| p.got.iter().any(|e| matches!(e, Event::IncomingMessage { .. }));
        for _ in 0..if name == "desconocido en vivo" { 60 } else { 0 } {
            if told(&p) {
                break;
            }
            sleep(200);
            p.drain();
        }

        let late = |l: &[String]| l.iter().filter(|x| x.contains("no confirmó")).count() as i64;
        let mut check = |what: &str, w: Vec<String>, g: Vec<String>| {
            for x in w.iter().filter(|x| !g.contains(x)) {
                bad.push(format!("[{name}] {what} falta en Rust: {x}"));
            }
            for x in g.iter().filter(|x| !w.contains(x)) {
                bad.push(format!("[{name}] {what} de más en Rust: {x}"));
            }
            if w.len() != g.len() {
                bad.push(format!("[{name}] {what}: C++ {} / Rust {}", w.len(), g.len()));
            }
            w.len()
        };
        let array = |k: &str| want[k].as_array().cloned().unwrap_or_default();
        let plain = |l: Vec<String>| {
            let (mut simple, rest): (Vec<String>, Vec<String>) = l.into_iter().partition(|x| !x.contains("\"args\""));
            simple.retain(|x| !x.contains("loadingChanged") && !x.contains("conversationsChanged"));
            simple.dedup();
            [simple, rest.into_iter().filter(|x| !x.contains("no confirmó")).collect()].concat()
        };
        let events = bag(array("events").into_iter().map(|mut e| {
            if e["signal"] == "videoStates" {
                for v in e["args"][0].as_object_mut().unwrap().values_mut() {
                    *v = if *v == true { "sí" } else { "no" }.into();
                }
            }
            e
        }));
        let mine = bag(p.got.iter().filter(|e| !matches!(e, Event::Progress { .. })).map(|e| {
            let (signal, args) = comun::event(e);
            json!({ "signal": signal, "args": args })
        }));
        unconfirmed += late(&mine) - late(&events);
        compared[0] += check("aviso", plain(events), plain(mine));
        let asked = p.net.asked.lock().clone();
        let im = asked.iter().filter(|r| r.url.starts_with("https://im-api-sg")).map(|r| {
            let mut o = request(&r.body);
            o["path"] = r.url.trim_start_matches("https://im-api-sg.tiktok.com").into();
            cursor_free(&mut o);
            o
        });
        let by_clock = |x: &String| name != "lecturas" && x.contains("get_read_index");
        let requests = |l: Vec<String>| l.into_iter().filter(|x| !by_clock(x)).collect::<Vec<_>>();
        compared[1] += check(
            "pedido",
            requests(bag(array("http").into_iter().map(|mut o| {
                cursor_free(&mut o);
                o
            }))),
            requests(bag(im)),
        );
        compared[2] += check("frame", bag(array("ws")), bag(p.frames.iter().map(|f| frame(f))));
        let sent = array("subidas").into_iter().filter(|u| u["url"].as_str().unwrap().starts_with("https://subida")).map(|u| {
            let names: Vec<&String> = u["headers"].as_object().unwrap().keys().collect();
            let url = u["url"].as_str().unwrap();
            json!({ "method": u["method"], "url": nonce(url), "headers": names, "size": size(url, u["size"].as_u64().unwrap() as usize) })
        });
        check("subida", bag(sent), bag(uploads(&asked)));
        for (what, list) in [("convs", p.dm.conversations()), ("requests", p.dm.requests())] {
            let got = json!(list.iter().map(comun::conversation).collect::<Vec<_>>());
            let mut pair = [want[what].clone(), got];
            pair.iter_mut().for_each(hours);
            compared[3] += pair[0].as_array().unwrap().len();
            differences(&format!("[{name}] {what}"), &norm(&pair[0]), &norm(&pair[1]), &mut bad);
        }
        let counts = json!([p.dm.unread_total(), p.dm.request_count(), p.dm.request_unread(), returned]);
        differences(
            &format!("[{name}] cuentas"),
            &json!([want["unread"], want["requestCount"], want["requestUnread"], want["returned"]]),
            &counts,
            &mut bad,
        );
    }

    if unconfirmed != 0 {
        bad.push(format!("envíos sin confirmar: {unconfirmed} de diferencia"));
    }

    let db = rusqlite::Connection::open(temp.0.join("mensajes.db")).unwrap();
    let mut rows = 0;
    for (table, cols) in [("messages", 7), ("reactions", 5), ("chats", 5), ("items", 2)] {
        let mut q = db.prepare(&format!("SELECT * FROM {table} ORDER BY 1, 2, 3")).unwrap();
        let got: Vec<Value> = q
            .query_map([], |r| {
                (0..cols)
                    .map(|i| {
                        Ok(match r.get_ref(i)? {
                            rusqlite::types::ValueRef::Integer(n) => json!(n.to_string()),
                            rusqlite::types::ValueRef::Text(t) => json!(String::from_utf8_lossy(t)),
                            rusqlite::types::ValueRef::Blob(b) => json!(b64(b)),
                            _ => json!(""),
                        })
                    })
                    .collect::<rusqlite::Result<Value>>()
            })
            .unwrap()
            .map(Result::unwrap)
            .collect();
        rows += got.len();
        differences(&format!("base: {table}"), &expected["db"][table], &json!(got), &mut bad);
    }
    println!(
        "{} pasos: {} avisos, {} pedidos, {} frames, {} chats mostrados y {rows} filas guardadas",
        steps.len(),
        compared[0],
        compared[1],
        compared[2],
        compared[3]
    );
    assert!(bad.is_empty(), "{} diferencias:\n{}", bad.len(), bad[..bad.len().min(40)].join("\n"));
}

#[test]
fn cerrar_sesion_lo_olvida_todo() {
    let (mut p, temp) = play();
    let pages = datos::pasos().into_iter().take(3).flat_map(|s| s["http"].as_array().unwrap().clone());
    *p.net.rules.lock() = pages.collect();
    let say = |p: &Play, e: AccountEvent| p.account.listeners.lock().iter().for_each(|l| l(e.clone()));
    say(&p, AccountEvent::Me(p.account.me.clone()));
    sleep(600);
    assert!(p.dm.connected() && p.dm.conversations().len() == 3 && p.dm.unread_total() > 0 && p.dm.own_uid() == datos::YO);
    p.dm.fetch_messages(datos::A, "", 1);
    sleep(300);
    p.store.set_owner(datos::YO);
    let fondos = temp.0.join("datos/backgrounds");
    std::fs::create_dir_all(&fondos).unwrap();
    assert!(p.store.chat(datos::A).known);

    p.dm.fetch_messages(datos::G, "", 2);
    say(&p, AccountEvent::Removed(String::new(), false));
    say(&p, AccountEvent::LoggedOut);
    sleep(400);
    assert!(!p.dm.connected() && p.dm.conversations().is_empty() && p.dm.own_uid().is_empty());
    assert_eq!((p.dm.unread_total(), p.dm.loading()), (0, false));
    assert!(!p.store.chat(datos::A).known && p.store.page(datos::A, 0, 9).is_empty() && !fondos.exists() && p.dm.nothing_stored());
}

#[test]
fn cada_cuenta_a_sus_servidores() {
    let (p, _temp) = play_from("us", Some(Duration::from_millis(200)));
    p.account.listeners.lock().iter().for_each(|l| l(AccountEvent::Me(p.account.me.clone())));
    let messages = |r: &&Request| r.url.contains("//im-");
    let end = std::time::Instant::now() + Duration::from_secs(20);
    while p.net.asked.lock().iter().filter(messages).count() < 3 || p.net.sockets.lock().is_empty() {
        assert!(std::time::Instant::now() < end, "no se pidió nada");
        sleep(50);
    }
    let asked = p.net.asked.lock();
    let im: Vec<_> = asked.iter().filter(messages).collect();
    let urls: Vec<_> = im.iter().map(|r| r.url.as_str()).collect();
    assert!(urls.iter().all(|u| u.starts_with("https://im-api.tiktok.com/")), "{urls:?}");
    let sockets = p.net.sockets.lock();
    assert!(sockets.len() == 1 && sockets[0].starts_with("wss://im-ws.tiktok.com/ws/v2?aid=1459&"), "{sockets:?}");
    let kv = |k: &str, v: &str| lk_dm::pb::Pb::new().str(1, k).str(2, v).0;
    for (k, v) in [("region", "US"), ("priority_region", "US"), ("tz_name", "America/Bogota"), ("browser_language", "es-419")] {
        assert!(im.iter().all(|r| Fields::parse(&r.body).all(15).any(|b| b == kv(k, v))), "{k}");
    }
}

#[test]
fn la_red_vuelve() {
    use std::sync::atomic::Ordering::SeqCst;
    let (p, _temp) = play();
    let pages = datos::pasos().into_iter().take(3).flat_map(|s| s["http"].as_array().unwrap().clone());
    *p.net.rules.lock() = pages.collect();
    p.net.down.store(true, SeqCst);
    p.account.listeners.lock().iter().for_each(|l| l(AccountEvent::Me(p.account.me.clone())));
    sleep(1000);
    assert!(!p.dm.connected() && p.dm.conversations().is_empty());

    p.net.down.store(false, SeqCst);
    let (names, rest): (Vec<Value>, Vec<Value>) =
        p.net.rules.lock().drain(..).partition(|r| r["url"].as_str().unwrap().contains("user/profile"));
    assert!(!names.is_empty());
    *p.net.rules.lock() = rest;
    let wait = |what: &str, ok: &dyn Fn() -> bool| {
        let end = std::time::Instant::now() + std::time::Duration::from_secs(30);
        while !ok() {
            assert!(std::time::Instant::now() < end, "no volvió: {what}");
            sleep(100);
        }
    };
    wait("la conexión y la bandeja", &|| p.dm.connected() && p.dm.conversations().len() == 3);
    let named = || p.dm.conversations().iter().filter(|c| !c.is_group).all(|c| !c.username.is_empty());
    sleep(300);
    assert!(!named());
    while p.events.try_recv().is_ok() {}
    p.net.rules.lock().extend(names);
    wait("los nombres", &named);
    wait("el aviso", &|| p.events.try_iter().any(|e| matches!(e, Event::UsersReady)));
}

#[test]
fn lo_que_se_manda_queda_en_recientes() {
    let (p, temp) = play();
    p.account.listeners.lock().iter().for_each(|l| l(AccountEvent::Me(p.account.me.clone())));
    let recent = || {
        let sets = p.dm.sticker_sets();
        sets.into_iter().find(|s| s.id == "recent").map_or_else(Vec::new, |s| s.stickers.into_iter().map(|s| s.id).collect::<Vec<_>>())
    };
    let sticker = |id: &str| lk_dm::Sticker {
        id: id.into(),
        kind: 14,
        uri: format!("tos/{id}"),
        url: format!("https://cdn/{id}.webp"),
        ..Default::default()
    };
    assert!(recent().is_empty());
    p.dm.send_sticker_data(datos::A, &sticker("11"), None);
    assert_eq!(recent(), ["11"], "tiene que salir en el momento");
    p.dm.send_sticker_data(datos::A, &sticker("22"), None);
    p.dm.send_sticker_id(datos::A, "11", None);
    assert_eq!(recent(), ["11", "22"]);
    let all: Value = serde_json::from_slice(&std::fs::read(temp.0.join("datos/stickers/favorites.json")).unwrap()).unwrap();
    assert_eq!(all[datos::YO]["recent"].as_array().unwrap().len(), 2);
    assert_eq!(all[datos::YO]["recent"][0]["url"], "https://cdn/11.webp", "se perdió su dirección al repetirlo");
    for n in 100..130 {
        p.dm.send_sticker_data(datos::A, &sticker(&n.to_string()), None);
    }
    assert_eq!((recent().len(), recent()[0].as_str()), (24, "129"));
}

#[test]
fn salir_de_un_grupo_donde_ya_no_estoy() {
    use lk_dm::pb::Pb;
    let info = |list: Pb| datos::rule("/v2/conversation/get_info_list", datos::im(610, list));
    let people = [2u64, 3].iter().fold(Pb::new(), |b, u| b.bytes(1, Pb::new().varint(1, 2000 + u)));
    let without_me = Pb::new().str(1, datos::G).varint(2, 7700).varint(3, 2).bytes(6, people).varint(7, 2);
    let cases = [
        ("me sacaron", Some(info(Pb::new().bytes(1, without_me))), true),
        ("ya no me lo da", Some(info(Pb::new())), true),
        ("sigo dentro", Some(info(Pb::new().bytes(1, datos::grupo("Barrio", true)))), false),
        ("no se sabe", None, false),
    ];
    for (name, rule, gone) in cases {
        let (mut p, _temp) = play();
        *p.net.rules.lock() = datos::pasos().into_iter().take(3).flat_map(|s| s["http"].as_array().unwrap().clone()).collect();
        p.account.listeners.lock().iter().for_each(|l| l(AccountEvent::Me(p.account.me.clone())));
        let wait = |p: &mut Play, ok: &dyn Fn(&Play) -> bool| {
            let end = std::time::Instant::now() + Duration::from_secs(30);
            while !ok(p) {
                assert!(std::time::Instant::now() < end, "{name}: no llegó");
                sleep(30);
                p.drain();
            }
        };
        wait(&mut p, &|p| p.dm.connected() && p.dm.conversation(datos::G).is_some());
        sleep(500);
        p.drain();
        p.frames.clear();
        p.net.rules.lock().extend(rule);
        p.dm.leave_group(datos::G);
        wait(&mut p, &|p| !p.frames.is_empty());
        p.act(&datos::answer(1, Pb::new(), "not a member"));
        if gone {
            wait(&mut p, &|p| p.frames.len() == 2);
            p.act(&datos::answer(0, Pb::new(), ""));
        }
        let left = |p: &Play| {
            p.got.iter().find_map(|e| match e {
                Event::GroupActionResult { action: "leave", ok, error, .. } => Some((*ok, error.clone())),
                _ => None,
            })
        };
        wait(&mut p, &|p| left(p).is_some());
        let error = if gone { "" } else { "not a member" };
        assert_eq!(left(&p), Some((gone, error.to_string())), "{name}");
        assert_eq!(p.dm.conversation(datos::G).is_none(), gone, "{name}");
    }
}
