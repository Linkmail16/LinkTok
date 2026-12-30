mod backdrop;
mod extras;
mod info;
mod photos;
mod seeker;
mod stage;
pub(crate) mod translate;
mod view;

pub(super) use extras::search_hint;
pub(crate) use stage::{fade, keep};

use crate::app::{AppCtx, Go};
use crate::clients::Event;
use crate::player::{ErrorKind, Input, MediaEvent, Options, Player};
use backdrop::Backdrop;
use egui::Pos2;
use lk_api::Api;
use lk_lang::tr;
use lk_model::{Caption, Cue, Item, Quality, Video, VideoKind};
use photos::Dots;
use std::time::{Duration, Instant};
use translate::Translation;

#[derive(Clone, Debug, PartialEq)]
pub enum CardAction {
    Comments,
    Like(bool),
    Save(bool),
    Share,
    Menu(Pos2),
    Dislike,
    LiveGone,
    Finished,
    Skipped,
}

const RELEASE: Duration = Duration::from_secs(5);
const PHOTO: Duration = Duration::from_secs(3);
const ONE_PHOTO: Duration = Duration::from_secs(6);
const LIVE_LIMIT: Duration = Duration::from_secs(15);
const SEARCH_NOW: Duration = Duration::from_millis(250);
const SEARCH_NEXT: Duration = Duration::from_millis(600);
const AWAY_CHECK: Duration = Duration::from_secs(15);

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
enum Suspended {
    #[default]
    No,
    Tab,
    Hidden,
}

#[derive(Default)]
struct Report {
    api: Option<Api>,
    suspended: Suspended,
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(super) struct Role {
    pub page: bool,
    pub current: bool,
    pub next: bool,
    pub index: i32,
    pub track: bool,
    pub busy: bool,
    pub comments: bool,
    pub sharing: bool,
    pub dislike: bool,
}

pub struct VideoCard {
    id: String,
    role: Role,
    player: Option<Player>,
    source: Option<Input>,
    seen: bool,
    held: bool,
    release: Option<Instant>,
    paused: bool,
    afk: bool,
    away_at: Option<Instant>,
    framed: bool,

    fresh: Option<Video>,
    chosen: Option<Quality>,
    quality: i32,
    failed: bool,
    error_seen: bool,
    needs_renew: bool,
    renewing: bool,
    tries: u32,
    renewed: Option<Instant>,
    resume_at: i64,
    last_pos: i64,
    slow_at: Option<Instant>,

    laps: u32,
    loops: u32,
    report: Report,

    photo: usize,
    by_hand: bool,
    photo_at: Option<Instant>,
    dots: Dots,

    cues: Vec<Cue>,
    cues_url: String,

    translation: Translation,

    asked_word: String,
    search_at: Option<Instant>,
    searched: bool,

    live_url: String,
    live_error: String,
    live_asked: bool,
    live_since: Option<Instant>,
    live_gone: bool,

    downloading: Option<f64>,
    relinking: bool,

    pending: Option<CardAction>,

    toggle: bool,
    flash: Option<f64>,
    followed: Option<Instant>,
    floating: bool,
    drag: Option<f32>,
    jumped: Option<Instant>,
    hold: Option<f64>,
    fast: bool,
    like_id: Option<egui::Id>,
    backdrop: Backdrop,
}

fn is_live(i: &Item) -> bool {
    i.video.kind == VideoKind::Live
}

fn is_images(i: &Item) -> bool {
    i.video.kind == VideoKind::Images
}

fn h264_in_feed(i: &Item) -> bool {
    let stream = i.video.room.as_ref().and_then(|r| r.streams.get(r.preview_stream));
    stream.is_some_and(|s| s.codec.eq_ignore_ascii_case("h264"))
}

fn caption(i: &Item) -> Option<&Caption> {
    let c = &i.video.captions;
    let of = |code: &str| c.iter().find(|c| c.code == code);
    let code = lk_lang::code();
    of(code).or_else(|| of(code.split('-').next().unwrap_or(code))).or_else(|| c.iter().find(|c| c.original)).or(c.first())
}

pub(super) fn share_link(i: &Item) -> String {
    let who = if i.author.username.is_empty() { "_" } else { &i.author.username };
    format!("https://www.tiktok.com/@{who}/{}/{}", if is_images(i) { "photo" } else { "video" }, i.id)
}

fn expired(url: &str) -> bool {
    let after = |key: &str| url.split(['?', '&']).find_map(|p| p.strip_prefix(key))?.parse::<u64>().ok();
    let path = || url.split('/').nth(4).filter(|p| p.len() == 8).and_then(|p| u64::from_str_radix(p, 16).ok());
    let at = after("expire=").or_else(|| after("x-expires=")).or_else(path);
    let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_secs());
    at.is_some_and(|at| at > 1_500_000_000 && at < now + 60)
}

const JUMP: i64 = 5000;
const FAST: f32 = 2.0;
const HOLD: f64 = 0.35;

