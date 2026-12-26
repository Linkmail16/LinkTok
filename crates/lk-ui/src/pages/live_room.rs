use crate::anim::{self, Ease};
use crate::app::{AppCtx, Floating, Go, Page};
use crate::clients::Event;
use crate::components::{self, Avatar, Popup, Side, Spinner, at, touch_as};
use crate::icons::Icon;
use crate::mirror;
use crate::pages::live::{self, Backdrop};
use crate::paint;
use crate::player::{Input, Options, Player};
use crate::shared::{Share, SharePopup, UserCard};
use crate::state::format_count;
use crate::text::{self, Bold, Regular, SemiBold, Text};
use crate::theme::{argb, rgb, theme};
use chat::{Chat, Hit, Notice};
use egui::{Align, Align2, Color32, CursorIcon, FontId, Key, Painter, Pos2, Rect, Sense, Stroke, Ui, Vec2, pos2, vec2};
use gifts::{Banners, Hearts};
use guests::Guests;
use lk_lang::tr;
use lk_live::{ChatKind, Live, LiveUser};
use lk_model::{LiveRoom, User};
use menu::{Menu, Now, Pick, quality_name};
use std::cell::RefCell;
use std::collections::HashSet;
use std::time::Duration;

mod chat;
mod gifts;
mod guests;
mod menu;

const LIKES: i32 = 15;
const RELOAD: f64 = 0.2;
const RECONNECT: f64 = 2.5;
const STALL: f64 = 1.5;
const STAY: Duration = Duration::from_secs(3);
const ARRIVING: f64 = 8.0;

thread_local! {
    static ON_TOP: RefCell<String> = RefCell::default();
    static RESUME: RefCell<String> = RefCell::default();
}

pub(crate) fn back_to(room: &LiveRoom, cx: &mut AppCtx) {
    if ON_TOP.with_borrow(|id| *id != room.id) {
        cx.go(Go::LiveTab { room: Box::new(room.clone()), focus: true });
    }
    RESUME.set(room.id.clone());
    cx.ctx.request_repaint();
}

struct Room {
    room: LiveRoom,
    rooms: Vec<LiveRoom>,
    index: usize,
    feed: String,
    waiting_more: bool,
    heading: i32,
    opened: f64,
    stream: usize,
    embedded: bool,
    active: bool,
    done: bool,
    live: Live,
    moved: bool,

    ended: bool,
    error: String,
    theater: bool,
    player: Option<(String, Player)>,
    paused: bool,
    reload_until: f64,
    reconnect_at: Option<f64>,
    has_frame: bool,
    position: (i64, f64),
    back: Backdrop,
    quality: Popup,
    menu: Menu,
    turn: u32,
    natural: Vec2,
    floating: bool,

    chat: Chat,
    viewers: Vec<LiveUser>,
    expanded: bool,
    history_loading: bool,
    history_more: bool,
    text: String,
    focus: bool,
    sending: bool,
    likes: i32,
    likes_at: Option<f64>,
    guests: Guests,
    banners: Banners,
    hearts: Hearts,
    card: UserCard,
    share: SharePopup,
    fake: Option<(u32, f64)>,
    flood: u32,
}

pub(crate) fn new(list: Vec<LiveRoom>, index: usize, embedded: bool, cx: &mut AppCtx) -> Box<dyn Page> {
    let mut r = Room::new(embedded, cx);
    if let Some(room) = list.get(index).filter(|_| !embedded) {
        r.feed = live::feed_of(&room.id);
    }
    r.open(list, index, cx);
    Box::new(r)
}

impl Room {
    fn new(embedded: bool, cx: &AppCtx) -> Self {
        Self {
            room: LiveRoom::default(),
            rooms: Vec::new(),
            index: 0,
            feed: String::new(),
            waiting_more: false,
            heading: 0,
            opened: 0.0,
            stream: 0,
            embedded,
            active: false,
            done: false,
            live: cx.clients.live.clone(),
            moved: false,
            ended: false,
            error: String::new(),
            theater: false,
            player: None,
            paused: false,
            reload_until: 0.0,
            reconnect_at: None,
            has_frame: false,
            position: (0, 0.0),
            back: Backdrop::default(),
            quality: Popup::default(),
            menu: Menu::default(),
            turn: 0,
            natural: Vec2::ZERO,
            floating: false,
            chat: Chat::default(),
            viewers: Vec::new(),
            expanded: false,
            history_loading: false,
            history_more: true,
            text: String::new(),
            focus: false,
            sending: false,
            likes: 0,
            likes_at: None,
            guests: Guests::default(),
            banners: Banners::default(),
            hearts: Hearts::default(),
            card: UserCard::default(),
            share: SharePopup::default(),
            fake: None,
            flood: 0,
        }
    }

    fn open(&mut self, rooms: Vec<LiveRoom>, index: usize, cx: &AppCtx) {
        let Some(room) = rooms.get(index).filter(|r| !r.id.is_empty()).cloned() else {
            self.done = true;
            return;
        };
        (self.stream, self.opened, self.waiting_more) = (room.stream, cx.ctx.time(), false);
        (self.turn, self.natural) = (0, Vec2::ZERO);
        self.menu.close();
        if !self.embedded {
            ON_TOP.set(room.id.clone());
        }
        (self.rooms, self.index, self.room) = (rooms, index, room);
        (self.ended, self.paused, self.history_loading, self.history_more) = (false, false, false, true);
        self.sending = false;
        self.error.clear();
        self.viewers.clear();
        self.chat = Chat::default();
        (self.likes, self.likes_at, self.reconnect_at, self.player) = (0, None, None, None);
        let wait = if self.heading != 0 { STAY } else { Duration::ZERO };
        cx.clients.live.enter_room(&self.room.id, Some(&self.room), wait);
    }

    fn step(&mut self, down: bool, cx: &AppCtx) {
        if !down && self.index == 0 {
            return;
        }
        self.heading = if down { 1 } else { -1 };
        let to = if down { self.index + 1 } else { self.index - 1 };
        if to >= self.rooms.len() {
            if !self.feed.is_empty() {
                self.waiting_more = true;
                live::ask_more(&self.feed, cx);
            }
            return;
        }
        self.flush(true, cx);
        let rooms = std::mem::take(&mut self.rooms);
        self.open(rooms, to, cx);
        if !self.feed.is_empty() && to + 3 >= self.rooms.len() {
            live::ask_more(&self.feed, cx);
        }
    }

    fn skip_ended(&mut self, cx: &AppCtx) {
        let mut rooms = std::mem::take(&mut self.rooms);
        rooms.remove(self.index);
        if self.heading < 0 && self.index > 0 {
            self.open(rooms, self.index - 1, cx);
        } else if self.index < rooms.len() {
            self.heading = 1;
            self.open(rooms, self.index, cx);
        } else {
            self.index = rooms.len().saturating_sub(1);
            self.rooms = rooms;
            (self.ended, self.player) = (true, None);
            if !self.feed.is_empty() {
                self.waiting_more = true;
                live::ask_more(&self.feed, cx);
            }
        }
    }

