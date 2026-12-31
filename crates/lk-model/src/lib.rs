use serde::{Deserialize, Serialize};

mod account;
pub mod live_room;
pub use account::*;

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct User {
    pub uid: String,
    pub username: String,
    pub nickname: String,
    pub avatar: String,
    pub sec_uid: String,
    pub verified: bool,
    pub relation: i32,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum VideoKind {
    #[default]
    Video,
    Images,
    Live,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Quality {
    pub p: u32,
    pub kbps: u32,
    pub hevc: bool,
    pub url: String,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Caption {
    pub lang: String,
    pub code: String,
    pub url: String,
    pub auto: bool,
    pub original: bool,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Video {
    pub kind: VideoKind,
    pub play_url: String,
    pub qualities: Vec<Quality>,
    pub cover: String,
    pub dynamic_cover: String,
    pub width: u32,
    pub height: u32,
    pub duration: u32,
    pub images: Vec<String>,
    pub captions: Vec<Caption>,
    pub room: Option<LiveRoom>,
    pub audio_only: bool,
    pub title: String,
    pub notices: Vec<Label>,
    pub mask: Option<Mask>,
    pub bar_word: String,
    pub comment_word: String,
    pub words: Vec<String>,
    pub texts: Vec<String>,
    pub lang: String,
    pub translatable: bool,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum LabelKind {
    #[default]
    Warn,
    Ai,
    AiCreator,
    Paid,
    Promo,
    State,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Label {
    pub kind: LabelKind,
    pub user: String,
    pub text: String,
    pub url: String,
    pub key: String,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Mask {
    Sensitive,
    Flashing,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Stats {
    pub likes: i64,
    pub comments: i64,
    pub shares: i64,
    pub collects: i64,
    pub plays: i64,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Music {
    pub id: String,
    pub title: String,
    pub author: String,
    pub cover: String,
    pub cover_large: String,
    pub play_url: String,
    pub duration: u32,
    pub original: bool,
    pub video_count: i64,
    pub author_username: String,
    pub author_nickname: String,
    pub author_avatar: String,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Item {
    pub id: String,
    pub desc: String,
    pub time: i64,
    pub author: User,
    pub video: Video,
    pub stats: Stats,
    pub music: Music,
    pub liked: bool,
    pub saved: bool,
    pub pinned: bool,
    pub reposters: Vec<String>,
    pub no_repost: bool,
    pub extra: serde_json::Value,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Mention {
    pub start: usize,
    pub end: usize,
    pub uid: String,
    pub sec_uid: String,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Comment {
    pub id: String,
    pub text: String,
    pub time: i64,
    pub likes: i64,
    pub liked: bool,
    pub replies: i64,
    pub user: User,
    pub reply_id: String,
    pub reply_to: String,
    pub reply_to_nick: String,
    pub reply_to_cid: String,
    pub preview: Vec<Comment>,
    pub author_liked: bool,
    pub pinned: bool,
    pub is_creator: bool,
    pub mentions: Vec<Mention>,
    pub sticker: String,
    pub sticker_json: String,
    pub image: String,
    pub image_full: String,
    pub media_w: u32,
    pub media_h: u32,
    pub lang: String,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct LiveStream {
    pub key: String,
    pub label: String,
    pub url: String,
    pub height: u32,
    pub codec: String,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct LiveRoom {
    pub id: String,
    pub title: String,
    pub cover: String,
    pub owner: User,
    pub viewers: i64,
    pub likes: i64,
    pub landscape: bool,
    pub streams: Vec<LiveStream>,
    pub stream: usize,
    pub preview_stream: usize,
    pub status: i32,
    pub hashtag: String,
    pub extra: serde_json::Value,
}
