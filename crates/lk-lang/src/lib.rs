mod dates;
mod lists;
pub mod place;

pub use dates::{date, day_month, time};
pub use lists::list;
use serde_json::Value;
use std::collections::HashMap;
use std::fmt::Display;
use std::sync::atomic::{AtomicPtr, Ordering};
use std::sync::{LazyLock, Mutex, RwLock};

pub struct Info {
    pub code: &'static str,
    server: &'static str,
    browser: &'static str,
    pub name: &'static str,
    pub english: &'static str,
    json: &'static str,
}

macro_rules! languages {
    ($($code:literal $server:literal $browser:literal $name:literal $english:literal)*) => {
        pub const ALL: &[Info] = &[$(Info {
            code: $code, server: $server, browser: $browser, name: $name, english: $english,
            json: include_str!(concat!(env!("OUT_DIR"), "/", $code, ".json")),
        }),*];
    };
}
languages! {
    "id" "id-ID" "id-ID" "Bahasa Indonesia" "Indonesian"
    "ms" "ms-MY" "ms-MY" "Bahasa Melayu" "Malay"
    "ca" "ca-ES" "ca-ES" "Català" "Catalan"
    "cs" "cs-CZ" "cs-CZ" "Čeština" "Czech"
    "da" "da-DK" "da-DK" "Dansk" "Danish"
    "de" "de-DE" "de-DE" "Deutsch" "German"
    "en" "en" "en-US" "English" "English"
    "es" "es" "es-US" "Español" "Spanish"
    "fil" "fil-PH" "fil-PH" "Filipino" "Filipino"
    "fr" "fr" "fr-FR" "Français" "French"
    "it" "it-IT" "it-IT" "Italiano" "Italian"
    "hu" "hu-HU" "hu-HU" "Magyar" "Hungarian"
    "nl" "nl-NL" "nl-NL" "Nederlands" "Dutch"
    "nb" "nb-NO" "nb-NO" "Norsk bokmål" "Norwegian"
    "pl" "pl-PL" "pl-PL" "Polski" "Polish"
    "pt-BR" "pt-BR" "pt-BR" "Português (Brasil)" "Portuguese (Brazil)"
    "pt-PT" "pt-PT" "pt-PT" "Português (Portugal)" "Portuguese (Portugal)"
    "ro" "ro-RO" "ro-RO" "Română" "Romanian"
    "fi" "fi-FI" "fi-FI" "Suomi" "Finnish"
    "sv" "sv-SE" "sv-SE" "Svenska" "Swedish"
    "vi" "vi-VN" "vi-VN" "Tiếng Việt" "Vietnamese"
    "tr" "tr-TR" "tr-TR" "Türkçe" "Turkish"
    "el" "el-GR" "el-GR" "Ελληνικά" "Greek"
    "bg" "bg-BG" "bg-BG" "Български" "Bulgarian"
    "ru" "ru-RU" "ru-RU" "Русский" "Russian"
    "uk" "uk-UA" "uk-UA" "Українська" "Ukrainian"
    "he" "he-IL" "he-IL" "עברית" "Hebrew"
    "ar" "ar" "ar" "العربية" "Arabic"
    "fa" "en" "fa-IR" "فارسی" "Persian"
    "ur" "ur" "ur-PK" "اردو" "Urdu"
    "hi" "hi-IN" "hi-IN" "हिन्दी" "Hindi"
    "bn" "bn-IN" "bn-IN" "বাংলা" "Bengali"
    "th" "th-TH" "th-TH" "ไทย" "Thai"
    "ko" "ko-KR" "ko-KR" "한국어" "Korean"
    "ja" "ja-JP" "ja" "日本語" "Japanese"
    "zh-Hans" "zh-Hans" "zh-CN" "简体中文" "Chinese (Simplified)"
    "zh-Hant" "zh-Hant-TW" "zh-TW" "繁體中文" "Chinese (Traditional)"
}

pub fn find(code: &str) -> Option<&'static Info> {
    ALL.iter().find(|i| i.code == code)
}

type Texts = HashMap<String, Vec<String>>;
struct Table {
    info: &'static Info,
    texts: [Option<(&'static str, &'static Texts)>; 2],
    accept: &'static str,
}

