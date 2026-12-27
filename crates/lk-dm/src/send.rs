use crate::conv::GroupInvite;
use crate::core::{Dm, Inner, Me, Target, no_connection};
use crate::message::{Extra, Kind, Message};
use crate::pb::Pb;
use crate::upload::Photo;
use crate::util::{uuid, write_file};
use base64::Engine;
use base64::engine::general_purpose::STANDARD as B64;
use lk_lang::tr;
use lk_model::{Item, LiveRoom, Music, User, VideoKind};
use serde_json::{Value, json};
use std::path::Path;

const PET_SCENE: &str = "streak_group_pet_egg_invitation";
const BANNER_SCENE: &str = "collection";
fn unknown_chat() -> &'static str {
    tr!("Chat desconocido")
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct MentionTarget {
    pub name: String,
    pub uid: String,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct SendOptions {
    pub client_id: String,
    pub visible_to: Vec<String>,
    pub hidden_from: Vec<String>,
    pub mentions: Vec<MentionTarget>,
}

impl SendOptions {
    fn client_id(&self) -> String {
        if self.client_id.is_empty() { uuid() } else { self.client_id.clone() }
    }
}

fn image(url: &str) -> Value {
    json!({ "uri": "", "url_list": if url.is_empty() { vec![] } else { vec![url] } })
}

fn image_always(url: &str) -> Value {
    json!({ "uri": "", "url_list": [url] })
}

fn or<'a>(a: &'a str, b: &'a str) -> &'a str {
    if a.is_empty() { b } else { a }
}

fn tag_mentions(text: &str, mentions: &[MentionTarget]) -> (String, Vec<Value>, Vec<String>) {
    let mut sorted: Vec<&MentionTarget> = mentions.iter().filter(|m| !m.name.is_empty()).collect();
    sorted.sort_by_key(|m| std::cmp::Reverse(m.name.encode_utf16().count()));
    let (mut out, mut infos, mut uids) = (String::new(), Vec::new(), Vec::<String>::new());
    let (mut rest, mut units) = (text, 0);
    while let Some(c) = rest.chars().next() {
        let hit = rest.strip_prefix('@').and_then(|r| sorted.iter().find_map(|m| Some((*m, r.strip_prefix(&*m.name)?))));
        if let Some((m, after)) = hit {
            let tag = format!("@\u{2068}{}\u{2069}", m.name);
            let len = tag.encode_utf16().count();
            infos.push(json!({
                "rich_text_type": if m.uid == "0" { 2 } else { 1 }, "mentioned_uid": m.uid, "mention_method": 0,
                "position": units, "length": len, "status": 0, "needToBeAnonymous": false, "anonymousStartPosition": -1,
            }));
            if !uids.contains(&m.uid) {
                uids.push(m.uid.clone());
            }
            out += &tag;
            units += len;
            rest = after;
        } else {
            out.push(c);
            units += c.len_utf16();
            rest = &rest[c.len_utf8()..];
        }
    }
    (out, infos, uids)
}

fn quote_hint(to: &Message, own: &str) -> String {
    let kind = if to.msg_type == 0 { 7 } else { to.msg_type };
    let quoted = match to.kind {
        Kind::Video | Kind::Photo => json!({
            "aweType": if to.kind == Kind::Photo { 810 } else { 800 }, "itemId": to.video_id, "uid": to.video_uid,
            "cover_url": { "url_list": [to.cover] },
        })
        .to_string(),
        Kind::Sticker => json!({ "aweType": 1805 }).to_string(),
        _ if !to.raw_content.is_empty() => match crate::json::parse(to.raw_content.as_bytes()) {
            Value::Object(o) => Value::Object(o).to_string(),
            _ => "{}".into(),
        },
        Kind::Text => json!({ "aweType": 700, "text": to.text }).to_string(),
        _ => json!({ "aweType": kind, "text": "" }).to_string(),
    };
    json!({
        "content": quoted, "refmsg_uid": if to.mine { own } else { &to.sender }, "refmsg_sec_uid": "", "refmsg_type": kind,
        "refmsg_sub_type": "", "refmsg_content": quoted, "refmsg_template_quote": "",
    })
    .to_string()
}

pub(crate) fn reference(to: Option<&Message>, own: &str) -> Pb {
    let Some(to) = to.filter(|m| !m.id.is_empty()) else { return Pb::new() };
    let id = to.id.parse().unwrap_or(0);
    Pb::new().bytes(11, Pb::new().varint(1, id).str(2, &quote_hint(to, own)).varint(3, id).varint(4, to.index as u64))
}

impl Inner {
    fn message_body(t: &Target, content: &str, mentioned: bool, client_id: &str, msg_type: i32) -> Pb {
        let mut b = t.pb_kind().str(4, content);
        if mentioned {
            b = b.kv(5, "s:mentioned_users", "");
        }
        b.kv(5, "s:client_message_id", client_id).varint(6, msg_type as u64).str(7, "deprecated").str(8, client_id)
    }

    fn send_message(self: &Me, t: &Target, inner: Pb, client_id: String, msg_type: i32) -> String {
        self.wait_sent(&client_id, &t.id, msg_type == 1803 && t.kind != 1);
        self.ws_command(100, t.inbox, 100, &inner.0, true);
        client_id
    }

    fn send_body(self: &Me, conv: &str, msg_type: i32, content: &str, extra: Pb, client_id: String) -> String {
        let (target, connected) = {
            let st = self.state.lock();
            (st.target(conv), st.connected)
        };
        match target {
            None => self.send_failed(conv, client_id, unknown_chat()),
            Some(t) if t.request => self.send_failed(conv, client_id, tr!("Acepta la solicitud antes de responder")),
            Some(_) if !connected => self.send_failed(conv, client_id, no_connection()),
            Some(t) => {
                let inner = Self::message_body(&t, content, true, &client_id, msg_type).raw(extra);
                self.send_message(&t, inner, client_id, msg_type)
            }
        }
    }

    fn share(self: &Me, conv: &str, missing: Option<&str>, msg_type: i32, content: Value) -> String {
        let client_id = uuid();
        let (target, connected) = {
            let st = self.state.lock();
            (st.target(conv), st.connected)
        };
        let Some(t) = target else { return self.send_failed(conv, client_id, unknown_chat()) };
        if !connected {
            return self.send_failed(conv, client_id, no_connection());
        }
        if let Some(why) = missing {
            return self.send_failed(conv, client_id, why);
        }
        let inner = Self::message_body(&t, &content.to_string(), false, &client_id, msg_type);
        self.send_message(&t, inner, client_id, msg_type)
    }

    fn visibility(&self, t: &Target, o: &SendOptions) -> Pb {
        let n = |u: &String| u.parse().unwrap_or(0);
        if t.kind != 2 {
            return Pb::new();
        }
        if o.visible_to.is_empty() {
            return o.hidden_from.iter().fold(Pb::new(), |b, u| b.varint(16, n(u)));
        }
        o.visible_to.iter().chain([&self.own()]).fold(Pb::new(), |b, u| b.varint(15, n(u)))
    }

    fn upload_target(&self, conv: &str) -> Result<Target, &'static str> {
        match self.state.lock().target(conv) {
            None => Err(unknown_chat()),
            Some(t) if t.request => Err(tr!("Acepta la solicitud antes de responder")),
            Some(t) => Ok(t),
        }
    }

    fn send_photo(self: &Me, conv: &str, file: &Path, options: &SendOptions) -> String {
        let client_id = options.client_id();
        let t = match self.upload_target(conv) {
            Ok(t) => t,
            Err(e) => return self.send_failed(conv, client_id, e),
        };
        let who = self.visibility(&t, options);
        let (me, conv, file, id, epoch) = (self.clone(), conv.to_owned(), file.to_owned(), client_id.clone(), self.epoch());
        self.spawn(async move {
            match me.upload_photo(&file, &id).await {
                _ if me.epoch() != epoch => {}
                Err(e) => _ = me.send_failed(&conv, id, &e),
                Ok(p) => _ = me.send_body(&conv, 1802, "", photo_body(&p).raw(who), id),
            }
        });
        client_id
    }
}

