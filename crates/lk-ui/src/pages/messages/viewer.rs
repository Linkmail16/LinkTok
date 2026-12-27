use super::chat::sender_name;
use super::kit::{MenuLook, menu_rows, menu_width};
use super::model::or;
use super::row::Sound;
use super::{photo_urls, when};
use crate::app::AppCtx;
use crate::clients::Event;
use crate::components::{Avatar, IconButton, Popup, ProgressSpinner, Side, Spinner, at, touch_as};
use crate::decode::Fit;
use crate::icons::Icon;
use crate::images::Img;
use crate::paint;
use crate::player::{Input, Options, Player};
use crate::shared::{FeedAction, VideoFeed};
use crate::state::format_time;
use crate::text::{self, Regular, SemiBold};
use crate::theme::{argb, rgb, theme};
use egui::{Align2, Color32, CursorIcon, Key, Modifiers, Rect, Response, Sense, Ui, Vec2, pos2, vec2};
use lk_dm::{Conversation, Kind, Media, Message, url_key};
use lk_lang::tr;
use lk_model::{Item, Video};
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::time::Duration;

fn loudness(v: f32) -> f32 {
    if crate::dev::hooks().testing { 0.0 } else { v }
}

fn round(ui: &Ui, center: egui::Pos2, icon: &str, size: f32) -> bool {
    let r = touch_as(ui, Rect::from_center_size(center, Vec2::splat(40.0)), icon);
    ui.painter().circle_filled(center, 20.0, argb(0x33ffffff));
    Icon::new(icon).size(size).color(Color32::WHITE).paint(ui.painter(), center);
    r.clicked()
}

fn backdrop(ui: &Ui, r: Rect) -> bool {
    let hit = ui.interact(r, ui.unique_id().with("fondo"), Sense::click_and_drag());
    ui.painter().rect_filled(r, 0.0, argb(0xf0000000));
    hit.clicked() || ui.input_mut(|i| i.consume_key(Modifiers::NONE, Key::Escape))
}

#[derive(Default)]
struct SaveMenu(Popup);
impl SaveMenu {
    fn show(&mut self, ui: &Ui, r: Rect, label: &'static str) -> (bool, bool) {
        let was = self.0.is_open();
        let clicked = ui.input(|i| i.pointer.secondary_clicked().then(|| i.pointer.interact_pos()).flatten());
        if let Some(at) = clicked.filter(|p| r.contains(*p)) {
            self.0.open_at(ui.ctx(), at);
        }
        let items = [((), "download", label, false)];
        self.0.width(menu_width(ui.ctx(), &items, 200.0));
        let save = self.0.show(ui.ctx(), Rect::NOTHING, Side::Point, |ui| menu_rows(ui, MenuLook::message(), &items)).flatten().is_some();
        if save {
            self.0.close();
        }
        (was, save)
    }
}

#[derive(Default)]
pub struct PhotoViewer {
    url: String,
    thumb: String,
    media: Media,
    open: bool,
    mine: bool,
    menu: SaveMenu,
}

impl PhotoViewer {
    pub fn open(&mut self, m: &Media, local: Option<&Path>, ctx: &egui::Context) {
        let (url, thumb) = photo_urls(m);
        let mine = url.is_empty() && thumb.is_empty();
        let thumb = local.map_or(thumb, crate::images::local);
        *self = Self { url: if mine { thumb.clone() } else { url }, thumb, media: m.clone(), open: true, mine, ..Default::default() };
        ctx.request_repaint();
    }

    pub fn is_open(&self) -> bool {
        self.open
    }

    pub fn ui(&mut self, ui: &mut Ui, r: Rect, cx: &AppCtx) {
        let (busy, mut save) = if self.mine { (false, false) } else { self.menu.show(ui, r, tr!("Guardar foto")) };
        let mut shut = backdrop(ui, r) && !busy;
        let area = r.shrink(40.0);
        let fit = |i: &crate::images::Ready| {
            let k = (area.width() / i.natural.x).min(area.height() / i.natural.y);
            paint::image(
                ui.painter(),
                Rect::from_center_size(area.center(), i.natural * k),
                0.0,
                i.texture.id(),
                i.texture.size_vec2(),
                Color32::WHITE,
            );
        };
        let full = cx.images.get(&self.url, Fit::Full);
        match &full {
            Img::Ready(i) => fit(i),
            _ => {
                if let Img::Ready(i) = cx.images.cover(&self.thumb, vec2(240.0, 320.0)) {
                    fit(&i);
                }
            }
        }
        let (url, key) = super::model::full(&self.media);
        let done = if self.mine { None } else { u32::try_from(cx.clients.dm.transfers().value(url_key(url))).ok() };
        if matches!(full, Img::Loading) || done.is_some() {
            ProgressSpinner::new(done).size(58.0).paint(ui.painter(), r.center());
        }
        shut |= round(ui, pos2(r.right() - 38.0, r.top() + 38.0), "x", 20.0);
        save |= !self.mine && round(ui, pos2(r.right() - 88.0, r.top() + 38.0), "download", 18.0);
        if save {
            cx.clients.dm.save_photo(url, key, &cx.media.downloads_dir());
        }
        self.open &= !shut;
    }
}

