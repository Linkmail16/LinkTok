mod api;
mod chat;
mod guests;
mod pb;
mod room;
mod types;

pub use guests::{GuestInfo, Seat, guest_info};
pub use types::*;

use chat::Room;
use lk_lang::tr;
use lk_model::LiveRoom;
use lk_net::Account;
use parking_lot::{Mutex, MutexGuard};
use std::collections::BTreeSet;
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;
use tokio::task::JoinHandle;

#[derive(Clone)]
pub struct Live(Arc<Owner>);

struct Owner(Arc<Core>);

impl Drop for Owner {
    fn drop(&mut self) {
        self.0.state.lock().stop();
    }
}

struct Core {
    account: Arc<dyn Account>,
    events: crossbeam_channel::Sender<Event>,
    wake: Arc<dyn Fn() + Send + Sync>,
    anonymous: AtomicBool,
    cache: Mutex<Option<PathBuf>>,
    state: Mutex<State>,
}

const GIFTS_FRESH: Duration = Duration::from_secs(7 * 86_400);

#[derive(Default)]
struct State {
    generation: u64,
    room: Room,
    anchor_id: String,
    ws_ok: bool,
    ws_failures: u32,
    polling: bool,
    tasks: Vec<JoinHandle<()>>,
    viewers_running: bool,
    waiting: bool,
    scenes: BTreeSet<i32>,
    lang: &'static str,
}

impl State {
    fn stop(&mut self) {
        self.generation += 1;
        self.tasks.drain(..).for_each(|t| t.abort());
        self.viewers_running = false;
        self.waiting = false;
        self.ws_ok = false;
        self.ws_failures = 0;
        self.polling = false;
    }
}

impl Core {
    fn emit(&self, events: Vec<Event>) {
        if !events.is_empty() {
            events.into_iter().for_each(|e| drop(self.events.send(e)));
            (self.wake)();
        }
    }

    fn finish(&self, state: MutexGuard<State>, events: Vec<Event>) {
        let any = !events.is_empty();
        events.into_iter().for_each(|e| drop(self.events.send(e)));
        drop(state);
        if any {
            (self.wake)();
        }
    }

    fn with_room<T>(&self, generation: u64, change: impl FnOnce(&mut State, &mut Vec<Event>) -> T) -> Option<T> {
        let mut out = Vec::new();
        let mut state = self.state.lock();
        if state.generation != generation {
            return None;
        }
        let result = change(&mut state, &mut out);
        self.finish(state, out);
        Some(result)
    }

    fn leave(&self, state: &mut State, out: &mut Vec<Event>) {
        state.stop();
        state.anchor_id.clear();
        let old = std::mem::take(&mut state.room);
        (state.room.viewers, state.room.likes) = (old.viewers, old.likes);
        state.room.gifts = old.gifts;
        if old.chat_ready {
            out.push(Event::ChatReadyChanged);
        }
        if !old.id.is_empty() {
            out.push(Event::RoomChanged);
        }
    }
}

impl Core {
    fn enter_now(self: Arc<Self>, state: &mut State, out: &mut Vec<Event>) {
        log::debug!("entra a la sala");
        state.waiting = false;
        out.push(Event::RoomEntered { room_id: state.room.id.clone() });
        let generation = state.generation;
        if !self.anonymous.load(Ordering::Relaxed) && std::env::var_os("LK_LIVE_QUIET").is_none() {
            let core = self.clone();
            lk_net::rt().spawn(async move { core.enter(generation).await });
        }
        state.tasks.push(lk_net::rt().spawn(self.clone().run_ws(generation)));
        if !state.anchor_id.is_empty() {
            self.clone().start_viewers(state);
        }
        self.gift_names(state);
    }

    fn enter_if_waiting(self: Arc<Self>, state: &mut State, out: &mut Vec<Event>) {
        if state.waiting {
            self.enter_now(state, out);
        }
    }

    fn fetch_gift_names(self: Arc<Self>) {
        let core = self.clone();
        self.gift_names(&core.state.lock());
    }

    fn gift_names(self: Arc<Self>, state: &State) {
        let lang = lk_lang::server();
        if !state.room.gifts.lock().start(lang) {
            return;
        }
        let (room_id, gifts) = (state.room.id.clone(), state.room.gifts.clone());
        let file = self.cache.lock().as_ref().map(|dir| dir.join(format!("regalos-{lang}.json")));
        lk_net::rt().spawn(async move {
            let saved = file
                .as_ref()
                .and_then(|f| Some((f.metadata().ok()?.modified().ok()?, serde_json::from_slice(&std::fs::read(f).ok()?).ok()?)));
            let fresh = saved.as_ref().is_some_and(|(at, _)| at.elapsed().is_ok_and(|t| t < GIFTS_FRESH));
            let had = saved.map(|(_, list)| gifts.lock().finish(lang, Some(list))).is_some();
            if fresh {
                return;
            }
            let found = self.gift_list(&room_id).await.inspect_err(|e| log::warn!("live: regalos: {e}")).ok().filter(|l| !l.is_empty());
            if let (Some(f), Some(list)) = (&file, &found) {
                let part = f.with_extension("part");
                let _ = f.parent().map_or(Ok(()), std::fs::create_dir_all);
                let _ = std::fs::write(&part, serde_json::to_vec(list).unwrap_or_default()).and_then(|()| std::fs::rename(&part, f));
            }
            if found.is_some() || !had {
                gifts.lock().finish(lang, found);
            }
        });
    }
}

