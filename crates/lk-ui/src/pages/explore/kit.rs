use crate::anim::{self, Ease};
use crate::app::AppCtx;
use crate::components::{IconButton, LkButton, is_new, touch_as};
use crate::icons::Icon;
use crate::shared::{FeedAction, VideoFeed};
use crate::text::{self, Bold, Regular, SemiBold, Text};
use crate::theme::theme;
use egui::scroll_area::ScrollBarVisibility;
use egui::{Align, Align2, Color32, FontId, Key, Pos2, Rect, Response, ScrollArea, Sense, Stroke, Ui, UiBuilder, Vec2, pos2, vec2};
use lk_api::FeedModel;
use lk_lang::tr;
use lk_model::Item;
use std::collections::HashSet;

const BLANK: u32 = 8;

pub(crate) fn line(size: f32) -> f32 {
    size * 1.3
}

pub(crate) fn place<R>(ui: &mut Ui, salt: impl std::hash::Hash + std::fmt::Debug, rect: Rect, add: impl FnOnce(&mut Ui) -> R) -> R {
    let mut child = ui.new_child(UiBuilder::new().id_salt(salt).max_rect(rect));
    add(&mut child)
}

#[derive(Default)]
pub(crate) struct Viewer {
    pub feed: VideoFeed,
    open: bool,
    saved: bool,
    track: bool,
    blank: u32,
    old: Option<(u64, VideoFeed)>,
}

impl Viewer {
    pub fn tracked() -> Self {
        Self { track: true, ..Default::default() }
    }

    pub fn of_saved() -> Self {
        Self { saved: true, ..Default::default() }
    }

    pub fn videos(&self) -> &[Item] {
        &self.feed.model.videos
    }

    pub fn model(&mut self) -> &mut FeedModel {
        &mut self.feed.model
    }

    pub fn reset(&mut self) {
        self.feed = VideoFeed::default();
        self.feed.model.has_more = false;
        (self.open, self.blank) = (false, 0);
    }

    pub fn page(&mut self, mut items: Vec<Item>, from: &str, next: &str, more: bool) {
        let mut seen: HashSet<String> = self.videos().iter().map(|v| v.id.clone()).collect();
        items.retain(|v| !v.id.is_empty() && seen.insert(v.id.clone()));
        self.blank = if items.is_empty() { self.blank + 1 } else { 0 };
        let more = more && next != from && self.blank < BLANK;
        self.model().append_videos(items, next, more);
    }

    pub fn is_open(&self) -> bool {
        self.open
    }

    pub fn open(&mut self, i: usize, cx: &mut AppCtx) {
        if i >= self.videos().len() {
            return;
        }
        _ = self.fresh();
        self.feed.jump_to(i);
        self.feed.active(true, cx);
        self.open = true;
        cx.ctx.request_repaint();
    }

    pub fn close(&mut self, cx: &mut AppCtx) {
        if std::mem::take(&mut self.open) {
            self.feed.active(false, cx);
            let closed = self.fresh();
            self.old = Some((cx.ctx.cumulative_frame_nr(), closed));
            cx.ctx.request_repaint();
        }
    }

    fn fresh(&mut self) -> VideoFeed {
        let mut old = std::mem::take(&mut self.feed);
        (self.feed.model, self.feed.saved_mode, self.feed.track_plays) = (std::mem::take(&mut old.model), self.saved, self.track);
        old
    }

    pub fn begin(&mut self, ui: &Ui) {
        if self.old.as_ref().is_some_and(|o| o.0 != ui.ctx().cumulative_frame_nr()) {
            self.old = None;
        }
    }

    pub fn active(&mut self, on: bool, cx: &mut AppCtx) {
        if self.open {
            self.feed.active(on, cx);
        }
    }

    pub fn show(&mut self, ui: &mut Ui, cx: &mut AppCtx) -> Vec<FeedAction> {
        let full = ui.max_rect();
        let out = place(ui, "reproductor", full, |ui| self.feed.show(ui, cx));
        let back = Rect::from_min_size(full.min + vec2(20.0, 20.0), Vec2::splat(44.0));
        let back = place(ui, "volver", back, |ui| ui.add(IconButton::new("arrow-left").size(44.0))).clicked();
        let top = !cx.covered && !cx.under_image;
        if back || top && (cx.key(Key::Escape) || cx.key(Key::BrowserBack)) {
            self.close(cx);
        }
        out
    }
}