fn texts(info: &'static Info) -> (&'static str, &'static Texts) {
    static READ: Mutex<Vec<(&'static str, &'static Texts)>> = Mutex::new(Vec::new());
    let mut read = READ.lock().unwrap_or_else(|e| e.into_inner());
    if let Some(t) = read.iter().find(|t| t.0 == info.code) {
        return *t;
    }
    let json: serde_json::Map<String, Value> = serde_json::from_str(info.json).unwrap_or_default();
    let all = json.into_iter().filter_map(|(key, v)| {
        let form = |v: Value| if let Value::String(s) = v { Some(aligned(s, info.code)) } else { None };
        let forms: Vec<String> =
            if let Value::Array(a) = v { a.into_iter().filter_map(form).collect() } else { form(v).into_iter().collect() };
        (!forms.is_empty()).then_some((key, forms))
    });
    let t: (_, &'static Texts) = (info.code, Box::leak(Box::new(all.collect())));
    read.push(t);
    t
}

fn is_rtl_char(c: char) -> bool {
    use unicode_bidi::BidiClass::{AL, R};
    matches!(unicode_bidi::bidi_class(c), R | AL)
}

fn aligned(s: String, lang: &str) -> String {
    let first = s.chars().next().is_some_and(is_rtl_char);
    if is_rtl_code(lang) && !first && s.chars().any(is_rtl_char) { format!("\u{200F}{s}") } else { s }
}

fn is_rtl_code(code: &str) -> bool {
    matches!(code, "ar" | "he" | "fa" | "ur")
}

static CURRENT: AtomicPtr<Table> = AtomicPtr::new(std::ptr::null_mut());
static CHOSEN: RwLock<String> = RwLock::new(String::new());
static SPANISH: LazyLock<Table> = LazyLock::new(|| table(find("es").unwrap_or(&ALL[0])));

fn table(info: &'static Info) -> Table {
    let english = find("en").filter(|_| info.code != "en" && info.code != "es").map(texts);
    Table { info, texts: [Some(texts(info)), english], accept: Box::leak(accept(info.browser).into_boxed_str()) }
}
thread_local!(static HERE: std::cell::Cell<Option<&'static Table>> = const { std::cell::Cell::new(None) });
#[doc(hidden)]
pub fn only_here(code: Option<&str>) {
    HERE.set(code.and_then(find).map(|i| &*Box::leak(Box::new(table(i)))));
}

fn current() -> &'static Table {
    if let Some(t) = HERE.get() {
        return t;
    }
    unsafe { CURRENT.load(Ordering::Acquire).as_ref() }.unwrap_or(&SPANISH)
}

pub fn forced() -> Option<String> {
    std::env::var("LK_DEV_LANG").ok().filter(|v| !v.is_empty())
}

pub fn start(chosen: &str) {
    apply(&forced().unwrap_or_else(|| chosen.to_owned()));
}

pub fn set(chosen: &str) -> bool {
    let known = chosen == "auto" || find(chosen).is_some();
    if !known || self::chosen() == chosen {
        return false;
    }
    apply(chosen);
    true
}

fn apply(chosen: &str) {
    let info = find(chosen);
    *CHOSEN.write().unwrap_or_else(|e| e.into_inner()) = if info.is_some() { chosen.into() } else { "auto".into() };
    let new = Box::leak(Box::new(table(info.unwrap_or_else(system))));
    CURRENT.store(new, Ordering::Release);
}

pub fn chosen() -> String {
    let c = CHOSEN.read().unwrap_or_else(|e| e.into_inner());
    if c.is_empty() { "auto".into() } else { c.clone() }
}

pub fn code() -> &'static str {
    current().info.code
}

pub fn name() -> &'static str {
    current().info.name
}

pub fn rtl() -> bool {
    is_rtl_code(code())
}

pub fn server() -> &'static str {
    current().info.server
}

pub fn browser() -> &'static str {
    if current().info.code == "es" { place::spanish(place::system_region()).0 } else { current().info.browser }
}

pub fn accept_language() -> &'static str {
    if current().info.code == "es" { place::spanish(place::system_region()).1 } else { current().accept }
}

