use crate::app::{AppCtx, Go};
use crate::clients::Event;
use regex::Regex;
use std::ops::Range;
use std::sync::LazyLock;
use std::sync::atomic::{AtomicU64, Ordering};
use url::Url;

#[derive(Clone, Debug, PartialEq)]
pub struct Found {
    pub range: Range<usize>,
    pub url: String,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Target {
    Video { id: String, username: String },
    Profile(String),
    Live(String),
    Music { id: String, title: String },
    Search(String),
    Group(lk_dm::GroupInvite),
    Web(String),
}

fn re(pattern: &str) -> Regex {
    Regex::new(pattern).unwrap_or_else(|e| panic!("{e}"))
}

pub fn find(text: &str) -> Vec<Found> {
    static LINK: LazyLock<Regex> = LazyLock::new(|| {
        re(r#"(?i)https?://[^\s<>"]+|www\.[\w-]+\.[^\s<>"]+|(?:[a-z0-9-]+\.)+[a-z]{2,}/[^\s<>"]*|(?P<solo>(?:www\.|m\.)?tiktok\.com)"#)
    });
    let word = |c: char| c.is_alphanumeric() || c == '_';
    let mut out = Vec::new();
    let mut at = 0;
    while let Some(m) = LINK.captures_at(text, at) {
        let all = m.get_match();
        let before = text[..all.start()].chars().next_back();
        let after = text[all.end()..].chars().next();
        let glued = before.is_some_and(|c| word(c) || "@./-".contains(c))
            || m.name("solo").is_some() && after.is_some_and(|c| word(c) || ".-".contains(c));
        if glued {
            at = all.start() + text[all.start()..].chars().next().map_or(1, char::len_utf8);
            continue;
        }
        at = all.end();
        let mut s = all.as_str();
        while let Some(c) = s.chars().next_back() {
            let more = |close: char, open: char| c == close && s.matches(close).count() > s.matches(open).count();
            if !(".,;:!?'*~…»”’\u{2069}".contains(c) || more(')', '(') || more(']', '[')) {
                break;
            }
            s = &s[..s.len() - c.len_utf8()];
        }
        let full = s.get(..4).is_some_and(|h| h.eq_ignore_ascii_case("http")) && s.contains("://");
        let Ok(url) = Url::parse(&if full { s.to_owned() } else { format!("https://{s}") }) else { continue };
        if url.host_str().is_some_and(|h| h.contains('.')) {
            out.push(Found { range: all.start()..all.start() + s.len(), url: url.into() });
        }
    }
    out
}

fn host(url: &Url) -> &str {
    url.host_str().unwrap_or("")
}

pub fn is_tiktok(url: &Url) -> bool {
    let h = host(url);
    ["tiktok.com", "tiktok.me"].iter().any(|d| h.strip_suffix(d).is_some_and(|rest| rest.is_empty() || rest.ends_with('.')))
}

pub(crate) fn is_short(url: &Url) -> bool {
    let h = host(url);
    h == "vm.tiktok.com"
        || h == "vt.tiktok.com"
        || h == "tiktok.me"
        || h.ends_with(".tiktok.me")
        || is_tiktok(url) && url.path().starts_with("/t/")
}

pub fn read(url: &Url) -> Option<Target> {
    static RULES: LazyLock<[Regex; 6]> = LazyLock::new(|| {
        [
            r"^(?:/@([^/]*))?/(?:video|photo)/(\d{8,})/?$",
            r"^/(?:v|embed(?:/v\d)?|player/v1)/(\d{8,})(?:\.html)?/?$",
            r"^/@([\w.]+)/live/?$",
            r"^/@([\w.]+)/?$",
            r"^/music/(?:(.*)-)?(\d{6,})/?$",
            r"^/tag/([^/]+)/?$",
        ]
        .map(re)
    });
    if !is_tiktok(url) {
        return None;
    }
    let path = decode(url.path());
    let arg = |k: &str| url.query_pairs().find(|(q, _)| q == k).map(|(_, v)| v.trim().to_owned());
    if path.starts_with("/messages/group")
        && let Some(invite_id) = arg("invite_id")
    {
        let get = |k: &str| arg(k).unwrap_or_default();
        return Some(Target::Group(lk_dm::GroupInvite {
            conv_id: get("conversation_id"),
            invite_id,
            name: get("group_name"),
            ..Default::default()
        }));
    }
    let [video, embed, live, profile, music, tag] = &*RULES;
    let get = |r: &Regex| r.captures(&path).map(|c| [1, 2].map(|i| c.get(i).map_or(String::new(), |m| m.as_str().to_owned())));
    if let Some([name, id]) = get(video) {
        let known = !name.is_empty() && name.chars().all(|c| c.is_alphanumeric() || "_.".contains(c));
        return Some(Target::Video { id, username: if known { name } else { String::new() } });
    }
    if let Some([id, _]) = get(embed) {
        return Some(Target::Video { id, username: String::new() });
    }
    if let Some([name, _]) = get(live) {
        return Some(Target::Live(name));
    }
    if let Some([name, _]) = get(profile) {
        return Some(Target::Profile(name));
    }
    if let Some([title, id]) = get(music) {
        return Some(Target::Music { id, title: title.replace('-', " ").trim().to_owned() });
    }
    if let Some([t, _]) = get(tag) {
        return Some(Target::Search(format!("#{t}")));
    }
    let q = arg("q").filter(|q| !q.is_empty() && path.starts_with("/search"))?;
    Some(Target::Search(q))
}

fn decode(s: &str) -> String {
    let (mut out, b) = (Vec::with_capacity(s.len()), s.as_bytes());
    let mut i = 0;
    while i < b.len() {
        let hex = (b[i] == b'%').then(|| s.get(i + 1..i + 3)).flatten().and_then(|h| u8::from_str_radix(h, 16).ok());
        out.push(hex.unwrap_or(b[i]));
        i += if hex.is_some() { 3 } else { 1 };
    }
    String::from_utf8_lossy(&out).into_owned()
}

static ASKED: AtomicU64 = AtomicU64::new(0);

pub(crate) fn open(link: &str, cx: &mut AppCtx) {
    let turn = ASKED.fetch_add(1, Ordering::Relaxed) + 1;
    let Ok(url) = Url::parse(link.trim()) else { return };
    if !matches!(url.scheme(), "http" | "https") || host(&url).is_empty() {
        return;
    }
    if let Some(t) = read(&url) {
        return go(t, cx);
    }
    if !is_short(&url) {
        return go(Target::Web(url.into()), cx);
    }
    let (tx, wake) = (cx.clients.sender(), cx.clients.wake.clone());
    lk_net::rt().spawn(async move {
        let target = follow(url).await;
        if ASKED.load(Ordering::Relaxed) == turn {
            let _ = tx.send(Event::Link(target));
            wake();
        }
    });
}

pub(crate) async fn follow(original: Url) -> Target {
    let mut url = original.clone();
    for _ in 0..5 {
        let _ = url.set_scheme("https");
        let Ok(Some(to)) = lk_net::redirect_of(url.as_str()).await else { break };
        let Ok(next) = url.join(&to) else { break };
        if let Some(t) = read(&next) {
            return t;
        }
        if !is_tiktok(&next) {
            break;
        }
        url = next;
    }
    Target::Web(original.into())
}

pub(crate) fn go(target: Target, cx: &mut AppCtx) {
    match target {
        Target::Video { id, username } => cx.go(Go::Video { id, username, comment: String::new() }),
        Target::Profile(name) => cx.go(Go::profile(&name, "", "")),
        Target::Live(name) => cx.go(Go::LiveUser(name)),
        Target::Music { id, title } => cx.go(Go::Music(lk_model::Music { id, title, ..Default::default() })),
        Target::Search(q) => cx.go(Go::Search(q)),
        Target::Group(g) => cx.go(Go::Group(g)),
        Target::Web(url) => browse(&url),
    }
}

pub fn browse(url: &str) {
    if crate::dev::hooks().testing {
        println!("dev: al navegador {url}");
        return;
    }
    lk_desktop::shell::open_url(url);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn enlaces_de_un_texto() {
        let urls = |s: &str| find(s).into_iter().map(|f| (s[f.range].to_owned(), f.url)).collect::<Vec<_>>();
        let same = |s: &str, shown: &str, url: &str| assert_eq!(urls(s), [(shown.to_owned(), url.to_owned())], "{s}");
        same("mira tiktok.com/@user.name", "tiktok.com/@user.name", "https://tiktok.com/@user.name");
        same("https://www.tiktok.com/@user_", "https://www.tiktok.com/@user_", "https://www.tiktok.com/@user_");
        same("mira tiktok.com/@__user__, jaja", "tiktok.com/@__user__", "https://tiktok.com/@__user__");
        same("https://vm.tiktok.com/ZMabc123/ jaja", "https://vm.tiktok.com/ZMabc123/", "https://vm.tiktok.com/ZMabc123/");
        same("entra: discord.gg/abc123!", "discord.gg/abc123", "https://discord.gg/abc123");
        same(
            "(https://es.wikipedia.org/wiki/Sol_(estrella))",
            "https://es.wikipedia.org/wiki/Sol_(estrella)",
            "https://es.wikipedia.org/wiki/Sol_(estrella)",
        );
        same("en tiktok.com, dice", "tiktok.com", "https://tiktok.com/");
        same("www.google.com...", "www.google.com", "https://www.google.com/");
        same("«HTTPS://Ejemplo.com/Año»", "HTTPS://Ejemplo.com/Año", "https://ejemplo.com/A%C3%B1o");
        for none in ["a@b.com/x", "12/24.5/3", "hola.que tal", "x.tiktok.commm", "tiktok.com.ar", "mi-tiktok.com", "https://", "y/o", ""] {
            assert_eq!(find(none), [], "{none}");
        }
        assert_eq!(find("uno.com/a y dos.com/b").len(), 2);
        for odd in ["abc\u{17f}.com/x", "ab\u{212a}.com/x", "a\u{212a}\u{212a}.com/x", "http\u{17f}://a.com/x"] {
            find(odd);
        }
    }

    #[test]
    fn letras_que_parecen_ascii() {
        for text in ["ab\u{212a}.com/x", "abc\u{17f}.com/x", "\u{212a}\u{212a}.com/x", "a\u{17f}\u{17f}.com/x"] {
            for f in find(text) {
                assert!(text.get(f.range).is_some() && f.url.starts_with("https://"), "{text}");
            }
        }
    }

    #[test]
    fn que_abre_cada_uno() {
        let t = |s: &str| read(&Url::parse(s).unwrap());
        let video = |u: &str| Some(Target::Video { id: "7400000000000000001".into(), username: u.into() });
        assert_eq!(t("https://www.tiktok.com/@user.name/video/7400000000000000001?is_from_webapp=1"), video("user.name"));
        assert_eq!(t("https://www.tiktok.com/@/photo/7400000000000000001"), video(""));
        assert_eq!(t("https://m.tiktok.com/v/7400000000000000001.html"), video(""));
        assert_eq!(t("https://www.tiktok.com/embed/v2/7400000000000000001"), video(""));
        assert_eq!(t("https://tiktok.com/@user.name"), Some(Target::Profile("user.name".into())));
        assert_eq!(t("https://tiktok.com/@user_"), Some(Target::Profile("user_".into())));
        assert_eq!(t("https://www.tiktok.com/@user.name/live?x=1"), Some(Target::Live("user.name".into())));
        assert_eq!(
            t("https://www.tiktok.com/music/original-sound-7012345"),
            Some(Target::Music { id: "7012345".into(), title: "original sound".into() })
        );
        assert_eq!(t("https://www.tiktok.com/tag/m%C3%BAsica"), Some(Target::Search("#música".into())));
        assert_eq!(t("https://www.tiktok.com/search/video?q=gatos+negros"), Some(Target::Search("gatos negros".into())));
        assert!(
            matches!(t("https://www.tiktok.com/messages/group?invite_id=1&conversation_id=9&group_name=Los%20del%20barrio"), Some(Target::Group(g)) if (&*g.conv_id, &*g.invite_id, &*g.name) == ("9", "1", "Los del barrio"))
        );
        for web in [
            "https://tiktok.com@evil.com/@x",
            "https://tiktok.com.evil.com/@x",
            "https://eviltiktok.com/@x",
            "https://www.tiktok.com/about",
            "https://vm.tiktok.com/ZMabc/",
        ] {
            assert_eq!(t(web), None, "{web}");
        }
        assert!(is_short(&Url::parse("https://www.tiktok.com/t/ZTabc/").unwrap()));
        assert!(!is_short(&Url::parse("https://evil.com/t/ZTabc/").unwrap()));
    }

    #[test]
    #[ignore = "usa la red"]
    fn sigue_uno_corto() {
        let link = std::env::var("LK_CORTO").expect("LK_CORTO=https://vm.tiktok.com/…");
        println!("{:?}", lk_net::rt().block_on(follow(Url::parse(&link).unwrap())));
    }
}