fn photo_body(p: &Photo) -> Pb {
    let size = Pb::new().varint(1, u64::from(p.width)).varint(2, u64::from(p.height));
    let image = Pb::new().str(1, &p.uri).bytes(5, &size).str(6, &p.key);
    let meta = Pb::new()
        .str(1, "")
        .kv(2, "image_width", &p.width.to_string())
        .kv(2, "image_height", &p.height.to_string())
        .kv(2, "decrypt_key", &p.key)
        .kv(2, "effect_ids", "")
        .kv(2, "is_dm_text_icon", "0")
        .kv(2, "has_text", "0");
    let card = Pb::new()
        .bytes(1, &image)
        .bytes(2, &image)
        .bytes(3, Pb::new().text(1, "Enviaste una 📷").text(2, "envió una 📷").text(3, "[foto]"))
        .bytes(5, Pb::new().bytes(1, Pb::new().bytes(5, &size).varint(7, 3)))
        .bytes(200, Pb::new().bytes(1, meta));
    let media = Pb::new().varint(1, 1).str(2, &p.uri).str(3, &p.key).bytes(10, size.varint(4, p.size));
    Pb::new().bytes(13, Pb::new().bytes(4, card)).bytes(17, media)
}

fn video_body(v: &crate::upload::Video) -> Pb {
    let size = Pb::new().varint(1, v.width as u64).varint(2, v.height as u64);
    let one = Pb::new().str(1, &v.vid).varint(2, 0).bytes(3, Pb::new().str(1, &v.cover)).bytes(6, &size);
    let card = Pb::new().bytes(1, one).bytes(200, Pb::new().bytes(1, Pb::new().str(1, &v.vid)));
    let info = size.varint(3, v.ms as u64).varint(4, v.size).str(5, "video.mp4").str(6, &v.codec);
    Pb::new().bytes(13, Pb::new().bytes(5, card)).str(14, "private_video").bytes(17, Pb::new().varint(1, 2).str(2, &v.vid).bytes(10, info))
}