#[derive(Default)]
pub struct ClipViewer {
    id: String,
    conv_id: String,
    m: Message,
    local: Option<PathBuf>,
    player: Option<Player>,
    error: String,
    open: bool,
    menu: SaveMenu,
}

pub fn save_clip(conv_id: &str, m: &Message, local: Option<&Path>, cx: &mut AppCtx) {
    cx.toast(tr!("Guardando el video…"), "download");
    cx.clients.dm.save_clip(conv_id, or(&m.id, &m.client_id), &m.media.url, m.index, local, &cx.media.downloads_dir());
}

impl ClipViewer {
    pub fn open(&mut self, conv_id: &str, m: &Message, local: Option<PathBuf>, cx: &AppCtx) {
        *self = Self { id: or(&m.id, &m.client_id).into(), conv_id: conv_id.into(), m: m.clone(), local, open: true, ..Default::default() };
        match self.local.clone() {
            Some(f) => self.play(f, cx),
            None => cx.clients.dm.fetch_clip(conv_id, &m.id, &m.media.url, m.index),
        }
        cx.ctx.request_repaint();
    }

    pub fn is_open(&self) -> bool {
        self.open
    }

    fn play(&mut self, file: PathBuf, cx: &AppCtx) {
        self.player = Some(cx.media.player(Input::File(file), Options { loops: true, volume: loudness(1.0), ..Default::default() }));
    }

    pub fn ready(&mut self, id: &str, file: &Path, error: &str, cx: &AppCtx) {
        if !self.open || id != self.id {
            return;
        }
        self.error = error.into();
        if error.is_empty() {
            self.play(file.into(), cx);
        }
    }

    pub fn ui(&mut self, ui: &mut Ui, r: Rect, cx: &mut AppCtx) {
        let mine = self.id.is_empty();
        let (busy, mut save) = if mine { (false, false) } else { self.menu.show(ui, r, tr!("Guardar video")) };
        let mut shut = backdrop(ui, r) && !busy;
        let mut toggle = ui.input_mut(|i| i.consume_key(Modifiers::NONE, Key::Space));
        if let Some(p) = &self.player {
            let area = Rect::from_min_max(r.min + vec2(40.0, 40.0), r.max - vec2(40.0, 80.0));
            toggle |= ui.interact(area, ui.unique_id().with("video"), Sense::click()).clicked();
            p.paint(ui.painter(), area, 0.0);
            if p.error().is_some() {
                self.error = "play".into();
            }
            if p.duration() > 0 {
                let row = Rect::from_min_max(pos2(r.left(), r.bottom() - 60.0), r.max);
                toggle |= crate::mirror::island(ui, row, |ui| controls(ui, r, p));
            }
            if toggle {
                if p.playing() { p.pause() } else { p.play() }
            }
        } else if self.error.is_empty() {
            let done = u32::try_from(cx.clients.dm.transfers().value(&self.id)).ok();
            ProgressSpinner::new(done).size(58.0).paint(ui.painter(), r.center());
        }
        if !self.error.is_empty() {
            let s = tr!("No se pudo cargar el video. Cierra e inténtalo de nuevo.");
            super::kit::put_centered(
                ui.painter(),
                r.center() - vec2(0.0, 9.0),
                s,
                text::font(14.0, Regular),
                rgb(0xc7c7cc),
                r.width() - 60.0,
                4,
                1.0,
            );
        }
        shut |= round(ui, pos2(r.right() - 38.0, r.top() + 38.0), "x", 20.0);
        save |= !mine && round(ui, pos2(r.right() - 88.0, r.top() + 38.0), "download", 18.0);
        if save {
            save_clip(&self.conv_id, &self.m, self.local.as_deref(), cx);
        }
        if shut {
            *self = Self::default();
        }
    }
}

