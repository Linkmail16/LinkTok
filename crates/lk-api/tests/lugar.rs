use lk_api::{Api, Config, Event, Prefs};
use lk_net::{Account, Request, Response, Servers, rt};
use parking_lot::Mutex;
use serde_json::{Value, json};
use std::sync::Arc;
use std::time::{Duration, Instant};

type Asked = Arc<Mutex<Vec<Request>>>;

fn page(region: &str, s: &Servers, more: &str) -> String {
    let domains = json!({ "imApi": s.im_api, "imFrontier": s.im_ws, "tea": s.tea, "webcastApi": s.webcast });
    let scope = json!({ "webapp.app-context": { "region": region }, "webapp.biz-context": { "domains": domains } });
    let data = json!({ "__DEFAULT_SCOPE__": scope }).to_string().replace('/', "\\u002F");
    format!(r#"<html>{more}<script id="__UNIVERSAL_DATA_FOR_REHYDRATION__" type="application/json">{data}</script></html>"#)
}

struct World {
    api: Api,
    events: crossbeam_channel::Receiver<Event>,
    asked: Asked,
    dir: std::path::PathBuf,
}

impl Drop for World {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.dir);
    }
}

fn world(name: &str, prefs: Prefs, answer: impl Fn(&Request) -> String + Send + Sync + 'static) -> World {
    lk_lang::place::pretend("US", "America/New_York", -4 * 3600);
    let dir = std::env::temp_dir().join(format!("lk-api-lugar-{name}-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let asked = Asked::default();
    let seen = asked.clone();
    let transport = Arc::new(move |r: Request| {
        let body = answer(&r);
        let confirmed = body.contains(r#""confirmed""#);
        let set_cookies = if confirmed { vec!["sessionid=nueva; Domain=.tiktok.com".into()] } else { Vec::new() };
        seen.lock().push(r);
        Box::pin(async move { Ok(Response { status: 200, body: body.into(), set_cookies, ..Default::default() }) })
            as lk_net::BoxFuture<'static, _>
    });
    let (tx, events) = crossbeam_channel::unbounded();
    let api = Api::with(tx, Arc::new(|| ()), Config { session_dir: dir.clone(), prefs, transport });
    World { api, events, asked, dir }
}

impl World {
    fn open(&self, country: &str) {
        let file = self.dir.join("prueba.json");
        let cookies = json!({ "cookies": { "sessionid": "galleta", "multi_sids": "42%3Ax", "store-country-code": country } });
        std::fs::write(&file, cookies.to_string()).unwrap();
        assert!(self.api.load_session(&file));
    }

    fn until(&self, what: &str, ok: impl Fn(&Request) -> bool) -> Request {
        let end = Instant::now() + Duration::from_secs(15);
        loop {
            if let Some(r) = self.asked.lock().iter().find(|r| ok(r)) {
                return r.clone();
            }
            assert!(Instant::now() < end, "no se pidió {what}");
            std::thread::sleep(Duration::from_millis(10));
        }
    }

    fn count(&self, part: &str) -> usize {
        self.asked.lock().iter().filter(|r| r.url.contains(part)).count()
    }
}

fn is_page(r: &Request) -> bool {
    r.url == "https://www.tiktok.com/foryou"
}

#[test]
fn una_cuenta_de_estados_unidos() {
    let us = Servers { tea: "https://mcs-ttp2.tiktokv.us".into(), region: "US".into(), ..Servers::guess("US", "") };
    let prefs = Prefs::memory();
    let html = page("US", &us, "");
    let w = world("us", prefs.clone(), move |r| if is_page(r) { html.clone() } else { "{}".into() });
    w.open("us");
    assert_eq!(w.api.servers().im_api, us.im_api);
    rt().block_on(w.api.servers_ready());
    assert_eq!(w.api.servers(), us);
    assert!(w.asked.lock().iter().find(|r| is_page(r)).unwrap().cookie.contains("sessionid=galleta"));

    w.api.fetch_feed(0);
    let feed = w.until("el feed", |r| r.url.contains("/api/recommend/item_list/")).url;
    for part in ["&priority_region=US&", "&region=US&", "&store_region=US&", "&tz_name=America%2FNew_York&", "browser_language=es-US&"] {
        assert!(feed.contains(part), "{part}");
    }

    let item = lk_model::Item { id: "7".into(), ..Default::default() };
    w.api.video_started(&item, 0);
    w.api.video_left("7", 0);
    let tea = w.until("las estadísticas", |r| r.url.ends_with("/v1/list"));
    assert_eq!((tea.url.as_str(), tea.cookie.as_str()), ("https://mcs-ttp2.tiktokv.us/v1/list", ""));
    let batch: Value = serde_json::from_slice(&tea.body).unwrap();
    let header = &batch[0]["header"];
    assert_eq!((&header["region"], &header["timezone"], &header["tz_offset"]), (&json!("US"), &json!(-4), &json!(14400)));

    let again = world("us2", prefs, |_| "{}".into());
    again.open("us");
    rt().block_on(again.api.servers_ready());
    assert_eq!((again.api.servers(), again.count("/foryou")), (us, 0));
}

#[test]
fn una_cuenta_de_fuera() {
    let eu = Servers { region: "FR".into(), ..Servers::guess("FR", "no1a") };
    let html = page("FR", &eu, "");
    let w = world("fr", Prefs::memory(), move |r| if is_page(r) { html.clone() } else { "{}".into() });
    w.open("fr");
    assert_eq!(w.api.servers().im_api, "https://im-api-sg.tiktok.com");
    rt().block_on(w.api.servers_ready());
    assert_eq!((w.api.servers(), w.api.region().as_str()), (eu, "FR"));
}

#[test]
fn una_pagina_que_no_sirve() {
    let evil = Servers { im_api: "https://evil-tiktokw.us".into(), ..Servers::guess("CO", "") };
    for (i, html) in [page("CO", &evil, ""), "<html>".into(), String::new()].into_iter().enumerate() {
        let prefs = Prefs::memory();
        let w = world(&format!("mal{i}"), prefs.clone(), move |r| if is_page(r) { html.clone() } else { "{}".into() });
        w.open("co");
        rt().block_on(w.api.servers_ready());
        assert_eq!(w.api.servers(), Servers::guess("CO", ""));
        rt().block_on(w.api.servers_ready());
        assert_eq!((w.count("/foryou"), prefs.text("account/servers", "")), (1, String::new()));
    }
}

#[test]
fn codigo_qr_desde_estados_unidos() {
    let config = r#"<script>{"ttpConfig":{"open":true,"syncSeverList":[{"domain":"https:\u002F\u002Fweb-sg.tiktok.com"},
        {"domain":"https:\u002F\u002Flogin-us.www.tiktok.com"},{"domain":"https:\u002F\u002Flogin-eu.www.tiktok.com"}]}}</script>"#;
    let html = page("CA", &Servers::guess("CA", ""), config);
    let polls = Mutex::new(0);
    let w = world("qr", Prefs::memory(), move |r| {
        let ok = |data: Value| json!({ "message": "success", "data": data }).to_string();
        let path = r.url.split('?').next().unwrap();
        match path.rsplit('/').nth(1).unwrap_or("") {
            _ if path.ends_with("/login/qrcode") => html.clone(),
            "get_qrcode" => ok(json!({ "token": "t", "qrcode": "eA==", "qrcode_index_url": "https://www.tiktok.com/qr?token=1" })),
            "shorten" => json!({ "code": 0, "data": [{ "short_url": "https://www.tiktok.com/t/ZT1/" }] }).to_string(),
            "check_qrconnect" if path.contains("//login-us.") => {
                let mut n = polls.lock();
                *n += 1;
                let status = ["new", "scanned", "confirmed"][*n - 1];
                ok(json!({ "status": status }))
            }
            "check_qrconnect" => ok(json!({ "status": "new" })),
            _ => "{}".into(),
        }
    });
    w.api.start_qr_login();
    let mut statuses = Vec::new();
    loop {
        match w.events.recv_timeout(Duration::from_secs(20)).expect("sin respuesta") {
            Event::QrLoginStatus(s) => statuses.push(s),
            Event::LoginSuccess { .. } => break,
            Event::LoginError(e) => panic!("{e}"),
            _ => {}
        }
    }
    assert_eq!(statuses, ["new", "scanned", "confirmed"]);
    let checks = |server: &str| w.count(&format!("//{server}.tiktok.com/passport/web/check_qrconnect/"));
    assert_eq!(["web-sg", "login-eu.www", "login-us.www"].map(checks), [2, 2, 3]);
    let first = w.until("el código", |r| r.url.contains("/get_qrcode/")).url;
    assert!(first.contains("%22region%22%3A%22CA%22") && first.contains("%22tz_name%22%3A%22America%2FNew_York%22"), "{first}");
    assert!(w.api.has_session() && w.api.cookie("sessionid") == "nueva");
}
