mod view;

use crate::app::{AppCtx, Page};
use crate::clients::Event;
use crate::player::{Input, Options, Player};
use crate::shared::{Share, SharePopup};
use egui::{Key, Modifiers, Ui};
use lk_lang::tr;
use lk_model::{Item, User, VideoKind};
use std::collections::{HashMap, HashSet};
use std::time::{Duration, Instant};

const PHOTO: Duration = Duration::from_secs(10);
const PATIENCE: Duration = Duration::from_secs(20);

struct Stories {
    loading: String,
    people: Vec<User>,
    person: usize,
    at: usize,
    items: HashMap<String, Vec<Item>>,
    asked: HashSet<String>,
    paused: bool,
    liked: bool,
    photo: Duration,
    ticked: Option<Instant>,
    player: Option<Player>,
    source: String,
    text: String,
    writing: bool,
    share: SharePopup,
    pending: Option<(String, String, Box<Item>)>,
    sent: HashSet<String>,
    closed: Option<Instant>,
}

pub(crate) fn new(uid: &str, username: &str, from: &[User], cx: &mut AppCtx) -> Box<dyn Page> {
    let mut people = from.to_vec();
    let person = people.iter().position(|p| p.uid == uid).unwrap_or_else(|| {
        people = vec![User { uid: uid.into(), username: username.into(), nickname: username.into(), ..Default::default() }];
        0
    });
    let mut me = Stories {
        loading: uid.into(),
        people,
        person,
        at: 0,
        items: HashMap::new(),
        asked: HashSet::new(),
        paused: false,
        liked: false,
        photo: Duration::ZERO,
        ticked: None,
        player: None,
        source: String::new(),
        text: String::new(),
        writing: false,
        share: SharePopup::default(),
        pending: None,
        sent: HashSet::new(),
        closed: None,
    };
    if uid.is_empty() {
        me.closed = Some(Instant::now());
    } else {
        cx.state.story_loading = uid.into();
        me.ask(uid, cx);
    }
    cx.waiting = true;
    Box::new(me)
}

fn ago(secs: i64) -> String {
    let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_secs() as i64);
    match ((now - secs) / 60).max(0) {
        0 => tr!("Ahora").into(),
        m if m < 60 => tr!("Hace %1 min", m),
        m => tr!("Hace %1 h", m / 60),
    }
}

impl Stories {
    fn who(&self) -> &User {
        &self.people[self.person]
    }

    fn list(&self) -> &[Item] {
        self.items.get(&self.who().uid).map_or(&[], |v| v)
    }

    fn story(&self) -> Option<&Item> {
        self.list().get(self.at)
    }

    fn broken(&self) -> bool {
        let failed = self.player.as_ref().is_some_and(|p| p.error().is_some());
        !self.is_photo() && self.story().is_some_and(|s| failed || s.video.play_url.is_empty())
    }

    fn is_photo(&self) -> bool {
        self.story().is_some_and(|s| s.video.kind == VideoKind::Images)
    }

    fn beside(&self, d: isize) -> Option<&User> {
        self.people.get(self.person.checked_add_signed(d)?)
    }

    fn progress(&self) -> f32 {
        if self.is_photo() {
            return (self.photo.as_secs_f32() / PHOTO.as_secs_f32()).min(1.0);
        }
        self.player.as_ref().filter(|p| p.duration() > 0).map_or(0.0, |p| p.position() as f32 / p.duration() as f32)
    }

    fn ask(&mut self, uid: &str, cx: &AppCtx) {
        if !uid.is_empty() && self.asked.insert(uid.into()) {
            cx.clients.api.fetch_stories(uid);
        }
    }

    fn close(&mut self, cx: &mut AppCtx) {
        cx.state.story_loading.clear();
        cx.waiting = true;
        self.player = None;
        self.closed = Some(Instant::now());
        if self.busy() {
            cx.later(PATIENCE.as_millis() as u64 + 50);
        }
    }

    fn busy(&self) -> bool {
        self.pending.is_some() || !self.sent.is_empty()
    }

    fn start(&mut self, cx: &mut AppCtx) {
        (self.photo, self.ticked, self.paused) = (Duration::ZERO, None, false);
        self.source.clear();
        self.liked = self.story().is_some_and(|s| s.liked);
        if let Some(s) = self.story() {
            cx.state.mark_stories_seen([s.id.clone()]);
        }
        for d in [1, -1, 2, -2] {
            if let Some(uid) = self.beside(d).map(|u| u.uid.clone()) {
                self.ask(&uid, cx);
            }
        }
        cx.ctx.request_repaint();
    }

    fn next(&mut self, cx: &mut AppCtx) {
        if self.at + 1 < self.list().len() {
            self.at += 1;
            self.start(cx);
        } else {
            self.go_person(1, cx);
        }
    }

    fn prev(&mut self, cx: &mut AppCtx) {
        if self.at > 0 {
            self.at -= 1;
            self.start(cx);
        } else if self.person > 0 {
            self.go_person(-1, cx);
        } else {
            self.photo = Duration::ZERO;
            if let Some(p) = &self.player {
                p.seek(0);
            }
        }
    }

