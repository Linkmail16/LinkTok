use parking_lot::Mutex;
use std::time::{Duration, Instant};

const FRESH: Duration = Duration::from_secs(2);

#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct Route {
    pub to: Option<String>,
    skip: String,
}

pub(crate) fn current() -> Route {
    static LAST: Mutex<Option<(Instant, Route)>> = Mutex::new(None);
    let mut last = LAST.lock();
    if let Some((at, r)) = &*last
        && at.elapsed() < FRESH
    {
        return r.clone();
    }
    let route = from_env().or_else(from_system).unwrap_or_default();
    if last.as_ref().map(|l| &l.1).unwrap_or(&Route::default()) != &route {
        log::info!("{}", if route.to.is_some() { "se sale por un proxy" } else { "se sale sin proxy" });
    }
    *last = Some((Instant::now(), route.clone()));
    route
}

impl Route {
    pub fn apply(&self, builder: wreq::ClientBuilder) -> wreq::ClientBuilder {
        let Some(to) = &self.to else { return builder.no_proxy() };
        match wreq::Proxy::all(to.as_str()) {
            Ok(p) => builder.proxy(p.no_proxy(wreq::NoProxy::from_string(&self.skip))),
            Err(_) => {
                log::warn!("el proxy configurado no se entiende: se sale sin él");
                builder.no_proxy()
            }
        }
    }
}

fn from_env() -> Option<Route> {
    let var = |names: &[&str]| names.iter().find_map(|k| std::env::var(k).ok().filter(|v| !v.trim().is_empty()));
    let to = var(&["HTTPS_PROXY", "https_proxy", "ALL_PROXY", "all_proxy"])?;
    Some(Route { to: Some(with_scheme(&to, "http")), skip: var(&["NO_PROXY", "no_proxy"]).unwrap_or_default() })
}

#[cfg(not(windows))]
fn from_system() -> Option<Route> {
    None
}

#[cfg(windows)]
fn from_system() -> Option<Route> {
    from_registry(r"Software\Microsoft\Windows\CurrentVersion\Internet Settings")
}

#[cfg(windows)]
fn from_registry(key: &str) -> Option<Route> {
    use windows::Win32::System::Registry::{RRF_RT_REG_DWORD, RRF_RT_REG_SZ};
    let on = value(key, "ProxyEnable", RRF_RT_REG_DWORD)?;
    if on.iter().all(|b| *b == 0) {
        return None;
    }
    let text = |name| {
        let b = value(key, name, RRF_RT_REG_SZ)?;
        let wide: Vec<u16> = b.as_chunks().0.iter().map(|c| u16::from_le_bytes(*c)).take_while(|c| *c != 0).collect();
        Some(String::from_utf16_lossy(&wide))
    };
    Some(Route { to: Some(server(&text("ProxyServer")?)?), skip: exceptions(&text("ProxyOverride").unwrap_or_default()) })
}

#[cfg(windows)]
fn value(key: &str, name: &str, kind: windows::Win32::System::Registry::REG_ROUTINE_FLAGS) -> Option<Vec<u8>> {
    use windows::Win32::System::Registry::{HKEY_CURRENT_USER, RegGetValueW};
    use windows::core::HSTRING;
    let (key, name) = (HSTRING::from(key), HSTRING::from(name));
    let mut size = 0;
    unsafe {
        RegGetValueW(HKEY_CURRENT_USER, &key, &name, kind, None, None, Some(&mut size)).ok().ok()?;
        let mut data = vec![0u8; size as usize];
        RegGetValueW(HKEY_CURRENT_USER, &key, &name, kind, None, Some(data.as_mut_ptr().cast()), Some(&mut size)).ok().ok()?;
        data.truncate(size as usize);
        Some(data)
    }
}

#[cfg(any(windows, test))]
fn server(s: &str) -> Option<String> {
    let parts = || s.split([';', ' ']).map(str::trim).filter(|p| !p.is_empty());
    let of = |name: &str| parts().filter_map(|p| p.split_once('=')).find(|(k, _)| k.eq_ignore_ascii_case(name)).map(|(_, v)| v.trim());
    let plain = || parts().find(|p| !p.contains('='));
    let found = of("https").or_else(plain).map(|p| with_scheme(p, "http")).or_else(|| of("socks").map(|p| with_scheme(p, "socks5h")));
    found.filter(|p| !p.ends_with("://"))
}

fn with_scheme(s: &str, scheme: &str) -> String {
    let s = s.trim().trim_end_matches('/');
    if s.contains("://") { s.into() } else { format!("{scheme}://{s}") }
}

