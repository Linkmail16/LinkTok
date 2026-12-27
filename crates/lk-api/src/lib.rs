mod account;
mod captcha;
pub mod cleanup;
mod comments;
pub mod compat;
mod event;
mod extras;
mod feed;
mod feed_model;
mod http;
mod json;
pub mod legacy;
mod login;
mod notices;
mod parse;
mod pasted;
pub mod prefs;
mod profile;
mod search;
mod session;
mod settings;
mod storage;
mod stories;
mod telemetry;
mod translate;

#[cfg(unix)]
pub use captcha::captcha_window;
pub use captcha::{Captcha, CaptchaEvent, Component, MouseAction, Place, captcha_closed};
pub use event::Event;
pub use feed_model::FeedModel;
pub use parse::{parse_comment, parse_item, parse_notice, parse_search_user, parse_user_info, parse_vtt};
pub use prefs::{PrefValue, Prefs};
pub use storage::Storage;
pub use translate::{speaks, translatable};

use crossbeam_channel::Sender;
use feed::ListCursor;
use lk_model::User;
use lk_net::web::Transport;
use lk_net::{AccountEvent, WebSession};
use parking_lot::{Mutex, MutexGuard, RwLock};
use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::{Arc, Weak};

pub type Wake = Arc<dyn Fn() + Send + Sync>;

pub struct Config {
    pub session_dir: PathBuf,
    pub prefs: Prefs,
    pub transport: Transport,
}

impl Default for Config {
    fn default() -> Self {
        Self { session_dir: lk_data::data_dir().into(), prefs: Prefs::new(), transport: Arc::new(|r| Box::pin(lk_net::send(r))) }
    }
}

type Listener = Arc<dyn Fn(AccountEvent) + Send + Sync>;

#[derive(Clone)]
pub struct Api(Arc<Inner>);

pub(crate) struct Inner {
    events: Sender<Event>,
    wake: Wake,
    session_dir: PathBuf,
    prefs: Prefs,
    transport: Transport,
    web: RwLock<Arc<WebSession>>,
    state: Mutex<State>,
    tea: Mutex<telemetry::Tea>,
    login: Mutex<Option<login::Flow>>,
    listeners: Mutex<Vec<Listener>>,
}

#[derive(Default)]
pub(crate) struct State {
    session_name: String,
    has_session: bool,
    me: User,
    me_turn: u64,

    session_expired: bool,
    beat_pending: bool,
    last_beat: i64,
    beat_turn: u64,

    feed_pulls: i32,
    vv_count: i64,
    vv_count_fyp: i64,
    last_live_watch: i64,
    window: (i32, i32),
    list_cursors: HashMap<String, ListCursor>,
    stories: stories::Asked,
    posts_blocked: i64,
    video_search: HashMap<String, String>,
    translations: translate::Known,
}

impl Api {
    pub fn new(events: Sender<Event>, wake: Wake) -> Self {
        Self::with(events, wake, Config::default())
    }

    pub fn with(events: Sender<Event>, wake: Wake, config: Config) -> Self {
        let Config { session_dir, prefs, transport } = config;
        let state = State {
            vv_count: prefs.long("feed/vv_count", 0),
            vv_count_fyp: prefs.long("feed/vv_count_fyp", 0),
            last_live_watch: prefs.long("feed/watch_live_last", 0),
            window: (1583, 911),
            ..Default::default()
        };
        let api = Self(Arc::new(Inner {
            events,
            wake,
            session_dir,
            prefs,
            transport,
            web: RwLock::new(Arc::new(WebSession::new(&Default::default(), "", "", ""))),
            state: Mutex::new(state),
            tea: Mutex::default(),
            login: Mutex::default(),
            listeners: Mutex::default(),
        }));
        api.use_web(WebSession::new(&Default::default(), "", "", ""));
        api
    }

    pub fn prefs(&self) -> &Prefs {
        &self.0.prefs
    }

    pub(crate) fn inner(&self) -> &Inner {
        &self.0
    }

    pub(crate) fn weak(&self) -> Weak<Inner> {
        Arc::downgrade(&self.0)
    }

    pub(crate) fn upgrade(weak: &Weak<Inner>) -> Option<Self> {
        weak.upgrade().map(Self)
    }

    pub(crate) fn state(&self) -> MutexGuard<'_, State> {
        self.0.state.lock()
    }

    pub(crate) fn emit(&self, event: Event) {
        let account = match &event {
            Event::MeReceived(me) => Some(AccountEvent::Me(me.clone())),
            Event::AccountRemoved(uid) => Some(AccountEvent::Removed(uid.clone())),
            Event::LoggedOut => Some(AccountEvent::LoggedOut),
            _ => None,
        };
        if let Some(e) = account {
            self.tell(&e);
        }
        let _ = self.0.events.send(event);
        (self.0.wake)();
    }

    pub(crate) fn web(&self) -> Arc<WebSession> {
        self.0.web.read().clone()
    }

    pub(crate) fn tell(&self, event: &AccountEvent) {
        let listeners = self.0.listeners.lock().clone();
        listeners.iter().for_each(|l| l(event.clone()));
    }

    pub(crate) fn run<F>(&self, job: impl FnOnce(Api) -> F)
    where
        F: Future<Output = ()> + Send + 'static,
    {
        lk_net::rt().spawn(job(self.clone()));
    }
}

pub(crate) fn now_ms() -> i64 {
    chrono::Utc::now().timestamp_millis()
}

pub(crate) fn env_set(name: &str) -> bool {
    std::env::var_os(name).is_some()
}
