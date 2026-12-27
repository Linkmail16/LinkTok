#![recursion_limit = "256"]
mod comun;
#[allow(dead_code)]
#[path = "comun/datos.rs"]
mod datos;

use comun::{FakeAccount, FakeNet, unb64};
use datos::{A, ANA, BETO, G, historial, im, nuevo, privado, rule, texto};
use lk_dm::pb::{Fields, Pb};
use lk_dm::store::MessageStore;
use lk_dm::{Dirs, Dm, Event, SendOptions};
use lk_model::User;
use lk_net::{AccountEvent, WsMessage};
use parking_lot::Mutex;
use serde_json::{Value, json};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::Ordering::SeqCst;
use std::time::{Duration, Instant};

const INBOX: &str = "/v2/message/get_by_user_init";

struct App {
    dm: Dm,
    net: Arc<FakeNet>,
    account: Arc<FakeAccount>,
    events: crossbeam_channel::Receiver<Event>,
    dir: PathBuf,
}

impl Drop for App {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.dir);
    }
}

fn sleep(ms: u64) {
    std::thread::sleep(Duration::from_millis(ms));
}

fn answers(step: &str) -> Vec<Value> {
    let all = datos::pasos();
    all.iter().find(|s| s["name"] == step).unwrap_or_else(|| panic!("{step}"))["http"].as_array().unwrap().clone()
}

fn frame(push: &Value) -> WsMessage {
    WsMessage::Binary(unb64(&push[1]).into())
}

impl App {
    fn new(prepare: impl FnOnce(&Path)) -> Self {
        let dir = std::env::temp_dir().join(format!("lkdm-cortes-{:016x}", rand::random::<u64>()));
        std::fs::create_dir_all(&dir).unwrap();
        prepare(&dir);
        let net = Arc::new(FakeNet::default());
        let account = Arc::new(FakeAccount {
            me: user(datos::YO),
            net: net.clone(),
            listeners: Mutex::default(),
            country: "",
            slow: None,
            servers: Mutex::default(),
        });
        let (tx, events) = crossbeam_channel::unbounded();
        let dirs = Dirs { data: dir.join("datos"), cache: dir.join("cache"), settings: false };
        let dm = Dm::with(account.clone(), tx, Arc::new(|| {}), dirs, net.clone());
        assert!(dm.open_store(&dir.join("mensajes.db")));
        Self { dm, net, account, events, dir }
    }

    fn ready() -> Self {
        let app = Self::new(|_| {});
        app.rules(answers("inicio"));
        app.say(AccountEvent::Me(user(datos::YO)));
        app.until("la bandeja", || app.dm.connected() && app.dm.conversations().len() == 3 && !app.dm.loading());
        app
    }

    fn rules(&self, first: Vec<Value>) {
        let mut rules = self.net.rules.lock();
        let old = std::mem::take(&mut *rules);
        *rules = [first, old].concat();
    }

    fn say(&self, e: AccountEvent) {
        self.account.listeners.lock().iter().for_each(|l| l(e.clone()));
    }

    fn until(&self, what: &str, ok: impl Fn() -> bool) {
        let end = Instant::now() + Duration::from_secs(20);
        while !ok() {
            assert!(Instant::now() < end, "no llegó: {what}");
            sleep(20);
        }
    }

    fn wait<T>(&self, secs: u64, mut f: impl FnMut(Event) -> Option<T>) -> Option<T> {
        let end = Instant::now() + Duration::from_secs(secs);
        loop {
            if let Some(t) = f(self.events.recv_deadline(end).ok()?) {
                return Some(t);
            }
        }
    }

    fn push(&self, m: WsMessage) {
        let tx = self.net.push.lock().clone().unwrap();
        lk_net::rt().block_on(tx.send(Ok(m))).unwrap();
    }

    fn cut(&self) {
        self.net.push.lock().take();
    }

    fn sent(&self) -> Vec<u64> {
        self.net.frames().iter().map(|f| Fields::parse(f).sub(8).varint(1)).collect()
    }

    fn open_first_page(&self) {
        self.rules(vec![historial(0, &[texto(A, 90, 1001, "último mío"), texto(A, 80, ANA, "hola")], 80, true)]);
        self.dm.fetch_messages(A, "", 1);
        self.wait(5, |e| matches!(e, Event::MessagesReceived { .. }).then_some(())).unwrap();
    }

    fn store(&self) -> MessageStore {
        let mut s = MessageStore::default();
        assert!(s.open(&self.dir.join("mensajes.db")));
        s.set_owner(datos::YO);
        s
    }
}

fn user(uid: &str) -> User {
    User { uid: uid.into(), nickname: "Yo Mismo".into(), username: "yo".into(), ..Default::default() }
}

