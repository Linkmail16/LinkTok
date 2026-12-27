use crate::anim::{self, Ease};
use crate::app::{AppCtx, Go, Page};
use crate::clients::Event;
use crate::components::{Avatar, LkButton, Spinner, at, touch_as};
use crate::icons::Icon;
use crate::images::Img;
use crate::paint;
use crate::player::{Input, Options, Player};
use crate::text::{self, Bold, Regular, SemiBold, Text};
use crate::theme::{argb, rgb, theme};
use egui::{Align2, Color32, Pos2, Rect, ScrollArea, Sense, Stroke, Ui, Vec2, pos2, vec2};
use lk_lang::{key, tr};
use lk_live::Category;
use lk_model::LiveRoom;
use std::cell::RefCell;
use std::collections::{HashMap, HashSet};

mod backdrop;
mod card;
mod turned;
pub(crate) use backdrop::Backdrop;
pub(crate) use card::{Peek, live_card, live_card_height};
pub(crate) use turned::{paint_turned, turned_rect, turned_size};

thread_local! {
    static OPENED: RefCell<(String, String)> = RefCell::default();
    static WANTED: RefCell<Vec<String>> = RefCell::default();
}

pub(crate) fn feed_of(room: &str) -> String {
    OPENED.with_borrow(|(id, key)| if id == room { key.clone() } else { String::new() })
}

pub(crate) fn ask_more(key: &str, cx: &AppCtx) {
    WANTED.with_borrow_mut(|w| w.push(key.into()));
    cx.ctx.request_repaint();
}

#[derive(Clone, Debug)]
struct Tab {
    key: String,
    name: Name,
    channel: i32,
    from: &'static str,
    tag: String,
}

#[derive(Clone, Debug)]
enum Name {
    Ours(&'static str),
    Theirs(String),
}

impl Tab {
    fn title(&self) -> &str {
        match &self.name {
            Name::Ours(key) => lk_lang::text(key),
            Name::Theirs(name) => name,
        }
    }
}

const BASE: usize = 4;
const GAMING: usize = 2;
const LIFESTYLE: usize = 3;
fn base_tabs() -> Vec<Tab> {
    let tab = |key: &str, name, channel, from, tag: &str| Tab { key: key.into(), name: Name::Ours(name), channel, from, tag: tag.into() };
    vec![
        tab("rec", key!("Para ti"), 87, "live_mt_pc_web_rec_tab_refresh", ""),
        tab("following", key!("Siguiendo"), 88, "live_mt_pc_web_follow_tab_refresh", ""),
        tab("gaming", key!("Gaming"), 1_111_006, "pc_web_game_feed_refresh", ""),
        tab("lifestyle", key!("Estilo de vida"), 87, "live_mt_pc_web_rec_tab_refresh", "lifestyle"),
    ]
}

struct Feed {
    rooms: Vec<LiveRoom>,
    max_time: String,
    more: bool,
    loading: bool,
    error: String,
}

impl Default for Feed {
    fn default() -> Self {
        Self { rooms: Vec::new(), max_time: "0".into(), more: true, loading: false, error: String::new() }
    }
}

#[derive(Default)]
struct Strip {
    target: f32,
    max: f32,
}

impl Strip {
    fn offset(&mut self, ui: &Ui, r: Rect, name: &str, content: f32) -> f32 {
        self.max = (content - r.width()).max(0.0);
        if ui.rect_contains_pointer(r) {
            let dy = ui.input_mut(|i| std::mem::replace(&mut i.smooth_scroll_delta, Vec2::ZERO).y);
            self.target -= dy / 144.0 * 307.0;
        }
        self.target = self.target.clamp(0.0, self.max);
        anim::value(ui.ctx(), ui.unique_id().with(name), self.target, 640, Ease::OutQuad)
    }

    fn at_end(&self) -> bool {
        self.target >= self.max - 1.0
    }