impl VideoCard {
    pub fn new(item: &Item) -> Self {
        Self {
            id: item.id.clone(),
            role: Role::default(),
            player: None,
            source: None,
            seen: false,
            held: false,
            release: None,
            paused: false,
            afk: false,
            away_at: None,
            framed: false,
            fresh: None,
            chosen: None,
            quality: 0,
            failed: false,
            error_seen: false,
            needs_renew: false,
            renewing: false,
            tries: 0,
            renewed: None,
            resume_at: 0,
            last_pos: 0,
            slow_at: None,
            laps: 0,
            loops: 0,
            report: Report::default(),
            photo: 0,
            by_hand: false,
            photo_at: None,
            dots: Dots::default(),
            cues: Vec::new(),
            cues_url: String::new(),
            translation: Translation::default(),
            asked_word: String::new(),
            search_at: None,
            searched: false,
            live_url: String::new(),
            live_error: String::new(),
            live_asked: false,
            live_since: None,
            live_gone: false,
            downloading: None,
            relinking: false,
            pending: None,
            toggle: false,
            flash: None,
            followed: None,
            floating: false,
            drag: None,
            jumped: None,
            hold: None,
            fast: false,
            like_id: None,
            backdrop: Backdrop::default(),
        }
    }

    pub fn id(&self) -> &str {
        &self.id
    }

    pub fn active(&mut self, on: bool, item: &Item, cx: &mut AppCtx) {
        self.role.page = on;
        self.role.current = true;
        self.sync(item, cx);
    }

    pub(super) fn place(&mut self, role: Role, item: &Item, cx: &mut AppCtx) {
        self.role = role;
        self.sync(item, cx);
    }

    pub fn toggle_pause(&mut self) {
        self.toggle = true;
    }

    pub(super) fn jump(&mut self, forward: bool, item: &Item) {
        if !self.seen || is_live(item) {
            return;
        }
        if is_images(item) {
            let n = item.video.images.len();
            if n > 1 {
                (self.photo, self.by_hand) = (if forward { (self.photo + 1) % n } else { (self.photo + n - 1) % n }, true);
            }
        } else if let Some(p) = self.player.as_ref().filter(|p| p.seekable() && p.duration() > 0) {
            p.seek((p.position() + if forward { JUMP } else { -JUMP }).clamp(0, p.duration()));
            self.jumped = Some(Instant::now());
        }
    }

    fn speed(&self, item: &Item, cx: &AppCtx) -> f32 {
        match () {
            _ if is_live(item) || is_images(item) => 1.0,
            _ if self.fast => cx.state.speed.max(FAST),
            _ => cx.state.speed,
        }
    }

    pub(super) fn qualities(&self, item: &Item) -> (Vec<Quality>, Option<Quality>) {
        (self.variants(item).to_vec(), self.chosen.clone())
    }

    pub(super) fn floating(&self, item: &Item) -> crate::app::Floating {
        crate::app::Floating {
            url: self.play_url(item).to_owned(),
            name: format!("@{}", item.author.username),
            aspect: aspect(item),
            position: self.position(),
            ..Default::default()
        }
    }

    fn position(&self) -> i64 {
        self.player.as_ref().map_or(0, |p| p.position())
    }

    fn playing(&self) -> bool {
        self.player.as_ref().is_some_and(|p| p.playing())
    }

    fn is_failed(&self, item: &Item) -> bool {
        !is_images(item) && (self.failed || !self.live_error.is_empty())
    }

    fn sound_only(&self, item: &Item) -> bool {
        let hevc = self.chosen.as_ref().is_some_and(|q| q.hevc);
        hevc && !is_images(item) && !is_live(item) && self.player.as_ref().is_some_and(|p| p.position() > 1500 && p.size() == (0, 0))
    }

    fn buffering(&self, item: &Item) -> bool {
        if is_images(item) || !self.seen {
            return false;
        }
        if self.renewing {
            return true;
        }
        if is_live(item) {
            return !self.framed;
        }
        self.player.as_ref().is_some_and(|p| !self.failed && (p.buffering() || !self.framed))
    }

    fn video<'a>(&'a self, item: &'a Item) -> &'a Video {
        self.fresh.as_ref().unwrap_or(&item.video)
    }

    fn variants<'a>(&'a self, item: &'a Item) -> &'a [Quality] {
        if item.video.kind == VideoKind::Video { &self.video(item).qualities } else { &[] }
    }

    fn play_url<'a>(&'a self, item: &'a Item) -> &'a str {
        match &self.chosen {
            Some(q) => &q.url,
            None if item.video.qualities.is_empty() => &item.video.play_url,
            None => "",
        }
    }

    fn choose(&mut self, again: bool, item: &Item, cx: &AppCtx) {
        self.quality = cx.settings.playback.quality;
        let list = self.variants(item);
        if !again && self.chosen.as_ref().is_some_and(|c| list.iter().any(|q| q.url == c.url)) {
            return;
        }
        self.chosen = cx.media.pick_variant(list, self.quality, None).cloned();
    }