#[test]
fn enviado_justo_antes_del_corte() {
    let app = App::ready();
    app.open_first_page();
    app.dm.send_text(A, "¿llegó?", None, &SendOptions { client_id: "cliente-900091".into(), ..Default::default() });
    app.rules(vec![historial(0, &[texto(A, 91, 1001, "¿llegó?"), texto(A, 90, 1001, "último mío")], 80, true)]);
    app.cut();
    let ok = app.wait(15, |e| if let Event::SendResult { ok, .. } = e { Some(ok) } else { None });
    assert_eq!(ok, Some(true));
}

#[test]
fn en_vivo_salen_en_orden() {
    let app = App::ready();
    *app.net.slow.lock() = Some(("/im/user/profile/", Duration::from_millis(600)));
    app.push(frame(&nuevo(&texto(G, 51, BETO, "primero"), 10)));
    app.push(frame(&nuevo(&texto(G, 52, ANA, "segundo"), 11)));
    let mut got = Vec::new();
    app.wait(3, |e| {
        if let Event::MessageReceived { message } = e {
            got.push((message.text, message.sender_name));
        }
        (got.len() == 2).then_some(())
    });
    let want = [("primero", "beto"), ("segundo", "Anita")].map(|(a, b)| (a.to_owned(), b.to_owned()));
    assert_eq!(got, want);
}

#[test]
fn una_respuesta_vacia_no_corta_el_historial() {
    let app = App::ready();
    app.open_first_page();
    app.rules(vec![rule("/v1/message/get_by_conversation", String::new())]);
    app.dm.fetch_messages(A, "80", 2);
    let failed = app.wait(5, |e| match e {
        Event::MessagesError { .. } => Some(true),
        Event::MessagesReceived { .. } => Some(false),
        _ => None,
    });
    let chat = app.store().chat(A);
    assert_eq!((failed, chat.floor, chat.more), (Some(true), 80, true));
}

#[test]
fn perfiles_vacios_se_vuelven_a_pedir() {
    let app = App::new(|_| {});
    app.rules(answers("inicio"));
    app.rules(vec![rule("/im/user/profile/", String::new())]);
    app.say(AccountEvent::Me(user(datos::YO)));
    app.until("la bandeja", || app.dm.conversations().len() == 3);
    sleep(500);
    app.net.rules.lock().remove(0);
    app.until("los nombres", || app.dm.conversation(A).is_some_and(|c| c.username == "ana"));
}

#[test]
fn lo_de_una_cuenta_no_sale_por_otra() {
    al_pasar_a_otra(true);
}

#[test]
fn cambiar_de_cuenta_con_un_envio_a_medias() {
    al_pasar_a_otra(false);
}

fn al_pasar_a_otra(removed: bool) {
    let app = App::ready();
    app.open_first_page();
    app.rules(answers("foto"));
    *app.net.slow.lock() = Some(("subida2.example.com", Duration::from_millis(1500)));
    let photo = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/datos/animado.gif");
    app.dm.send_photo(G, &photo, &SendOptions::default());
    app.until("la subida", || app.net.asked.lock().iter().any(|r| r.url.contains("subida2")));
    if removed {
        app.say(AccountEvent::Removed(datos::YO.into(), false));
    }
    app.say(AccountEvent::LoggedOut);
    app.say(AccountEvent::Me(user("2003")));
    app.until("la otra cuenta", || app.dm.connected() && app.dm.conversation(G).is_some());
    sleep(2500);
    assert_eq!(app.dm.own_uid(), "2003");
    assert!(!app.sent().contains(&100), "salió por la otra cuenta");
    assert_eq!(app.dm.nothing_of(datos::YO), removed);
    app.say(AccountEvent::Forgotten(datos::YO.into()));
    assert!(app.dm.nothing_of(datos::YO) && app.dm.connected());
}

