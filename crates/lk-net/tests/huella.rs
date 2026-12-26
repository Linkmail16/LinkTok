use lk_net::{Request, rt};
use std::io::{Read, Write};
use std::net::TcpListener;
use std::time::Duration;

fn pairs(list: &[(&str, &str)]) -> Vec<(String, String)> {
    list.iter().map(|(k, v)| (k.to_string(), v.to_string())).collect()
}

fn api_headers() -> Vec<(String, String)> {
    pairs(&[
        ("User-Agent", lk_net::USER_AGENT),
        ("Accept", "*/*"),
        ("Accept-Language", "es-US,es-419;q=0.9,es;q=0.8"),
        ("Referer", "https://www.tiktok.com/"),
        ("Sec-Fetch-Site", "same-origin"),
        ("Sec-Fetch-Mode", "cors"),
        ("Sec-Fetch-Dest", "empty"),
    ])
}

fn request(method: &'static str, url: String) -> Request {
    lk_net::allow_any_host();
    let timeout = Duration::from_secs(30);
    Request { method, url, headers: api_headers(), cookie: "a=1; b=2".into(), body: Vec::new(), timeout, progress: None }
}

fn server(answers: Vec<&'static str>) -> (u16, std::thread::JoinHandle<Vec<Vec<u8>>>) {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let port = listener.local_addr().unwrap().port();
    let thread = std::thread::spawn(move || {
        answers
            .into_iter()
            .map(|answer| {
                let (mut socket, _) = listener.accept().unwrap();
                let (mut data, mut buf) = (Vec::new(), [0; 65536]);
                loop {
                    let n = socket.read(&mut buf).unwrap();
                    data.extend(&buf[..n]);
                    let hello = data[0] == 22 && data.len() >= 5 + usize::from(u16::from_be_bytes([data[3], data[4]]));
                    let text = String::from_utf8_lossy(&data).to_lowercase();
                    let body = text.split_once("content-length: ").map_or(0, |(_, t)| t.split("\r\n").next().unwrap().parse().unwrap());
                    let whole = data[0] != 22 && data.windows(4).position(|w| w == b"\r\n\r\n").is_some_and(|i| data.len() >= i + 4 + body);
                    if n == 0 || hello || whole {
                        break;
                    }
                }
                socket.write_all(answer.as_bytes()).unwrap();
                data
            })
            .collect()
    });
    (port, thread)
}

fn hello(d: &[u8]) -> (Vec<u16>, Vec<u16>, Vec<u8>, Vec<u8>) {
    let u16_at = |i: usize| u16::from_be_bytes([d[i], d[i + 1]]);
    let grease = |n: &u16| n & 0x0f0f == 0x0a0a;
    let mut i = 44 + usize::from(d[43]);
    let n = usize::from(u16_at(i));
    let ciphers = (i + 2..i + 2 + n).step_by(2).map(u16_at).filter(|c| !grease(c)).collect();
    i += 2 + n;
    i += 1 + usize::from(d[i]) + 2;
    let (mut kinds, mut alpn, mut sigs) = (Vec::new(), Vec::new(), Vec::new());
    while i < d.len() {
        let (kind, len) = (u16_at(i), usize::from(u16_at(i + 2)));
        let value = &d[i + 4..i + 4 + len];
        match kind {
            16 => alpn = value[2..].to_vec(),
            13 => sigs = value[2..].to_vec(),
            _ => {}
        }
        kinds.push(kind);
        i += 4 + len;
    }
    assert!(grease(&kinds[0]) && grease(kinds.last().unwrap()), "GREASE al principio y al final");
    kinds.retain(|k| !grease(k));
    kinds.sort_unstable();
    (ciphers, kinds, alpn, sigs)
}

const CIPHERS: [u16; 15] = [0x1301, 0x1302, 0x1303, 0xc02b, 0xc02f, 0xc02c, 0xc030, 0xcca9, 0xcca8, 0xc013, 0xc014, 0x9c, 0x9d, 0x2f, 0x35];
const SIGS: [u8; 22] = [9, 4, 9, 5, 9, 6, 4, 3, 8, 4, 4, 1, 5, 3, 8, 5, 5, 1, 8, 6, 6, 1];

#[test]
fn saludo_tls() {
    let (port, seen) = server(vec!["", ""]);
    rt().block_on(async {
        assert!(lk_net::send(request("POST", format!("https://localhost:{port}/"))).await.is_err());
        assert!(lk_net::ws_connect(&format!("wss://127.0.0.1:{port}/ws"), &[], "").await.is_err());
    });
    let seen = seen.join().unwrap();
    let mut kinds = vec![0, 5, 10, 11, 13, 16, 18, 23, 27, 35, 43, 45, 51, 17613, 65037, 65281];
    assert_eq!(hello(&seen[0]), (CIPHERS.to_vec(), kinds.clone(), b"\x02h2\x08http/1.1".to_vec(), SIGS.to_vec()));
    kinds.retain(|k| ![0, 17613].contains(k));
    assert_eq!(hello(&seen[1]), (CIPHERS.to_vec(), kinds, b"\x08http/1.1".to_vec(), SIGS.to_vec()));
}

