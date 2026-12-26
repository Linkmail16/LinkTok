pub(super) mod card;
pub(super) mod kit;

use crate::app::{AppCtx, Go, Page};
use crate::clients::Event;
use crate::components::{Spinner, touch_as};
use crate::icons::Icon;
use crate::shared::FeedAction;
use crate::text::{self, Bold, SemiBold};
use crate::theme::theme;
use card::{Preview, card};
use egui::{Align2, Color32, Pos2, Rect, Ui, pos2, vec2};
use kit::{Arrows, Part, Strip, Tiles, Viewer, line, notice, place, retry};
use lk_lang::tr;
use lk_model::{ExploreTab, Item};
use std::collections::HashSet;
use std::time::{Duration, Instant};

const BAR: f32 = 64.0;

#[derive(Default)]
struct Topic {
    title: String,
    videos: Vec<Item>,
    strip: Strip,
}

struct Explore {
    tabs: Vec<ExploreTab>,
    chips: Strip,
    category: i32,
    started: bool,
    hero_loading: bool,
    error: String,
    misses: u32,
    seen: HashSet<String>,
    hero: Vec<Item>,
    topics: Vec<Topic>,
    main: Viewer,
    others: Viewer,
    preview: Preview,
    to_top: bool,
    fill: Instant,
}

pub(crate) fn new(_cx: &mut AppCtx) -> Box<dyn Page> {
    let tab = |kind| ExploreTab { kind, ..Default::default() };
    Box::new(Explore {
        tabs: vec![tab(120), tab(125)],
        chips: Strip::default(),
        category: 120,
        started: false,
        hero_loading: false,
        error: String::new(),
        misses: 0,
        seen: HashSet::new(),
        hero: Vec::new(),
        topics: Vec::new(),
        main: Viewer::tracked(),
        others: Viewer::tracked(),
        preview: Preview::default(),
        to_top: false,
        fill: Instant::now(),
    })
}

fn name_of(tab: &ExploreTab) -> &str {
    match tab.kind {
        120 => tr!("Todo"),
        125 => tr!("En tendencia"),
        101 => tr!("Espectáculos"),
        104 => tr!("Comedia"),
        100 => tr!("Animes y cómics"),
        103 => tr!("Juegos"),
        105 => tr!("Vida cotidiana"),
        112 => tr!("Deportes"),
        116 => tr!("Educación"),
        111 => tr!("Comida"),
        114 => tr!("Sociedad"),
        107 => tr!("Relaciones"),
        102 => tr!("Cuidados de belleza"),
        113 => tr!("Animales"),
        115 => tr!("Autos"),
        106 => tr!("Familia"),
        109 => tr!("Moda"),
        118 => tr!("Tecnología"),
        108 => tr!("Drama⟦categoría de videos⟧"),
        117 => tr!("Salud y ejercicio"),
        119 => tr!("Canto y baile"),
        110 => tr!("Lipsync"),
        _ => &tab.label,
    }
}

enum Pick {
    Video(usize),
    Hero(usize),
    Topic(usize, usize),
}

impl Explore {
    fn open(&mut self, category: i32, cx: &AppCtx) {
        self.category = category;
        self.error.clear();
        self.misses = 0;
        self.seen.clear();
        self.hero.clear();
        self.topics.clear();
        self.main.reset();
        (self.main.model().has_more, self.main.model().loading) = (true, true);
        (self.to_top, self.hero_loading) = (true, true);
        cx.clients.api.fetch_explore(category, true, true);
        cx.clients.api.fetch_explore(category, true, false);
    }

    fn more(&mut self, cx: &AppCtx) {
        let m = self.main.model();
        if m.loading || !m.has_more || !self.started {
            return;
        }
        m.loading = true;
        cx.clients.api.fetch_explore(self.category, false, false);
    }

    fn view(&mut self, list: Vec<Item>, i: usize, cx: &mut AppCtx) {
        self.others.reset();
        self.others.model().append_videos(list, "0", false);
        self.others.open(i, cx);
    }