    fn reveal(&mut self, x: f32, w: f32, view: f32) {
        self.target = self.target.min(x).max(x + w - view);
    }
}

struct Live {
    tabs: Vec<Tab>,
    current: usize,
    feeds: HashMap<String, Feed>,
    categories: Vec<Category>,
    started: bool,
    active: bool,
    chips: Strip,
    reveal: Option<usize>,
    cats: Strip,
    top: bool,
    hero: usize,
    hero_player: Option<(String, Player)>,
    hero_muted: bool,
    back: Backdrop,
    peek: Peek,
}

fn retry(ui: &mut Ui, center: Pos2) -> bool {
    let label = tr!("Reintentar");
    let w = (text::width(ui.painter(), label, text::font(14.0, SemiBold)) + 65.0).max(140.0);
    let r = Rect::from_center_size(center, vec2(w, 44.0));
    at(ui, r, |ui| ui.add(LkButton::new(label).icon("refresh").secondary().width(w))).clicked()
}

pub(crate) fn new(_cx: &mut AppCtx) -> Box<dyn Page> {
    Box::new(Live::new())
}

impl Live {
    fn new() -> Self {
        Self {
            tabs: base_tabs(),
            current: 0,
            feeds: HashMap::new(),
            categories: Vec::new(),
            started: false,
            active: false,
            chips: Strip::default(),
            reveal: None,
            cats: Strip::default(),
            top: false,
            hero: 0,
            hero_player: None,
            hero_muted: true,
            back: Backdrop::default(),
            peek: Peek::default(),
        }
    }

    fn load(&mut self, i: usize, more: bool, cx: &AppCtx) {
        let Some(t) = self.tabs.get(i) else { return };
        let f = self.feeds.entry(t.key.clone()).or_default();
        if f.loading || more && !f.more {
            return;
        }
        if !more {
            *f = Feed::default();
        }
        f.loading = true;
        f.error.clear();
        cx.clients.live.fetch_feed(&t.key, t.channel, t.from, &t.tag, &f.max_time);
    }

    fn reload_failed(&mut self, cx: &AppCtx) {
        for i in 0..self.tabs.len() {
            if self.feeds.get(&self.tabs[i].key).is_some_and(|f| !f.error.is_empty()) {
                self.load(i, true, cx);
            }
        }
    }

    fn more(&mut self, key: &str, cx: &AppCtx) {
        if let Some(i) = self.tabs.iter().position(|t| t.key == key)
            && self.feeds.get(key).is_none_or(|f| f.more)
        {
            self.load(i, true, cx);
            return;
        }
        match self.feeds.get("rec") {
            Some(f) if f.loading => {}
            Some(f) if !f.more => {
                let t = &self.tabs[0];
                cx.clients.live.fetch_feed(&t.key, t.channel, t.from, &t.tag, "0");
            }
            _ => self.load(0, true, cx),
        }
    }

    fn select(&mut self, i: usize, cx: &AppCtx) {
        self.current = i;
        self.top = true;
        if self.tabs.get(i).is_some_and(|t| self.feeds.get(&t.key).is_none_or(|f| f.rooms.is_empty())) {
            self.load(i, false, cx);
        }
    }

    fn rooms(&self, key: &str) -> &[LiveRoom] {
        self.feeds.get(key).map_or(&[], |f| &f.rooms)
    }

    fn open(&self, key: &str, i: usize, cx: &mut AppCtx) {
        let list = self.rooms(key).to_vec();
        if let Some(room) = list.get(i) {
            OPENED.set((room.id.clone(), key.into()));
            cx.go(Go::Live { list, index: i });
        }
    }

    fn received(&mut self, key: &str, rooms: &[LiveRoom], max_time: &str, has_more: bool) {
        let Some(f) = self.feeds.get_mut(key) else { return };
        let mut seen: HashSet<String> = f.rooms.iter().map(|r| r.id.clone()).collect();
        let before = f.rooms.len();
        f.rooms.extend(rooms.iter().filter(|r| seen.insert(r.id.clone())).cloned());
        f.max_time = max_time.into();
        f.more = has_more && f.rooms.len() > before;
        f.loading = false;
    }