fn accept(first: &str) -> String {
    let base = first.split('-').next().unwrap_or(first);
    let mut tags = vec![first];
    for t in [base, "en-US", "en"] {
        if !tags.contains(&t) {
            tags.push(t);
        }
    }
    let rest = tags.iter().enumerate().skip(1).map(|(i, t)| format!(",{t};q=0.{}", 10 - i));
    std::iter::once(first.to_owned()).chain(rest).collect()
}

#[cfg(windows)]
fn system_tags() -> Vec<String> {
    use windows::Win32::Globalization::{GetUserPreferredUILanguages, MUI_LANGUAGE_NAME};
    use windows::core::PWSTR;
    let (mut count, mut len) = (0, 0);
    let mut out = Vec::new();
    unsafe {
        if GetUserPreferredUILanguages(MUI_LANGUAGE_NAME, &mut count, None, &mut len).is_ok() {
            out.resize(len as usize, 0u16);
            let p = PWSTR(out.as_mut_ptr());
            if GetUserPreferredUILanguages(MUI_LANGUAGE_NAME, &mut count, Some(p), &mut len).is_err() {
                out.clear();
            }
        }
    }
    out.split(|c| *c == 0).filter(|s| !s.is_empty()).map(String::from_utf16_lossy).collect()
}

#[cfg(not(windows))]
fn system_tags() -> Vec<String> {
    let v = |k| std::env::var(k).ok().filter(|v| !v.is_empty());
    let all = v("LANGUAGE").or_else(|| v("LC_ALL")).or_else(|| v("LC_MESSAGES")).or_else(|| v("LANG")).unwrap_or_default();
    all.split(':').map(|t| t.split('.').next().unwrap_or(t).to_owned()).collect()
}

fn system() -> &'static Info {
    static TAGS: LazyLock<Vec<String>> = LazyLock::new(system_tags);
    find(code_for(&TAGS)).unwrap_or(&ALL[0])
}

pub fn system_name() -> &'static str {
    system().name
}

fn code_for(tags: &[String]) -> &'static str {
    for tag in tags {
        let tag = tag.replace('_', "-");
        if let Some(i) = find(&tag) {
            return i.code;
        }
        let base = tag.split('-').next().unwrap_or("");
        let has = |s: &[&str]| s.iter().any(|s| tag.contains(s));
        match base {
            "zh" => return if has(&["Hant", "TW", "HK", "MO"]) { "zh-Hant" } else { "zh-Hans" },
            "pt" => return if has(&["BR"]) || !tag.contains('-') { "pt-BR" } else { "pt-PT" },
            "no" | "nn" => return "nb",
            "tl" => return "fil",
            _ => {}
        }
        if let Some(i) = find(base) {
            return i.code;
        }
    }
    "en"
}

#[macro_export]
macro_rules! tr {
    ($key:literal) => { $crate::text($key) };
    ($key:literal, n = $n:expr $(, $arg:expr)* $(,)?) => {{
        let n = $n as i64;
        $crate::fill($crate::plural($key, n), Some(n), &[$(&$arg),*])
    }};
    ($key:literal, $($arg:expr),+ $(,)?) => { $crate::fill($crate::text($key), None, &[$(&$arg),+]) };
}

#[macro_export]
macro_rules! key {
    ($key:literal) => {
        $key
    };
}

