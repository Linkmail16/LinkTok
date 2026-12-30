use crate::chrome::{self, Pairs};
use crate::link::{Failure, Kind, RETRIES, WAIT, patient, vary};
use crate::{Download, Request, Response, Result, WsMessage, WsReceiver, WsSender};
use bytes::Bytes;
use futures_util::{SinkExt, StreamExt};
use std::sync::OnceLock;
use std::time::Duration;
use tokio::sync::mpsc;
use tokio::time::{sleep, timeout};
use tokio_tungstenite::tungstenite::{self, Message};
use url::Url;

const MAX_REDIRECTS: usize = 30;
const WS_SEND_TIMEOUT: Duration = Duration::from_secs(5);
const WS_OPEN_TIMEOUT: Duration = Duration::from_secs(30);
const MAX_BODY: u64 = 512 << 20;
const STALL: Duration = Duration::from_secs(60);

pub fn rt() -> &'static tokio::runtime::Runtime {
    static RT: OnceLock<tokio::runtime::Runtime> = OnceLock::new();
    RT.get_or_init(|| {
        tokio::runtime::Builder::new_multi_thread()
            .worker_threads(3)
            .max_blocking_threads(16)
            .thread_keep_alive(Duration::from_secs(10))
            .thread_stack_size(1024 * 1024)
            .thread_name("lk-net")
            .enable_all()
            .build()
            .expect("runtime de tokio")
    })
}

fn slow() -> &'static str {
    lk_lang::tr!("TikTok no respondió")
}

pub(crate) fn failure(e: wreq::Error) -> Failure {
    let kind = if e.is_timeout() {
        Kind::Slow
    } else if e.is_builder() || e.is_tls() {
        Kind::Final
    } else if e.is_dns() || e.is_connect() {
        Kind::Offline
    } else {
        Kind::Cut
    };
    Failure { message: message(e), kind }
}

fn message(e: wreq::Error) -> String {
    let e = e.without_uri();
    if e.is_timeout() {
        return slow().into();
    }
    let mut cause: &dyn std::error::Error = &e;
    while let Some(next) = cause.source() {
        cause = next;
    }
    log::warn!("error de red: {cause}");
    if cause.to_string().contains("CERTIFICATE_VERIFY_FAILED") {
        return lk_lang::tr!("No se pudo crear una conexión segura: revisa la fecha y la hora del equipo y el antivirus").into();
    }
    if e.is_dns() || e.is_connection_reset() || (e.is_connect() && !e.is_tls()) {
        lk_lang::tr!("Sin conexión a internet").into()
    } else {
        slow().into()
    }
}

fn plain(headers: &wreq::header::HeaderMap) -> impl Iterator<Item = (String, String)> {
    headers.iter().map(|(k, v)| (k.as_str().into(), String::from_utf8_lossy(v.as_bytes()).into_owned()))
}

pub(crate) fn may_see_cookies(url: &Url) -> bool {
    #[cfg(debug_assertions)]
    if ANY_HOST.load(std::sync::atomic::Ordering::Relaxed) {
        return true;
    }
    is_tiktok(url)
}

#[cfg(debug_assertions)]
static ANY_HOST: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
#[cfg(debug_assertions)]
#[doc(hidden)]
pub fn allow_any_host() {
    ANY_HOST.store(true, std::sync::atomic::Ordering::Relaxed);
}

pub(crate) fn is_tiktok(url: &Url) -> bool {
    let ours =
        |h: &str| ["tiktok.com", "tiktokv.com"].iter().any(|d| h.strip_suffix(d).is_some_and(|sub| sub.is_empty() || sub.ends_with('.')));
    url.scheme() == "https" && url.host_str().is_some_and(ours)
}

