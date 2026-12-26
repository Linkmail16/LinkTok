mod stories_row;

use super::feed::{notice, reload_button};
use crate::app::{AppCtx, Page};
use crate::clients::Event;
use crate::components::{Spinner, at};
use crate::icons::Icon;
use crate::shared::{FeedAction, VideoFeed};
use crate::theme::theme;
use egui::{Key, Rect, Ui, pos2};
use lk_api::Event as Api;
use lk_lang::tr;
use lk_model::Item;
use std::collections::HashSet;
use std::time::{Duration, Instant};
use stories_row::StoriesRow;

struct ListFeed {
    kind: String,
    view: VideoFeed,
    stories: StoriesRow,
    started: bool,
    shown: bool,
    error: String,
    has_more: bool,
    misses: u32,
    seen: HashSet<String>,
    more_at: Option<Instant>,
}

pub(crate) fn new(kind: &str, cx: &mut AppCtx) -> Box<dyn Page> {
    let mut me = ListFeed {
        kind: kind.into(),
        view: VideoFeed::feed(),
        stories: StoriesRow::default(),
        started: false,
        shown: false,
        error: String::new(),
        has_more: true,
        misses: 0,
        seen: HashSet::new(),
        more_at: None,
    };
    me.reload(cx);
    Box::new(me)
}

impl ListFeed {
    fn reload(&mut self, cx: &AppCtx) {
        self.started = true;
        self.error.clear();
        (self.misses, self.has_more, self.more_at) = (0, true, None);
        self.seen.clear();
        self.view.clear(cx);
        self.view.model.loading = true;
        cx.clients.api.fetch_list_feed(&self.kind, true);
    }

    fn more(&mut self, cx: &AppCtx) {
        if self.view.model.loading || !self.has_more || !self.started {
            return;
        }
        self.view.model.loading = true;
        cx.clients.api.fetch_list_feed(&self.kind, false);
    }

    fn check(&mut self, cx: &AppCtx) {
        if self.more_at.is_none_or(|t| Instant::now() < t) {
            return;
        }
        self.more_at = None;
        if self.view.model.videos.len() <= self.view.index() + 3 {
            self.more(cx);
        }
    }

    fn received(&mut self, items: &[Item], more: bool, cx: &AppCtx) {
        let fresh: Vec<Item> = items.iter().filter(|i| self.seen.insert(i.id.clone())).cloned().collect();
        for i in fresh.iter().filter(|i| !i.author.uid.is_empty()) {
            cx.clients.api.ask_stories(&i.author.uid);
        }
        self.misses = if fresh.is_empty() { self.misses + 1 } else { 0 };
        self.has_more = more && self.misses < 3;
        let first = self.view.model.videos.is_empty() && !fresh.is_empty();
        self.view.model.append_videos(fresh, "0", self.has_more);
        if first {
            self.view.jump_to(0);
        }
        if self.has_more {
            let ms = 100 + 1500 * u64::from(self.misses);
            self.more_at = Some(Instant::now() + Duration::from_millis(ms));
            cx.later(ms + 5);
        }
    }

    fn nothing(&self, ui: &mut Ui) -> bool {
        let failed = !self.error.is_empty();
        let title = match (failed, self.kind.as_str()) {
            (true, _) => tr!("No se pudieron cargar los videos"),
            (_, "friends") => tr!("Tus amigos no han subido videos"),
            _ => tr!("Las cuentas que sigues no han subido videos"),
        };
        let t = theme();
        let (icon, color) = if failed { ("alert", t.accent) } else { ("users", t.text_mute) };
        notice(ui, Icon::new(icon).size(36.0).color(color), 36.0, title, 16.0, &self.error)
    }
}

impl Page for ListFeed {
    fn event(&mut self, e: &Event, cx: &mut AppCtx) {
        match e {
            Event::Api(Api::ListFeedReceived { kind, items, has_more }) if *kind == self.kind => self.received(items, *has_more, cx),
            Event::Api(Api::ListFeedError { kind, message }) if *kind == self.kind => {
                self.view.model.loading = false;
                self.error.clone_from(message);
            }
            Event::Api(Api::LoggedOut) => {
                self.view.clear(cx);
                self.view.model.loading = false;
                self.started = false;
            }
            Event::Api(Api::LoginSuccess { .. }) => {
                self.started = false;
                if self.shown {
                    self.reload(cx);
                }
            }
            Event::Tick => self.check(cx),
            Event::Recovered if !self.error.is_empty() => {
                self.error.clear();
                if self.view.model.videos.is_empty() { self.reload(cx) } else { self.more(cx) }
            }
            _ => {}
        }
        self.view.event(e, cx);
    }

    fn active(&mut self, on: bool, cx: &mut AppCtx) {
        self.shown = on;
        if on && !self.started {
            self.reload(cx);
        }
        self.view.active(on, cx);
    }

    fn ui(&mut self, ui: &mut Ui, cx: &mut AppCtx) {
        self.check(cx);
        let full = ui.max_rect();
        let top = if self.kind == "following" { self.stories.show(ui, cx) } else { 0.0 };
        let area = Rect::from_min_max(pos2(full.left(), full.top() + top), full.max);
        for a in at(ui, area, |ui| self.view.show(ui, cx)) {
            if a == FeedAction::NearEnd {
                self.misses = 0;
                self.more(cx);
            }
        }
        let (empty, loading) = (self.view.model.videos.is_empty(), self.view.model.loading);
        let mut reload = false;
        if empty && (loading || self.more_at.is_some()) {
            Spinner::new().size(40.0).paint(ui.painter(), full.center());
        } else if empty && self.started {
            reload = self.nothing(ui);
        }
        if !self.view.comments_open() {
            reload |= reload_button(ui, loading, empty);
        }
        if reload || self.shown && cx.key(Key::F5) {
            self.reload(cx);
        }
    }

    fn dev(&mut self, act: &str, cx: &mut AppCtx) -> Option<u32> {
        match act {
            "reload" => self.reload(cx),
            "story" => StoriesRow::open_first(cx)?,
            _ => return self.view.dev(act, cx),
        }
        Some(5000)
    }
}
