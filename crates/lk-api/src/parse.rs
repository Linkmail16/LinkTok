use crate::json::{self, Json};
use lk_lang::tr;
use lk_model::*;
use regex::Regex;
use serde_json::{Value, json};
use std::sync::LazyLock;

fn size(v: &Value, key: &str) -> u32 {
    v.int(key).max(0) as u32
}

fn pick_url(addr: &Value) -> String {
    pick_play(addr.list("UrlList"))
}

fn pick_play(list: &[Value]) -> String {
    let all = || list.iter().filter_map(Value::as_str);
    let url = all().find(|u| u.contains("/aweme/v1/play/")).or_else(|| all().next()).unwrap_or_default();
    lk_net::spare::remember(url, all());
    url.to_owned()
}

fn ends_with(url: &str, ext: &str) -> bool {
    url.split('?').next().unwrap_or("").ends_with(ext)
}

pub(crate) fn pick_image(image: &Value) -> String {
    pick_by(image, &[".jpeg", ".jpg", ".png"]).unwrap_or_else(|| first(image))
}

fn first(image: &Value) -> String {
    image.list("url_list").first().and_then(Value::as_str).unwrap_or_default().to_owned()
}

fn pick_by(image: &Value, order: &[&str]) -> Option<String> {
    let urls = || image.list("url_list").iter().filter_map(Value::as_str);
    order.iter().find_map(|ext| urls().find(|u| ends_with(u, ext))).map(str::to_owned)
}

fn pick_media(image: &Value, animated: bool) -> String {
    let order =
        if animated { [".awebp", ".webp", ".gif", ".jpeg", ".jpg", ".png"] } else { [".jpeg", ".jpg", ".png", ".webp", ".awebp", ".gif"] };
    let heic = |u: &&str| [".heic", ".heif", ".image"].iter().any(|e| ends_with(u, e));
    pick_by(image, &order)
        .or_else(|| image.list("url_list").iter().filter_map(Value::as_str).find(|u| !heic(u)).map(str::to_owned))
        .unwrap_or_else(|| first(image))
}

pub(crate) fn parse_profile_sticker(s: &Value) -> Option<ProfileSticker> {
    let urls = s.at("animated_urls");
    let mid = urls.at("mid_resolution_url");
    let image = if mid.list("url_list").is_empty() { urls.at("high_resolution_url") } else { mid };
    let video = s.big("origin_video_id");
    let sticker = ProfileSticker {
        id: s.any_text("id"),
        kind: s.int("sticker_type"),
        uri: image.text("uri"),
        creator: s.any_text("creator_uid"),
        w: image.int("width"),
        h: image.int("height"),
        url: pick_media(image, true),
        video_id: if video > 0 { video.to_string() } else { String::new() },
        ..Default::default()
    };
    (!sticker.id.is_empty() && !sticker.url.is_empty()).then_some(sticker)
}

pub(crate) fn parse_found_sticker(s: &Value) -> Option<ProfileSticker> {
    let (base, image) = (s.at("base"), s.at("base").at("image"));
    let sticker = ProfileSticker {
        id: base.any_text("id"),
        kind: base.int("sticker_type"),
        uri: image.text("uri"),
        creator: s.at("sticker_creator_info").any_text("creator_id"),
        set: s.any_text("set_id"),
        w: image.int("width"),
        h: image.int("height"),
        reco: base.text("third_party_str_id"),
        url: pick_media(image, true),
        video_id: String::new(),
    };
    (!sticker.id.is_empty() && !sticker.uri.is_empty() && sticker.url.starts_with("https://")).then_some(sticker)
}

