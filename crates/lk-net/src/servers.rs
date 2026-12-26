use lk_lang::place;
use serde_json::{Value, json};
use url::Url;

pub(crate) const PAGE: &str = "https://www.tiktok.com/foryou";
const OURS: [&str; 6] = ["tiktok.com", "tiktokv.com", "tiktokv.us", "tiktokw.us", "tiktokv.eu", "tiktokw.eu"];

const REST: [&str; 4] =
    ["https://im-api-sg.tiktok.com", "wss://im-ws-sg.tiktok.com/ws/v2", "https://webcast.tiktok.com", "https://mcs-sg.tiktokv.com"];
const US: [&str; 4] =
    ["https://im-api.tiktok.com", "wss://im-ws.tiktok.com/ws/v2", "https://webcast.us.tiktok.com", "https://mcs.tiktokw.us"];
const EUROPE: [&str; 4] =
    ["https://im-api.tiktok.com", "wss://im-ws.tiktok.com/ws/v2", "https://webcast.tiktok.com", "https://mcs16-normal-no1a.tiktokw.eu"];

#[derive(Clone, Debug, PartialEq)]
pub struct Servers {
    pub im_api: String,
    pub im_ws: String,
    pub webcast: String,
    pub tea: String,
    pub region: String,
}

impl Servers {
    pub fn guess(region: &str, idc: &str) -> Self {
        let [im_api, im_ws, webcast, tea] = match idc {
            "useast5" | "useast8" => US,
            "ie" | "no1a" | "useast2a" | "useast2b" | "useastred" => EUROPE,
            "" if region == "US" => US,
            _ => REST,
        }
        .map(String::from);
        Self { im_api, im_ws, webcast, tea, region: String::new() }
    }