#[derive(Clone, Copy, PartialEq)]
pub(crate) enum Part {
    Header,
    Cell(usize),
    Footer,
}

#[derive(Clone, Copy)]
#[must_use]
pub(crate) struct Tiles<'a> {
    name: &'a str,
    count: usize,
    columns: usize,
    cell: Vec2,
    left: f32,
    width: f32,
    margin: (f32, f32),
    bar: bool,
    to_top: bool,
    of: Option<(u64, usize)>,
}

#[derive(Clone, Copy, Default)]
struct Heights {
    header: f32,
    footer: f32,
    offset: f32,
}

#[derive(Clone, Copy, Debug)]
pub(crate) struct TilesOut {
    pub left: f32,
    pub moved: bool,
}

impl TilesOut {
    pub fn wants(&self, near: f32, model: &FeedModel, error: &str) -> bool {
        self.left < near && model.has_more && !model.loading && (error.is_empty() || self.moved)
    }
}

impl<'a> Tiles<'a> {
    pub fn new(name: &'a str, count: usize, columns: usize, cell: Vec2) -> Self {
        let width = cell.x * columns as f32;
        Self { name, count, columns: columns.max(1), cell, left: 0.0, width, margin: (0.0, 0.0), bar: false, to_top: false, of: None }
    }

    pub fn area(mut self, left: f32, width: f32) -> Self {
        (self.left, self.width) = (left, width);
        self
    }

    pub fn margin(mut self, top: f32, bottom: f32) -> Self {
        self.margin = (top, bottom);
        self
    }

    pub fn bar(mut self) -> Self {
        self.bar = true;
        self
    }

    pub fn of(mut self, what: u64, tab: usize) -> Self {
        self.of = Some((what, tab));
        self
    }

    pub fn to_top(mut self, on: bool) -> Self {
        self.to_top = on;
        self
    }

    pub fn show(self, ui: &mut Ui, mut part: impl FnMut(&mut Ui, Part) -> f32) -> TilesOut {
        let id = ui.scope_id().with(("baldosas", self.name));
        let mut state: Heights = ui.data(|d| d.get_temp(id)).unwrap_or_default();
        let bar = if self.bar { ScrollBarVisibility::VisibleWhenNeeded } else { ScrollBarVisibility::AlwaysHidden };
        let mut area = ScrollArea::vertical().id_salt(self.name).auto_shrink(false).scroll_bar_visibility(bar);
        let new = self.of.is_some_and(|(what, _)| is_new(ui, self.name, what));
        let other_tab = self.of.is_some_and(|of| is_new(ui, "pestaña", of));
        if self.to_top || new {
            (area, state) = (area.vertical_scroll_offset(0.0), Heights::default());
        } else if other_tab {
            area = area.vertical_scroll_offset(state.offset.min((self.margin.0 + state.header - 64.0).max(0.0)));
        }
        let out = area
            .show_viewport(ui, |ui, view| {
                let page = ui.max_rect();
                let origin = page.min + vec2(self.left, 0.0);
                let wide = |y: f32| Rect::from_min_size(origin + vec2(0.0, y), vec2(self.width, f32::INFINITY));
                let top = self.margin.0;
                if state.header == 0.0 || view.top() < top + state.header {
                    state.header = place(ui, "cabecera", wide(top), |ui| part(ui, Part::Header));
                }
                let first = top + state.header;
                let rows = self.count.div_ceil(self.columns);
                let h = self.cell.y.max(1.0);
                let from = ((view.top() - first) / h).floor().max(0.0) as usize;
                let to = (((view.bottom() - first) / h).ceil().max(0.0) as usize).min(rows);
                for i in from * self.columns..(to * self.columns).min(self.count) {
                    let at = origin + vec2((i % self.columns) as f32 * self.cell.x, first + (i / self.columns) as f32 * h);
                    place(ui, i, Rect::from_min_size(at, self.cell), |ui| part(ui, Part::Cell(i)));
                }
                let end = first + rows as f32 * h;
                if state.footer == 0.0 || view.bottom() > end {
                    state.footer = place(ui, "pie", wide(end), |ui| part(ui, Part::Footer));
                }
                let total = end + state.footer + self.margin.1;
                ui.allocate_rect(Rect::from_min_size(page.min, vec2(page.width(), total)), Sense::hover());
                let moved = (state.offset - view.top()).abs() > 0.5;
                state.offset = view.top();
                TilesOut { left: total - view.bottom(), moved }
            })
            .inner;
        ui.data_mut(|d| d.insert_temp(id, state));
        out
    }
}

