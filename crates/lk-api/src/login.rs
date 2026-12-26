use crate::http::FORM;
use crate::json::{self, Json, enc};
use crate::session::CookieMap;
use crate::{Api, Event, Inner};
use base64::Engine;
use base64::engine::general_purpose::STANDARD as B64;
use lk_lang::tr;
use lk_model::TwoFactorMethod;
use lk_net::sign::{SignOptions, dynosaur, gnarly, sign_query};
use lk_net::{Response, USER_AGENT};
use parking_lot::{Mutex, MutexGuard};
use rand::Rng;
use serde_json::Value;
use std::sync::{Arc, Weak};
use std::time::Duration;

const AID: &str = "1459";
const LOGIN_SERVERS: [&str; 3] = ["https://web-sg.tiktok.com", "https://login-us.www.tiktok.com", "https://login-eu.www.tiktok.com"];
const OTHERS_WAIT: Duration = Duration::from_secs(5);
const MAX_RESTARTS: i32 = 5;
const HOME: &str = "https://www.tiktok.com/";
const QR_PAGE: &str = "https://www.tiktok.com/login/qrcode";
const TICKET_GUARD_KEY: &str = "BMfZl+/keYLdE+lGmdH2V5xBmDxCWi6+lFeuJstXEoPl4z3HmiUGTI6FHz+FeeI6t3ECvg+mzHxgnYTCpeg6uFU=";
const MSSDK_INFO: &str = include_str!("mssdk_info.txt");
const CLIENT_HINTS: [(&str, &str); 3] = [
    ("sec-ch-ua", r#""Not;A=Brand";v="8", "Chromium";v="150", "Google Chrome";v="150""#),
    ("sec-ch-ua-mobile", "?0"),
    ("sec-ch-ua-platform", r#""Windows""#),
];

#[derive(Default)]
struct Status {
    running: bool,
    turn: u64,
    awaiting_2fa: bool,
    device_id: String,
    verify_fp: String,
    region: String,
    servers: Vec<String>,
    server: String,
    secret: String,
    token: String,
    ttwid_ticket: String,
    ms_token: String,
    passport_ticket: String,
    chosen: Option<TwoFactorMethod>,
    methods: Vec<TwoFactorMethod>,
    cookies: CookieMap,
    restarts: i32,
    last_status: String,
}

#[derive(Clone)]
pub(crate) struct Flow {
    api: Weak<Inner>,
    status: Arc<Mutex<Status>>,
}

fn random_text(n: usize) -> String {
    rand::rng().sample_iter(rand::distr::Alphanumeric).take(n).map(char::from).collect()
}

fn new_device_id() -> String {
    format!("7{:018}", rand::rng().random_range(0..1_000_000_000_000_000_000u64))
}

fn new_verify_fp() -> String {
    format!("verify_{}", [8, 8, 4, 4, 4, 12].map(random_text).join("_"))
}

fn mix(text: &str) -> String {
    text.bytes().map(|b| format!("{:x}", b ^ 5)).collect()
}

fn new_secret() -> String {
    random_text(8).to_ascii_uppercase()
}

fn login_servers(page: &[u8]) -> Vec<String> {
    let config = lk_net::servers::json_after(page, r#""ttpConfig":"#).unwrap_or_default();
    let list: Vec<_> = config.list("syncSeverList").iter().map(|s| s.text("domain").trim_end_matches('/').to_owned()).collect();
    let ours = |s: &String| lk_net::servers::is_ours(s, "https");
    if list.is_empty() || !list.iter().all(ours) { LOGIN_SERVERS.map(Into::into).into() } else { list }
}

fn page_region(page: &[u8]) -> String {
    let data = lk_net::servers::json_after(page, r#"id="__UNIVERSAL_DATA_FOR_REHYDRATION__""#).unwrap_or_default();
    data.at("__DEFAULT_SCOPE__").at("webapp.app-context").text("region")
}

fn sign_options() -> SignOptions {
    SignOptions { envcode: 65, canvas: 1_555_365_874, ubcode: 14, total_reqs: 3, enc_reqs: 1, ..Default::default() }
}

fn sign(qs: &str) -> String {
    sign_query(qs, USER_AGENT, sign_options(), b"")
}

fn sign_web(qs: &str, ms_token: &str, body: &str) -> String {
    let o = sign_options();
    let dyno = dynosaur(qs, body.as_bytes(), USER_AGENT, &o);
    let with_dyno = format!("{qs}&X-Dynosaur={}&msToken={}&X-Bogus=1", enc(&dyno), enc(ms_token));
    let gnarly = gnarly(&with_dyno, body.as_bytes(), USER_AGENT, &o);
    format!("{with_dyno}&X-Gnarly={}", enc(&gnarly))
}

fn qr_png(text: &str) -> Option<Vec<u8>> {
    const SCALE: u32 = 8;
    const BORDER: i32 = 2;
    let qr = qrcodegen::QrCode::encode_text(text, qrcodegen::QrCodeEcc::Medium).ok()?;
    let side = (qr.size() + 2 * BORDER) as u32 * SCALE;
    let img = image::GrayImage::from_fn(side, side, |x, y| {
        let module = |p: u32| (p / SCALE) as i32 - BORDER;
        image::Luma([if qr.get_module(module(x), module(y)) { 0 } else { 255 }])
    });
    let mut out = std::io::Cursor::new(Vec::new());
    img.write_to(&mut out, image::ImageFormat::Png).ok()?;
    Some(out.into_inner())
}

fn reason(reply: &Value) -> &str {
    reply.at("data").str_or("description", "")
}

impl Status {
    fn absorb(&mut self, r: &Response) {
        for line in &r.set_cookies {
            let Some((k, v)) = line.split(';').next().and_then(|p| p.split_once('=')) else { continue };
            let (k, v) = (k.trim(), v.trim());
            if k.is_empty() || v.is_empty() {
                continue;
            }
            if k == "msToken" {
                self.ms_token = v.into();
            }
            self.cookies.insert(k.into(), v.into());
        }
    }

    fn cookie_header(&self) -> String {
        let mut parts: Vec<_> = self.cookies.iter().filter(|(k, _)| *k != "msToken").map(|(k, v)| format!("{k}={v}")).collect();
        if !self.ms_token.is_empty() {
            parts.push(format!("msToken={}", self.ms_token));
        }
        parts.join("; ")
    }

    fn region(&self) -> String {
        lk_lang::place::region(&self.region)
    }

    fn shark_extra(&self) -> String {
        enc(&format!(
            concat!(
                r#"{{"aid":{aid},"app_name":"Tik_Tok_Login","channel":"tiktok_web","device_platform":"web_pc","device_id":"{did}","region":"{region}","#,
                r#""priority_region":"","os":"windows","referer":"","root_referer":"","cookie_enabled":true,"screen_width":1680,"screen_height":1050,"#,
                r#""browser_language":"{browser}","browser_platform":"Win32","browser_name":"Mozilla","browser_version":"{version}","browser_online":true,"#,
                r#""verifyFp":"{fp}","app_language":"{lang}","webcast_language":"{lang}","tz_name":"{zone}","is_page_visible":true,"#,
                r#""focus_state":true,"is_fullscreen":false,"history_len":3,"user_is_login":false,"data_collection_enabled":false}}"#
            ),
            aid = AID,
            did = self.device_id,
            region = self.region(),
            zone = lk_lang::place::time_zone(),
            lang = lk_lang::server(),
            browser = lk_lang::browser(),
            version = &USER_AGENT[8..],
            fp = self.verify_fp,
        ))
    }

    fn base_params(&self) -> String {
        format!(
            "next=https%3A%2F%2Fwww.tiktok.com&multi_login=1&did={}&locale={lang}&app_language={lang}&aid={AID}&account_sdk_source=web\
             &sdk_version=2.1.12-tiktok&language={lang}&verifyFp={fp}&target_aid=&standalone_aid=&shark_extra={}",
            self.device_id,
            self.shark_extra(),
            lang = lk_lang::server(),
            fp = self.verify_fp,
        )
    }

    fn passport_headers(&self) -> Vec<(&'static str, String)> {
        let mut h = vec![("accept", "application/json, text/javascript"), ("accept-language", lk_lang::accept_language())];
        h.extend(CLIENT_HINTS);
        h.extend([
            ("sec-fetch-dest", "empty"),
            ("sec-fetch-mode", "cors"),
            ("sec-fetch-site", "same-origin"),
            ("tt-ticket-guard-iteration-version", "0"),
            ("tt-ticket-guard-public-key", TICKET_GUARD_KEY),
            ("tt-ticket-guard-version", "2"),
            ("tt-ticket-guard-web-version", "1"),
            ("x-mssdk-info", MSSDK_INFO),
        ]);
        let mut h: Vec<_> = h.into_iter().map(|(k, v)| (k, v.to_owned())).collect();
        h.push(("x-tt-passport-csrf-token", self.cookies.get("tt_csrf_token").cloned().unwrap_or_default()));
        h
    }

    fn passport_csrf(&mut self) -> String {
        let new = || {
            let mut rng = rand::rng();
            (0..32).map(|_| format!("{:x}", rng.random_range(0..16u8))).collect::<String>()
        };
        let token = self.cookies.entry("passport_csrf_token".into()).or_insert_with(new).clone();
        self.cookies.entry("passport_csrf_token_default".into()).or_insert_with(|| token.clone());
        token
    }
}

impl Flow {
    fn new(api: &Api) -> Self {
        Self { api: api.weak(), status: Arc::default() }
    }

    fn lock(&self) -> MutexGuard<'_, Status> {
        self.status.lock()
    }

    fn emit(&self, event: Event) {
        if let Some(api) = Api::upgrade(&self.api) {
            api.emit(event);
        }
    }

    fn alive(&self, turn: u64) -> Option<MutexGuard<'_, Status>> {
        Some(self.lock()).filter(|s| s.running && s.turn == turn)
    }

    fn fail(&self, message: impl Into<String>) {
        self.lock().running = false;
        self.emit(Event::LoginError(message.into()));
    }

    #[allow(clippy::too_many_arguments)]
    async fn send(
        &self,
        turn: u64,
        method: &'static str,
        url: String,
        referer: &str,
        page: bool,
        extra: &[(&str, String)],
        body: String,
    ) -> Response {
        let r = self.ask(method, url, referer, page, extra, body).await;
        if let Some(mut s) = self.alive(turn) {
            s.absorb(&r);
        }
        r
    }

    async fn ask(&self, method: &'static str, url: String, referer: &str, page: bool, extra: &[(&str, String)], body: String) -> Response {
        let mut headers = vec![
            ("User-Agent".to_owned(), USER_AGENT.to_owned()),
            ("Referer".into(), referer.into()),
            ("Accept-Language".into(), lk_lang::accept_language().into()),
        ];
        if page {
            headers.push(("Accept".into(), "text/html,application/xhtml+xml,application/xml;q=0.9,*/*;q=0.8".into()));
        }
        if method == "POST" {
            headers.push(("Content-Type".into(), FORM.into()));
        }
        let cookie = self.lock().cookie_header();
        for (k, v) in extra {
            headers.retain(|(name, _)| !name.eq_ignore_ascii_case(k));
            headers.push(((*k).into(), v.clone()));
        }
        let Some(api) = Api::upgrade(&self.api) else { return Response::default() };
        api.send(method, &url, headers, cookie, body).await.unwrap_or_else(|e| {
            log::warn!("inicio de sesión: {}: {e}", url.split('?').next().unwrap_or(""));
            Response::default()
        })
    }

    fn start(&self) {
        let turn = {
            let mut s = self.lock();
            let old = std::mem::take(&mut *s);
            *s = Status {
                running: true,
                turn: old.turn + 1,
                device_id: if old.device_id.is_empty() { new_device_id() } else { old.device_id },
                verify_fp: if old.verify_fp.is_empty() { new_verify_fp() } else { old.verify_fp },
                servers: login_servers(b""),
                ..Default::default()
            };
            s.turn
        };
        let flow = self.clone();
        lk_net::rt().spawn(async move {
            let page = flow.send(turn, "GET", QR_PAGE.into(), HOME, true, &[], String::new()).await;
            if let Some(mut s) = flow.alive(turn) {
                s.servers = login_servers(&page.body);
                s.region = page_region(&page.body);
            }
            if flow.show_code(turn).await.is_some() {
                flow.poll(turn, Duration::ZERO).await;
            }
        });
    }

    fn cancel(&self) {
        self.lock().running = false;
    }

    async fn show_code(&self, turn: u64) -> Option<()> {
        let (url, headers) = {
            let s = self.alive(turn)?;
            (format!("https://www.tiktok.com/passport/web/get_qrcode/?{}", sign(&s.base_params())), s.passport_headers())
        };
        let obj = json::object(&self.send(turn, "GET", url, QR_PAGE, false, &headers, String::new()).await.body);
        drop(self.alive(turn)?);
        if obj.str_or("message", "") != "success" {
            self.fail(match reason(&obj) {
                "" => tr!("No se pudo obtener el código QR").into(),
                why => tr!("No se pudo obtener el código QR: %1", why),
            });
            return None;
        }
        let data = obj.at("data");
        let (png, index_url) = (data.str_or("qrcode", ""), data.str_or("qrcode_index_url", ""));
        if png.is_empty() || data.str_or("token", "").is_empty() {
            self.fail(tr!("Respuesta de get_qrcode incompleta"));
            return None;
        }
        {
            let mut s = self.alive(turn)?;
            s.token = data.text("token");
            s.passport_ticket.clear();
            s.server.clear();
            s.secret = new_secret();
            s.ttwid_ticket = data.text("ttwid_migration_ticket");
        }
        let short = self.shorten(turn, index_url).await?;
        let (png, url) = match qr_png(&short).filter(|_| !short.is_empty()) {
            Some(png) => (png, short),
            None => (B64.decode(png).unwrap_or_default(), index_url.to_owned()),
        };
        self.emit(Event::QrLoginQr { png, url });
        self.first_token(turn).await
    }

    async fn shorten(&self, turn: u64, index_url: &str) -> Option<String> {
        let (target, url) = {
            let s = self.alive(turn)?;
            let (lang, browser) = (lk_lang::server(), lk_lang::browser());
            let target = format!(
                "{index_url}&app_type=m&next_url=https%3A%2F%2Fwww.tiktok.com%2Fpassport%2Fweb%2Fscan_qrcode%2F%3Fclient_secret%3D{}",
                s.secret
            );
            let url = format!(
                "https://www.tiktok.com/shorten/?aid=1988&app_language={lang}&app_name=tiktok_web&browser_language={browser}&browser_name=Mozilla\
                 &browser_online=true&browser_platform=Win32&browser_version={}&channel=tiktok_web&cookie_enabled=true\
                 &data_collection_enabled=false&device_id={}&device_platform=web_pc&focus_state=true&from_page=&history_len=3\
                 &is_fullscreen=false&is_page_visible=true&os=windows&priority_region=&referer=&region={region}&safe_token=true\
                 &screen_height=1050&screen_width=1680&tz_name={zone}&user_is_login=false&verifyFp={}&webcast_language={lang}",
                enc(USER_AGENT),
                s.device_id,
                s.verify_fp,
                region = s.region(),
                zone = lk_lang::place::time_zone_in_url(),
            );
            (target, url)
        };
        let body = format!("belong=tiktok-webapp-qrcode&persist=0&expired_time=3600&targets={}", enc(&target));
        let accept = [("Accept", "application/json, text/plain, */*".to_owned())];
        let r = self.send(turn, "POST", url, HOME, false, &accept, body).await;
        drop(self.alive(turn)?);
        let obj = json::object(&r.body);
        let short = obj.list("data").first().filter(|_| obj.int_or("code", -1) == 0).map(|d| d.text("short_url")).unwrap_or_default();
        if short.is_empty() {
            log::warn!("shorten falló, se usa el QR de TikTok");
        }
        Some(short)
    }

    async fn first_token(&self, turn: u64) -> Option<()> {
        let (server, qs) = {
            let s = self.alive(turn)?;
            let (lang, browser) = (lk_lang::server(), lk_lang::browser());
            let qs = format!(
                "aid=1988&app_language={lang}&app_name=tiktok_web&browser_language={browser}&browser_name=Mozilla&browser_online=true\
                 &browser_platform=Win32&browser_version={}&channel=tiktok_web&cookie_enabled=true&data_collection_enabled=false&device_id={}\
                 &device_platform=web_pc&focus_state=true&from_page=&history_len=2&is_fullscreen=false&is_page_visible=true&os=windows\
                 &priority_region=&referer=&region={region}&screen_height=900&screen_width=1440&tz_name={zone}&user_is_login=false\
                 &webcast_language={lang}",
                enc(&USER_AGENT[8..]),
                s.device_id,
                region = s.region(),
                zone = lk_lang::place::time_zone_in_url(),
            );
            (s.servers.first().cloned().unwrap_or_else(|| LOGIN_SERVERS[0].into()), qs)
        };
        let headers = [
            ("sec-fetch-dest", "document".into()),
            ("sec-fetch-mode", "navigate".into()),
            ("sec-fetch-site", "none".into()),
            ("upgrade-insecure-requests", "1".into()),
        ];
        let url = format!("{server}/passport/web/store_region/?{}", sign(&qs));
        self.send(turn, "GET", url, HOME, true, &headers, String::new()).await;
        if self.alive(turn)?.ms_token.is_empty() {
            log::warn!("store_region no devolvió msToken; se sigue sin él");
        }
        Some(())
    }

    async fn poll(&self, turn: u64, wait: Duration) {
        let mut wait = wait;
        loop {
            tokio::time::sleep(wait).await;
            let Some(next) = self.poll_once(turn).await else { return };
            wait = next;
        }
    }

    async fn ask_servers(&self, turn: u64, servers: &[String], qs: &str, headers: &[(&'static str, String)]) -> Option<Response> {
        let one = |(i, s): (usize, &String)| {
            let asked = self.ask("GET", format!("{s}/passport/web/check_qrconnect/?{qs}"), HOME, false, headers, String::new());
            async move { if i == 0 { asked.await } else { tokio::time::timeout(OTHERS_WAIT, asked).await.unwrap_or_default() } }
        };
        let mut replies = futures_util::future::join_all(servers.iter().enumerate().map(one)).await;
        let mut s = self.alive(turn)?;
        let here = replies.iter().position(|r| {
            let obj = json::object(&r.body);
            let data = obj.at("data");
            let secret = data.str_or("client_secret", "");
            let ours = secret.is_empty() || secret == s.secret;
            ours && (matches!(data.str_or("status", ""), "scanned" | "confirmed") || data.int("error_code") == 2135)
        });
        if let Some(i) = here {
            s.server.clone_from(&servers[i]);
        }
        let r = replies.swap_remove(here.unwrap_or(0));
        s.absorb(&r);
        Some(r)
    }

    async fn poll_once(&self, turn: u64) -> Option<Duration> {
        let (servers, qs, headers) = {
            let s = self.alive(turn).filter(|s| !s.awaiting_2fa)?;
            let mut qs = format!("{}&token={}", s.base_params(), enc(&s.token));
            let mut headers = s.passport_headers();
            headers.extend([
                ("Origin", "https://www.tiktok.com".into()),
                ("sec-fetch-site", "same-site".into()),
                ("x-tt-passport-ttwid-ticket", s.ttwid_ticket.clone()),
            ]);
            if !s.passport_ticket.is_empty() {
                qs += &format!("&passport_ticket={}", enc(&s.passport_ticket));
                headers.push(("x-tt-passport-ticket", s.passport_ticket.clone()));
            }
            qs += "&unified_sdk=1";
            let servers = if s.server.is_empty() { s.servers.clone() } else { vec![s.server.clone()] };
            (servers, sign(&qs), headers)
        };
        let r = self.ask_servers(turn, &servers, &qs, &headers).await?;
        let obj = json::object(&r.body);
        let data = obj.at("data");

        if obj.str_or("message", "") != "success" {
            let code = data.int("error_code");
            if code == 2135 {
                self.ask_identity(&r);
                return None;
            }
            log::warn!("check_qrconnect: HTTP {} código {code} {}", r.status, data.str_or("description", ""));
            self.tell_status("error");
            return Some(Duration::from_secs(3));
        }
        let status = data.str_or("status", "");
        self.tell_status(status);
        match status {
            "expired" => {
                let restarts = {
                    let mut s = self.alive(turn)?;
                    s.restarts += 1;
                    s.token.clear();
                    s.restarts
                };
                if restarts > MAX_RESTARTS {
                    self.fail(tr!("El código QR caducó demasiadas veces"));
                    return None;
                }
                self.show_code(turn).await.map(|()| Duration::ZERO)
            }
            "confirmed" => {
                let redirect = data.str_or("redirect_url", "");
                if !redirect.is_empty() && !self.lock().cookies.contains_key("sessionid") {
                    self.follow(turn, redirect).await;
                }
                self.finish(turn).await;
                None
            }
            _ => Some(Duration::from_secs(2)),
        }
    }

    fn tell_status(&self, status: &str) {
        {
            let mut s = self.lock();
            if s.last_status == status {
                return;
            }
            s.last_status = status.into();
        }
        self.emit(Event::QrLoginStatus(status.into()));
    }

    async fn follow(&self, turn: u64, url: &str) {
        let headers =
            [("sec-fetch-dest", "document".to_owned()), ("sec-fetch-mode", "navigate".into()), ("sec-fetch-site", "same-origin".into())];
        self.send(turn, "GET", url.into(), QR_PAGE, true, &headers, String::new()).await;
    }

    async fn finish(&self, turn: u64) {
        let (mut cookies, device, fp, ms_token) = {
            let Some(mut s) = self.alive(turn) else { return };
            s.running = false;
            (s.cookies.clone(), s.device_id.clone(), s.verify_fp.clone(), s.ms_token.clone())
        };
        if !cookies.contains_key("sessionid") {
            let names = cookies.keys().cloned().collect::<Vec<_>>().join(", ");
            return self.emit(Event::LoginError(tr!("TikTok confirmó el QR pero no envió la cookie de sesión (cookies: %1)", names)));
        }
        if !ms_token.is_empty() {
            cookies.insert("msToken".into(), ms_token);
        }
        if let Some(api) = Api::upgrade(&self.api) {
            api.finish_login(cookies, device, fp, false).await;
        }
    }

    fn ask_identity(&self, r: &Response) {
        let conf = json::object(r.header("x-tt-verify-idv-decision-conf").as_bytes());
        let methods: Vec<TwoFactorMethod> = conf
            .list("extra")
            .iter()
            .filter(|o| (1..=3).contains(&o.int("type")) && !o.str_or("pseudo_id", "").is_empty())
            .map(|o| {
                let (kind, info) = (o.int("type"), o.text("info"));
                let label = match kind {
                    1 => tr!("SMS a %1", info),
                    2 => tr!("Correo a %1", info),
                    _ => tr!("Contraseña de TikTok").into(),
                };
                let (rate_limited, is_default) = (o.flag("is_rate_limited"), o.flag("is_default"));
                TwoFactorMethod { kind, info, pseudo_id: o.text("pseudo_id"), label, rate_limited, is_default }
            })
            .collect();
        let ticket = conf.text("passport_ticket");
        if ticket.is_empty() || methods.is_empty() {
            return self.fail(tr!("TikTok pide verificación adicional pero no entregó cómo hacerla"));
        }
        {
            let mut s = self.lock();
            s.passport_ticket = ticket;
            s.chosen = None;
            s.methods.clone_from(&methods);
            s.awaiting_2fa = true;
        }
        self.emit(Event::QrLoginStatus("2fa".into()));
        self.emit(Event::QrLoginTwoFactorMethods(methods));
    }

    fn choose(&self, pseudo_id: &str) {
        let method = {
            let mut s = self.lock();
            let method = s.methods.iter().find(|m| m.pseudo_id == pseudo_id && s.awaiting_2fa).cloned();
            if method.is_some() {
                s.chosen.clone_from(&method);
            }
            method
        };
        match method {
            Some(m) if m.kind == 3 => self.emit(Event::QrLoginTwoFactorPassword),
            Some(m) => self.send_code(m),
            None => {}
        }
    }

    fn resend(&self) {
        let method = Some(self.lock()).filter(|s| s.awaiting_2fa).and_then(|s| s.chosen.clone());
        if let Some(m) = method.filter(|m| m.kind != 3) {
            self.send_code(m);
        }
    }

    fn send_code(&self, m: TwoFactorMethod) {
        let (flow, turn) = (self.clone(), self.lock().turn);
        lk_net::rt().spawn(async move {
            let Some(r) = flow.authenticate(turn, "mix_mode=0", "", &m, 3, 0).await else { return };
            if r.str_or("message", "") != "success" {
                return flow.emit(Event::QrLoginTwoFactorError(match reason(&r) {
                    "" => tr!("No se pudo enviar el código").into(),
                    why => tr!("No se pudo enviar el código: %1", why),
                }));
            }
            let retry = r.at("data").int_or("retry_time", 59);
            flow.emit(Event::QrLoginTwoFactorCodeSent { contact: m.info.clone(), retry_seconds: if retry > 0 { retry } else { 59 } });
            flow.emit(Event::QrLoginTwoFactor(m.info));
        });
    }

    async fn authenticate(&self, turn: u64, mode: &str, secret: &str, m: &TwoFactorMethod, action: i32, fixed: i32) -> Option<Value> {
        let (url, headers, body) = {
            let mut s = self.alive(turn)?;
            let body = format!(
                "{mode}{secret}&pseudo_id={}&challenge_type={}&action={action}&passport_ticket={}&aid={AID}&fixed_mix_mode={fixed}",
                m.pseudo_id,
                m.kind,
                enc(&s.passport_ticket)
            );
            let qs = format!(
                "verifyFp={}&locale={lang}&app_language={lang}&shark_extra={}",
                s.verify_fp,
                s.shark_extra(),
                lang = lk_lang::server()
            );
            let url = format!("{}/passport/aaas/authenticate/?{}", s.server, sign_web(&qs, &s.ms_token, &body));
            let fp = s.verify_fp.clone();
            s.cookies.insert("s_v_web_id".into(), fp);
            let mut headers: Vec<(&str, String)> =
                vec![("accept", "application/json, text/javascript".into()), ("accept-language", lk_lang::accept_language().into())];
            headers.extend(CLIENT_HINTS.map(|(k, v)| (k, v.to_owned())));
            headers.extend([
                ("sec-fetch-dest", "empty".into()),
                ("sec-fetch-mode", "cors".into()),
                ("sec-fetch-site", "same-site".into()),
                ("Origin", "https://www.tiktok.com".into()),
                ("x-mssdk-info", MSSDK_INFO.into()),
                ("x-tt-passport-csrf-token", s.passport_csrf()),
            ]);
            (url, headers, body)
        };
        let r = self.send(turn, "POST", url, HOME, false, &headers, body).await;
        log::info!("verificación: HTTP {} código {}", r.status, r.header("bd-tt-error-code"));
        drop(self.alive(turn)?);
        Some(json::object(&r.body))
    }

    fn verify(&self, field: &str, secret: &str, action: i32, empty: &str, wrong: &'static str) {
        let (turn, chosen) = {
            let s = self.lock();
            (s.turn, s.chosen.clone().filter(|_| s.awaiting_2fa))
        };
        let Some(m) = chosen else { return };
        if secret.is_empty() {
            return self.emit(Event::QrLoginTwoFactorResult { ok: false, message: empty.into() });
        }
        let (flow, secret) = (self.clone(), format!("&{field}={}", mix(secret)));
        lk_net::rt().spawn(async move {
            let Some(r) = flow.authenticate(turn, "mix_mode=1", &secret, &m, action, 1).await else { return };
            if r.str_or("message", "") != "success" {
                let message = match reason(&r) {
                    "" if !r.has("message") => tr!("TikTok no respondió"),
                    "" => wrong,
                    why => why,
                };
                return flow.emit(Event::QrLoginTwoFactorResult { ok: false, message: message.into() });
            }
            flow.emit(Event::QrLoginTwoFactorResult { ok: true, message: String::new() });
            match flow.alive(turn) {
                Some(mut s) => s.awaiting_2fa = false,
                None => return,
            }
            flow.poll(turn, Duration::from_secs(1)).await;
        });
    }
}

impl Api {
    fn login_flow(&self) -> Option<Flow> {
        self.inner().login.lock().clone()
    }

    pub fn start_qr_login(&self) {
        self.inner().login.lock().get_or_insert_with(|| Flow::new(self)).start();
    }

    pub fn cancel_qr_login(&self) {
        if let Some(f) = self.login_flow() {
            f.cancel();
        }
    }

    pub fn choose_two_factor_method(&self, pseudo_id: &str) {
        if let Some(f) = self.login_flow() {
            f.choose(pseudo_id);
        }
    }

    pub fn resend_two_factor_code(&self) {
        if let Some(f) = self.login_flow() {
            f.resend();
        }
    }

    pub fn submit_two_factor_code(&self, code: &str) {
        if let Some(f) = self.login_flow() {
            f.verify("code", code.trim(), 4, tr!("Escribe el código"), tr!("Código incorrecto"));
        }
    }

    pub fn submit_two_factor_password(&self, password: &str) {
        if let Some(f) = self.login_flow() {
            f.verify("password", password, 5, tr!("Escribe la contraseña"), tr!("Contraseña incorrecta"));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn piezas() {
        assert_eq!(mix("1234"), "34373631");
        let fp = new_verify_fp();
        assert_eq!(fp.split('_').map(str::len).collect::<Vec<_>>(), [6, 8, 8, 4, 4, 4, 12]);
        let png = qr_png("https://www.tiktok.com/t/ZT12345678/").unwrap();
        let img = image::load_from_memory(&png).unwrap();
        assert_eq!((img.width() % 8, img.width() == img.height()), (0, true));
        assert_eq!(MSSDK_INFO.len(), 3760);
    }
}
