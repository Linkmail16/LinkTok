use chrono::{Local, Offset};
use std::sync::{LazyLock, OnceLock};

static PRETENDED: OnceLock<(&str, &str, i32)> = OnceLock::new();
#[doc(hidden)]
pub fn pretend(country: &'static str, zone: &'static str, offset: i32) {
    let _ = PRETENDED.set((country, zone, offset));
}

pub fn system_region() -> Option<&'static str> {
    static SYSTEM: LazyLock<Option<String>> = LazyLock::new(read_region);
    PRETENDED.get().map(|p| p.0).or(SYSTEM.as_deref())
}

pub fn region(account: &str) -> String {
    country(account).unwrap_or_else(|| system_region().unwrap_or("US").into())
}

pub fn time_zone() -> &'static str {
    static ZONE: LazyLock<String> = LazyLock::new(|| iana_time_zone::get_timezone().unwrap_or_else(|_| "UTC".into()));
    PRETENDED.get().map_or(&ZONE, |p| p.1)
}

pub fn time_zone_in_url() -> String {
    time_zone().replace('/', "%2F")
}

pub fn utc_offset() -> i32 {
    PRETENDED.get().map_or_else(|| Local::now().offset().fix().local_minus_utc(), |p| p.2)
}

pub fn country(code: &str) -> Option<String> {
    (code.len() == 2 && code.bytes().all(|b| b.is_ascii_alphabetic())).then(|| code.to_ascii_uppercase())
}

pub fn country_name(code: &str) -> String {
    match read_name(code).filter(|n| !n.is_empty() && n != code) {
        Some(name) => format!("{name} ({code})"),
        None => code.into(),
    }
}

#[cfg(windows)]
fn read_name(code: &str) -> Option<String> {
    use windows::Win32::Globalization::{GEO_FRIENDLYNAME, GetGeoInfoEx};
    let mut out = [0u16; 128];
    let n = unsafe { GetGeoInfoEx(&windows::core::HSTRING::from(code), GEO_FRIENDLYNAME, Some(&mut out)) };
    Some(String::from_utf16_lossy(&out[..usize::try_from(n).ok()?.checked_sub(1)?]))
}

#[cfg(not(windows))]
fn read_name(_code: &str) -> Option<String> {
    None
}

pub(crate) fn spanish(country: Option<&str>) -> (&'static str, &'static str) {
    match country {
        Some("ES") => ("es-ES", "es-ES,es;q=0.9"),
        Some("US") => ("es-US", "es-US,es-419;q=0.9,es;q=0.8"),
        _ => ("es-419", "es-419,es;q=0.9"),
    }
}

#[cfg(windows)]
fn read_region() -> Option<String> {
    use windows::Win32::Globalization::GetUserDefaultGeoName;
    let mut out = [0u16; 16];
    let n = unsafe { GetUserDefaultGeoName(&mut out) };
    country(&String::from_utf16_lossy(&out[..usize::try_from(n).ok()?.checked_sub(1)?]))
}

#[cfg(not(windows))]
fn read_region() -> Option<String> {
    let of = |v: String| country(v.split(['.', '@']).next()?.split('_').nth(1)?);
    ["LC_ALL", "LC_MONETARY", "LC_TIME", "LANG"].iter().find_map(|k| of(std::env::var(k).ok()?))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn paises() {
        assert_eq!((country("co"), country("US")), (Some("CO".into()), Some("US".into())));
        assert_eq!((country(""), country("419"), country("c1"), country("ñ")), (None, None, None, None));
        assert!(read_region().is_none_or(|c| country(&c).is_some()));
        assert!(country_name("CO").contains("CO") && country_name("ZZ").contains("ZZ"));
        assert!(iana_time_zone::get_timezone().is_ok_and(|z| !z.is_empty()));
    }

    #[test]
    fn manda_la_cuenta() {
        pretend("MX", "America/Mexico_City", -6 * 3600);
        assert_eq!((time_zone_in_url().as_str(), utc_offset()), ("America%2FMexico_City", -21600));
        assert_eq!([region("fr"), region("no es un país"), region("")], ["FR", "MX", "MX"]);
    }

    #[test]
    fn el_espanol_de_cada_pais() {
        assert_eq!([Some("ES"), Some("US"), Some("CO"), None].map(|c| spanish(c).0), ["es-ES", "es-US", "es-419", "es-419"]);
    }
}
