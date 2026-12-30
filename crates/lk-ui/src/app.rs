use crate::clients::Clients;
use crate::desktop::Alerts;
use crate::images::Images;
use crate::player::Media;
use crate::settings::Settings;
use crate::state::AppState;
use egui::Ui;
use lk_lang::tr;
use lk_model::{LiveRoom, Music, User};
use std::collections::HashMap;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Section {
    ForYou = 0,
    Saved = 1,
    Notifications = 2,
    Messages = 3,
    Live = 4,
    Explore = 5,
    Following = 6,
    Friends = 7,
}

impl Section {
    pub const ALL: [Self; 8] =
        [Self::ForYou, Self::Saved, Self::Notifications, Self::Messages, Self::Live, Self::Explore, Self::Following, Self::Friends];
    pub fn from_number(n: usize) -> Option<Self> {
        Self::ALL.get(n).copied()
    }

    pub fn title(self) -> &'static str {
        match self {
            Self::ForYou => tr!("Para ti"),
            Self::Saved => tr!("Guardados"),
            Self::Notifications => tr!("Notificaciones"),
            Self::Messages => tr!("Mensajes"),
            Self::Live => "LIVE",
            Self::Explore => tr!("Explorar"),
            Self::Following => tr!("Siguiendo"),
            Self::Friends => tr!("Amigos"),
        }
    }

    pub fn icon(self) -> &'static str {
        ["home", "bookmark", "bell", "send", "tv", "compass", "user-check", "users"][self as usize]
    }
}

#[derive(Clone, Debug)]
pub enum Go {
    Section(Section),
    Chat(String),
    Group(lk_dm::GroupInvite),
    Profile { username: String, nickname: String, avatar: String },
    Search(String),
    Settings(String),
    Music(Music),
    Live { list: Vec<LiveRoom>, index: usize },
    LiveTab { room: Box<LiveRoom>, focus: bool },
    Stories { uid: String, username: String, from: Vec<User> },
    Image { url: String, name: String },
    Video { id: String, username: String, comment: String },
    Link(String),
    LiveUser(String),
    Floating(Box<Floating>),
    CloseOverlay,
    CloseTab,
    Language,
    Accounts,
    Quick(String),
}

impl Go {
    pub fn profile(username: &str, nickname: &str, avatar: &str) -> Self {
        Self::Profile { username: username.into(), nickname: nickname.into(), avatar: avatar.into() }
    }

    pub fn user(u: &User) -> Self {
        Self::profile(&u.username, &u.nickname, &u.avatar)
    }
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Floating {
    pub url: String,
    pub name: String,
    pub aspect: f32,
    pub position: i64,
    pub room: Option<Box<LiveRoom>>,
    pub turn: u32,
}

pub trait Page {
    fn ui(&mut self, ui: &mut Ui, cx: &mut AppCtx);
    fn active(&mut self, _on: bool, _cx: &mut AppCtx) {}
    fn event(&mut self, _event: &crate::clients::Event, _cx: &mut AppCtx) {}
    fn goto(&mut self, _to: &Go, _cx: &mut AppCtx) {}
    fn title(&self) -> Option<(String, String)> {
        None
    }

    fn keep(&self) -> bool {
        false
    }

    fn done(&self) -> bool {
        false
    }

    fn dev(&mut self, _act: &str, _cx: &mut AppCtx) -> Option<u32> {
        None
    }
}

#[derive(Clone, Debug)]
pub(crate) struct Toast {
    pub text: String,
    pub icon: String,
    pub start: f64,
}

pub(crate) struct Confirm {
    pub key: String,
    pub text: String,
    pub label: String,
}

pub struct AppCtx {
    pub ctx: egui::Context,
    pub images: Images,
    pub settings: Settings,
    pub state: AppState,
    pub clients: Clients,
    pub media: Media,
    pub alerts: Alerts,
    pub me: Option<User>,
    pub unread: i64,
    pub unread_by_group: HashMap<i32, i32>,
    pub messages_unread: i64,
    pub section: Option<Section>,
    pub shown: bool,
    pub focused: bool,
    pub typing: bool,
    pub covered: bool,
    pub under_image: bool,
    pub waiting: bool,
    pub(crate) tray_notice: Option<(String, String)>,
    pub(crate) updates: crate::updates::Updates,
    pub(crate) replies: Vec<(String, String, Box<lk_model::Item>)>,
    pub(crate) credits: crate::credits::Credits,
    pub(crate) going: Vec<Go>,
    pub(crate) toast: Option<Toast>,
    pub(crate) confirm: Option<Confirm>,
    pub(crate) answers: HashMap<String, bool>,
}

impl AppCtx {
    pub fn new(ctx: &egui::Context, images: Images, clients: Clients) -> Self {
        clients.serve(&images);
        let settings = Settings::new(clients.api.prefs().clone());
        let mut state = AppState::default();
        (state.volume, state.muted) = (settings.playback.volume.clamp(0, 100) as f32 / 100.0, settings.playback.muted);
        let media = Media::new(clients.sender(), clients.wake.clone());
        let api = clients.api.clone();
        media.set_cookies(std::sync::Arc::new(move || lk_net::Account::cookie_header(&api)));
        Self {
            ctx: ctx.clone(),
            images,
            settings,
            state,
            media,
            clients,
            alerts: Alerts::default(),
            me: None,
            unread: 0,
            unread_by_group: HashMap::new(),
            messages_unread: 0,
            section: None,
            shown: true,
            focused: true,
            typing: false,
            covered: false,
            under_image: false,
            waiting: false,
            tray_notice: None,
            updates: Default::default(),
            replies: Vec::new(),
            credits: Default::default(),
            going: Vec::new(),
            toast: None,
            confirm: None,
            answers: HashMap::new(),
        }
    }