    fn switch_to(&mut self, q: Option<Quality>) {
        let Some(q) = q.filter(|q| self.chosen.as_ref().is_none_or(|c| c.url != q.url)) else { return };
        if self.position() > 0 {
            (self.resume_at, self.last_pos) = (self.position(), 0);
        }
        self.chosen = Some(q);
    }

    fn renew(&mut self, item: &Item, cx: &AppCtx) {
        if self.renewed.is_some_and(|t| t.elapsed() > Duration::from_secs(60)) {
            self.tries = 0;
        }
        if is_live(item) || self.id.is_empty() || self.tries >= 3 {
            self.failed = true;
            return;
        }
        self.tries += 1;
        self.renewed = Some(Instant::now());
        (self.needs_renew, self.failed) = (false, false);
        (self.resume_at, self.last_pos) = (self.last_pos, 0);
        if self.tries == 1 && cx.media.is_cached(self.play_url(item)) {
            self.source = None;
            return;
        }
        self.renewing = true;
        cx.clients.api.fetch_item_detail(&self.id);
    }

    fn renewed(&mut self, video: &Video, item: &Item, cx: &AppCtx) {
        self.renewing = false;
        if video.play_url.is_empty() {
            self.failed = true;
            return;
        }
        let was = self.chosen.take();
        let mut video = video.clone();
        if self.tries > 1 && video.qualities.iter().any(|q| !q.hevc) {
            video.qualities.retain(|q| !q.hevc);
        }
        let same = video.qualities.iter().find(|q| was.as_ref().is_some_and(|w| w.p == q.p && w.hevc == q.hevc));
        self.chosen = same.or_else(|| cx.media.pick_variant(&video.qualities, cx.settings.playback.quality, None)).cloned();
        if item.video.kind == VideoKind::Video || self.chosen.is_some() {
            self.source = None;
        }
        self.fresh = Some(video);
    }

    fn report_start(&mut self, item: &Item, cx: &AppCtx) {
        if self.report.api.is_some() || !self.seen || is_live(item) || self.id.is_empty() {
            return;
        }
        (self.loops, self.last_pos) = (0, 0);
        self.report.api = Some(cx.clients.api.clone());
        if self.role.track {
            cx.clients.api.video_started(item, self.role.index);
        }
    }

    fn report_end(&mut self) {
        self.report.suspended = Suspended::No;
        let at = if self.position() > 0 { self.position() } else { self.resume_at };
        if let Some(api) = self.report.api.take().filter(|_| self.role.track) {
            api.video_left(&self.id, at as i32);
        }
    }

    fn tell(&self, f: impl FnOnce(&Api, &str)) {
        if let Some(api) = self.report.api.as_ref().filter(|_| self.role.track) {
            f(api, &self.id);
        }
    }

    fn sync_report(&mut self, cx: &AppCtx) {
        if self.report.api.is_none() {
            return;
        }
        if !self.role.current || !self.role.track && !self.seen {
            return self.report_end();
        }
        if !self.role.track {
            return;
        }
        let was = self.report.suspended;
        if !self.seen {
            if was == Suspended::No {
                self.report.suspended = if cx.shown { Suspended::Tab } else { Suspended::Hidden };
                self.tell(|api, id| if cx.shown { api.video_paused(id, "switch_tab") } else { api.video_hidden(id) });
            }
            return;
        }
        match was {
            Suspended::Hidden => self.tell(|api, id| api.video_shown(id)),
            Suspended::Tab => self.tell(|api, id| api.video_resumed(id)),
            Suspended::No => {}
        }
        self.report.suspended = Suspended::No;
    }

    fn play(&mut self, item: &Item, cx: &mut AppCtx) {
        let Some(p) = &self.player else { return };
        p.play();
        if !is_images(item) {
            cx.state.floating = false;
            self.floating = false;
        }
    }

    fn pause_by_hand(&mut self) {
        if let Some(p) = &self.player {
            p.pause();
        }
        self.paused = true;
        self.tell(|api, id| api.video_paused(id, "click_pause"));
    }

    fn do_toggle(&mut self, item: &Item, cx: &mut AppCtx) {
        if self.covered(item, cx) {
            return;
        }
        if self.failed && !is_live(item) {
            (self.tries, self.paused, self.afk) = (0, false, false);
            return self.renew(item, cx);
        }
        if self.playing() {
            return self.pause_by_hand();
        }
        (self.paused, self.afk) = (false, false);
        if self.needs_renew {
            self.renew(item, cx)
        } else {
            self.play(item, cx)
        }
        self.flash = Some(cx.ctx.time());
        self.tell(|api, id| api.video_resumed(id));
    }

    fn appear(&mut self, item: &Item, cx: &mut AppCtx) {
        if !item.video.cover.is_empty() {
            cx.state.ambient_cover.clone_from(&item.video.cover);
        }
        if self.paused && self.report.suspended == Suspended::No {
            self.tell(|api, id| api.video_resumed(id));
        }
        (self.paused, self.afk, self.photo, self.by_hand) = (false, false, 0, false);
        if is_images(item) || self.framed {
            self.report_start(item, cx);
        }
        if self.needs_renew { self.renew(item, cx) } else { self.play(item, cx) }
    }