async fn follow(
    client: &wreq::Client,
    method: &str,
    url: &str,
    headers: &Pairs,
    cookie: &str,
    body: impl Fn() -> Option<wreq::Body>,
) -> std::result::Result<(wreq::Response, Pairs), Failure> {
    let mut method = wreq::Method::from_bytes(method.as_bytes()).map_err(|_| "Método inválido".to_string())?;
    let mut at = Url::parse(url).map_err(|_| "Dirección inválida".to_string())?;
    let (mut url, mut with_body, mut seen) = (url.to_string(), true, Vec::new());
    for _ in 0..=MAX_REDIRECTS {
        let cookie = if may_see_cookies(&at) { cookie } else { "" };
        let mut request = chrome::apply(client.request(method.clone(), url.as_str()), headers, cookie)?;
        if let Some(body) = with_body.then(&body).flatten() {
            request = request.body(body);
        } else if method == wreq::Method::POST {
            request = request.header("content-length", "0");
        }
        let response = request.send().await.map_err(failure)?;
        let trusted = may_see_cookies(&at) || at.scheme() == "https" && at.host_str().is_some_and(crate::servers::our_host);
        seen.extend(plain(response.headers()).filter(|(k, _)| trusted || !matches!(k.as_str(), "set-cookie" | "x-ms-token")));
        let status = response.status().as_u16();
        let next = response.headers().get("location").and_then(|l| std::str::from_utf8(l.as_bytes()).ok());
        let (301 | 302 | 303 | 307 | 308, Some(next)) = (status, next) else { return Ok((response, seen)) };
        at = at.join(next).map_err(|_| "Redirección inválida".to_string())?;
        if !matches!(at.scheme(), "http" | "https") {
            return Err("Redirección inválida".to_string().into());
        }
        if status == 303 && method != wreq::Method::HEAD || matches!(status, 301 | 302) && method == wreq::Method::POST {
            method = wreq::Method::GET;
            with_body = false;
        }
        url = at.to_string();
    }
    Err("Demasiadas redirecciones".to_string().into())
}

pub async fn redirect_of(url: &str) -> Result<Option<String>> {
    patient(url, Duration::from_secs(10), &mut { RETRIES }, slow(), || async {
        let request = chrome::apply(chrome::h2().request(wreq::Method::HEAD, url), &chrome::page_headers(), "")?;
        let r = request.send().await.map_err(failure)?;
        let to = r.headers().get("location").and_then(|l| std::str::from_utf8(l.as_bytes()).ok());
        Ok(to.filter(|_| r.status().is_redirection()).map(Into::into))
    })
    .await
}

pub async fn send(request: Request) -> Result<Response> {
    let reads = matches!(request.method, "GET" | "HEAD");
    attempt(request, reads).await
}

pub async fn send_read(request: Request) -> Result<Response> {
    attempt(request, true).await
}

async fn attempt(request: Request, reads: bool) -> Result<Response> {
    let mut left = RETRIES;
    loop {
        let mut tries = if reads { left } else { 0 };
        let r = patient(&request.url, request.timeout, &mut tries, slow(), || perform(request.clone())).await?;
        if reads {
            left = tries;
        }
        let captcha = ["x-vc-bdturing-parameters", "bdturing-verify"].iter().any(|h| !r.header(h).is_empty());
        if left == 0 || !busy(r.status, reads) || captcha {
            return Ok(r);
        }
        left -= 1;
        log::warn!("HTTP {}: otro intento", r.status);
        sleep(vary(WAIT)).await;
    }
}

fn busy(status: u16, reads: bool) -> bool {
    status == 429 || reads && matches!(status, 500 | 502 | 503 | 504)
}

async fn perform(request: Request) -> std::result::Result<Response, Failure> {
    let Request { method, url, headers, cookie, body, progress, .. } = request;
    let mut headers = chrome::merge(chrome::page_headers(), &headers);
    if method == "POST" && !headers.iter().any(|(k, _)| k.eq_ignore_ascii_case("content-type")) {
        headers.push(("Content-Type".into(), "application/x-www-form-urlencoded".into()));
    }
    let body = Bytes::from(if method == "POST" { body } else { Vec::new() });
    let up = progress.clone().filter(|_| !body.is_empty());
    let down = progress.filter(|_| body.is_empty());
    let make = || {
        (!body.is_empty()).then(|| match &up {
            None => body.clone().into(),
            Some(progress) => wreq::Body::wrap(Upload { left: body.clone(), total: body.len() as u64, progress: progress.clone() }),
        })
    };
    let (response, headers) = follow(&chrome::h2(), method, &url, &headers, &cookie, make).await?;
    let status = response.status().as_u16();
    let total = response.content_length().unwrap_or(0);
    let too_big = || Failure::from("La respuesta es demasiado grande".to_string());
    if total > MAX_BODY {
        return Err(too_big());
    }
    let mut stream = response.bytes_stream();
    let mut data = Vec::with_capacity(total.min(8 << 20) as usize);
    while let Some(chunk) = stream.next().await {
        data.extend_from_slice(&chunk.map_err(failure)?);
        if data.len() as u64 > MAX_BODY {
            return Err(too_big());
        }
        if let Some(progress) = &down {
            progress(data.len() as u64, total);
        }
    }
    let set_cookies = headers.iter().filter(|(k, _)| k == "set-cookie").map(|(_, v)| v.clone()).collect();
    Ok(Response { status, body: data.into(), headers, set_cookies })
}

