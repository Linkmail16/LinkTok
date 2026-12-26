use crate::app::{AppCtx, Go, Page};
use crate::clients::Event;
use crate::components::{IconButton, LkButton, Spinner, at};
use crate::icons::Icon;
use crate::shared::{FeedAction, VideoFeed};
use crate::text::{self, Bold, SemiBold, Text};
use crate::theme::theme;
use egui::{Align, Align2, Color32, Key, Rect, Ui, pos2, vec2};
use lk_api::Event as Api;
use lk_lang::tr;
use lk_model::Item;
use std::collections::HashSet;
use std::time::{Duration, Instant};

struct Feed {
    view: VideoFeed,
    error: String,
    seen: HashSet<String>,
    misses: u32,
    more_at: Option<Instant>,
    shown: bool,
    wanted: String,
}

pub(crate) fn new(cx: &mut AppCtx) -> Box<dyn Page> {
    let mut f = Feed {
        view: VideoFeed::feed(),
        error: String::new(),
        seen: HashSet::new(),
        misses: 0,
        more_at: None,
        shown: false,
        wanted: String::new(),
    };
    if cx.clients.api.has_session() {
        f.reload(cx);
    }
    Box::new(f)
}

pub(super) fn reload_button(ui: &mut Ui, loading: bool, empty: bool) -> bool {
    let (t, full) = (theme(), ui.max_rect());
    let b = IconButton::new("refresh").size(42.0).icon_size(19.0).color(Color32::WHITE).fill(t.glass_dark, t.glass_hover);
    let r = Rect::from_min_size(pos2(full.right() - 64.0, full.top() + 18.0), vec2(42.0, 42.0));
    at(ui, r, |ui| ui.add(b.enabled(!loading).spin(loading && empty))).clicked()
}

fn dim() -> Color32 {
    let t = theme();
    if t.light { t.on_media_dim } else { t.text_dim }
}

fn retry_width(p: &egui::Painter, label: &str) -> f32 {
    (text::width(p, label, text::font(14.0, SemiBold)) + 65.0).max(140.0)
}

pub(super) fn notice(ui: &mut Ui, icon: Icon<'_>, icon_h: f32, title: &str, size: f32, why: &str) -> bool {
    let (c, p) = (ui.max_rect().center(), ui.painter().clone());
    let t = theme();
    let w = (ui.max_rect().width() - 48.0).min(360.0);
    let title =
        Text::new(title).size(size).weight(Bold).color(if t.light { t.on_media } else { t.text }).align(Align::Center).layout(&p, w);
    let sub =
        Text::new(why).size(12.0).color(if t.light { t.on_media_dim } else { t.text_mute }).lines(3).align(Align::Center).layout(&p, w);
    let sub_h = if why.is_empty() { 0.0 } else { sub.size().y + 14.0 };
    let mut y = c.y - (icon_h + 14.0 + title.size().y + 14.0 + sub_h + 44.0) / 2.0;
    if icon_h > 60.0 {
        p.circle_filled(pos2(c.x, y + icon_h / 2.0), icon_h / 2.0, if t.light { t.glass } else { t.surface_hi });
    }
    icon.paint(&p, pos2(c.x, y + icon_h / 2.0));
    y += icon_h + 14.0;
    let h = title.size().y;
    p.galley(pos2(c.x, y), title, t.text);
    y += h + 14.0;
    if sub_h > 0.0 {
        p.galley(pos2(c.x, y), sub, t.text);
    }
    let label = tr!("Reintentar");
    let w = retry_width(&p, label);
    let r = Rect::from_center_size(pos2(c.x, y + sub_h + 22.0), vec2(w, 44.0));
    at(ui, r, |ui| ui.add(LkButton::new(label).icon("refresh").width(w))).clicked()
}

impl Feed {
    fn reload(&mut self, cx: &AppCtx) {
        self.error.clear();
        (self.misses, self.more_at) = (0, None);
        self.seen.clear();
        self.view.clear(cx);
        self.view.model.loading = true;
        cx.clients.api.fetch_feed(0);
    }

    fn more(&mut self, cx: &AppCtx) {
        if self.view.model.loading || !cx.clients.api.has_session() {
            return;
        }
        self.more_at = None;
        self.view.model.loading = true;
        cx.clients.api.fetch_feed(self.view.model.videos.len() as i32);
    }

    fn check_later(&mut self, cx: &AppCtx) {
        let ms = if self.misses == 0 { 50 } else { 1500 * u64::from(self.misses) };
        self.more_at = Some(Instant::now() + Duration::from_millis(ms));
        cx.later(ms + 5);
    }