    fn disappear(&mut self, item: &Item) {
        if is_live(item) {
            self.close_player();
        } else if let Some(p) = &self.player {
            p.pause();
        }
    }

    fn close_player(&mut self) {
        (self.player, self.source, self.framed) = (None, None, false);
        (self.laps, self.error_seen) = (0, false);
    }

    fn wanted(&self, item: &Item) -> Option<Input> {
        if !self.held {
            return None;
        }
        if is_live(item) {
            let url = if !self.live_url.is_empty() {
                &self.live_url
            } else if h264_in_feed(item) {
                &item.video.play_url
            } else {
                return None;
            };
            return (self.seen && !url.is_empty()).then(|| Input::Live(url.clone()));
        }
        Some(self.play_url(item)).filter(|u| !u.is_empty()).map(|u| Input::Url(u.into()))
    }

    fn sync(&mut self, item: &Item, cx: &mut AppCtx) {
        let now = Instant::now();
        let on = self.role.page && cx.play_allowed();
        let seen = on && self.role.current && !self.covered(item, cx);
        let (live, images) = (is_live(item), is_images(item));

        if seen || on && self.role.next {
            if !self.held {
                let cached = self.chosen.as_ref().is_some_and(|c| cx.media.is_cached(&c.url));
                self.choose(!cached, item, cx);
                self.held = true;
            }
            self.release = None;
        } else if self.held {
            match self.release {
                None => {
                    self.release = Some(now + RELEASE);
                    cx.later(RELEASE.as_millis() as u64 + 50);
                }
                Some(at) if now >= at => {
                    if !live && self.position() > 0 {
                        (self.resume_at, self.last_pos) = (self.position(), 0);
                    }
                    self.held = false;
                    self.close_player();
                }
                _ => {}
            }
        }
        if self.held && self.chosen.is_none() && !self.variants(item).is_empty() {
            self.choose(true, item, cx);
        }
        if self.held && self.quality != cx.settings.playback.quality {
            self.quality = cx.settings.playback.quality;
            let q = cx.media.pick_variant(self.variants(item), self.quality, None).cloned();
            self.switch_to(q);
        }

        if seen != self.seen {
            self.seen = seen;
            if seen { self.appear(item, cx) } else { self.disappear(item) }
        }
        if seen {
            if live && !h264_in_feed(item) && !self.live_asked && !item.author.username.is_empty() {
                self.live_asked = true;
                cx.clients.live.fetch_user_room(&item.author.username);
            }
            if cx.state.captions
                && let Some(c) = caption(item).filter(|c| c.url != self.cues_url)
            {
                self.cues_url.clone_from(&c.url);
                self.cues.clear();
                cx.clients.api.fetch_captions(&c.url);
            }
        }

        if !seen {
            (self.hold, self.fast) = (None, false);
        }
        let wanted = self.wanted(item);
        if wanted != self.source {
            self.close_player();
            self.failed = false;
            if let Some(input) = wanted {
                let speed = self.speed(item, cx);
                let play = seen && !self.paused;
                let start_at = std::mem::take(&mut self.resume_at);
                let options = Options { loops: true, volume: cx.state.output_volume(), speed, play: false, start_at, ..Default::default() };
                self.player = Some(cx.media.player(input.clone(), options));
                self.source = Some(input);
                if play {
                    self.play(item, cx);
                }
            }
        }

        let mut action = None;
        if let Some(p) = &self.player {
            p.set_volume(cx.state.output_volume());
            p.set_speed(self.speed(item, cx));
            let (pos, laps) = (p.position(), p.laps());
            let error = p.error();
            let format = error.as_ref().is_some_and(|e| e.kind == ErrorKind::Format);
            if error.is_none() {
                self.error_seen = false;
                if !images && pos > 0 && !p.buffering() {
                    self.framed = true;
                }
                if pos > 0 {
                    self.last_pos = pos;
                }
            } else if !std::mem::replace(&mut self.error_seen, true) {
                log::info!("video {}: {:?}", self.id, error);
                if live {
                    self.failed = true;
                } else if self.renewing {
                } else if format {
                    let q = self.variants(item).iter().find(|q| !q.hevc).cloned();
                    self.failed = q.as_ref().is_none_or(|q| self.chosen.as_ref().is_some_and(|c| !c.hevc || c.url == q.url));
                    if !self.failed {
                        self.switch_to(q);
                        cx.ctx.request_repaint();
                    }
                } else if self.paused || !seen {
                    self.needs_renew = true;
                } else {
                    self.renew(item, cx);
                }
            }
            if laps > self.laps {
                self.laps = laps;
                self.loops += 1;
                if self.loops == 1 {
                    self.tell(|api, id| api.video_finished(id));
                }
                if !images {
                    action = self.finished(item, cx);
                }
            }
        }
        if self.framed && seen {
            self.report_start(item, cx);
        }
        self.sync_report(cx);
        self.sync_translation(item, cx);

        if cx.state.floating != self.floating {
            self.floating = cx.state.floating;
            if self.floating && seen && !live && !images && self.playing() {
                self.pause_by_hand();
            }
        }
        if seen {
            action = action.or(self.watch(item, cx, now));
        } else {
            (self.photo_at, self.slow_at, self.live_since, self.away_at) = (None, None, None, None);
            self.pending = None;
        }
        self.pending = action.or(self.pending.take());
        self.ask_search(item, seen, on && self.role.next, cx, now);
    }

