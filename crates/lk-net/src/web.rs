use crate::servers::{PAGE, Servers};
use crate::sign::{self, percent_encode};
use crate::{Account, AccountEvent, BoxFuture, Progress, Request, Response, Result};
use lk_model::User;
use parking_lot::RwLock;
use rand::Rng;
use serde_json::Value;
use std::collections::{BTreeMap, HashMap};
use std::path::Path;
use std::sync::atomic::{AtomicI64, AtomicU64, Ordering::Relaxed};
use std::sync::{Arc, OnceLock};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

pub const SITE: &str = "https://www.tiktok.com";
const HOST: &str = "www.tiktok.com";
const TOKEN: &str = "msToken";
const CHAIN: &str = "tt_chain_token";
const FORM: &str = "application/x-www-form-urlencoded";
pub const REJECTED: &str = lk_lang::key!("TikTok rechazó la petición (respuesta vacía)");
const CAPTCHA: &str = lk_lang::key!("TikTok pide resolver un captcha");
const TIMEOUT: Duration = Duration::from_secs(30);
const RETRIES: u32 = 2;
pub const COUNTRY: &str = "store-country-code";
pub const DATA_CENTER: &str = "tt-target-idc";
const SERVERS_WAIT: Duration = if cfg!(test) { Duration::from_millis(400) } else { Duration::from_secs(8) };
const SERVERS_FRESH: i64 = 3 * 24 * 3600;
const SERVERS_RETRY: i64 = 10 * 60;

fn now() -> i64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_secs() as i64)
}

#[derive(Clone, PartialEq)]
struct Cookie {
    name: String,
    value: String,
    domain: String,
    path: String,
    expires: Option<i64>,
}

#[derive(Clone, Default)]
pub struct Jar(Vec<Cookie>);

impl Jar {
    pub fn set(&mut self, name: &str, value: &str) {
        self.insert(Cookie { name: name.into(), value: value.into(), domain: ".tiktok.com".into(), path: "/".into(), expires: None });
    }

    fn insert(&mut self, c: Cookie) {
        self.0.retain(|o| (&o.name, &o.domain, &o.path) != (&c.name, &c.domain, &c.path));
        if c.expires.is_none_or(|t| t > now()) {
            self.0.push(c);
        }
    }

    pub fn absorb(&mut self, line: &str, default_domain: &str, ahead: i64) {
        let mut parts = line.split(';');
        let Some((name, value)) = parts.next().and_then(|p| p.split_once('=')) else { return };
        let mut c =
            Cookie { name: name.trim().into(), value: value.trim().into(), domain: default_domain.into(), path: "/".into(), expires: None };
        let mut max_age = None;
        for part in parts {
            let (key, value) = part.split_once('=').unwrap_or((part, ""));
            let value = value.trim();
            match key.trim().to_ascii_lowercase().as_str() {
                "domain" if !value.is_empty() => c.domain = format!(".{}", value.trim_start_matches('.').to_ascii_lowercase()),
                "path" if value.starts_with('/') => c.path = value.into(),
                "expires" => c.expires = http_date(value).map(|t| t.saturating_add(ahead)),
                "max-age" => max_age = value.trim_matches('"').parse::<i64>().ok(),
                _ => {}
            }
        }
        if let Some(secs) = max_age {
            c.expires = Some(if secs <= 0 { 0 } else { now() + secs });
        }
        let bare = c.domain.trim_start_matches('.');
        if !c.name.is_empty() && (bare == "tiktok.com" || bare.ends_with(".tiktok.com")) {
            self.insert(c);
        }
    }

    fn visible(&self) -> impl Iterator<Item = &Cookie> {
        let now = now();
        self.0.iter().filter(move |c| {
            let host = c.domain == HOST || c.domain.starts_with('.') && (HOST.ends_with(&c.domain) || c.domain[1..] == *HOST);
            host && c.path == "/" && c.expires.is_none_or(|t| t > now)
        })
    }

    pub fn get(&self, name: &str) -> Option<&str> {
        self.visible().find(|c| c.name == name).map(|c| c.value.as_str())
    }

    pub fn iter(&self) -> impl Iterator<Item = (&str, &str)> {
        self.visible().map(|c| (c.name.as_str(), c.value.as_str()))
    }

    pub fn header(&self) -> String {
        join(self.iter())
    }
}

fn join<'a>(cookies: impl Iterator<Item = (&'a str, &'a str)>) -> String {
    cookies.map(|(k, v)| format!("{k}={v}")).collect::<Vec<_>>().join("; ")
}

pub fn without_token(cookies: &str) -> String {
    join(cookies.split("; ").filter_map(|c| c.split_once('=')).filter(|(k, _)| *k != TOKEN))
}

fn http_date(text: &str) -> Option<i64> {
    let words: Vec<&str> = text.split([' ', '-', ',']).filter(|w| !w.is_empty()).collect();
    let i = words.iter().position(|w| w.len() <= 2 && w.parse::<i64>().is_ok())?;
    let day: i64 = words[i].parse().ok()?;
    let month = words.get(i + 1)?.get(..3)?.to_ascii_lowercase();
    let month = "janfebmaraprmayjunjulaugsepoctnovdec".find(&month)? as i64 / 3 + 1;
    let mut year: i64 = words.get(i + 2)?.parse().ok()?;
    if year < 100 {
        year += if year < 70 { 2000 } else { 1900 };
    }
    let time: Vec<i64> = words.get(i + 3)?.split(':').map_while(|n| n.parse().ok()).collect();
    let &[h, m, s] = time.as_slice() else { return None };
    let y = if month <= 2 { year - 1 } else { year };
    let era = y.div_euclid(400);
    let of_year = (153 * (month + if month > 2 { -3 } else { 9 }) + 2) / 5 + day - 1;
    let of_era = y.rem_euclid(400);
    let days = era * 146_097 + of_era * 365 + of_era / 4 - of_era / 100 + of_year - 719_468;
    Some(days * 86_400 + h * 3600 + m * 60 + s)
}

fn percent_decode(text: &str) -> String {
    let b = text.as_bytes();
    let (mut out, mut i) = (Vec::with_capacity(b.len()), 0);
    while i < b.len() {
        let hex = (b[i] == b'%').then(|| text.get(i + 1..i + 3).and_then(|h| u8::from_str_radix(h, 16).ok())).flatten();
        out.push(hex.unwrap_or(b[i]));
        i += if hex.is_some() { 3 } else { 1 };
    }
    String::from_utf8_lossy(&out).into_owned()
}

fn raw_param<'a>(qs: &'a str, key: &str) -> Option<&'a str> {
    qs.split('&').filter_map(|p| p.split_once('=')).find(|(k, _)| *k == key).map(|(_, v)| v)
}