    fn more_rooms(&mut self, key: &str, rooms: &[LiveRoom], cx: &AppCtx) {
        if self.feed.is_empty() || key != self.feed && key != "rec" {
            return;
        }
        let mut seen: HashSet<String> = self.rooms.iter().map(|r| r.id.clone()).collect();
        self.rooms.extend(rooms.iter().filter(|r| seen.insert(r.id.clone())).cloned());
        if !std::mem::take(&mut self.waiting_more) {
            return;
        }
        if self.index + 1 < self.rooms.len() {
            self.step(true, cx);
        } else if key != "rec" {
            self.waiting_more = true;
            live::ask_more("rec", cx);
        }
    }

    fn close(&mut self) {
        self.done = true;
        self.player = None;
    }

    fn flush(&mut self, all: bool, cx: &AppCtx) {
        if self.likes > 0 && self.mine() {
            cx.clients.live.send_likes(self.likes.min(LIKES));
        }
        self.likes = if all { 0 } else { (self.likes - LIKES).max(0) };
        self.likes_at = (self.likes > 0).then(|| cx.ctx.time() + 1.0);
    }

    fn mine(&self) -> bool {
        self.live.room_id() == self.room.id
    }

    fn reload(&mut self, now: f64) {
        self.paused = false;
        self.player = None;
        self.guests.clear();
        self.reconnect_at = None;
        self.reload_until = now + RELOAD;
    }

    fn play_pause(&mut self, now: f64) {
        match &self.player {
            Some((_, p)) if p.playing() => self.pause(),
            _ => self.reload(now),
        }
    }

    fn pause(&mut self) {
        if let Some((_, p)) = &self.player {
            p.pause();
        }
        self.paused = true;
        self.guests.clear();
    }

    fn landscape(&self) -> bool {
        self.natural.x > self.natural.y
    }

    fn turn_to(&mut self, horizontal: bool) {
        self.turn = match self.turn {
            _ if horizontal == self.landscape() => 0,
            270 => 90,
            _ => 270,
        };
    }

    fn float_away(&mut self, cx: &mut AppCtx) {
        let size = if self.natural == Vec2::ZERO { vec2(9.0, 16.0) } else { self.natural };
        let size = live::turned_size(size, self.turn);
        let Some(s) = self.room.streams.get(self.stream).or(self.room.streams.last()) else { return };
        let name = chat::called(&self.room.owner);
        let video = Floating {
            url: s.url.clone(),
            name: if name.is_empty() { "LIVE".into() } else { name.into() },
            aspect: size.x / size.y,
            position: 0,
            room: Some(Box::new(self.room.clone())),
            turn: self.turn,
        };
        self.pause();
        cx.go(Go::Floating(Box::new(video)));
    }

    fn link(&self) -> String {
        let name = &self.room.owner.username;
        if name.is_empty() { String::new() } else { format!("https://www.tiktok.com/@{name}/live") }
    }

    fn open_share(&mut self, cx: &AppCtx) {
        self.share.open(tr!("Compartir LIVE"), &self.link(), Share::Live(Box::new(self.room.clone())), cx);
    }

    fn picked(&mut self, pick: Pick, now: f64, cx: &mut AppCtx) {
        match pick {
            Pick::Stream(i) => self.stream = i,
            Pick::Orientation(horizontal) => self.turn_to(horizontal),
            Pick::Float => self.float_away(cx),
            Pick::Wide => self.theater = !self.theater,
            Pick::Reload => self.reload(now),
            Pick::Share => self.open_share(cx),
            Pick::Copy => {
                cx.ctx.copy_text(self.link());
                cx.toast(tr!("Enlace copiado"), "link");
            }
        }
    }

    fn like(&mut self, now: f64) {
        self.likes += 1;
        self.hearts.spawn(now);
        self.likes_at.get_or_insert(now + 1.0);
    }

    fn send(&mut self, cx: &AppCtx) {
        let text = self.text.trim();
        if !text.is_empty() && !self.sending && cx.clients.live.chat_ready() {
            self.sending = true;
            cx.clients.live.send_chat(text);
        }
    }

    fn tick(&mut self, now: f64, cx: &mut AppCtx) {
        if RESUME.with_borrow(|id| *id == self.room.id) {
            RESUME.take();
            if self.paused {
                self.reload(now);
            }
        }
        if cx.state.floating && !self.floating && self.player.as_ref().is_some_and(|p| p.1.playing()) {
            self.pause();
        }
        let wait = |left: f64| cx.ctx.request_repaint_after(Duration::from_secs_f64(left.max(0.0) + 0.005));
        if let Some(at) = self.likes_at {
            if now >= at { self.flush(false, cx) } else { wait(at - now) }
        }
        if let Some(at) = self.reconnect_at {
            if now < at {
                wait(at - now);
            } else {
                self.reconnect_at = None;
                if !self.ended && !self.paused {
                    self.reload(now);
                }
            }
        }
        if now < self.reload_until {
            wait(self.reload_until - now);
        }
        let url = self.room.streams.get(self.stream.min(self.room.streams.len().saturating_sub(1))).map_or("", |s| s.url.as_str());
        if !self.active || self.ended || url.is_empty() || now < self.reload_until {
            self.player = None;
        } else if self.player.as_ref().is_none_or(|p| p.0 != url) {
            let options = Options { volume: cx.state.output_volume(), ..Default::default() };
            self.player = Some((url.to_owned(), cx.media.player(Input::Live(url.to_owned()), options)));
            (self.has_frame, self.position) = (false, (0, now));
            if let Some((_, p)) = &self.player {
                self.guests.listen(p);
            }
            cx.state.floating = false;
            self.paused = false;
        }
        self.floating = cx.state.floating;
        let Some((_, p)) = &self.player else { return };
        p.set_volume(cx.state.output_volume());
        let position = p.position();
        if position != self.position.0 {
            self.position = (position, now);
            self.has_frame |= position > 0;
        }
        if self.reconnect_at.is_none() && !self.paused && (p.error().is_some() || p.ended()) {
            self.reconnect_at = Some(now + RECONNECT);
            cx.clients.live.check_alive(&self.room.id);
            wait(RECONNECT);
        }
        if !self.paused {
            wait(0.5);
        }
    }

    fn stalled(&self, now: f64) -> bool {
        self.has_frame && self.player.as_ref().is_some_and(|p| p.1.playing()) && now - self.position.1 > STALL
    }