pub(crate) struct Arrows {
    pub size: f32,
    pub icon: f32,
    pub fill: Color32,
    pub hover: Color32,
    pub at: [Pos2; 2],
    pub jump: f32,
    pub ms: u32,
}

#[derive(Default)]
pub(crate) struct Strip {
    to: f32,
    ms: u32,
}

impl Strip {
    #[allow(clippy::too_many_arguments)]
    pub fn show(
        &mut self,
        ui: &mut Ui,
        name: &str,
        rect: Rect,
        widths: &[f32],
        spacing: f32,
        wheel: bool,
        arrows: &Arrows,
        mut cell: impl FnMut(&mut Ui, usize),
    ) -> f32 {
        let total = widths.iter().sum::<f32>() + spacing * widths.len().saturating_sub(1) as f32;
        let max = (total - rect.width()).max(0.0);
        let back = ui.interact(rect, ui.unique_id().with((name, "tira")), Sense::drag());
        let mut push = -back.drag_delta().x;
        if back.contains_pointer() {
            ui.input_mut(|i| {
                push -= i.smooth_scroll_delta.x;
                i.smooth_scroll_delta.x = 0.0;
                if wheel {
                    push -= std::mem::take(&mut i.smooth_scroll_delta.y);
                }
            });
        }
        if push != 0.0 {
            (self.to, self.ms) = (self.to + push, 1);
        }
        self.to = self.to.clamp(0.0, max);
        let x = anim::value(ui.ctx(), back.id.with("x"), self.to, self.ms.max(1), Ease::OutCubic);
        let mut inside = ui.new_child(UiBuilder::new().id_salt(name).max_rect(rect));
        inside.shrink_clip_rect(rect);
        let mut at = rect.left() - x;
        for (i, w) in widths.iter().enumerate() {
            if at + w > rect.left() && at < rect.right() {
                place(&mut inside, i, Rect::from_min_size(pos2(at, rect.top()), vec2(*w, rect.height())), |ui| cell(ui, i));
            }
            at += w + spacing;
        }
        for (k, (icon, more)) in [("chevron-left", x > 3.0), ("chevron-right", x < max - 3.0)].into_iter().enumerate() {
            if more {
                let b = IconButton::new(icon).size(arrows.size).icon_size(arrows.icon).fill(arrows.fill, arrows.hover);
                if place(ui, (name, icon), Rect::from_center_size(arrows.at[k], Vec2::splat(arrows.size)), |ui| ui.add(b)).clicked() {
                    let dir = if k == 0 { -1.0 } else { 1.0 };
                    (self.to, self.ms) = ((x + dir * rect.width() * arrows.jump).clamp(0.0, max), arrows.ms);
                    ui.ctx().request_repaint();
                }
            }
        }
        max - x
    }
}

pub(crate) fn tabs(ui: &mut Ui, corner: Pos2, items: &[(&str, &str)], current: usize, room: f32) -> Option<usize> {
    const HEIGHT: f32 = 44.0;
    let t = theme();
    let font = |on| text::font(15.0, if on { Bold } else { SemiBold });
    let needs: Vec<f32> =
        items.iter().enumerate().map(|(i, (label, _))| 24.0 + text::width(ui.painter(), label, font(i == current)).ceil()).collect();
    let gap = ((room - needs.iter().sum::<f32>()) / items.len().max(1) as f32).clamp(12.0, 40.0);
    let mut picked = None;
    let mut x = corner.x;
    for (i, (label, icon)) in items.iter().enumerate() {
        let on = i == current;
        let rect = Rect::from_min_size(pos2(x, corner.y), vec2(needs[i] + gap, HEIGHT));
        let r = touch_as(ui, rect, ("pestaña", *icon));
        r.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Tab, true, *label));
        let color = if on {
            t.text
        } else if r.hovered() {
            t.text_dim
        } else {
            t.text_mute
        };
        let p = ui.painter();
        Icon::new(icon).size(16.0).color(color).paint(p, pos2(x + gap / 2.0 + 8.0, rect.center().y));
        text::draw(p, pos2(x + gap / 2.0 + 24.0, rect.center().y), Align2::LEFT_CENTER, label, font(on), color);
        let k = anim::toggle(ui.ctx(), r.id.with("línea"), on, 180, Ease::OutCubic);
        if k > 0.0 {
            p.rect_filled(Rect::from_center_size(pos2(rect.center().x, rect.bottom() - 1.0), vec2(rect.width() * k, 2.0)), 1.0, t.text);
        }
        if r.clicked() {
            picked = Some(i);
        }
        x = rect.right();
    }
    picked
}

