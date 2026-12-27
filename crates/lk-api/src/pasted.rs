use crate::json::Json;
use crate::session::CookieMap;
use regex::Regex;
use serde_json::Value;
use std::sync::LazyLock;

pub(crate) fn read(text: &str) -> Option<CookieMap> {
    let text = text.trim_start_matches('\u{feff}').trim().trim_matches('`').trim();
    let ways: [fn(&str) -> Found; 5] = [from_json, from_lines, from_headers, from_quotes, from_pairs];
    ways.iter().find_map(|way| way(text).done())
}

#[derive(Default)]
struct Found(CookieMap);
impl Found {
    fn add(&mut self, name: &str, value: &str, domain: &str) {
        let (name, value) = (name.trim(), value.trim().trim_matches('"'));
        let host = domain.trim_start_matches('.');
        let ours = host.is_empty() || host == "tiktok.com" || host.ends_with(".tiktok.com");
        let odd = |c: char| c.is_whitespace() || c.is_control() || matches!(c, ';' | ',' | '=' | '"' | '{' | '}');
        if !ours || name.is_empty() || name.contains(odd) || value.contains([';', '\r', '\n']) {
            return;
        }
        if !self.0.contains_key(name) || domain == ".tiktok.com" {
            self.0.insert(name.into(), value.into());
        }
    }

    fn header(&mut self, line: &str) {
        for (k, v) in line.split(';').filter_map(|p| p.split_once('=')) {
            self.add(k, v, "");
        }
    }

    fn done(mut self) -> Option<CookieMap> {
        let has = |m: &CookieMap, k: &str| m.get(k).filter(|v| !v.is_empty()).cloned();
        let id = ["sessionid", "sessionid_ss", "sid_tt"].iter().find_map(|k| has(&self.0, k))?;
        self.0.insert("sessionid".into(), id);
        Some(self.0)
    }
}

fn from_json(text: &str) -> Found {
    fn walk(v: &Value, out: &mut Found, depth: u8) {
        match v {
            _ if depth > 6 => {}
            Value::Array(list) => list.iter().for_each(|v| walk(v, out, depth + 1)),
            Value::Object(o) => {
                let name = ["name", "Name", "key"].iter().map(|k| v.str_or(k, "")).find(|n| !n.is_empty());
                if let (Some(name), Some(value)) = (name, o.get("value").or(o.get("Value")).and_then(Value::as_str)) {
                    if name.eq_ignore_ascii_case("cookie") {
                        return out.header(value);
                    }
                    let domain = ["domain", "Domain", "host"].iter().map(|k| v.str_or(k, "")).find(|d| !d.is_empty());
                    return out.add(name, value, domain.unwrap_or(""));
                }
                for (k, v) in o {
                    match v {
                        Value::String(s) if k.eq_ignore_ascii_case("cookie") || k.eq_ignore_ascii_case("cookies") => out.header(s),
                        Value::String(s) => out.add(k, s, ""),
                        Value::Object(i) if i.get("value").is_some_and(Value::is_string) && !i.contains_key("name") => {
                            out.add(k, v.str_or("value", ""), v.str_or("domain", ""))
                        }
                        v => walk(v, out, depth + 1),
                    }
                }
            }
            _ => {}
        }
    }
    let mut out = Found::default();
    match serde_json::from_str::<Value>(text) {
        Ok(Value::String(s)) => return read(&s).map(Found).unwrap_or_default(),
        Ok(v) => walk(&v, &mut out, 0),
        Err(_) => {
            text.lines().filter_map(|l| serde_json::from_str(l.trim().trim_end_matches(',')).ok()).for_each(|v| walk(&v, &mut out, 0))
        }
    }
    out
}