    fn stage(&mut self, ui: &mut Ui, r: Rect, cx: &mut AppCtx) {
        let t = theme();
        let now = ui.ctx().time();
        let p = ui.painter().clone();
        let owner = self.room.owner.clone();
        let click = ui.interact(r, ui.unique_id().with("video"), Sense::click());
        if click.double_clicked() {
            self.theater = !self.theater;
        } else if click.clicked() {
            self.play_pause(now);
        }
        p.rect_filled(r, 14.0, Color32::BLACK);
        self.back.paint(&p, r, 14.0, &cx.images, &self.room.cover, 0.45);
        let video = self.player.as_ref().and_then(|(_, player)| live::paint_turned(player, &p, r, self.turn));
        if let Some((_, f)) = video {
            (self.has_frame, self.natural) = (true, f.size);
        }
        if !self.ended
            && ui.rect_contains_pointer(r)
            && ui.input(|i| i.pointer.secondary_clicked())
            && let Some(at) = ui.input(|i| i.pointer.interact_pos())
        {
            self.menu.open(ui.ctx(), at);
        }
        let audio_only = self.room.streams.get(self.stream).or(self.room.streams.last()).is_some_and(|s| s.key == "ao");
        self.guests.tick(&self.room.id, now, cx);
        if let Some((video, _)) = video.filter(|_| !self.ended && !audio_only && !self.paused)
            && let Some(u) = mirror::island(ui, video, |ui| self.guests.show(ui, video, self.turn))
        {
            self.card.open(&u.uid, &u.username, &u.nickname, &u.avatar, cx);
        }
        let others = self.rooms.len() > 1 || !self.feed.is_empty();
        let c = r.center();
        if self.ended {
            let hint = others.then(|| {
                Text::new(tr!("Usa las flechas para ver otro LIVE"))
                    .size(13.0)
                    .color(t.text_dim)
                    .align(Align::Center)
                    .layout(&p, r.width() - 40.0)
            });
            let top = c.y - (72.0 + 12.0 + 26.0 + hint.as_ref().map_or(0.0, |h| 12.0 + h.size().y)) / 2.0;
            Avatar::new(&owner.avatar).size(72.0).paint(&p, pos2(c.x, top + 36.0), cx);
            text::draw(&p, pos2(c.x, top + 84.0), Align2::CENTER_TOP, tr!("El LIVE terminó"), text::font(20.0, Bold), Color32::WHITE);
            if let Some(hint) = hint {
                p.galley(pos2(c.x, top + 122.0), hint, t.text_dim);
            }
        } else if audio_only {
            let w = (r.width() - 40.0).min(360.0);
            let said = tr!("El video de este LIVE usa un formato (H.265) que la app no puede mostrar; se escucha el audio.");
            let said = Text::new(said).size(13.0).color(t.text_dim).align(Align::Center).layout(&p, w);
            let top = c.y - (88.0 + 12.0 + 23.4 + 12.0 + said.size().y) / 2.0;
            Avatar::new(&owner.avatar).size(88.0).paint(&p, pos2(c.x, top + 44.0), cx);
            text::draw(&p, pos2(c.x, top + 100.0), Align2::CENTER_TOP, tr!("Solo audio"), text::font(18.0, Bold), Color32::WHITE);
            p.galley(pos2(c.x, top + 135.4), said, t.text_dim);
        } else if !self.paused && (!self.has_frame || self.stalled(now) || self.reconnect_at.is_some() || now < self.reload_until) {
            Spinner::new().size(44.0).color(Color32::WHITE).paint(&p, c);
        }
        self.banners.paint(&p, pos2(r.left() + 16.0, r.bottom() - (r.height() * 0.2).max(110.0)), cx);

        let round = |ui: &Ui, c: Pos2, icon: &str, size: f32| {
            let r = Rect::from_center_size(c, vec2(40.0, 40.0));
            let m = touch_as(ui, r, icon);
            ui.painter().circle_filled(c, 20.0, argb(if m.hovered() { 0x99000000 } else { 0x66000000 }));
            Icon::new(icon).size(size).color(Color32::WHITE).paint(ui.painter(), c);
            m.clicked()
        };
        let x = pos2(r.right() - 32.0, r.top() + 32.0);
        if round(ui, x, "x", 20.0) {
            self.close();
        }
        if round(ui, x - vec2(50.0, 0.0), "share", 18.0) {
            self.open_share(cx);
        }

        let name = text::galley(&p, chat::called(&owner), text::font(14.0, Bold), Color32::WHITE, 220.0, 1);
        let likes = text::galley(&p, &format_count(cx.clients.live.likes()), text::font(11.0, Regular), rgb(0xd4d4d8), f32::INFINITY, 1);
        let w = name.size().x.max(15.0 + likes.size().x);
        let host = Rect::from_min_size(r.min + vec2(12.0, 12.0), vec2(w + 60.0, 48.0));
        p.rect_filled(host, 24.0, argb(0x66000000));
        Avatar::new(&owner.avatar).size(36.0).paint(&p, pos2(host.left() + 24.0, host.center().y), cx);
        let y = host.center().y - (name.size().y + likes.size().y) / 2.0;
        let under = text::put(&p, pos2(host.left() + 50.0, y), Align2::LEFT_TOP, name).bottom();
        let mid = under + likes.size().y / 2.0;
        Icon::new("heart").size(11.0).filled(true).color(rgb(0xd4d4d8)).paint(&p, pos2(host.left() + 55.5, mid));
        text::put(&p, pos2(host.left() + 65.0, under), Align2::LEFT_TOP, likes);
        if !owner.username.is_empty() && touch_as(ui, host, "anfitrión").clicked() {
            if !self.embedded {
                self.close();
            }
            cx.go(Go::user(&owner));
        }
        if !self.room.title.is_empty() {
            outlined(
                &p,
                r.min + vec2(16.0, 66.0),
                Align2::LEFT_TOP,
                &self.room.title,
                text::font(13.0, Regular),
                argb(0x80000000),
                r.width() - 80.0,
            );
        }

        if others {
            for (down, icon, dy) in [(false, "chevron-up", -28.0), (true, "chevron-down", 28.0)] {
                let can = if down { !self.feed.is_empty() || self.index + 1 < self.rooms.len() } else { self.index > 0 };
                let c = pos2(r.right() - 36.0, r.center().y + dy);
                let m = ui.interact(
                    Rect::from_center_size(c, vec2(44.0, 44.0)),
                    ui.unique_id().with(icon),
                    if can { Sense::click() } else { Sense::hover() },
                );
                let m = if can { m.on_hover_cursor(CursorIcon::PointingHand) } else { m };
                let mut p = p.clone();
                p.multiply_opacity(if can { 1.0 } else { 0.35 });
                p.circle_filled(c, 22.0, argb(if can && m.hovered() { 0x99000000 } else { 0x59000000 }));
                if down && self.waiting_more {
                    Spinner::new().size(18.0).color(Color32::WHITE).paint(&p, c);
                } else {
                    Icon::new(icon).size(22.0).color(Color32::WHITE).paint(&p, c);
                }
                if m.clicked() {
                    self.step(down, cx);
                }
            }
        }
        self.hearts.paint(&p, Rect::from_min_size(pos2(r.right() - 100.0, r.bottom() - 64.0 - 220.0), vec2(60.0, 220.0)));
        self.controls(ui, r, now, cx);
    }