    fn received(&mut self, hero: bool, items: &[Item], has_more: bool, topics: &[lk_model::ExploreTopic], cx: &AppCtx) {
        let mut fresh: Vec<Item> = items.iter().filter(|v| !self.seen.contains(&v.id)).cloned().collect();
        self.seen.extend(fresh.iter().map(|v| v.id.clone()));
        if hero {
            self.hero_loading = false;
            if fresh.len() >= 5 {
                fresh.truncate(5);
                self.hero = fresh;
            } else {
                self.main.model().videos.extend(fresh);
            }
            return;
        }
        if !topics.is_empty() {
            self.topics =
                topics.iter().map(|t| Topic { title: t.title.clone(), videos: t.videos.clone(), strip: Strip::default() }).collect();
        }
        self.misses = if fresh.is_empty() { self.misses + 1 } else { 0 };
        let more = has_more && self.misses < 4;
        self.main.model().append_videos(fresh, "0", more);
        let wait = Duration::from_millis(60 + 1200 * u64::from(self.misses));
        self.fill = Instant::now() + wait;
        cx.ctx.request_repaint_after(wait);
    }

    fn bar(&mut self, ui: &mut Ui, cx: &AppCtx) {
        let t = theme();
        let page = ui.max_rect();
        let row = Rect::from_min_max(page.min + vec2(28.0, 14.0), pos2(page.right() - 28.0, page.top() + BAR - 14.0));
        let font = text::font(14.0, SemiBold);
        let widths: Vec<f32> = self.tabs.iter().map(|c| text::width(ui.painter(), name_of(c), font.clone()).ceil() + 26.0).collect();
        let y = row.center().y;
        let at = [pos2(page.left() + 24.0, y), pos2(page.right() - 24.0, y)];
        let arrows = Arrows { size: 32.0, icon: 17.0, fill: t.surface_hi, hover: t.surface_hover, at, jump: 0.7, ms: 260 };
        let (tabs, category) = (&self.tabs, self.category);
        let mut picked = None;
        self.chips.show(ui, "categorías", row, &widths, 8.0, true, &arrows, |ui, i| {
            let (rect, tab) = (ui.max_rect(), &tabs[i]);
            let r = touch_as(ui, rect, "categoría");
            r.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Tab, true, &tab.label));
            let name = name_of(tab);
            let on = tab.kind == category;
            let fill = if on {
                t.surface_hi
            } else if r.hovered() {
                t.surface
            } else {
                Color32::TRANSPARENT
            };
            ui.painter().rect_filled(rect, 18.0, fill);
            let color = if on || r.hovered() { t.text } else { t.text_dim };
            text::draw(ui.painter(), rect.center(), Align2::CENTER_CENTER, name, font.clone(), color);
            if r.clicked() {
                picked = Some(tab.kind);
            }
        });
        if let Some(kind) = picked {
            self.open(kind, cx);
        }
    }

    fn header(&mut self, ui: &mut Ui, columns: usize, cell: f32, pick: &mut Option<Pick>, cx: &mut AppCtx) -> f32 {
        let t = theme();
        let corner = ui.max_rect().min;
        let w = columns as f32 * cell - 16.0;
        let small = (w - 32.0) / 4.0;
        let small_cover = (small * 0.5625).round();
        let row = small_cover + 66.0;
        let mut y = 0.0;
        if self.hero.len() == 5 || self.hero_loading {
            let height = 2.0 * row + 18.0;
            if self.hero_loading {
                Spinner::new().size(34.0).paint(ui.painter(), corner + vec2(w / 2.0, height / 2.0));
            }
            for (i, item) in self.hero.iter().enumerate() {
                let (at, width, cover) = match i {
                    0 => (Pos2::ZERO, small * 2.0, row + 18.0 + small_cover),
                    _ => {
                        let k = i - 1;
                        let x = small * 2.0 + 16.0 + (k % 2) as f32 * (small + 16.0);
                        (pos2(x, (k / 2) as f32 * (row + 18.0)), small, small_cover)
                    }
                };
                let rect = Rect::from_min_size(corner + at.to_vec2(), vec2(width, cover + 66.0));
                if place(ui, ("destacado", i), rect, |ui| card(ui, item, cover, &mut self.preview, cx)) {
                    *pick = Some(Pick::Hero(i));
                }
            }
            y += height + 18.0;
        }
        let cover = ((cell - 16.0) * 4.0 / 3.0).round();
        for (n, topic) in self.topics.iter_mut().enumerate() {
            let at = corner + vec2(0.0, y);
            let title = line(17.0);
            Icon::new("flame").size(18.0).color(t.accent).paint(ui.painter(), at + vec2(9.0, title / 2.0));
            text::elide(
                ui.painter(),
                at + vec2(26.0, title / 2.0),
                Align2::LEFT_CENTER,
                &topic.title,
                text::font(17.0, Bold),
                t.text,
                w - 26.0,
            );
            let strip = Rect::from_min_size(at + vec2(0.0, title + 12.0), vec2(w, cover + 70.0));
            if ui.is_rect_visible(strip) {
                let widths = vec![cell - 16.0; topic.videos.len()];
                let y = strip.top() + cover / 2.0;
                let at = [pos2(strip.left() + 26.0, y), pos2(strip.right() - 26.0, y)];
                let arrows = Arrows { size: 40.0, icon: 20.0, fill: t.glass_dark, hover: t.glass_hover, at, jump: 0.8, ms: 300 };
                let (videos, preview) = (&topic.videos, &mut self.preview);
                place(ui, ("tema", n), strip, |ui| {
                    topic.strip.show(ui, "tema", strip, &widths, 16.0, false, &arrows, |ui, i| {
                        if card(ui, &videos[i], cover, preview, cx) {
                            *pick = Some(Pick::Topic(n, i));
                        }
                    })
                });
            }
            y += title + 12.0 + strip.height() + 18.0;
        }
        y + 1.0
    }

    fn footer(&mut self, ui: &mut Ui, width: f32, cx: &AppCtx) -> f32 {
        let c = ui.max_rect().min + vec2(width / 2.0, 40.0);
        let nothing = self.main.videos().is_empty() && self.topics.is_empty() && self.hero.is_empty();
        if self.main.feed.model.loading {
            if !self.hero_loading {
                Spinner::new().size(28.0).paint(ui.painter(), c);
            }
        } else if nothing {
            let text = if self.error.is_empty() { tr!("No hay videos aquí").into() } else { tr!("No se pudo cargar: %1", self.error) };
            notice(ui, c - vec2(0.0, 26.0), &text, 13.0);
            if retry(ui, c - vec2(0.0, 9.0)) {
                self.open(self.category, cx);
            }
        }
        80.0
    }
}