    pub(crate) fn from_page(html: &[u8], guess: &Self) -> Option<Self> {
        let data = json_after(html, r#"id="__UNIVERSAL_DATA_FOR_REHYDRATION__""#)?;
        let scope = &data["__DEFAULT_SCOPE__"];
        let d = &scope["webapp.biz-context"]["domains"];
        let region = &scope["webapp.app-context"]["region"];
        Self::checked([&d["imApi"], &d["imFrontier"], &d["webcastApi"], &d["tea"], region], guess)
    }

    pub fn from_json(v: &Value, guess: &Self) -> Option<Self> {
        Self::checked([&v["im_api"], &v["im_ws"], &v["webcast"], &v["tea"], &v["region"]], guess)
    }

    pub fn to_json(&self) -> Value {
        json!({ "im_api": self.im_api, "im_ws": self.im_ws, "webcast": self.webcast, "tea": self.tea, "region": self.region })
    }

    fn checked([im_api, im_ws, webcast, tea, region]: [&Value; 5], guess: &Self) -> Option<Self> {
        let one = |v: &Value, scheme: &str, or: Option<&String>| match v.as_str().filter(|s| !s.is_empty()) {
            Some(s) => Some(s.trim_end_matches('/').to_owned()).filter(|s| is_ours(s, scheme)),
            None => or.cloned(),
        };
        Some(Self {
            im_api: one(im_api, "https", None)?,
            im_ws: one(im_ws, "wss", None)?,
            webcast: one(webcast, "https", Some(&guess.webcast))?,
            tea: one(tea, "https", Some(&guess.tea))?,
            region: place::country(region.as_str().unwrap_or_default()).unwrap_or_default(),
        })
    }

    pub fn webcast_ws(&self) -> String {
        let host = self.webcast.strip_prefix("https://webcast.").unwrap_or("tiktok.com");
        format!("wss://webcast-ws.{host}/webcast/im/ws_proxy/ws_reuse_supplement/")
    }
}

pub(crate) fn our_host(h: &str) -> bool {
    OURS.iter().any(|d| h.strip_suffix(d).is_some_and(|sub| sub.is_empty() || sub.ends_with('.')))
}

pub fn is_ours(url: &str, scheme: &str) -> bool {
    let plain = url.bytes().all(|b| b.is_ascii_alphanumeric() || b"-._/:".contains(&b));
    plain
        && Url::parse(url).is_ok_and(|u| {
            u.scheme() == scheme && u.host_str().is_some_and(our_host) && u.port().is_none() && url.starts_with(&format!("{scheme}://"))
        })
}

pub fn json_after(html: &[u8], mark: &str) -> Option<Value> {
    let at = html.windows(mark.len()).position(|w| w == mark.as_bytes())? + mark.len();
    let start = at + html[at..].iter().position(|b| *b == b'{')?;
    serde_json::Deserializer::from_slice(&html[start..]).into_iter().next()?.ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn page(region: &str, domains: &Value) -> Vec<u8> {
        let scope = json!({ "webapp.app-context": { "region": region }, "webapp.biz-context": { "domains": domains } });
        let data = json!({ "__DEFAULT_SCOPE__": scope }).to_string().replace('/', "\\u002F");
        format!(r#"<html><script id="__UNIVERSAL_DATA_FOR_REHYDRATION__" type="application/json">{data}</script></html>"#).into_bytes()
    }

    #[test]
    fn los_de_cada_sitio() {
        let row = Servers::guess("CO", "");
        assert_eq!(row, Servers::guess("ES", "alisg"));
        let us = Servers::guess("US", "");
        assert_eq!(us, Servers::guess("CO", "useast5"));
        assert_eq!(row, Servers::guess("US", "alisg"));
        let eu = Servers::guess("DE", "no1a");
        assert_eq!((&eu.im_api, &eu.webcast), (&us.im_api, &row.webcast));
        assert_eq!(us.webcast_ws(), "wss://webcast-ws.us.tiktok.com/webcast/im/ws_proxy/ws_reuse_supplement/");
        assert_eq!(row.webcast_ws(), "wss://webcast-ws.tiktok.com/webcast/im/ws_proxy/ws_reuse_supplement/");

        let d = json!({
            "kind": "us", "imApi": "https://im-api.tiktok.com", "imFrontier": "wss://im-ws.tiktok.com/ws/v2",
            "tea": "https://mcs-ttp2.tiktokv.us", "webcastApi": "https://webcast.us.tiktok.com",
        });
        let read = Servers::from_page(&page("US", &d), &row).unwrap();
        assert_eq!(read, Servers { region: "US".into(), tea: "https://mcs-ttp2.tiktokv.us".into(), ..us });
        assert_eq!(Servers::from_json(&read.to_json(), &row), Some(read));
    }

    #[test]
    fn nada_de_fuera() {
        let row = Servers::guess("CO", "");
        let with = |k: &str, v: &str| {
            let mut d = json!({ "imApi": row.im_api, "imFrontier": row.im_ws, "tea": row.tea, "webcastApi": row.webcast });
            d[k] = v.into();
            Servers::from_page(&page("co", &d), &row)
        };
        assert_eq!(with("imApi", "https://im-api-sg.tiktok.com/"), Some(Servers { region: "CO".into(), ..row.clone() }));
        assert!(with("tea", "").is_some() && with("imApi", "").is_none());
        for bad in [
            "https://evil-tiktokw.us",
            "https://tiktokw.us.evil.com",
            "https://evil.com/.tiktok.com",
            "https://tiktok.com@evil.com",
            "https://evil.com\\.tiktok.com",
            "https://evil.com#.tiktok.com",
            "https://im-api.tiktok.com:8443",
            "http://im-api.tiktok.com",
            "wss://im-api.tiktok.com",
            "https:im-api.tiktok.com",
            "im-api.tiktok.com",
        ] {
            assert!(["imApi", "webcastApi", "tea"].iter().all(|k| with(k, bad).is_none()), "{bad}");
        }
        assert!(with("imFrontier", "https://im-ws.tiktok.com").is_none() && with("imFrontier", "ws://im-ws.tiktok.com").is_none());
        assert!(is_ours("https://mcs-ie.tiktokw.eu", "https"));
        for broken in ["", "<html>", r#"<script id="__UNIVERSAL_DATA_FOR_REHYDRATION__">{"__DEFAULT_"#] {
            assert_eq!(Servers::from_page(broken.as_bytes(), &row), None);
        }
    }
}