pub fn captcha(r: &Response) -> &str {
    let v = r.header("x-vc-bdturing-parameters");
    if v.is_empty() { r.header("bdturing-verify") } else { v }
}

pub fn json_object(body: &[u8]) -> Value {
    let parsed = serde_json::from_slice(body).or_else(|_| serde_json::from_str(&mend_escapes(&String::from_utf8_lossy(body))));
    parsed.ok().filter(Value::is_object).unwrap_or_else(|| Value::Object(Default::default()))
}

fn mend_escapes(text: &str) -> String {
    let b = text.as_bytes();
    let unit = |i: usize| {
        b.get(i..i + 6).filter(|e| e.starts_with(b"\\u")).and_then(|e| u16::from_str_radix(std::str::from_utf8(&e[2..]).ok()?, 16).ok())
    };
    let (mut out, mut i) = (Vec::with_capacity(b.len()), 0);
    while i < b.len() {
        let len = match (b[i], unit(i)) {
            (b'\\', Some(0xD800..=0xDBFF)) if matches!(unit(i + 6), Some(0xDC00..=0xDFFF)) => 12,
            (b'\\', Some(0xD800..=0xDFFF)) => {
                out.extend_from_slice(b"\\ufffd");
                i += 6;
                continue;
            }
            (b'\\', Some(_)) => 6,
            (b'\\', None) => 2,
            _ => 1,
        };
        out.extend_from_slice(&b[i..(i + len).min(b.len())]);
        i += len;
    }
    String::from_utf8(out).unwrap_or_default()
}

pub fn json_int(o: &Value, key: &str, default: i64) -> i64 {
    o[key].as_i64().or_else(|| o[key].as_f64().filter(|n| n.fract() == 0.0).map(|n| n as i64)).unwrap_or(default)
}

fn is_empty(o: &Value) -> bool {
    o.as_object().is_none_or(|m| m.is_empty())
}

fn status_msg(o: &Value, fallback: impl FnOnce() -> String) -> String {
    o["status_msg"].as_str().filter(|m| !m.is_empty()).map_or_else(fallback, Into::into)
}

type Hook = Arc<dyn Fn(&Response) + Send + Sync>;
pub type Transport = Arc<dyn Fn(Request) -> BoxFuture<'static, Result<Response>> + Send + Sync>;

#[derive(Default)]
struct Known {
    servers: Option<Servers>,
    at: i64,
    tried: i64,
}

pub struct WebSession {
    jar: RwLock<Jar>,
    series: AtomicU64,
    uid: RwLock<String>,
    name: String,
    device_id: String,
    verify_fp: String,
    web_id_last_time: String,
    captured: String,
    user_agent: String,
    hook: RwLock<Option<Hook>>,
    transport: RwLock<Option<Transport>>,
    known: RwLock<Known>,
    ahead: AtomicI64,
    learning: tokio::sync::watch::Sender<bool>,
    visited: tokio::sync::OnceCell<()>,
    patience: OnceLock<tokio::time::Instant>,
}

impl WebSession {
    pub fn new(cookies: &BTreeMap<String, String>, device_id: &str, verify_fp: &str, web_id_last_time: &str) -> Self {
        let mut jar = Jar::default();
        for (name, value) in cookies {
            jar.set(name, value);
        }
        let or = |text: &str, other: &dyn Fn() -> String| if text.is_empty() { other() } else { text.to_string() };
        let verify_fp = or(verify_fp, &|| jar.get("s_v_web_id").unwrap_or_default().into());
        Self {
            uid: RwLock::default(),
            name: String::new(),
            device_id: or(device_id, &|| format!("7{:018}", rand::rng().random_range(0..1_000_000_000_000_000_000u64))),
            verify_fp,
            web_id_last_time: or(web_id_last_time, &|| now().to_string()),
            captured: String::new(),
            user_agent: crate::USER_AGENT.into(),
            hook: RwLock::default(),
            transport: RwLock::default(),
            known: RwLock::default(),
            ahead: AtomicI64::new(0),
            learning: tokio::sync::watch::Sender::new(false),
            visited: tokio::sync::OnceCell::new(),
            patience: OnceLock::new(),
            jar: RwLock::new(jar),
            series: AtomicU64::new(0),
        }
    }

    pub fn load(path: &Path) -> Result<Self> {
        let unreadable = |e: String| {
            log::warn!("no se pudo abrir la sesión: {e}");
            "No se pudo leer la sesión".to_string()
        };
        let data = match lk_data::vault::protection(path) {
            Some(_) => lk_data::vault::load(path),
            None => std::fs::read(path).map_err(|e| e.to_string()),
        };
        Ok(Self::from_json(&data.map_err(unreadable)?))
    }

    pub fn from_json(data: &[u8]) -> Self {
        let root = json_object(data);
        let texts = |o: &Value| -> BTreeMap<String, String> {
            o.as_object().into_iter().flatten().filter_map(|(k, v)| Some((k.clone(), v.as_str()?.to_string()))).collect()
        };
        if root["cookies"].is_object() {
            let mut s = Self::new(&texts(&root["cookies"]), "", "", "");
            s.captured = root["preDynoQuery"].as_str().unwrap_or_default().into();
            return s;
        }
        let meta = |k: &str| root["_meta"][k].as_str().unwrap_or_default();
        let mut s = Self::new(&texts(&root), meta("device_id"), meta("verify_fp"), meta("web_id_last_time"));
        s.name = meta("name").into();
        s
    }

    pub fn to_json(&self, name: &str) -> Vec<u8> {
        let mut all: serde_json::Map<String, Value> = self.cookies().into_iter().map(|(k, v)| (k, v.into())).collect();
        let meta = serde_json::json!({
            "name": name, "device_id": self.device_id, "verify_fp": self.verify_fp, "web_id_last_time": self.web_id_last_time,
        });
        all.insert("_meta".into(), meta);
        serde_json::to_vec(&all).unwrap_or_default()
    }

    pub fn name(&self) -> &str {
        &self.name
    }

    pub fn on_response(&self, hook: impl Fn(&Response) + Send + Sync + 'static) {
        *self.hook.write() = Some(Arc::new(hook));
    }

    pub fn set_transport(&self, transport: Transport) {
        *self.transport.write() = Some(transport);
    }

    pub fn captured(&self) -> &str {
        &self.captured
    }

    pub fn has_session(&self) -> bool {
        !self.cookie("sessionid").is_empty() || std::env::var_os("LK_DEV_GUEST").is_some()
    }

    pub fn device_id(&self) -> &str {
        &self.device_id
    }

    pub fn verify_fp(&self) -> &str {
        &self.verify_fp
    }

    pub fn web_id_last_time(&self) -> &str {
        &self.web_id_last_time
    }