pub fn parse_item(raw: &Value, skip_ads: bool) -> Option<Item> {
    if raw.flag("isAd") || raw.has("adUniqueId") {
        return None;
    }
    if skip_ads && (raw.flag("adAuthorization") || raw.flag("isPaidPartnership")) {
        return None;
    }
    if raw.has("liveRoomInfo") {
        return parse_live(raw.at("liveRoomInfo"));
    }
    if raw.str_or("id", "").is_empty() {
        return None;
    }
    let (video, author, stats, music) = (raw.at("video"), raw.at("author"), raw.at("stats"), raw.at("music"));
    if video.int("duration") > 3600 {
        return None;
    }

    let mut parsed = if raw.has("imagePost") { parse_photos(raw.at("imagePost"), music)? } else { parse_video(video)? };
    parsed.captions = parse_captions(video);
    crate::extras::fill(raw, &mut parsed);
    Some(Item {
        id: raw.text("id"),
        desc: raw.text("desc"),
        time: raw.any_num("createTime"),
        author: User { relation: author.int("relation"), verified: author.flag("verified"), ..web_user(author) },
        video: parsed,
        stats: Stats {
            likes: stats.big("diggCount"),
            comments: stats.big("commentCount"),
            shares: stats.big("shareCount"),
            collects: stats.big("collectCount"),
            plays: stats.big("playCount"),
        },
        music: Music {
            id: music.text("id"),
            title: music.text("title"),
            author: music.text("authorName"),
            cover: music.text("coverThumb"),
            cover_large: music.text("coverLarge"),
            play_url: music.text("playUrl"),
            duration: size(music, "duration"),
            original: music.flag("original"),
            ..Default::default()
        },
        liked: raw.flag("digged"),
        saved: raw.flag("collected"),
        pinned: raw.flag("isPinnedItem"),
        reposters: raw.list("repostList").iter().map(|u| u.text("secUid")).filter(|s| !s.is_empty()).collect(),
        no_repost: raw.at("item_control").get("can_repost") == Some(&Value::Bool(false)),
        extra: Value::Null,
    })
}

pub(crate) fn web_user(u: &Value) -> User {
    User {
        uid: u.text("id"),
        username: u.text("uniqueId"),
        nickname: u.text("nickname"),
        avatar: u.text("avatarThumb"),
        sec_uid: u.text("secUid"),
        ..Default::default()
    }
}

fn app_user(u: &Value) -> User {
    User {
        uid: u.text("uid"),
        username: u.text("unique_id"),
        nickname: u.text("nickname"),
        avatar: pick_image(u.at("avatar_thumb")),
        sec_uid: u.text("sec_uid"),
        ..Default::default()
    }
}

fn parse_live(info: &Value) -> Option<Item> {
    let mut room = live_room::from_json(&json::object(info.str_or("rawData", "").as_bytes()));
    let fill = |field: &mut String, value: &str| {
        if field.is_empty() {
            *field = value.into();
        }
    };
    fill(&mut room.id, info.str_or("roomID", ""));
    if room.id.is_empty() || room.streams.is_empty() || info.int_or("status", 2) != 2 {
        return None;
    }
    let own = web_user(info.at("ownerInfo"));
    let owner = &mut room.owner;
    for (field, value) in [
        (&mut owner.uid, own.uid),
        (&mut owner.username, own.username),
        (&mut owner.nickname, own.nickname),
        (&mut owner.sec_uid, own.sec_uid),
        (&mut owner.avatar, own.avatar),
    ] {
        if !value.is_empty() {
            *field = value;
        }
    }
    fill(&mut room.title, info.str_or("title", ""));
    fill(&mut room.cover, info.str_or("coverUrl", ""));
    let preview = &room.streams[room.preview_stream.min(room.streams.len() - 1)];
    let (width, height) = if room.landscape { (1280, 720) } else { (720, 1280) };
    Some(Item {
        id: format!("live_{}", room.id),
        desc: room.title.clone(),
        author: User { verified: false, relation: 0, ..room.owner.clone() },
        stats: Stats { likes: room.likes, plays: room.viewers, ..Default::default() },
        video: Video {
            kind: VideoKind::Live,
            play_url: preview.url.clone(),
            audio_only: preview.key == "ao",
            cover: room.cover.clone(),
            width,
            height,
            room: Some(room),
            ..Default::default()
        },
        ..Default::default()
    })
}

fn parse_photos(post: &Value, music: &Value) -> Option<Video> {
    let url = |image: &Value| image.at("imageURL").list("urlList").first().map(|u| u.as_str().unwrap_or_default().to_owned());
    let mut out = Video { kind: VideoKind::Images, ..Default::default() };
    for image in post.list("images") {
        let Some(u) = url(image) else { continue };
        out.images.push(u);
        if out.width == 0 {
            (out.width, out.height) = (size(image, "imageWidth"), size(image, "imageHeight"));
        }
    }
    out.cover = url(post.at("cover")).or_else(|| out.images.first().cloned())?;
    if out.images.is_empty() {
        return None;
    }
    out.play_url = music.text("playUrl");
    out.duration = size(music, "duration");
    out.title = post.text("title");
    Some(out)
}