#[test]
fn peticiones_http1_y_redirecciones() {
    let (port, seen) = server(vec![
        "HTTP/1.1 302 Found\r\nLocation: /otra?x=1\r\nSet-Cookie: uno=1\r\nContent-Length: 0\r\nConnection: close\r\n\r\n",
        "HTTP/1.1 200 OK\r\nSet-Cookie: dos=2\r\nContent-Length: 2\r\nConnection: close\r\n\r\n{}",
    ]);
    let mut post = request("POST", format!("http://127.0.0.1:{port}/x?a=%2F&b=="));
    post.body = b"hola=1".to_vec();
    let r = rt().block_on(lk_net::send(post)).unwrap();
    assert_eq!((r.status, &r.body[..], r.set_cookies), (200, &b"{}"[..], vec!["uno=1".to_string(), "dos=2".to_string()]));
    let seen: Vec<String> = seen.join().unwrap().into_iter().map(|d| String::from_utf8(d).unwrap()).collect();
    let common = format!(
        "Host: 127.0.0.1:{port}\r\nCookie: a=1; b=2\r\n\
         sec-ch-ua: \"Not;A=Brand\";v=\"8\", \"Chromium\";v=\"150\", \"Google Chrome\";v=\"150\"\r\n\
         sec-ch-ua-mobile: ?0\r\nsec-ch-ua-platform: \"Windows\"\r\nUpgrade-Insecure-Requests: 1\r\nUser-Agent: {}\r\nAccept: */*\r\n\
         Sec-Fetch-Site: same-origin\r\nSec-Fetch-Mode: cors\r\nSec-Fetch-User: ?1\r\nSec-Fetch-Dest: empty\r\n\
         Accept-Encoding: gzip, deflate, br, zstd\r\nAccept-Language: es-US,es-419;q=0.9,es;q=0.8\r\n",
        lk_net::USER_AGENT
    );
    assert!(seen[0].starts_with(&format!("POST /x?a=%2F&b== HTTP/1.1\r\n{common}")), "{}", seen[0]);
    assert!(seen[0].to_lowercase().contains("\r\ncontent-length: 6\r\n"), "{}", seen[0]);
    assert!(seen[1].starts_with(&format!("GET /otra?x=1 HTTP/1.1\r\n{common}")), "{}", seen[1]);
}

#[test]
fn saludo_websocket() {
    let (port, seen) = server(vec!["HTTP/1.1 403 Forbidden\r\nContent-Length: 0\r\nConnection: close\r\n\r\n"]);
    lk_net::allow_any_host();
    let headers = pairs(&[("User-Agent", "yo"), ("Origin", "https://www.tiktok.com"), ("Sec-WebSocket-Protocol", "binary, base64, pbbp2")]);
    let error = rt().block_on(lk_net::ws_connect(&format!("ws://127.0.0.1:{port}/ws/v2?a=1"), &headers, "a=1; b=2")).err().unwrap();
    assert_eq!(error, "El servidor no aceptó la conexión (HTTP 403)");
    let text = String::from_utf8(seen.join().unwrap().remove(0)).unwrap();
    let key = text.split("Sec-WebSocket-Key: ").nth(1).and_then(|t| t.split("\r\n").next()).unwrap();
    assert_eq!(
        text,
        format!(
            "GET /ws/v2?a=1 HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\nUpgrade: websocket\r\nSec-WebSocket-Version: 13\r\n\
             Sec-WebSocket-Key: {key}\r\nCookie: a=1; b=2\r\nUser-Agent: yo\r\nOrigin: https://www.tiktok.com\r\n\
             Sec-WebSocket-Protocol: binary, base64, pbbp2\r\nConnection: Upgrade\r\n\r\n"
        )
    );
}

#[test]
fn websocket_ida_y_vuelta() {
    use futures_util::{SinkExt, StreamExt};
    use lk_net::WsMessage;
    use tokio_tungstenite::tungstenite::Message;
    rt().block_on(async {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let port = listener.local_addr().unwrap().port();
        let server = tokio::spawn(async move {
            let mut ws = tokio_tungstenite::accept_async(listener.accept().await.unwrap().0).await.unwrap();
            let mut closed = false;
            while let Some(Ok(m)) = ws.next().await {
                closed |= m.is_close();
                if m.is_text() || m.is_binary() {
                    ws.send(Message::Ping("x".into())).await.unwrap();
                    ws.send(m).await.unwrap();
                }
            }
            closed
        });
        let headers = pairs(&[("Sec-WebSocket-Protocol", "pbbp2")]);
        let (tx, mut rx) = lk_net::ws_connect(&format!("ws://127.0.0.1:{port}/"), &headers, "").await.unwrap();
        let big = vec![7u8; 300_000];
        tx.0.send(WsMessage::Text("hola".into())).unwrap_or_else(|_| panic!());
        tx.0.send(WsMessage::Binary(big.clone().into())).unwrap_or_else(|_| panic!());
        assert!(matches!(rx.0.recv().await, Some(Ok(WsMessage::Text(t))) if t == "hola"));
        assert!(matches!(rx.0.recv().await, Some(Ok(WsMessage::Binary(b))) if b[..] == big[..]));
        drop(tx);
        assert!(rx.0.recv().await.is_none());
        assert!(server.await.unwrap(), "se despide con un Close");
    });
}

