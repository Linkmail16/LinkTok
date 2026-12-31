use crate::json::Json;
use lk_model::*;
use serde_json::{Value, json};

fn user(u: &User) -> Value {
    json!({ "id": u.uid, "username": u.username, "nickname": u.nickname, "avatar": u.avatar, "secUid": u.sec_uid })
}

pub fn room_to_map(r: &LiveRoom) -> Value {
    let mut owner = user(&r.owner);
    owner["following"] = (r.owner.relation > 0).into();
    let index = |i: usize| if r.streams.is_empty() { -1 } else { i as i64 };
    let streams: Vec<Value> = r
        .streams
        .iter()
        .map(|s| {
            let mut m = json!({ "key": s.key, "label": s.label, "url": s.url, "height": s.height });
            if !["FULL_HD1", "HD1", "SD1", "SD2"].contains(&s.key.as_str()) {
                m["codec"] = s.codec.clone().into();
            }
            m
        })
        .collect();
    json!({
        "kind": "live", "id": r.id, "title": r.title, "viewers": r.viewers, "likes": r.likes, "status": r.status, "cover": r.cover,
        "hashtag": r.hashtag, "owner": owner, "streams": streams, "stream": index(r.stream), "previewStream": index(r.preview_stream),
        "landscape": r.landscape,
    })
}

fn video_to_map(v: &Video) -> Value {
    let mut m = json!({ "play_url": v.play_url, "cover": v.cover, "dynamic_cover": v.dynamic_cover, "width": v.width, "height": v.height, "duration": v.duration });
    match v.kind {
        VideoKind::Video => {
            m["type"] = "video".into();
            m["qualities"] = v.qualities.iter().map(|q| json!({ "p": q.p, "kbps": q.kbps, "hevc": q.hevc, "url": q.url })).collect();
        }
        VideoKind::Images => {
            m["type"] = "images".into();
            m["images"] = json!(v.images);
            m["title"] = v.title.clone().into();
        }
        VideoKind::Live => {
            m["type"] = "live".into();
            m["room"] = v.room.as_ref().map_or(Value::Null, room_to_map);
            m["audio_only"] = v.audio_only.into();
        }
    }
    if !v.captions.is_empty() {
        m["captions"] = v
            .captions
            .iter()
            .map(|c| json!({ "lang": c.lang, "code": c.code, "url": c.url, "auto": c.auto, "original": c.original }))
            .collect();
    }
    if !v.notices.is_empty() {
        let map = |n: &Label| {
            let mut m = json!({ "kind": n.kind, "user": n.user, "text": n.text, "url": n.url });
            if n.kind == LabelKind::Warn {
                m["key"] = n.key.clone().into();
            }
            m
        };
        m["notices"] = v.notices.iter().map(map).collect();
    }
    if let Some(mask) = v.mask {
        m["maskKind"] = json!(mask);
    }
    for (key, word) in [("barWord", &v.bar_word), ("commentWord", &v.comment_word)] {
        if !word.is_empty() {
            m[key] = word.clone().into();
        }
    }
    if !v.texts.is_empty() {
        m["texts"] = json!(v.texts);
    }
    if !v.lang.is_empty() {
        m["textLanguage"] = json!(v.lang);
        m["textTranslatable"] = json!(v.translatable);
    }
    if !v.words.is_empty() {
        m["words"] = json!(v.words);
    }
    m
}

pub fn item_to_map(i: &Item) -> Value {
    let live = i.video.kind == VideoKind::Live;
    let mut author = user(&i.author);
    author["verified"] = i.author.verified.into();
    let mut m = json!({
        "id": i.id, "desc": i.desc, "video": video_to_map(&i.video),
        "stats": { "likes": i.stats.likes, "comments": i.stats.comments, "shares": i.stats.shares, "collects": i.stats.collects, "plays": i.stats.plays },
        "music": {}, "liked": i.liked, "saved": i.saved, "pinned": i.pinned,
    });
    if !live {
        author["relation"] = i.author.relation.into();
        m["time"] = i.time.into();
        m["music"] = json!({
            "id": i.music.id, "title": i.music.title, "author": i.music.author, "cover": i.music.cover, "coverLarge": i.music.cover_large,
            "playUrl": i.music.play_url, "duration": i.music.duration, "original": i.music.original,
        });
    }
    if !i.reposters.is_empty() {
        m["reposters"] = json!(i.reposters);
    }
    if i.no_repost {
        m["noRepost"] = true.into();
    }
    m["author"] = author;
    m
}