    pub fn user_agent(&self) -> &str {
        &self.user_agent
    }

    pub fn cookie(&self, name: &str) -> String {
        self.jar.read().get(name).unwrap_or_default().into()
    }

    pub fn cookie_header(&self) -> String {
        self.jar.read().header()
    }

    pub fn cookies(&self) -> Vec<(String, String)> {
        self.jar.read().iter().map(|(k, v)| (k.into(), v.into())).collect()
    }

    pub fn set_cookie(&self, name: &str, value: &str) {
        self.jar.write().set(name, value);
    }

    pub fn absorb_set_cookies(&self, lines: &[String]) {
        let (mut jar, ahead) = (self.jar.write(), self.ahead.load(Relaxed));
        for line in lines {
            jar.absorb(line, ".tiktok.com", ahead);
        }
    }

    pub fn uid(&self) -> String {
        let uid = self.uid.read().clone();
        if !uid.is_empty() {
            return uid;
        }
        percent_decode(&self.cookie("multi_sids")).split([':', ';']).next().unwrap_or_default().into()
    }

    pub fn set_uid(&self, uid: &str) {
        *self.uid.write() = uid.into();
    }

    pub fn region(&self) -> String {
        let own = self.cookie(COUNTRY);
        let seen = || self.known.read().servers.as_ref().map(|s| s.region.clone()).unwrap_or_default();
        lk_lang::place::region(&if own.is_empty() { seen() } else { own })
    }

    pub fn servers(&self) -> Servers {
        let known = self.known.read().servers.clone();
        known.unwrap_or_else(|| self.guessed_servers())
    }

    pub fn guessed_servers(&self) -> Servers {
        Servers::guess(&self.region(), &self.cookie(DATA_CENTER))
    }

    pub fn set_servers(&self, servers: Servers, at: i64) {
        *self.known.write() = Known { servers: Some(servers), at, tried: 0 };
    }

    pub fn servers_at(&self) -> Option<i64> {
        let k = self.known.read();
        k.servers.as_ref().map(|_| k.at)
    }

    pub fn servers_due(&self) -> bool {
        let (k, now) = (self.known.read(), now());
        let old = k.servers.is_none() || (now - k.at).abs() > SERVERS_FRESH;
        old && (now - k.tried).abs() > SERVERS_RETRY
    }

    pub async fn servers_ready(self: &Arc<Self>, learned: impl FnOnce(&Arc<Self>) + Send + 'static) {
        if !self.servers_due() {
            return;
        }
        if self.learning.send_if_modified(|busy| !std::mem::replace(busy, true)) {
            let me = self.clone();
            crate::rt().spawn(async move {
                if me.servers_due() && me.learn_servers().await {
                    learned(&me);
                }
                me.learning.send_replace(false);
            });
        }
        if self.servers_at().is_none() {
            let until = *self.patience.get_or_init(|| tokio::time::Instant::now() + SERVERS_WAIT);
            let _ = tokio::time::timeout_at(until, self.learning.subscribe().wait_for(|busy| !busy)).await;
        }
    }

    pub fn has_page_cookie(&self) -> bool {
        !self.cookie(CHAIN).is_empty()
    }

    pub async fn page_cookie(&self) {
        if self.has_page_cookie() {
            return;
        }
        let visit = || async {
            let _ = tokio::time::timeout(SERVERS_WAIT, self.learning.subscribe().wait_for(|busy| !busy)).await;
            if !self.has_page_cookie() {
                let _ = tokio::time::timeout(SERVERS_WAIT, self.learn_servers()).await;
            }
        };
        self.visited.get_or_init(visit).await;
    }

    async fn learn_servers(&self) -> bool {
        let own = |(k, v): (&str, &str)| (k.to_string(), v.to_string());
        let headers = [
            ("User-Agent", self.user_agent.as_str()),
            ("Accept", "text/html,application/xhtml+xml,application/xml;q=0.9,*/*;q=0.8"),
            ("Accept-Language", lk_lang::accept_language()),
            ("Sec-Fetch-Site", "none"),
            ("Sec-Fetch-Mode", "navigate"),
            ("Sec-Fetch-Dest", "document"),
            ("Upgrade-Insecure-Requests", "1"),
        ];
        let request = Request {
            method: "GET",
            url: PAGE.into(),
            headers: headers.map(own).into(),
            cookie: self.cookie_header(),
            body: Vec::new(),
            timeout: TIMEOUT,
            progress: None,
        };
        let r = self.transmit(request, false).await;
        let servers = r.and_then(|r| {
            Servers::from_page(&r.body, &self.guessed_servers()).ok_or_else(|| format!("la página no los trae (HTTP {})", r.status))
        });
        let servers = match servers {
            Ok(s) => s,
            Err(e) => {
                log::warn!("servidores: {e}");
                self.known.write().tried = now();
                return false;
            }
        };
        log::info!("servidores: {} {} {}", servers.region, servers.im_api, servers.webcast);
        *self.known.write() = Known { servers: Some(servers), at: now(), tried: 0 };
        true
    }

    pub fn ms_token(&self) -> String {
        percent_encode(&self.cookie(TOKEN), "=")
    }

    pub fn web_query(&self, extra: &[(&str, String)]) -> String {
        let own = |key: &str, fallback: String| raw_param(&self.captured, key).map_or(fallback, Into::into);
        let own_str = |key: &str, fallback: &str| own(key, fallback.into());
        let region = self.region();
        let mut params: Vec<(&str, String)> = vec![
            ("WebIdLastTime", own_str("WebIdLastTime", &self.web_id_last_time)),
            ("app_language", own_str("app_language", lk_lang::server())),
            ("browser_language", own_str("browser_language", lk_lang::browser())),
            ("browser_version", own("browser_version", percent_encode(self.user_agent.get(8..).unwrap_or_default(), ""))),
            ("device_id", own_str("device_id", &self.device_id)),
            ("odinId", own("odinId", self.uid())),
            ("priority_region", own_str("priority_region", &region)),
            ("region", own_str("region", &region)),
            ("screen_height", own_str("screen_height", "1080")),
            ("screen_width", own_str("screen_width", "1920")),
            ("tz_name", own("tz_name", lk_lang::place::time_zone_in_url())),
            ("verifyFp", own_str("verifyFp", &self.verify_fp)),
            ("webcast_language", own_str("webcast_language", lk_lang::server())),
        ];
        params.extend(
            [
                ("aid", "1988"),
                ("app_name", "tiktok_web"),
                ("browser_name", "Mozilla"),
                ("browser_online", "true"),
                ("browser_platform", "Win32"),
                ("channel", "tiktok_web"),
                ("cookie_enabled", "true"),
                ("data_collection_enabled", "true"),
                ("device_platform", "web_pc"),
                ("focus_state", "true"),
                ("from_page", "user"),
                ("history_len", "2"),
                ("is_fullscreen", "false"),
                ("is_page_visible", "true"),
                ("os", "windows"),
                ("referer", ""),
                ("user_is_login", "true"),
            ]
            .map(|(k, v)| (k, v.to_string())),
        );
        for (key, value) in extra {
            match params.iter_mut().find(|(k, _)| k == key) {
                Some(p) => p.1.clone_from(value),
                None => params.push((key, value.clone())),
            }
        }
        params.retain(|(_, v)| v != "<omit>");
        params.sort_by(|a, b| a.0.cmp(b.0));
        params.iter().map(|(k, v)| format!("{k}={v}")).collect::<Vec<_>>().join("&")
    }