fn controls(ui: &Ui, r: Rect, p: &Player) -> bool {
    let (now, all) = (p.position(), p.duration());
    let time = format!("{} / {}", format_time(now as f64 / 1000.0), format_time(all as f64 / 1000.0));
    let text_w = text::width(ui.painter(), &time, text::font(13.0, Regular));
    let bar_w = (r.width() - 220.0).min(420.0);
    let y = r.bottom() - 26.0 - 11.0;
    let mut x = r.center().x - (22.0 + 14.0 + bar_w + 14.0 + text_w) / 2.0;
    let icon = pos2(x + 11.0, y);
    let hit = touch_as(ui, Rect::from_center_size(icon, Vec2::splat(38.0)), "pausa");
    Icon::new(if p.playing() { "pause" } else { "play" }).size(22.0).color(Color32::WHITE).paint(ui.painter(), icon);
    x += 36.0;
    let bar = Rect::from_center_size(pos2(x + bar_w / 2.0, y), vec2(bar_w, 14.0));
    let drag: Response = ui
        .interact(bar.expand2(vec2(0.0, 6.0)), ui.unique_id().with("barra"), Sense::click_and_drag())
        .on_hover_cursor(CursorIcon::PointingHand);
    let mut k = (now as f32 / all as f32).clamp(0.0, 1.0);
    if let Some(at) = drag.interact_pointer_pos() {
        k = ((at.x - bar.left() - 7.0) / (bar_w - 14.0)).clamp(0.0, 1.0);
        p.seek((f64::from(k) * all as f64) as i64);
    }
    let line = Rect::from_center_size(bar.center(), vec2(bar_w, 4.0));
    ui.painter().rect_filled(line, 2.0, argb(0x4dffffff));
    ui.painter().rect_filled(line.with_max_x(line.left() + bar_w * k), 2.0, theme().accent);
    ui.painter().circle_filled(pos2(bar.left() + 7.0 + (bar_w - 14.0) * k, y), 7.0, Color32::WHITE);
    text::draw(ui.painter(), pos2(bar.right() + 14.0, y), Align2::LEFT_CENTER, &time, text::font(13.0, Regular), Color32::WHITE);
    hit.clicked()
}

#[derive(Clone, Debug, Default, PartialEq)]
struct Sent {
    id: String,
    name: String,
    avatar: String,
    mine: bool,
    time: i64,
    m: Box<Message>,
}

const NAV: f32 = 76.0;
const GONE: &str = "gone";
const SEEK_PAGES: u32 = 10;

#[derive(Default)]
pub struct SharedVideos {
    open: bool,
    feed: VideoFeed,
    items: Vec<Sent>,
    asked: HashSet<String>,
    errors: HashMap<String, String>,
    shared: bool,
    at: Option<usize>,
    seeking: bool,
    pages: u32,
    no_more: Option<f64>,
}

fn collect(list: &[&Message], have: &[Sent], conv: &Conversation, me: &str) -> (Vec<Sent>, Vec<Item>) {
    let mut seen: HashSet<&str> = have.iter().map(|s| s.id.as_str()).collect();
    let mut list = list.to_vec();
    list.sort_by_key(|m| m.time);
    let mut out = (Vec::new(), Vec::new());
    for m in list {
        if !matches!(m.kind, Kind::Video | Kind::Photo | Kind::Comment) || m.video_id.is_empty() || !seen.insert(&m.video_id) {
            continue;
        }
        let avatar = if m.mine { me } else { or(&m.sender_avatar, &conv.avatar) };
        out.0.push(Sent {
            id: m.video_id.clone(),
            name: sender_name(m, conv),
            avatar: avatar.into(),
            mine: m.mine,
            time: m.time,
            m: Box::new(m.clone()),
        });
        let desc = if m.kind == Kind::Comment { String::new() } else { m.title.clone() };
        out.1.push(Item {
            id: m.video_id.clone(),
            desc,
            video: Video { cover: m.cover.clone(), ..Default::default() },
            ..Default::default()
        });
    }
    out
}

impl SharedVideos {
    pub fn is_open(&self) -> bool {
        self.open
    }