    fn controls(&mut self, ui: &mut Ui, stage: Rect, now: f64, cx: &mut AppCtx) {
        let t = theme();
        let hover = ui.rect_contains_pointer(stage) && ui.input(|i| i.pointer.has_pointer());
        let show =
            anim::toggle(ui.ctx(), ui.unique_id().with("controles"), hover || self.quality.is_open() || self.paused, 180, Ease::Linear);
        let r = Rect::from_min_max(pos2(stage.left(), stage.bottom() - 64.0), stage.max);
        if show <= 0.0 {
            return;
        }
        let mut change = None;
        at(ui, r, |ui| {
            ui.set_opacity(show);
            let p = ui.painter().clone();
            paint::gradient(&p, r, [0.0, 0.0, 14.0, 14.0], Color32::TRANSPARENT, argb(0xb3000000), false);
            let y = r.center().y;
            let button = |ui: &Ui, x: f32, name: &str, size: f32| {
                Icon::new(name).size(size).filled(matches!(name, "play" | "pause")).color(Color32::WHITE).paint(ui.painter(), pos2(x, y));
                touch_as(ui, Rect::from_center_size(pos2(x, y), vec2(size + 12.0, size + 12.0)), name).clicked()
            };
            let playing = self.player.as_ref().is_some_and(|p| p.1.playing());
            if button(ui, r.left() + 27.0, if playing { "pause" } else { "play" }, 22.0) {
                self.play_pause(now);
            }
            if button(ui, r.left() + 66.0, "refresh", 20.0) {
                self.reload(now);
            }
            p.circle_filled(pos2(r.left() + 98.0, y), 4.0, if self.ended { t.text_mute } else { t.like });
            let state = if self.ended { tr!("Terminado") } else { tr!("EN VIVO") };
            text::draw(&p, pos2(r.left() + 108.0, y), Align2::LEFT_CENTER, state, text::font(13.0, SemiBold), Color32::WHITE);

            let volume = if cx.state.muted || cx.state.volume == 0.0 {
                "volume-x"
            } else if cx.state.volume < 0.5 {
                "volume-1"
            } else {
                "volume-2"
            };
            if button(ui, r.right() - 26.5, volume, 21.0) {
                cx.state.toggle_mute();
            }
            if button(ui, r.right() - 65.0, if self.theater { "minimize" } else { "maximize" }, 20.0) {
                self.theater = !self.theater;
            }
            if self.room.streams.len() > 1 {
                let now = self.stream.min(self.room.streams.len() - 1);
                let g =
                    text::galley(&p, quality_name(&self.room.streams[now]), text::font(12.0, SemiBold), Color32::WHITE, f32::INFINITY, 1);
                let b = Align2::RIGHT_CENTER.anchor_size(pos2(r.right() - 93.0, y), vec2(g.size().x + 18.0, 28.0));
                let m = touch_as(ui, b, "calidad");
                let fill = if m.hovered() || self.quality.is_open() { argb(0x33ffffff) } else { Color32::TRANSPARENT };
                paint::rect(&p, b, 6.0, fill, Stroke::new(1.0, argb(0x66ffffff)));
                text::put(&p, b.center(), Align2::CENTER_CENTER, g);
                if m.clicked() {
                    self.quality.toggle(ui.ctx());
                }
                self.quality.width(150.0).style(6.0, 10.0);
                let streams = &self.room.streams;
                self.quality.show(ui.ctx(), b, Side::AboveRight, |ui| {
                    for (i, s) in streams.iter().enumerate() {
                        ui.add_space(if i > 0 { 2.0 } else { 0.0 });
                        let (row, _) = ui.allocate_exact_size(vec2(138.0, 34.0), Sense::hover());
                        let m = touch_as(ui, row, i);
                        let on = i == self.stream;
                        if m.hovered() {
                            ui.painter().rect_filled(row, 6.0, t.surface_hi);
                        }
                        let (font, color) = if on { (text::font(13.0, Bold), t.accent) } else { (text::font(13.0, Regular), t.text) };
                        let room = row.width() - 10.0 - if on { 28.0 } else { 6.0 };
                        text::elide(
                            ui.painter(),
                            pos2(row.left() + 10.0, row.center().y),
                            Align2::LEFT_CENTER,
                            quality_name(s),
                            font,
                            color,
                            room,
                        );
                        if on {
                            Icon::new("check").size(14.0).color(t.accent).paint(ui.painter(), pos2(row.right() - 17.0, row.center().y));
                        }
                        if m.clicked() {
                            change = Some(i);
                        }
                    }
                });
            }
        });
        if let Some(i) = change {
            self.stream = i;
            self.quality.close();
        }
    }

