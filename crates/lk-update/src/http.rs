use crate::Error;
use rustls::pki_types::ServerName;
use rustls::{ClientConfig, ClientConnection, RootCertStore, StreamOwned};
use std::io::{BufRead, BufReader, Read, Write};
use std::net::{TcpStream, ToSocketAddrs};
use std::sync::Arc;
use std::time::Duration;

const CONNECT: Duration = Duration::from_secs(12);
const IDLE: Duration = Duration::from_secs(30);

pub struct Client {
    tls: Arc<ClientConfig>,
    proxy: Option<(String, u16)>,
}

pub struct Response {
    pub status: u16,
    headers: Vec<(String, String)>,
    body: BufReader<Box<dyn ReadWrite>>,
    left: Left,
}

enum Left {
    Length(u64),
    Chunk(u64),
    Close,
    Done,
}

trait ReadWrite: Read + Write {}
impl<T: Read + Write> ReadWrite for T {}

#[derive(Clone, Debug, PartialEq)]
struct Url {
    tls: bool,
    host: String,
    port: u16,
    path: String,
}

fn offline(e: impl std::fmt::Display) -> Error {
    Error::Offline(e.to_string())
}

impl Url {
    fn parse(s: &str) -> Result<Self, Error> {
        let bad = || Error::Corrupt(format!("dirección no permitida: {}", s.split('?').next().unwrap_or_default()));
        let (tls, rest) = match s.split_once("://") {
            Some(("https", r)) => (true, r),
            Some(("http", r)) if cfg!(feature = "pruebas") && r.starts_with("127.0.0.1:") => (false, r),
            _ => return Err(bad()),
        };
        let (auth, path) = rest.find('/').map_or((rest, "/"), |i| rest.split_at(i));
        let (host, port) = match auth.split_once(':') {
            Some((h, p)) => (h, p.parse().map_err(|_| bad())?),
            None => (auth, 443),
        };
        let clean = |s: &str| s.bytes().all(|b| b.is_ascii_graphic());
        if host.is_empty() || host.contains('@') || !clean(host) || !clean(path) {
            return Err(bad());
        }
        Ok(Self { tls, host: host.into(), port, path: path.split('#').next().unwrap_or("/").into() })
    }

    fn join(&self, to: &str) -> Result<Self, Error> {
        if to.starts_with('/') && !to.starts_with("//") { Ok(Self { path: to.into(), ..self.clone() }) } else { Self::parse(to) }
    }
}

impl Default for Client {
    fn default() -> Self {
        Self::new()
    }
}

impl Client {
    pub fn new() -> Self {
        #[cfg_attr(not(windows), allow(unused_mut))]
        let mut roots = RootCertStore { roots: webpki_roots::TLS_SERVER_ROOTS.to_vec() };
        #[cfg(windows)]
        roots.add_parsable_certificates(windows_roots());
        #[allow(deprecated)]
        let provider = Arc::new(rustls::crypto::ring::default_provider());
        let tls = ClientConfig::builder_with_provider(provider)
            .with_safe_default_protocol_versions()
            .expect("ring trae TLS 1.2 y 1.3")
            .with_root_certificates(roots.clone())
            .with_no_client_auth();
        Self { tls: Arc::new(tls), proxy: system_proxy() }
    }

    pub fn get(&self, url: &str, headers: &[(&str, &str)]) -> Result<Response, Error> {
        let mut url = Url::parse(url)?;
        for _ in 0..6 {
            let r = self.once(&url, headers)?;
            match r.header("location") {
                Some(to) if matches!(r.status, 301 | 302 | 303 | 307 | 308) => url = url.join(to)?,
                _ => return Ok(r),
            }
        }
        Err(offline("demasiados reenvíos"))
    }

    pub fn small(&self, url: &str, max: u64) -> Result<Vec<u8>, Error> {
        let r = self.get(url, &[])?;
        match r.status {
            200 => r.bytes(max),
            404 => Err(Error::NoRelease),
            c => Err(Error::Server(c)),
        }
    }

    fn once(&self, url: &Url, headers: &[(&str, &str)]) -> Result<Response, Error> {
        let mut stream = self.connect(url)?;
        let port = if url.port == 443 { String::new() } else { format!(":{}", url.port) };
        let mut req = format!(
            "GET {} HTTP/1.1\r\nHost: {}{port}\r\nUser-Agent: LinkTok/{}\r\nAccept-Encoding: identity\r\nConnection: close\r\n",
            url.path,
            url.host,
            crate::VERSION
        );
        for (k, v) in headers {
            debug_assert!(!v.contains(['\r', '\n']));
            req.push_str(&format!("{k}: {v}\r\n"));
        }
        req.push_str("\r\n");
        stream.write_all(req.as_bytes()).and_then(|()| stream.flush()).map_err(offline)?;
        let mut body = BufReader::with_capacity(64 << 10, stream);
        let (status, headers) = head(&mut body)?;
        let get = |k: &str| headers.iter().find(|h| h.0 == k).map(|h| h.1.as_str());
        let left = if matches!(status, 204 | 304) {
            Left::Done
        } else if get("transfer-encoding").is_some_and(|v| v.eq_ignore_ascii_case("chunked")) {
            Left::Chunk(0)
        } else if let Some(n) = get("content-length") {
            Left::Length(n.parse().map_err(|_| offline("Content-Length raro"))?)
        } else {
            Left::Close
        };
        Ok(Response { status, headers, body, left })
    }

