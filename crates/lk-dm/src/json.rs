use serde_json::Value;

pub fn parse(b: &[u8]) -> Value {
    if b.is_empty() {
        return Value::Null;
    }
    serde_json::from_slice(b).or_else(|_| serde_json::from_slice(&mend(b))).unwrap_or(Value::Null)
}

fn mend(b: &[u8]) -> Vec<u8> {
    let unit = |p: usize| -> Option<u32> {
        let s = b.get(p..p + 6)?;
        (s[0] == b'\\' && s[1] == b'u').then(|| u32::from_str_radix(std::str::from_utf8(&s[2..]).ok()?, 16).ok())?
    };
    let (mut out, mut p, mut inside) = (Vec::with_capacity(b.len() + 16), 0, false);
    while p < b.len() {
        match b[p] {
            b'\\' => match unit(p) {
                Some(0xd800..=0xdbff) if matches!(unit(p + 6), Some(0xdc00..=0xdfff)) => {
                    out.extend_from_slice(&b[p..p + 12]);
                    p += 12;
                }
                Some(u) => {
                    out.extend_from_slice(if (0xd800..=0xdfff).contains(&u) { &b"\\ufffd"[..] } else { &b[p..p + 6] });
                    p += 6;
                }
                None if b.get(p + 1).is_some_and(|c| *c >= 0x20 && !b"\"\\/bfnrtu".contains(c)) => p += 1,
                None => {
                    out.extend_from_slice(&b[p..(p + 2).min(b.len())]);
                    p += 2;
                }
            },
            c => {
                inside ^= c == b'"';
                if inside && c < 0x20 {
                    out.extend_from_slice(format!("\\u{c:04x}").as_bytes());
                } else {
                    out.push(c);
                }
                p += 1;
            }
        }
    }
    out
}

pub trait Js {
    fn text(&self) -> String;
    fn int(&self, def: i32) -> i32;
    fn num(&self) -> f64;
    fn list(&self) -> &[Value];
    fn flag(&self) -> bool;
    fn any(&self) -> String;
    fn has(&self, key: &str) -> bool;
}

impl Js for Value {
    fn text(&self) -> String {
        self.as_str().unwrap_or_default().to_owned()
    }

    fn int(&self, def: i32) -> i32 {
        match self {
            Value::Number(n) => match n.as_i64() {
                Some(v) => i32::try_from(v).unwrap_or(def),
                None => n.as_f64().filter(|f| f.fract() == 0.0 && f.abs() <= f64::from(i32::MAX)).map_or(def, |f| f as i32),
            },
            _ => def,
        }
    }

    fn num(&self) -> f64 {
        self.as_f64().unwrap_or(0.0)
    }

    fn list(&self) -> &[Value] {
        self.as_array().map_or(&[], Vec::as_slice)
    }

    fn flag(&self) -> bool {
        self.as_bool().unwrap_or(false)
    }

    fn any(&self) -> String {
        match self {
            Value::String(s) => s.clone(),
            Value::Number(n) => n.to_string(),
            Value::Bool(b) => b.to_string(),
            _ => String::new(),
        }
    }

    fn has(&self, key: &str) -> bool {
        self.get(key).is_some()
    }
}

pub fn first_url(o: &Value, key: &str) -> String {
    let list = o[key]["url_list"].list();
    list.iter()
        .find(|v| {
            let path = v.as_str().unwrap_or_default().split('?').next().unwrap_or_default();
            [".jpeg", ".jpg", ".png"].iter().any(|e| path.ends_with(e))
        })
        .or(list.first())
        .map(Js::text)
        .unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn como_qt() {
        assert_eq!(parse(br#"{"a":"x\ud83d","b":"\ud83d\ude00\\u"}"#)["a"], "x\u{fffd}");
        assert_eq!(parse(b"{\"a\":\"x\ny\"}")["a"], "x\ny");
        assert_eq!(parse(br#"{"a":"x\q\"\n"}"#)["a"], "xq\"\n");
        assert!(parse(b"{mal").is_null());
        let o = parse(br#"{"n":5.0,"m":5.5,"s":"7","g":7123456789012345678}"#);
        assert_eq!((o["n"].int(-1), o["m"].int(-1), o["s"].int(-1), o["g"].int(-1)), (5, -1, -1, -1));
        assert_eq!((o["g"].any(), o["s"].any(), o["zz"].any()), ("7123456789012345678".into(), "7".into(), String::new()));
    }
}