impl Dm {
    fn body(&self, conv: &str, msg_type: i32, content: &str, extra: Pb) -> String {
        self.0.send_body(conv, msg_type, content, extra, uuid())
    }

    fn failed(&self, conv: &str, error: &str) -> String {
        self.0.send_failed(conv, uuid(), error)
    }

    pub fn send_text(&self, conv_id: &str, text: &str, reply_to: Option<&Message>, options: &SendOptions) -> String {
        let me = &self.0;
        let client_id = options.client_id();
        let text = text.trim();
        let (target, connected, own, bubble) = {
            let mut st = me.state.lock();
            st.typing_sent.remove(conv_id);
            (st.target(conv_id), st.connected, st.own.clone(), st.bubble.clone())
        };
        let Some(t) = target.filter(|_| !text.is_empty()) else { return me.send_failed(conv_id, client_id, unknown_chat()) };
        if !connected {
            return me.send_failed(conv_id, client_id, no_connection());
        }
        let reply = reply_to.filter(|m| !m.id.is_empty());
        let (text, infos, mentioned) = tag_mentions(text, &options.mentions);
        let mut said = json!({ "aweType": if reply.is_some() { 703 } else if infos.is_empty() { 0 } else { 700 }, "text": text });
        if !infos.is_empty() {
            said["rich_text_infos"] = infos.into();
        }
        let mut inner = Inner::message_body(&t, &said.to_string(), true, &client_id, 7).raw(reference(reply, &own));
        if !mentioned.is_empty() {
            inner = inner.kv(5, "a:mentioned_uids", &mentioned.join(","));
        }
        inner = inner.raw(me.visibility(&t, options));
        if let Some(style) = bubble.parse::<u64>().ok().filter(|n| *n != 0) {
            inner = inner.bytes(19, Pb::new().bytes(7, Pb::new().varint(1, style)));
        }
        me.send_message(&t, inner, client_id, 7)
    }

