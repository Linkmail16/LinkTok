use chrono::{Local, TimeZone};

#[test]
fn como_qt() {
    let qt: serde_json::Value = serde_json::from_str(include_str!("datos/fechas_qt.json")).unwrap();
    let formats: Vec<&str> = qt["formatos"].as_array().unwrap().iter().map(|f| f.as_str().unwrap()).collect();
    let mut bad = Vec::new();
    for info in lk_lang::ALL {
        lk_lang::set(info.code);
        assert_eq!(lk_lang::code(), info.code);
        for case in qt["casos"][info.code].as_array().unwrap() {
            let n = |i: usize| case[0][i].as_u64().unwrap() as u32;
            let ms = Local.with_ymd_and_hms(n(0) as i32, n(1) + 1, n(2), n(3), n(4), 0).unwrap().timestamp_millis();
            let mut check = |what: &str, ours: String, qt: &serde_json::Value| {
                if Some(ours.as_str()) != qt.as_str() {
                    bad.push(format!("{} {what}: {ours:?}, Qt {qt}", info.code));
                }
            };
            for (i, f) in formats.iter().enumerate() {
                check(f, lk_lang::date(ms, f), &case[i + 1]);
            }
            check("hora", lk_lang::time(ms), &case[formats.len() + 1]);
        }
    }
    assert!(bad.is_empty(), "{}", bad.join("\n"));
    let ms = Local.with_ymd_and_hms(2025, 12, 24, 21, 5, 0).unwrap().timestamp_millis();
    for (code, short, long) in [
        ("es", "24 dic", "24 dic 2025"),
        ("en", "Dec 24", "Dec 24, 2025"),
        ("ja", "12月24日", "2025年12月24日"),
        ("ko", "12월 24일", "2025년 12월 24일"),
    ] {
        lk_lang::set(code);
        assert_eq!((lk_lang::day_month(ms, false).as_str(), lk_lang::day_month(ms, true).as_str()), (short, long));
    }
}