    pub fn unsigned_url(&self, url: &str, extra: &[(&str, String)]) -> String {
        self.url_with(url, extra, &self.ms_token())
    }

    fn url_with(&self, url: &str, extra: &[(&str, String)], token: &str) -> String {
        let site = if url.starts_with("https://") { "" } else { SITE };
        format!("{site}{url}?{}&msToken={token}", self.web_query(extra))
    }

    pub fn signed_url(&self, url: &str, extra: &[(&str, String)]) -> String {
        self.signed_with(url, extra, &self.ms_token())
    }

    fn signed_with(&self, url: &str, extra: &[(&str, String)], token: &str) -> String {
        sign::sign_url(&self.url_with(url, extra, token), &self.user_agent, Default::default()).url
    }

    pub async fn request(
        &self,
        method: &'static str,
        url: &str,
        referer: &str,
        headers: &[(&str, String)],
        body: Vec<u8>,
    ) -> Result<Response> {
        self.request_with(method, url, referer, headers, body, TIMEOUT, None).await
    }

    #[allow(clippy::too_many_arguments)]
    pub async fn request_with(
        &self,
        method: &'static str,
        url: &str,
        referer: &str,
        headers: &[(&str, String)],
        body: Vec<u8>,
        timeout: Duration,
        progress: Option<Progress>,
    ) -> Result<Response> {
        self.request_as(method, url, referer, headers, body, timeout, progress, false).await
    }

    #[allow(clippy::too_many_arguments)]
    async fn request_as(
        &self,
        method: &'static str,
        url: &str,
        referer: &str,
        headers: &[(&str, String)],
        body: Vec<u8>,
        timeout: Duration,
        progress: Option<Progress>,
        fresh: bool,
    ) -> Result<Response> {
        let own = |k: &str, v: &str| (k.to_string(), v.to_string());
        let mut all = vec![
            own("User-Agent", &self.user_agent),
            own("Accept", "*/*"),
            own("Accept-Language", lk_lang::accept_language()),
            own("Referer", referer),
            own("Sec-Fetch-Site", "same-origin"),
            own("Sec-Fetch-Mode", "cors"),
            own("Sec-Fetch-Dest", "empty"),
        ];
        if method == "POST" {
            all.push(own("Origin", SITE));
        }
        all.extend(headers.iter().map(|(k, v)| own(k, v)));
        let cookie = if fresh { without_token(&self.cookie_header()) } else { self.cookie_header() };
        let r = self.transmit(Request { method, url: url.into(), headers: all, cookie, body, timeout, progress }, fresh).await?;
        let hook = self.hook.read().clone();
        if let Some(hook) = hook {
            hook(&r);
        }
        Ok(r)
    }

    async fn transmit(&self, request: Request, fresh: bool) -> Result<Response> {
        let series = self.series.load(Relaxed);
        let transport = self.transport.read().clone();
        let r = match transport {
            Some(send) => send(request).await?,
            None => crate::send(request).await?,
        };
        if let Some(theirs) = http_date(r.header("date")) {
            self.ahead.store(now() - theirs, Relaxed);
        }
        let (mut jar, ahead) = (self.jar.write(), self.ahead.load(Relaxed));
        let is_token = |line: &str| line.split_once('=').is_some_and(|(k, _)| k.trim() == TOKEN);
        let token = r.header("x-ms-token");
        let current = fresh || series == self.series.load(Relaxed);
        if fresh && (!token.is_empty() || r.set_cookies.iter().any(|l| is_token(l))) {
            self.series.fetch_add(1, Relaxed);
        }
        for line in r.set_cookies.iter().filter(|l| current || !is_token(l)) {
            jar.absorb(line, HOST, ahead);
        }
        if current && !token.is_empty() {
            jar.set(TOKEN, token);
        }
        drop(jar);
        Ok(r)
    }

    pub async fn get(&self, url: &str, referer: &str) -> Result<bytes::Bytes> {
        Self::content(self.request("GET", url, referer, &[], Vec::new()).await?)
    }

    fn content(r: Response) -> Result<bytes::Bytes> {
        match r.status {
            200 if r.body.is_empty() => Err(lk_lang::text(REJECTED).into()),
            200 => Ok(r.body),
            status => Err(format!("HTTP {status}")),
        }
    }

    pub async fn signed_get(&self, url: &str, extra: &[(&str, String)], referer: &str) -> Result<bytes::Bytes> {
        Self::content(self.signed_read("GET", url, extra, referer, &[], RETRIES).await?)
    }

    async fn signed_read(
        &self,
        method: &'static str,
        url: &str,
        extra: &[(&str, String)],
        referer: &str,
        headers: &[(&str, String)],
        mut retries: u32,
    ) -> Result<Response> {
        let mut extra = extra.to_vec();
        if method == "GET" && (url.contains("/item") || url.contains("/api/search/")) {
            self.page_cookie().await;
            extra.push(("device_id", String::new()));
        }
        let (mut fresh, mut refused) = (false, String::new());
        loop {
            let token = if fresh { String::new() } else { self.ms_token() };
            let url = self.signed_with(url, &extra, &token);
            let r = self.request_as(method, &url, referer, headers, Vec::new(), TIMEOUT, None, fresh).await?;
            if retries == 0 || method != "GET" || r.status != 200 || !r.body.is_empty() || !captcha(&r).is_empty() {
                return Ok(r);
            }
            if fresh && self.ms_token() == refused {
                return Ok(r);
            }
            retries -= 1;
            fresh = !token.is_empty();
            refused = token;
        }
    }

    fn csrf(&self) -> (&'static str, String) {
        ("tt-csrf-token", self.cookie("tt_csrf_token"))
    }

    pub async fn signed_json(&self, method: &'static str, url: &str, extra: &[(&str, String)], referer: &str) -> Result<Value> {
        self.signed_json_retry(method, url, extra, referer, RETRIES).await
    }