    fn ask_search(&mut self, item: &Item, seen: bool, next: bool, cx: &AppCtx, now: Instant) {
        if !seen && !next {
            (self.search_at, self.searched) = (None, false);
            return;
        }
        if is_live(item) || self.searched || !self.asked_word.is_empty() || !item.video.bar_word.is_empty() {
            return;
        }
        let soonest = now + if seen { SEARCH_NOW } else { SEARCH_NEXT };
        let at = self.search_at.map_or(soonest, |at| at.min(soonest));
        self.search_at = Some(at);
        self.searched = now >= at;
        if self.searched {
            cx.clients.api.fetch_video_search(&self.id, &item.video.words);
        } else {
            cx.ctx.request_repaint_after(at - now);
        }
    }

    fn finished(&self, item: &Item, cx: &AppCtx) -> Option<CardAction> {
        let go = cx.settings.playback.auto_next && self.seen && !is_live(item) && !self.paused && !self.role.busy;
        go.then_some(CardAction::Finished)
    }

    fn watch(&mut self, item: &Item, cx: &mut AppCtx, now: Instant) -> Option<CardAction> {
        let mut action = None;
        let many = item.video.images.len() > 1;
        let turn = if is_images(item) && !self.paused && many && !self.by_hand {
            Some(PHOTO)
        } else if is_images(item) && !self.paused && !many && cx.settings.playback.auto_next {
            Some(ONE_PHOTO)
        } else {
            None
        };
        match turn {
            None => self.photo_at = None,
            Some(every) => {
                let at = *self.photo_at.get_or_insert(now + every);
                if now >= at {
                    self.photo_at = Some(now + every);
                    if many {
                        self.photo = (self.photo + 1) % item.video.images.len();
                    }
                    if self.photo == 0 {
                        action = self.finished(item, cx);
                    }
                }
                cx.ctx.request_repaint_after(self.photo_at.unwrap_or(now).saturating_duration_since(now) + Duration::from_millis(5));
            }
        }

        let stuck = self.buffering(item) && !self.renewing && !self.is_failed(item) && !self.paused;
        if let (true, 0, Some(kbps)) = (stuck, cx.settings.playback.quality, self.chosen.as_ref().map(|c| c.kbps)) {
            let limit = Duration::from_millis(if self.framed { 2500 } else { 7000 });
            if now - *self.slow_at.get_or_insert(now) >= limit {
                self.slow_at = Some(now);
                if !cx.media.is_cached(self.play_url(item)) {
                    cx.media.note_slow();
                    let q = cx.media.pick_variant(self.variants(item), 0, Some(kbps)).cloned();
                    self.switch_to(q);
                }
            }
        } else {
            self.slow_at = None;
        }

        if is_live(item) && !self.live_gone {
            let late = !self.framed && now - *self.live_since.get_or_insert(now) >= LIVE_LIMIT;
            if self.is_failed(item) || late {
                self.live_gone = true;
                action = Some(CardAction::LiveGone);
            }
        }

        if self.role.track && !self.paused && !is_live(item) && cx.settings.playback.afk_minutes > 0 {
            if now >= *self.away_at.get_or_insert(now + AWAY_CHECK) {
                self.away_at = Some(now + AWAY_CHECK);
                if cx.away() && (is_images(item) || self.loops > 0 || cx.settings.playback.auto_next) {
                    self.pause_by_hand();
                    self.afk = true;
                }
            }
        } else {
            self.away_at = None;
        }
        action
    }

    fn bar_word<'a>(&'a self, item: &'a Item) -> &'a str {
        if is_live(item) || item.video.bar_word.is_empty() && self.asked_word.is_empty() {
            return "";
        }
        if item.video.bar_word.is_empty() { &self.asked_word } else { &item.video.bar_word }
    }

    pub(super) fn comment_word<'a>(&'a self, item: &'a Item) -> &'a str {
        if item.video.comment_word.is_empty() { &self.asked_word } else { &item.video.comment_word }
    }

    fn cue(&self, cx: &AppCtx) -> &str {
        if !cx.state.captions || self.cues.is_empty() {
            return "";
        }
        let at = self.position();
        self.cues.iter().find(|c| (c.start..c.end).contains(&at)).map_or("", |c| &c.text)
    }

    pub fn event(&mut self, e: &Event, _cx: &mut AppCtx) {
        match e {
            Event::Media(MediaEvent::DownloadProgress { key, fraction }) if self.is_mine(key) => self.downloading = Some(*fraction),
            Event::Media(MediaEvent::DownloadFinished { key, .. }) if self.is_mine(key) => self.downloading = None,
            _ => {}
        }
    }

