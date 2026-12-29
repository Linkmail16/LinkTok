use crate::comun::b64;
use lk_dm::pb::Pb;
use serde_json::{Value, json};

pub const YO: &str = "1001";
pub const ANA: u64 = 2001;
pub const BETO: u64 = 2002;
pub const CARO: u64 = 2003;
pub const A: &str = "0:1:1001:2001";
pub const G: &str = "7700000000000000001";
const T0: u64 = 1_700_000_000_000;

pub struct Msg {
    pub conv: &'static str,
    pub id: u64,
    pub idx: u64,
    pub kind: u64,
    pub from: u64,
    pub content: Value,
    pub more: Pb,
}

pub fn msg(conv: &'static str, idx: u64, kind: u64, from: u64, content: Value) -> Msg {
    Msg { conv, id: 900_000 + idx, idx, kind, from, content, more: Pb::new() }
}

impl Msg {
    pub fn with(mut self, more: Pb) -> Self {
        self.more = self.more.raw(more);
        self
    }

    pub fn card(self, card: Pb) -> Self {
        self.with(Pb::new().bytes(20, card))
    }

    pub fn ext(self, k: &str, v: &str) -> Self {
        self.with(Pb::new().kv(9, k, v))
    }

    pub fn pb(&self) -> Pb {
        let content = if self.content.is_null() { String::new() } else { self.content.to_string() };
        Pb::new()
            .str(1, self.conv)
            .varint(2, if self.conv == G { 2 } else { 1 })
            .varint(3, self.id)
            .varint(4, self.idx)
            .varint(5, 11)
            .varint(6, self.kind)
            .varint(7, self.from)
            .str(8, &content)
            .kv(9, "s:client_message_id", &format!("CLIENTE-{}", self.id))
            .varint(10, T0 + self.idx * 1000)
            .raw(&self.more)
    }
}

fn text(s: &str) -> Value {
    json!({ "aweType": 700, "text": s })
}

fn urls(list: &[&str]) -> Value {
    json!({ "uri": "", "url_list": list })
}

fn props(list: &[(&str, &[u64])]) -> Pb {
    list.iter().fold(Pb::new(), |b, (k, who)| {
        let items = who.iter().fold(Pb::new(), |b, u| b.bytes(1, Pb::new().varint(1, *u)));
        b.bytes(15, Pb::new().str(1, k).bytes(2, items))
    })
}

fn cita(hint: Value, kind: u64) -> Pb {
    let hint = json!({ "content": hint.to_string(), "refmsg_uid": "1001" });
    Pb::new().bytes(18, Pb::new().varint(1, 900_001).str(2, &hint.to_string()).varint(3, kind))
}

fn sized(w: u64, h: u64) -> Pb {
    Pb::new().varint(1, w).varint(2, h)
}

fn picture(url: &str, key: &str) -> Pb {
    let b = Pb::new().str(1, "tos/foto");
    let b = if url.is_empty() { b } else { b.str(2, url).str(2, "https://otra.jpg") };
    b.bytes(5, sized(800, 600)).str(6, key)
}

fn wave(vals: &[f32], packed: bool) -> Pb {
    let raw: Vec<u8> = vals.iter().flat_map(|v| v.to_le_bytes()).collect();
    if packed {
        return Pb::new().bytes(1, raw);
    }
    vals.iter().fold(Pb::new(), |b, v| b.raw([0x0d]).raw(v.to_le_bytes()))
}