    fn panel(&mut self, ui: &mut Ui, r: Rect, cx: &mut AppCtx) {
        let t = theme();
        let p = ui.painter().clone();
        p.rect_filled(r, 14.0, t.surface);
        let mut hit = None;
        let (x, w) = (r.left() + 14.0, r.width() - 28.0);
        let mut y = r.top() + 14.0;
        let head = text::draw(&p, pos2(x, y), Align2::LEFT_TOP, tr!("Espectadores"), text::font(15.0, Bold), t.text);
        let total = format!("· {}", format_count(cx.clients.live.viewers()));
        text::draw(&p, pos2(head.right() + 6.0, y), Align2::LEFT_TOP, &total, text::font(15.0, Regular), t.text_dim);
        y += 25.5;
        for (i, v) in self.viewers.iter().take(if self.expanded { 10 } else { 3 }).enumerate() {
            let row = Rect::from_min_size(pos2(x, y), vec2(w, 36.0));
            y += 42.0;
            let (u, c) = (&v.user, row.center().y);
            if (!u.uid.is_empty() || !u.username.is_empty()) && touch_as(ui, row, ("espectador", i)).clicked() {
                hit = Some(u.clone());
            }
            text::draw(
                &p,
                pos2(x, c),
                Align2::LEFT_CENTER,
                &v.rank.to_string(),
                text::font(13.0, Bold),
                if v.rank <= 3 { t.accent } else { t.text_dim },
            );
            Avatar::new(&u.avatar).size(28.0).paint(&p, pos2(x + 38.0, c), cx);
            let score = text::draw(
                &p,
                pos2(row.right(), c),
                Align2::RIGHT_CENTER,
                &format_count(v.score.into()),
                text::font(12.0, Regular),
                t.text_dim,
            );
            text::elide(
                &p,
                pos2(x + 62.0, c),
                Align2::LEFT_CENTER,
                chat::called(u),
                text::font(13.0, Regular),
                t.text,
                score.left() - 8.0 - x - 62.0,
            );
        }
        if self.viewers.is_empty() {
            let none =
                text::galley(&p, tr!("Todavía no hay espectadores destacados"), text::font(12.0, Regular), t.text_mute, w, usize::MAX);
            y = text::put(&p, pos2(x, y), Align2::LEFT_TOP, none).bottom() + 6.0;
        } else if self.viewers.len() > 3 {
            let more = Rect::from_min_size(pos2(x, y), vec2(w, 20.0));
            y += 26.0;
            Icon::new(if self.expanded { "chevron-up" } else { "chevron-down" }).size(16.0).color(t.text_mute).paint(&p, more.center());
            if touch_as(ui, more, "más espectadores").clicked() {
                self.expanded = !self.expanded;
            }
        }
        y += 4.0;
        p.hline(r.x_range(), y + 0.5, Stroke::new(1.0, t.border));
        y += 1.0;

        if let Some((said, n)) = &self.chat.top {
            y += 8.0;
            let n = chat::count(&p, *n as i32, 15.0, t.text);
            let right = r.right() - 10.0;
            let bubble = Rect::from_min_max(pos2(r.left() + 10.0, y), pos2(right - n.size().x - 8.0, y));
            let g = Text::new(tr!("Popular⟦el comentario que más se repite⟧"))
                .push_styled(format!("\u{a0} {said}"), t.text, Bold)
                .size(13.0)
                .weight(Bold)
                .color(t.text_dim)
                .lines(2)
                .layout(&p, bubble.width() - 20.0);
            let bubble = Rect::from_min_size(bubble.min, vec2(bubble.width(), g.size().y + 14.0));
            p.rect_filled(bubble, 12.0, t.surface_hi);
            text::put(&p, pos2(bubble.left() + 10.0, bubble.center().y), Align2::LEFT_CENTER, g);
            text::put(&p, pos2(right, bubble.center().y), Align2::RIGHT_CENTER, n);
            y = bubble.bottom();
        }

        let input = Rect::from_min_max(pos2(r.left() + 12.0, r.bottom() - 56.0), pos2(r.right() - 12.0, r.bottom() - 12.0));
        let mut floor = input.top() - 6.0;
        for (n, name) in [(&self.chat.joined, "entró"), (&self.chat.act, "aviso")] {
            let Some(n) = n else { continue };
            let line = Rect::from_min_max(pos2(r.left() + 14.0, floor - 26.0), pos2(r.right() - 14.0, floor));
            floor = line.top();
            if notice(ui, line, n, name) {
                hit = Some(n.user.clone());
            }
        }
        let area = Rect::from_min_max(pos2(r.left() + 4.0, y + 4.0), pos2(r.right() - 4.0, floor - 4.0));
        let ready = cx.clients.live.chat_ready();
        if self.chat.rows.is_empty() {
            let said = if !self.error.is_empty() {
                &self.error
            } else if ready {
                tr!("Aún no hay comentarios")
            } else {
                tr!("Cargando el chat…")
            };
            let g = Text::new(said).size(13.0).color(t.text_mute).align(Align::Center).layout(&p, area.width() - 40.0);
            let waiting = self.error.is_empty() && !ready;
            let top = area.center().y - (g.size().y + if waiting { 36.0 } else { 0.0 }) / 2.0;
            if waiting {
                Spinner::new().size(26.0).paint(&p, pos2(area.center().x, top + 13.0));
            }
            p.galley(pos2(area.center().x, top + if waiting { 36.0 } else { 0.0 }), g, t.text_mute);
        } else {
            let (more, loading) = (self.history_more, self.history_loading);
            let touched = at(ui, area, |ui| {
                ui.set_clip_rect(area);
                self.chat.show(ui, area, more, loading, cx)
            });
            match touched {
                Some(Hit::User(u)) => hit = Some(u),
                Some(Hit::History) => {
                    self.history_loading = true;
                    self.chat.follow = false;
                    cx.clients.live.fetch_history();
                }
                None => {}
            }
            if !self.chat.follow {
                self.newest_button(ui, area);
            }
        }
        self.write(ui, input, ready, cx);
        if let Some(u) = hit {
            self.card.open(&u.uid, &u.username, &u.nickname, &u.avatar, cx);
        }
    }

    fn newest_button(&mut self, ui: &Ui, area: Rect) {
        let t = theme();
        let g = text::galley(ui.painter(), tr!("Ver lo más reciente"), text::font(12.0, SemiBold), t.text, f32::INFINITY, 1);
        let r = Align2::CENTER_BOTTOM.anchor_size(pos2(area.center().x, area.bottom() - 8.0), vec2(g.size().x + 40.0, 30.0));
        let m = touch_as(ui, r, "lo más reciente");
        paint::rect(ui.painter(), r, 15.0, t.surface_hi, Stroke::new(1.0, t.border));
        let x = r.center().x - (g.size().x + 20.0) / 2.0;
        Icon::new("chevron-down").size(14.0).color(t.text).paint(ui.painter(), pos2(x + 7.0, r.center().y));
        text::put(ui.painter(), pos2(x + 20.0, r.center().y), Align2::LEFT_CENTER, g);
        if m.clicked() {
            self.chat.go_to_end();
            ui.ctx().request_repaint();
        }
    }

    fn write(&mut self, ui: &mut Ui, r: Rect, ready: bool, cx: &AppCtx) {
        let t = theme();
        let bx = Rect::from_min_max(r.min, pos2(r.right() - 54.0, r.bottom()));
        let id = ui.unique_id().with("comentario");
        let on = ready && !self.ended;
        let back = ui.interact(bx, id.with("fondo"), Sense::click()).on_hover_cursor(CursorIcon::Text);
        let focused = ui.memory(|m| m.has_focus(id));
        paint::rect(ui.painter(), bx, 22.0, t.surface_hi, Stroke::new(1.0, if focused { t.border } else { Color32::TRANSPARENT }));
        let inner = Rect::from_min_max(pos2(bx.left() + 16.0, bx.center().y - 9.0), pos2(bx.right() - 42.0, bx.center().y + 9.0));
        let hint = if self.ended { tr!("El LIVE terminó") } else { tr!("Escribe algo…") };
        let e = components::type_in(ui, inner, components::field(&mut self.text, id, hint, 14.0).char_limit(150).interactive(on));
        if on && (back.clicked() || std::mem::take(&mut self.focus)) {
            e.request_focus();
        }
        if e.lost_focus() && ui.input(|i| i.key_pressed(Key::Enter)) {
            self.send(cx);
            e.request_focus();
        }
        let c = pos2(bx.right() - 23.0, bx.center().y);
        if self.sending {
            Spinner::new().size(18.0).paint(ui.painter(), c);
        } else {
            let color = if self.text.trim().is_empty() { t.text_mute } else { t.accent };
            Icon::new("send-solid").size(18.0).color(color).paint(ui.painter(), c);
            if touch_as(ui, Rect::from_center_size(c, vec2(30.0, 30.0)), "enviar").clicked() {
                self.send(cx);
            }
        }

        let c = pos2(r.right() - 22.0, r.center().y);
        let m = ui.interact(
            Rect::from_center_size(c, vec2(44.0, 44.0)),
            id.with("corazón"),
            if self.ended { Sense::hover() } else { Sense::click() },
        );
        let m = if self.ended { m } else { m.on_hover_cursor(CursorIcon::PointingHand) };
        let down = m.is_pointer_button_down_on();
        let fill = if down {
            t.accent_at(0.24)
        } else if m.hovered() && !self.ended {
            t.surface_hover
        } else {
            t.surface_hi
        };
        ui.painter().circle_filled(c, 22.0, fill);
        let k = anim::value(ui.ctx(), m.id.with("s"), if down { 0.85 } else { 1.0 }, 90, Ease::Linear);
        Icon::new("heart").size(22.0).filled(true).color(t.like).scale(k).paint(ui.painter(), c);
        if m.clicked() {
            self.like(ui.ctx().time());
        }
    }

