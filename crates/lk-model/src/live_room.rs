use crate::{LiveRoom, LiveStream, User};
use serde_json::Value;

fn text(v: &Value) -> String {
    v.as_str().unwrap_or_default().to_owned()
}

fn int(v: &Value) -> i64 {
    v.as_i64().or_else(|| v.as_f64().map(|f| f as i64)).unwrap_or(0)
}

fn nested(v: &Value) -> Value {
    v.as_str().and_then(|s| serde_json::from_str(s).ok()).unwrap_or_default()
}

pub fn first_url(image: &Value) -> String {
    text(&image["url_list"][0])
}

fn resolution(params: &Value) -> Option<(u32, u32)> {
    let (w, h) = params["resolution"].as_str()?.split_once('x')?;
    (!h.contains('x')).then(|| (w.trim().parse().unwrap_or(0), h.trim().parse().unwrap_or(0)))
}

pub fn unsupported_codec(codec: &str) -> bool {
    ["h265", "hevc", "bytevc1", "bytevc2"].iter().any(|c| codec.eq_ignore_ascii_case(c))
}

pub fn streams(stream_url: &Value) -> (Vec<LiveStream>, bool) {
    let mut out = Vec::new();
    let sdk = nested(&stream_url["live_core_sdk_data"]["pull_data"]["stream_data"]);
    let data = &sdk["data"];
    let mut best = (0, 0);
    for key in ["origin", "uhd_60", "hd_60", "uhd", "hd", "sd", "ld"] {
        let main = &data[key]["main"];
        let url = text(&main["flv"]);
        if url.is_empty() {
            continue;
        }
        let params = nested(&main["sdk_params"]);
        let codec = text(&params["VCodec"]);
        if unsupported_codec(&codec) {
            continue;
        }
        let size = resolution(&params);
        if best.0 == 0 {
            best = size.unwrap_or(best);
        }
        let height = size.map_or(0, |(w, h)| w.min(h));
        let label = match (key, height) {
            ("origin", _) => "Original".to_owned(),
            (_, 0) => key.to_uppercase(),
            _ => format!("{height}p{}", if key.ends_with("_60") { "60" } else { "" }),
        };
        out.push(LiveStream { key: key.into(), label, url, height, codec });
    }
    if out.is_empty() {
        for key in ["FULL_HD1", "HD1", "SD1", "SD2"] {
            let url = text(&stream_url["flv_pull_url"][key]);
            if !url.is_empty() {
                out.push(LiveStream { key: key.into(), label: key.into(), url, ..Default::default() });
            }
        }
    }
    if out.is_empty() {
        let url = text(&data["ao"]["main"]["flv"]);
        if !url.is_empty() {
            out.push(LiveStream { key: "ao".into(), label: "Solo audio".into(), url, height: 0, codec: "aac".into() });
        }
    }
    let side = |name: &str, or: u32| stream_url[name].as_i64().unwrap_or(or.into());
    let (w, h) = (side("stream_size_width", best.0), side("stream_size_height", best.1));
    (out, w > 0 && h > 0 && w > h)
}

pub fn default_stream(streams: &[LiveStream], preview: bool) -> usize {
    let find = |key: &str| streams.iter().position(|s| s.key == key);
    let (want, then) = if preview { ("ld", "sd") } else { ("hd", "uhd") };
    find(want).or_else(|| find(then)).unwrap_or(usize::from(streams.len() > 1))
}

pub fn from_json(room: &Value) -> LiveRoom {
    let owner = &room["owner"];
    let (streams, landscape) = streams(&room["stream_url"]);
    let mut id = text(&room["id_str"]);
    if id.is_empty() && room["id"].is_number() {
        id = int(&room["id"]).to_string();
    }
    LiveRoom {
        id,
        title: text(&room["title"]),
        cover: first_url(&room["cover"]),
        owner: User {
            uid: text(&owner["id_str"]),
            username: text(&owner["display_id"]),
            nickname: text(&owner["nickname"]),
            avatar: first_url(&owner["avatar_thumb"]),
            sec_uid: text(&owner["sec_uid"]),
            verified: false,
            relation: match int(&owner["follow_info"]["follow_status"]) {
                n if n <= 0 => 0,
                2 => 2,
                _ => 1,
            },
        },
        viewers: int(&room["user_count"]),
        likes: int(&room["like_count"]),
        landscape,
        stream: default_stream(&streams, false),
        preview_stream: default_stream(&streams, true),
        streams,
        status: int(&room["status"]) as i32,
        hashtag: text(&room["hashtag"]["title"]),
        extra: Value::Null,
    }
}