#[test]
fn lo_que_baja_al_salir_no_se_guarda() {
    let app = App::ready();
    app.rules(vec![rule("https://v.tiktok.com/", comun::b64("un video"))]);
    *app.net.slow.lock() = Some(("https://v.tiktok.com/", Duration::from_millis(800)));
    let stickers = app.dir.join("cache/stickers.json");
    std::fs::create_dir_all(app.dir.join("cache")).unwrap();
    std::fs::write(&stickers, r#"{"favorites":{"1001":[]}}"#).unwrap();
    app.dm.fetch_clip(A, "900001", "https://v.tiktok.com/clip", 1);
    let dm = app.dm.clone();
    let photo = lk_net::rt().spawn(async move { dm.photo("https://v.tiktok.com/foto", "").await.is_ok() });
    sleep(200);
    app.say(AccountEvent::Removed(datos::YO.into(), false));
    app.say(AccountEvent::LoggedOut);
    app.wait(5, |e| matches!(e, Event::ClipReady { .. }).then_some(())).unwrap();
    lk_net::rt().block_on(photo).unwrap();
    assert!(app.dm.nothing_stored(), "quedó algo en el disco");
    assert!(!stickers.exists());
}

#[test]
fn si_cierra_al_momento_no_se_insiste_sin_parar() {
    let app = App::new(|_| {});
    app.rules(answers("inicio"));
    app.net.flaky.store(true, SeqCst);
    app.say(AccountEvent::Me(user(datos::YO)));
    sleep(14_000);
    let n = app.net.sockets.lock().len();
    assert!((2..=3).contains(&n), "{n} conexiones en 14 s");
}

#[test]
fn un_texto_cualquiera_se_entrega() {
    let app = App::ready();
    app.push(frame(&nuevo(&texto(A, 91, ANA, "¿qué es sending_ban?"), 6)));
    let got = app.wait(3, |e| if let Event::MessageReceived { message } = e { Some(message.text) } else { None });
    assert_eq!(got.as_deref(), Some("¿qué es sending_ban?"));
}

#[test]
fn un_sticker_que_responde() {
    let app = App::ready();
    let s = lk_dm::Sticker { id: "11".into(), uri: "tos/11".into(), ..Default::default() };
    let to = lk_dm::Message {
        id: "900090".into(),
        index: 90,
        sender: "2001".into(),
        kind: lk_dm::Kind::Video,
        video_id: "777".into(),
        ..Default::default()
    };
    app.sent();
    let quotes = |to: Option<&lk_dm::Message>| {
        app.dm.send_sticker_data(A, &s, to);
        let has = |f: &[u8], s: &str| f.windows(s.len()).any(|w| w == s.as_bytes());
        sleep(300);
        let frames = app.net.frames();
        let f = frames.iter().find(|f| has(f, "tos/11")).expect("no salió");
        has(f, "refmsg_uid") && has(f, "777")
    };
    assert!(quotes(Some(&to)) && !quotes(None));
}

#[test]
fn la_foto_que_tarda_acaba_llegando() {
    let app = App::ready();
    let photo = |url: &str| {
        let file = Pb::new().bytes(20, Pb::new().str(1, "preview").str(2, url));
        let bare = datos::msg(A, 91, 1802, ANA, Value::Null).card(Pb::new().bytes(4, Pb::new().bytes(1, Pb::new().str(1, "tos/x"))));
        if url.is_empty() { bare.pb() } else { bare.with(Pb::new().bytes(24, file)).pb() }
    };
    app.rules(vec![historial(0, &[photo("")], 80, true)]);
    app.push(frame(&nuevo(&photo(""), 6)));
    let updated = |e| if let Event::MessageUpdated { message, .. } = e { Some(message.media.thumb_url) } else { None };
    assert_eq!(app.wait(2, updated), None);
    app.rules(vec![historial(0, &[photo("https://f.tiktokcdn.com/4")], 80, true)]);
    assert_eq!(app.wait(6, updated).as_deref(), Some("https://f.tiktokcdn.com/4"));
}

#[test]
fn el_chat_abierto_queda_leido_al_volver() {
    let app = App::ready();
    app.dm.set_active_conversation(A);
    app.until("leído", || app.dm.conversation(A).unwrap().unread == 0);
    let mut inbox = rule(INBOX, im(203, Pb::new().bytes(2, privado(A, 11, 9, 5, Pb::new())).bytes(1, texto(A, 94, ANA, "¿hola?"))));
    inbox["inbox"] = json!(0);
    app.rules(vec![inbox]);
    app.cut();
    app.until("la desconexión", || !app.dm.connected());
    app.until("la conexión", || app.dm.connected());
    app.sent();
    sleep(3500);
    assert_eq!(app.dm.conversation(A).unwrap().unread, 0);
    assert!(app.sent().contains(&2002), "no se avisó que se leyó");
}

#[test]
fn avisos_de_un_chat_que_no_estaba() {
    let app = App::ready();
    let (quiet, loud) = ("0:1:1001:2009", "0:1:1001:2002");
    let convs = [privado(quiet, 21, 1, 0, Pb::new().varint(6, 1)), privado(loud, 22, 1, 0, Pb::new())];
    let mut inbox = rule(INBOX, im(203, convs.iter().fold(Pb::new(), |b, c| b.bytes(2, c))));
    inbox["inbox"] = json!(0);
    app.dm.stop();
    app.rules(vec![rule(INBOX, im(203, Pb::new().varint(4, 0)))]);
    app.dm.start();
    app.until("la conexión", || app.dm.connected() && !app.dm.loading());
    app.rules(vec![inbox]);
    app.push(frame(&nuevo(&texto(quiet, 1, 2009, "shh"), 1)));
    app.push(frame(&nuevo(&texto(loud, 2, 2002, "hey"), 1)));
    let mut got = Vec::new();
    app.wait(6, |e| {
        if let Event::IncomingMessage { conversation, .. } = e {
            got.push(conversation.id);
        }
        None::<()>
    });
    assert_eq!(got, [loud]);
}

#[test]
fn la_puesta_al_dia_insiste() {
    let app = App::ready();
    app.open_first_page();
    app.rules(vec![rule("/v1/message/get_by_conversation", String::new())]);
    app.cut();
    app.until("la desconexión", || !app.dm.connected());
    app.until("la conexión", || app.dm.connected());
    sleep(500);
    app.rules(vec![historial(0, &[texto(A, 95, ANA, "nuevo"), texto(A, 90, 1001, "último mío")], 80, true)]);
    let got = app.wait(10, |e| if let Event::MessagesSynced { messages, .. } = e { Some(messages.len()) } else { None });
    assert_eq!(got, Some(1));
}

#[test]
fn con_la_base_danada_se_empieza_otra() {
    let app = App::new(|dir| {
        let path = dir.join("mensajes.db");
        let mut s = MessageStore::default();
        assert!(s.open(&path));
        s.set_owner(datos::YO);
        let rows: Vec<_> = (1..=400).map(|i| lk_dm::store::Row::new(&i.to_string(), i, &[b'x'; 900])).collect();
        s.put(A, &rows);
        s.set_chat(A, &lk_dm::store::Chat { known: true, top: 400, floor: 1, more: false });
        drop(s);
        let mut raw = std::fs::read(&path).unwrap();
        let first = raw.windows(8).position(|w| w == b"xxxxxxxx").unwrap() / 4096 * 4096;
        raw[first..].chunks_mut(4096).filter(|p| p.windows(8).any(|w| w == b"xxxxxxxx")).for_each(|p| p.fill(0xa5));
        std::fs::write(&path, raw).unwrap();
    });
    app.rules(answers("inicio"));
    app.say(AccountEvent::Me(user(datos::YO)));
    app.until("la bandeja", || app.dm.connected() && app.dm.conversations().len() == 3);
    app.rules(vec![historial(0, &[texto(A, 90, 1001, "último mío")], 80, true)]);
    app.dm.fetch_messages(A, "", 1);
    let got = app.wait(5, |e| if let Event::MessagesReceived { messages, .. } = e { Some(messages.len()) } else { None });
    assert_eq!(got, Some(1));
    assert!(app.store().has(A, "900090"));
}

#[test]
fn la_lista_de_stickers_danada_se_aparta() {
    let app = App::new(|dir| {
        std::fs::create_dir_all(dir.join("datos/stickers")).unwrap();
        std::fs::write(dir.join("datos/stickers/favorites.json"), r#"{"1001":{"list":[{"id":"7""#).unwrap();
    });
    app.say(AccountEvent::Me(user(datos::YO)));
    app.dm.send_sticker_data(A, &lk_dm::Sticker { id: "11".into(), uri: "tos/11".into(), ..Default::default() }, None);
    let read = |f: &str| std::fs::read_to_string(app.dir.join("datos/stickers").join(f)).unwrap();
    assert!(read("favorites.json.mal").contains(r#""id":"7""#) && read("favorites.json").contains(r#""11""#));
}

#[test]
fn nada_danado_la_tumba() {
    let mut seed = 0x9e37_79b9_7f4a_7c15u64;
    let mut rnd = |n: usize| {
        seed ^= seed << 13;
        seed ^= seed >> 7;
        seed ^= seed << 17;
        (seed % n as u64) as usize
    };
    let app = App::ready();
    for (_, own, whole) in datos::sueltos().into_iter().filter(|x| x.2.len() > 4) {
        for i in 0..200 {
            let mut b = whole.clone();
            for _ in 0..=rnd(3) {
                let at = rnd(b.len());
                match rnd(4) {
                    0 => b.truncate(at.max(1)),
                    1 if b.len() > 1 => _ = b.remove(at),
                    2 => b[at] = 0xff,
                    _ => b[at] ^= 1 << rnd(8),
                }
            }
            let m = lk_dm::parse_message(&b, &own);
            m.preview_text();
            lk_dm::sticker_from_card(&m.sticker_card);
            assert!(m.mentions.iter().all(|x| m.text.get(x.start..x.end).is_some()));
            if i % 10 == 0 {
                app.push(frame(&nuevo(&Pb(b), rnd(5) as u64)));
            }
        }
    }
    app.push(frame(&nuevo(&texto(A, 1_000_000, ANA, "sigo aquí"), 6)));
    let alive = app.wait(20, |e| matches!(e, Event::MessageReceived { message } if message.text == "sigo aquí").then_some(()));
    assert!(alive.is_some() && app.dm.connected());
}
