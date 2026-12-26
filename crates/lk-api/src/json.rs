use serde_json::Value;
use std::fmt::Write;

static NULL: Value = Value::Null;

pub(crate) trait Json {
    fn at(&self, key: &str) -> &Value;
    fn text(&self, key: &str) -> String;
    fn str_or<'a>(&'a self, key: &str, or: &'a str) -> &'a str;
    fn int(&self, key: &str) -> i32 {
        self.int_or(key, 0)
    }

    fn int_or(&self, key: &str, or: i32) -> i32;
    fn big(&self, key: &str) -> i64;
    fn num(&self, key: &str) -> i64;
    fn flag(&self, key: &str) -> bool;
    fn list(&self, key: &str) -> &[Value];
    fn any_text(&self, key: &str) -> String;
    fn any_num(&self, key: &str) -> i64;
    fn has(&self, key: &str) -> bool;
}

fn as_int(v: &Value) -> Option<i64> {
    v.as_i64().or_else(|| v.as_f64().filter(|f| f.fract() == 0.0 && f.abs() < 9.2e18).map(|f| f as i64))
}

pub(crate) fn any_text(v: &Value) -> String {
    match v {
        Value::String(s) => s.clone(),
        Value::Number(_) => as_int(v).map_or_else(|| v.to_string(), |n| n.to_string()),
        Value::Bool(b) => b.to_string(),
        _ => String::new(),
    }
}

pub(crate) fn any_num(v: &Value) -> i64 {
    match v {
        Value::String(s) => s.trim().parse().unwrap_or(0),
        Value::Bool(b) => i64::from(*b),
        _ => v.as_i64().or_else(|| v.as_f64().map(|f| f.round() as i64)).unwrap_or(0),
    }
}

impl Json for Value {
    fn at(&self, key: &str) -> &Value {
        self.get(key).unwrap_or(&NULL)
    }

    fn text(&self, key: &str) -> String {
        self.str_or(key, "").to_owned()
    }

    fn str_or<'a>(&'a self, key: &str, or: &'a str) -> &'a str {
        self.at(key).as_str().unwrap_or(or)
    }

    fn int_or(&self, key: &str, or: i32) -> i32 {
        as_int(self.at(key)).and_then(|n| i32::try_from(n).ok()).unwrap_or(or)
    }

    fn big(&self, key: &str) -> i64 {
        as_int(self.at(key)).unwrap_or(0)
    }

    fn num(&self, key: &str) -> i64 {
        let v = self.at(key);
        v.as_i64().or_else(|| v.as_f64().map(|f| f as i64)).unwrap_or(0)
    }

    fn flag(&self, key: &str) -> bool {
        self.at(key).as_bool().unwrap_or(false)
    }

    fn list(&self, key: &str) -> &[Value] {
        self.at(key).as_array().map_or(&[], Vec::as_slice)
    }

    fn any_text(&self, key: &str) -> String {
        any_text(self.at(key))
    }

    fn any_num(&self, key: &str) -> i64 {
        any_num(self.at(key))
    }

    fn has(&self, key: &str) -> bool {
        self.get(key).is_some()
    }
}

pub(crate) fn object(data: &[u8]) -> Value {
    lk_net::web::json_object(data)
}

pub(crate) fn compact(v: &Value) -> String {
    let mut out = String::new();
    write_value(&mut out, v);
    out
}

fn write_value(out: &mut String, v: &Value) {
    match v {
        Value::Array(list) => {
            out.push('[');
            for (i, x) in list.iter().enumerate() {
                if i > 0 {
                    out.push(',');
                }
                write_value(out, x);
            }
            out.push(']');
        }
        Value::Object(map) => {
            let mut keys: Vec<_> = map.iter().collect();
            keys.sort_by(|a, b| a.0.cmp(b.0));
            out.push('{');
            for (i, (k, x)) in keys.into_iter().enumerate() {
                if i > 0 {
                    out.push(',');
                }
                let _ = write!(out, "{}:", Value::String(k.clone()));
                write_value(out, x);
            }
            out.push('}');
        }
        Value::Number(_) => match as_int(v) {
            Some(n) => drop(write!(out, "{n}")),
            None => drop(write!(out, "{v}")),
        },
        _ => drop(write!(out, "{v}")),
    }
}

pub(crate) fn enc(s: &str) -> String {
    lk_net::sign::percent_encode(s, "")
}

pub(crate) fn dec(s: &str) -> String {
    let b = s.as_bytes();
    let (mut out, mut i) = (Vec::with_capacity(b.len()), 0);
    while i < b.len() {
        let hex = (b[i] == b'%').then(|| b.get(i + 1..i + 3)).flatten();
        match hex.and_then(|h| std::str::from_utf8(h).ok()).and_then(|h| u8::from_str_radix(h, 16).ok()) {
            Some(x) => {
                out.push(x);
                i += 3;
            }
            None => {
                out.push(b[i]);
                i += 1;
            }
        }
    }
    String::from_utf8_lossy(&out).into_owned()
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn como_qt() {
        assert_eq!(compact(&json!({"b": 1.0, "a": ["ñ\"", 1766700000000i64], "c": {}})), r#"{"a":["ñ\"",1766700000000],"b":1,"c":{}}"#);
        assert_eq!(enc("a b/ñ~"), "a%20b%2F%C3%B1~");
        assert_eq!(dec("a%20b%2F%C3%B1%zz"), "a b/ñ%zz");
        let v = json!({"n": 3e9, "s": "7", "f": 1.5});
        assert_eq!((v.int("n"), v.big("n"), v.any_num("s"), v.int_or("f", 4), v.int("s")), (0, 3_000_000_000, 7, 4, 0));
    }
}