fn from_lines(text: &str) -> Found {
    let mut out = Found::default();
    for line in text.lines() {
        let line = line.trim_start().trim_end_matches(['\r', '\n']);
        let line = line.strip_prefix("#HttpOnly_").unwrap_or(line);
        let flag = |s: &str| s.eq_ignore_ascii_case("true") || s.eq_ignore_ascii_case("false");
        let tabs: Vec<&str> = line.split('\t').collect();
        let words: Vec<&str> = line.split_whitespace().collect();
        let row = if tabs.len() >= 6 { &tabs } else { &words };
        if row.len() >= 6 && flag(row[1]) && flag(row[3]) {
            out.add(row[5], row.get(6).unwrap_or(&""), row[0]);
        } else if tabs.len() >= 2 && !line.starts_with('#') {
            out.add(tabs[0], tabs[1], tabs.get(2).copied().filter(|d| d.contains('.')).unwrap_or(""));
        }
    }
    out
}

fn from_headers(text: &str) -> Found {
    static COOKIE: LazyLock<Regex> =
        LazyLock::new(|| Regex::new(r#"(?im)(?:^|['"\s$])cookies?['"]?\s*[:=]\s*['"]?((?:[^=;'"\r\n]+=[^;'"\r\n]*[; \t]*)+)"#).unwrap());
    static CURL: LazyLock<Regex> = LazyLock::new(|| Regex::new(r#"(?s)(?:\s-b|--cookie)[\s=]+(?:'([^']*)'|"([^"]*)"|(\S+))"#).unwrap());
    static SET: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(?im)set-cookie\s*:?\s*([^\s=;]+=[^;\r\n]*)").unwrap());
    let plain;
    let text = if text.contains("^\"") {
        static CARET: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"\^(.)").unwrap());
        plain = CARET.replace_all(text, "$1").into_owned();
        &plain
    } else {
        text
    };
    let mut out = Found::default();
    for c in CURL.captures_iter(text) {
        out.header((1..4).find_map(|i| c.get(i)).map_or("", |m| m.as_str()));
    }
    SET.captures_iter(text).for_each(|c| out.header(&c[1]));
    COOKIE.captures_iter(text).for_each(|c| out.header(&c[1]));
    out
}

fn from_quotes(text: &str) -> Found {
    static PAIR: LazyLock<Regex> = LazyLock::new(|| Regex::new(r#"['"]?([\w.-]+)['"]?\s*(?::|=>|=)\s*(?:'([^']*)'|"([^"]*)")"#).unwrap());
    let mut out = Found::default();
    for c in PAIR.captures_iter(text) {
        out.add(&c[1], c.get(2).or(c.get(3)).map_or("", |m| m.as_str()), "");
    }
    out
}

fn from_pairs(text: &str) -> Found {
    let mut out = Found::default();
    if text.len() == 32 && text.bytes().all(|b| b.is_ascii_hexdigit()) {
        out.add("sessionid", text, "");
        return out;
    }
    for part in text.split([';', '\n']).map(str::trim) {
        if let Some((k, v)) = part.split_once([':', '=']) {
            out.add(k, v, "");
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::read;

    const ID: &str = "0123456789abcdef0123456789abcdef";

    #[test]
    fn cualquier_formato() {
        let all = [
            r#"[{"domain":".tiktok.com","name":"sessionid","value":"ID"},{"domain":".tiktok.com","name":"msToken","value":"m-1=="}]"#,
            r#"{"url":"https://www.tiktok.com","cookies":[{"name":"sessionid","value":"ID","domain":".tiktok.com"},{"name":"msToken","value":"m-1==","domain":".tiktok.com"}]}"#,
            r#"{"cookies":[{"name":"msToken","value":"m-1==","domain":".tiktok.com"},{"name":"sessionid","value":"ID","domain":".tiktok.com"}],"origins":[]}"#,
            "{\"name\":\"sessionid\",\"value\":\"ID\"}\n{\"name\":\"msToken\",\"value\":\"m-1==\"}",
            r#"{"sessionid":"ID","msToken":"m-1=="}"#,
            r#"{"sessionid":{"value":"ID","domain":".tiktok.com"},"msToken":{"value":"m-1=="}}"#,
            r#"{"Cookie":"sessionid=ID; msToken=m-1=="}"#,
            r#"{"headers":[{"name":"accept","value":"*/*"},{"name":"cookie","value":"sessionid=ID; msToken=m-1=="}]}"#,
            "# Netscape HTTP Cookie File\n\n#HttpOnly_.tiktok.com\tTRUE\t/\tTRUE\t1799999999\tsessionid\tID\n.tiktok.com\tTRUE\t/\tTRUE\t1799999999\tmsToken\tm-1==\n",
            ".tiktok.com TRUE / TRUE 1799999999 sessionid ID\n.tiktok.com TRUE / FALSE 0 msToken m-1==",
            "sessionid\tID\t.tiktok.com\t/\t2027-01-01T00:00:00.000Z\t41\t✓\nmsToken\tm-1==\t.tiktok.com\t/\tSession\t13",
            "sessionid=ID; msToken=m-1==",
            "Cookie: sessionid=ID; msToken=m-1==",
            "GET /api HTTP/2\nHost: www.tiktok.com\nuser-agent: Mozilla/5.0 (X; Y)\ncookie: msToken=m-1==; sessionid=ID\naccept: */*",
            "accept\n*/*\ncookie\nsessionid=ID; msToken=m-1==",
            "set-cookie: sessionid=ID; Path=/; Domain=.tiktok.com; HttpOnly\nset-cookie: msToken=m-1==; Path=/",
            "curl 'https://www.tiktok.com/' \\\n  -H 'accept: */*' \\\n  -H 'cookie: sessionid=ID; msToken=m-1==' \\\n  --compressed",
            "curl 'https://www.tiktok.com/' -b 'sessionid=ID; msToken=m-1==' -H 'accept: */*'",
            "curl ^\"https://www.tiktok.com/^\" ^\n  -H ^\"cookie: sessionid=ID; msToken=m-1==^\" ^\n  --compressed",
            r#"fetch("https://www.tiktok.com/", { "headers": { "accept": "*/*", "cookie": "sessionid=ID; msToken=m-1==" } });"#,
            "cookies = {'sessionid': 'ID', 'msToken': 'm-1=='}",
            "sessionid=ID\nmsToken=m-1==",
            "sessionid: ID\nmsToken: m-1==",
            "\u{feff}```\nsessionid=ID; msToken=m-1==\n```",
        ];
        let wrong: Vec<&str> = all
            .into_iter()
            .filter(|text| {
                let ck = read(&text.replace("ID", ID)).unwrap_or_default();
                let of = |k: &str| ck.get(k).map(String::as_str);
                (of("sessionid"), of("msToken")) != (Some(ID), Some("m-1=="))
            })
            .collect();
        assert!(wrong.is_empty(), "no se entendió bien: {wrong:#?}");
        assert_eq!(read(ID).unwrap()["sessionid"], ID);
        assert_eq!(read(&format!("sid_tt={ID}")).unwrap()["sessionid"], ID);
    }

    #[test]
    fn solo_las_de_tiktok() {
        let text = format!(
            ".otra.com\tTRUE\t/\tTRUE\t0\tsessionid\tajena\n.google.com\tTRUE\t/\tTRUE\t0\tSID\tx\nwww.tiktok.com\tFALSE\t/\tTRUE\t0\tmsToken\tvieja\n.tiktok.com\tTRUE\t/\tTRUE\t0\tmsToken\tnueva\n.tiktok.com\tTRUE\t/\tTRUE\t0\tsessionid\t{ID}"
        );
        let ck = read(&text).unwrap();
        assert_eq!((ck.len(), ck["sessionid"].as_str(), ck["msToken"].as_str()), (2, ID, "nueva"));
        for none in [
            "",
            "nada",
            "{}",
            "[]",
            "sessionid=",
            "sessionid=;",
            ".eviltiktok.com\tTRUE\t/\tTRUE\t0\tsessionid\tx",
            "{\"a\":[[[[[[[[1]]]]]]]]}",
        ] {
            assert!(read(none).is_none(), "{none}");
        }
    }
}