    fn go_person(&mut self, d: isize, cx: &mut AppCtx) {
        let mut i = self.person.checked_add_signed(d);
        while i.and_then(|i| self.people.get(i)).is_some_and(|p| self.items.get(&p.uid).is_some_and(|l| l.is_empty())) {
            i = i.and_then(|i| i.checked_add_signed(d.signum()));
        }
        let Some(i) = i.filter(|i| *i < self.people.len()) else {
            if d > 0 {
                self.close(cx);
            }
            return;
        };
        (self.person, self.at) = (i, 0);
        self.source.clear();
        self.player = None;
        let uid = self.who().uid.clone();
        if self.items.contains_key(&uid) {
            self.start(cx);
        } else {
            self.asked.remove(&uid);
            self.ask(&uid, cx);
        }
    }

    fn received(&mut self, uid: &str, found: &[Item], error: &str, cx: &mut AppCtx) {
        if !self.asked.contains(uid) {
            return;
        }
        if error.is_empty() || !found.is_empty() {
            self.items.insert(uid.into(), found.to_vec());
        }
        if error.is_empty() {
            cx.state.stories_known([(uid.into(), found.iter().map(|s| s.id.clone()).collect())]);
        }
        if uid == self.who().uid
            && let Some(a) = found.first().map(|s| &s.author)
        {
            let who = &mut self.people[self.person];
            for (new, old) in [(&a.nickname, &mut who.nickname), (&a.username, &mut who.username), (&a.avatar, &mut who.avatar)] {
                if !new.is_empty() {
                    old.clone_from(new);
                }
            }
        }
        if uid == self.loading {
            self.loading.clear();
            cx.state.story_loading.clear();
            if found.is_empty() {
                let text = if error.is_empty() {
                    tr!("La historia ya no está disponible").into()
                } else {
                    tr!("No se pudo abrir la historia: %1", error)
                };
                cx.toast(text, "alert");
                return self.close(cx);
            }
            self.at = found.iter().position(|s| !cx.state.story_seen(&s.id)).unwrap_or(0);
            cx.waiting = false;
            self.start(cx);
        } else if self.closed.is_none() && self.loading.is_empty() && uid == self.who().uid {
            if found.is_empty() { self.go_person(1, cx) } else { self.start(cx) }
        }
    }

    fn reply(&mut self, text: &str, cx: &AppCtx) {
        let text = text.trim();
        let Some(story) = self.story().filter(|_| !text.is_empty() && self.pending.is_none()) else { return };
        let uid = self.who().uid.clone();
        self.pending = Some((uid.clone(), text.into(), Box::new(story.clone())));
        self.text.clear();
        cx.clients.dm.open_chat_with(&uid);
    }

    fn dm(&mut self, e: &lk_dm::Event, cx: &mut AppCtx) {
        match e {
            lk_dm::Event::ChatReady { conv_id, .. } => {
                if let Some((_, text, story)) = self.pending.take_if(|r| conv_id.split(':').any(|p| p == r.0)) {
                    cx.clients.dm.share_video(conv_id, &story);
                    self.sent.insert(cx.clients.dm.send_text(conv_id, &text, None, &Default::default()));
                }
            }
            lk_dm::Event::ChatFailed { error } if self.pending.take().is_some() => cx.toast(tr!("No se pudo enviar: %1", error), "alert"),
            lk_dm::Event::SendResult { client_id, ok, error, .. } if self.sent.remove(client_id) => {
                if *ok {
                    cx.toast(tr!("Mensaje enviado"), "check")
                } else {
                    cx.toast(tr!("No se pudo enviar: %1", error), "alert")
                }
            }
            _ => {}
        }
    }

    fn play(&mut self, cx: &mut AppCtx) {
        let running =
            self.closed.is_none() && self.loading.is_empty() && !self.paused && !self.writing && cx.shown && !self.share.is_open();
        let photo = self.is_photo();
        let url = self.story().filter(|s| !s.video.play_url.is_empty()).map(|s| {
            let q = cx.media.pick_variant(&s.video.qualities, cx.settings.playback.quality, None);
            q.map_or(&s.video.play_url, |q| &q.url).clone()
        });
        if self.source.is_empty() {
            self.player = None;
            if let Some(url) = url {
                let options = Options { loops: photo, volume: cx.state.output_volume(), play: running, ..Default::default() };
                self.player = Some(cx.media.player(Input::Url(url.clone()), options));
                self.source = url;
            }
        }
        let mut over = false;
        if let Some(p) = &self.player {
            p.set_volume(cx.state.output_volume());
            over = !photo && p.ended();
            if !over && p.error().is_none() && p.playing() != running {
                if running { p.play() } else { p.pause() }
            }
        }
        if running && photo {
            let now = Instant::now();
            let last = self.ticked.replace(now).unwrap_or(now);
            self.photo += (now - last).min(Duration::from_millis(200));
            over = self.photo >= PHOTO;
            cx.ctx.request_repaint_after(Duration::from_millis(50));
        } else {
            self.ticked = None;
        }
        if over {
            self.next(cx);
        }
    }

