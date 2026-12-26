use crate::http::{HOME, query, split};
use crate::json::{self, Json};
use crate::parse::parse_items;
use crate::{Api, Event};
use lk_model::{Item, Label, LabelKind, Mask, Video, VideoKind};
use serde_json::Value;

const REMEMBER: usize = 500;

fn number(v: &Value) -> i64 {
    match v {
        Value::String(s) => s.trim().parse().unwrap_or(0),
        Value::Bool(b) => i64::from(*b),
        v => v.as_i64().unwrap_or(0),
    }
}

fn notices(raw: &Value) -> Vec<Label> {
    let mut out = Vec::new();
    let mut add = |kind, user: &str, text: &str, url: &str, key: &str| {
        out.push(Label { kind, user: user.into(), text: text.into(), url: url.into(), key: key.into() });
    };
    let disclosed = number(raw.at("adLabelVersion")) == 2;
    if disclosed {
        if number(raw.at("isECVideo")) == 0 {
            add(LabelKind::Paid, raw.str_or("BAInfo", ""), "", "", "");
        }
    } else if number(raw.at("brandOrganicType")) > 0 {
        add(LabelKind::Promo, "", "", "", "");
    }

    let ai = match (number(raw.at("aigcLabelType")), number(raw.at("moderationAigcLabelType"))) {
        (ai, 1) if ai != 1 => 2,
        (ai, _) => ai,
    };
    if ai > 0 {
        let kind = if ai == 1 { LabelKind::AiCreator } else { LabelKind::Ai };
        add(kind, "", raw.str_or("AIGCDescription", "").trim(), "", "");
    }

    let state = raw.at("author").at("stateControlledMedia");
    if !state.str_or("text", "").is_empty() {
        add(LabelKind::State, "", state.str_or("text", ""), state.str_or("url", ""), "");
    }
    for w in raw.list("warnInfo") {
        let text = w.str_or("text", "").trim();
        if !text.is_empty() {
            add(LabelKind::Warn, "", text, w.str_or("url", ""), w.str_or("key", ""));
        }
    }
    out
}

fn mask(raw: &Value) -> Option<Mask> {
    match raw.at("maskType").as_i64() {
        Some(3) => Some(Mask::Sensitive),
        Some(4) => Some(Mask::Flashing),
        _ => None,
    }
}

fn suggested(raw: &Value, scene: &str) -> String {
    let list = raw.at("videoSuggestWordsList").list("video_suggest_words_struct");
    let found = list.iter().find(|s| s.str_or("scene", "") == scene);
    found.and_then(|s| s.list("words").first()).map(|w| w.text("word")).unwrap_or_default()
}

pub(crate) fn fill(raw: &Value, v: &mut Video) {
    v.notices = notices(raw);
    v.mask = mask(raw);
    v.bar_word = suggested(raw, "feed_bar");
    v.comment_word = suggested(raw, "comment_top");
    v.texts = crate::translate::texts(raw);
    v.lang = raw.text("textLanguage");
    v.translatable = raw.flag("textTranslatable");
    v.words = raw.list("suggestedWords").iter().map(|w| w.as_str().unwrap_or_default().to_owned()).collect();
}

fn from_video(answer: &Value, own: &[String]) -> String {
    let mine = |w: &&Value| {
        let word = w.str_or("content", "").trim().to_lowercase();
        let info = json::object(w.at("extra_info").str_or("penetrate_info", "").as_bytes());
        let why = info.str_or("recall_reason", "").split(',').any(|r| r.starts_with("video_") || r.starts_with("global_video_"));
        !word.is_empty() && (why || own.iter().any(|o| o.to_lowercase() == word))
    };
    answer.list("words").iter().find(mine).map(|w| w.str_or("content", "").trim().to_owned()).unwrap_or_default()
}

impl Api {
    pub(crate) fn feed_items(&self, list: &[Value]) -> Vec<Item> {
        self.wanted(parse_items(list, true))
    }

    pub(crate) fn wanted(&self, mut items: Vec<Item>) -> Vec<Item> {
        let p = self.prefs().playback();
        items.retain(|i| !(p.hide_lives && i.video.kind == VideoKind::Live || p.skip_flashing && i.video.mask == Some(Mask::Flashing)));
        items
    }