fn parse_video(video: &Value) -> Option<Video> {
    let play_addr = video.text("playAddr");
    let variants = video.list("bitrateInfo");
    let h264 = variants.iter().filter(|b| b.str_or("CodecType", "") == "h264").map(|b| pick_url(b.at("PlayAddr"))).find(|u| !u.is_empty());
    let mut play_url = h264.unwrap_or_else(|| play_addr.clone());
    if play_url == play_addr {
        let u = pick_url(video.at("PlayAddrStruct"));
        if u.contains("/aweme/v1/play/") {
            play_url = u;
        }
    }
    if play_url == play_addr {
        let u = variants.first().map(|b| pick_url(b.at("PlayAddr"))).unwrap_or_default();
        if !u.is_empty() {
            play_url = u;
        }
    }
    if play_url.is_empty() {
        return None;
    }
    Some(Video {
        play_url,
        qualities: parse_qualities(variants),
        cover: video.text("cover"),
        dynamic_cover: video.text("dynamicCover"),
        width: size(video, "width"),
        height: size(video, "height"),
        duration: size(video, "duration"),
        ..Default::default()
    })
}

fn parse_qualities(variants: &[Value]) -> Vec<Quality> {
    static NAMED: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"_([0-9]{3,4})p_").unwrap());
    let mut out: Vec<Quality> = variants
        .iter()
        .filter_map(|b| {
            let (addr, codec, format) = (b.at("PlayAddr"), b.str_or("CodecType", ""), b.str_or("Format", ""));
            let hevc = codec.starts_with("h265");
            let url = pick_url(addr);
            if (!hevc && codec != "h264") || !["", "mp4"].contains(&format) || url.is_empty() {
                return None;
            }
            let side = size(addr, "Width").min(size(addr, "Height"));
            let named = NAMED.captures(addr.str_or("UrlKey", "")).and_then(|m| m[1].parse().ok());
            let p = named.unwrap_or(if side == 576 { 540 } else { side });
            (p > 0).then(|| Quality { p, kbps: size(b, "Bitrate") / 1000, hevc, url })
        })
        .collect();
    let worth = |q: &Quality| f64::from(q.kbps) * if q.hevc { 1.6 } else { 1.0 };
    out.sort_by(|a, b| b.p.cmp(&a.p).then(worth(b).total_cmp(&worth(a))));
    out
}

fn parse_captions(video: &Value) -> Vec<Caption> {
    let caps: Vec<Caption> = video
        .at("claInfo")
        .list("captionInfos")
        .iter()
        .filter(|c| !c.str_or("url", "").is_empty())
        .map(|c| Caption {
            lang: c.text("language"),
            code: c.text("languageCode"),
            url: c.text("url"),
            auto: c.flag("isAutoGen"),
            original: c.flag("isOriginalCaption"),
        })
        .collect();
    if !caps.is_empty() {
        return caps;
    }
    video
        .list("subtitleInfos")
        .iter()
        .filter(|c| !c.str_or("Url", "").is_empty() && c.str_or("Format", "") == "webvtt")
        .map(|c| Caption {
            lang: c.text("LanguageCodeName"),
            code: c.str_or("LanguageCodeName", "").chars().take(2).collect(),
            url: c.text("Url"),
            auto: c.str_or("Source", "") == "ASR",
            original: false,
        })
        .collect()
}

pub(crate) fn parse_items(list: &[Value], skip_ads: bool) -> Vec<Item> {
    list.iter().filter_map(|v| parse_item(v, skip_ads)).collect()
}

#[derive(Default)]
struct Media {
    sticker: String,
    sticker_json: String,
    image: String,
    image_full: String,
    w: u32,
    h: u32,
}