    fn toggle_like(&mut self, cx: &AppCtx) {
        self.liked = !self.liked;
        let (uid, at, on) = (self.who().uid.clone(), self.at, self.liked);
        if let Some(s) = self.items.get_mut(&uid).and_then(|l| l.get_mut(at)) {
            s.liked = on;
            cx.clients.api.set_like(&s.id, on);
        }
    }

    fn open_share(&mut self, cx: &AppCtx) {
        let Some(s) = self.story().cloned() else { return };
        let link = format!("https://www.tiktok.com/@{}/{}/{}", self.who().username, if self.is_photo() { "photo" } else { "video" }, s.id);
        self.share.open(tr!("Compartir historia"), &link, Share::Video(Box::new(s)), cx);
    }

    fn keys(&mut self, ui: &Ui, cx: &mut AppCtx) {
        if self.share.is_open() || self.writing {
            return;
        }
        let hit = |k| ui.input_mut(|i| i.consume_key(Modifiers::NONE, k));
        if hit(Key::Escape) {
            self.close(cx);
        } else if hit(Key::ArrowRight) {
            self.next(cx);
        } else if hit(Key::ArrowLeft) {
            self.prev(cx);
        } else if hit(Key::Space) {
            self.paused = !self.paused;
        } else if hit(Key::M) {
            cx.state.toggle_mute();
        }
    }
}

impl Page for Stories {
    fn active(&mut self, on: bool, cx: &mut AppCtx) {
        if !on {
            cx.replies.extend(self.pending.take());
        }
    }

    fn event(&mut self, e: &Event, cx: &mut AppCtx) {
        match e {
            Event::Api(lk_api::Event::StoriesReceived { user_id, items, error }) => self.received(user_id, items, error, cx),
            Event::Api(lk_api::Event::LikeResult { item_id, liked, ok: false }) => {
                for s in self.items.values_mut().flatten().filter(|s| s.id == *item_id) {
                    s.liked = !liked;
                }
                self.liked = self.story().is_some_and(|s| s.liked);
            }
            Event::Recovered if self.broken() => self.source.clear(),
            Event::Dm(e) => self.dm(e, cx),
            Event::Shown(_) => self.play(cx),
            _ => {}
        }
        self.share.event(e, cx);
    }

    fn ui(&mut self, ui: &mut Ui, cx: &mut AppCtx) {
        self.keys(ui, cx);
        if self.closed.is_some() {
            return;
        }
        self.play(cx);
        if self.closed.is_none() {
            self.draw(ui, cx);
        }
        self.share.show(ui.ctx(), cx);
    }

    fn done(&self) -> bool {
        self.closed.is_some_and(|t| !self.busy() || t.elapsed() > PATIENCE)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn user(uid: &str) -> User {
        User { uid: uid.into(), username: uid.into(), ..Default::default() }
    }

    fn story(id: &str) -> Item {
        let video = lk_model::Video { kind: VideoKind::Images, images: vec!["x".into()], ..Default::default() };
        Item { id: id.into(), video, ..Default::default() }
    }

    #[test]
    fn de_una_persona_a_otra() {
        let ctx = egui::Context::default();
        let mut cx = AppCtx::offline(&ctx);
        let people = ["a", "b", "c"].map(user);
        let mut s = Stories {
            loading: "a".into(),
            people: people.to_vec(),
            person: 0,
            at: 0,
            items: HashMap::new(),
            asked: ["a", "b", "c"].map(String::from).into(),
            paused: false,
            liked: false,
            photo: Duration::ZERO,
            ticked: None,
            player: None,
            source: String::new(),
            text: String::new(),
            writing: false,
            share: SharePopup::default(),
            pending: None,
            sent: HashSet::new(),
            closed: None,
        };
        cx.waiting = true;
        cx.state.mark_stories_seen(["a1".to_owned()]);
        s.received("b", &[], "", &mut cx);
        s.received("c", &[story("c1")], "", &mut cx);
        assert!(cx.waiting);
        s.received("a", &[story("a1"), story("a2")], "", &mut cx);
        assert!(!cx.waiting);
        assert_eq!(s.at, 1);
        s.next(&mut cx);
        assert_eq!((s.person, s.at), (2, 0));
        s.prev(&mut cx);
        assert_eq!((s.person, s.at), (0, 0));
        s.toggle_like(&cx);
        assert!(s.liked);
        s.event(&Event::Api(lk_api::Event::LikeResult { item_id: "a1".into(), liked: true, ok: false }), &mut cx);
        assert!(!s.liked && !s.story().unwrap().liked);
        s.items.remove("b");
        s.received("b", &[], "sin red", &mut cx);
        s.next(&mut cx);
        s.next(&mut cx);
        assert_eq!((s.person, s.asked.contains("b")), (1, true));
        s.go_person(-1, &mut cx);
        s.go_person(2, &mut cx);
        s.next(&mut cx);
        assert!(s.done() && cx.waiting);
    }
}