    pub fn send_card(&self, conv_id: &str, text: &str, title: &str, signature: &str, design: &str) -> String {
        let written = Pb::new().str(1, text).str(2, title).str(3, signature).varint(4, 1).str(5, or(design, "normal"));
        let preview =
            Pb::new().text(1, "Enviaste una tarjeta").text(2, "envió una tarjeta").text(3, "[Tarjeta]").text(7, "envió una tarjeta");
        let card = Pb::new().bytes(2, written).bytes(101, preview).bytes(200, Pb::new().bytes(1, Pb::new().str(1, "")));
        self.body(conv_id, 1814, "", Pb::new().bytes(13, Pb::new().bytes(15, card)).str(14, "greeting_card"))
    }

    pub fn send_banner(&self, conv_id: &str, title: &str, subtitle: &str) -> String {
        let head = Pb::new().bytes(1, Pb::new().varint(7, 0)).text(2, title).text(3, subtitle);
        let link = Pb::new().str(1, "aweme://collection/detail?collection_id=1&enter_from=chat").varint(2, 0).str(3, "");
        let preview = (1..=3).fold(Pb::new(), |b, n| b.text(n, title));
        let mut args = Pb::new().str(1, "1");
        for k in ["title", "subtitle", "quote_preview", "sender_preview", "receiver_preview"] {
            let said = if k == "subtitle" { subtitle } else { title };
            args = args.kv(2, k, "").kv(2, &format!("{k}_args"), &json!([said]).to_string());
        }
        let card = Pb::new().bytes(1, head).bytes(3, link).bytes(4, preview).bytes(200, Pb::new().bytes(1, args));
        self.body(conv_id, 1801, "", Pb::new().bytes(13, Pb::new().bytes(2, card)).str(14, BANNER_SCENE))
    }