    pub fn open(&mut self, id: &str, list: &[&Message], shared: bool, conv: &Conversation, cx: &mut AppCtx) {
        if id.is_empty() {
            return;
        }
        let me = cx.me.as_ref().map(|m| m.avatar.clone()).unwrap_or_default();
        let (items, videos) = collect(list, &[], conv, &me);
        if items.is_empty() {
            return;
        }
        let start = items.iter().position(|s| s.id == id).unwrap_or(0);
        *self = Self { open: true, items, shared, ..Default::default() };
        self.feed.model.append_videos(videos, "0", false);
        self.feed.jump_to(start);
        self.feed.active(true, cx);
        self.arrive(start, cx);
    }

    pub fn current(&self) -> Option<(&Message, &str)> {
        let s = self.items.get(self.feed.index()).filter(|_| self.open)?;
        Some((&s.m, if s.mine { "" } else { &s.name }))
    }

    pub fn wants_older(&self) -> bool {
        self.open && self.at.is_some_and(|i| i <= 1)
    }

    pub fn active(&mut self, on: bool, cx: &mut AppCtx) {
        if self.open {
            self.feed.active(on, cx);
        }
    }

    pub fn close(&mut self, cx: &mut AppCtx) {
        self.feed.active(false, cx);
        *self = Self::default();
    }

    fn arrive(&mut self, i: usize, cx: &AppCtx) {
        self.at = Some(i);
        for i in [Some(i), Some(i + 1), i.checked_sub(1), Some(i + 2)].into_iter().flatten() {
            if let Some(s) = self.items.get(i)
                && self.asked.insert(s.id.clone())
            {
                cx.clients.api.fetch_item_detail(&s.id);
            }
        }
    }

    pub fn event(&mut self, e: &Event, cx: &mut AppCtx) {
        if !self.open {
            return;
        }
        match e {
            Event::Api(lk_api::Event::ItemDetailReceived { item_id, item }) if self.asked.contains(item_id) => {
                self.errors.remove(item_id);
                self.feed.model.update_video(item_id, (**item).clone());
            }
            Event::Api(lk_api::Event::ItemDetailError { item_id, message }) if self.asked.contains(item_id) => {
                let gone = message == tr!("Video no disponible");
                self.errors.insert(item_id.clone(), if gone { GONE.into() } else { message.clone() });
            }
            Event::Recovered => {
                let again: Vec<String> = self.errors.iter().filter(|(_, e)| *e != GONE).map(|(id, _)| id.clone()).collect();
                again.iter().for_each(|id| self.retry(id, cx));
            }
            _ => {}
        }
        self.feed.event(e, cx);
    }

    fn retry(&mut self, id: &str, cx: &AppCtx) {
        self.errors.remove(id);
        cx.clients.api.fetch_item_detail(id);
    }

    pub fn seek(&mut self, has_more: bool, cx: &AppCtx) -> bool {
        if !self.open || self.seeking || self.shared {
            return false;
        }
        if !has_more {
            self.no_more = Some(cx.ctx.time() + 2.5);
            return false;
        }
        (self.seeking, self.pages) = (true, 0);
        true
    }

    pub fn seeking(&self) -> bool {
        self.open && self.seeking
    }

    pub fn stop_seeking(&mut self) {
        self.seeking = false;
    }

    pub fn older(&mut self, messages: &[Message], has_more: bool, conv: &Conversation, cx: &AppCtx) -> bool {
        if !self.open || !self.seeking {
            return false;
        }
        let me = cx.me.as_ref().map(|m| m.avatar.clone()).unwrap_or_default();
        let (mut items, videos) = collect(&messages.iter().collect::<Vec<_>>(), &self.items, conv, &me);
        if !items.is_empty() {
            let n = items.len();
            let at = self.feed.index() + n;
            self.feed.model.prepend_videos(videos);
            items.append(&mut self.items);
            self.items = items;
            self.seeking = false;
            self.feed.jump_to(at);
            self.arrive(n - 1, cx);
            self.at = Some(at);
            return false;
        }
        self.pages += 1;
        if has_more && self.pages < SEEK_PAGES {
            return true;
        }
        self.seeking = false;
        if !has_more {
            self.no_more = Some(cx.ctx.time() + 2.5);
        }
        false
    }

