use crate::crypto::md5_hex;
use crate::json::{Js, parse as json};
use crate::pb::{Fields, Pb};
use crate::util::now_ms;
use lk_net::{Account, Progress, Request, sign};
use std::time::Duration;

fn language() -> (&'static str, &'static str) {
    ("Accept-Language", lk_lang::accept_language())
}

fn browser(a: &dyn Account) -> Vec<(&'static str, String)> {
    let ua = a.user_agent();
    let fixed = |list: &[(&'static str, &str)]| list.iter().map(|(k, v)| (*k, (*v).to_owned())).collect::<Vec<_>>();
    let mut v = fixed(&[("aid", "1988"), ("app_name", "tiktok_web"), ("channel", "web"), ("device_platform", "web_pc")]);
    v.push(("device_id", a.device_id()));
    let region = a.region();
    v.extend(fixed(&[
        ("region", &region),
        ("priority_region", &region),
        ("os", "windows"),
        ("referer", "https://www.tiktok.com/messages"),
        ("root_referer", ""),
        ("cookie_enabled", "true"),
        ("screen_width", "1920"),
        ("screen_height", "1080"),
        ("browser_language", lk_lang::browser()),
        ("browser_platform", "Win32"),
        ("browser_name", "Mozilla"),
    ]));
    v.push(("browser_version", ua.get(8..).unwrap_or_default().to_owned()));
    v.push(("browser_online", "true".into()));
    v.push(("verifyFp", a.verify_fp()));
    v.extend(fixed(&[
        ("app_language", lk_lang::server()),
        ("webcast_language", lk_lang::server()),
        ("tz_name", lk_lang::place::time_zone()),
        ("is_page_visible", "true"),
        ("focus_state", "true"),
        ("is_fullscreen", "false"),
        ("history_len", "3"),
        ("user_is_login", "true"),
        ("data_collection_enabled", "true"),
        ("from_appID", "1988"),
        ("locale", lk_lang::server()),
    ]));
    v.push(("user_agent", ua));
    v.push(("Web-Sdk-Ms-Token", a.cookie("msToken")));
    v
}

pub(crate) fn request_body(a: &dyn Account, cmd: i32, seq: i32, inbox: i32, body_field: i32, inner: &[u8], ticket_guard: bool) -> Vec<u8> {
    let mut r = Pb::new()
        .varint(1, cmd as u64)
        .varint(2, seq as u64)
        .str(3, "1.8.5")
        .str(4, "")
        .varint(5, 3)
        .varint(6, inbox as u64)
        .str(7, "feffaa1:master")
        .bytes(8, Pb::new().bytes(body_field as u32, inner))
        .str(9, &a.device_id())
        .str(11, "web");
    for (k, v) in browser(a) {
        r = r.kv(15, k, &v);
    }
    if ticket_guard {
        for (k, v) in [("public-key", ""), ("client-data", ""), ("version", "2"), ("iteration-version", "0"), ("web-version", "1")] {
            r = r.kv(15, &format!("tt-ticket-guard-{k}"), v);
        }
    }
    r.varint(18, 1).0
}

pub(crate) fn ws_frame(a: &dyn Account, seq: i32, request: &[u8], signed: bool) -> Vec<u8> {
    let head = Pb::new().varint(1, seq as u64).varint(2, now_ms() as u64).varint(3, 5).varint(4, 1);
    let tail = Pb::new().str(7, "pb").bytes(8, request);
    let mut frame = head.clone();
    if signed {
        let mut stub = [&head.0[..], &tail.0[..tail.0.len().min(16)]].concat();
        stub.truncate(16);
        frame = frame.kv(5, "X-Bogus", &sign::sign_ws(&stub));
    }
    for (k, v) in browser(a) {
        frame = frame.kv(5, k, &v);
    }
    frame.raw(tail).0
}

pub(crate) fn im_request(a: &dyn Account, path: &str, body: Vec<u8>) -> Request {
    let mut r = get(a, format!("{}{path}", a.servers().im_api), &[]);
    r.method = "POST";
    r.body = body;
    r.headers = headers(&[
        ("Content-Type", "application/x-protobuf"),
        ("Accept", "application/x-protobuf"),
        language(),
        ("Origin", "https://www.tiktok.com"),
        ("Referer", "https://www.tiktok.com/"),
        ("User-Agent", &a.user_agent()),
        ("Sec-Fetch-Site", "same-site"),
        ("Sec-Fetch-Mode", "cors"),
        ("Sec-Fetch-Dest", "empty"),
    ]);
    r
}

pub(crate) fn headers(list: &[(&str, &str)]) -> Vec<(String, String)> {
    list.iter().map(|(k, v)| ((*k).to_owned(), (*v).to_owned())).collect()
}

fn get(a: &dyn Account, url: String, list: &[(&str, &str)]) -> Request {
    Request {
        method: "GET",
        url,
        headers: headers(list),
        cookie: a.cookie_header(),
        body: Vec::new(),
        timeout: Duration::from_secs(30),
        progress: None,
    }
}

pub(crate) fn profiles_request(a: &dyn Account, uids: &[String]) -> Request {
    let ids = serde_json::to_string(uids).unwrap_or_default();
    get(
        a,
        format!("https://www.tiktok.com/tiktok/v1/im/user/profile/?aid=1988&user_ids={}", crate::crypto::percent(&ids)),
        &[
            ("Accept", "*/*"),
            language(),
            ("Referer", "https://www.tiktok.com/messages"),
            ("User-Agent", &a.user_agent()),
            ("Sec-Fetch-Site", "same-origin"),
            ("Sec-Fetch-Mode", "cors"),
            ("Sec-Fetch-Dest", "empty"),
        ],
    )
}

pub(crate) fn media_request(a: &dyn Account, url: &str, uid: &str, progress: Option<Progress>) -> Request {
    let mut r = get(
        a,
        url.to_owned(),
        &[
            ("User-Agent", &a.user_agent()),
            ("Accept", "*/*"),
            language(),
            ("Origin", "https://www.tiktok.com"),
            ("Referer", "https://www.tiktok.com/"),
            ("Sec-Fetch-Site", "same-site"),
            ("Sec-Fetch-Mode", "cors"),
            ("Sec-Fetch-Dest", "empty"),
            ("X-User", &md5_hex(uid)),
            ("mint-token", "8a8a1162ec959995aa156772a5ce52b3"),
        ],
    );
    if !is_tiktok(url) {
        r.cookie.clear();
    }
    r.timeout = Duration::from_secs(300);
    r.progress = progress;
    r
}

fn is_tiktok(url: &str) -> bool {
    url::Url::parse(url).is_ok_and(|u| {
        let ours = |h: &str| {
            ["tiktok.com", "tiktokv.com"].iter().any(|d| h.strip_suffix(d).is_some_and(|sub| sub.is_empty() || sub.ends_with('.')))
        };
        u.scheme() == "https" && u.host_str().is_some_and(ours)
    })
}

pub(crate) fn alive_request(a: &dyn Account, rooms: &[String]) -> Request {
    let mut r = get(
        a,
        format!("{}/webcast/room/check_alive/?aid=1988&room_ids={}", a.servers().webcast, rooms.join(",")),
        &[("Accept", "application/json"), ("Referer", "https://www.tiktok.com/"), ("User-Agent", &a.user_agent())],
    );
    r.cookie.clear();
    r
}

pub(crate) fn ws_target(a: &dyn Account) -> (String, Vec<(String, String)>, String) {
    let did = a.device_id();
    let key = md5_hex(&format!("9e1bd35ec9db7b8d846de66ed140b1ad9{did}f8a69f1719916z"));
    (
        format!("{}?aid=1459&fpid=9&access_key={key}&device_platform=web&device_id={did}", a.servers().im_ws),
        headers(&[
            ("User-Agent", &a.user_agent()),
            ("Origin", "https://www.tiktok.com"),
            language(),
            ("Cache-Control", "no-cache"),
            ("Pragma", "no-cache"),
            ("Sec-WebSocket-Protocol", "binary, base64, pbbp2"),
        ]),
        a.cookie_header(),
    )
}

pub(crate) fn refusal(body: &[u8], st: i32, code: i32, msg: i32) -> Result<(), String> {
    let r = Fields::parse(body);
    if r.varint(st) == 0 && r.varint(code) == 0 {
        return Ok(());
    }
    let raw = r.bytes(msg);
    let why = json(raw)["status_msg"].text();
    if !why.is_empty() {
        return Err(why);
    }
    if !raw.is_empty() && raw[0] != b'{' {
        return Err(crate::pb::utf8(raw));
    }
    let n = if r.varint(code) != 0 { r.varint(code) } else { r.varint(st) };
    Err(lk_lang::tr!("TikTok no aceptó el cambio (código %1)", n))
}

#[cfg(test)]
mod tests {
    #[test]
    fn la_sesion_solo_a_tiktok() {
        assert!(
            super::is_tiktok("https://p0-tiktok-dm-private-sg.tiktok.com/x?a=1") && super::is_tiktok("https://api16-core.tiktokv.com/x")
        );
        for bad in
            ["http://a.tiktok.com/", "https://eviltiktokv.com/", "https://tiktok.com.evil.net/", "https://evil.net/?tiktok.com", "nada"]
        {
            assert!(!super::is_tiktok(bad), "{bad}");
        }
    }
}