    fn relinked(&mut self, new: Result<&Item, &str>, cx: &mut AppCtx) {
        self.downloading = None;
        match new {
            Ok(new) => {
                self.fresh = Some(new.video.clone());
                self.download(new, cx);
            }
            Err(why) => {
                self.relinking = false;
                cx.toast(tr!("No se pudo descargar: %1", why), "alert");
            }
        }
    }

    fn is_mine(&self, key: &str) -> bool {
        key.strip_prefix("vid:") == Some(&self.id)
    }

    pub(super) fn notice(&mut self, e: &Event, item: &Item, cx: &mut AppCtx) {
        use lk_api::Event as A;
        self.event(e, cx);
        match e {
            Event::Api(A::CaptionsReceived { url, cues, .. }) if caption(item).is_some_and(|c| c.url == *url) => self.cues.clone_from(cues),
            Event::Api(A::Translated { text, to, result }) => self.translated(text, to, result, item, cx),
            Event::Api(A::VideoSearchReceived { item_id, word }) if *item_id == self.id => self.asked_word.clone_from(word),
            Event::Api(A::ItemDetailReceived { item_id, item: new }) if self.relinking && !self.renewing && *item_id == self.id => {
                self.relinked(Ok(new), cx)
            }
            Event::Api(A::ItemDetailError { item_id, message }) if self.relinking && !self.renewing && *item_id == self.id => {
                self.relinked(Err(message), cx)
            }
            Event::Api(A::ItemDetailReceived { item_id, item: new }) if self.renewing && *item_id == self.id => {
                self.renewed(&new.video, item, cx)
            }
            Event::Api(A::ItemDetailError { item_id, .. }) if self.renewing && *item_id == self.id => {
                (self.renewing, self.failed) = (false, true)
            }
            Event::Live(lk_live::Event::UserRoomReceived { username, result })
                if self.live_asked && self.live_url.is_empty() && *username == item.author.username =>
            {
                match result {
                    Ok(room) => match room.streams.get(room.preview_stream) {
                        Some(s) => self.live_url.clone_from(&s.url),
                        None => self.live_error = "sin stream".into(),
                    },
                    Err(e) => self.live_error = if e.is_empty() { "sin stream".into() } else { e.clone() },
                }
            }
            _ => {}
        }
        if matches!(e, Event::Shown(_) | Event::Tick) {
            self.sync(item, cx);
        }
    }

    pub(super) fn download(&mut self, item: &Item, cx: &mut AppCtx) {
        if self.downloading.is_some() {
            return;
        }
        let urls = if is_images(item) {
            item.video.images.clone()
        } else {
            let video = self.video(item);
            vec![to_save(&video.qualities, cx.settings.app.download_quality).map_or(&video.play_url, |q| &q.url).clone()]
        };
        let urls: Vec<String> = urls.into_iter().filter(|u| !u.is_empty()).collect();
        if urls.is_empty() {
            return cx.toast(tr!("Este video no tiene un archivo para descargar"), "alert");
        }
        self.downloading = Some(0.0);
        if !std::mem::replace(&mut self.relinking, true) && urls.iter().any(|u| expired(u)) {
            return cx.clients.api.fetch_item_detail(&self.id);
        }
        self.relinking = false;
        let who = if item.author.username.is_empty() { "tiktok" } else { &item.author.username };
        cx.media.download(&format!("vid:{}", self.id), urls, &format!("{who}_{}", self.id));
    }

    pub(super) fn save_or_show(&mut self, item: &Item, cx: &mut AppCtx) {
        if self.is_saved(cx) {
            cx.state.downloads = None;
            if self.is_saved(cx) {
                return cx.media.open_downloads_dir();
            }
        }
        self.download(item, cx);
    }

    pub(super) fn is_saved(&self, cx: &mut AppCtx) -> bool {
        cx.state.downloads.get_or_insert_with(|| saved_videos(&cx.media.downloads_dir())).contains(&self.id)
    }

    pub(super) fn toggle_captions(&mut self, item: &Item, cx: &mut AppCtx) {
        cx.state.captions = !cx.state.captions;
        let auto = caption(item).is_some_and(|c| c.auto);
        let text = match (cx.state.captions, auto) {
            (true, true) => tr!("Subtítulos activados (automáticos)"),
            (true, false) => tr!("Subtítulos activados"),
            _ => tr!("Subtítulos desactivados"),
        };
        cx.toast(text, "check");
    }

    fn open_live(&mut self, item: &Item, cx: &mut AppCtx) {
        self.close_player();
        if let Some(room) = &item.video.room {
            cx.go(Go::Live { list: vec![room.clone()], index: 0 });
        }
    }

    pub(super) fn dev_suggest(&mut self, word: &str) {
        self.asked_word = word.into();
    }

    pub(super) fn dev_photo(&mut self, item: &Item) {
        self.photo = (self.photo + 1) % item.video.images.len().max(1);
        self.by_hand = true;
        if let Some(p) = &self.player {
            p.seek((p.duration() - 6000).max(0));
        }
    }