    pub(crate) fn keep_volume(&mut self) {
        let now = ((self.state.volume * 100.0).round() as i32, self.state.muted);
        let p = &mut self.settings.playback;
        if (p.volume, p.muted) != now && !self.ctx.input(|i| i.pointer.any_down()) {
            (p.volume, p.muted) = now;
            self.settings.save();
        }
    }

    pub fn offline(ctx: &egui::Context) -> Self {
        Self::new(ctx, Images::new(ctx, None), Clients::offline(ctx))
    }

    pub fn looking_at(&self, s: Section) -> bool {
        self.focused && self.section == Some(s)
    }

    pub fn go(&mut self, to: Go) {
        self.going.push(to);
        self.ctx.request_repaint();
    }

    pub fn open_author(&mut self, u: &User) {
        if !u.uid.is_empty() && !self.covered && self.state.story_of(&u.uid) != crate::state::Story::None {
            let from = self.state.story_users.clone();
            self.go(Go::Stories { uid: u.uid.clone(), username: u.username.clone(), from });
        } else {
            self.go(Go::user(u));
        }
    }

    pub fn toast(&mut self, text: impl Into<String>, icon: &str) {
        self.toast = Some(Toast { text: text.into(), icon: icon.into(), start: self.ctx.time() });
        self.ctx.request_repaint();
    }

    pub fn copy_text(&mut self, text: &str, label: &str) {
        if !text.is_empty() {
            self.ctx.copy_text(text.into());
            self.toast(if label.is_empty() { tr!("Copiado") } else { label }, "check");
        }
    }

    pub fn confirm(&mut self, key: &str, text: impl Into<String>, label: &str) {
        self.confirm = Some(Confirm { key: key.into(), text: text.into(), label: label.into() });
        self.ctx.request_repaint();
    }

    pub fn confirmed(&mut self, key: &str) -> Option<bool> {
        self.answers.remove(key)
    }

    pub fn follow(&mut self, u: &User, follow: bool) {
        if u.uid.is_empty() || self.me.as_ref().is_some_and(|m| m.uid == u.uid) {
            return;
        }
        self.state.try_relation(&u.uid, follow as i32);
        self.clients.services.set_follow(&u.uid, &u.sec_uid, follow);
    }

    pub fn away(&self) -> bool {
        let idle = lk_desktop::window::idle_ms();
        let limit = self.settings.playback.afk_minutes;
        limit > 0 && idle as i64 >= i64::from(limit) * 60_000
    }

    pub fn set_language(&mut self, code: &str) {
        if lk_lang::set(code) {
            self.settings.save_language(code);
            let _ = self.clients.sender().send(crate::clients::Event::Language);
            (self.clients.wake)();
        }
    }

    pub fn later(&self, ms: u64) {
        let (tx, wake) = (self.clients.sender(), self.clients.wake.clone());
        lk_net::rt().spawn(async move {
            tokio::time::sleep(std::time::Duration::from_millis(ms)).await;
            let _ = tx.send(crate::clients::Event::Tick);
            wake();
        });
    }

    pub fn play_allowed(&self) -> bool {
        self.shown && !self.covered
    }

    pub fn key(&self, key: egui::Key) -> bool {
        !self.ctx.text_edit_focused() && self.ctx.input_mut(|i| i.consume_key(egui::Modifiers::NONE, key))
    }
}