fn parse_media(c: &Value) -> Media {
    let filled = |v: &Value| !v.list("url_list").is_empty();
    if let Some(im) = c.list("image_list").first() {
        let (crop, orig) = (im.at("crop_url"), im.at("origin_url"));
        if filled(crop) || filled(orig) {
            let side = |key: &str| crop.int_or(key, orig.int(key)).max(0) as u32;
            return Media {
                image: pick_media(if filled(crop) { crop } else { orig }, false),
                image_full: pick_media(if filled(orig) { orig } else { crop }, false),
                w: side("width"),
                h: side("height"),
                ..Default::default()
            };
        }
    }
    let st = c.at("cmt_sticker_struct");
    let animated = st.at("animated_url");
    let Some(u) =
        [animated.at("low_resolution_url"), animated.at("high_resolution_url"), st.at("static_url")].into_iter().find(|u| filled(u))
    else {
        return Media::default();
    };
    let mut out = Media { sticker: pick_media(u, true), w: size(u, "width"), h: size(u, "height"), ..Default::default() };
    let id = st.any_text("id");
    if !id.is_empty() && !u.str_or("uri", "").is_empty() {
        let set = if st.at("source_sticker_set_id").is_number() { st.big("source_sticker_set_id") } else { st.big("set_id") };
        out.sticker_json = json::compact(&json!({
            "id": id, "type": st.int("sticker_type"), "uri": u.at("uri"), "creator": st.big("creator_uid").to_string(),
            "set": set.to_string(), "w": u.int("width"), "h": u.int("height"), "url": out.sticker,
        }));
    }
    out
}

pub fn parse_comment(c: &Value) -> Comment {
    let media = parse_media(c);
    let id = |key: &str| Some(c.text(key)).filter(|v| v != "0").unwrap_or_default();
    Comment {
        id: c.text("cid"),
        text: c.text("text"),
        time: c.num("create_time"),
        likes: c.big("digg_count"),
        liked: c.int("user_digged") == 1,
        replies: c.big("reply_comment_total"),
        user: User { sec_uid: c.at("user").text("sec_uid"), ..app_user(c.at("user")) },
        reply_id: id("reply_id"),
        reply_to: c.text("reply_to_username"),
        reply_to_nick: c.text("reply_to_nickname"),
        reply_to_cid: id("reply_to_reply_id"),
        preview: parse_comments(c.list("reply_comment")),
        author_liked: c.flag("is_author_digged"),
        pinned: c.flag("author_pin"),
        is_creator: c.list("label_list").iter().any(|l| l.int("type") == 1),
        mentions: c
            .list("text_extra")
            .iter()
            .filter(|t| t.int("type") == 0 && !t.str_or("user_id", "").is_empty())
            .map(|t| Mention {
                start: size(t, "start") as usize,
                end: size(t, "end") as usize,
                uid: t.text("user_id"),
                sec_uid: t.text("sec_uid"),
            })
            .collect(),
        sticker: media.sticker,
        sticker_json: media.sticker_json,
        image: media.image,
        image_full: media.image_full,
        media_w: media.w,
        media_h: media.h,
        lang: c.text("comment_language"),
    }
}

pub(crate) fn parse_comments(list: &[Value]) -> Vec<Comment> {
    list.iter().map(parse_comment).collect()
}

pub fn parse_user_info(info: &Value) -> Profile {
    let (user, stats, v2) = (info.at("user"), info.at("stats"), info.at("statsV2"));
    let stat = |key: &str| v2.str_or(key, "").trim().parse::<f64>().map_or_else(|_| stats.num(key), |f| f as i64);
    let large = user.text("avatarLarger");
    Profile {
        user: User {
            avatar: if large.is_empty() { user.text("avatarMedium") } else { large },
            verified: user.flag("verified"),
            relation: user.int("relation"),
            ..web_user(user)
        },
        avatar_thumb: user.text("avatarThumb"),
        signature: user.text("signature"),
        private: user.flag("privateAccount"),
        story: user.int("UserStoryStatus"),
        bio_link: user.at("bioLink").text("link"),
        followers: stat("followerCount"),
        following: stat("followingCount"),
        likes: stat("heartCount"),
        videos: stat("videoCount"),
        friends: stat("friendCount"),
        artist: user.at("profileTab").flag("showMusicTab"),
        partial: false,
        partial_reason: String::new(),
    }
}

pub(crate) fn parse_list_user(entry: &Value) -> Option<UserEntry> {
    let user = entry.at("user");
    (!user.str_or("uniqueId", "").is_empty()).then(|| UserEntry {
        user: User { relation: user.int("relation"), verified: user.flag("verified"), ..web_user(user) },
        private: user.flag("privateAccount"),
        signature: user.text("signature"),
        followers: entry.at("stats").num("followerCount"),
        likes: None,
    })
}