    pub fn show(&mut self, ui: &mut Ui, _conv: &Conversation, cx: &mut AppCtx) -> bool {
        let r = ui.max_rect();
        ui.painter().rect_filled(r, 0.0, theme().bg);
        let mut seek = false;
        for a in self.feed.show(ui, cx) {
            match a {
                FeedAction::NearStart => seek = true,
                FeedAction::Saved { id, saved } => self.feed.model.set_saved(&id, saved),
                _ => {}
            }
        }
        let i = self.feed.index();
        if self.at != Some(i) {
            self.arrive(i, cx);
        }
        let back = Rect::from_min_size(r.min + vec2(20.0, 20.0), Vec2::splat(44.0));
        if at(ui, back, |ui| ui.add(IconButton::new("arrow-left").size(44.0))).clicked() || cx.key(Key::Escape) {
            self.close(cx);
            return false;
        }
        let Some(s) = self.items.get(i) else { return seek };
        let (t, p) = (theme(), ui.painter().clone());
        let mid = r.center().x - NAV / 2.0;

        let who = if s.mine { tr!("Lo enviaste tú").to_owned() } else { tr!("Enviado por %1", s.name) };
        let sub = format!("{}  ·  {}/{}", when::long(s.time), i + 1, self.items.len());
        let who = text::galley(&p, &who, text::font(13.0, SemiBold), Color32::WHITE, 360.0, 1);
        let sub = text::galley(&p, &sub, text::font(11.0, Regular), argb(0xccffffff), 360.0, 1);
        let w = 30.0 + 10.0 + who.size().x.max(sub.size().x) + 24.0;
        let b = Rect::from_min_size(pos2(mid - w / 2.0, r.top() + 20.0), vec2(w, 44.0));
        p.rect_filled(b, 22.0, t.glass_dark);
        Avatar::new(&s.avatar).size(30.0).paint(&p, pos2(b.left() + 27.0, b.center().y), cx);
        let top = b.center().y - (who.size().y + sub.size().y) / 2.0;
        let y = text::put(&p, pos2(b.left() + 52.0, top), Align2::LEFT_TOP, who).bottom();
        text::put(&p, pos2(b.left() + 52.0, y), Align2::LEFT_TOP, sub);

        let now = ui.ctx().time();
        if self.no_more.is_some_and(|at| now >= at) {
            self.no_more = None;
        }
        if i == 0 && (self.seeking || self.no_more.is_some()) {
            let s = if self.seeking { tr!("Buscando videos más antiguos…") } else { tr!("No hay videos más antiguos en este chat") };
            let g = text::galley(&p, s, text::font(12.0, Regular), Color32::WHITE, 400.0, 1);
            let lead = if self.seeking { 24.0 } else { 0.0 };
            let w = g.size().x + lead + 28.0;
            let b = Rect::from_min_size(pos2(mid - w / 2.0, r.top() + 74.0), vec2(w, 34.0));
            p.rect_filled(b, 17.0, t.glass_dark);
            if self.seeking {
                Spinner::new().size(16.0).color(Color32::WHITE).paint(&p, pos2(b.left() + 22.0, b.center().y));
            }
            text::put(&p, pos2(b.left() + 14.0 + lead, b.center().y), Align2::LEFT_CENTER, g);
            if let Some(at) = self.no_more {
                ui.ctx().request_repaint_after(Duration::from_secs_f64((at - now).max(0.0)));
            }
        }
        if let Some(e) = self.errors.get(&s.id) {
            let said = if e == GONE { tr!("Video no disponible").into() } else { tr!("No se pudo cargar: %1", e) };
            let g = text::galley(&p, &said, text::font(13.0, Regular), Color32::WHITE, r.width() - 160.0, 1);
            let b = Rect::from_center_size(pos2(mid, r.center().y), vec2(g.size().x + 40.0, 44.0));
            p.rect_filled(b, 22.0, t.glass_dark);
            text::put(&p, b.center(), Align2::CENTER_CENTER, g);
            if e != GONE {
                let g = text::galley(&p, tr!("Reintentar"), text::font(13.0, SemiBold), Color32::WHITE, 200.0, 1);
                let b = Rect::from_center_size(pos2(mid, b.bottom() + 28.0), vec2(g.size().x + 32.0, 36.0));
                let m = touch_as(ui, b, "reintentar");
                p.rect_filled(b, 18.0, if m.hovered() { t.accent_hover } else { t.accent });
                text::put(&p, b.center(), Align2::CENTER_CENTER, g);
                if m.clicked() {
                    let id = s.id.clone();
                    self.retry(&id, cx);
                }
            }
        }
        seek
    }
}