    pub(super) fn dev_state(&self, item: &Item, cx: &AppCtx) -> String {
        let state = if self.covered(item, cx) {
            "tapado"
        } else if self.is_failed(item) {
            "ERROR"
        } else if self.renewing {
            "renovando"
        } else if self.framed {
            "bien"
        } else {
            "cargando"
        };
        let duration = self.player.as_ref().map_or(0, |p| p.duration());
        let quality =
            self.chosen.as_ref().map_or(String::new(), |c| format!(" calidad={}{} {}", c.p, if c.hevc { "h265" } else { "h264" }, c.kbps));
        format!(
            "id={} {state} pos={} vueltas={} intentos={} foto={}{} sonando={} dur={duration} copia={}{quality} avisos={} buscar={:?}{}",
            self.id,
            self.position(),
            self.loops,
            self.tries,
            self.photo,
            if self.by_hand { " (a mano)" } else { "" },
            self.playing(),
            cx.media.is_cached(self.play_url(item)),
            item.video.notices.len(),
            self.bar_word(item),
            self.dev_translation(),
        )
    }
}

impl Drop for VideoCard {
    fn drop(&mut self) {
        self.report_end();
    }
}

fn to_save(list: &[Quality], most: i32) -> Option<&Quality> {
    let top = list.iter().map(|q| q.p).filter(|p| most <= 0 || *p <= most as u32).max().or(list.iter().map(|q| q.p).min())?;
    list.iter().filter(|q| q.p == top).max_by_key(|q| (!q.hevc, q.kbps))
}

fn saved_videos(dir: &std::path::Path) -> std::collections::HashSet<String> {
    let names = std::fs::read_dir(dir).into_iter().flatten().flatten().filter_map(|f| f.file_name().into_string().ok());
    names.filter_map(|n| video_in(&n).map(Into::into)).collect()
}

fn video_in(name: &str) -> Option<&str> {
    let (stem, extension) = name.rsplit_once('.')?;
    let id = stem.split(' ').next()?.rsplit('_').take(2).find(|s| s.len() > 14 && s.bytes().all(|b| b.is_ascii_digit()))?;
    ["mp4", "jpg", "png", "webp", "heic", "gif"].contains(&extension).then_some(id)
}

fn aspect(item: &Item) -> f32 {
    let v = &item.video;
    if v.width > 0 && v.height > 0 { v.width as f32 / v.height as f32 } else { 9.0 / 16.0 }
}

#[cfg(test)]
mod tests {
    use super::{VideoCard, expired, to_save, video_in};
    use crate::app::AppCtx;
    use crate::player::{Playback, Player, PlayerError};
    use eframe::glow;
    use egui::{Event, PointerButton, Pos2, RawInput, Rect, pos2, vec2};
    use lk_model::{Item, Quality, Video, VideoKind};
    use std::cell::Cell;
    use std::rc::Rc;
    use std::sync::Arc;

    #[derive(Default)]
    struct Fake {
        at: Cell<i64>,
        speed: Cell<f32>,
        stopped: Cell<bool>,
    }

    impl Playback for Fake {
        fn play(&self) {
            self.stopped.set(false);
        }

        fn pause(&self) {
            self.stopped.set(true);
        }

        fn stop(&self) {}
        fn seek(&self, ms: i64) {
            self.at.set(ms);
        }

        fn set_volume(&self, _: f32) {}
        fn set_speed(&self, speed: f32) {
            self.speed.set(speed);
        }

        fn set_loops(&self, _: bool) {}
        fn playing(&self) -> bool {
            !self.stopped.get()
        }

        fn buffering(&self) -> bool {
            false
        }

        fn ended(&self) -> bool {
            false
        }

        fn error(&self) -> Option<PlayerError> {
            None
        }

        fn position(&self) -> i64 {
            self.at.get()
        }

        fn duration(&self) -> i64 {
            12_000
        }

        fn seekable(&self) -> bool {
            true
        }

        fn laps(&self) -> u32 {
            0
        }

        fn size(&self) -> (u32, u32) {
            (720, 1280)
        }

        fn texture(&self, _: &Arc<glow::Context>) -> Option<(glow::Texture, u32, u32)> {
            None
        }

        fn report(&self) -> String {
            String::new()
        }
    }

    struct Bench {
        ctx: egui::Context,
        cx: AppCtx,
        card: VideoCard,
        item: Item,
        fake: Rc<Fake>,
        time: f64,
    }

    impl Bench {
        fn new() -> Self {
            let ctx = egui::Context::default();
            crate::install(&ctx);
            let mut cx = AppCtx::offline(&ctx);
            let video = Video { play_url: "https://prueba.invalid/a.mp4".into(), ..Default::default() };
            let item = Item { id: "a".into(), video, ..Default::default() };
            let mut card = VideoCard::new(&item);
            card.active(true, &item, &mut cx);
            let fake = Rc::new(Fake::default());
            card.player = Some(Player::fake(fake.clone(), cx.media.clone()));
            let mut b = Self { ctx, cx, card, item, fake, time: 1.0 };
            b.frame(0.1, vec![]);
            b
        }