pub fn parse_search_user(u: &Value) -> Option<UserEntry> {
    (!u.str_or("unique_id", "").is_empty()).then(|| UserEntry {
        user: User {
            uid: uid_text(u),
            relation: u.int("follow_status"),
            verified: !u.str_or("enterprise_verify_reason", "").is_empty() || !u.str_or("custom_verify", "").is_empty(),
            ..app_user(u)
        },
        private: u.int("secret") == 1,
        signature: u.text("signature"),
        followers: u.num("follower_count"),
        likes: Some(u.num("total_favorited")),
    })
}

fn uid_text(u: &Value) -> String {
    id_text(u, "uid")
}

fn id_text(v: &Value, key: &str) -> String {
    if v.at(key).is_string() { v.text(key) } else { v.num(key).to_string() }
}

fn notice_user(v: &Value) -> NoticeUser {
    let u = if v.is_array() { v.get(0).unwrap_or(&Value::Null) } else { v };
    let thumb = u.at("avatar_thumb");
    let avatar = if thumb.list("url_list").is_empty() { u.at("avatar_168x168") } else { thumb };
    NoticeUser {
        user: User { uid: uid_text(u), avatar: pick_image(avatar), ..app_user(u) },
        follows_me: u.int("follower_status") == 1,
        following: u.int("follow_status") == 1,
    }
}

fn notice_video(a: &Value) -> Option<NoticeVideo> {
    a.as_object().filter(|o| !o.is_empty())?;
    let mut cover = a.at("video").at("cover");
    if let (true, Some(photo)) = (cover.list("url_list").is_empty(), a.list("image_infos").first()) {
        cover = photo.at("display_image");
    }
    Some(NoticeVideo {
        id: id_text(a, "aweme_id"),
        desc: a.text("desc"),
        cover: pick_image(cover),
        author: a.at("author").text("unique_id"),
    })
}

fn shown_comment(c: &Value) -> String {
    let clean = |key| Some(id_text(c, key)).filter(|id| !id.is_empty() && id != "0");
    clean("reply_id").or_else(|| clean("cid")).unwrap_or_default()
}

pub fn parse_notice(it: &Value) -> Notice {
    let code = it.int("type");
    let nid = it.text("nid_str");
    let mut n = Notice {
        nid: if nid.is_empty() { it.num("nid").to_string() } else { nid },
        code,
        time: it.num("create_time"),
        read: it.flag("has_read"),
        users_count: 1,
        ..Default::default()
    };
    let (mut what, mut text) = ("", "");
    let mut say = |w, t| (what, text) = (w, t);
    match code {
        41 if it.has("digg") => {
            let d = it.at("digg");
            let on_comment = d.at("comment").as_object().is_some_and(|c| !c.is_empty());
            n.kind = NoticeKind::Like;
            n.user = Some(notice_user(d.at("from_user")));
            n.users_count = d.int("merge_count").max(1);
            n.video = notice_video(d.at("aweme"));
            n.comment = d.at("comment").text("text");
            n.comment_id = shown_comment(d.at("comment"));
            if on_comment {
                say("like_comment", tr!("le gustó tu comentario⟦detrás del nombre⟧"));
            } else {
                say("like_video", tr!("le gustó tu video⟦detrás del nombre⟧"));
            }
        }
        31 if it.has("comment") => {
            let c = it.at("comment");
            let cm = c.at("comment");
            n.kind = NoticeKind::Comment;
            n.user = Some(notice_user(cm.at("user")));
            n.video = notice_video(c.at("aweme"));
            n.comment = cm.text("text");
            n.comment_id = shown_comment(cm);
            let main = ["", "0"].contains(&id_text(cm, "reply_id").as_str());
            if main {
                say("comment", tr!("comentó tu video⟦detrás del nombre⟧"));
            } else {
                say("reply", tr!("respondió a tu comentario⟦detrás del nombre⟧"));
            }
        }
        45 if it.has("at") => {
            let a = it.at("at");
            n.kind = NoticeKind::Mention;
            n.user = Some(notice_user(a.at("user_info")));
            n.video = notice_video(a.at("aweme"));
            let text = a.at("comment").text("text");
            n.comment = if text.is_empty() { a.text("content") } else { text };
            n.comment_id = shown_comment(a.at("comment"));
            say("mention", tr!("te mencionó⟦detrás del nombre⟧"));
        }
        33 if it.has("follow") => {
            n.kind = NoticeKind::Follow;
            n.user = Some(notice_user(it.at("follow").at("from_user")));
            say("follow", tr!("empezó a seguirte⟦detrás del nombre⟧"));
        }
        2 if it.has("text") => {
            n.kind = NoticeKind::System;
            n.title = it.at("text").text("title");
            n.text = it.at("text").text("content");
        }
        _ if it.has("template_notice") => {
            let t = it.at("template_notice").at("notice");
            n.kind = NoticeKind::System;
            n.title = t.at("title").text("title");
            n.text = t.text("content");
        }
        _ => {}
    }
    if !what.is_empty() {
        (n.what, n.text) = (what.into(), text.into());
    }
    n
}