#[derive(Default)]
pub struct Listener {
    id: String,
    loading: bool,
    urls: HashMap<String, String>,
    player: Option<Player>,
    volume: f32,
}

impl Listener {
    pub fn state(&self) -> Sound<'_> {
        Sound { id: &self.id, loading: self.loading, playing: self.player.as_ref().is_some_and(|p| p.playing()) }
    }

    pub fn toggle(&mut self, id: &str, cx: &AppCtx) {
        if self.id == id && !self.loading {
            if let Some(p) = &self.player {
                if p.playing() { p.pause() } else { p.play() }
            }
            return;
        }
        self.player = None;
        self.id = id.into();
        match self.urls.get(id).cloned() {
            Some(url) => self.play(url, cx),
            None => {
                self.loading = true;
                cx.clients.api.fetch_music(id);
            }
        }
    }

    fn play(&mut self, url: String, cx: &AppCtx) {
        self.volume = loudness(cx.state.output_volume());
        self.player = Some(cx.media.player(Input::Url(url), Options { volume: self.volume, ..Default::default() }));
    }

    pub fn pause(&self) {
        if let Some(p) = &self.player {
            p.pause();
        }
    }

    fn stop(&mut self) {
        (self.player, self.loading) = (None, false);
        self.id.clear();
    }

    pub fn tick(&mut self, cx: &AppCtx) {
        let Some(p) = &self.player else { return };
        let v = loudness(cx.state.output_volume());
        if v != self.volume {
            self.volume = v;
            p.set_volume(v);
        }
        if p.ended() {
            self.stop();
        }
    }

    pub fn event(&mut self, e: &Event, cx: &mut AppCtx) {
        match e {
            Event::Api(lk_api::Event::MusicReceived { music_id, music }) if self.loading && *music_id == self.id => {
                self.loading = false;
                if music.play_url.is_empty() {
                    cx.toast(tr!("Este sonido no se puede escuchar aquí"), "alert");
                    return self.stop();
                }
                self.urls.insert(music_id.clone(), music.play_url.clone());
                self.play(music.play_url.clone(), cx);
            }
            Event::Api(lk_api::Event::MusicError { music_id, message }) if !self.id.is_empty() && *music_id == self.id => {
                self.stop();
                cx.toast(if message.is_empty() { tr!("No se pudo cargar el sonido") } else { message }, "alert");
            }
            _ => {}
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn video(id: &str, time: i64, mine: bool) -> Message {
        Message { kind: Kind::Video, video_id: id.into(), time, mine, sender_name: "Ana".into(), title: id.into(), ..Default::default() }
    }

    #[test]
    fn videos_en_orden_y_sin_repetir() {
        let conv = Conversation { name: "Ana".into(), avatar: "foto".into(), ..Default::default() };
        let text = Message { video_id: "x".into(), ..Default::default() };
        let all = [video("c", 30, false), text, video("a", 10, true), video("c", 5, false), video("b", 20, false)];
        let (items, videos) = collect(&all.iter().collect::<Vec<_>>(), &[], &conv, "yo");
        assert_eq!(
            items.iter().map(|i| (i.id.as_str(), i.name.as_str(), i.avatar.as_str())).collect::<Vec<_>>(),
            [("c", "Ana", "foto"), ("a", "", "yo"), ("b", "Ana", "foto")]
        );
        assert_eq!(videos[2].desc, "b");
        assert!(collect(&[&all[0]], &items, &conv, "").0.is_empty());
    }

    #[test]
    fn busca_mas_antiguos_y_se_queda_en_el_mismo() {
        let ctx = egui::Context::default();
        let mut cx = AppCtx::offline(&ctx);
        let conv = Conversation::default();
        let mut v = SharedVideos::default();
        let now = [video("b", 20, false), video("c", 30, false)];
        v.open("c", &now.iter().collect::<Vec<_>>(), false, &conv, &mut cx);
        assert_eq!((v.feed.index(), v.wants_older()), (1, true));
        assert!(v.seek(true, &cx) && !v.seek(true, &cx));
        assert!(v.older(&[Message::default()], true, &conv, &cx), "sin videos: otra página");
        assert!(!v.older(&[video("a", 10, false)], true, &conv, &cx));
        assert_eq!((v.feed.index(), v.items.len(), v.feed.item().map(|i| i.id.as_str())), (2, 3, Some("c")));
        assert!(!v.seek(false, &cx) && v.no_more.is_some());
    }
}