    fn fake_gifts(&mut self, now: f64, cx: &AppCtx) {
        let Some((step, at)) = self.fake else { return };
        if now < at {
            cx.ctx.request_repaint_after(Duration::from_secs_f64(at - now));
            return;
        }
        self.fake = Some((step + 1, now + 0.7));
        let person =
            |id: &str, name: &str, user: &str| User { uid: id.into(), nickname: name.into(), username: user.into(), ..Default::default() };
        let gift = |id: &str, user: User, count, done| {
            let g = cx.clients.live.gift_info(id).unwrap_or_default();
            lk_live::ChatEvent {
                kind: ChatKind::Gift,
                combo: format!("{}:{id}:{}", user.uid, step / 14),
                user: LiveUser { user, ..Default::default() },
                gift: g.gift,
                image: g.image,
                count,
                done,
                ..Default::default()
            }
        };
        let n = step % 14;
        let mut events: Vec<lk_live::ChatEvent> = (0..self.flood)
            .map(|i| {
                let k = step * self.flood + i;
                let user = person(&k.to_string(), &format!("Persona {}", k % 300), "alguien");
                let text = if k % 6 == 0 {
                    "arriba ese LIVE".into()
                } else {
                    format!("Comentario {k} 😀 {}", "con más palabras ".repeat(k as usize % 5))
                };
                let kind = match k % 9 {
                    0 => ChatKind::Join,
                    4 => ChatKind::Like,
                    7 if k % 4 == 0 => ChatKind::Follow,
                    _ => ChatKind::Chat,
                };
                lk_live::ChatEvent { kind, text, user: LiveUser { user, ..Default::default() }, ..Default::default() }
            })
            .collect();
        if (1..=9).contains(&n) {
            events.push(gift("5655", person("1", "Ana", "ana"), n as i32, n == 9));
        }
        if n == 4 {
            events.push(gift("5586", person("2", "Leo con un nombre bastante largo", "leo"), 1, true));
        }
        self.arrived(events, now);
        cx.ctx.request_repaint();
    }

    fn arrived(&mut self, events: Vec<lk_live::ChatEvent>, now: f64) {
        for e in events.iter().filter(|e| e.kind == ChatKind::Gift) {
            self.banners.push(e, now);
        }
        self.chat.add(events, now, chrono::Utc::now().timestamp_millis());
    }
}

fn notice(ui: &Ui, r: Rect, n: &Notice, name: &str) -> bool {
    let t = theme();
    let k = ((ui.ctx().time() - n.since) / 0.18) as f32;
    if k < 1.0 {
        ui.ctx().request_repaint();
    }
    let known = !n.user.uid.is_empty() || !n.user.username.is_empty();
    let m = ui.interact(r, ui.unique_id().with(name), if known { Sense::click() } else { Sense::hover() });
    let m = if known { m.on_hover_cursor(CursorIcon::PointingHand) } else { m };
    let mut p = ui.painter().with_clip_rect(r);
    p.multiply_opacity(k.min(1.0));
    let y = r.center().y + 8.0 * (1.0 - Ease::OutCubic.at(k));
    let like = n.kind == ChatKind::Like;
    let icon = match n.kind {
        ChatKind::Like => "heart",
        ChatKind::Follow => "user-plus",
        ChatKind::Share => "share",
        _ => "log-in",
    };
    Icon::new(icon).size(14.0).filled(like).color(if like { t.accent } else { t.text_mute }).paint(&p, pos2(r.left() + 7.0, y));
    let color = if known && m.hovered() { t.text_dim } else { t.text_mute };
    text::elide(&p, pos2(r.left() + 22.0, y), Align2::LEFT_CENTER, &n.text(), text::font(13.0, Regular), color, r.width() - 22.0);
    m.clicked()
}

fn outlined(p: &Painter, at: Pos2, align: Align2, s: &str, font: FontId, edge: Color32, width: f32) -> Rect {
    let around = text::galley(p, s, font.clone(), edge, width, 1);
    for d in [vec2(-1.0, 0.0), vec2(1.0, 0.0), vec2(0.0, -1.0), vec2(0.0, 1.0)] {
        text::put(p, at + d, align, around.clone());
    }
    text::elide(p, at, align, s, font, Color32::WHITE, width)
}

impl Page for Room {
    fn active(&mut self, on: bool, cx: &mut AppCtx) {
        self.active = on;
        if on {
            if self.embedded && !self.done && !self.mine() {
                let rooms = std::mem::take(&mut self.rooms);
                self.open(rooms, self.index, cx);
            }
            return;
        }
        self.flush(true, cx);
        self.player = None;
        self.quality.close();
        self.menu.close();
        if !self.embedded {
            ON_TOP.take();
        }
        if !self.embedded && !self.done && !self.ended && cx.clients.api.has_session() {
            self.moved = true;
            cx.go(Go::LiveTab { room: Box::new(self.room.clone()), focus: false });
        }
    }

    fn event(&mut self, e: &Event, cx: &mut AppCtx) {
        self.card.event(e, cx);
        self.share.event(e, cx);
        if matches!(e, Event::Language) {
            cx.clients.live.language_changed();
        }
        let Event::Live(e) = e else { return };
        use lk_live::Event::*;
        let now = cx.ctx.time();
        match e {
            RoomEntered { room_id } if *room_id == self.room.id => {
                if crate::dev::hooks().testing {
                    println!("dev: entró a los {:.1} s", now - self.opened);
                }
                cx.clients.api.note_live_watched();
                self.guests.entered();
            }
            ChatEvents { room_id, events, history } if *room_id == self.room.id => {
                if *history {
                    self.chat.add_history(events.clone());
                } else {
                    self.arrived(events.clone(), now);
                }
            }
            HistoryDone { room_id, has_more } if *room_id == self.room.id => (self.history_loading, self.history_more) = (false, *has_more),
            ChatSent { room_id, result } if *room_id == self.room.id => {
                self.sending = false;
                match result {
                    Ok(e) => {
                        self.text.clear();
                        self.chat.go_to_end();
                        self.arrived(vec![(**e).clone()], now);
                    }
                    Err(e) => cx.toast(if e.is_empty() { tr!("No se pudo enviar el comentario") } else { e }, "alert"),
                }
            }
            ViewersReceived { room_id, users, .. } if *room_id == self.room.id => self.viewers.clone_from(users),
            RoomInfo { room_id, room } if *room_id == self.room.id => {
                if !room.title.is_empty() {
                    self.room.title.clone_from(&room.title);
                }
                if !room.owner.uid.is_empty() {
                    self.room.owner = room.owner.clone();
                }
                if self.room.streams.is_empty() && !room.streams.is_empty() {
                    self.room.streams.clone_from(&room.streams);
                    (self.room.stream, self.stream) = (room.stream, room.stream);
                }
            }
            RoomEnded { room_id } if *room_id == self.room.id && !self.ended => {
                if self.heading != 0 && now - self.opened < ARRIVING && self.rooms.len() > 1 {
                    self.skip_ended(cx);
                } else {
                    (self.ended, self.player) = (true, None);
                }
            }
            GuestsReceived { room_id, people } if *room_id == self.room.id => self.guests.received(people),
            GuestCoins { room_id, coins } if *room_id == self.room.id => self.guests.paid(coins),
            FeedReceived { key, rooms, .. } => self.more_rooms(key, rooms, cx),
            FeedError { .. } => self.waiting_more = false,
            RoomError { room_id, message } if *room_id == self.room.id => self.error.clone_from(message),
            _ => {}
        }
    }