    pub fn fetch_video_search(&self, item_id: &str, own: &[String]) {
        if item_id.is_empty() || !self.has_session() {
            return;
        }
        let (item_id, own) = (item_id.to_owned(), own.to_vec());
        let known = self.state().video_search.get(&item_id).cloned();
        if let Some(word) = known {
            return self.emit(Event::VideoSearchReceived { item_id, word });
        }
        self.run(move |api| async move {
            let (o, error) = split(api.signed("GET", "/api/search/you_may_like/", &query!["from_group_id" => item_id], HOME).await);
            log::debug!("búsqueda de {item_id}: {} palabras {error}", o.list("words").len());
            if !error.is_empty() || !o.has("words") {
                return;
            }
            let word = from_video(&o, &own);
            {
                let known = &mut api.state().video_search;
                if known.len() > REMEMBER {
                    known.clear();
                }
                known.insert(item_id.clone(), word.clone());
            }
            api.emit(Event::VideoSearchReceived { item_id, word });
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn kinds(raw: Value) -> Vec<LabelKind> {
        notices(&raw).into_iter().map(|n| n.kind).collect()
    }

    #[test]
    fn advertencias() {
        let key = "potentially_dangerous_action_professional";
        let raw = json!({ "warnInfo": [{ "key": key, "text": " The actions are performed by professionals ", "url": "https://x" }, { "key": "vacio", "text": " " }] });
        let want = Label {
            kind: LabelKind::Warn,
            key: key.into(),
            text: "The actions are performed by professionals".into(),
            url: "https://x".into(),
            ..Default::default()
        };
        assert_eq!(notices(&raw), [want]);
        assert!(kinds(json!({})).is_empty());
    }

    #[test]
    fn hecho_con_ia() {
        let ai = |label: Value, moderation: i64| kinds(json!({ "aigcLabelType": label, "moderationAigcLabelType": moderation }));
        assert_eq!(ai(json!(0), 1), [LabelKind::Ai]);
        assert_eq!(ai(json!(1), 1), [LabelKind::AiCreator]);
        assert_eq!(ai(json!(2), 1), [LabelKind::Ai]);
        assert_eq!(ai(json!("1"), 0), [LabelKind::AiCreator]);
        assert!(ai(json!(0), 0).is_empty() && ai(json!(0), 2).is_empty());
        assert_eq!(notices(&json!({ "aigcLabelType": 2, "AIGCDescription": " hecho con IA " }))[0].text, "hecho con IA");
    }

    #[test]
    fn publicidad() {
        let n = notices(&json!({ "adLabelVersion": 2, "BAInfo": "marca", "brandOrganicType": 1001 }));
        assert_eq!(n.iter().map(|n| (n.kind, n.user.as_str())).collect::<Vec<_>>(), [(LabelKind::Paid, "marca")]);
        let n = notices(&json!({ "adLabelVersion": "2" }));
        assert_eq!((n[0].kind, n[0].user.as_str()), (LabelKind::Paid, ""));
        assert_eq!(kinds(json!({ "brandOrganicType": 1001 })), [LabelKind::Promo]);
        assert!(kinds(json!({ "adLabelVersion": 2, "isECVideo": 1, "brandOrganicType": 1001 })).is_empty());
        assert!(kinds(json!({ "adLabelVersion": 1, "brandOrganicType": 0 })).is_empty());
    }

    #[test]
    fn medio_estatal() {
        let n = notices(&json!({ "author": { "stateControlledMedia": { "text": "Medio estatal", "url": "https://y" } } }));
        assert_eq!((n[0].kind, n[0].text.as_str(), n[0].url.as_str()), (LabelKind::State, "Medio estatal", "https://y"));
        assert!(kinds(json!({ "author": { "stateControlledMedia": {} } })).is_empty());
    }

    #[test]
    fn tapas() {
        assert_eq!(
            [0, 1, 2, 3, 4].map(|t| mask(&json!({ "maskType": t }))),
            [None, None, None, Some(Mask::Sensitive), Some(Mask::Flashing)]
        );
        assert_eq!(mask(&json!({})), None);
    }

    #[test]
    fn los_de_destellos_se_quitan_solo_de_los_feeds_y_si_se_eligio() {
        let raw = |id: &str, mask: i64| json!({ "id": id, "maskType": mask, "video": { "playAddr": "https://v" } });
        let list = [raw("1", 0), raw("2", 4), raw("3", 3)];
        let (tx, _rx) = crossbeam_channel::unbounded();
        let prefs = crate::Prefs::memory();
        let api = Api::with(tx, std::sync::Arc::new(|| {}), crate::Config { prefs: prefs.clone(), ..Default::default() });
        let ids = |items: Vec<Item>| items.into_iter().map(|i| i.id).collect::<Vec<_>>();
        assert_eq!(ids(api.feed_items(&list)), ["1", "2", "3"]);
        prefs.set("playback/skipFlashing", true);
        assert_eq!(ids(api.feed_items(&list)), ["1", "3"]);
        assert_eq!(ids(api.wanted(parse_items(&list, false))), ["1", "3"]);
        assert_eq!(ids(parse_items(&list, false)), ["1", "2", "3"]);

        let live = Item { id: "live_9".into(), video: Video { kind: VideoKind::Live, ..Default::default() }, ..Default::default() };
        let mixed = || vec![Item { id: "1".into(), ..Default::default() }, live.clone()];
        assert_eq!(ids(api.wanted(mixed())), ["1", "live_9"]);
        prefs.set("playback/hideLives", true);
        assert_eq!(ids(api.wanted(mixed())), ["1"]);
    }

    #[test]
    fn busqueda_que_viene_con_el_video() {
        let scene = |s: &str, words: Value| json!({ "scene": s, "words": words });
        let raw = json!({ "suggestedWords": ["a", "b"], "videoSuggestWordsList": { "video_suggest_words_struct": [
            scene("feed_bar", json!([{ "word": "receta" }, { "word": "otra" }])), scene("comment_top", json!([])) ] } });
        let mut v = Video::default();
        fill(&raw, &mut v);
        assert_eq!(
            (v.bar_word.as_str(), v.comment_word.as_str(), v.words.as_slice()),
            ("receta", "", ["a".to_owned(), "b".to_owned()].as_slice())
        );
    }

    #[test]
    fn solo_vale_la_busqueda_del_propio_video() {
        let word = |content: &str, why: &str| json!({ "content": content, "extra_info": { "penetrate_info": json!({ "recall_reason": why }).to_string() } });
        let find =
            |words: Value, own: &[&str]| from_video(&json!({ "words": words }), &own.iter().map(|s| s.to_string()).collect::<Vec<_>>());
        let history = word("lo que busqué ayer", "search_history_recall");
        assert_eq!(find(json!([history, word(" gravity falls ", "trending,video_tag_recall")]), &[]), "gravity falls");
        assert_eq!(find(json!([history, word("otra", "global_video_x")]), &[]), "otra");
        assert_eq!(find(json!([history]), &[]), "");
        assert_eq!(find(json!([history]), &["LO QUE BUSQUÉ AYER"]), "lo que busqué ayer");
        assert_eq!(find(json!([word(" ", "video_x"), { "content": "sin motivo" }]), &[]), "");
    }
}