fn user_from(m: &Value) -> User {
    User {
        uid: m.text("id"),
        username: m.text("username"),
        nickname: m.text("nickname"),
        avatar: m.text("avatar"),
        sec_uid: m.text("secUid"),
        verified: m.flag("verified"),
        relation: m.int_or("relation", m.flag("following").into()),
    }
}

fn room_from(m: &Value) -> LiveRoom {
    LiveRoom {
        id: m.text("id"),
        title: m.text("title"),
        cover: m.text("cover"),
        owner: user_from(m.at("owner")),
        viewers: m.num("viewers"),
        likes: m.num("likes"),
        landscape: m.flag("landscape"),
        streams: m
            .list("streams")
            .iter()
            .map(|s| LiveStream {
                key: s.text("key"),
                label: s.text("label"),
                url: s.text("url"),
                height: s.int("height").max(0) as u32,
                codec: s.text("codec"),
            })
            .collect(),
        stream: m.int("stream").max(0) as usize,
        preview_stream: m.int("previewStream").max(0) as usize,
        status: m.int("status"),
        hashtag: m.text("hashtag"),
        extra: Value::Null,
    }
}

pub fn item_from_map(m: &Value) -> Item {
    let (v, s, mu) = (m.at("video"), m.at("stats"), m.at("music"));
    let size = |v: &Value, key: &str| v.int(key).max(0) as u32;
    Item {
        id: m.text("id"),
        desc: m.text("desc"),
        time: m.num("time"),
        author: user_from(m.at("author")),
        video: Video {
            kind: match v.str_or("type", "") {
                "images" => VideoKind::Images,
                "live" => VideoKind::Live,
                _ => VideoKind::Video,
            },
            play_url: v.text("play_url"),
            qualities: v
                .list("qualities")
                .iter()
                .map(|q| Quality { p: size(q, "p"), kbps: size(q, "kbps"), hevc: q.flag("hevc"), url: q.text("url") })
                .collect(),
            cover: v.text("cover"),
            dynamic_cover: v.text("dynamic_cover"),
            width: size(v, "width"),
            height: size(v, "height"),
            duration: size(v, "duration"),
            images: v.list("images").iter().filter_map(Value::as_str).map(str::to_owned).collect(),
            captions: v
                .list("captions")
                .iter()
                .map(|c| Caption {
                    lang: c.text("lang"),
                    code: c.text("code"),
                    url: c.text("url"),
                    auto: c.flag("auto"),
                    original: c.flag("original"),
                })
                .collect(),
            room: v.at("room").is_object().then(|| room_from(v.at("room"))),
            audio_only: v.flag("audio_only"),
            title: v.text("title"),
            notices: v.list("notices").iter().filter_map(|n| serde_json::from_value(n.clone()).ok()).collect(),
            mask: serde_json::from_value(v.at("maskKind").clone()).ok(),
            bar_word: v.text("barWord"),
            comment_word: v.text("commentWord"),
            texts: v.list("texts").iter().filter_map(Value::as_str).map(str::to_owned).collect(),
            lang: v.text("textLanguage"),
            translatable: v.flag("textTranslatable"),
            words: v.list("words").iter().filter_map(Value::as_str).map(str::to_owned).collect(),
        },
        stats: Stats {
            likes: s.num("likes"),
            comments: s.num("comments"),
            shares: s.num("shares"),
            collects: s.num("collects"),
            plays: s.num("plays"),
        },
        music: Music {
            id: mu.text("id"),
            title: mu.text("title"),
            author: mu.text("author"),
            cover: mu.text("cover"),
            cover_large: mu.text("coverLarge"),
            play_url: mu.text("playUrl"),
            duration: size(mu, "duration"),
            original: mu.flag("original"),
            ..Default::default()
        },
        liked: m.flag("liked"),
        saved: m.flag("saved"),
        pinned: m.flag("pinned"),
        reposters: m.list("reposters").iter().filter_map(Value::as_str).map(str::to_owned).collect(),
        no_repost: m.flag("noRepost"),
        extra: Value::Null,
    }
}