    pub fn send_pet_invite(&self, conv_id: &str) -> String {
        let page = Pb::new()
            .str(1, PET_SCENE)
            .str(2, "aweme://roma_redirect/?spark_page=im_group_chat_streak_pet_invitation")
            .str(3, "streak_pet")
            .str(4, "tiktok_social")
            .str(5, &uuid())
            .varint(6, 190)
            .varint(7, 180)
            .varint(8, 10001)
            .str(9, r#"{"bizData":{"status":"PENDING","hasExpired":"0","type":"hatch"}}"#);
        let preview = Pb::new()
            .text(1, "Invitaste a cuidar una Mascota de racha")
            .text(2, "te invitó a cuidar una Mascota de racha")
            .text(3, "[Mascota de racha]");
        let keys = Pb::new()
            .kv(2, "quote_preview", "dm_quotedReply_streakPet")
            .kv(2, "sender_preview", "dm_streaks_groupChat_inbox_growPetTogether")
            .kv(2, "receiver_preview", "dm_streaks_groupChat_inbox_receiver_growPetTogether");
        let card = Pb::new().bytes(1, page).bytes(11, preview).bytes(201, Pb::new().bytes(1, keys));
        self.body(conv_id, 2000, "", Pb::new().bytes(13, Pb::new().bytes(101, card)).str(14, PET_SCENE))
    }

    pub fn share_comment(&self, conv_id: &str, video_id: &str, comment_id: &str) -> String {
        if video_id.is_empty() || comment_id.is_empty() {
            return self.failed(conv_id, tr!("Comentario desconocido"));
        }
        self.body(conv_id, 40, &json!({ "aweme_id": video_id, "comment_id": comment_id }).to_string(), Pb::new())
    }

    pub fn share_music(&self, conv_id: &str, music: &Music) -> String {
        if music.id.is_empty() {
            return self.failed(conv_id, tr!("Sonido desconocido"));
        }
        let o = json!({
            "music_id": music.id, "title": music.title, "user_count": music.video_count, "cover_url": [],
            "music_cover": image(&music.cover), "push_detail": music.title,
        });
        self.body(conv_id, 22, &o.to_string(), Pb::new())
    }

    pub fn share_live(&self, conv_id: &str, room: &LiveRoom) -> String {
        let o = &room.owner;
        let name = or(&o.nickname, &o.username);
        let content = json!({
            "room_id": room.id, "room_owner_id": o.uid, "room_owner_sec_id": o.sec_uid, "room_owner_name": name,
            "room_owner_avatar": image_always(&o.avatar), "cover_url": image_always(&room.cover),
            "push_detail": name, "share_live_trace_id": uuid(),
        });
        self.0.share(conv_id, room.id.is_empty().then_some(tr!("LIVE desconocido")), 1021, content)
    }

    pub fn share_profile(&self, conv_id: &str, profile: &User) -> String {
        let nick = or(&profile.nickname, &profile.username);
        let content = json!({
            "uid": profile.uid, "secUID": profile.sec_uid, "name": nick, "desc": profile.username,
            "avatar": image_always(&profile.avatar), "cover_url": [], "push_detail": nick,
        });
        self.0.share(conv_id, profile.username.is_empty().then_some(tr!("Perfil desconocido")), 25, content)
    }

    pub fn share_video(&self, conv_id: &str, item: &Item) -> String {
        let mut content = json!({
            "aweType": if item.video.kind == VideoKind::Images { 810 } else { 800 }, "uid": item.author.uid, "itemId": item.id,
            "cover_url": image(&item.video.cover), "content_thumb": image(&item.author.avatar), "content_name": item.author.username,
            "cover_width": item.video.width, "cover_height": item.video.height,
        });
        if !item.desc.is_empty() {
            content["content_title"] = item.desc.as_str().into();
        }
        self.0.share(conv_id, item.id.is_empty().then_some(tr!("Video desconocido")), 8, content)
    }

    pub fn send_sticker(&self, conv_id: &str, sticker: &str) -> String {
        self.send_sticker_to(conv_id, sticker, None)
    }

    pub(crate) fn send_sticker_to(&self, conv_id: &str, sticker: &str, reply_to: Option<&Message>) -> String {
        let (scene, card) = sticker.split_once(':').unwrap_or((sticker, ""));
        match B64.decode(card) {
            Ok(card) if !card.is_empty() => {
                let own = self.0.own();
                self.body(conv_id, 1805, "", Pb::new().bytes(13, Pb::new().bytes(7, card)).str(14, scene).raw(reference(reply_to, &own)))
            }
            _ => self.failed(conv_id, tr!("Este sticker no se puede reenviar")),
        }
    }

    pub fn send_gif(&self, conv_id: &str, url: &str, width: i32, height: i32) -> String {
        let Some(rest) = url.strip_prefix("https://") else {
            return self.failed(conv_id, tr!("El GIF tiene que ser un enlace https"));
        };
        let path = rest.split(['?', '#']).next().and_then(|r| r.split_once('/')).map_or("", |p| p.1);
        let o = json!({
            "aweType": 502, "display_name": "GIF", "width": width, "height": height, "image_id": 0,
            "image_type": path.rsplit('.').next().unwrap_or_default().to_lowercase(), "is_card": false, "package_id": 0,
            "reference_scene": 0, "sticker_id": "", "url": { "data_size": 0, "height": 0, "width": 0, "url_list": [url] },
        });
        self.body(conv_id, 5, &o.to_string(), Pb::new().kv(5, "a:src", "tenor"))
    }

    pub fn send_group_invite(&self, conv_id: &str, g: &GroupInvite) -> String {
        if g.conv_id.is_empty() || g.invite_id.is_empty() {
            return self.failed(conv_id, tr!("Invitación desconocida"));
        }
        let content = json!({
            "aweType": 103301, "invite_id": g.invite_id,
            "group": {
                "conversation_id": g.conv_id, "conversation_short_id": g.conv_id.parse::<i64>().unwrap_or(0), "name": g.name,
                "avatar_url": g.avatar, "group_size": g.members,
            },
            "inviter_name": self.0.account.me().nickname,
            "event_extra": { "invite_enter_from": "chat", "invite_enter_method": "share_link", "invite_event": "send_group_inv" },
        });
        self.body(conv_id, 1033, &content.to_string(), Pb::new())
    }

    pub fn send_photo(&self, conv_id: &str, file: &Path, options: &SendOptions) -> String {
        self.0.send_photo(conv_id, file, options)
    }

    pub fn send_video_file(&self, conv_id: &str, file: &Path, options: &SendOptions) -> String {
        let me = self.0.clone();
        let client_id = options.client_id();
        let t = match me.upload_target(conv_id) {
            Ok(t) => t,
            Err(e) => return me.send_failed(conv_id, client_id, e),
        };
        let who = me.visibility(&t, options);
        let (conv, file, id, epoch) = (conv_id.to_owned(), file.to_owned(), client_id.clone(), me.epoch());
        self.0.spawn(async move {
            match me.upload_video(&file, &id).await {
                _ if me.epoch() != epoch => {}
                Err(e) => _ = me.send_failed(&conv, id, &e),
                Ok(v) => _ = me.send_body(&conv, 1803, "", video_body(&v).raw(who), id),
            }
        });
        client_id
    }

    pub fn forward(&self, conv_id: &str, m: &Message) -> String {
        match (&m.kind, &m.extra) {
            (Kind::Text, _) => self.send_text(conv_id, &m.text.replace(['\u{2068}', '\u{2069}'], ""), None, &SendOptions::default()),
            (Kind::Sticker, _) if !m.sticker_card.is_empty() => self.send_sticker(conv_id, &m.sticker_card),
            (Kind::Sticker, _) => self.send_gif(conv_id, &m.image, 200, 200),
            (Kind::Card, Some(Extra::Card { signature, design })) => self.send_card(conv_id, &m.text, &m.title, signature, design),
            (Kind::Banner, _) => self.send_banner(conv_id, &m.title, &m.text),
            (Kind::Image, _) => {
                let (me, conv, id) = (self.0.clone(), conv_id.to_owned(), uuid());
                let big = !m.media.url.is_empty();
                let (url, key) = if big { (&m.media.url, &m.media.key) } else { (&m.media.thumb_url, &m.media.thumb_key) };
                let (url, key, client_id, epoch) = (url.clone(), key.clone(), id.clone(), me.epoch());
                self.0.spawn(async move {
                    let got = me.fetch_photo(&url, &key, None).await;
                    if me.epoch() != epoch {
                        return;
                    }
                    let made = got.and_then(|data| {
                        let path = me.dirs.cache.join("pasted").join(format!("{id}.{}", crate::media::photo_suffix(&data)));
                        if write_file(&path, &data) { Ok(path) } else { Err(tr!("No se pudo preparar la foto").to_owned()) }
                    });
                    match made {
                        Err(e) => _ = me.send_failed(&conv, id, &e),
                        Ok(path) => _ = me.send_photo(&conv, &path, &SendOptions { client_id: id, ..Default::default() }),
                    }
                });
                client_id
            }
            (Kind::Video | Kind::Photo | Kind::Audio | Kind::Profile | Kind::Live | Kind::Comment | Kind::Invite, _)
                if !m.raw_content.is_empty() =>
            {
                self.body(conv_id, m.msg_type, &m.raw_content, Pb::new())
            }
            _ => self.failed(conv_id, tr!("Este mensaje no se puede reenviar")),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn menciones() {
        let who = |n: &str, u: &str| MentionTarget { name: n.into(), uid: u.into() };
        let (t, infos, uids) = tag_mentions("😀 @Ana María y @Ana, @todos", &[who("Ana", "5"), who("Ana María", "7"), who("todos", "0")]);
        assert_eq!(t, "😀 @\u{2068}Ana María\u{2069} y @\u{2068}Ana\u{2069}, @\u{2068}todos\u{2069}");
        assert_eq!(uids, ["7", "5", "0"]);
        assert_eq!((infos[0]["position"].as_u64(), infos[0]["length"].as_u64()), (Some(3), Some(12)));
        assert_eq!((infos[2]["rich_text_type"].as_u64(), infos[1]["rich_text_type"].as_u64()), (Some(2), Some(1)));
    }
}