struct Upload {
    left: Bytes,
    total: u64,
    progress: crate::Progress,
}

impl http_body::Body for Upload {
    type Data = Bytes;
    type Error = std::convert::Infallible;

    fn poll_frame(
        mut self: std::pin::Pin<&mut Self>,
        _: &mut std::task::Context<'_>,
    ) -> std::task::Poll<Option<std::result::Result<http_body::Frame<Bytes>, Self::Error>>> {
        if self.left.is_empty() {
            return std::task::Poll::Ready(None);
        }
        let n = self.left.len().min(64 * 1024);
        let part = self.left.split_to(n);
        (self.progress)(self.total - self.left.len() as u64, self.total);
        std::task::Poll::Ready(Some(Ok(http_body::Frame::data(part))))
    }

    fn is_end_stream(&self) -> bool {
        self.left.is_empty()
    }

    fn size_hint(&self) -> http_body::SizeHint {
        http_body::SizeHint::with_exact(self.left.len() as u64)
    }
}

pub async fn download(url: &str, headers: &[(String, String)], cookie: &str) -> Result<Download> {
    let has = |name: &str, value: &str| {
        headers.iter().any(|(k, v)| k.eq_ignore_ascii_case(name) && (value.is_empty() || v.eq_ignore_ascii_case(value)))
    };
    let video = has("range", "") || has("sec-fetch-dest", "video") || has("sec-fetch-dest", "audio");
    let merged = chrome::merge(chrome::media_headers(video), headers);
    let client = if video { chrome::h1() } else { chrome::h2() };
    let mut left = RETRIES;
    let (response, status) = loop {
        let (r, _) = patient(url, STALL, &mut left, slow(), || follow(&client, "GET", url, &merged, cookie, || None)).await?;
        let status = r.status().as_u16();
        if left == 0 || !busy(status, true) {
            break (r, status);
        }
        left -= 1;
        sleep(vary(WAIT)).await;
    };
    let headers = plain(response.headers()).collect();
    let (tx, chunks) = mpsc::channel(8);
    tokio::spawn(async move {
        let mut stream = response.bytes_stream();
        loop {
            let next = tokio::select! {
                next = timeout(STALL, stream.next()) => next,
                () = tx.closed() => return,
            };
            let part = match next {
                Ok(None) => return,
                Ok(Some(part)) => part.map_err(message),
                Err(_) => Err("La descarga se quedó sin datos".into()),
            };
            let failed = part.is_err();
            if tx.send(part).await.is_err() || failed {
                return;
            }
        }
    });
    Ok(Download { status, headers, chunks })
}

pub async fn ws_connect(url: &str, headers: &[(String, String)], cookie: &str) -> Result<(WsSender, WsReceiver)> {
    let socket = patient(url, WS_OPEN_TIMEOUT, &mut 0, slow(), || ws_open(url, headers, cookie)).await?;
    let (out_tx, mut out_rx) = mpsc::unbounded_channel::<WsMessage>();
    let (in_tx, in_rx) = mpsc::channel(64);
    let (mut sink, mut stream) = socket.split();
    tokio::spawn(async move {
        let write = async {
            while let Some(message) = out_rx.recv().await {
                let message = match message {
                    WsMessage::Text(t) => Message::text(t),
                    WsMessage::Binary(b) => Message::binary(b),
                };
                match timeout(WS_SEND_TIMEOUT, sink.send(message)).await {
                    Ok(Ok(())) => {}
                    Ok(Err(e)) => return Some(ws_message(e)),
                    Err(_) => return Some("envío bloqueado".to_string()),
                }
            }
            let _ = timeout(Duration::from_secs(1), sink.close()).await;
            None
        };
        let read = async {
            loop {
                let message = match stream.next().await {
                    Some(Ok(Message::Text(t))) => WsMessage::Text(t.as_str().into()),
                    Some(Ok(Message::Binary(b))) => WsMessage::Binary(b),
                    Some(Ok(Message::Close(_))) => return Some("el servidor cerró la conexión".to_string()),
                    Some(Ok(_)) => continue,
                    Some(Err(e)) => return Some(ws_message(e)),
                    None => return Some("conexión cerrada".to_string()),
                };
                if in_tx.send(Ok(message)).await.is_err() {
                    return None;
                }
            }
        };
        let reason = tokio::select! {
            r = write => r,
            r = read => r,
            () = in_tx.closed() => None,
        };
        crate::guard::doubt();
        if let Some(reason) = reason {
            let _ = in_tx.send(Err(reason)).await;
        }
    });
    Ok((WsSender(out_tx), WsReceiver(in_rx)))
}