impl Page for Explore {
    fn active(&mut self, on: bool, cx: &mut AppCtx) {
        if on && !self.started {
            self.started = true;
            cx.clients.api.fetch_explore_tabs();
            self.open(120, cx);
        }
        if !on {
            self.preview = Preview::default();
        }
        self.main.active(on, cx);
        self.others.active(on, cx);
    }

    fn event(&mut self, e: &Event, cx: &mut AppCtx) {
        self.main.feed.event(e, cx);
        self.others.feed.event(e, cx);
        if matches!(e, Event::Language) && self.started {
            cx.clients.api.fetch_explore_tabs();
        }
        if matches!(e, Event::Recovered) && !self.error.is_empty() {
            self.error.clear();
            if self.main.videos().is_empty() { self.open(self.category, cx) } else { self.more(cx) }
        }
        let Event::Api(e) = e else { return };
        match e {
            lk_api::Event::ExploreTabs(tabs) if tabs.len() > 2 => self.tabs.clone_from(tabs),
            lk_api::Event::ExploreReceived { category, hero, items, has_more, topics } if *category == self.category => {
                self.received(*hero, items, *has_more, topics, cx);
            }
            lk_api::Event::ExploreError { category, hero, message } if *category == self.category => {
                if *hero {
                    self.hero_loading = false;
                } else {
                    self.main.model().loading = false;
                    self.error.clone_from(message);
                }
            }
            _ => {}
        }
    }

