use crate::{Item, LiveRoom, Music, User};
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Profile {
    pub user: User,
    pub avatar_thumb: String,
    pub signature: String,
    pub private: bool,
    pub story: i32,
    pub bio_link: String,
    pub followers: i64,
    pub following: i64,
    pub likes: i64,
    pub videos: i64,
    pub friends: i64,
    pub artist: bool,
    pub partial: bool,
    pub partial_reason: String,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct UserEntry {
    pub user: User,
    pub private: bool,
    pub signature: String,
    pub followers: i64,
    pub likes: Option<i64>,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Song {
    pub music: Music,
    pub saved: bool,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct ProfileSticker {
    pub id: String,
    pub kind: i32,
    pub uri: String,
    pub creator: String,
    pub set: String,
    pub w: i32,
    pub h: i32,
    pub reco: String,
    pub url: String,
    pub video_id: String,
}

#[derive(Clone, Debug, PartialEq)]
pub enum SearchResults {
    Videos(Vec<Item>),
    Users(Vec<UserEntry>),
    Live(Vec<LiveRoom>),
}

impl SearchResults {
    pub fn len(&self) -> usize {
        match self {
            Self::Videos(v) => v.len(),
            Self::Users(v) => v.len(),
            Self::Live(v) => v.len(),
        }
    }

    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct GuideWord {
    pub word: String,
    pub group_id: String,
    pub hot: bool,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct ExploreTab {
    pub kind: i32,
    pub label: String,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct ExploreTopic {
    pub title: String,
    pub videos: Vec<Item>,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Cue {
    pub start: i64,
    pub end: i64,
    pub text: String,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum NoticeKind {
    #[default]
    Other,
    Like,
    Comment,
    Mention,
    Follow,
    System,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct NoticeUser {
    pub user: User,
    pub follows_me: bool,
    pub following: bool,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct NoticeVideo {
    pub id: String,
    pub desc: String,
    pub cover: String,
    pub author: String,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Notice {
    pub nid: String,
    pub code: i32,
    pub kind: NoticeKind,
    pub time: i64,
    pub read: bool,
    pub user: Option<NoticeUser>,
    pub users_count: i32,
    pub video: Option<NoticeVideo>,
    pub comment: String,
    pub comment_id: String,
    pub title: String,
    pub what: String,
    pub text: String,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct HistoryComment {
    pub cid: String,
    pub video_id: String,
    pub at: i64,
    pub text: String,
    pub extra: String,
    pub gone: bool,
    pub cover: String,
    pub desc: String,
    pub author: String,
    pub reply_to: String,
    pub reply_text: String,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct AccountSettings {
    pub private_account: bool,
    pub push: Map<String, Value>,
    pub privacy: Map<String, Value>,
    pub restriction: Map<String, Value>,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct ScreenDay {
    pub day: i32,
    pub night: i32,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Wellbeing {
    pub limit: i32,
    pub sleep_on: bool,
    pub sleep_start: i32,
    pub sleep_end: i32,
    pub weekly: bool,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct MutedWord {
    pub text: String,
    pub scenes: Vec<i32>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct TwoFactorMethod {
    pub kind: i32,
    pub info: String,
    pub pseudo_id: String,
    pub label: String,
    pub rate_limited: bool,
    pub is_default: bool,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ProfileChanges {
    pub username: String,
    pub nickname: Option<String>,
    pub signature: Option<String>,
    pub avatar_file: Option<std::path::PathBuf>,
}