#[allow(clippy::too_many_arguments)]
pub(crate) fn touch_text(
    ui: &Ui,
    name: &str,
    pos: Pos2,
    align: Align2,
    s: &str,
    font: FontId,
    colors: [Color32; 2],
    width: f32,
) -> (Rect, Response) {
    let g = text::galley(ui.painter(), s, font.clone(), colors[0], width, 1);
    let r = touch_as(ui, align.anchor_size(pos, g.size()), name);
    let g = if r.hovered() { text::galley(ui.painter(), s, font, colors[1], width, 1) } else { g };
    (text::put(ui.painter(), pos, align, g), r)
}

pub(crate) fn rule(ui: &Ui, rect: Rect) {
    ui.painter().rect_filled(Rect::from_min_max(pos2(rect.left(), rect.bottom() - 1.0), rect.max), 0.0, theme().border_soft);
}

pub(crate) fn empty(ui: &mut Ui, area: Rect, icon: &str, title: &str, error: &str) -> bool {
    let t = theme();
    let failed = !error.is_empty();
    let w = (area.width() - 48.0).min(360.0);
    let p = ui.painter().clone();
    let title = Text::new(title).size(16.0).weight(Bold).align(Align::Center).layout(&p, w);
    let detail = failed.then(|| Text::new(error).size(12.0).color(t.text_mute).align(Align::Center).layout(&p, w));
    let mut height = 64.0 + 12.0 + title.size().y;
    if let Some(d) = &detail {
        height += 12.0 + d.size().y + 12.0 + 44.0;
    }
    let c = area.center();
    let mut y = (c.y - height / 2.0).round();
    p.circle_filled(pos2(c.x, y + 32.0), 32.0, t.surface_hi);
    let (icon, color) = if failed { ("alert", t.accent) } else { (icon, t.text_mute) };
    Icon::new(icon).size(28.0).color(color).paint(&p, pos2(c.x, y + 32.0));
    y += 76.0;
    let size = title.size().y;
    p.galley(pos2(c.x, y), title, t.text);
    y += size + 12.0;
    let Some(detail) = detail else { return false };
    let size = detail.size().y;
    p.galley(pos2(c.x, y), detail, t.text);
    y += size + 12.0;
    retry(ui, pos2(c.x, y))
}

pub(crate) fn retry(ui: &mut Ui, top: Pos2) -> bool {
    let w = retry_width(ui);
    let b = LkButton::new(tr!("Reintentar")).icon("refresh").secondary().width(w);
    place(ui, "reintentar", Rect::from_min_size(top - vec2(w / 2.0, 0.0), vec2(w, 44.0)), |ui| ui.add(b)).clicked()
}

pub(crate) fn retry_width(ui: &Ui) -> f32 {
    button_width(ui, tr!("Reintentar"))
}

pub(crate) fn button_width(ui: &Ui, label: &str) -> f32 {
    (text::width(ui.painter(), label, text::font(14.0, SemiBold)) + 65.0).ceil().max(140.0)
}

pub(crate) fn notice(ui: &Ui, center: Pos2, s: &str, size: f32) -> Response {
    let r = text::draw(ui.painter(), center, Align2::CENTER_CENTER, s, text::font(size, Regular), theme().text_mute);
    touch_as(ui, r, "aviso")
}