impl Live {
    pub fn new(account: Arc<dyn Account>, events: crossbeam_channel::Sender<Event>, wake: Arc<dyn Fn() + Send + Sync>) -> Self {
        let core = Core { account, events, wake, anonymous: AtomicBool::new(false), cache: Mutex::default(), state: Mutex::default() };
        Self(Arc::new(Owner(Arc::new(core))))
    }

    fn core(&self) -> Arc<Core> {
        self.0.0.clone()
    }

    pub fn room_id(&self) -> String {
        self.0.0.state.lock().room.id.clone()
    }

    pub fn chat_ready(&self) -> bool {
        self.0.0.state.lock().room.chat_ready
    }

    pub fn viewers(&self) -> i64 {
        self.0.0.state.lock().room.viewers
    }

    pub fn likes(&self) -> i64 {
        self.0.0.state.lock().room.likes
    }

    pub fn set_cache(&self, dir: impl Into<PathBuf>) {
        *self.0.0.cache.lock() = Some(dir.into());
    }

    pub fn set_anonymous(&self, anonymous: bool) {
        self.0.0.anonymous.store(anonymous, Ordering::Relaxed);
    }

    pub fn fetch_feed(&self, key: &str, channel_id: i32, req_from: &str, tag: &str, max_time: &str) {
        let (core, key, req_from, tag, max_time) = (self.core(), key.to_owned(), req_from.to_owned(), tag.to_owned(), max_time.to_owned());
        lk_net::rt().spawn(async move { core.feed(key, channel_id, req_from, tag, max_time).await });
    }

    pub fn fetch_categories(&self, scene: i32) {
        let core = self.core();
        core.state.lock().scenes.insert(scene);
        lk_net::rt().spawn(async move { core.categories(scene).await });
    }

    pub fn language_changed(&self) {
        let (scenes, inside) = {
            let mut s = self.0.0.state.lock();
            if std::mem::replace(&mut s.lang, lk_lang::code()) == lk_lang::code() {
                return;
            }
            (s.scenes.clone(), !s.room.id.is_empty() && !s.waiting)
        };
        scenes.into_iter().for_each(|scene| self.fetch_categories(scene));
        if inside {
            self.core().fetch_gift_names();
        }
    }

    pub fn enter_room(&self, room_id: &str, room: Option<&LiveRoom>, wait: Duration) {
        if room_id.is_empty() {
            return;
        }
        let core = &self.0.0;
        let mut out = Vec::new();
        let mut state = core.state.lock();
        core.leave(&mut state, &mut out);
        state.room.id = room_id.to_owned();
        state.anchor_id = room.map(|r| r.owner.uid.clone()).unwrap_or_default();
        let (viewers, likes) = room.map_or((0, 0), |r| (r.viewers, r.likes));
        state.room.set_stats(viewers, likes, &mut out);
        out.push(Event::RoomChanged);

        if wait.is_zero() {
            self.core().enter_now(&mut state, &mut out);
            return core.finish(state, out);
        }
        state.waiting = true;
        let (generation, me) = (state.generation, self.core());
        state.tasks.push(lk_net::rt().spawn(async move {
            tokio::time::sleep(wait).await;
            let core = me.clone();
            me.with_room(generation, |s, out| core.enter_if_waiting(s, out));
        }));
        core.finish(state, out);
        self.check_alive(room_id);
    }

    fn stop_waiting(&self) {
        let (core, mut out) = (self.core(), Vec::new());
        let mut state = self.0.0.state.lock();
        core.enter_if_waiting(&mut state, &mut out);
        self.0.0.finish(state, out);
    }

    pub fn leave_room(&self) {
        let mut out = Vec::new();
        let mut state = self.0.0.state.lock();
        self.0.0.leave(&mut state, &mut out);
        self.0.0.finish(state, out);
    }

    pub fn fetch_history(&self) {
        let core = self.core();
        let state = core.state.lock();
        if state.room.id.is_empty() || state.room.history_cursor.is_empty() {
            let done = Event::HistoryDone { room_id: state.room.id.clone(), has_more: false };
            return core.finish(state, vec![done]);
        }
        let (generation, core) = (state.generation, self.core());
        lk_net::rt().spawn(async move { core.history(generation).await });
    }