fn ws_message(e: tungstenite::Error) -> String {
    match e {
        tungstenite::Error::ConnectionClosed | tungstenite::Error::AlreadyClosed => "conexión cerrada".into(),
        tungstenite::Error::Io(_) | tungstenite::Error::Protocol(tungstenite::error::ProtocolError::ResetWithoutClosingHandshake) => {
            "Se cortó la conexión".into()
        }
        other => format!("Error de red: {other}"),
    }
}

type Socket = tokio_tungstenite::WebSocketStream<wreq::Upgraded>;

async fn ws_open(url: &str, headers: &[(String, String)], cookie: &str) -> std::result::Result<Socket, Failure> {
    use tungstenite::handshake::{client::generate_key, derive_accept_key};
    let url = match url.split_once("://") {
        Some(("wss", rest)) => format!("https://{rest}"),
        Some(("ws", rest)) => format!("http://{rest}"),
        _ => return Err("Dirección inválida".to_string().into()),
    };
    let cookie = if Url::parse(&url).is_ok_and(|u| may_see_cookies(&u)) { cookie } else { "" };
    let key = generate_key();
    let mut all = chrome::merge(Vec::new(), headers);
    for (name, value) in
        [("Upgrade", "websocket"), ("Sec-WebSocket-Version", "13"), ("Sec-WebSocket-Key", key.as_str()), ("Connection", "Upgrade")]
    {
        all.push((name.into(), value.into()));
    }
    let request = chrome::h1().get(url).version(wreq::Version::HTTP_11).gzip(false).brotli(false).deflate(false).zstd(false);
    let response = chrome::apply(request, &all, cookie)?.send().await.map_err(failure)?;
    let status = response.status().as_u16();
    if status != 101 {
        return Err(format!("El servidor no aceptó la conexión (HTTP {status})").into());
    }
    let accept = response.headers().get("sec-websocket-accept").map(|v| v.as_bytes());
    if accept != Some(derive_accept_key(key.as_bytes()).as_bytes()) {
        return Err("El servidor no aceptó la conexión".to_string().into());
    }
    let mut config = tungstenite::protocol::WebSocketConfig::default();
    config.max_frame_size = config.max_message_size;
    let socket = response.upgrade().await.map_err(failure)?;
    Ok(Socket::from_raw_socket(socket, tungstenite::protocol::Role::Client, Some(config)).await)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cookies_solo_a_tiktok() {
        let ok = |u: &str| is_tiktok(&Url::parse(u).unwrap());
        assert!(ok("https://www.tiktok.com/x") && ok("https://v16-webapp-prime.tiktok.com/"));
        assert!(ok("https://api16-normal-c-useast1a.tiktokv.com/f") && ok("https://tiktokv.com/"));
        assert!(!ok("https://eviltiktokv.com/") && !ok("https://tiktokv.com.evil.net/") && !ok("http://a.tiktokv.com/"));
        for other in ["https://mcs.tiktokw.us/", "https://mcs-ie.tiktokw.eu/", "https://evil-tiktokw.us/", "https://tiktokw.us.evil.com/"] {
            assert!(!ok(other), "{other}");
        }
        assert!(ok("https://im-api.tiktok.com/") && ok("https://webcast.us.tiktok.com/") && ok("https://login-us.www.tiktok.com/"));
        assert!(!ok("https://p16-common-sign.tiktokcdn.com/") && !ok("https://eviltiktok.com/") && !ok("http://www.tiktok.com/"));
    }
}
