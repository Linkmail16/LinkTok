use crate::json::Json;
use crate::{Api, Event};
use lk_model::{Comment, Item};
use regex::Regex;
use serde_json::Value;
use std::collections::HashMap;
use std::sync::LazyLock;

const REMEMBER: usize = 1000;
static TURNS: tokio::sync::Semaphore = tokio::sync::Semaphore::const_new(3);

pub(crate) type Known = HashMap<(String, String), Option<String>>;

pub(crate) fn texts(raw: &Value) -> Vec<String> {
    let own = raw.list("stickersOnItem").iter().filter(|s| s.int("stickerType") != 9);
    let all = own.flat_map(|s| s.list("stickerText")).filter_map(Value::as_str).filter(|t| speaks(t));
    let mut out: Vec<String> = Vec::new();
    for t in all {
        if !out.iter().any(|o| o == t) {
            out.push(t.into());
        }
    }
    out
}

pub fn speaks(text: &str) -> bool {
    let words = text.split_whitespace().filter(|w| !w.starts_with(['#', '@']) && !w.contains("://"));
    let letters = |w: &str| w.chars().filter(|c| c.is_alphabetic()).map(|c| if (c as u32) < 0x2E80 { 1 } else { 2 }).sum::<usize>();
    words.map(letters).sum::<usize>() >= 2
}

fn same_language(a: &str, b: &str) -> bool {
    let base = |l: &str| l.split(['-', '_']).next().unwrap_or("").to_lowercase();
    a.eq_ignore_ascii_case(b) || base(a) == base(b) && base(a) != "zh"
}

pub fn translatable(item: &Item, to: &str) -> bool {
    let v = &item.video;
    let known = !v.lang.is_empty() && v.lang != "un";
    if known && same_language(&v.lang, to) {
        return false;
    }
    v.translatable && speaks(&item.desc) || !v.texts.is_empty() && (v.translatable || !known)
}

pub fn comment_translatable(c: &Comment, to: &str) -> bool {
    !c.lang.is_empty() && c.lang != "un" && !same_language(&c.lang, to) && speaks(&c.text)
}

fn split_tags(text: &str) -> (&str, &str) {
    static TAGS: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(?:\s*[#@]\S+)+\s*$").unwrap());
    TAGS.find(text).map_or((text, ""), |m| text.split_at(m.start()))
}

fn flow(text: &str) -> String {
    let mut out = String::new();
    for line in text.trim().lines().map(str::trim) {
        let last = out.chars().last();
        let next = line.chars().next();
        let (Some(last), Some(next)) = (last, next) else {
            if !out.is_empty() && !out.ends_with('\n') {
                out.push_str("\n\n");
            }
            out.push_str(line);
            continue;
        };
        let open = last == ',' || last.is_alphabetic() && !next.is_uppercase();
        let dense = |c: char| matches!(c as u32, 0x2E80..=0x9FFF | 0xF900..=0xFAFF);
        if last == '\n' || open && dense(last) && dense(next) {
        } else if open && next.is_alphanumeric() {
            out.push(' ');
        } else {
            out.push('\n');
        }
        out.push_str(line);
    }
    out
}

fn assemble(text: &str, translated: &str) -> String {
    static HASH: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"#\s+(\w)").unwrap());
    let (body, tags) = split_tags(text);
    let out = HASH.replace_all(translated.trim(), "#$1");
    let plain = |s: &str| s.chars().filter(|c| c.is_alphanumeric()).flat_map(char::to_lowercase).collect::<String>();
    if plain(&out) == plain(body) {
        return String::new();
    }
    let gap = if tags.is_empty() || tags.starts_with(char::is_whitespace) { "" } else { " " };
    format!("{out}{gap}{tags}")
}

