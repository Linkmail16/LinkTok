use chrono::{DateTime, Datelike, Local, TimeZone};
use lk_lang::tr;

pub fn now_ms() -> i64 {
    Local::now().timestamp_millis()
}

fn at(ms: i64) -> DateTime<Local> {
    Local.timestamp_millis_opt(ms).earliest().unwrap_or_default()
}

pub fn short(ms: i64) -> String {
    if ms == 0 { String::new() } else { short_at(ms, Local::now()) }
}

fn short_at(ms: i64, now: DateTime<Local>) -> String {
    let d = at(ms);
    if d.date_naive() == now.date_naive() {
        return lk_lang::time(ms);
    }
    if (now - d).num_milliseconds() < 7 * 86_400_000 {
        return lk_lang::date(ms, "ddd");
    }
    lk_lang::day_month(ms, d.year() != now.year())
}

pub fn long(ms: i64) -> String {
    long_at(ms, Local::now())
}

fn long_at(ms: i64, now: DateTime<Local>) -> String {
    if at(ms).date_naive() == now.date_naive() {
        return tr!("Hoy %1", lk_lang::time(ms));
    }
    format!("{} {}", lk_lang::day_month(ms, true), lk_lang::time(ms))
}

pub fn seen(ms: i64, now: i64) -> String {
    match (now - ms).div_euclid(60_000) {
        ..1 => tr!("activo ahora en el chat").into(),
        min @ 1..60 => tr!("activo aquí hace %n min", n = min),
        _ => tr!("activo aquí %1", short(ms)),
    }
}

pub fn call(ms: i64) -> String {
    let t = (ms + 500) / 1000;
    let (h, m, s) = (t / 3600, t % 3600 / 60, t % 60);
    if h > 0 { format!("{h}:{m:02}:{s:02}") } else { format!("{m}:{s:02}") }
}

pub fn typing(names: &[String]) -> String {
    match names {
        [] => tr!("Escribiendo…").into(),
        [a] => tr!("%1 está escribiendo…", a),
        [a, b] => tr!("%1 y %2 están escribiendo…", a, b),
        [a, rest @ ..] => tr!("%1 y %n más están escribiendo…", n = rest.len(), a),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn como_en_la_original() {
        let day = |y, m, d, h, min| Local.with_ymd_and_hms(y, m, d, h, min, 0).unwrap();
        let now = day(2026, 12, 26, 10, 0);
        let all = [day(2026, 12, 26, 9, 5), day(2026, 12, 23, 9, 5), day(2026, 9, 3, 9, 5), day(2025, 12, 31, 9, 5)]
            .map(|d| d.timestamp_millis());
        assert_eq!(all.map(|d| short_at(d, now)), ["9:05", "mié", "3 sept", "31 dic 2025"]);
        assert_eq!(all.map(|d| long_at(d, now)), ["Hoy 9:05", "23 dic 2026 9:05", "3 sept 2026 9:05", "31 dic 2025 9:05"]);
        assert_eq!([seen(1000, 2000), seen(0, 600_000)], ["activo ahora en el chat", "activo aquí hace 10 min"]);
        assert_eq!([call(63_400), call(3_723_000)], ["1:03", "1:02:03"]);
        assert_eq!(typing(&["Ana".into(), "Luis".into(), "Eva".into()]), "Ana y 2 más están escribiendo…");
    }
}