    fn chips_bar(&mut self, ui: &mut Ui, bar: Rect, cx: &AppCtx) {
        let t = theme();
        let font = || text::font(14.0, SemiBold);
        let widths: Vec<f32> = self.tabs.iter().map(|t| text::width(ui.painter(), t.title(), font()) + 24.0).collect();
        let content = widths.iter().sum::<f32>() + 8.0 * (widths.len() as f32 - 1.0);
        let next = Rect::from_center_size(pos2(bar.right() - 16.0, bar.center().y), vec2(32.0, 32.0));
        let view = Rect::from_min_max(bar.min, pos2(next.left() - 8.0, bar.bottom()));
        if let Some(i) = self.reveal.take() {
            let x = widths[..i.min(widths.len())].iter().map(|w| w + 8.0).sum();
            self.chips.reveal(x, widths.get(i).copied().unwrap_or(0.0), view.width());
        }
        let offset = self.chips.offset(ui, view, "pestañas", content);
        let mut picked = None;
        at(ui, view, |ui| {
            ui.set_clip_rect(view);
            let mut x = view.left() - offset;
            for (i, (tab, w)) in self.tabs.iter().zip(widths).enumerate() {
                let r = Rect::from_min_size(pos2(x, view.top()), vec2(w, 36.0));
                x = r.right() + 8.0;
                if !r.intersects(view) {
                    continue;
                }
                let m = touch_as(ui, r, ("pestaña", i));
                let on = i == self.current;
                ui.painter().rect_filled(
                    r,
                    8.0,
                    if on {
                        t.text
                    } else if m.hovered() {
                        t.surface_hover
                    } else {
                        t.surface_hi
                    },
                );
                text::draw(ui.painter(), r.center(), Align2::CENTER_CENTER, tab.title(), font(), if on { t.bg } else { t.text });
                if m.clicked() {
                    picked = Some(i);
                }
            }
        });
        if let Some(i) = picked {
            self.select(i, cx);
        }
        if self.chips.max > 0.0 {
            let m = touch_as(ui, next, "más pestañas");
            let end = self.chips.at_end();
            ui.painter().circle_filled(next.center(), 16.0, if m.hovered() { t.surface_hover } else { t.surface_hi });
            Icon::new(if end { "chevron-left" } else { "chevron-right" }).size(16.0).color(t.text).paint(ui.painter(), next.center());
            if m.clicked() {
                self.chips.target = if end { 0.0 } else { self.chips.target + 853.0 };
            }
        }
    }

    fn page(&mut self, ui: &mut Ui, area: Rect, cx: &mut AppCtx) {
        let mut scroll = ScrollArea::vertical().id_salt("para ti").auto_shrink(false);
        if std::mem::take(&mut self.top) {
            scroll = scroll.vertical_scroll_offset(0.0);
        }
        scroll.show_viewport(ui, |ui, view| {
            let origin = ui.max_rect().min;
            let w = area.width() - 48.0;
            let mut y = origin.y;
            let hero = Rect::from_min_size(pos2(area.left() + 24.0, y), vec2(w, (w * 0.42).clamp(320.0, 560.0)));
            self.hero(ui, hero, view.top() < hero.height() * 0.7, cx);
            y = hero.bottom() + 28.0;
            for (key, title, tab, skip) in [("gaming", tr!("Gaming"), Some(GAMING), 0), ("rec", tr!("Recomendados"), None, 1)] {
                let r = Rect::from_min_size(pos2(hero.left(), y), vec2(w, 0.0));
                y += self.section(ui, r, key, title, tab, skip, cx);
            }
            if !self.categories.is_empty() {
                y += self.recommended(ui, Rect::from_min_size(pos2(hero.left(), y), vec2(w, 230.0)), cx);
            }
            ui.allocate_rect(Rect::from_min_max(origin, pos2(area.right(), y - 28.0 + 40.0)), Sense::hover());
        });
    }