#[test]
fn avance_y_tiempo_limite() {
    let (port, seen) = server(vec!["HTTP/1.1 200 OK\r\nContent-Length: 0\r\nConnection: close\r\n\r\n"]);
    let steps = std::sync::Arc::new(std::sync::Mutex::new(Vec::new()));
    let mut post = request("POST", format!("http://127.0.0.1:{port}/"));
    post.body = vec![1; 150_000];
    let log = steps.clone();
    post.progress = Some(std::sync::Arc::new(move |done, total| log.lock().unwrap().push((done, total))));
    let _ = rt().block_on(lk_net::send(post));
    assert_eq!(*steps.lock().unwrap(), [(65536, 150_000), (131_072, 150_000), (150_000, 150_000)]);
    assert!(String::from_utf8_lossy(&seen.join().unwrap()[0]).to_lowercase().contains("content-length: 150000"));

    let mute = TcpListener::bind("127.0.0.1:0").unwrap();
    let mut get = request("GET", format!("http://{}/", mute.local_addr().unwrap()));
    get.timeout = Duration::from_millis(300);
    assert_eq!(rt().block_on(lk_net::send(get)).unwrap_err(), "TikTok no respondió");
}

#[test]
fn una_respuesta_enorme_no_se_lee() {
    let (port, _seen) = server(vec!["HTTP/1.1 200 OK\r\nContent-Length: 99999999999\r\n\r\nhola"]);
    let r = rt().block_on(lk_net::send(request("GET", format!("http://127.0.0.1:{port}/"))));
    assert_eq!(r.unwrap_err(), "La respuesta es demasiado grande");
}

#[test]
#[ignore = "usa la red"]
fn huella_desde_fuera() {
    let r = rt().block_on(lk_net::send(request("GET", "https://tls.peet.ws/api/all".into()))).unwrap();
    let v: serde_json::Value = serde_json::from_slice(&r.body).unwrap();
    println!("ja3 {}\nja4 {}\nh2 {}", v["tls"]["ja3"], v["tls"]["ja4"], v["http2"]["akamai_fingerprint"]);
    println!("peetprint {}\n{:#}", v["tls"]["peetprint_hash"], v["http2"]["sent_frames"]);
    assert_eq!(v["tls"]["ja4"], "t13d1516h2_8daaf6152771_806a8c22fdea");
    assert_eq!(v["tls"]["peetprint_hash"], "67c3e9111bed9e7f03d2f21d6d88994b");
    assert_eq!(v["http2"]["akamai_fingerprint"], "1:65536;2:0;4:6291456;6:262144|15663105|0|m,a,s,p");
    let frame = &v["http2"]["sent_frames"][2];
    let ua = format!("user-agent: {}", lk_net::USER_AGENT);
    let expected = [
        ":method: GET",
        ":authority: tls.peet.ws",
        ":scheme: https",
        ":path: /api/all",
        "cookie: a=1",
        "cookie: b=2",
        "sec-ch-ua: \"Not;A=Brand\";v=\"8\", \"Chromium\";v=\"150\", \"Google Chrome\";v=\"150\"",
        "sec-ch-ua-mobile: ?0",
        "sec-ch-ua-platform: \"Windows\"",
        "upgrade-insecure-requests: 1",
        &ua,
        "accept: */*",
        "sec-fetch-site: same-origin",
        "sec-fetch-mode: cors",
        "sec-fetch-user: ?1",
        "sec-fetch-dest: empty",
        "accept-encoding: gzip, deflate, br, zstd",
        "accept-language: es-US,es-419;q=0.9,es;q=0.8",
        "priority: u=0, i",
        "referer: https://www.tiktok.com/",
    ];
    assert_eq!(frame["headers"], serde_json::json!(expected));
    assert_eq!(frame["priority"], serde_json::json!({"weight": 256, "depends_on": 0, "exclusive": 1}));

    let mut post = request("POST", "https://tls.peet.ws/api/all".into());
    post.headers.extend(pairs(&[
        ("Origin", "https://www.tiktok.com"),
        ("Content-Type", "application/x-www-form-urlencoded"),
        ("tt-csrf-token", "x"),
    ]));
    for (body, length) in [("hola=1", "content-length: 6"), ("", "content-length: 0")] {
        post.body = body.into();
        let r = rt().block_on(lk_net::send(post.clone())).unwrap();
        let v: serde_json::Value = serde_json::from_slice(&r.body).unwrap();
        let frames = v["http2"]["sent_frames"].as_array().unwrap();
        let headers = frames.iter().rfind(|f| f["frame_type"] == "HEADERS").unwrap()["headers"].as_array().unwrap();
        let end = [
            "referer: https://www.tiktok.com/",
            "origin: https://www.tiktok.com",
            "content-type: application/x-www-form-urlencoded",
            "tt-csrf-token: x",
            length,
        ];
        assert_eq!(headers[expected.len() - 1..], end);
    }
}