fn app_cover(a: &Value) -> String {
    let cover = a.at("video").at("cover");
    match a.at("image_post_info").list("images").first() {
        Some(photo) if cover.list("url_list").is_empty() => pick_image(photo.at("display_image")),
        _ => pick_image(cover),
    }
}

pub(crate) fn parse_history_item(a: &Value, at: &Value) -> Option<Item> {
    if a.str_or("aweme_id", "").is_empty() {
        return None;
    }
    let photos = !a.at("image_post_info").list("images").is_empty();
    let s = a.at("statistics");
    let at = Some(json::any_num(at)).map(|t| if t > 0 { in_ms(t) } else { t }).unwrap_or(0);
    Some(Item {
        id: a.text("aweme_id"),
        desc: a.text("desc"),
        author: app_user(a.at("author")),
        video: Video {
            kind: if photos { VideoKind::Images } else { VideoKind::Video },
            cover: app_cover(a),
            duration: if photos { 0 } else { size(a.at("video"), "duration") / 1000 },
            ..Default::default()
        },
        stats: Stats {
            plays: s.big("play_count"),
            likes: s.big("digg_count"),
            comments: s.big("comment_count"),
            shares: s.big("share_count"),
            collects: s.big("collect_count"),
        },
        liked: a.int("user_digged") == 1,
        saved: a.int("collect_stat") == 1,
        extra: json!({ "viewed_at": at }),
        ..Default::default()
    })
}

pub(crate) fn parse_app_item(a: &Value) -> Option<Item> {
    if a.flag("is_ads") {
        return None;
    }
    let mut item = parse_history_item(a, &Value::Null)?;
    let (video, music) = (a.at("video"), a.at("music"));
    let post = a.at("image_post_info");
    if item.video.kind == VideoKind::Images {
        let photos = post.list("images").iter().map(|i| i.at("display_image"));
        item.video.images = photos.clone().map(pick_image).filter(|u| !u.is_empty()).collect();
        if item.video.images.is_empty() {
            return None;
        }
        (item.video.width, item.video.height) = photos.clone().next().map_or((0, 0), |i| (size(i, "width"), size(i, "height")));
        item.video.title = post.text("title");
        item.video.play_url = first(music.at("play_url"));
        item.video.duration = size(music, "duration");
    } else {
        let url = |addr: &Value| pick_play(addr.list("url_list"));
        let qualities: Vec<Value> = video
            .list("bit_rate")
            .iter()
            .filter(|b| b.int("is_bytevc1") < 2)
            .map(|b| {
                let addr = b.at("play_addr");
                let codec = if b.int("is_h265") == 1 || b.int("is_bytevc1") == 1 { "h265_hvc1" } else { "h264" };
                json!({ "CodecType": codec, "Bitrate": b.int("bit_rate"), "Format": b.str_or("format", ""), "PlayAddr": {
                    "UrlList": [url(addr)], "Width": addr.int("width"), "Height": addr.int("height"), "UrlKey": addr.str_or("url_key", ""),
                } })
            })
            .collect();
        item.video.qualities = parse_qualities(&qualities);
        item.video.play_url = ["play_addr_h264", "play_addr"].iter().map(|k| url(video.at(k))).find(|u| !u.is_empty())?;
        item.video.dynamic_cover = first(video.at("dynamic_cover"));
        (item.video.width, item.video.height) = (size(video, "width"), size(video, "height"));
        item.video.captions = video
            .at("cla_info")
            .list("caption_infos")
            .iter()
            .filter(|c| !c.str_or("url", "").is_empty())
            .map(|c| Caption {
                lang: c.text("lang"),
                code: c.text("language_code"),
                url: c.text("url"),
                auto: c.flag("is_auto_generated"),
                original: c.flag("is_original_caption"),
            })
            .collect();
    }
    item.time = a.any_num("create_time");
    item.video.lang = a.text("desc_language");
    item.video.translatable = a.flag("is_description_translatable");
    let author = a.at("author");
    item.author.relation = author.int("follow_status");
    item.author.verified = !author.str_or("custom_verify", "").is_empty();
    item.music = Music {
        id: music.text("id_str"),
        title: music.text("title"),
        author: music.text("author"),
        cover: pick_image(music.at("cover_thumb")),
        cover_large: pick_image(music.at("cover_medium")),
        play_url: first(music.at("play_url")),
        duration: size(music, "duration"),
        ..Default::default()
    };
    item.extra = Value::Null;
    Some(item)
}

