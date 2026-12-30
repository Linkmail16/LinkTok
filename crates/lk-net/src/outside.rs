use crate::Result;
use crate::chrome;
use crate::http::failure;
use crate::link::{Failure, patient};
use futures_util::StreamExt;
use std::net::{IpAddr, Ipv4Addr, Ipv6Addr};
use std::time::Duration;
use url::{Host, Url};

const LIMIT: Duration = Duration::from_secs(12);
const HOPS: usize = 6;
const PAGE: usize = 768 << 10;
const IMAGE: usize = 8 << 20;

pub struct Outside {
    pub url: Url,
    pub kind: String,
    pub body: Vec<u8>,
}

pub fn allowed(url: &Url) -> bool {
    let named = |h: &str| {
        let h = h.trim_end_matches('.');
        h.contains('.')
            && ![".local", ".localhost", ".internal", ".lan", ".home", ".corp", ".intranet", ".arpa"].iter().any(|e| h.ends_with(e))
    };
    matches!(url.scheme(), "http" | "https")
        && url.port().is_none()
        && url.username().is_empty()
        && url.password().is_none()
        && match url.host() {
            Some(Host::Domain(h)) => named(h),
            Some(Host::Ipv4(ip)) => public_v4(ip),
            Some(Host::Ipv6(ip)) => public_v6(ip),
            None => false,
        }
}

fn public_v4(ip: Ipv4Addr) -> bool {
    let o = ip.octets();
    !(ip.is_private()
        || ip.is_loopback()
        || ip.is_link_local()
        || ip.is_multicast()
        || ip.is_broadcast()
        || ip.is_documentation()
        || o[0] == 0
        || o[0] >= 240
        || o[0] == 100 && o[1] & 0xc0 == 64
        || o[0] == 192 && o[1] == 0 && o[2] == 0)
}

fn public_v6(ip: Ipv6Addr) -> bool {
    if let Some(v4) = ip.to_ipv4_mapped() {
        return public_v4(v4);
    }
    let s = ip.segments();
    s[0] & 0xe000 == 0x2000 && s[0] != 0x2002 && !(s[0] == 0x2001 && matches!(s[1], 0 | 0xdb8))
}

async fn public_host(url: &Url) -> bool {
    let Some(Host::Domain(h)) = url.host() else { return true };
    if crate::proxy::current().to.is_some() {
        return true;
    }
    let Ok(all) = tokio::net::lookup_host((h, 443)).await else { return true };
    all.map(|a| a.ip()).all(|ip| match ip {
        IpAddr::V4(ip) => public_v4(ip),
        IpAddr::V6(ip) => public_v6(ip),
    })
}

pub async fn outside(url: &str, image: bool, go: impl Fn(&Url) -> bool) -> Result<Outside> {
    let headers =
        if image { chrome::merge(chrome::media_headers(false), &[("Referer".into(), String::new())]) } else { chrome::page_headers() };
    let (headers, go) = (&headers, &go);
    patient(url, LIMIT, &mut 0, "timeout", || async move {
        let no = |s: &str| Failure::from(s.to_owned());
        let mut at = Url::parse(url).map_err(|_| no("bad address"))?;
        for _ in 0..HOPS {
            if !allowed(&at) || !go(&at) || !public_host(&at).await {
                return Err(no("not allowed"));
            }
            let r = chrome::apply(chrome::h2().get(at.as_str()), headers, "")?.send().await.map_err(failure)?;
            let next = r.headers().get("location").and_then(|l| std::str::from_utf8(l.as_bytes()).ok());
            if let (true, Some(next)) = (r.status().is_redirection(), next) {
                at = at.join(next).map_err(|_| no("bad redirect"))?;
                continue;
            }
            if !r.status().is_success() {
                return Err(no(&format!("HTTP {}", r.status().as_u16())));
            }
            let kind = r.headers().get("content-type").and_then(|v| std::str::from_utf8(v.as_bytes()).ok()).unwrap_or("").to_lowercase();
            let max = if image { IMAGE } else { PAGE };
            let mut body = Vec::new();
            if image || kind.contains("html") || kind.contains("json") || kind.is_empty() {
                let mut stream = r.bytes_stream();
                while let Some(part) = stream.next().await {
                    body.extend_from_slice(&part.map_err(failure)?);
                    if body.len() > max {
                        if image {
                            return Err(no("too big"));
                        }
                        body.truncate(max);
                        break;
                    }
                }
            }
            return Ok(Outside { url: at, kind, body });
        }
        Err(no("too many redirects"))
    })
    .await
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn solo_direcciones_publicas() {
        let ok = |s: &str| allowed(&Url::parse(s).unwrap());
        for yes in ["https://youtu.be/a", "http://ejemplo.com/", "https://1.1.1.1/", "https://[2606:4700::1111]/"] {
            assert!(ok(yes), "{yes}");
        }
        for no in [
            "http://localhost/",
            "http://router/",
            "http://nas.local/",
            "http://192.168.1.1/reiniciar",
            "http://10.0.0.1/",
            "http://172.16.3.4/",
            "http://127.0.0.1/",
            "http://2130706433/",
            "http://0x7f.1/",
            "http://169.254.169.254/latest",
            "http://100.64.0.1/",
            "http://0.0.0.0/",
            "http://[::1]/",
            "http://[fe80::1]/",
            "http://[fd00::1]/",
            "http://[::ffff:192.168.0.1]/",
            "http://[2002:c0a8:0101::]/",
            "https://ejemplo.com:8443/",
            "https://a:b@ejemplo.com/",
            "ftp://ejemplo.com/",
        ] {
            assert!(!ok(no), "{no}");
        }
    }
}