    pub async fn signed_json_retry(
        &self,
        method: &'static str,
        url: &str,
        extra: &[(&str, String)],
        referer: &str,
        retries: u32,
    ) -> Result<Value> {
        let headers = if method == "POST" { vec![("Content-Type", FORM.to_string()), self.csrf()] } else { Vec::new() };
        let r = self.signed_read(method, url, extra, referer, &headers, retries).await?;
        if !captcha(&r).is_empty() {
            return Err(lk_lang::text(CAPTCHA).into());
        }
        let o = json_object(&Self::content(r)?);
        if is_empty(&o) { Err(lk_lang::tr!("Respuesta inválida de TikTok").into()) } else { Ok(o) }
    }

    async fn ware_token(&self, path: &str, referer: &str) -> Result<String> {
        let headers = [("x-secsdk-csrf-request", "1".to_string()), ("x-secsdk-csrf-version", "1.2.22".to_string())];
        let r = self.request("HEAD", &format!("{SITE}{path}"), referer, &headers, Vec::new()).await?;
        Ok(r.header("x-ware-csrf-token").split(',').nth(1).unwrap_or_default().into())
    }

    pub async fn sec_post(&self, path: &str, params: &[(&str, String)], referer: &str) -> std::result::Result<Value, (Value, String)> {
        let url = self.signed_url(path, params);
        let token = self.ware_token(path, referer).await.unwrap_or_default();
        let headers = [("Content-Type", FORM.to_string()), self.csrf(), ("x-secsdk-csrf-token", token)];
        let r = self.request("POST", &url, referer, &headers, Vec::new()).await.map_err(|e| (Value::Null, e))?;
        if !captcha(&r).is_empty() {
            return Err((Value::Null, lk_lang::text(CAPTCHA).into()));
        }
        let o = json_object(&r.body);
        if is_empty(&o) {
            return Err((Value::Null, lk_lang::tr!("TikTok rechazó la acción (respuesta vacía)").into()));
        }
        if json_int(&o, "status_code", -1) != 0 {
            let msg = status_msg(&o, || format!("status_code={}", json_int(&o, "status_code", 0)));
            return Err((o, msg));
        }
        Ok(o)
    }

    pub async fn account_post(&self, path: &str, url: &str, referer: &str, content_type: &str, body: Vec<u8>) -> Result<Value> {
        let token = self.ware_token(path, referer).await?;
        if token.is_empty() {
            return Err(lk_lang::tr!("No se obtuvo el token CSRF").into());
        }
        let headers =
            [self.csrf(), ("x-secsdk-csrf-token", token), ("x-cthulhu-csrf", "1".to_string()), ("Content-Type", content_type.to_string())];
        let r = self.request("POST", url, referer, &headers, body).await?;
        if r.body.is_empty() {
            return Err(lk_lang::tr!("TikTok rechazó el cambio (control de riesgo o captcha)").into());
        }
        let o = json_object(&r.body);
        match json_int(&o, "status_code", -1) {
            0 => Ok(o),
            3_002_284 => Err(lk_lang::tr!("Estás editando demasiado rápido, espera un rato").into()),
            status => Err(status_msg(&o, || format!("status_code={status}"))),
        }
    }

    async fn message_post(&self, path: &str, extra: &[(&str, String)], body: String) -> Result<(u16, Value)> {
        let headers = [self.csrf(), ("Content-Type", FORM.to_string())];
        let r = self.request("POST", &self.unsigned_url(path, extra), "https://www.tiktok.com/messages", &headers, body.into()).await?;
        Ok((r.status, json_object(&r.body)))
    }

    pub async fn check_items(&self, ids: &[String]) -> Result<HashMap<String, bool>> {
        let extra = [("itemIds", ids.join("%2C"))];
        let o = self.signed_json("GET", "/api/item/availability/", &extra, "https://www.tiktok.com/messages").await?;
        let list = o["availabities"].as_array().into_iter().flatten();
        Ok(list
            .filter_map(|i| Some((i["id"].as_str().filter(|id| !id.is_empty())?.to_string(), i["available"].as_bool().unwrap_or(true))))
            .collect())
    }

    pub async fn accept_message_request(&self, conv: &str, to_uid: &str) -> Result<()> {
        let form = format!("conversation_id={}&to_user_id={}", percent_encode(conv, ":"), percent_encode(to_uid, ":"));
        let (status, o) = self.message_post("/api/im/stranger/unlimit", &[], form).await?;
        if json_int(&o, "status_code", -1) != 0 {
            return Err(status_msg(&o, || lk_lang::tr!("TikTok no aceptó la solicitud (HTTP %1)", status)));
        }
        Ok(())
    }

    pub async fn block_user(&self, uid: &str, block: bool) -> Result<()> {
        let kind = i64::from(block);
        let extra =
            [("user_id", uid.to_string()), ("block_type", kind.to_string()), ("source", "3".into()), ("from_page", "message".into())];
        let (status, o) = self.message_post("/aweme/v1/user/block/", &extra, String::new()).await?;
        if json_int(&o, "status_code", -1) != 0 || json_int(&o, "block_status", -1) != kind {
            return Err(status_msg(&o, || lk_lang::tr!("TikTok no aplicó el cambio (HTTP %1)", status)));
        }
        Ok(())
    }

    pub async fn group_post(&self, path: &str, form: &[(&str, String)]) -> std::result::Result<Value, (Value, String)> {
        if !self.has_session() {
            return Err((Value::Null, lk_lang::tr!("No hay sesión cargada").into()));
        }
        let url = self.signed_url(&format!("https://api16-normal-c-useast1a.tiktokv.com{path}"), &[("aid", "1233".into())]);
        let mut headers = vec![("Content-Type", FORM.to_string())];
        headers.extend(Some(self.csrf()).filter(|c| !c.1.is_empty()));
        let body: Vec<String> = form.iter().map(|(k, v)| format!("{k}={}", percent_encode(v, ""))).collect();
        let r =
            self.request("POST", &url, "https://www.tiktok.com/", &headers, body.join("&").into()).await.map_err(|e| (Value::Null, e))?;
        let o = json_object(&r.body);
        if r.status != 200 || is_empty(&o) {
            return Err((o, format!("HTTP {}", r.status)));
        }
        let (code, status) = (json_int(&o["error"], "error_code", 0), json_int(&o, "status_code", -1));
        if code != 0 {
            let said = o["error"]["error_message"].as_str().map_or_else(|| code.to_string(), Into::into);
            return Err((o, said));
        }
        if status != 0 {
            let said = status_msg(&o, || lk_lang::tr!("TikTok respondió con el código %1", status));
            return Err((o, said));
        }
        Ok(o)
    }

