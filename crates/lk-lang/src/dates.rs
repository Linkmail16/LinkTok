use chrono::{DateTime, Datelike, Local, TimeZone, Timelike};
use std::fmt::Write;

struct Names {
    time: &'static str,
    half: [&'static str; 2],
    lists: [&'static str; 4],
}

fn names(code: &str) -> Option<Names> {
    let line = include_str!("fechas.tsv").lines().find(|l| l.split('\t').next() == Some(code))?;
    let mut f = line.split('\t').skip(1);
    let mut next = || f.next().unwrap_or("");
    Some(Names { time: next(), half: [next(), next()], lists: [next(), next(), next(), next()] })
}

pub fn date(ms: i64, format: &str) -> String {
    at(ms, format, crate::code())
}

pub fn time(ms: i64) -> String {
    let code = crate::code();
    at(ms, names(code).map_or("H:mm", |n| n.time), code)
}

pub fn day_month(ms: i64, year: bool) -> String {
    let code = crate::code();
    let format = match (code, year) {
        ("ja" | "zh-Hans" | "zh-Hant", true) => "yyyy年M月d日",
        ("ja" | "zh-Hans" | "zh-Hant", false) => "M月d日",
        ("ko", true) => "yyyy년 M월 d일",
        ("ko", false) => "M월 d일",
        ("en", true) => "MMM d, yyyy",
        ("en", false) => "MMM d",
        (_, true) => "d MMM yyyy",
        (_, false) => "d MMM",
    };
    at(ms, format, code)
}

fn at(ms: i64, format: &str, code: &str) -> String {
    let t: DateTime<Local> = Local.timestamp_millis_opt(ms).earliest().unwrap_or_default();
    let Some(names) = names(code).or_else(|| self::names("es")) else { return String::new() };
    let name = |list: usize, i: u32| names.lists[list].split('|').nth(i as usize).unwrap_or("");
    let (month, day) = (t.month0(), t.weekday().num_days_from_monday());
    let twelve = format.to_ascii_lowercase().contains("ap");
    let hour = if twelve { t.hour12().1 } else { t.hour() };
    let mut out = String::new();
    let mut rest = format;
    while let Some(c) = rest.chars().next() {
        let run = rest.len() - rest.trim_start_matches(c).len();
        let used = match (c, run) {
            ('\'', _) => {
                let quoted = rest[1..].split('\'').next().unwrap_or("");
                out.push_str(quoted);
                quoted.len() + 2
            }
            ('A' | 'a', _) if rest[1..].starts_with(['p', 'P']) => {
                out.push_str(names.half[usize::from(t.hour() >= 12)]);
                2
            }
            ('d', 4..) => {
                out.push_str(name(3, day));
                4
            }
            ('d', 3) => {
                out.push_str(name(2, day));
                3
            }
            ('d', 2) => {
                _ = write!(out, "{:02}", t.day());
                2
            }
            ('d', _) => {
                _ = write!(out, "{}", t.day());
                1
            }
            ('M', 4..) => {
                out.push_str(name(1, month));
                4
            }
            ('M', 3) => {
                out.push_str(name(0, month));
                3
            }
            ('M', 2) => {
                _ = write!(out, "{:02}", month + 1);
                2
            }
            ('M', _) => {
                _ = write!(out, "{}", month + 1);
                1
            }
            ('y', 4..) => {
                _ = write!(out, "{}", t.year());
                4
            }
            ('y', 2..) => {
                _ = write!(out, "{:02}", t.year() % 100);
                2
            }
            ('H' | 'h', 2..) => {
                _ = write!(out, "{hour:02}");
                2
            }
            ('H' | 'h', _) => {
                _ = write!(out, "{hour}");
                1
            }
            ('m', 2..) => {
                _ = write!(out, "{:02}", t.minute());
                2
            }
            ('m', _) => {
                _ = write!(out, "{}", t.minute());
                1
            }
            _ => {
                out.push(c);
                c.len_utf8()
            }
        };
        rest = rest.get(used..).unwrap_or("");
    }
    out
}
