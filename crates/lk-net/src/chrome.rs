use crate::proxy::Route;
use parking_lot::Mutex;
use std::sync::Arc;
use std::time::Duration;
use wreq::cookie::{CookieStore, Cookies};
use wreq::header::{HeaderMap, HeaderName, HeaderValue, OrigHeaderMap};
use wreq::http2::{Http2Options, PseudoId, PseudoOrder, SettingId, SettingsOrder, StreamDependency, StreamId};
use wreq::tls::compress::{CertificateCompressionAlgorithm, CertificateCompressor, Codec};
use wreq::tls::{AlpsProtocol, TlsOptions, TlsVersion};

const CIPHERS: &str = "TLS_AES_128_GCM_SHA256:TLS_AES_256_GCM_SHA384:TLS_CHACHA20_POLY1305_SHA256:\
TLS_ECDHE_ECDSA_WITH_AES_128_GCM_SHA256:TLS_ECDHE_RSA_WITH_AES_128_GCM_SHA256:\
TLS_ECDHE_ECDSA_WITH_AES_256_GCM_SHA384:TLS_ECDHE_RSA_WITH_AES_256_GCM_SHA384:\
TLS_ECDHE_ECDSA_WITH_CHACHA20_POLY1305_SHA256:TLS_ECDHE_RSA_WITH_CHACHA20_POLY1305_SHA256:\
TLS_ECDHE_RSA_WITH_AES_128_CBC_SHA:TLS_ECDHE_RSA_WITH_AES_256_CBC_SHA:\
TLS_RSA_WITH_AES_128_GCM_SHA256:TLS_RSA_WITH_AES_256_GCM_SHA384:\
TLS_RSA_WITH_AES_128_CBC_SHA:TLS_RSA_WITH_AES_256_CBC_SHA";

const SIGALGS: &str = "mldsa44:mldsa65:mldsa87:ecdsa_secp256r1_sha256:rsa_pss_rsae_sha256:rsa_pkcs1_sha256:\
ecdsa_secp384r1_sha384:rsa_pss_rsae_sha384:rsa_pkcs1_sha384:rsa_pss_rsae_sha512:rsa_pkcs1_sha512";

#[derive(Debug)]
struct Brotli;

impl CertificateCompressor for Brotli {
    fn compress(&self) -> Codec {
        Codec::Pointer(|_, _| Err(std::io::ErrorKind::Unsupported.into()))
    }

    fn decompress(&self) -> Codec {
        Codec::Pointer(|input, output| std::io::copy(&mut brotli::Decompressor::new(input, 4096), output).map(|_| ()))
    }

    fn algorithm(&self) -> CertificateCompressionAlgorithm {
        CertificateCompressionAlgorithm::BROTLI
    }
}

fn tls(h2: bool) -> TlsOptions {
    let options = TlsOptions::builder()
        .grease_enabled(true)
        .enable_ocsp_stapling(true)
        .enable_signed_cert_timestamps(true)
        .curves_list("X25519MLKEM768:X25519:P-256:P-384")
        .sigalgs_list(SIGALGS)
        .cipher_list(CIPHERS)
        .min_tls_version(TlsVersion::TLS_1_2)
        .max_tls_version(TlsVersion::TLS_1_3)
        .permute_extensions(true)
        .pre_shared_key(true)
        .enable_ech_grease(true)
        .aes_hw_override(true)
        .certificate_compressors(&[&Brotli as &dyn CertificateCompressor]);
    if h2 { options.alps_protocols([AlpsProtocol::HTTP2]).alps_use_new_codepoint(true).build() } else { options.build() }
}

fn http2() -> Http2Options {
    use SettingId::*;
    Http2Options::builder()
        .header_table_size(65536)
        .enable_push(false)
        .initial_window_size(6_291_456)
        .initial_connection_window_size(15_728_640)
        .max_header_list_size(262_144)
        .headers_stream_dependency(StreamDependency::new(StreamId::zero(), 255, true))
        .headers_pseudo_order(
            PseudoOrder::builder().extend([PseudoId::Method, PseudoId::Authority, PseudoId::Scheme, PseudoId::Path]).build(),
        )
        .settings_order(SettingsOrder::builder().extend([HeaderTableSize, EnablePush, InitialWindowSize, MaxHeaderListSize]).build())
        .build()
}

const CONNECT: Duration = Duration::from_secs(15);

pub(crate) fn build(h2: bool, route: &Route) -> wreq::Client {
    let builder = route
        .apply(wreq::Client::builder())
        .tls_options(tls(h2))
        .http2_options(http2())
        .redirect(wreq::redirect::Policy::none())
        .connect_timeout(CONNECT)
        .dns_resolver(crate::link::Dns)
        .tcp_nodelay(true)
        .pool_idle_timeout(Duration::from_secs(118));
    let builder = if h2 { builder } else { builder.http1_only() };
    builder.build().expect("cliente HTTP")
}

pub(crate) fn h2() -> wreq::Client {
    static CLIENT: Mutex<Option<(Route, wreq::Client)>> = Mutex::new(None);
    client(&CLIENT, true)
}

pub(crate) fn h1() -> wreq::Client {
    static CLIENT: Mutex<Option<(Route, wreq::Client)>> = Mutex::new(None);
    client(&CLIENT, false)
}

fn client(kept: &Mutex<Option<(Route, wreq::Client)>>, h2: bool) -> wreq::Client {
    let route = crate::proxy::current();
    let mut kept = kept.lock();
    if let Some((_, c)) = kept.as_ref().filter(|(r, _)| *r == route) {
        return c.clone();
    }
    let new = build(h2, &route);
    *kept = Some((route, new.clone()));
    new
}