    fn check(&mut self, cx: &AppCtx) {
        if self.more_at.is_none_or(|t| Instant::now() < t) {
            return;
        }
        self.more_at = None;
        if self.misses <= 3 && self.view.model.videos.len() <= self.view.index() + 3 {
            self.more(cx);
        }
    }

    fn received(&mut self, items: &[Item], cursor: &str, cx: &AppCtx) {
        self.error.clear();
        let fresh: Vec<Item> = items.iter().filter(|i| self.seen.insert(i.id.clone())).cloned().collect();
        for i in fresh.iter().filter(|i| !i.author.uid.is_empty()) {
            cx.clients.api.ask_stories(&i.author.uid);
        }
        let first = self.view.model.videos.is_empty() && !fresh.is_empty();
        self.misses = if fresh.is_empty() { self.misses + 1 } else { 0 };
        self.view.model.append_videos(fresh, cursor, true);
        if first {
            self.view.jump_to(0);
        }
        self.check_later(cx);
    }
}

impl Page for Feed {
    fn event(&mut self, e: &Event, cx: &mut AppCtx) {
        match e {
            Event::Api(Api::FeedReceived { items, next_cursor, .. }) => self.received(items, next_cursor, cx),
            Event::Api(Api::FeedError(message)) => {
                self.view.model.loading = false;
                self.misses += 1;
                if self.misses > 3 {
                    self.error.clone_from(message);
                }
                self.check_later(cx);
            }
            Event::Api(Api::SaveResult { saved, ok: false, .. }) => {
                cx.toast(
                    if *saved { tr!("TikTok no pudo guardar el video") } else { tr!("TikTok no pudo quitarlo de guardados") },
                    "alert",
                );
            }
            Event::Api(Api::DislikeResult { item_id, ok: true }) => self.view.model.remove_video(item_id),
            Event::Api(Api::LoggedOut) => self.view.clear(cx),
            Event::Api(Api::LoginSuccess { .. }) => self.reload(cx),
            Event::Api(Api::ItemDetailReceived { item_id, item }) if *item_id == self.wanted => {
                self.wanted.clear();
                self.view.clear(cx);
                self.view.model.append_videos(vec![(**item).clone()], "0", true);
                self.view.jump_to(0);
            }
            Event::Tick => self.check(cx),
            Event::Recovered if self.misses > 0 => {
                self.misses = 0;
                self.error.clear();
                self.more(cx);
            }
            _ => {}
        }
        self.view.event(e, cx);
    }

    fn active(&mut self, on: bool, cx: &mut AppCtx) {
        self.shown = on;
        self.view.active(on, cx);
    }

    fn keep(&self) -> bool {
        true
    }

    fn ui(&mut self, ui: &mut Ui, cx: &mut AppCtx) {
        self.check(cx);
        for a in self.view.show(ui, cx) {
            match a {
                FeedAction::NearEnd => {
                    self.misses = 0;
                    self.more(cx);
                }
                FeedAction::LiveGone(_) => cx.toast(tr!("Ese LIVE ya terminó"), "tv"),
                _ => {}
            }
        }
        let empty = self.view.model.videos.is_empty();
        if empty && self.error.is_empty() {
            let c = ui.max_rect().center();
            Spinner::new().size(40.0).paint(ui.painter(), c - vec2(0.0, 16.0));
            text::draw(
                ui.painter(),
                c + vec2(0.0, 28.0),
                Align2::CENTER_CENTER,
                tr!("Cargando tu feed"),
                text::font(13.0, SemiBold),
                dim(),
            );
        }
        let icon = Icon::new("alert").size(30.0).color(theme().accent);
        let mut reload = empty && !self.error.is_empty() && notice(ui, icon, 64.0, tr!("No se pudo cargar el feed"), 17.0, &self.error);
        if !self.view.comments_open() {
            reload |= reload_button(ui, self.view.model.loading, empty);
        }
        if reload || self.shown && cx.key(Key::F5) {
            self.reload(cx);
        }
    }

    fn dev(&mut self, act: &str, cx: &mut AppCtx) -> Option<u32> {
        match act.split_once(':').unwrap_or((act, "")) {
            ("reload", _) => self.reload(cx),
            ("id", id) => {
                self.wanted = id.into();
                cx.clients.api.fetch_item_detail(id);
            }
            ("story", _) => {
                let a = &self.view.item()?.author;
                cx.go(Go::Stories { uid: a.uid.clone(), username: a.username.clone(), from: Vec::new() });
            }
            _ => return self.view.dev(act, cx),
        }
        Some(5000)
    }
}