        fn frame(&mut self, after: f64, events: Vec<Event>) {
            self.time += after;
            let screen_rect = Some(Rect::from_min_size(Pos2::ZERO, vec2(1000.0, 700.0)));
            let input = RawInput { time: Some(self.time), events, screen_rect, ..Default::default() };
            self.ctx.clone().run_ui(input, |ui| _ = self.card.show(ui, &self.item, &mut self.cx)).drop_without_applying_deltas();
        }

        fn mouse(&mut self, after: f64, pressed: bool) {
            let pos = pos2(500.0, 350.0);
            let button = Event::PointerButton { pos, button: PointerButton::Primary, pressed, modifiers: Default::default() };
            self.frame(after, vec![Event::PointerMoved(pos), button]);
            self.frame(0.01, vec![]);
        }
    }

    #[test]
    fn con_el_clic_mantenido_va_a_2x() {
        for (before, fast) in [(1.0, 2.0), (0.5, 2.0), (3.0, 3.0)] {
            for held in [0.1, 2.0] {
                let mut b = Bench::new();
                b.cx.state.speed = before;
                b.frame(0.1, vec![]);
                b.mouse(0.1, true);
                assert_eq!(b.fake.speed.get(), before);
                b.frame(0.4, vec![]);
                b.frame(0.01, vec![]);
                assert_eq!(b.fake.speed.get(), fast);
                b.mouse(held, false);
                assert_eq!((b.fake.speed.get(), b.fake.playing()), (before, true));
            }
        }
    }

    #[test]
    fn un_clic_corto_sigue_pausando() {
        let mut b = Bench::new();
        b.mouse(0.1, true);
        b.mouse(0.1, false);
        assert!(!b.fake.playing() && b.fake.speed.get() == 1.0);
        b.mouse(0.1, true);
        b.frame(1.0, vec![]);
        b.frame(0.01, vec![]);
        assert_eq!(b.fake.speed.get(), 1.0);
    }

    #[test]
    fn al_dejar_de_verse_no_sigue_a_2x() {
        let mut b = Bench::new();
        b.mouse(0.1, true);
        b.frame(0.5, vec![]);
        assert!(b.card.fast);
        b.card.active(false, &b.item, &mut b.cx);
        assert!(!b.card.fast && b.card.hold.is_none());
    }

    #[test]
    fn las_flechas_saltan_cinco_segundos() {
        let mut b = Bench::new();
        let mut at = |forward| {
            b.card.jump(forward, &b.item);
            b.fake.at.get()
        };
        assert_eq!([at(true), at(true), at(true), at(false), at(false), at(false)], [5000, 10_000, 12_000, 7000, 2000, 0]);
    }

    #[test]
    fn las_flechas_pasan_las_fotos() {
        let mut b = Bench::new();
        b.item.video.kind = VideoKind::Images;
        b.item.video.images = vec![Default::default(); 3];
        let mut at = |forward| {
            b.card.jump(forward, &b.item);
            b.card.photo
        };
        assert_eq!([at(true), at(true), at(true), at(false)], [1, 2, 0, 2]);
    }

    #[test]
    fn que_se_descarga() {
        let q = |p, kbps, hevc| Quality { p, kbps, hevc, url: String::new() };
        let list = [q(1080, 3000, true), q(720, 1500, true), q(720, 1200, false), q(540, 700, false)];
        let got = |most| to_save(&list, most).map(|q| (q.p, q.hevc)).unwrap();
        assert_eq!(
            [got(0), got(1080), got(720), got(600), got(100)],
            [(1080, true), (1080, true), (720, false), (540, false), (540, false)]
        );
        assert!(to_save(&[], 0).is_none());
    }

    #[test]
    fn lo_que_ya_esta_en_descargas() {
        let id = Some("7123456789012345678");
        assert_eq!(video_in("ana_7123456789012345678.mp4"), id);
        assert_eq!(video_in("ana_b_7123456789012345678_2 (1).jpg"), id);
        assert!(["Canción_7123456789012345678.mp3", "ana_12.mp4", "7123.mp4", "nada"].iter().all(|n| video_in(n).is_none()));
    }

    #[test]
    fn enlaces_vencidos() {
        let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_secs();
        for (at, gone) in [(now - 10, true), (now + 5, true), (now + 7200, false)] {
            assert_eq!(expired(&format!("https://v16.tiktok.com/video/tos/a/?a=1&expire={at}&l=2")), gone);
            assert_eq!(expired(&format!("https://p16.tiktokcdn.com/a.webp?x-expires={at}")), gone);
            assert_eq!(expired(&format!("https://v16.tiktokcdn.com/0123456789abcdef/{at:08x}/video/tos/a/")), gone);
        }
        assert!(!expired("https://v16.tiktok.com/video/tos/a/") && !expired("") && !expired("https://a/b/c/deadbeef?expire=12"));
    }
}