    pub async fn translate(&self, text: &str, to: &str) -> Result<String> {
        let form = format!("content={}&trg_lang={to}&scene=50", percent_encode(text, ""));
        let (status, o) = self.message_post("/aweme/v1/content/translation/", &[], form).await?;
        match o["translated_content"].as_str() {
            Some(out) if !out.is_empty() => Ok(out.into()),
            _ => Err(status_msg(&o, || lk_lang::tr!("TikTok no lo tradujo (HTTP %1)", status))),
        }
    }

    pub async fn upload_image(&self, file: &Path, referer: &str) -> Result<String> {
        let file = file.to_path_buf();
        let jpeg = tokio::task::spawn_blocking(move || square_jpeg(&file)).await.ok().flatten();
        let jpeg = jpeg.ok_or_else(|| lk_lang::tr!("No se pudo leer la imagen").to_string())?;
        let millis = SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_millis());
        let boundary = format!("----LKTiktok{millis}");
        let mut body = format!(
            "--{boundary}\r\nContent-Disposition: form-data; name=\"file\"; filename=\"avatar.jpg\"\r\nContent-Type: image/jpeg\r\n\r\n"
        )
        .into_bytes();
        body.extend(jpeg);
        let end = format!("\r\n--{boundary}\r\nContent-Disposition: form-data; name=\"source\"\r\n\r\n0\r\n--{boundary}--\r\n");
        body.extend(end.into_bytes());
        let path = "/api/upload/image/";
        let kind = format!("multipart/form-data; boundary={boundary}");
        let o = self.account_post(path, &self.unsigned_url(path, &[]), referer, &kind, body).await?;
        o["data"]["uri"].as_str().filter(|u| !u.is_empty()).map(Into::into).ok_or_else(|| lk_lang::tr!("No se pudo subir la foto").into())
    }
}

fn square_jpeg(file: &Path) -> Option<Vec<u8>> {
    use image::{DynamicImage, ImageDecoder, ImageReader, codecs::jpeg::JpegEncoder, imageops::FilterType};
    let path = file.to_str().and_then(|p| url::Url::parse(p).ok()).and_then(|u| u.to_file_path().ok());
    let reader = ImageReader::open(path.as_deref().unwrap_or(file)).ok()?.with_guessed_format().ok()?;
    let mut decoder = reader.into_decoder().ok()?;
    let turn = decoder.orientation().ok();
    let mut img = DynamicImage::from_decoder(decoder).ok()?;
    if let Some(turn) = turn {
        img.apply_orientation(turn);
    }
    let side = img.width().min(img.height());
    img = img.crop_imm((img.width() - side) / 2, (img.height() - side) / 2, side, side);
    if side > 1080 {
        img = img.resize_exact(1080, 1080, FilterType::Triangle);
    }
    let mut out = Vec::new();
    img.to_rgb8().write_with_encoder(JpegEncoder::new_with_quality(&mut out, 92)).ok()?;
    Some(out)
}

pub struct FileAccount {
    web: Arc<WebSession>,
    me: User,
}

impl FileAccount {
    pub fn of_this_pc() -> Result<Arc<dyn Account>> {
        let file = std::env::var_os("LK_SESION").map_or_else(|| lk_data::data_dir().join(lk_data::SESSION_FILE), Into::into);
        Self::load(&file)
    }

    pub fn load(path: &Path) -> Result<Arc<dyn Account>> {
        let web = WebSession::load(path)?;
        let stem = || path.file_stem().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
        let username = Some(web.name()).filter(|n| !n.is_empty()).map_or_else(stem, Into::into);
        let me = User { uid: web.uid(), nickname: username.clone(), username, ..Default::default() };
        Ok(Arc::new(Self { web: Arc::new(web), me }))
    }
}

impl Account for FileAccount {
    fn has_session(&self) -> bool {
        self.web.has_session()
    }

    fn me(&self) -> User {
        self.me.clone()
    }

    fn cookie_header(&self) -> String {
        self.web.cookie_header()
    }

    fn cookie(&self, name: &str) -> String {
        self.web.cookie(name)
    }

    fn device_id(&self) -> String {
        self.web.device_id().into()
    }

    fn verify_fp(&self) -> String {
        self.web.verify_fp().into()
    }

    fn user_agent(&self) -> String {
        self.web.user_agent().into()
    }

    fn web_query(&self, extra: &[(&str, String)]) -> String {
        self.web.web_query(extra)
    }

    fn ms_token(&self) -> String {
        self.web.ms_token()
    }

    fn region(&self) -> String {
        self.web.region()
    }

    fn servers(&self) -> Servers {
        self.web.servers()
    }