    #[allow(clippy::too_many_arguments)]
    fn section(&mut self, ui: &mut Ui, r: Rect, key: &str, title: &str, tab: Option<usize>, skip: usize, cx: &mut AppCtx) -> f32 {
        let t = theme();
        let cols = if r.width() > 1300.0 { 4 } else { 3 };
        let list = self.feeds.get(key).map_or(&[][..], |f| &f.rooms);
        let n = list.len().saturating_sub(skip).min(cols * 2);
        if n == 0 {
            return 0.0;
        }
        text::draw(ui.painter(), r.min, Align2::LEFT_TOP, title, text::font(22.0, Bold), t.text);
        let mut go = None;
        if let Some(tab) = tab {
            let g = text::galley(ui.painter(), tr!("Ver todos"), text::font(14.0, Regular), Color32::PLACEHOLDER, f32::INFINITY, 1);
            let link = Align2::RIGHT_CENTER.anchor_size(pos2(r.right(), r.top() + 14.0), g.size());
            let m = touch_as(ui, link, ("ver todos", key));
            ui.painter().galley(link.min, g, if m.hovered() { t.text } else { t.text_dim });
            if m.clicked() {
                go = Some(tab);
            }
        }
        let w = (r.width() - 16.0 * (cols as f32 - 1.0)) / cols as f32;
        let h = live_card_height(w);
        let preview = self.active && cx.play_allowed();
        let mut open = None;
        for (i, room) in list.iter().skip(skip).take(n).enumerate() {
            let c = Rect::from_min_size(r.min + vec2((i % cols) as f32 * (w + 16.0), 42.0 + (i / cols) as f32 * (h + 16.0)), vec2(w, h));
            if ui.is_rect_visible(c)
                && at(ui, c, |ui| ui.push_id((key, i), |ui| live_card(ui, room, preview, &mut self.peek, cx)).inner).clicked()
            {
                open = Some(skip + i);
            }
        }
        if let Some(i) = open {
            self.open(key, i, cx);
        }
        if let Some(tab) = go {
            self.select(tab, cx);
        }
        let rows = n.div_ceil(cols) as f32;
        42.0 + rows * h + (rows - 1.0) * 16.0 + 28.0
    }

    fn recommended(&mut self, ui: &mut Ui, r: Rect, cx: &AppCtx) -> f32 {
        let t = theme();
        text::draw(ui.painter(), r.min, Align2::LEFT_TOP, tr!("Categorías recomendadas"), text::font(22.0, Bold), t.text);
        let list = Rect::from_min_size(r.min + vec2(0.0, 42.6), vec2(r.width(), 230.0));
        let content = self.categories.len() as f32 * 162.0 - 14.0;
        let offset = self.cats.offset(ui, list, "categorías", content);
        let mut picked = None;
        at(ui, list, |ui| {
            ui.set_clip_rect(list.intersect(ui.clip_rect()));
            for (i, c) in self.categories.iter().enumerate() {
                let cell = Rect::from_min_size(list.min + vec2(i as f32 * 162.0 - offset, 0.0), vec2(148.0, 230.0));
                if !cell.intersects(list) || !ui.is_rect_visible(cell) {
                    continue;
                }
                let m = touch_as(ui, cell, ("categoría", i));
                let k = anim::value(ui.ctx(), m.id.with("z"), if m.hovered() { 1.03 } else { 1.0 }, 140, Ease::Linear);
                let full = Rect::from_min_size(cell.min, vec2(148.0, 196.0));
                let cover = Rect::from_center_size(full.center(), full.size() * k);
                match cx.images.cover(&c.cover, full.size()) {
                    Img::Ready(i) => paint::image(ui.painter(), cover, 0.0, i.texture.id(), i.texture.size_vec2(), Color32::WHITE),
                    img => {
                        ui.painter().rect_filled(cover, 10.0, t.surface_hi);
                        if matches!(img, Img::Loading) {
                            Spinner::new().size(22.0).paint(ui.painter(), cover.center());
                        }
                    }
                }
                text::elide(
                    ui.painter(),
                    pos2(cell.left(), full.bottom() + 8.0),
                    Align2::LEFT_TOP,
                    &c.name,
                    text::font(13.0, SemiBold),
                    t.text,
                    148.0,
                );
                if m.clicked() {
                    picked = Some(c.tag.clone());
                }
            }
        });
        if let Some(tag) = picked {
            match self.tabs.iter().skip(BASE).position(|t| t.tag == tag) {
                Some(i) => {
                    self.select(BASE + i, cx);
                    self.reveal = Some(BASE + i);
                }
                None => self.select(LIFESTYLE, cx),
            }
        }
        42.6 + 230.0 + 28.0
    }