#[cfg(any(windows, test))]
fn exceptions(s: &str) -> String {
    let mut out = vec!["localhost".to_owned(), "127.0.0.0/8".into()];
    for e in s.split([';', ' ']).map(str::trim).filter(|e| !e.is_empty() && !e.starts_with('<')) {
        let name = e.split_once("://").map_or(e, |(_, h)| h);
        let octets: Vec<&str> = name.trim_end_matches(".*").split('.').collect();
        if name.ends_with(".*") && octets.len() < 4 && octets.iter().all(|o| o.parse::<u8>().is_ok()) {
            let full: Vec<&str> = octets.iter().copied().chain(["0"; 4]).take(4).collect();
            out.push(format!("{}/{}", full.join("."), octets.len() * 8));
        } else {
            let name = if name == "*" { name } else { name.trim_start_matches('*').trim_start_matches('.') };
            if !name.is_empty() && (name == "*" || !name.contains('*')) {
                out.push(name.into());
            }
        }
    }
    out.join(",")
}

#[cfg(test)]
mod tests {
    use super::*;
    use tokio::io::{AsyncReadExt, AsyncWriteExt};

    #[test]
    fn como_lo_escribe_windows() {
        let is = |s: &str, to: &str| assert_eq!(server(s).as_deref(), Some(to).filter(|t| !t.is_empty()), "{s}");
        is("127.0.0.1:7890", "http://127.0.0.1:7890");
        is("http://proxy.empresa:8080/", "http://proxy.empresa:8080");
        is("http=a:1;https=b:2;ftp=c:3;socks=d:4", "http://b:2");
        is("HTTPS=b:2", "http://b:2");
        is("socks=127.0.0.1:1080", "socks5h://127.0.0.1:1080");
        is("socks5://127.0.0.1:1080", "socks5://127.0.0.1:1080");
        is("http=a:1", "");
        is("", "");
        is(" ; ", "");
        assert_eq!(
            exceptions("localhost;127.*;10.*;172.16.*;*.empresa.com;*interno;192.168.1.5;<local>;a*b"),
            "localhost,127.0.0.0/8,localhost,127.0.0.0/8,10.0.0.0/8,172.16.0.0/16,empresa.com,interno,192.168.1.5"
        );
    }

    #[cfg(windows)]
    #[test]
    fn el_de_windows() {
        use windows::Win32::System::Registry::*;
        use windows::core::HSTRING;
        let key = format!(r"Software\LinkTok-prueba-proxy-{}", std::process::id());
        let set = |name: &str, kind: REG_VALUE_TYPE, data: &[u8]| unsafe {
            RegSetKeyValueW(
                HKEY_CURRENT_USER,
                &HSTRING::from(&key),
                &HSTRING::from(name),
                kind.0,
                Some(data.as_ptr().cast()),
                data.len() as u32,
            )
            .ok()
            .unwrap()
        };
        let text = |s: &str| s.encode_utf16().chain([0]).flat_map(u16::to_le_bytes).collect::<Vec<u8>>();
        let none = from_registry(&key);
        set("ProxyServer", REG_SZ, &text("127.0.0.1:7890"));
        set("ProxyEnable", REG_DWORD, &0u32.to_le_bytes());
        let off = from_registry(&key);
        set("ProxyEnable", REG_DWORD, &1u32.to_le_bytes());
        let on = from_registry(&key);
        unsafe { RegDeleteTreeW(HKEY_CURRENT_USER, &HSTRING::from(&key)).ok().unwrap() };
        assert_eq!((none, off), (None, None));
        assert_eq!(on.and_then(|r| r.to).as_deref(), Some("http://127.0.0.1:7890"));
    }

    #[test]
    fn se_sale_por_el() {
        crate::rt().block_on(async {
            for (scheme, reply) in [("http", None), ("socks5h", Some([5u8, 0]))] {
                let l = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
                let to = Some(format!("{scheme}://{}", l.local_addr().unwrap()));
                let route = Route { to, skip: "127.0.0.0/8".into() };
                for h2 in [true, false] {
                    let client = crate::chrome::build(h2, &route);
                    let asked = tokio::spawn(client.get("https://no-existe.invalid/").send());
                    let (mut s, _) = tokio::time::timeout(Duration::from_secs(5), l.accept()).await.expect("no pasó por el proxy").unwrap();
                    let mut buf = [0; 1024];
                    let mut n = s.read(&mut buf).await.unwrap();
                    if let Some(r) = reply {
                        s.write_all(&r).await.unwrap();
                        n = s.read(&mut buf).await.unwrap();
                    }
                    let said = String::from_utf8_lossy(&buf[..n]).into_owned();
                    assert!(said.contains("no-existe.invalid"), "{scheme}: {said:?}");
                    asked.abort();
                }
                let own = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
                let url = format!("http://{}/", own.local_addr().unwrap());
                let asked = tokio::spawn(crate::chrome::build(false, &route).get(url).send());
                tokio::time::timeout(Duration::from_secs(5), own.accept()).await.expect("fue por el proxy").unwrap();
                asked.abort();
            }
        });
    }
}