    fn ui(&mut self, ui: &mut Ui, cx: &mut AppCtx) {
        let t = theme();
        let full = ui.max_rect();
        let now = ui.ctx().time();
        ui.painter().rect_filled(full, 0.0, t.bg);
        ui.interact(full, ui.unique_id().with("fondo"), Sense::click_and_drag());
        self.tick(now, cx);
        self.fake_gifts(now, cx);
        let w = (full.width() * 0.3).clamp(300.0, 380.0);
        let panel = Rect::from_min_max(pos2(full.right() - 12.0 - w, full.top() + 12.0), full.max - vec2(12.0, 12.0));
        let right = if self.theater { full.right() - 12.0 } else { panel.left() - 10.0 };
        self.stage(ui, Rect::from_min_max(full.min + vec2(12.0, 12.0), pos2(right, full.bottom() - 12.0)), cx);
        if !self.theater {
            self.panel(ui, panel, cx);
        }

        let busy = self.card.is_open() || self.share.is_open() || self.quality.is_open() || self.menu.is_open();
        let look = Now {
            streams: &self.room.streams,
            stream: self.stream.min(self.room.streams.len().saturating_sub(1)),
            horizontal: self.landscape() != (self.turn != 0),
            wide: self.theater,
        };
        if let Some(pick) = self.menu.show(ui.ctx(), &look) {
            self.picked(pick, now, cx);
        }
        let before = cx.going.len();
        self.card.show(ui.ctx(), cx);
        self.share.show(ui.ctx(), cx);
        if cx.going.len() > before && !self.embedded {
            self.close();
        }
        let escaped = components::escaped(ui, ui.unique_id().with("comentario"));
        if !busy {
            if cx.key(Key::Escape) || escaped {
                self.close();
            }
            if cx.key(Key::ArrowUp) {
                self.step(false, cx);
            }
            if cx.key(Key::ArrowDown) {
                self.step(true, cx);
            }
        }
    }

    fn done(&self) -> bool {
        self.done
    }

    fn dev(&mut self, act: &str, cx: &mut AppCtx) -> Option<u32> {
        match act {
            "gifts" => self.fake = Some((0, cx.ctx.time())),
            a if a.starts_with("flood:") => (self.fake, self.flood) = (Some((0, cx.ctx.time())), a[6..].parse().ok()?),
            a if a.starts_with("guest:") => {
                let u = self.guests.nth(a[6..].parse().ok()?)?;
                self.card.open(&u.uid, &u.username, &u.nickname, &u.avatar, cx);
                return Some(3000);
            }
            "quality" => {
                let again = lk_model::LiveStream { label: "720p".into(), ..self.room.streams.first()?.clone() };
                self.room.streams.push(again);
                self.quality.open(&cx.ctx);
            }
            "menu" => self.menu.open(&cx.ctx, pos2(500.0, 200.0)),
            "turn:h" | "turn:v" => self.turn_to(act == "turn:h"),
            "float" => self.float_away(cx),
            "resume" => back_to(&self.room.clone(), cx),
            "voice" => self.guests.pretend(),
            "theater" => self.theater = !self.theater,
            "user" => {
                let u = self.viewers.first()?.user.clone();
                self.card.open(&u.uid, &u.username, &u.nickname, &u.avatar, cx);
                return Some(3000);
            }
            _ => return None,
        }
        Some(1500)
    }
}