    fn connect(&self, url: &Url) -> Result<Box<dyn ReadWrite>, Error> {
        if !url.tls {
            return Ok(Box::new(tcp(&url.host, url.port)?));
        }
        let tcp = match &self.proxy {
            Some(p) => tunnel(p, url).or_else(|_| tcp(&url.host, url.port))?,
            None => tcp(&url.host, url.port)?,
        };
        let name = ServerName::try_from(url.host.clone()).map_err(offline)?;
        let conn = ClientConnection::new(self.tls.clone(), name).map_err(offline)?;
        Ok(Box::new(StreamOwned::new(conn, tcp)))
    }
}

fn tcp(host: &str, port: u16) -> Result<TcpStream, Error> {
    let mut last = offline(format!("no se encontró {host}"));
    for a in (host, port).to_socket_addrs().map_err(offline)? {
        match TcpStream::connect_timeout(&a, CONNECT) {
            Ok(s) => {
                s.set_read_timeout(Some(IDLE)).and_then(|()| s.set_write_timeout(Some(IDLE))).map_err(offline)?;
                let _ = s.set_nodelay(true);
                return Ok(s);
            }
            Err(e) => last = offline(e),
        }
    }
    Err(last)
}

fn tunnel((host, port): &(String, u16), url: &Url) -> Result<TcpStream, Error> {
    let mut s = tcp(host, *port)?;
    write!(s, "CONNECT {0}:{1} HTTP/1.1\r\nHost: {0}:{1}\r\n\r\n", url.host, url.port).map_err(offline)?;
    let mut got = Vec::new();
    while !got.ends_with(b"\r\n\r\n") {
        let mut b = [0];
        if got.len() > 16 << 10 || s.read(&mut b).map_err(offline)? == 0 {
            return Err(offline("el proxy no contestó"));
        }
        got.push(b[0]);
    }
    match head(&mut &got[..])?.0 {
        200 => Ok(s),
        c => Err(offline(format!("el proxy contestó {c}"))),
    }
}

type Head = (u16, Vec<(String, String)>);
fn head(r: &mut impl BufRead) -> Result<Head, Error> {
    let mut size = 0;
    let mut line = || {
        let mut l = Vec::new();
        r.take(16 << 10).read_until(b'\n', &mut l).map_err(offline)?;
        size += l.len();
        if !l.ends_with(b"\n") || size > 64 << 10 {
            return Err(offline("respuesta cortada"));
        }
        Ok(String::from_utf8_lossy(&l).trim_end().to_string())
    };
    let first = line()?;
    let status =
        first.strip_prefix("HTTP/1.").and_then(|s| s.get(2..5)).and_then(|s| s.parse().ok()).ok_or_else(|| offline("respuesta rara"))?;
    let mut headers = Vec::new();
    loop {
        let l = line()?;
        if l.is_empty() {
            return Ok((status, headers));
        }
        if let Some((k, v)) = l.split_once(':') {
            headers.push((k.to_ascii_lowercase(), v.trim().into()));
        }
    }
}

impl Response {
    pub fn header(&self, name: &str) -> Option<&str> {
        self.headers.iter().find(|h| h.0 == name).map(|h| h.1.as_str())
    }

    pub fn bytes(mut self, max: u64) -> Result<Vec<u8>, Error> {
        let mut out = Vec::new();
        self.by_ref().take(max + 1).read_to_end(&mut out).map_err(offline)?;
        if out.len() as u64 > max { Err(Error::Corrupt("respuesta demasiado grande".into())) } else { Ok(out) }
    }

    fn chunk(&mut self) -> std::io::Result<u64> {
        let mut l = String::new();
        while l.trim().is_empty() {
            l.clear();
            if (&mut self.body).take(256).read_line(&mut l)? == 0 {
                return Err(std::io::ErrorKind::UnexpectedEof.into());
            }
        }
        u64::from_str_radix(l.split(';').next().unwrap_or_default().trim(), 16).map_err(|_| std::io::ErrorKind::InvalidData.into())
    }
}

impl Read for Response {
    fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
        if buf.is_empty() {
            return Ok(0);
        }
        if let Left::Chunk(0) = self.left {
            self.left = match self.chunk()? {
                0 => Left::Done,
                n => Left::Chunk(n),
            };
        }
        let left = match &mut self.left {
            Left::Done | Left::Length(0) => return Ok(0),
            Left::Close => return self.body.read(buf),
            Left::Length(n) | Left::Chunk(n) => n,
        };
        let max = buf.len().min(usize::try_from(*left).unwrap_or(usize::MAX));
        let n = self.body.read(&mut buf[..max])?;
        if n == 0 {
            return Err(std::io::ErrorKind::UnexpectedEof.into());
        }
        *left -= n as u64;
        Ok(n)
    }
}