    fn hero(&mut self, ui: &mut Ui, r: Rect, near: bool, cx: &mut AppCtx) {
        let t = theme();
        let p = ui.painter().clone();
        p.rect_filled(r, 16.0, t.surface);
        let (count, loading, error) = self.feeds.get("rec").map_or((0, false, ""), |f| (f.rooms.len(), f.loading, f.error.as_str()));
        let room = self.rooms("rec").get(self.hero.min(count.saturating_sub(1))).cloned();
        let Some(room) = room else {
            if loading {
                Spinner::new().size(32.0).paint(&p, r.center());
            } else {
                let said = if error.is_empty() { tr!("No hay LIVE para mostrar") } else { error };
                text::elide(&p, r.center(), Align2::CENTER_CENTER, said, text::font(14.0, Regular), t.text_mute, r.width() - 40.0);
                if !error.is_empty() && retry(ui, r.center() + vec2(0.0, 44.0)) {
                    self.reload_failed(cx);
                }
            }
            return;
        };
        self.back.paint(&p, r, 16.0, &cx.images, &room.cover, 0.4);

        let w = if room.landscape { r.width().min(r.height() * 16.0 / 9.0) } else { r.height() * 9.0 / 16.0 };
        let video = Rect::from_center_size(r.center(), vec2(w, r.height()));
        let radius = if w >= r.width() - 1.0 { 16.0 } else { 0.0 };
        let playing = self.active && cx.play_allowed() && near;
        let url = room.streams.get(room.preview_stream).or(room.streams.first()).map_or("", |s| s.url.as_str());
        if !playing || url.is_empty() {
            self.hero_player = None;
        } else if self.hero_player.as_ref().is_none_or(|h| h.0 != url) {
            let volume = if self.hero_muted { 0.0 } else { cx.state.output_volume() };
            self.hero_player = Some((url.into(), cx.media.player(Input::Live(url.into()), Options { volume, ..Default::default() })));
        }
        let frame = self.hero_player.as_ref().and_then(|(_, h)| {
            h.set_volume(if self.hero_muted { 0.0 } else { cx.state.output_volume() });
            h.frame(ui.ctx())
        });
        match frame {
            Some(f) => paint::image(&p, video, radius, f.texture, f.size, Color32::WHITE),
            None => {
                cx.images.paint(&p, &room.cover, video, radius);
                if playing {
                    Spinner::new().size(36.0).color(Color32::WHITE).paint(&p, video.center());
                }
            }
        }
        let g = text::galley(&p, tr!("Haz clic para ver el LIVE"), text::font(14.0, SemiBold), Color32::WHITE, video.width() - 76.0, 1);
        let hint =
            Rect::from_min_size(pos2(video.center().x - (g.size().x + 60.0) / 2.0, video.bottom() - 134.0), vec2(g.size().x + 60.0, 44.0));
        paint::rect(&p, hint, 22.0, argb(0x66000000), Stroke::new(1.0, argb(0x40ffffff)));
        Icon::new("tv").size(16.0).color(Color32::WHITE).paint(&p, pos2(hint.left() + 26.0, hint.center().y));
        text::put(&p, pos2(hint.left() + 42.0, hint.center().y), Align2::LEFT_CENTER, g);

        let (x, w) = (r.left() + 28.0, video.left() - 20.0 - r.left() - 28.0);
        if w > 160.0 {
            let title =
                if room.title.is_empty() { tr!("Míralo ahora e interactúa con otros espectadores en tiempo real") } else { &room.title };
            let title = Text::new(title).size(30.0).weight(Bold).color(Color32::WHITE).lines(3).layout(&p, w);
            let mut y = r.center().y - (22.0 + 14.0 + title.size().y + 14.0 + 40.0) / 2.0;
            let g = text::galley(&p, "LIVE", text::font(12.0, Bold), Color32::WHITE, f32::INFINITY, 1);
            let tag = Rect::from_min_size(pos2(x, y), vec2(g.size().x + 12.0, 22.0));
            p.rect_filled(tag, 4.0, t.like);
            text::put(&p, tag.center(), Align2::CENTER_CENTER, g);
            y = text::put(&p, pos2(x, y + 36.0), Align2::LEFT_TOP, title).bottom() + 14.0;
            Avatar::new(&room.owner.avatar).size(40.0).paint(&p, pos2(x + 20.0, y + 20.0), cx);
            text::elide(
                &p,
                pos2(x + 50.0, y + 1.1),
                Align2::LEFT_TOP,
                &room.owner.nickname,
                text::font(16.0, Bold),
                Color32::WHITE,
                w - 50.0,
            );
            text::draw(
                &p,
                pos2(x + 50.0, y + 21.9),
                Align2::LEFT_TOP,
                &tr!("%n espectador(es)", n = room.viewers),
                text::font(13.0, Regular),
                rgb(0xd4d4d8),
            );
        }

        let click = touch_as(ui, r, "destacado");
        let round = |ui: &Ui, c: egui::Pos2, icon: &str, on: bool| {
            let r = Rect::from_center_size(c, vec2(40.0, 40.0));
            let m = ui.interact(r, ui.unique_id().with(("destacado", icon)), if on { Sense::click() } else { Sense::hover() });
            let m = if on { m.on_hover_cursor(egui::CursorIcon::PointingHand) } else { m };
            let mut p = ui.painter().clone();
            p.multiply_opacity(if on { 1.0 } else { 0.35 });
            p.circle_filled(c, 20.0, argb(0x59000000));
            Icon::new(icon).size(20.0).color(Color32::WHITE).paint(&p, c);
            m.clicked()
        };
        let mute = round(ui, r.max - vec2(38.0, 38.0), if self.hero_muted { "volume-x" } else { "volume-2" }, true);
        if mute {
            self.hero_muted = !self.hero_muted;
        }
        if count > 1 {
            let x = r.right() - 38.0;
            if round(ui, pos2(x, r.center().y - 26.0), "chevron-up", self.hero > 0) {
                self.hero -= 1;
            }
            if round(ui, pos2(x, r.center().y + 26.0), "chevron-down", self.hero + 1 < count) {
                self.hero += 1;
            }
        }
        if click.clicked() {
            self.open("rec", self.hero, cx);
        }
    }