pub(crate) type Pairs = Vec<(String, String)>;

fn pairs(list: &[(&str, &str)]) -> Pairs {
    list.iter().map(|(k, v)| (k.to_string(), v.to_string())).collect()
}

pub(crate) fn page_headers() -> Pairs {
    pairs(&[
        ("sec-ch-ua", r#""Not;A=Brand";v="8", "Chromium";v="150", "Google Chrome";v="150""#),
        ("sec-ch-ua-mobile", "?0"),
        ("sec-ch-ua-platform", "\"Windows\""),
        ("Upgrade-Insecure-Requests", "1"),
        ("User-Agent", crate::USER_AGENT),
        (
            "Accept",
            "text/html,application/xhtml+xml,application/xml;q=0.9,image/avif,image/webp,image/apng,*/*;q=0.8,application/signed-exchange;v=b3;q=0.7",
        ),
        ("Sec-Fetch-Site", "none"),
        ("Sec-Fetch-Mode", "navigate"),
        ("Sec-Fetch-User", "?1"),
        ("Sec-Fetch-Dest", "document"),
        ("Accept-Encoding", "gzip, deflate, br, zstd"),
        ("Accept-Language", lk_lang::accept_language()),
        ("Priority", "u=0, i"),
    ])
}

pub(crate) fn media_headers(video: bool) -> Pairs {
    pairs(&[
        ("sec-ch-ua", r#""Not;A=Brand";v="8", "Chromium";v="150", "Google Chrome";v="150""#),
        ("sec-ch-ua-mobile", "?0"),
        ("sec-ch-ua-platform", "\"Windows\""),
        ("User-Agent", crate::USER_AGENT),
        ("Accept", if video { "*/*" } else { "image/avif,image/webp,image/apng,image/svg+xml,image/*,*/*;q=0.8" }),
        ("Sec-Fetch-Site", "cross-site"),
        ("Sec-Fetch-Mode", "no-cors"),
        ("Sec-Fetch-Dest", if video { "video" } else { "image" }),
        ("Referer", "https://www.tiktok.com/"),
        ("Accept-Encoding", if video { "identity;q=1, *;q=0" } else { "gzip, deflate, br, zstd" }),
        ("Accept-Language", lk_lang::accept_language()),
    ])
}

pub(crate) fn merge(base: Pairs, own: &[(String, String)]) -> Pairs {
    let mut out = base;
    let mut used = vec![false; out.len()];
    for (name, value) in own {
        let value = value.trim();
        match out.iter().zip(&used).position(|((k, _), used)| !used && k.eq_ignore_ascii_case(name)) {
            Some(i) => {
                out[i].1 = value.into();
                used[i] = true;
            }
            None => out.push((name.clone(), value.into())),
        }
    }
    out.retain(|(_, v)| !v.is_empty());
    out
}

pub(crate) fn apply(request: wreq::RequestBuilder, headers: &Pairs, cookie: &str) -> Result<wreq::RequestBuilder, String> {
    let mut map = HeaderMap::with_capacity(headers.len());
    let mut order = OrigHeaderMap::with_capacity(headers.len() + 5);
    for first in ["Host", "Upgrade", "Sec-WebSocket-Version", "Sec-WebSocket-Key", "Cookie"] {
        order.insert(first);
    }
    for (name, value) in headers {
        let bad = |_| format!("Cabecera inválida: {name}");
        let key = HeaderName::from_bytes(name.as_bytes()).map_err(|_| bad(()))?;
        map.append(key, HeaderValue::from_bytes(value.as_bytes()).map_err(|_| bad(()))?);
        if !matches!(name.to_ascii_lowercase().as_str(), "upgrade" | "sec-websocket-version" | "sec-websocket-key") {
            order.insert(name.clone());
        }
    }
    let request = request.headers(map).orig_headers(order);
    Ok(if cookie.is_empty() { request } else { request.cookie_provider(Arc::new(Fixed(cookie.into()))) })
}

struct Fixed(String);

impl CookieStore for Fixed {
    fn set_cookies(&self, _: &mut dyn Iterator<Item = &HeaderValue>, _: &wreq::Uri) {}

    fn cookies(&self, _: &wreq::Uri, version: wreq::Version) -> Cookies {
        let value = |s: &str| HeaderValue::from_bytes(s.as_bytes()).ok();
        if version == wreq::Version::HTTP_2 {
            Cookies::Uncompressed(self.0.split(';').map(str::trim).filter(|p| !p.is_empty()).filter_map(value).collect())
        } else {
            value(&self.0).map_or(Cookies::Empty, Cookies::Compressed)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn mezcla_como_curl() {
        let own =
            pairs(&[("Accept", "*/*"), ("Referer", "r"), ("accept", "otro"), ("tt-csrf-token", ""), ("sec-fetch-user", ""), ("X", " 1 ")]);
        let got = merge(page_headers(), &own);
        let names: Vec<&str> = got.iter().map(|(k, _)| k.as_str()).collect();
        assert_eq!(names[5], "Accept");
        assert_eq!(got[5].1, "*/*");
        assert_eq!(names[12..], ["Referer", "accept", "X"]);
        assert_eq!(got.last().unwrap().1, "1");
        assert!(!names.contains(&"Sec-Fetch-User") && !names.contains(&"tt-csrf-token"));
    }
}