fn proxy_of(s: &str) -> Option<(String, u16)> {
    let one = s.split(';').find_map(|p| p.trim().strip_prefix("https=")).or_else(|| (!s.contains('=')).then_some(s))?;
    let one = one.trim().trim_start_matches("http://").trim_end_matches('/');
    let (host, port) = one.rsplit_once(':')?;
    (!host.is_empty() && !host.contains('@')).then_some((host.into(), port.parse().ok()?))
}

#[cfg(not(windows))]
fn system_proxy() -> Option<(String, u16)> {
    ["https_proxy", "HTTPS_PROXY"].iter().find_map(|k| std::env::var(k).ok()).and_then(|s| proxy_of(&s))
}

#[cfg(windows)]
fn system_proxy() -> Option<(String, u16)> {
    use crate::system::registry;
    let key = r"Software\Microsoft\Windows\CurrentVersion\Internet Settings";
    (registry::dword(key, "ProxyEnable")? == 1).then(|| registry::text(key, "ProxyServer")).flatten().and_then(|s| proxy_of(&s))
}

#[cfg(windows)]
fn windows_roots() -> Vec<rustls::pki_types::CertificateDer<'static>> {
    use windows_sys::Win32::Security::Cryptography::{CertCloseStore, CertEnumCertificatesInStore, CertOpenSystemStoreW};
    let name: Vec<u16> = "ROOT\0".encode_utf16().collect();
    let mut out = Vec::new();
    unsafe {
        let store = CertOpenSystemStoreW(0, name.as_ptr());
        if store.is_null() {
            return out;
        }
        let mut c = CertEnumCertificatesInStore(store, std::ptr::null());
        while !c.is_null() {
            let der = std::slice::from_raw_parts((*c).pbCertEncoded, (*c).cbCertEncoded as usize);
            out.push(der.to_vec().into());
            c = CertEnumCertificatesInStore(store, c);
        }
        CertCloseStore(store, 0);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_https() {
        let u = Url::parse("https://github.com/a/b?c=d#e").unwrap();
        assert_eq!((u.host.as_str(), u.port, u.path.as_str()), ("github.com", 443, "/a/b?c=d"));
        assert_eq!(u.join("/x").unwrap().path, "/x");
        for s in [
            "http://github.com/a",
            "ftp://a/b",
            "file:///C:/a",
            "//a/b",
            "https://",
            "https://a@b/c",
            "https://a/b\r\nX: y",
            "http://127.0.0.1.malo.com/",
            "http://localhost:80/",
        ] {
            assert!(Url::parse(s).is_err(), "{s}");
            assert!(u.join(s).is_err(), "reenvío a {s}");
        }
        assert_eq!(Url::parse("http://127.0.0.1:80/").is_ok(), cfg!(feature = "pruebas"));
    }

    fn response(left: Left, body: &[u8]) -> Response {
        let b: Box<dyn ReadWrite> = Box::new(std::io::Cursor::new(body.to_vec()));
        Response { status: 200, headers: vec![], body: BufReader::new(b), left }
    }

    #[test]
    fn a_short_body_is_an_error() {
        assert_eq!(response(Left::Length(4), b"holas").bytes(10).unwrap(), b"hola");
        assert!(response(Left::Length(9), b"hola").bytes(10).is_err());
        assert!(response(Left::Close, b"demasiado").bytes(3).is_err());
        assert_eq!(response(Left::Chunk(0), b"4\r\nhola\r\n2;x=1\r\n, \r\n0\r\n\r\n").bytes(10).unwrap(), b"hola, ");
        assert!(response(Left::Chunk(0), b"4\r\nhola\r\n").bytes(10).is_err());
        assert!(response(Left::Chunk(0), b"zz\r\nhola\r\n").bytes(10).is_err());
    }

    #[test]
    fn proxies() {
        assert_eq!(proxy_of("10.0.0.1:3128"), Some(("10.0.0.1".into(), 3128)));
        assert_eq!(proxy_of("http=a:1;https=b:2"), Some(("b".into(), 2)));
        assert_eq!(proxy_of("http://a:1/"), Some(("a".into(), 1)));
        assert_eq!(proxy_of("socks=a:1"), None);
    }

    #[test]
    #[ignore = "usa la red"]
    fn github_answers() {
        let c = Client::new();
        let r = c.get("https://api.github.com/repos/rust-lang/rust/releases/latest", &[]).unwrap();
        assert_eq!(r.status, 200);
        let etag = r.header("etag").unwrap().to_string();
        assert!(!r.bytes(4 << 20).unwrap().is_empty());
        assert_eq!(c.get("https://api.github.com/repos/rust-lang/rust/releases/latest", &[("If-None-Match", &etag)]).unwrap().status, 304);
        let r = c
            .get(
                "https://github.com/BurntSushi/ripgrep/releases/download/14.1.1/ripgrep-14.1.1-x86_64-pc-windows-msvc.zip.sha256",
                &[("Range", "bytes=0-9")],
            )
            .unwrap();
        assert_eq!((r.status, r.bytes(100).unwrap().len()), (206, 10));
    }
}