impl Api {
    pub fn fetch_translation(&self, text: &str, to: &str) {
        let key = (to.to_owned(), text.to_owned());
        {
            let known = &mut self.state().translations;
            match known.get(&key) {
                Some(None) => return,
                Some(Some(done)) => {
                    let result = done.clone();
                    return self.emit(Event::Translated { text: key.1, to: key.0, result });
                }
                None if known.len() >= REMEMBER => known.clear(),
                None => {}
            }
            known.insert(key.clone(), None);
        }
        self.run(move |api| async move {
            let (to, text) = key.clone();
            let (body, _) = split_tags(&text);
            let answer = if speaks(body) {
                let _turn = TURNS.acquire().await;
                api.web().translate(&flow(body), &to).await
            } else {
                Ok(String::new())
            };
            let result = match answer {
                Ok(out) => {
                    let out = if out.is_empty() { out } else { assemble(&text, &out) };
                    api.state().translations.insert(key, Some(out.clone()));
                    out
                }
                Err(e) => {
                    log::info!("no se pudo traducir: {e}");
                    api.state().translations.remove(&key);
                    String::new()
                }
            };
            api.emit(Event::Translated { text, to, result });
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use lk_model::Video;
    use serde_json::json;

    #[test]
    fn que_textos_van_encima() {
        let raw = json!({ "stickersOnItem": [
            { "stickerType": 4, "stickerText": ["Hola", "😂😂", "Hola", "7:10"] },
            { "stickerType": 9, "stickerText": ["El título de la portada"] },
            { "stickerType": 4, "stickerText": ["恋"] },
        ] });
        assert_eq!(texts(&raw), ["Hola", "恋"]);
        assert!(texts(&json!({})).is_empty() && texts(&json!({ "stickersOnItem": null })).is_empty());
        assert!(!speaks("#fyp #parati 🎄 100%") && !speaks("@ana https://a.b/c") && speaks("#fyp no") && !speaks(""));
    }

    #[test]
    fn cuando_se_ofrece() {
        let item = |desc: &str, lang: &str, translatable: bool, texts: &[&str]| Item {
            desc: desc.into(),
            video: Video { lang: lang.into(), translatable, texts: texts.iter().map(|t| t.to_string()).collect(), ..Default::default() },
            ..Default::default()
        };
        assert!(translatable(&item("いい天気", "ja", true, &[]), "es"));
        assert!(!translatable(&item("いい天気", "ja", true, &["あ"]), "ja"));
        assert!(!translatable(&item("Que dia", "pt", true, &[]), "pt-BR") && translatable(&item("天氣", "zh-Hant", true, &[]), "zh-Hans"));
        assert!(!translatable(&item("#fyp", "en", true, &[]), "es") && !translatable(&item("nada", "un", false, &[]), "es"));
        assert!(translatable(&item("", "un", false, &["hello"]), "es"));
        assert!(!translatable(&item("", "fy", false, &["hello"]), "es"));
    }

    #[test]
    fn que_comentarios_se_ofrecen() {
        let c = |text: &str, lang: &str| Comment { text: text.into(), lang: lang.into(), ..Default::default() };
        assert!(comment_translatable(&c("so cute", "en"), "tr") && comment_translatable(&c("天氣", "zh-Hant"), "zh-Hans"));
        assert!(!comment_translatable(&c("so cute", "en"), "en") && !comment_translatable(&c("que dia", "pt"), "pt-BR"));
        assert!(!comment_translatable(&c("jsjs", "un"), "es") && !comment_translatable(&c("hola", ""), "en"));
        assert!(!comment_translatable(&c("@ana 😂", "en"), "es"));
    }

    #[test]
    fn los_renglones_partidos_se_juntan() {
        assert_eq!(flow("how it feels \nto be \nawkward, \nshy and \u{a0}"), "how it feels to be awkward, shy and");
        assert_eq!(flow("可愛い子や\n美人な子ほど\n恋愛は難しい説"), "可愛い子や美人な子ほど恋愛は難しい説");
        assert_eq!(flow("5:30 AM\nSolo dormí"), "5:30 AM\nSolo dormí");
        assert_eq!(flow("Not loud.\nnot flashy 😂\nok\n\nPhone dry"), "Not loud.\nnot flashy 😂\nok\n\nPhone dry");
        assert_eq!(flow(""), "");
    }

    #[test]
    fn las_etiquetas_se_quedan_como_estan() {
        assert_eq!(split_tags("Good morning! #fyp #cat @ana "), ("Good morning!", " #fyp #cat @ana "));
        assert_eq!(split_tags("Love #cats so much"), ("Love #cats so much", ""));
        assert_eq!(assemble("Love #cats so much #fyp", "Amo a los # gatos "), "Amo a los #gatos #fyp");
        assert_eq!(assemble("Mira#fyp", "Look"), "Look #fyp");
        assert_eq!(assemble("¡Hola, Ana! 😂", "Hola, ana"), "");
    }
}