    fn grid(&mut self, ui: &mut Ui, area: Rect, cx: &mut AppCtx) {
        let t = theme();
        let key = self.tabs[self.current].key.clone();
        let cols = if area.width() > 1300.0 { 4 } else { 3 };
        let cell = ((area.width() - 16.0) / cols as f32).floor();
        let height = ((cell - 16.0) * 9.0 / 16.0).round() + 56.0 + 22.0;
        let feed = self.feeds.get(&key);
        let count = feed.map_or(0, |f| f.rooms.len());
        let (loading, error) = feed.map_or((false, String::new()), |f| (f.loading, f.error.clone()));
        let total = count.div_ceil(cols) as f32 * height + 60.0;
        let preview = self.active && cx.play_allowed();
        let mut scroll = ScrollArea::vertical().id_salt(("cuadrícula", &key)).auto_shrink(false);
        if std::mem::take(&mut self.top) {
            scroll = scroll.vertical_scroll_offset(0.0);
        }
        let mut open = None;
        let wheel = ui.input(|i| i.smooth_scroll_delta().y != 0.0);
        let out = scroll.show_viewport(ui, |ui, view| {
            let origin = ui.max_rect().min;
            ui.allocate_rect(Rect::from_min_size(origin, vec2(area.width(), total)), Sense::hover());
            let from = (view.top() / height).max(0.0) as usize * cols;
            let to = ((view.bottom() / height).ceil().max(0.0) as usize * cols).min(count);
            for i in from..to {
                let c = Rect::from_min_size(origin + vec2((i % cols) as f32 * cell, (i / cols) as f32 * height), vec2(cell - 16.0, height));
                let room = &self.feeds[&key].rooms[i];
                if at(ui, c, |ui| ui.push_id(i, |ui| live_card(ui, room, preview, &mut self.peek, cx)).inner).clicked() {
                    open = Some(i);
                }
            }
            if loading {
                Spinner::new().size(26.0).paint(ui.painter(), pos2(area.center().x, origin.y + total - 30.0));
            }
            view.bottom() > total - 600.0
        });
        let again = error.is_empty() || wheel;
        if count == 0 && !loading {
            let c = area.center();
            Icon::new("tv").size(40.0).color(t.text_mute).paint(ui.painter(), c - vec2(0.0, 13.0));
            let said = match (error.as_str(), key.as_str()) {
                ("", "following") => tr!("Nadie que sigues está en vivo ahora"),
                ("", _) => tr!("No hay LIVE en esta categoría ahora"),
                (e, _) => e,
            };
            text::elide(
                ui.painter(),
                c + vec2(0.0, 24.0),
                Align2::CENTER_CENTER,
                said,
                text::font(14.0, Regular),
                t.text_mute,
                area.width() - 40.0,
            );
            if !error.is_empty() && retry(ui, c + vec2(0.0, 68.0)) {
                self.reload_failed(cx);
            }
        }
        if out.inner && count > 0 && again {
            self.load(self.current, true, cx);
        }
        if let Some(i) = open {
            self.open(&key, i, cx);
        }
    }
}

impl Page for Live {
    fn active(&mut self, on: bool, cx: &mut AppCtx) {
        self.active = on;
        if !on {
            self.hero_player = None;
            self.peek = Peek::default();
        }
        if on && !std::mem::replace(&mut self.started, true) {
            cx.clients.live.fetch_categories(0);
            cx.clients.live.fetch_categories(1);
            self.load(0, false, cx);
            self.load(GAMING, false, cx);
        } else if on {
            self.reload_failed(cx);
        }
    }