impl Drop for Room {
    fn drop(&mut self) {
        if !self.moved && !self.room.id.is_empty() && self.mine() {
            self.live.leave_room();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::pages::settings::tests::{context, draw};
    use lk_live::ChatEvent;
    use lk_model::LiveStream;

    fn room(id: &str) -> LiveRoom {
        let streams = ["origin", "hd"].map(|k| LiveStream { key: k.into(), label: k.into(), ..Default::default() }).to_vec();
        LiveRoom { id: id.into(), streams, stream: 1, ..Default::default() }
    }

    fn start(embedded: bool) -> (AppCtx, Room) {
        let ctx = egui::Context::default();
        let cx = AppCtx::offline(&ctx);
        cx.clients.live.set_anonymous(true);
        let mut r = Room::new(embedded, &cx);
        r.open(vec![room("1"), room("2")], 0, &cx);
        (cx, r)
    }

    #[test]
    fn pasar_de_sala_y_salir() {
        let (mut cx, mut r) = start(false);
        assert_eq!((cx.clients.live.room_id().as_str(), r.stream), ("1", 1));
        r.step(false, &cx);
        assert_eq!(r.index, 0);
        r.step(true, &cx);
        assert_eq!((r.index, cx.clients.live.room_id().as_str()), (1, "2"));
        r.close();
        r.active(false, &mut cx);
        assert!(cx.going.is_empty());
        drop(r);
        assert_eq!(cx.clients.live.room_id(), "");
    }

    #[test]
    fn orientacion_y_flotante() {
        let (mut cx, mut r) = start(true);
        r.natural = vec2(720.0, 1280.0);
        let ways = [true, true, true, false, true].map(|h| {
            r.turn_to(h);
            r.turn
        });
        assert_eq!(ways, [270, 90, 270, 0, 270]);
        r.float_away(&mut cx);
        let Some(Go::Floating(f)) = cx.going.pop() else { panic!() };
        assert_eq!((f.turn, f.aspect, f.room.as_ref().unwrap().id.as_str(), r.paused), (270, 1280.0 / 720.0, "1", true));
        back_to(f.room.as_ref().unwrap(), &mut cx);
        assert!(matches!(cx.going.pop(), Some(Go::LiveTab { focus: true, .. })));
        r.tick(9.0, &mut cx);
        assert!(!r.paused && r.reload_until > 9.0);
        r.step(true, &cx);
        assert_eq!(r.turn, 0);
    }

    #[test]
    fn la_lista_no_se_acaba() {
        let (mut cx, mut r) = start(false);
        r.feed = "gaming".into();
        let feed = |key: &str, ids: &[&str]| {
            let rooms = ids.iter().map(|i| room(i)).collect();
            Event::Live(lk_live::Event::FeedReceived { key: key.into(), rooms, max_time: "1".into(), has_more: true })
        };
        r.step(true, &cx);
        r.step(true, &cx);
        assert_eq!((r.index, r.waiting_more), (1, true));
        r.event(&feed("following", &["7"]), &mut cx);
        assert!(r.waiting_more);
        r.event(&feed("gaming", &["1"]), &mut cx);
        assert!(r.waiting_more && r.rooms.len() == 2);
        r.event(&feed("rec", &["2", "3"]), &mut cx);
        assert_eq!((r.room.id.as_str(), r.waiting_more, r.rooms.len()), ("3", false, 3));
    }

    #[test]
    fn las_terminadas_se_saltan() {
        let ended = |id: &str| Event::Live(lk_live::Event::RoomEnded { room_id: id.into() });
        let (mut cx, mut r) = start(false);
        r.rooms.push(room("3"));
        r.event(&ended("1"), &mut cx);
        assert!(r.ended && r.rooms.len() == 3);
        r.step(true, &cx);
        r.event(&ended("2"), &mut cx);
        assert_eq!((r.room.id.as_str(), r.rooms.len(), r.ended), ("3", 2, false));
        r.step(false, &cx);
        r.event(&ended("1"), &mut cx);
        assert_eq!((r.room.id.as_str(), r.rooms.len()), ("3", 1));
        let (mut cx, mut r) = start(false);
        r.feed = "rec".into();
        r.step(true, &cx);
        r.event(&ended("2"), &mut cx);
        assert!(r.ended && r.waiting_more && r.rooms.len() == 1);
    }

    #[test]
    fn solo_escucha_a_su_sala() {
        let (mut cx, mut r) = start(true);
        let chat = |id: &str| {
            let e = ChatEvent { kind: ChatKind::Chat, text: "hola".into(), ..Default::default() };
            Event::Live(lk_live::Event::ChatEvents { room_id: id.into(), events: vec![e], history: false })
        };
        r.event(&chat("9"), &mut cx);
        r.event(&chat("1"), &mut cx);
        assert_eq!(r.chat.rows.len(), 1);
        let info = LiveRoom { title: "Nuevo".into(), streams: vec![], ..Default::default() };
        r.event(&Event::Live(lk_live::Event::RoomInfo { room_id: "1".into(), room: Box::new(info) }), &mut cx);
        assert_eq!((r.room.title.as_str(), r.room.streams.len()), ("Nuevo", 2));
        r.event(&Event::Live(lk_live::Event::RoomEnded { room_id: "1".into() }), &mut cx);
        assert!(r.ended);
    }

    #[test]
    fn al_pasar_de_sala_se_puede_escribir() {
        let (mut cx, mut r) = start(false);
        (r.text, r.sending) = ("hola".into(), true);
        r.step(true, &cx);
        r.event(&Event::Live(lk_live::Event::ChatSent { room_id: "1".into(), result: Err("no".into()) }), &mut cx);
        assert!(!r.sending);
    }

    #[test]
    fn otra_pestana_se_queda_con_la_sala() {
        let (mut cx, mut r) = start(true);
        r.active(false, &mut cx);
        cx.clients.live.enter_room("7", None, Duration::ZERO);
        r.active(true, &mut cx);
        assert_eq!(cx.clients.live.room_id(), "1");
        cx.clients.live.enter_room("7", None, Duration::ZERO);
        drop(r);
        assert_eq!(cx.clients.live.room_id(), "7");
    }

    #[test]
    fn los_corazones_salen_de_quince_en_quince() {
        let (cx, mut r) = start(true);
        (0..40).for_each(|_| r.like(5.0));
        assert_eq!(r.likes_at, Some(6.0));
        r.flush(false, &cx);
        assert_eq!((r.likes, r.likes_at.is_some()), (25, true));
        r.flush(false, &cx);
        r.flush(false, &cx);
        assert_eq!((r.likes, r.likes_at), (0, None));
    }

    #[test]
    fn se_dibuja_con_todo() {
        let mut cx = context();
        cx.clients.live.set_anonymous(true);
        let mut r = Room::new(true, &cx);
        let owner = User { username: "ana".into(), nickname: "Ana".into(), ..Default::default() };
        r.open(vec![LiveRoom { title: "Un título".into(), owner, ..room("1") }, room("2")], 0, &cx);
        r.active(true, &mut cx);
        let words = draw(&mut r, &mut cx, 2);
        assert!(words.contains(&"Cargando el chat…".to_owned()) && words.contains(&"Un título".to_owned()), "{words:?}");
        let kinds = [
            ChatKind::Chat,
            ChatKind::Gift,
            ChatKind::Emote,
            ChatKind::Follow,
            ChatKind::Share,
            ChatKind::Like,
            ChatKind::System,
            ChatKind::Join,
        ];
        let user = User { username: "leo".into(), nickname: "Leo".into(), ..Default::default() };
        let events = kinds.map(|kind| ChatEvent {
            kind,
            text: "texto".into(),
            count: 3,
            user: LiveUser { user: user.clone(), ..Default::default() },
            ..Default::default()
        });
        r.event(&Event::Live(lk_live::Event::ChatEvents { room_id: "1".into(), events: events.to_vec(), history: false }), &mut cx);
        r.viewers = (1..6).map(|rank| LiveUser { rank, user: user.clone(), ..Default::default() }).collect();
        (0..5).for_each(|_| r.like(cx.ctx.time()));
        let words = draw(&mut r, &mut cx, 3);
        for w in ["Leo le dio 3 me gusta al LIVE", "Leo se ha unido", "envió un regalo", "x 3", "Ver comentarios anteriores"] {
            assert!(words.iter().any(|x| x == w), "{w}: {words:?}");
        }
        r.chat.add((0..200).map(|i| ChatEvent { text: format!("n{i}"), ..events[0].clone() }).collect(), 1.0, 1);
        draw(&mut r, &mut cx, 2);
        assert!(r.chat.follow);
        r.theater = true;
        assert!(!draw(&mut r, &mut cx, 2).contains(&"Espectadores".to_owned()));
        r.event(&Event::Live(lk_live::Event::RoomEnded { room_id: "1".into() }), &mut cx);
        assert!(draw(&mut r, &mut cx, 2).contains(&"El LIVE terminó".to_owned()));
    }

    #[test]
    fn el_mensaje_enviado() {
        let (mut cx, mut r) = start(true);
        (r.text, r.sending, r.chat.follow) = ("hola".into(), true, false);
        let sent = |result| Event::Live(lk_live::Event::ChatSent { room_id: "1".into(), result });
        r.event(&sent(Err(String::new())), &mut cx);
        assert_eq!(
            (r.text.as_str(), r.sending, cx.toast.as_ref().unwrap().text.as_str()),
            ("hola", false, "No se pudo enviar el comentario")
        );
        let mine = ChatEvent { kind: ChatKind::Chat, text: "hola".into(), mine: true, ..Default::default() };
        r.event(&sent(Ok(Box::new(mine))), &mut cx);
        assert!(r.text.is_empty() && r.chat.follow && r.chat.rows.len() == 1);
    }
}