    pub fn fetch_viewers(&self) {
        let core = self.core();
        let generation = core.state.lock().generation;
        lk_net::rt().spawn(async move { core.viewers(generation).await });
    }

    pub fn send_chat(&self, text: &str) {
        let (core, content) = (self.core(), text.trim().to_owned());
        let room_id = self.room_id();
        if room_id.is_empty() || content.is_empty() {
            return;
        }
        if core.anonymous.load(Ordering::Relaxed) {
            core.emit(vec![Event::ChatSent { room_id, result: Err(tr!("Sin cuenta no se puede escribir").into()) }]);
            return;
        }
        self.stop_waiting();
        lk_net::rt().spawn(async move {
            let result = core.chat(&room_id, &content).await.map(Box::new);
            core.emit(vec![Event::ChatSent { room_id, result }]);
        });
    }

    pub fn send_likes(&self, count: i32) {
        let core = self.core();
        let (room_id, anchor_id) = {
            let state = core.state.lock();
            (state.room.id.clone(), state.anchor_id.clone())
        };
        if room_id.is_empty() || anchor_id.is_empty() || count <= 0 || core.anonymous.load(Ordering::Relaxed) {
            return;
        }
        self.stop_waiting();
        lk_net::rt().spawn(async move { core.like(&room_id, &anchor_id, count.min(15)).await });
    }

    pub async fn user_room(&self, username: &str) -> Result<Option<LiveRoom>, String> {
        match self.core().user_room(username).await {
            Ok(room) => Ok(Some(room)),
            Err(e) if e == lk_lang::tr!("No está en vivo") => Ok(None),
            Err(e) => Err(e),
        }
    }

    pub fn fetch_user_room(&self, username: &str) {
        let (core, username) = (self.core(), username.to_owned());
        lk_net::rt().spawn(async move {
            let result = core.user_room(&username).await.map(Box::new);
            core.emit(vec![Event::UserRoomReceived { username, result }]);
        });
    }

    pub fn fetch_user_card(&self, uid: &str) {
        let (core, uid) = (self.core(), uid.to_owned());
        lk_net::rt().spawn(async move {
            let result = core.user_card(&uid).await.map(Box::new);
            core.emit(vec![Event::UserCardReceived { uid, result }]);
        });
    }

    pub fn fetch_guests(&self, room_id: &str, other_room: &str) {
        {
            let s = self.0.0.state.lock();
            if s.waiting && s.room.id == room_id {
                return;
            }
        }
        let (core, room_id, other) = (self.core(), room_id.to_owned(), other_room.to_owned());
        lk_net::rt().spawn(async move {
            let from = if other.is_empty() { &room_id } else { &other };
            if let Ok(people) = core.guests(from).await {
                core.emit(vec![Event::GuestsReceived { room_id, people }]);
            }
        });
    }

    pub fn fetch_cohost(&self, room_id: &str, seat: &str, other_room: &str) {
        let (core, room_id, seat, other) = (self.core(), room_id.to_owned(), seat.to_owned(), other_room.to_owned());
        lk_net::rt().spawn(async move {
            if let Ok(user) = core.room_owner(&other).await
                && !user.uid.is_empty()
            {
                let people = [(seat, Guest { user, coins: 0 })].into();
                core.emit(vec![Event::GuestsReceived { room_id, people }]);
            }
        });
    }

    pub fn check_alive(&self, room_id: &str) {
        let (core, room_id) = (self.core(), room_id.to_owned());
        lk_net::rt().spawn(async move {
            if core.ended(&room_id).await == Ok(true) {
                core.emit(vec![Event::RoomEnded { room_id }]);
            }
        });
    }

    pub fn gift_info(&self, id: &str) -> Option<GiftInfo> {
        self.0.0.state.lock().room.gifts.lock().info(id)
    }

    pub fn fetch_creator(&self, uid: &str, sec_uid: &str) {
        let (core, uid, sec_uid) = (self.core(), uid.to_owned(), sec_uid.to_owned());
        lk_net::rt().spawn(async move {
            if let Ok(subscription) = core.creator(&uid, &sec_uid).await {
                core.emit(vec![Event::CreatorReceived { uid, subscription }]);
            }
        });
    }

    pub fn fetch_subscription(&self, uid: &str, sec_uid: &str) {
        let (core, uid, sec_uid) = (self.core(), uid.to_owned(), sec_uid.to_owned());
        lk_net::rt().spawn(async move {
            let result = core.subscription(&uid, &sec_uid).await;
            core.emit(vec![Event::SubscriptionReceived { uid, result }]);
        });
    }
}

#[cfg(test)]
mod tests;