pub fn sueltos() -> Vec<(String, String, Vec<u8>)> {
    let mut out: Vec<(String, &str, Pb)> = Vec::new();
    let mut add = |name: &str, own: &'static str, m: Msg| out.push((name.into(), own, m.pb()));
    let iso = "\u{2068}Ana María\u{2069}";

    add("texto", YO, msg(A, 1, 7, ANA, text("hola, ¿qué tal? 😀")));
    add("texto mío", YO, msg(A, 2, 7, 1001, json!({ "aweType": 0, "text": "yo" })));
    add("sin cuenta", "", msg(A, 2, 7, 1001, text("yo")));
    add(
        "burbuja",
        YO,
        msg(A, 3, 7, ANA, text("x")).with(Pb::new().bytes(26, Pb::new().bytes(7, Pb::new().varint(1, 7_698_604_062_828_139_014)))),
    );
    add("texto vacío", YO, msg(A, 3, 7, ANA, json!({ "aweType": 700, "text": "" })));
    add("sin contenido", YO, msg(A, 3, 7, ANA, Value::Null));
    add("desconocido", YO, msg(A, 3, 4321, ANA, json!({ "raro": "x".repeat(600) })));
    add("tipo 15", YO, msg(A, 3, 15, ANA, json!({ "raro": 1 })));
    let tag = json!([{ "mentioned_uid": "2001", "position": 3, "length": 12 }, { "mentioned_uid": 2002, "position": 1, "length": 2 }]);
    add("mención", YO, msg(G, 4, 7, BETO, json!({ "aweType": 700, "text": format!("😀 @{iso} mira"), "rich_text_infos": tag })));
    add(
        "mención como texto",
        YO,
        msg(G, 4, 7, BETO, json!({ "aweType": 700, "text": format!("😀 @{iso} mira"), "rich_text_infos": tag.to_string() })),
    );
    add(
        "mención fuera del texto",
        YO,
        msg(G, 4, 7, BETO, json!({ "text": "@a", "rich_text_infos": [{ "mentioned_uid": "1", "position": 0, "length": 9 }] })),
    );
    add(
        "mención por aislantes",
        YO,
        msg(G, 4, 7, BETO, text(&format!("@{iso} y @\u{2068}todos\u{2069}"))).ext("a:mentioned_uids", "2001,0"),
    );
    add("mención descuadrada", YO, msg(G, 4, 7, BETO, text(&format!("@{iso}"))).ext("a:mentioned_uids", "2001,0"));

    for (name, own) in [("para mí", "1001"), ("para otra", "2003")] {
        add(
            &format!("susurro {name}"),
            if own == YO { YO } else { "2003" },
            msg(G, 5, 7, BETO, text("psst")).ext("s:visible", "2002,1001;2001"),
        );
        add(
            &format!("oculto {name}"),
            if own == YO { YO } else { "2003" },
            msg(G, 5, 7, BETO, text("psst")).ext("s:invisible", "2003 2001"),
        );
    }
    add("anulado", YO, msg(A, 6, 7, ANA, text("ya no")).ext("s:is_recalled", "1").ext("s:recall_uid", "2001"));
    add(
        "reacciones de otro",
        YO,
        msg(A, 7, 70002, ANA, Value::Null).ext("s:server_message_id", "900001").with(props(&[
            ("e:😂", &[ANA, 1001]),
            ("e:love", &[ANA, 1001, BETO]),
            ("x:y", &[1]),
        ])),
    );
    add("anula otro", YO, msg(A, 8, 50021, ANA, Value::Null).ext("s:server_message_id", "900001").ext("s:recall_uid", "2001"));
    add("comando", YO, msg(A, 9, 50001, 1001, json!({ "command_type": 1 })));
    add(
        "reacciones propias",
        YO,
        msg(A, 7, 7, ANA, text("r")).with(props(&[("e:❤", &[1001]), ("e:love", &[1001, ANA]), ("e:❤️", &[1001]), ("e:👍", &[BETO])])),
    );

    let tips = json!({ "tips": "Racha de {{1}} días {{2}} {{b}}  fin {{3}}", "template": [
        { "key": 1, "name": "5" }, { "key": "2", "action": 200002, "name": "ícono" }, { "key": "b", "name": "." },
        { "key": 3, "name": "Restablecer", "extra": { "panel_schema": "x://streak_restore" } } ] });
    add("aviso", YO, msg(A, 10, 1, ANA, tips));
    add("aviso de fijado", YO, msg(G, 10, 1, ANA, json!({ "tips": "Ana fijó un mensaje", "scene": "dm_pin" })));
    add(
        "invitación",
        YO,
        msg(
            A,
            11,
            1033,
            ANA,
            json!({ "aweType": 103301, "group": { "name": "\u{2068}Los del barrio\u{2069} ", "avatar_url": "https://x/g.jpeg", "group_size": 12 }, "inviter_name": "Ana" }),
        ),
    );
    add(
        "felicitación",
        YO,
        msg(A, 12, 1814, ANA, Value::Null)
            .card(Pb::new().bytes(15, Pb::new().bytes(2, Pb::new().str(1, "Feliz día").str(2, "Hola").str(3, "Ana").str(5, "christmas")))),
    );
    let poll = Pb::new()
        .text(3, "¿Pizza?")
        .bytes(4, Pb::new().varint(1, 1).text(2, "Sí"))
        .bytes(4, Pb::new().varint(1, 2).text(2, "No"))
        .varint(5, 1)
        .varint(7, T0);
    add("encuesta", YO, msg(G, 13, 1825, ANA, Value::Null).card(Pb::new().bytes(25, poll)));
    let head = Pb::new().text(2, "Título").text(3, "Subtítulo");
    let banner =
        Pb::new().bytes(1, head).bytes(2, Pb::new().bytes(3, Pb::new().str(2, "https://x/1.webp?x-expires=1000"))).bytes(2, Pb::new());
    add(
        "tarjeta con título",
        YO,
        msg(A, 14, 1801, ANA, Value::Null).card(Pb::new().bytes(2, banner)).with(Pb::new().str(21, "collection")),
    );
    let app = |t: &str| {
        Pb::new().bytes(
            101,
            Pb::new()
                .bytes(1, Pb::new().str(9, r#"{"bizData":{"status":"PENDING"}}"#))
                .bytes(11, Pb::new().text(1, "Invitaste").text(2, t)),
        )
    };
    add(
        "mascota",
        YO,
        msg(A, 15, 2000, ANA, Value::Null).card(app(": te invitó")).with(Pb::new().str(21, "streak_group_pet_egg_invitation")),
    );
    add("tarjeta dinámica", YO, msg(A, 15, 2000, ANA, Value::Null).card(app(": te invitó")).with(Pb::new().str(21, "otra")));
    add("tarjeta dinámica mía", YO, msg(A, 15, 2000, 1001, Value::Null).card(app("")));
    add("tarjeta dinámica sin texto", YO, msg(A, 15, 2000, ANA, Value::Null).card(app(" :: ")));

    add("gif", YO, msg(A, 16, 5, ANA, json!({ "aweType": 502, "text": "no", "url": urls(&["https://t/a.webp", "https://t/a.gif"]) })));
    add(
        "video",
        YO,
        msg(
            A,
            17,
            8,
            ANA,
            json!({ "aweType": 800, "itemId": "555", "uid": "66", "cover_url": urls(&["https://c/a.webp?q=.jpg", "https://c/a.jpeg?x-expires=99"]), "content_name": "autor", "content_thumb": urls(&["https://c/t.png"]) }),
        ),
    );
    add("video sin portada", YO, msg(A, 17, 8, ANA, json!({ "itemId": "555", "content_thumb": urls(&["https://c/t.webp"]) })));
    add("publicación", YO, msg(A, 17, 8, ANA, json!({ "aweType": 810, "itemId": "556" })));
    add(
        "foto",
        YO,
        msg(A, 18, 1802, ANA, json!({ "hack": "1" })).card(
            Pb::new().bytes(4, Pb::new().bytes(1, picture("https://f/1?x-expires=99999999999", "aa")).bytes(2, picture("https://f/2", ""))),
        ),
    );
    let mine = Pb::new()
        .str(3, "cc")
        .bytes(20, Pb::new().str(1, "full").str(2, "https://f/3").varint(20, 640).varint(21, 480))
        .bytes(20, Pb::new().str(1, "preview").str(2, "https://f/4"));
    let bare = Pb::new().bytes(4, Pb::new().bytes(1, Pb::new().str(1, "tos/x").str(6, "bb")));
    add("foto mía", YO, msg(A, 18, 1802, 1001, Value::Null).card(bare.clone()).with(Pb::new().bytes(24, mine)));
    add("foto en vivo", YO, msg(A, 18, 1802, ANA, Value::Null).card(bare.clone()));
    add(
        "foto solo con vista previa",
        YO,
        msg(A, 18, 1802, ANA, Value::Null)
            .card(bare)
            .with(Pb::new().bytes(24, Pb::new().bytes(20, Pb::new().str(1, "preview").str(2, "https://f/4").varint(20, 9)))),
    );
    let clip = Pb::new()
        .bytes(20, Pb::new().str(1, "cover").str(2, "https://v/c.jpg"))
        .bytes(20, Pb::new().str(1, "play").str(2, "https://v/p.mp4").varint(20, 720).varint(21, 1280).varint(22, 12_345));
    add("video privado", YO, msg(A, 19, 1803, ANA, Value::Null).with(Pb::new().bytes(24, clip)));
    let one = Pb::new().bytes(3, Pb::new().str(2, "https://v/d.jpg")).bytes(6, sized(100, 200));
    add("video privado en vivo", YO, msg(A, 19, 1803, ANA, Value::Null).card(Pb::new().bytes(5, Pb::new().bytes(1, one))));

    let meta = Pb::new()
        .str(1, "")
        .kv(2, "a:sticker_id", "82731579")
        .kv(2, "a:sticker_type", "14")
        .kv(2, "a:sticker_creator_user_id", "9")
        .kv(2, "a:sticker_set_id", "4")
        .kv(2, "a:typing_reco_id", "reco");
    let st = Pb::new()
        .bytes(1, Pb::new().str(1, "tos/s").str(2, "https://s/1.awebp").bytes(5, sized(300, 301)))
        .text(2, "")
        .varint(3, 1)
        .bytes(5, "no")
        .bytes(200, Pb::new().bytes(1, meta));
    add("sticker", YO, msg(A, 20, 1805, ANA, json!({ "hack": "1" })).card(Pb::new().bytes(7, &st)));
    add(
        "sticker con etiqueta",
        YO,
        msg(A, 20, 1805, ANA, json!({ "hack": "1" })).card(Pb::new().bytes(7, st)).with(Pb::new().str(21, "avatar")),
    );
    let nudge = Pb::new()
        .bytes(2, Pb::new().bytes(6, Pb::new().str(1, "te animó")))
        .bytes(9, "https://p16.example.com/no.png https://p16.tiktokcdn.com/si~tplv.webp?a=1&b=2");
    add("toque", YO, msg(A, 20, 1805, ANA, json!({ "hack": "1" })).card(Pb::new().bytes(7, nudge)));

    let long: Vec<f32> = (0..97).map(|i| ((i * 37) % 50) as f32 / 10.0 - 2.0).collect();
    let voice = |w: Pb, t: &str| Pb::new().bytes(14, Pb::new().bytes(1, w).bytes(102, Pb::new().bytes(3, Pb::new().str(1, t))));
    add(
        "voz",
        YO,
        msg(A, 21, 1813, ANA, json!({ "x": 1 }))
            .card(voice(wave(&long, false), "[mensaje de voz] 1:05"))
            .with(Pb::new().bytes(24, Pb::new().str(1, "v0"))),
    );
    add("voz empaquetada", YO, msg(A, 21, 1813, ANA, Value::Null).card(voice(wave(&[0.5, f32::NAN, -1.0, f32::INFINITY], true), "0:02")));
    add("voz plana", YO, msg(A, 21, 1813, ANA, Value::Null).card(voice(wave(&[0.0, 0.0], true), "sin hora")));

    add(
        "sonido",
        YO,
        msg(
            A,
            22,
            22,
            ANA,
            json!({ "music_id": "77", "title": "Canción", "user_count": 123456, "music_cover": urls(&["https://m/c.jpeg"]), "cover_url": [urls(&["https://m/1"]), urls(&[]), urls(&["https://m/2"]), urls(&["https://m/3"]), urls(&["https://m/4"])] }),
        ),
    );
    add("perfil", YO, msg(A, 23, 25, ANA, json!({ "uid": "5", "name": "Pepa", "desc": "pepa", "avatar": urls(&["https://a/p.webp"]) })));
    add(
        "live",
        YO,
        msg(
            A,
            24,
            1021,
            ANA,
            json!({ "room_id": "88", "room_owner_id": "2003", "room_owner_name": "Caro", "room_owner_avatar": urls(&["https://a/c.jpeg"]), "cover_url": urls(&["https://l/c.jpeg"]) }),
        ),
    );
    add(
        "comentario",
        YO,
        msg(
            A,
            25,
            40,
            ANA,
            json!({ "comment": "jaja", "author_name": "Pepa", "avatar_url": urls(&["https://a/p.jpeg"]), "cover_url": urls(&["https://c/c.jpeg"]), "aweme_id": "555", "comment_like_count": 7, "comment_image_list": [urls(&["https://i/1"])] }),
        ),
    );
    for (status, from) in [(14u64, 1001), (7, ANA), (9, ANA), (10, ANA), (9, 1001)] {
        let c = Pb::new()
            .varint(2, status)
            .varint(3, 65_000)
            .bytes(4, Pb::new().text(1, "Llamaste").text(2, "Te llamó").text(3, "Videollamada (VIDEO)"));
        add(&format!("llamada {status} de {from}"), YO, msg(A, 26, 1823, from, Value::Null).card(Pb::new().bytes(23, c)));
    }
    add("llamada sin texto", YO, msg(A, 26, 1823, ANA, Value::Null).card(Pb::new().bytes(23, Pb::new().varint(2, 9))));

    let who = |uid: &str, n: &str| json!({ "uid": uid, "nickname": n });
    let (yo, ana, beto, caro, dani) =
        (who("1001", "Yo"), who("2001", "Ana"), who("2002", "Beto"), who("2003", "Caro"), who("2004", "Dani"));
    for event in 103101..=103116 {
        for (n, subj, obj) in [
            ("yo", json!([yo]), json!([ana, beto])),
            ("ana", json!([ana]), json!([yo])),
            ("varios", json!([ana, beto, caro]), json!([yo, ana, beto, caro, dani])),
            ("nadie", json!([]), json!([])),
        ] {
            let o = json!({ "aweType": event, "subject_users": subj, "object_users": obj, "group_name": " Nuevo ", "max_display_subject_users": 2 });
            add(&format!("grupo {event} {n}"), YO, msg(G, 27, 1000, ANA, o));
        }
    }

    for (name, hint, kind) in [
        ("texto", text("lo de antes"), 7u64),
        ("vacía", json!({}), 7),
        ("video", json!({ "aweType": 800, "itemId": "5", "cover_url": urls(&["https://c/a.jpeg"]) }), 8),
        ("publicación", json!({ "aweType": 810, "text": "mira", "content_thumb": urls(&["https://c/b.webp"]) }), 8),
        ("sticker", json!({ "aweType": 1805 }), 1805),
        ("foto", json!({ "hack": "1" }), 1802),
        ("voz", json!({}), 1813),
        ("sonido", json!({ "title": "Canción", "music_cover": urls(&["https://m/c.jpeg"]) }), 22),
        ("sonido sin nombre", json!({}), 22),
        ("perfil", json!({ "name": "Pepa", "avatar": urls(&["https://a/p.jpeg"]) }), 25),
        ("live", json!({ "room_owner_name": "Caro", "room_owner_avatar": urls(&["https://a/c.jpeg"]) }), 1021),
        ("llamada", json!({}), 1823),
    ] {
        add(&format!("cita {name}"), YO, msg(A, 28, 7, ANA, json!({ "aweType": 703, "text": "re" })).with(cita(hint, kind)));
    }
    let raw = |content: &[u8]| Pb::new().str(1, A).varint(3, 1).varint(6, 7).varint(7, ANA).bytes(8, content);
    out.push(("json roto".into(), YO, raw(b"{\"text\":\"x\"")));
    out.push(("medio emoji".into(), YO, raw(br#"{"aweType":700,"text":"a\ud83d b"}"#)));
    out.push(("utf-8 roto".into(), YO, Pb::new().bytes(1, b"a\xffb").varint(6, 7).str(8, r#"{"text":"x"}"#)));
    out.push(("salto dentro".into(), YO, raw(b"{\"text\":\"a\nb\"}")));
    let whole = out[0].2.0.clone();
    out.push(("cortado".into(), YO, Pb(whole[..whole.len() - 3].to_vec())));
    out.push(("nada".into(), YO, Pb::new()));
    out.into_iter().map(|(n, o, b)| (n, o.to_owned(), b.0)).collect()
}

pub fn im(cmd: u32, body: Pb) -> String {
    b64(Pb::new().varint(1, u64::from(cmd)).varint(3, 0).bytes(6, Pb::new().bytes(cmd, body)))
}

pub fn rule(url: &str, body: String) -> Value {
    json!({ "url": url, "body": body })
}

pub fn rule_if(url: &str, key: &str, v: Value, body: String) -> Value {
    json!({ "url": url, key: v, "body": body })
}

pub fn perfiles() -> Value {
    let one = |uid: &str, user: &str, nick: &str, follow: i32, follower: i32, block: bool, ext: &str| {
        let av = json!({ "avatar_small": urls(&[&format!("https://a/{user}.webp")]), "avatar_thumb": urls(&["https://a/x.webp", &format!("https://a/{user}{ext}?s=1")]) });
        json!({ "im_user_profile": { "user_id_str": uid, "unique_id": user, "nick_name": nick, "follow_status": follow, "follower_status": follower, "block_info": { "block": block }, "avatars": av } })
    };
    let users = json!([
        one("1001", "yo", "Yo Mismo", 0, 0, false, ".jpeg"),
        one("2001", "ana", "Ana", 2, 1, false, ".jpeg"),
        one("2002", "beto", "", 4, 0, false, ".webp"),
        one("2003", "caro", "Caro", 0, 1, true, ".png"),
        one("2009", "extra", "Extraña", 0, 0, false, ".jpg"),
    ]);
    rule("/im/user/profile/", b64(json!({ "users": users }).to_string()))
}

pub fn grupo(name: &str, more_people: bool) -> Pb {
    let p = |uid: u64, order: u64, role: u64, nick: &str| Pb::new().varint(1, uid).varint(2, order).varint(3, role).str(4, nick);
    let mut people = Pb::new().bytes(1, p(BETO, 1, 0, "")).bytes(1, p(1001, 2, 1, "")).bytes(1, p(ANA, 3, 2, "\u{2068}Anita\u{2069}"));
    if more_people {
        people = people.bytes(1, p(CARO, 4, 0, ""));
    }
    let core = Pb::new().str(5, name).str(6, "del barrio").str(7, "https://g/f.jpeg").kv(11, "a:audit_switch", "1").kv(
        11,
        "a:s_group_member_limit",
        "32",
    );
    let pic = Pb::new().bytes(
        3,
        Pb::new()
            .bytes(2, Pb::new().str(2, "tos/fondo").str(10, &"0b".repeat(32)))
            .varint(3, ANA)
            .str(6, if more_people { "https://x.tiktokv.com/fondo?vence=1" } else { "" }),
    );
    let core = core.bytes(21, Pb::new().bytes(1, Pb::new().varint(1, 3).bytes(2, Pb::new().bytes(1, pic))));
    let set = Pb::new().varint(17, 3).varint(7, 5).str(19, "_starred_").kv(9, "a:mute_notification", "0");
    Pb::new()
        .str(1, G)
        .varint(2, 7700)
        .varint(3, 2)
        .bytes(6, people)
        .varint(7, if more_people { 4 } else { 3 })
        .varint(11, 9)
        .bytes(50, core)
        .bytes(51, set)
}

pub fn privado(id: &str, short: u64, badge: u64, read: u64, set: Pb) -> Pb {
    Pb::new()
        .str(1, id)
        .varint(2, short)
        .varint(3, 1)
        .varint(7, 2)
        .varint(11, badge)
        .bytes(50, Pb::new())
        .bytes(51, Pb::new().varint(17, read).raw(set))
}

fn racha(cmd: u64, days: u64, conv: &'static str, idx: u64) -> Pb {
    let sv = Pb::new().varint(3, days).varint(7, 2).varint(11, 1_700_090_000).varint(12, 1_700_180_000);
    msg(conv, idx, 100001, ANA, Value::Null).card(Pb::new().bytes(200, Pb::new().varint(1, cmd).bytes(2, sv))).pb()
}

pub fn pagina(list: &[Pb], next: u64, more: bool) -> String {
    im(301, list.iter().fold(Pb::new(), |b, m| b.bytes(1, m)).varint(2, next).varint(3, u64::from(more)))
}

pub fn historial(before: u64, list: &[Pb], next: u64, more: bool) -> Value {
    rule_if("/v1/message/get_by_conversation", "before", json!(before.to_string()), pagina(list, next, more))
}

fn llega(cmd: u32, body: Pb) -> Value {
    json!(["push", b64(Pb::new().bytes(8, Pb::new().varint(1, u64::from(cmd)).bytes(6, Pb::new().bytes(cmd, body))))])
}

pub fn nuevo(m: &Pb, badge: u64) -> Value {
    llega(500, Pb::new().bytes(5, m).bytes(25, Pb::new().varint(4, badge)))
}

pub fn answer(status: i32, body: Pb, why: &str) -> Value {
    json!(["answer", status, b64(body), why])
}

pub fn texto(conv: &'static str, idx: u64, from: u64, s: &str) -> Pb {
    msg(conv, idx, 7, from, text(s)).pb()
}

pub fn pasos() -> Vec<Value> {
    let mut out: Vec<Value> = Vec::new();
    let mut step = |name: &str, wait: u32, http: Vec<Value>, actions: Vec<Value>| {
        let mut http = http;
        http.push(perfiles());
        out.push(json!({ "name": name, "wait": wait, "http": http, "do": actions }));
    };
    let inbox = "/v2/message/get_by_user_init";
    let page = |convs: &[Pb], msgs: &[Pb], next: u64| {
        let b = msgs.iter().fold(Pb::new(), |b, m| b.bytes(1, m));
        im(203, convs.iter().fold(b, |b, c| b.bytes(2, c)).varint(4, next).varint(5, u64::from(next > 0)))
    };
    let with = |mut v: Value, inbox: u64| {
        v["inbox"] = json!(inbox);
        v
    };
    let combo = |inbox: u64, list: Vec<Pb>| {
        let e = list.iter().fold(Pb::new().varint(1, inbox), |b, m| b.bytes(2, m));
        im(204, Pb::new().bytes(1, e))
    };
    let inicio = |g: &str| {
        vec![
            with(
                rule_if(
                    inbox,
                    "offset",
                    json!("0"),
                    page(
                        &[privado(A, 11, 5, 3, Pb::new())],
                        &[texto(A, 90, 1001, "último mío"), texto(A, 89, ANA, "antes"), racha(3, 6, A, 91)],
                        10,
                    ),
                ),
                0,
            ),
            with(
                rule_if(
                    inbox,
                    "offset",
                    json!("10"),
                    page(
                        &[
                            privado("0:1:1001:2003", 13, 2, 0, Pb::new().varint(6, 1)),
                            privado("0:1:1001:2004", 14, 1, 0, Pb::new().varint(8, 3)),
                        ],
                        &[],
                        0,
                    ),
                ),
                0,
            ),
            with(rule(inbox, page(&[grupo(g, false)], &[texto(G, 50, ANA, "hola grupo")], 0)), 1),
            with(
                rule(inbox, page(&[privado("0:1:1001:2009", 19, 4, 1, Pb::new())], &[texto("0:1:1001:2009", 7, 2009, "te conozco?")], 0)),
                3,
            ),
            rule("/v1/message/get_by_user_combo", combo(1, vec![racha(4, 3, G, 51)])),
        ]
    };
    step("inicio", 900, inicio("\u{2068}Los del barrio\u{2069}"), vec![json!(["start"])]);
    step("vencidos", 200, vec![], vec![json!(["items", "555", false, true]), json!(["items", "556", true, false])]);

    let video = |idx: u64, id: &str, cover: &str| {
        msg(A, idx, 8, ANA, json!({ "aweType": 800, "itemId": id, "cover_url": urls(&[cover]), "content_name": "autor" })).pb()
    };
    let nuevos = vec![
        texto(A, 90, 1001, "último mío"),
        msg(A, 89, 70002, ANA, Value::Null).ext("s:server_message_id", "900080").with(props(&[("e:😂", &[ANA, 1001])])).pb(),
        msg(A, 88, 70002, ANA, Value::Null).ext("s:server_message_id", "900080").with(props(&[("e:👍", &[ANA])])).pb(),
        racha(3, 6, A, 87),
        msg(A, 86, 7, ANA, json!({ "aweType": 703, "text": "re" })).with(cita(text("hola"), 7)).pb(),
        video(85, "555", "https://c/1.jpeg?x-expires=1000"),
        video(84, "556", "https://c/2.jpeg?x-expires=1000"),
        texto(A, 80, ANA, "con reacciones"),
    ];
    step(
        "primera página",
        500,
        vec![
            historial(0, &nuevos, 80, true),
            rule("/api/item/availability", b64(json!({ "availabities": [{ "id": "556", "available": false }] }).to_string())),
        ],
        vec![json!(["fetchMessages", A, "", 1])],
    );
    let viejos = vec![
        texto(A, 70, ANA, "viejo"),
        msg(A, 69, 1021, ANA, json!({ "room_id": "88", "room_owner_id": "2003", "room_owner_avatar": urls(&["https://a/c.jpeg"]) })).pb(),
    ];
    let ocultos = vec![msg(A, 75, 50001, 1001, json!({ "command_type": 1 })).pb()];
    step(
        "página vieja",
        500,
        vec![historial(80, &ocultos, 75, true), historial(75, &viejos, 69, false)],
        vec![json!(["fetchMessages", A, "80", 1])],
    );
    step("el final", 300, vec![], vec![json!(["fetchMessages", A, "69", 1])]);
    let frescos = vec![
        video(85, "555", "https://c/1.jpeg?x-expires=99999999999"),
        video(84, "556", "https://c/2.jpeg?x-expires=99999999999"),
        texto(A, 80, ANA, "con reacciones"),
    ];
    step("desde lo guardado", 700, vec![historial(86, &frescos, 80, true)], vec![json!(["fetchMessages", A, "", 2])]);
    step("recorrido", 300, vec![], vec![json!(["scanHistory", A, ""])]);
    step("chat desconocido", 300, vec![], vec![json!(["fetchMessages", "0:1:1001:9999", "", 3])]);
    step(
        "solicitud sin guardar",
        400,
        vec![historial(0, &[texto("0:1:1001:2009", 7, 2009, "te conozco?")], 7, false)],
        vec![json!(["fetchMessages", "0:1:1001:2009", "", 4])],
    );
    step(
        "error",
        300,
        vec![json!({ "url": "/v1/message/get_by_conversation", "error": "se cayó" })],
        vec![json!(["fetchMessages", G, "", 5])],
    );

    step("llega un texto", 500, vec![], vec![nuevo(&texto(A, 92, ANA, "¿estás?"), 6)]);
    step(
        "abierto",
        400,
        vec![],
        vec![
            json!(["setActiveConversation", A]),
            nuevo(&texto(A, 93, ANA, "hola?"), 7),
            json!(["markRead", G]),
            json!(["markRead", "0:1:1001:2009"]),
        ],
    );
    step(
        "cerrado",
        400,
        vec![],
        vec![
            json!(["setActiveConversation", ""]),
            nuevo(&texto(A, 94, 1001, "aquí"), 8),
            nuevo(&texto(G, 52, BETO, "ey"), 0),
            nuevo(&texto("0:1:1001:2009", 8, 2009, "?"), 5),
        ],
    );
    let photo = |url: &str| msg(A, 95, 1802, ANA, Value::Null).card(Pb::new().bytes(4, Pb::new().bytes(1, picture(url, "aa")))).pb();
    step(
        "foto en vivo",
        2300,
        vec![historial(0, &[photo("https://f/1"), texto(A, 94, 1001, "aquí")], 94, true)],
        vec![nuevo(&photo(""), 9)],
    );
    step(
        "reacciones y anulados",
        400,
        vec![],
        vec![
            nuevo(&msg(A, 96, 70002, ANA, Value::Null).ext("s:server_message_id", "900092").with(props(&[("e:🔥", &[1001])])).pb(), 0),
            nuevo(&msg(A, 97, 50021, ANA, Value::Null).ext("s:server_message_id", "900092").ext("s:recall_uid", "2001").pb(), 0),
            nuevo(&msg(A, 98, 50021, 1001, Value::Null).ext("s:server_message_id", "900095").ext("s:recall_uid", "1001").pb(), 0),
            nuevo(&racha(4, 7, A, 99), 0),
        ],
    );
    step(
        "leído",
        400,
        vec![],
        vec![
            llega(501, Pb::new().str(1, A).varint(2, 1).varint(3, 94).varint(5, ANA)),
            llega(501, Pb::new().str(1, A).varint(2, 1).varint(3, 93).varint(5, ANA)),
            nuevo(
                &msg(
                    "0:1:1001:2003",
                    9,
                    50001,
                    1001,
                    json!({ "command_type": 1, "conversation_id": "0:1:1001:2003", "read_badge_count_v2": 2 }),
                )
                .pb(),
                2,
            ),
        ],
    );
    let escribe =
        |uid: u64, conv: &str, kind: u64, state: u64| llega(510, Pb::new().varint(1, uid).str(2, conv).varint(4, kind).varint(5, state));
    step(
        "escribiendo",
        300,
        vec![],
        vec![
            escribe(ANA, A, 1, 3),
            escribe(ANA, G, 2, 3),
            escribe(BETO, G, 2, 3),
            escribe(ANA, G, 2, 4),
            escribe(1001, G, 2, 3),
            json!(["typingNames", G]),
        ],
    );
    step("dejó de escribir", 300, vec![], vec![escribe(ANA, A, 1, 4), nuevo(&texto(G, 53, BETO, "listo"), 0), json!(["typingNames", G])]);
    step("desconocido en vivo", 2000, inicio("Barrio nuevo"), vec![nuevo(&texto("0:1:1001:2010", 1, 2010, "nuevo"), 1)]);
    step(
        "lz4 y basura",
        300,
        vec![],
        vec![
            json!(["push", b64(Pb::new().str(6, "__lz4").bytes(8, [0x20, 1, 2]))]),
            json!(["push", b64(b"\xff\xff")]),
            json!(["push", ""]),
        ],
    );
    step("solicitudes del grupo", 400, vec![], vec![nuevo(&msg(G, 54, 90001, CARO, json!({ "apply_id": 5 })).pb(), 0)]);
    let nuevo_grupo = rule("/v2/conversation/get_info_list", im(610, Pb::new().bytes(1, grupo("Barrio", true))));
    step("cambió el grupo", 2200, vec![nuevo_grupo.clone()], vec![nuevo(&msg(G, 55, 1000, ANA, json!({ "aweType": 103105, "subject_users": [{ "uid": "2001", "nickname": "Ana" }], "object_users": [{ "uid": "2003", "nickname": "Caro" }] })).pb(), 0)]);

    let dia = vec![
        texto(A, 105, ANA, "te lo perdiste"),
        msg(A, 104, 70002, ANA, Value::Null).ext("s:server_message_id", "900080").with(props(&[("e:👀", &[ANA])])).pb(),
        texto(A, 94, 1001, "aquí"),
        texto(A, 90, 1001, "último mío"),
    ];
    step(
        "reconecta",
        2200,
        vec![historial(0, &dia, 90, true)].into_iter().chain(inicio("Barrio")).collect(),
        vec![json!(["fetchMessages", A, "", 6, "…"]), json!(["closed"]), json!(["opened"])],
    );
    let sealed = lk_dm::crypto::encrypt(&[11; 32], &[5; 12], b"\x89PNG de mentira").unwrap();
    step(
        "grupo guardado",
        700,
        vec![
            rule("tiktokv.com/fondo", b64(sealed)),
            nuevo_grupo.clone(),
            historial(0, &[texto(G, 53, BETO, "listo"), texto(G, 50, ANA, "hola grupo")], 50, true),
        ],
        vec![json!(["fetchMessages", G, "", 7])],
    );
    let muchos: Vec<Value> = (0..12u64)
        .map(|p| {
            let top = 500 - p * 20;
            let list: Vec<Pb> = (0..20).map(|i| texto(G, top - i, BETO, &format!("n{}", top - i))).collect();
            historial(if p == 0 { 0 } else { top + 1 }, &list, top - 19, true)
        })
        .collect();
    step("hueco", 2600, muchos.into_iter().chain(inicio("Barrio")).collect(), vec![json!(["closed"]), json!(["opened"])]);

    let cambiado = |m: Msg, ms: u64| m.with(Pb::new().varint(11, ms));
    let base = |idx: u64| msg(A, idx, 7, ANA, text(&format!("n{idx}")));
    let (r1, r2) = (props(&[("e:😂", &[ANA])]), props(&[("e:👍", &[BETO, 1001]), ("e:love", &[BETO])]));
    let antes = [
        base(134).pb(),
        cambiado(base(133), 5).with(r1.clone()).pb(),
        cambiado(base(132), 5).with(r1.clone()).pb(),
        base(131).pb(),
        base(130).pb(),
        texto(A, 105, ANA, "te lo perdiste"),
    ];
    step(
        "más mensajes",
        2300,
        [historial(0, &antes, 105, true)].into_iter().chain(inicio("Barrio")).collect(),
        vec![json!(["closed"]), json!(["opened"])],
    );
    step("se ven", 400, vec![], vec![json!(["fetchMessages", A, "", 9])]);
    let ahora = [
        base(135).ext("s:is_recalled", "1").ext("s:recall_uid", "2001").pb(),
        base(134).ext("s:is_recalled", "1").ext("s:recall_uid", "2001").pb(),
        cambiado(base(133), 6).with(r2).pb(),
        cambiado(base(132), 7).pb(),
        base(130).pb(),
        texto(A, 105, ANA, "te lo perdiste"),
    ];
    step(
        "cambió lo guardado",
        2300,
        [historial(0, &ahora, 105, true)].into_iter().chain(inicio("Barrio")).collect(),
        vec![json!(["closed"]), json!(["opened"])],
    );
    step("se ve lo cambiado", 400, vec![], vec![json!(["fetchMessages", A, "", 10])]);

    const HOY: u64 = 9_000_000_000_000_000;
    let reciente = |n: u64| msg("0:1:1001:2003", HOY + n, 7, CARO, text(&format!("r{n}")));
    let c = "0:1:1001:2003";
    let hoy: Vec<Pb> = (0..20).map(|i| reciente(60 - i).pb()).collect();
    let ayer: Vec<Pb> = (0..5).map(|i| reciente(40 - i).pb()).collect();
    step("chat de hoy", 400, vec![historial(0, &hoy, HOY + 41, true)], vec![json!(["fetchMessages", c, "", 11])]);
    let corte = (HOY + 41).to_string();
    step("más de hoy", 400, vec![historial(HOY + 41, &ayer, HOY + 36, false)], vec![json!(["fetchMessages", c, corte, 11])]);
    let otra = [
        reciente(40).ext("s:is_recalled", "1").ext("s:recall_uid", "2003").pb(),
        cambiado(reciente(39), 9_100_000_000_000).with(r1).pb(),
        reciente(37).pb(),
        reciente(36).pb(),
    ];
    step("repaso", 500, vec![historial(HOY + 41, &otra, HOY + 36, false)], vec![json!(["fetchMessages", c, corte, 12])]);
    step("repaso, solo una vez", 400, vec![historial(HOY + 41, &otra, HOY + 36, false)], vec![json!(["fetchMessages", c, corte, 13])]);

    let quote = |id: &str| json!(["sendText", A, " va ", id, {}]);
    step(
        "textos",
        300,
        vec![],
        vec![
            json!(["setBubble", "7698604062828139014"]),
            json!(["sendText", A, "  hola \"tú\" \\ ñ😀\n ", "", {}]),
            json!(["setBubble", ""]),
            json!(["sendText", G, "😀 @Ana y @Ana María, @todos", "", { "mentions": [{ "name": "Ana", "uid": "2001" }, { "name": "Ana María", "uid": "2003" }, { "name": "todos", "uid": "0" }] }]),
            json!(["sendText", G, "psst", "", { "visibleTo": ["2001", "2002"], "clientId": "11111111-1111-4111-8111-111111111111" }]),
            json!(["sendText", G, "psst", "", { "hiddenFrom": ["2001"] }]),
            json!(["sendText", A, "psst", "", { "visibleTo": ["2001"] }]),
            json!(["sendText", A, "   ", "", {}]),
            json!(["sendText", "nada", "x", "", {}]),
            quote("900105"),
            quote("900085"),
            quote("900069"),
            quote("900090"),
            quote("900134"),
        ],
    );
    step(
        "tarjetas",
        300,
        vec![],
        vec![
            json!(["sendCard", A, "Feliz día", "Hola", "Yo", ""]),
            json!(["sendCard", G, "Feliz día", "Hola", "Yo", "ramadan"]),
            json!(["sendBanner", A, "Título \"x\"", "Sub ñ"]),
            json!(["sendPetInvite", G]),
            json!(["sendCard", "0:1:1001:2009", "a", "b", "c", ""]),
            json!(["shareComment", A, "555", "77"]),
            json!(["shareComment", A, "555", ""]),
            json!(["sendGif", A, "https://media.tenor.com/abc/tenor.GIF?x=1", 220, 180]),
            json!(["sendGif", A, "http://no", 1, 1]),
            json!(["sendGroupInvite", A, { "convId": G, "inviteId": "inv1", "name": "Barrio", "avatar": "https://g/f.jpeg", "members": 4 }]),
            json!(["sendGroupInvite", A, {}]),
        ],
    );
    step(
        "compartir",
        300,
        vec![],
        vec![
            json!(["shareMusic", A, { "id": "77", "title": "Canción", "videoCount": 12, "cover": "https://m/c.jpeg" }]),
            json!(["shareMusic", A, { "id": "78", "title": "Sin portada" }]),
            json!(["shareMusic", A, {}]),
            json!(["shareLive", A, { "id": "88", "cover": "https://l/c", "owner": { "id": "2003", "secUid": "sec", "username": "caro", "nickname": "Caro", "avatar": "https://a/c" } }]),
            json!(["shareLive", A, {}]),
            json!(["shareProfile", A, { "id": "2003", "username": "caro", "nickname": "", "secUid": "sec", "avatar": "https://a/c" }]),
            json!(["shareProfile", A, {}]),
            json!(["shareProfile", "nada", {}]),
            json!(["shareVideo", A, { "id": "555", "desc": "mira", "video": { "type": "video", "cover": "https://c/1", "width": 720, "height": 1280 }, "author": { "id": "66", "username": "autor", "avatar": "https://a/a" } }]),
            json!(["shareVideo", A, { "id": "556", "desc": "", "video": { "type": "images" }, "author": { "id": "66", "username": "autor" } }]),
            json!(["shareVideo", A, {}]),
            json!(["react", A, "900105", "cliente", "😂", false]),
            json!(["react", A, "900105", "", "❤️", true]),
            json!(["react", "0:1:1001:2009", "1", "c", "x", false]),
            json!(["sendTyping", A, false]),
            json!(["sendTyping", A, true]),
            json!(["sendTyping", A, true]),
            json!(["sendTyping", A, false]),
            json!(["sendTyping", "0:1:1001:2009", true]),
        ],
    );
    step(
        "reenvíos",
        300,
        vec![],
        vec![
            json!(["forward", A, "900105"]),
            json!(["forward", G, "900085"]),
            json!(["forward", G, "900069"]),
            json!(["forward", G, "900055"]),
        ],
    );
    let eco = |cid: &str, status: u64, check: u64, why: &str| {
        let s = Pb::new().varint(1, 5).str(4, cid).varint(5, check).str(6, why);
        json!(["push", b64(Pb::new().bytes(8, Pb::new().varint(1, 100).varint(3, status).str(4, "OK").bytes(6, Pb::new().bytes(100, s))))])
    };
    let con_id = |n: u64| format!("22222222-2222-4222-8222-22222222222{n}");
    let mut envios: Vec<Value> = (0..6).map(|n| json!(["sendText", A, "x", "", { "clientId": con_id(n) }])).collect();
    envios.extend([
        eco(&con_id(0), 0, 0, ""),
        eco(&con_id(1), 0, 7, r#"{"status_msg":"No te sigue"}"#),
        eco(&con_id(2), 0, 7, r#"{"x":1}"#),
        eco(&con_id(3), 3, 0, ""),
        eco(&con_id(4), 0, 9, "directo"),
        eco("otro", 0, 0, ""),
    ]);
    step("respuestas a envíos", 300, vec![], envios);
    step("sin permiso", 300, vec![], vec![json!(["push", b64(Pb::new().str(8, "x sending_ban x"))])]);

    let keys = |kind: u64| {
        Pb::new()
            .varint(1, kind)
            .str(2, "espacio")
            .str(3, "subida.example.com")
            .str(6, "AKPRUEBA")
            .str(7, "token/de+prueba=")
            .str(8, "secreto")
    };
    let config = rule("/v1/media/upload_config", im(2059, Pb::new().bytes(1, keys(1)).bytes(1, keys(2))));
    let js = |url: &str, v: Value| rule(url, b64(v.to_string()));
    step(
        "foto",
        1200,
        vec![
            config.clone(),
            js(
                "Action=ApplyImageUpload",
                json!({ "Result": { "UploadAddress": { "UploadHosts": ["subida2.example.com"], "StoreInfos": [{ "StoreUri": "tos-x/abc", "Auth": "Bearer z" }], "SessionKey": "sesion" } } }),
            ),
            js("/upload/v1/tos-x/abc", json!({ "code": 2000 })),
            js("Action=CommitImageUpload", json!({ "Result": { "ok": 1 } })),
        ],
        vec![json!(["sendPhoto", G, "animado.gif", { "hiddenFrom": ["2001"] }]), json!(["sendPhoto", "nada", "animado.gif", {}])],
    );
    step(
        "video",
        1200,
        vec![
            config.clone(),
            js(
                "Action=ApplyUploadInner",
                json!({ "Result": { "InnerUploadAddress": { "UploadNodes": [{ "UploadHost": "subida3.example.com", "SessionKey": "s2", "StoreInfos": [{ "StoreUri": "v/1", "Auth": "a" }] }] } } }),
            ),
            js("/upload/v1/v/1", json!({ "code": 2000 })),
            js(
                "Action=CommitUploadInner",
                json!({ "Result": { "Results": [{ "Vid": "vid1", "PosterUri": "tos/poster", "VideoMeta": { "FileType": "video", "Width": 720, "Height": 1280, "Duration": 12.345, "Codec": "h264" } }] } }),
            ),
        ],
        vec![json!(["sendVideoFile", A, "animado.gif", {}])],
    );
    step(
        "foto rechazada",
        800,
        vec![config, js("Action=ApplyImageUpload", json!({ "ResponseMetadata": {} }))],
        vec![json!(["sendPhoto", A, "animado.gif", {}])],
    );
    step("sin claves", 500, vec![rule("/v1/media/upload_config", im(2059, Pb::new()))], vec![json!(["sendPhoto", A, "animado.gif", {}])]);

    let ok_photo = |url: &str, v: Value| rule(url, b64(v.to_string()));
    step(
        "foto de grupo",
        700,
        vec![
            ok_photo(
                "/tiktok/v1/im/upload_config",
                json!({ "image_upload_config": { "service_id": "portadas", "host": "subida4.example.com", "auth_token": { "access_key_id": "AK2", "secret_access_key": "s2", "session_token": "t2" } } }),
            ),
            ok_photo(
                "Action=ApplyImageUpload",
                json!({ "Result": { "UploadAddress": { "UploadHosts": ["subida5.example.com"], "StoreInfos": [{ "StoreUri": "tos-g/1", "Auth": "b" }], "SessionKey": "s" } } }),
            ),
            ok_photo("/upload/v1/tos-g/1", json!({ "code": 2000 })),
            ok_photo("Action=CommitImageUpload", json!({ "Result": { "ok": 1 } })),
            nuevo_grupo.clone(),
        ],
        vec![json!(["setGroupPhoto", G, "animado.gif", "…"]), answer(0, Pb::new().varint(2, 0), "")],
    );
    step(
        "foto de grupo sin permiso",
        500,
        vec![ok_photo("/tiktok/v1/im/upload_config", json!({ "status_code": 0 }))],
        vec![json!(["setGroupPhoto", G, "animado.gif"])],
    );

    let ok = || answer(0, Pb::new().varint(2, 0), "");
    step("nombre", 500, vec![nuevo_grupo.clone()], vec![json!(["setGroupName", G, " Barrio ", "…"]), ok()]);
    step(
        "descripción",
        500,
        vec![nuevo_grupo.clone()],
        vec![
            json!(["setGroupDescription", G, "x", "…"]),
            answer(0, Pb::new().varint(2, 1).varint(4, 8).str(5, r#"{"status_msg":"No eres admin"}"#), ""),
        ],
    );
    step("añadir", 500, vec![], vec![json!(["addMembers", G, ["2003", "2004"], "…"]), answer(0, Pb::new().varint(3, 0).varint(5, 77), "")]);
    step("sacar", 500, vec![nuevo_grupo.clone()], vec![json!(["removeMember", G, "2003", "…"]), answer(5, Pb::new(), "no se pudo")]);
    step("rol", 500, vec![nuevo_grupo.clone()], vec![json!(["setMemberRole", G, "2001", "owner", "…"]), answer(5, Pb::new(), "OK")]);
    step("apodo", 500, vec![nuevo_grupo.clone()], vec![json!(["setGroupNickname", G, "Jefe", "…"]), ok()]);
    step("aprobación", 500, vec![], vec![json!(["setJoinApproval", G, false, "…"]), ok()]);
    let pide = |uid: u64, state: u64, by: u64| Pb::new().varint(1, uid).varint(4, state).varint(5, 40 + uid).varint(10, by);
    step(
        "quién pide",
        500,
        vec![],
        vec![json!(["fetchJoinRequests", G, "…"]), answer(0, Pb::new().bytes(1, pide(CARO, 1, ANA)).bytes(1, pide(BETO, 2, ANA)), "")],
    );
    step(
        "responder",
        500,
        vec![],
        vec![json!(["answerJoinRequest", G, "2043", true, "…"]), answer(0, Pb::new().varint(2, 4).str(4, "texto suelto"), "")],
    );
    step("miembros", 300, vec![], vec![json!(["fetchGroupMembers", G])]);
    let leyo = |uid: u64, idx: u64| Pb::new().varint(1, uid).varint(3, idx).varint(4, idx);
    let lecturas = rule(
        "/v3/conversation/get_read_index",
        im(2000, Pb::new().bytes(1, leyo(ANA, 500)).bytes(1, leyo(BETO, 10)).bytes(1, leyo(1001, 900))),
    );
    step(
        "lecturas",
        400,
        vec![lecturas],
        vec![json!(["fetchReadIndex", A]), json!(["fetchReadIndex", G]), json!(["fetchReaders", G, "900500", "500"])],
    );
    step(
        "fijados",
        400,
        vec![rule(
            "/v1/message/get_pins",
            im(
                2205,
                Pb::new().bytes(1, texto(G, 53, BETO, "listo")).bytes(1, msg(G, 2, 7, ANA, text("no")).ext("s:is_recalled", "1").pb()),
            ),
        )],
        vec![json!(["fetchPins", G])],
    );
    step(
        "fijar",
        500,
        vec![rule("/v1/message/get_pins", im(2205, Pb::new()))],
        vec![json!(["setMessagePinned", G, "900053", true, "…"]), ok()],
    );
    step("fijar nada", 300, vec![], vec![json!(["setMessagePinned", G, "", false])]);
    step("fondo", 500, vec![], vec![json!(["setBackground", G, "", "…"]), ok()]);
    step("fondo rechazado", 500, vec![], vec![json!(["setBackground", A, "", "…"]), answer(0, Pb::new().varint(4, 3), "")]);
    let ajuste = |info: Pb| rule("/v1/conversation/set_setting_info", im(921, Pb::new().bytes(1, info)));
    step("fijar chat", 400, vec![ajuste(Pb::new().varint(7, 9))], vec![json!(["setPinned", A, true])]);
    step("silenciar", 400, vec![ajuste(Pb::new())], vec![json!(["setMuted", G, true])]);
    step("destacar", 400, vec![ajuste(Pb::new().varint(7, 1))], vec![json!(["setStarred", A, true])]);
    step("quitar estrella", 400, vec![ajuste(Pb::new().varint(7, 1))], vec![json!(["setStarred", G, false])]);
    step(
        "ajuste con error",
        400,
        vec![rule("/v1/conversation/set_setting_info", b64(Pb::new().varint(3, 8).str(4, "No se puede")))],
        vec![json!(["setPinned", A, false]), json!(["setPinned", "nada", false])],
    );
    step(
        "en vivo o no",
        500,
        vec![js("/check_alive/", json!({ "data": [{ "room_id_str": "88", "alive": true }, { "room_id": 89, "alive": false }] }))],
        vec![json!(["liveState", "88"]), json!(["liveState", ""]), json!(["liveState", "90"])],
    );
    step("ya se sabe", 200, vec![], vec![json!(["liveState", "88"]), json!(["liveState", "90"])]);

    step(
        "borrar",
        400,
        vec![rule("/v1/message/delete", im(701, Pb::new()))],
        vec![json!(["deleteMessage", A, "900080"]), json!(["deleteMessage", A, "x"])],
    );
    step("anular", 400, vec![rule("/v1/message/recall", im(702, Pb::new()))], vec![json!(["recallMessage", A, "900090"])]);
    step("no se anula", 400, vec![], vec![json!(["recallMessage", A, "900105"])]);
    step("guardado al final", 500, vec![], vec![json!(["fetchMessages", A, "", 8])]);
    let creado = grupo("", false);
    step(
        "grupo nuevo",
        700,
        vec![nuevo_grupo],
        vec![json!(["createGroup", ["2001", "2004"], "Otro", "…"]), answer(0, Pb::new().bytes(1, creado).varint(5, 0), "")],
    );
    step("sin grupo", 500, vec![], vec![json!(["createGroup", ["2001"], "", "…"]), answer(0, Pb::new().varint(5, 1).varint(2, 4), "")]);
    step("chat que ya estaba", 300, vec![], vec![json!(["openChatWith", "2001"]), json!(["openChatWith", "1001"])]);
    step(
        "chat nuevo",
        500,
        vec![],
        vec![json!(["openChatWith", "2002", "…"]), answer(0, Pb::new().bytes(1, privado("0:1:1001:2002", 12, 0, 0, Pb::new())), "")],
    );
    step("borrar chat", 500, vec![], vec![json!(["deleteChat", "0:1:1001:2003", "…"]), ok()]);
    step("borrar solicitud", 300, vec![], vec![json!(["deleteChat", "0:1:1001:2009"])]);
    step("salir", 500, vec![], vec![json!(["leaveGroup", G, "…"]), ok()]);
    out
}