fn in_ms(t: i64) -> i64 {
    if t < 100_000_000_000 { t * 1000 } else { t }
}

pub(crate) fn parse_history_comment(c: &Value) -> Option<HistoryComment> {
    if c.str_or("cid", "").is_empty() {
        return None;
    }
    let text = |v: &Value, key: &str| v.str_or(key, "").trim().to_owned();
    let a = c.at("item");
    let gone = a.str_or("aweme_id", "").is_empty() || a.at("status").flag("is_delete");
    let reply = text(c, "reply_to_reply_text");
    let reply_media = c.flag("reply_to_has_sticker") || c.flag("reply_to_has_audio") || !c.list("reply_to_reply_image_list").is_empty();
    Some(HistoryComment {
        cid: c.text("cid"),
        video_id: c.text("group_id"),
        at: in_ms(c.any_num("create_timestamp")),
        text: text(c, "text"),
        extra: if c.flag("has_sticker") {
            tr!("Sticker")
        } else if c.flag("has_audio") {
            tr!("Audio")
        } else {
            tr!("Foto")
        }
        .into(),
        gone,
        cover: if gone { String::new() } else { app_cover(a) },
        desc: text(a, "desc"),
        author: text(a.at("author"), "nickname"),
        reply_to: text(c, "reply_to_user_name"),
        reply_text: if reply.is_empty() && reply_media { tr!("(foto, sticker o audio)").into() } else { reply },
    })
}

pub fn parse_vtt(body: &str) -> Vec<Cue> {
    static TAGS: LazyLock<Regex> = LazyLock::new(|| Regex::new("<[^>]+>").unwrap());
    let time = |t: &str| (t.trim().split(':').fold(0.0, |s, x| s * 60.0 + x.parse::<f64>().unwrap_or(0.0)) * 1000.0) as i64;
    body.replace('\r', "")
        .split("\n\n")
        .filter_map(|block| {
            let lines: Vec<&str> = block.split('\n').filter(|l| !l.is_empty()).collect();
            let i = lines.iter().position(|l| l.contains("-->"))?;
            let mut times = lines[i].split("-->");
            let (start, end) = (times.next().unwrap_or(""), times.next().unwrap_or(""));
            let text = TAGS.replace_all(&lines[i + 1..].join("\n"), "").trim().to_owned();
            let end = end.trim().split(' ').next().unwrap_or("");
            (!text.is_empty()).then(|| Cue { start: time(start), end: time(end), text })
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn el_comentario_de_una_notificacion() {
        let shown = |v: Value| parse_notice(&v).comment_id;
        let user = serde_json::json!({ "uid": "1" });
        let comment =
            |cid: &str, to: &str| serde_json::json!({ "type": 31, "comment": { "comment": { "cid": cid, "reply_id": to, "user": user } } });
        assert_eq!(shown(comment("55", "0")), "55");
        assert_eq!(shown(comment("55", "44")), "44");
        assert_eq!(
            shown(serde_json::json!({ "type": 41, "digg": { "from_user": user, "comment": { "cid": "66", "text": "hola" } } })),
            "66"
        );
        assert_eq!(shown(serde_json::json!({ "type": 41, "digg": { "from_user": user, "aweme": { "aweme_id": "9" } } })), "");
    }
}