    fn event(&mut self, e: &Event, cx: &mut AppCtx) {
        if matches!(e, Event::Language) && self.started {
            cx.clients.live.language_changed();
        }
        if matches!(e, Event::Recovered) {
            self.reload_failed(cx);
        }
        let Event::Live(e) = e else { return };
        match e {
            lk_live::Event::FeedReceived { key, rooms, max_time, has_more } => self.received(key, rooms, max_time, *has_more),
            lk_live::Event::FeedError { key, message } => {
                if let Some(f) = self.feeds.get_mut(key) {
                    (f.loading, f.error) = (false, message.clone());
                }
            }
            lk_live::Event::CategoriesReceived { scene: 0, groups } => {
                if let Some(g) = groups.iter().rfind(|g| g.kind == "gaming") {
                    let open = self.tabs[self.current].key.clone();
                    self.tabs.truncate(BASE);
                    self.tabs.extend(g.items.iter().map(|c| Tab {
                        key: format!("cat:{}", c.tag),
                        name: Name::Theirs(c.name.clone()),
                        channel: 1_111_006,
                        from: "pc_web_game_sub_feed_refresh",
                        tag: c.tag.clone(),
                    }));
                    self.current = self.tabs.iter().position(|t| t.key == open).unwrap_or(0);
                }
            }
            lk_live::Event::CategoriesReceived { scene: 1, groups } => {
                self.categories = groups.iter().rfind(|g| g.kind == "category").map(|g| g.items.clone()).unwrap_or_default();
            }
            _ => {}
        }
    }