    fn ui(&mut self, ui: &mut Ui, cx: &mut AppCtx) {
        self.main.begin(ui);
        self.others.begin(ui);
        if self.main.is_open() || self.others.is_open() {
            self.preview = Preview::default();
        }
        if self.others.is_open() {
            self.others.show(ui, cx);
            return;
        }
        if self.main.is_open() {
            if self.main.show(ui, cx).contains(&FeedAction::NearEnd) {
                self.more(cx);
            }
            return;
        }
        self.preview.begin();
        self.bar(ui, cx);
        let page = ui.max_rect();
        let area = Rect::from_min_max(pos2(page.left() + 28.0, page.top() + BAR), pos2(page.right() - 12.0, page.bottom()));
        let columns = ((area.width() / 190.0).floor() as usize).clamp(3, 6);
        let cell = (area.width() / columns as f32).floor();
        let cover = ((cell - 16.0) * 4.0 / 3.0).round();
        let mut pick = None;
        let to_top = std::mem::take(&mut self.to_top);
        let out = place(ui, "explorar", area, |ui| {
            ui.shrink_clip_rect(area);
            let count = self.main.videos().len();
            Tiles::new("explorar", count, columns, vec2(cell, cover + 84.0)).area(0.0, area.width()).to_top(to_top).show(ui, |ui, part| {
                match part {
                    Part::Header => self.header(ui, columns, cell, &mut pick, cx),
                    Part::Footer => self.footer(ui, area.width(), cx),
                    Part::Cell(i) => {
                        let rect = ui.max_rect().with_max_x(ui.max_rect().right() - 16.0);
                        let item = &self.main.feed.model.videos[i];
                        if place(ui, "video", rect, |ui| card(ui, item, cover, &mut self.preview, cx)) {
                            pick = Some(Pick::Video(i));
                        }
                        0.0
                    }
                }
            })
        });
        self.preview.end();
        if out.wants(900.0, &self.main.feed.model, &self.error) && (out.moved || Instant::now() >= self.fill) {
            self.more(cx);
        }
        match pick {
            Some(Pick::Video(i)) => self.main.open(i, cx),
            Some(Pick::Hero(i)) => self.view(self.hero.clone(), i, cx),
            Some(Pick::Topic(n, i)) => self.view(self.topics[n].videos.clone(), i, cx),
            None => {}
        }
    }

    fn dev(&mut self, act: &str, cx: &mut AppCtx) -> Option<u32> {
        let (name, arg) = act.split_once(':').unwrap_or((act, ""));
        let n = arg.parse::<usize>().unwrap_or(0);
        match name {
            "cat" => {
                self.open(n as i32, cx);
                return Some(6000);
            }
            "open" => self.main.open(n, cx),
            "hero" if self.hero.len() > n => self.view(self.hero.clone(), n, cx),
            "back" => {
                self.main.close(cx);
                self.others.close(cx);
            }
            "music" => {
                let m = self.main.videos().get(n)?.music.clone();
                println!("dev: sonido {}", m.id);
                cx.go(Go::Music(m));
            }
            "count" => println!("dev: {} videos, {} destacados, {} temas", self.main.videos().len(), self.hero.len(), self.topics.len()),
            _ => return None,
        }
        Some(3000)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn items(ids: std::ops::Range<u32>) -> Vec<Item> {
        ids.map(|i| Item { id: i.to_string(), ..Default::default() }).collect()
    }

    fn arrive(p: &mut Box<dyn Page>, cx: &mut AppCtx, hero: bool, items: Vec<Item>) {
        let e = lk_api::Event::ExploreReceived { category: 120, hero, items, has_more: true, topics: vec![] };
        p.event(&Event::Api(e), cx);
    }

    #[test]
    fn destacados_y_repetidos() {
        let ctx = egui::Context::default();
        crate::install(&ctx);
        let mut cx = AppCtx::offline(&ctx);
        let mut p = new(&mut cx);
        arrive(&mut p, &mut cx, true, items(0..10));
        arrive(&mut p, &mut cx, false, items(8..14));
        let mut texts = Vec::new();
        for i in 0..2 {
            let input = egui::RawInput {
                time: Some(i as f64),
                screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(1000.0, 4000.0))),
                ..Default::default()
            };
            let out = ctx.run_ui(input, |ui| p.ui(ui, &mut cx));
            texts = out
                .shapes
                .iter()
                .filter_map(|s| if let egui::Shape::Text(t) = &s.shape { Some(t.galley.job.text.clone()) } else { None })
                .collect();
            out.drop_without_applying_deltas();
        }
        assert_eq!(texts.iter().filter(|t| *t == "0").count(), 9);
        assert!(texts.contains(&"En tendencia".to_owned()));
    }
}