pub fn text(key: &'static str) -> &'static str {
    plural(key, -1)
}

#[doc(hidden)]
pub fn plural(key: &'static str, n: i64) -> &'static str {
    for (code, texts) in current().texts.iter().flatten() {
        if let Some(forms) = texts.get(key) {
            let form = forms[plural_form(code, n.max(0)).min(forms.len() - 1)].as_str();
            if !form.is_empty() {
                return form;
            }
            break;
        }
    }
    key.split('⟦').next().unwrap_or(key)
}

#[doc(hidden)]
pub fn fill(text: &str, n: Option<i64>, args: &[&dyn Display]) -> String {
    use std::fmt::Write;
    let mut out = String::with_capacity(text.len() + 16);
    let mut rest = text;
    while let Some(i) = rest.find('%') {
        out.push_str(&rest[..i]);
        let next = rest[i + 1..].chars().next();
        let arg = next.and_then(|c| c.to_digit(10)).and_then(|d| args.get((d as usize).wrapping_sub(1)));
        match (next, n, arg) {
            (Some('n'), Some(n), _) => _ = write!(out, "{n}"),
            (_, _, Some(a)) => _ = write!(out, "{a}"),
            _ => {
                out.push('%');
                rest = &rest[i + 1..];
                continue;
            }
        }
        rest = &rest[i + 2..];
    }
    out + rest
}

pub fn plural_form(code: &str, n: i64) -> usize {
    let (d, h) = (n % 10, n % 100);
    let few = (2..=4).contains(&d) && !(12..=14).contains(&h);
    match code {
        "ja" | "ko" | "zh-Hans" | "zh-Hant" | "vi" | "th" | "id" | "ms" => 0,
        "fr" | "pt-BR" | "hi" | "bn" | "fa" => usize::from(n > 1),
        "ru" | "uk" => {
            if d == 1 && h != 11 {
                0
            } else if few {
                1
            } else {
                2
            }
        }
        "pl" => {
            if n == 1 {
                0
            } else if few {
                1
            } else {
                2
            }
        }
        "cs" => {
            if n == 1 {
                0
            } else if (2..=4).contains(&n) {
                1
            } else {
                2
            }
        }
        "ro" => {
            if n == 1 {
                0
            } else if n == 0 || (1..=19).contains(&h) {
                1
            } else {
                2
            }
        }
        "he" => {
            if n == 1 {
                0
            } else if n == 2 {
                1
            } else {
                2
            }
        }
        "ar" => match (n, h) {
            (0..=2, _) => n as usize,
            (_, 3..=10) => 3,
            (_, 11..) => 4,
            _ => 5,
        },
        "fil" => usize::from(!(1..=3).contains(&n) && matches!(d, 4 | 6 | 9)),
        _ => usize::from(n != 1),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn idioma_del_sistema() {
        let code = |t: &[&str]| code_for(&t.iter().map(|t| (*t).to_owned()).collect::<Vec<_>>());
        for (tag, want) in [
            ("es-CO", "es"),
            ("de_AT", "de"),
            ("zh-TW", "zh-Hant"),
            ("zh-Hant-HK", "zh-Hant"),
            ("zh-CN", "zh-Hans"),
            ("pt", "pt-BR"),
            ("pt-BR", "pt-BR"),
            ("pt-AO", "pt-PT"),
            ("nn-NO", "nb"),
            ("tl-PH", "fil"),
            ("ar-SA", "ar"),
            ("sw-KE", "en"),
        ] {
            assert_eq!(code(&[tag]), want, "{tag}");
        }
        assert_eq!(code(&["sw-KE", "fr-CA"]), "fr");
        assert_eq!(code(&[]), "en");
    }

    #[test]
    fn formas_del_plural() {
        let forms = |c: &str, n: &[i64]| n.iter().map(|n| plural_form(c, *n)).collect::<Vec<_>>();
        assert_eq!(forms("ru", &[1, 2, 5, 11, 12, 21, 22, 111]), [0, 1, 2, 2, 2, 0, 1, 2]);
        assert_eq!(forms("ar", &[0, 1, 2, 3, 10, 11, 99, 100, 102, 103]), [0, 1, 2, 3, 3, 4, 4, 5, 5, 3]);
        assert_eq!(forms("ro", &[0, 1, 2, 19, 20, 101, 120]), [1, 0, 1, 1, 2, 1, 2]);
        assert_eq!(forms("fil", &[0, 1, 3, 4, 5, 6, 9, 10]), [0, 0, 0, 1, 0, 1, 1, 0]);
        assert_eq!(forms("fr", &[0, 1, 2]), [0, 0, 1]);
        assert_eq!(forms("es", &[0, 1, 2]), [1, 0, 1]);
    }

    #[test]
    fn rellenar() {
        assert_eq!(fill("%2 y %1, 100 % de %n%", Some(7), &[&"a", &"%2"]), "%2 y a, 100 % de 7%");
        assert_eq!(fill("%1%3", None, &[&"a"]), "a%3");
    }
}