    fn ui(&mut self, ui: &mut Ui, cx: &mut AppCtx) {
        for key in WANTED.take() {
            self.more(&key, cx);
        }
        let full = ui.max_rect();
        let bar = Rect::from_min_size(full.min + vec2(24.0, 16.0), vec2(full.width() - 48.0, 36.0));
        self.chips_bar(ui, bar, cx);
        if !cx.play_allowed() {
            self.peek = Peek::default();
        }
        let rec = self.current == 0;
        let area = if rec {
            Rect::from_min_max(pos2(full.left(), bar.bottom() + 14.0), full.max)
        } else {
            self.hero_player = None;
            Rect::from_min_max(pos2(full.left() + 24.0, bar.bottom() + 18.0), pos2(full.right() - 8.0, full.bottom()))
        };
        at(ui, area, |ui| {
            ui.set_clip_rect(area);
            if rec { self.page(ui, area, cx) } else { self.grid(ui, area, cx) }
        });
    }

    fn dev(&mut self, act: &str, cx: &mut AppCtx) -> Option<u32> {
        match act.split_once(':')? {
            ("live", user) => cx.go(Go::LiveUser(user.into())),
            ("chip", n) => self.select(n.parse().ok().filter(|n| *n < self.tabs.len())?, cx),
            ("room", n) => {
                let key = self.tabs[self.current].key.clone();
                let n = if n == "last" { self.rooms(&key).len().checked_sub(1)? } else { n.parse().ok()? };
                println!("dev: sala de {}", self.rooms(&key).get(n)?.owner.username);
                self.open(&key, n, cx);
            }
            _ => return None,
        }
        Some(4000)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use lk_live::CategoryGroup;

    fn room(id: &str) -> LiveRoom {
        LiveRoom { id: id.into(), ..Default::default() }
    }

    #[test]
    fn paginas_sin_repetidos_y_pestanas_de_juegos() {
        let mut cx = AppCtx::offline(&egui::Context::default());
        let mut l = Live::new();
        l.load(GAMING, false, &cx);
        l.received("gaming", &[room("1"), room("2")], "55", true);
        l.received("gaming", &[room("2"), room("3")], "66", true);
        assert_eq!((l.rooms("gaming").len(), l.feeds["gaming"].max_time.as_str(), l.feeds["gaming"].more), (3, "66", true));
        l.received("gaming", &[room("1")], "77", true);
        assert!(!l.feeds["gaming"].more);
        l.received("otra", &[room("1")], "1", true);
        assert!(l.rooms("otra").is_empty());

        let items = vec![Category { name: "Roblox".into(), tag: "rbx".into(), ..Default::default() }];
        let group = |kind: &str| CategoryGroup { kind: kind.into(), items: items.clone(), ..Default::default() };
        l.event(&Event::Live(lk_live::Event::CategoriesReceived { scene: 0, groups: vec![group("otro"), group("gaming")] }), &mut cx);
        assert_eq!((l.tabs.len(), l.tabs[BASE].key.as_str(), l.tabs[BASE].channel), (5, "cat:rbx", 1_111_006));
        l.event(&Event::Live(lk_live::Event::CategoriesReceived { scene: 1, groups: vec![group("category")] }), &mut cx);
        assert_eq!((l.tabs.len(), l.categories.len()), (5, 1));
        l.current = BASE;
        let mut again = group("gaming");
        again.items.insert(0, Category { name: "Autres".into(), tag: "x".into(), ..Default::default() });
        l.event(&Event::Live(lk_live::Event::CategoriesReceived { scene: 0, groups: vec![again] }), &mut cx);
        assert_eq!((l.current, l.tabs[l.current].title()), (BASE + 1, "Roblox"));
    }

    #[test]
    fn la_tira_deja_a_la_vista_lo_elegido() {
        let mut s = Strip::default();
        s.reveal(500.0, 100.0, 300.0);
        assert_eq!(s.target, 300.0);
        s.reveal(310.0, 100.0, 300.0);
        assert_eq!(s.target, 300.0);
        s.reveal(50.0, 100.0, 300.0);
        assert_eq!(s.target, 50.0);
    }
}