pub(crate) fn underline(ui: &Ui, rect: Rect, size: f32, color: Color32) {
    let y = (rect.top() + size * 1.12).round() + 0.5;
    ui.painter().hline(rect.x_range(), y, Stroke::new((size / 14.0).round().max(1.0), color));
}

pub(crate) fn columns(width: f32, each: f32, min: usize) -> (usize, f32) {
    let n = ((width / each).floor() as usize).max(min);
    (n, (width / n as f32).floor())
}

#[cfg(test)]
mod tests {
    use super::*;
    use egui::{Context, RawInput};

    #[test]
    fn cabecera_celdas_y_pie() {
        let ctx = Context::default();
        crate::install(&ctx);
        let (mut cells, mut out) = (Vec::new(), None);
        for i in 0..3 {
            let screen_rect = Some(Rect::from_min_size(Pos2::ZERO, vec2(400.0, 300.0)));
            ctx.run_ui(RawInput { time: Some(i as f64), screen_rect, ..Default::default() }, |ui| {
                cells.clear();
                let tiles = Tiles::new("x", 1000, 4, vec2(100.0, 50.0)).margin(10.0, 20.0);
                out = Some(tiles.show(ui, |ui, p| match p {
                    Part::Header => 90.0,
                    Part::Footer => 30.0,
                    Part::Cell(i) => {
                        cells.push((i, ui.max_rect().min));
                        0.0
                    }
                }));
            })
            .drop_without_applying_deltas();
        }
        assert_eq!((cells.len(), cells[5].0, cells[5].1), (16, 5, pos2(100.0, 150.0)));
        assert_eq!(out.unwrap().left, 12_500.0 + 150.0 - 300.0);
    }

    #[test]
    fn paginas_vacias_y_repetidas() {
        let items = |ids: &[&str]| ids.iter().map(|id| Item { id: id.to_string(), ..Default::default() }).collect::<Vec<_>>();
        let mut v = Viewer::default();
        v.page(items(&["1", "2", "2"]), "0", "10", true);
        v.page(vec![], "10", "20", true);
        assert!(v.feed.model.has_more && !v.feed.model.loading);
        v.page(items(&["2", "3"]), "20", "30", true);
        assert_eq!(v.videos().iter().map(|v| v.id.as_str()).collect::<Vec<_>>(), ["1", "2", "3"]);
        v.page(vec![], "30", "30", true);
        assert!(!v.feed.model.has_more);
        let asked = (0..100).take_while(|i| {
            v.page(vec![], &i.to_string(), &(i + 1).to_string(), true);
            v.feed.model.has_more
        });
        assert!(asked.count() < BLANK as usize);
    }

    #[test]
    fn esc_es_de_lo_que_esta_encima() {
        let ctx = Context::default();
        crate::install(&ctx);
        let mut cx = AppCtx::offline(&ctx);
        let mut v = Viewer::default();
        v.page(vec![Item { id: "1".into(), ..Default::default() }], "0", "1", false);
        v.open(0, &mut cx);
        let esc = |v: &mut Viewer, cx: &mut AppCtx| {
            let key =
                egui::Event::Key { key: Key::Escape, physical_key: None, pressed: true, repeat: false, modifiers: Default::default() };
            let screen_rect = Some(Rect::from_min_size(Pos2::ZERO, vec2(1000.0, 700.0)));
            ctx.run_ui(RawInput { events: vec![key], screen_rect, ..Default::default() }, |ui| _ = v.show(ui, cx))
                .drop_without_applying_deltas();
            v.is_open()
        };
        cx.under_image = true;
        assert!(esc(&mut v, &mut cx));
        (cx.under_image, cx.covered) = (false, true);
        assert!(esc(&mut v, &mut cx));
        cx.covered = false;
        assert!(!esc(&mut v, &mut cx));
    }

    #[test]
    fn cuando_se_pide_otra_pagina() {
        let near = TilesOut { left: 100.0, moved: false };
        let mut m = FeedModel::default();
        assert!(near.wants(600.0, &m, ""));
        assert!(!near.wants(600.0, &m, "falló") && TilesOut { moved: true, ..near }.wants(600.0, &m, "falló"));
        m.loading = true;
        assert!(!near.wants(600.0, &m, ""));
        assert_eq!(columns(1000.0, 210.0, 2), (4, 250.0));
    }
}