    fn servers_ready(&self) -> BoxFuture<'_, ()> {
        Box::pin(self.web.servers_ready(|_| ()))
    }

    fn absorb_set_cookies(&self, lines: &[String]) {
        self.web.absorb_set_cookies(lines);
    }

    fn subscribe(&self, _: Box<dyn Fn(AccountEvent) + Send + Sync>) {}

    fn signed_json<'a>(
        &'a self,
        method: &'static str,
        url: &'a str,
        extra: &'a [(&'a str, String)],
        referer: &'a str,
    ) -> BoxFuture<'a, Result<Value>> {
        Box::pin(self.web.signed_json(method, url, extra, referer))
    }

    fn check_items<'a>(&'a self, ids: &'a [String]) -> BoxFuture<'a, Result<HashMap<String, bool>>> {
        Box::pin(self.web.check_items(ids))
    }

    fn accept_message_request<'a>(&'a self, conv: &'a str, to_uid: &'a str) -> BoxFuture<'a, Result<()>> {
        Box::pin(self.web.accept_message_request(conv, to_uid))
    }

    fn block_user<'a>(&'a self, uid: &'a str, block: bool) -> BoxFuture<'a, Result<()>> {
        Box::pin(self.web.block_user(uid, block))
    }

    fn group_post<'a>(
        &'a self,
        path: &'a str,
        form: &'a [(&'a str, String)],
    ) -> BoxFuture<'a, std::result::Result<Value, (Value, String)>> {
        Box::pin(self.web.group_post(path, form))
    }

    fn translate<'a>(&'a self, text: &'a str, to: &'a str) -> BoxFuture<'a, Result<String>> {
        Box::pin(self.web.translate(text, to))
    }

    fn upload_image<'a>(&'a self, file: &'a Path, referer: &'a str) -> BoxFuture<'a, Result<String>> {
        Box::pin(self.web.upload_image(file, referer))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::AtomicUsize;

    fn session(cookies: &[(&str, &str)]) -> WebSession {
        let cookies = cookies.iter().map(|(k, v)| (k.to_string(), v.to_string())).collect();
        WebSession::new(&cookies, "7123", "verify_x", "1700000000")
    }

    #[test]
    fn query_de_la_web() {
        lk_lang::place::pretend("CO", "America/Bogota", -18000);
        let s = session(&[("multi_sids", "42%3Aabc"), ("msToken", "a/b==")]);
        let qs = s.web_query(&[("from_page", "message".into()), ("itemId", "9".into()), ("referer", "<omit>".into())]);
        assert_eq!(
            qs,
            "WebIdLastTime=1700000000&aid=1988&app_language=es&app_name=tiktok_web&browser_language=es-419&browser_name=Mozilla\
             &browser_online=true&browser_platform=Win32&browser_version=5.0%20%28Windows%20NT%2010.0%3B%20Win64%3B%20x64%29%20\
             AppleWebKit%2F537.36%20%28KHTML%2C%20like%20Gecko%29%20Chrome%2F150.0.0.0%20Safari%2F537.36&channel=tiktok_web\
             &cookie_enabled=true&data_collection_enabled=true&device_id=7123&device_platform=web_pc&focus_state=true\
             &from_page=message&history_len=2&is_fullscreen=false&is_page_visible=true&itemId=9&odinId=42&os=windows\
             &priority_region=CO&region=CO&screen_height=1080&screen_width=1920&tz_name=America%2FBogota&user_is_login=true\
             &verifyFp=verify_x&webcast_language=es"
        );
        assert_eq!(s.ms_token(), "a%2Fb==");
        s.set_uid("7");
        assert!(s.web_query(&[]).contains("&odinId=7&"));
        assert!(s.unsigned_url("/x/", &[]).starts_with("https://www.tiktok.com/x/?WebIdLastTime="));
    }

    #[test]
    fn el_pais_es_el_de_la_cuenta() {
        lk_lang::place::pretend("CO", "America/Bogota", -18000);
        let s = session(&[]);
        assert_eq!((s.region().as_str(), s.servers()), ("CO", Servers::guess("CO", "")));
        s.set_servers(Servers { region: "FR".into(), ..Servers::guess("FR", "") }, 0);
        assert_eq!(s.region(), "FR");
        s.set_cookie(COUNTRY, "us");
        let query = s.web_query(&[]);
        assert!(query.contains("&priority_region=US&") && query.contains("&region=US&"));
        assert_eq!(s.servers().im_api, Servers::guess("FR", "").im_api);
        assert_eq!(session(&[(COUNTRY, "us")]).servers(), Servers::guess("US", ""));
    }

    fn with_page(answer: Option<Result<&'static str>>) -> (Arc<WebSession>, Arc<AtomicUsize>) {
        let (s, asked) = (Arc::new(session(&[])), Arc::new(AtomicUsize::new(0)));
        let n = asked.clone();
        s.set_transport(Arc::new(move |r| {
            assert_eq!((r.method, r.url.as_str()), ("GET", PAGE));
            n.fetch_add(1, Relaxed);
            let answer = answer.clone();
            Box::pin(async {
                match answer {
                    Some(r) => r.map(|b| Response { status: 200, body: b.into(), ..Default::default() }),
                    None => std::future::pending().await,
                }
            })
        }));
        (s, asked)
    }

    #[test]
    fn servidores_de_la_pagina() {
        const GOOD: &str = r#"<script id="__UNIVERSAL_DATA_FOR_REHYDRATION__">{"__DEFAULT_SCOPE__":{"webapp.app-context":{"region":"US"},
            "webapp.biz-context":{"domains":{"imApi":"https://im-api.tiktok.com","imFrontier":"wss://im-ws.tiktok.com/ws/v2"}}}}</script>"#;
        const EVIL: &str = r#"<script id="__UNIVERSAL_DATA_FOR_REHYDRATION__">{"__DEFAULT_SCOPE__":{"webapp.biz-context":
            {"domains":{"imApi":"https://tiktokw.us.evil.com","imFrontier":"wss://im-ws.tiktok.com/ws/v2"}}}}</script>"#;
        let ask = |answer| {
            let ((s, asked), saved) = (with_page(Some(answer)), Arc::new(AtomicUsize::new(0)));
            let one = || {
                let n = saved.clone();
                s.servers_ready(move |_| {
                    n.fetch_add(1, Relaxed);
                })
            };
            crate::rt().block_on(async { tokio::join!(one(), one(), one()) });
            assert_eq!(asked.load(Relaxed), 1);
            let end = std::time::Instant::now() + Duration::from_secs(20);
            while s.servers_due() && std::time::Instant::now() < end {
                std::thread::sleep(Duration::from_millis(5));
            }
            (saved.load(Relaxed), s)
        };
        let (saved, s) = ask(Ok(GOOD));
        assert!(saved == 1 && !s.servers_due() && s.servers_at().is_some());
        assert_eq!((s.servers().im_api.as_str(), s.region().as_str()), ("https://im-api.tiktok.com", "US"));
        for bad in [Ok(EVIL), Ok("<html>"), Ok(""), Err("sin red".to_string())] {
            let (saved, s) = ask(bad);
            assert!(saved == 0 && !s.servers_due() && s.servers_at().is_none());
            assert_eq!(s.servers(), s.guessed_servers());
        }
    }

    #[test]
    fn la_pagina_no_frena_a_nadie() {
        let ready = |s: &Arc<WebSession>| {
            let t = std::time::Instant::now();
            crate::rt().block_on(async { tokio::join!(s.servers_ready(|_| ()), s.servers_ready(|_| ()), s.servers_ready(|_| ())) });
            t.elapsed()
        };
        let (s, asked) = with_page(None);
        assert!(ready(&s) >= SERVERS_WAIT * 9 / 10);
        let past = *s.patience.get().unwrap();
        ready(&s);
        assert_eq!((asked.load(Relaxed), *s.patience.get().unwrap()), (1, past));

        let (s, _) = with_page(None);
        s.set_servers(Servers::guess("US", ""), 1);
        ready(&s);
        assert!(s.servers_due() && s.patience.get().is_none());
        assert_eq!(s.servers(), Servers::guess("US", ""));
    }

    #[test]
    fn sesion_guardada() {
        let s = session(&[("sessionid", "galleta"), ("msToken", "t")]);
        let back = WebSession::from_json(&s.to_json("alguien"));
        assert_eq!(
            (back.cookie_header(), back.name(), back.device_id(), back.verify_fp()),
            (s.cookie_header(), "alguien", "7123", "verify_x")
        );
        let file = std::env::temp_dir().join(format!("lk-net-{}.sesion", std::process::id()));
        lk_data::vault::save(&file, &s.to_json("alguien")).unwrap();
        assert_eq!(FileAccount::load(&file).unwrap().me().username, "alguien");
        lk_data::vault::remove(&file).unwrap();
        let r = Response { status: 200, set_cookies: vec!["sessionid=galleta".into()], ..Default::default() };
        assert_eq!(format!("{r:?}"), "Response(HTTP 200, 0 bytes)");
    }

    #[test]
    fn cookies_como_qt() {
        let s = session(&[("b", "2"), ("a", "1"), ("c", "3")]);
        assert_eq!(s.cookie_header(), "a=1; b=2; c=3");
        s.absorb_set_cookies(&[
            "a=9; Path=/; Domain=tiktok.com; Max-Age=100".into(),
            "b=; Path=/; Domain=.tiktok.com; Expires=Thu, 01 Jan 1970 00:00:00 GMT".into(),
            "z=1; Domain=ejemplo.com".into(),
            "w=1; Domain=webcast.tiktok.com".into(),
            "p=1; Path=/otra".into(),
        ]);
        assert_eq!(s.cookie_header(), "c=3; a=9");
    }

    #[test]
    fn token_que_ya_no_vale() {
        let s = Arc::new(session(&[("sessionid", "g"), ("msToken", "malo")]));
        let asked = Arc::new(parking_lot::Mutex::new(Vec::<String>::new()));
        let log = asked.clone();
        s.set_transport(Arc::new(move |r| {
            let token = r.url.split('&').find_map(|p| p.strip_prefix("msToken=")).unwrap().to_owned();
            assert_eq!(r.cookie.contains("msToken="), !token.is_empty());
            assert!(r.cookie.contains("sessionid=g"));
            log.lock().push(token.clone());
            let slow = r.url.contains("/lenta");
            let ok = token.starts_with("bueno") || token.is_empty() && !r.url.contains("/estricta");
            let next = if token.starts_with("malo") { "malo2" } else { "bueno" };
            let r = Response {
                status: 200,
                body: if ok { "{\"a\":1}" } else { "" }.into(),
                headers: vec![("x-ms-token".into(), next.into())],
                set_cookies: vec![format!("msToken={next}; Domain=tiktok.com; Path=/")],
            };
            Box::pin(async move {
                if slow {
                    tokio::time::sleep(Duration::from_millis(300)).await;
                }
                Ok(r)
            })
        }));
        crate::rt().block_on(async {
            assert!(s.signed_json("POST", "/publica", &[], SITE).await.is_err());
            assert_eq!(std::mem::take(&mut *asked.lock()), ["malo"]);
            let slow = s.signed_url("/lenta", &[]);
            let (late, now) =
                tokio::join!(s.request("GET", &slow, SITE, &[], Vec::new()), async { s.signed_json("GET", "/estricta", &[], SITE).await });
            assert!(late.is_ok() && now.is_ok());
            assert_eq!(std::mem::take(&mut *asked.lock()), ["malo2", "malo2", "", "bueno"]);
            assert_eq!(s.ms_token(), "bueno");
            assert!(s.signed_get("/otra", &[], SITE).await.is_ok());
            assert_eq!(*asked.lock(), ["bueno"]);
        });
    }

    #[test]
    fn la_pagina_va_antes_que_los_videos() {
        let run = |gives: bool, first: &[(&str, &str)]| {
            let s = Arc::new(session(first));
            let asked = Arc::new(parking_lot::Mutex::new(Vec::<(bool, bool)>::new()));
            let log = asked.clone();
            s.set_transport(Arc::new(move |r| {
                let page = r.url == PAGE;
                assert!(page || r.url.contains("&device_id=&") != r.url.contains("/api/otra/"));
                log.lock().push((page, r.cookie.contains("tt_chain_token=c")));
                let set_cookies = if page && gives { vec!["tt_chain_token=c; Domain=.tiktok.com; Path=/".into()] } else { Vec::new() };
                Box::pin(async { Ok(Response { status: 200, body: "{\"a\":1}".into(), set_cookies, ..Default::default() }) })
            }));
            crate::rt().block_on(async {
                s.signed_get("/api/otra/", &[], SITE).await.unwrap();
                let (a, b) = tokio::join!(
                    s.signed_get("/api/recommend/item_list/", &[], SITE),
                    s.signed_get("/api/following/item_list/", &[], SITE)
                );
                assert!(a.is_ok() && b.is_ok());
            });
            std::mem::take(&mut *asked.lock())
        };
        let login = [("sessionid", "g"), ("msToken", "t")];
        assert_eq!(run(true, &login), [(false, false), (true, false), (false, true), (false, true)]);
        assert_eq!(run(false, &login), [(false, false), (true, false), (false, false), (false, false)]);
        assert_eq!(run(true, &[("sessionid", "g"), ("msToken", "t"), (CHAIN, "c")]), [(false, true); 3]);
    }

    #[test]
    fn cookies_con_el_reloj_mal() {
        let s = session(&[]);
        s.set_transport(Arc::new(|_| {
            let headers = vec![("date".into(), "Wed, 01 Jan 2025 00:00:00 GMT".into())];
            let set_cookies = vec![
                "sessionid=nueva; Domain=.tiktok.com; Path=/; Expires=Mon, 30 Jun 2025 00:00:00 GMT".into(),
                "vieja=1; Domain=.tiktok.com; Path=/; Expires=Tue, 31 Dec 2024 00:00:00 GMT".into(),
            ];
            Box::pin(async { Ok(Response { status: 200, headers, set_cookies, ..Default::default() }) })
        }));
        crate::rt().block_on(s.request("GET", SITE, SITE, &[], Vec::new())).unwrap();
        assert_eq!(s.cookie_header(), "sessionid=nueva");
    }

    #[test]
    fn emoji_cortado() {
        let v = json_object(br#"{"a":"hola \ud83d","b":"\ud83d\ude00","c":"\\ud83d","d":"\u00f1"}"#);
        assert_eq!((&v["a"], &v["b"], &v["c"], &v["d"]), (&"hola \u{fffd}".into(), &"😀".into(), &"\\ud83d".into(), &"ñ".into()));
        assert_eq!(json_object(b"[1]"), Value::Object(Default::default()));
    }

    #[test]
    fn fechas() {
        assert_eq!(http_date("Thu, 01 Jan 1970 00:00:10 GMT"), Some(10));
        assert_eq!(http_date("Tue, 29-Feb-2028 12:00:00 GMT"), Some(1_835_438_400));
        assert_eq!(http_date("mañana"), None);
    }

    #[test]
    fn foto_cuadrada() {
        let path = std::env::temp_dir().join(format!("lk-net-{}.png", std::process::id()));
        image::RgbaImage::from_pixel(1500, 1200, image::Rgba([200, 10, 10, 255])).save(&path).unwrap();
        let jpeg = square_jpeg(&path).unwrap();
        std::fs::remove_file(&path).unwrap();
        let img = image::load_from_memory(&jpeg).unwrap();
        assert_eq!((img.width(), img.height()), (1080, 1080));
        assert!(square_jpeg(Path::new("no-existe.png")).is_none());
    }
}
