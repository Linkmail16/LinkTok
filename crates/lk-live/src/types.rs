use lk_model::{LiveRoom, User};
use serde::Serialize;
use std::collections::HashMap;

#[derive(Clone, Debug, Default, PartialEq, Serialize)]
pub struct Badge {
    pub text: String,
    pub icon: String,
    pub color: String,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize)]
pub struct LiveUser {
    pub user: User,
    pub level: Option<Badge>,
    pub fans: Option<Badge>,
    pub rank: i32,
    pub score: i32,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize)]
pub struct Guest {
    pub user: User,
    pub coins: i64,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum ChatKind {
    #[default]
    Chat,
    Join,
    Like,
    Gift,
    Follow,
    Share,
    Emote,
    System,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize)]
pub struct ChatEvent {
    pub kind: ChatKind,
    pub id: String,
    pub time: i64,
    pub user: LiveUser,
    pub text: String,
    pub count: i32,
    pub gift: String,
    pub describe: String,
    pub image: String,
    pub diamonds: i32,
    pub done: bool,
    pub combo: String,
    pub mine: bool,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize)]
pub struct Category {
    pub name: String,
    pub tag: String,
    pub cover: String,
    pub viewers: i64,
    pub game: bool,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize)]
pub struct CategoryGroup {
    pub name: String,
    pub kind: String,
    pub hidden: bool,
    pub items: Vec<Category>,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize)]
pub struct GiftInfo {
    pub gift: String,
    pub diamonds: i32,
    pub image: String,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize)]
pub struct CardBadge {
    pub scene: i32,
    pub text: String,
    pub icon: String,
    pub color: String,
    pub level: String,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize)]
pub struct UserCard {
    pub user: User,
    pub bio: String,
    pub followers: i64,
    pub following: i64,
    pub likes: i64,
    pub badges: Vec<CardBadge>,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize)]
pub struct Plan {
    pub name: String,
    pub price: String,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize)]
pub struct Subscription {
    pub plans: Vec<Plan>,
    pub perks: Vec<String>,
}

#[derive(Clone, Debug, PartialEq, Serialize)]
pub enum Event {
    CreatorReceived { uid: String, subscription: bool },
    SubscriptionReceived { uid: String, result: Result<Subscription, String> },
    RoomChanged,
    ChatReadyChanged,
    StatsChanged,
    FeedReceived { key: String, rooms: Vec<LiveRoom>, max_time: String, has_more: bool },
    FeedError { key: String, message: String },
    CategoriesReceived { scene: i32, groups: Vec<CategoryGroup> },
    RoomInfo { room_id: String, room: Box<LiveRoom> },
    RoomError { room_id: String, message: String },
    RoomEnded { room_id: String },
    RoomEntered { room_id: String },
    GuestsReceived { room_id: String, people: HashMap<String, Guest> },
    GuestCoins { room_id: String, coins: HashMap<String, i64> },
    ChatEvents { room_id: String, events: Vec<ChatEvent>, history: bool },
    HistoryDone { room_id: String, has_more: bool },
    ViewersReceived { room_id: String, users: Vec<LiveUser>, total: i64 },
    ChatSent { room_id: String, result: Result<Box<ChatEvent>, String> },
    UserRoomReceived { username: String, result: Result<Box<LiveRoom>, String> },
    UserCardReceived { uid: String, result: Result<Box<UserCard>, String> },
    CaptchaRequired(String),
}
