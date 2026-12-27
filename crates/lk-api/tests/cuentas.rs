use lk_api::{Api, Config, Event, Prefs};
use lk_net::{Request, Response};
use parking_lot::Mutex;
use serde_json::{Value, json};
use std::collections::HashMap;
use std::sync::Arc;
use std::time::{Duration, Instant};

#[derive(Default)]
struct Reply {
    wait: u64,
    body: String,
    cookies: Vec<String>,
    headers: Vec<(String, String)>,
    down: bool,
}

fn say(v: Value) -> Reply {
    Reply { body: v.to_string(), ..Default::default() }
}

struct World {
    api: Api,
    events: crossbeam_channel::Receiver<Event>,
    dir: std::path::PathBuf,
}

impl Drop for World {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.dir);
    }
}

fn world(name: &str, answer: impl Fn(&str, &Request, usize) -> Reply + Send + Sync + 'static) -> World {
    let dir = std::env::temp_dir().join(format!("lk-api-cuentas-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let seen = Mutex::new(HashMap::<String, usize>::new());
    let transport = Arc::new(move |r: Request| {
        let path = url::path(&r.url);
        let n = {
            let mut seen = seen.lock();
            let n = seen.entry(path.clone()).or_default();
            *n += 1;
            *n - 1
        };
        let a = answer(&path, &r, n);
        Box::pin(async move {
            tokio::time::sleep(Duration::from_millis(a.wait)).await;
            if a.down {
                return Err("sin red".to_string());
            }
            Ok(Response { status: 200, body: a.body.into(), set_cookies: a.cookies, headers: a.headers })
        }) as lk_net::BoxFuture<'static, _>
    });
    let (tx, events) = crossbeam_channel::unbounded();
    let api = Api::with(tx, Arc::new(|| ()), Config { session_dir: dir.clone(), prefs: Prefs::memory(), transport });
    World { api, events, dir }
}

mod url {
    pub fn path(url: &str) -> String {
        let rest = url.split_once("://").map_or(url, |(_, r)| r);
        rest.split('?').next().unwrap_or("").split_once('/').map_or(String::new(), |(_, p)| format!("/{}", p.trim_end_matches('/')))
    }
}

impl World {
    fn wait<T>(&self, what: &str, pick: impl Fn(Event) -> Option<T>) -> T {
        let end = Instant::now() + Duration::from_secs(20);
        loop {
            let left = end.saturating_duration_since(Instant::now());
            let e = self.events.recv_timeout(left).unwrap_or_else(|_| panic!("no llegó: {what}"));
            if let Some(v) = pick(e) {
                return v;
            }
        }
    }

    fn during(&self, ms: u64) -> Vec<Event> {
        std::thread::sleep(Duration::from_millis(ms));
        self.events.try_iter().collect()
    }

    fn open(&self, session: &str) {
        let file = self.dir.join("prueba.json");
        std::fs::write(&file, json!({ "cookies": { "sessionid": session } }).to_string()).unwrap();
        assert!(self.api.load_session(&file));
    }

    fn saved(&self) -> bool {
        self.dir.join("cuenta.sesion").exists()
    }

    fn sessionid(&self) -> Option<String> {
        self.api.cookies().into_iter().find(|c| c.0 == "sessionid").map(|c| c.1)
    }
}

fn ana() -> Value {
    json!({ "message": "success", "data": { "user_id_str": "7", "username": "ana" } })
}

fn code(path: &str) -> Reply {
    let data = json!({ "token": "t", "qrcode": "eA==", "qrcode_index_url": "https://www.tiktok.com/qr?token=1" });
    say(if path.ends_with("/get_qrcode") { json!({ "message": "success", "data": data }) } else { json!({}) })
}

#[test]
fn cerrar_dos_veces() {
    let w = world("doble", |path, _, n| match path {
        "/logout" => Reply { wait: [100, 1500][n.min(1)], ..Default::default() },
        "/passport/web/account/info" => say(ana()),
        _ => say(json!({})),
    });
    w.open("vieja");
    w.api.logout();
    w.api.logout();
    w.wait("el cierre", |e| matches!(e, Event::LoggedOut).then_some(()));
    w.api.import_browser_session("sessionid=nueva").unwrap();
    w.wait("la entrada", |e| matches!(e, Event::LoginSuccess { .. }).then_some(()));
    assert!(!w.during(2000).iter().any(|e| matches!(e, Event::LoggedOut | Event::AccountRemoved(..))));
    assert!(w.api.has_session() && w.saved());
    assert_eq!(w.sessionid().as_deref(), Some("nueva"));
}

#[test]
fn salir_mientras_se_entra() {
    let w = world("salir", |path, _, _| match path {
        "/passport/web/account/info" => Reply { wait: 1000, ..say(ana()) },
        "/passport/web/check_qrconnect" => Reply {
            cookies: vec!["sessionid=nueva; Domain=.tiktok.com".into()],
            ..say(json!({ "message": "success", "data": { "status": "confirmed" } }))
        },
        _ => code(path),
    });
    w.api.start_qr_login();
    w.wait("la sesión", |e| matches!(e, Event::HasSessionChanged).then_some(()));
    w.api.logout();
    w.wait("el cierre", |e| matches!(e, Event::LoggedOut).then_some(()));
    assert!(!w.during(1800).iter().any(|e| matches!(e, Event::LoginSuccess { .. })));
    assert!(!w.api.has_session() && !w.saved());
}

#[test]
fn caduco_la_otra() {
    let w = world("caduca", |path, _, n| match path {
        "/passport/token/beat/web" if n == 0 => {
            Reply { wait: 700, ..say(json!({ "message": "error", "data": { "name": "session_expired", "error_code": 401 } })) }
        }
        _ => say(json!({})),
    });
    w.open("vieja");
    w.api.check_session_alive();
    std::thread::sleep(Duration::from_millis(100));
    w.open("nueva");
    assert!(!w.during(1300).iter().any(|e| matches!(e, Event::SessionExpired { .. })));
    assert!(w.api.has_session());
}

#[test]
fn cookies_vencidas() {
    let w = world("vencidas", |path, _, _| match path {
        "/passport/web/account/info" => say(json!({ "message": "error", "data": { "name": "session_expired" } })),
        _ => say(json!({})),
    });
    w.api.import_browser_session("sessionid=vieja").unwrap();
    let e = w.wait("el aviso", |e| match e {
        Event::LoginError(m) => Some(m),
        Event::LoginSuccess { .. } => panic!("entró con una sesión vencida"),
        _ => None,
    });
    assert_eq!(e, "Tu sesión caducó. Vuelve a iniciar sesión.");
    assert!(!w.api.has_session() && !w.saved());
    lk_lang::only_here(Some("en"));
    assert!(w.api.import_browser_session("nada").unwrap_err().starts_with("Couldn't find the sessionid cookie"));
}

#[test]
fn segundo_factor() {
    let w = world("2fa", |path, r, _| {
        let sent = String::from_utf8_lossy(&r.body).into_owned();
        match path {
            "/passport/web/check_qrconnect" => {
                let conf = json!({ "passport_ticket": "p", "extra": [{ "type": 2, "pseudo_id": "x", "info": "a***" }] });
                let headers = vec![("x-tt-verify-idv-decision-conf".into(), conf.to_string())];
                Reply { headers, ..say(json!({ "message": "error", "data": { "error_code": 2135 } })) }
            }
            "/passport/aaas/authenticate" if sent.contains("&code=34") => Reply { down: true, ..Default::default() },
            "/passport/aaas/authenticate" if sent.contains("&code=37") => say(json!({ "message": "error", "data": {} })),
            "/passport/aaas/authenticate" if sent.contains("&code=36") => Reply { wait: 600, ..say(json!({ "message": "success" })) },
            "/passport/aaas/authenticate" => say(json!({ "message": "success", "data": {} })),
            _ => code(path),
        }
    });
    let result = |e| if let Event::QrLoginTwoFactorResult { ok, message } = e { Some((ok, message)) } else { None };
    w.api.start_qr_login();
    w.wait("los métodos", |e| matches!(e, Event::QrLoginTwoFactorMethods(_)).then_some(()));
    w.api.choose_two_factor_method("x");
    w.wait("el código", |e| matches!(e, Event::QrLoginTwoFactorCodeSent { .. }).then_some(()));
    w.api.submit_two_factor_code("1");
    assert_eq!(w.wait("sin red", result), (false, "TikTok no respondió".into()));
    w.api.submit_two_factor_code("2");
    assert_eq!(w.wait("mal", result), (false, "Código incorrecto".into()));
    w.api.submit_two_factor_code("3");
    std::thread::sleep(Duration::from_millis(100));
    w.api.start_qr_login();
    assert!(!w.during(1200).iter().any(|e| matches!(e, Event::QrLoginTwoFactorResult { .. })));
    w.api.cancel_qr_login();
}

#[test]
fn un_error_no_es_una_lista_vacia() {
    let w = world("errores", |path, _, _| match path {
        "/api/post/item_list" => Reply { body: "<html>".into(), ..Default::default() },
        _ => say(json!({ "status_code": 5, "status_msg": "no" })),
    });
    w.open("una");
    w.api.fetch_blocked(0);
    assert_eq!(w.wait("bloqueados", |e| if let Event::BlockedReceived { error, .. } = e { Some(error) } else { None }), "no");
    w.api.fetch_muted_words();
    assert_eq!(w.wait("palabras", |e| if let Event::MutedWordsReceived { error, .. } = e { Some(error) } else { None }), "no");
    w.api.fetch_account_settings();
    let settings = |e| match e {
        Event::AccountSettingsError(m) => Some(m),
        Event::AccountSettingsReceived(_) => panic!("ajustes inventados"),
        _ => None,
    };
    assert_eq!(w.wait("ajustes", settings), "no");
    w.api.fetch_music_videos("1", "");
    assert_eq!(w.wait("sonido", |e| if let Event::MusicError { message, .. } = e { Some(message) } else { None }), "no");
    w.api.fetch_user_videos("s", "", "posts");
    let videos = |e| if let Event::UserVideosError { message, .. } = e { Some(message) } else { None };
    assert_eq!(w.wait("videos", videos), "Respuesta inválida de TikTok");
}

#[test]
fn un_video_con_el_token_viejo() {
    let w = world("token", |path, r, n| match (path, n) {
        ("/api/item/detail", 0) => Reply { cookies: vec!["msToken=nuevo; Path=/".into()], ..Default::default() },
        ("/api/item/detail", _) if r.url.contains("msToken=nuevo") => say(
            json!({ "statusCode": 0, "itemInfo": { "itemStruct": { "id": "5", "author": { "uniqueId": "ana" }, "video": { "playAddr": "https://a.b/v.mp4" } } } }),
        ),
        _ => say(json!({})),
    });
    w.open("s1");
    w.api.fetch_item_detail("5");
    let id = w.wait("el video", |e| match e {
        Event::ItemDetailReceived { item_id, .. } => Some(item_id),
        Event::ItemDetailError { message, .. } => panic!("{message}"),
        _ => None,
    });
    assert_eq!(id, "5");
}

#[test]
fn videos_del_perfil_por_la_otra_ruta() {
    let asked = Arc::new(Mutex::new(Vec::<String>::new()));
    let log = asked.clone();
    let w = world("perfil", move |path, r, _| {
        let arg = |k: &str| r.url.split(['?', '&']).find_map(|p| p.strip_prefix(k)).unwrap_or("").to_owned();
        match path {
            "/api/post/item_list" => {
                assert_eq!((arg("count="), arg("needPinnedItemIds="), arg("secUid=")), ("16".into(), "true".into(), "SEC".into()));
                log.lock().push("normal".into());
                Reply::default()
            }
            "/api/creator/item_list" => {
                log.lock().push(format!("otra {} {}", arg("count="), arg("cursor=").len()));
                let item = |id: &str, t: i64| json!({ "id": id, "createTime": t, "author": { "id": "7", "uniqueId": "ana", "secUid": "SEC" }, "video": { "playAddr": "https://v.tiktok.com/a", "duration": 5 } });
                say(json!({ "statusCode": 0, "hasMorePrevious": true, "itemList": [item("2", 1_700_000_200), item("1", 1_700_000_100)] }))
            }
            _ => say(json!({ "message": "success", "data": {} })),
        }
    });
    let file = w.dir.join("prueba.json");
    std::fs::write(&file, r#"{"sessionid":"galleta","msToken":"t"}"#).unwrap();
    assert!(w.api.load_session(&file));
    let page = |cursor: &str| {
        w.api.fetch_user_videos("SEC", cursor, "posts");
        w.wait("los videos", |e| match e {
            Event::UserVideosReceived { items, next_cursor, has_more, .. } => Some((items.len(), next_cursor, has_more)),
            Event::UserVideosError { message, .. } => panic!("{message}"),
            _ => None,
        })
    };
    assert_eq!(page(""), (2, "1700000100000".into(), true));
    let tried = asked.lock().iter().filter(|a| *a == "normal").count();
    assert_eq!(page("1700000100000"), (2, "1700000100000".into(), true));
    let asked = asked.lock();
    assert_eq!(asked.iter().filter(|a| *a == "normal").count(), tried);
    assert_eq!(asked.iter().filter(|a| *a == "otra 15 13").count(), 2);
}

#[test]
fn dos_cuentas() {
    let answer = |path: &str, r: &Request, _: usize| {
        let second = r.cookie.contains("sessionid=segunda");
        match path {
            "/passport/web/account/info" => {
                let (uid, name) = if second { ("2002", "beto") } else { ("1001", "ana") };
                say(
                    json!({ "message": "success", "data": { "user_id_str": uid, "username": name, "screen_name": name, "sec_user_id": "s" } }),
                )
            }
            "/api/comment/list" => Reply { wait: 900, ..say(json!({ "status_code": 0, "comments": [], "cursor": 0, "has_more": 0 })) },
            _ => say(json!({})),
        }
    };
    let w = world("dos", answer);
    let entered = |e| if let Event::LoginSuccess { user } = e { Some(user.uid) } else { None };
    let left = |e: Event| matches!(e, Event::LoggedOut).then_some(());
    let who = |api: &Api| api.accounts().into_iter().map(|a| (a.user.username, a.current)).collect::<Vec<_>>();
    let history = |api: &Api| api.prefs().search_history();

    w.api.import_browser_session("sessionid=primera").unwrap();
    assert_eq!(w.wait("la primera", entered), "1001");
    w.api.prefs().add_search("de ana");
    w.api.add_account();
    w.wait("apartarla", left);
    assert!(!w.api.has_session() && !w.saved());
    assert_eq!(who(&w.api), [("ana".to_owned(), false)]);

    w.api.import_browser_session("sessionid=segunda").unwrap();
    assert_eq!(w.wait("la segunda", entered), "2002");
    assert_eq!(who(&w.api), [("ana".to_owned(), false), ("beto".to_owned(), true)]);
    assert!(history(&w.api).is_empty());
    w.api.prefs().add_search("de beto");

    w.api.fetch_comments("5", 0, "");
    std::thread::sleep(Duration::from_millis(150));
    w.api.switch_account("1001");
    w.wait("salir", left);
    assert_eq!(w.wait("volver", entered), "1001");
    assert_eq!((w.sessionid().as_deref(), history(&w.api)), (Some("primera"), vec!["de ana".to_owned()]));
    assert!(!w.during(1500).iter().any(|e| matches!(e, Event::CommentsReceived { .. } | Event::CommentsError { .. })));
    let parked = std::fs::read(w.dir.join("cuentas/2002.sesion")).unwrap();
    assert!(cfg!(unix) || !parked.windows(7).any(|b| b == b"segunda"));

    let (tx, _events) = crossbeam_channel::unbounded();
    let transport = Arc::new(|_| Box::pin(async { Err("sin red".to_owned()) }) as lk_net::BoxFuture<'static, _>);
    let again = Api::with(tx, Arc::new(|| ()), Config { session_dir: w.dir.clone(), prefs: w.api.prefs().clone(), transport });
    assert!(again.load_saved_session());
    assert_eq!(who(&again), [("ana".to_owned(), false), ("beto".to_owned(), false)].map(|(n, _)| (n.clone(), n == "ana")));

    w.api.switch_account("../../otra");
    w.api.switch_account("999");
    w.wait("el aviso", |e| matches!(e, Event::AccountError(_)).then_some(()));
    assert!(w.api.has_session());

    w.api.logout();
    assert_eq!(
        w.wait("el cierre", |e| if let Event::AccountRemoved(uid, others) = e { Some((uid, others)) } else { None }),
        ("1001".into(), true)
    );
    assert_eq!(who(&w.api), [("beto".to_owned(), false)]);
    w.api.switch_account("2002");
    assert_eq!(w.wait("la que queda", entered), "2002");
    assert_eq!((w.sessionid().as_deref(), history(&w.api)), (Some("segunda"), vec!["de beto".to_owned()]));
    assert!(!w.dir.join("cuentas/2002.sesion").exists());
}
