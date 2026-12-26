use crate::app::AppCtx;
use crate::components::{self, touch_as};
use crate::icons::Icon;
use crate::text::{self, Regular, SemiBold, Weight};
use crate::theme::{rgb, theme};
use egui::epaint::TextShape;
use egui::text::{CCursor, CCursorRange, CharIndex, LayoutJob, TextFormat, TextWrapping};
use egui::text_edit::TextEditState;
use egui::{Align, Align2, Color32, CursorIcon, Galley, Id, Painter, Pos2, Rect, Response, Sense, Stroke, Ui, UiBuilder, Vec2, pos2, vec2};
use lk_lang::tr;
use std::fmt::Debug;
use std::hash::Hash;
use std::sync::Arc;

pub use crate::components::escaped;

pub fn act(cx: &AppCtx, what: &str, run: impl FnOnce(&lk_dm::Dm)) {
    if crate::dev::hooks().testing {
        println!("dev: no se manda: {what}");
        return;
    }
    run(&cx.clients.dm);
}

pub struct Canvas<'a> {
    pub ui: &'a mut Ui,
    pub p: Painter,
    pub live: bool,
    pub id: Id,
}

impl<'a> Canvas<'a> {
    pub fn new(ui: &'a mut Ui, id: Id) -> Self {
        let p = ui.painter().clone();
        Self { ui, p, live: true, id }
    }

    pub fn dry<R>(&mut self, f: impl FnOnce(&mut Canvas) -> R) -> R {
        let mut p = self.p.clone();
        p.set_invisible();
        f(&mut Canvas { ui: self.ui, p, live: false, id: self.id })
    }

    pub fn touch(&self, rect: Rect, name: impl Hash + Debug) -> Option<Response> {
        self.live.then(|| self.ui.interact(rect, self.id.with(name), Sense::click()).on_hover_cursor(CursorIcon::PointingHand))
    }

    pub fn text(&self, pos: Pos2, align: Align2, s: &str, size: f32, weight: Weight, color: Color32) -> Rect {
        text::draw(&self.p, pos, align, s, text::font(size, weight), color)
    }

    #[allow(clippy::too_many_arguments)]
    pub fn elide(&self, pos: Pos2, align: Align2, s: &str, size: f32, weight: Weight, color: Color32, width: f32) -> Rect {
        text::elide(&self.p, pos, align, s, text::font(size, weight), color, width)
    }

    #[allow(clippy::too_many_arguments)]
    pub fn centered(&self, center: f32, top: f32, s: &str, size: f32, weight: Weight, color: Color32, width: f32, lines: usize) -> f32 {
        put_centered(&self.p, pos2(center, top), s, text::font(size, weight), color, width, lines, 1.0).bottom()
    }
}

#[allow(clippy::too_many_arguments)]
pub fn put_centered(
    p: &Painter,
    pos: Pos2,
    s: &str,
    font: egui::FontId,
    color: Color32,
    width: f32,
    lines: usize,
    line_height: f32,
) -> Rect {
    let height = font.size * 1.3;
    let mut f = TextFormat { valign: Align::TOP, ..TextFormat::simple(font, color) };
    if line_height != 1.0 {
        f.line_height = Some((height * line_height).round());
    }
    let mut job = LayoutJob::single_section(s.to_owned(), f);
    job.wrap = TextWrapping { max_width: width.max(0.0), max_rows: lines, break_anywhere: false, overflow_character: Some('…') };
    job.halign = Align::Center;
    let g = p.layout_job(job);
    let rect = Rect::from_min_size(pos - vec2(g.size().x / 2.0, 0.0), g.size());
    p.galley(pos - vec2(0.0, 0.01), g, color);
    rect
}

pub fn italic(p: &Painter, s: &str, size: f32, weight: Weight, color: Color32, width: f32, lines: usize) -> Arc<Galley> {
    let f = TextFormat { valign: Align::TOP, italics: true, ..TextFormat::simple(text::font(size, weight), color) };
    let mut job = LayoutJob::single_section(s.to_owned(), f);
    job.wrap = TextWrapping { max_width: width.max(0.0), max_rows: lines, break_anywhere: lines == 1, overflow_character: Some('…') };
    p.layout_job(job)
}

pub fn first_line(s: &str) -> std::borrow::Cow<'_, str> {
    match s.split_once('\n') {
        Some((first, _)) => format!("{}…", first.trim_end_matches('\r')).into(),
        None => s.into(),
    }
}

pub fn fitted(p: &Painter, s: &str, size: f32, least: f32, weight: Weight, width: f32) -> egui::FontId {
    let wide = text::width(p, s, text::font(size, weight));
    text::font(if wide > width { (size * width / wide).floor().max(least) } else { size }, weight)
}

pub fn turned(p: &Painter, g: Arc<Galley>, pivot: Pos2, offset: Vec2, angle: f32, color: Color32) {
    let pos = pivot + egui::emath::Rot2::from_angle(angle) * offset;
    p.add(TextShape::new(pos, g, color).with_angle(angle));
}

pub fn over_photo(p: &Painter, content: Rect) {
    let r = content.expand2(vec2(7.0, 3.0));
    p.rect_filled(r, (r.height() / 2.0).min(12.0), crate::theme::alpha(theme().bg, 0.72));
}

pub fn selectable(ui: &mut Ui, id: Id, pos: Pos2, g: Arc<Galley>, color: Color32, highlight: Color32) -> Response {
    let rect = Rect::from_min_size(pos, g.size());
    crate::mirror::island(ui, rect, |ui| {
        let mut child = ui.new_child(UiBuilder::new().id_salt(id).max_rect(rect));
        child.visuals_mut().selection.bg_fill = highlight;
        let r = child.interact(rect, id, Sense::click_and_drag()).on_hover_cursor(CursorIcon::Text);
        egui::text_selection::LabelSelectionState::label_text_selection(
            &child,
            &r,
            pos - vec2(0.0, 0.01),
            text::natural(g),
            color,
            Stroke::NONE,
        );
        if r.secondary_clicked() {
            child.input_mut(|i| i.events.push(egui::Event::Copy));
        }
        r
    })
}

pub fn field(ui: &mut Ui, rect: Rect, id: Id, text: &mut String, hint: &str, size: f32, limit: usize) -> Response {
    let inner = Rect::from_center_size(rect.center(), vec2(rect.width(), (size * 1.3).ceil()));
    let mut edit = components::field(text, id, hint, size);
    if limit < usize::MAX {
        edit = edit.char_limit(limit);
    }
    components::type_in(ui, inner, edit)
}

pub fn search_box(ui: &mut Ui, rect: Rect, id: Id, text: &mut String, hint: &str) -> Response {
    let t = theme();
    let back = ui.interact(rect, id.with("fondo"), Sense::click()).on_hover_cursor(CursorIcon::Text);
    ui.painter().rect_filled(rect, rect.height() / 2.0, t.surface_hi);
    Icon::new("search").size(15.0).color(t.text_mute).paint(ui.painter(), pos2(rect.left() + 19.5, rect.center().y));
    let r = field(
        ui,
        Rect::from_min_max(pos2(rect.left() + 35.0, rect.top()), pos2(rect.right() - 12.0, rect.bottom())),
        id,
        text,
        hint,
        13.0,
        usize::MAX,
    );
    if back.clicked() {
        r.request_focus();
    }
    r
}

pub fn set_cursor(ctx: &egui::Context, id: Id, at: usize) {
    let mut s = TextEditState::load(ctx, id).unwrap_or_default();
    s.cursor.set_char_range(Some(CCursorRange::one(CCursor::new(CharIndex(at)))));
    s.store(ctx, id);
}

pub fn cursor(ctx: &egui::Context, id: Id) -> Option<usize> {
    Some(TextEditState::load(ctx, id)?.cursor.char_range()?.primary.index.0)
}

pub fn byte_at(text: &str, chars: usize) -> usize {
    text.char_indices().nth(chars).map_or(text.len(), |(b, _)| b)
}

pub type Entry<T> = (T, &'static str, &'static str, bool);
#[derive(Clone, Copy)]
pub struct MenuLook {
    height: f32,
    radius: f32,
    icon: f32,
    size: f32,
    label: f32,
    hover: Color32,
    danger: Color32,
}

impl MenuLook {
    pub fn chat() -> Self {
        Self { height: 38.0, radius: 8.0, icon: 10.0, size: 17.0, label: 38.0, hover: theme().surface_hi, danger: rgb(0xff4d5e) }
    }

    pub fn message() -> Self {
        Self { height: 38.0, radius: 8.0, icon: 10.0, size: 16.0, label: 36.0, hover: theme().surface_hover, danger: theme().accent }
    }

    pub fn plus() -> Self {
        Self { height: 40.0, radius: 9.0, icon: 11.0, size: 17.0, label: 40.0, hover: theme().surface_hover, danger: theme().accent }
    }
}

pub fn menu_width<T>(ctx: &egui::Context, items: &[Entry<T>], least: f32) -> f32 {
    let p = ctx.debug_painter();
    let wide = items.iter().map(|i| text::width(&p, i.2, text::font(14.0, Regular)).ceil() + 53.0).fold(least, f32::max);
    wide.min(ctx.content_rect().width() - 16.0)
}

pub fn menu_rows<T: Copy>(ui: &mut Ui, look: MenuLook, items: &[Entry<T>]) -> Option<T> {
    let mut picked = None;
    for (i, (value, icon, label, danger)) in items.iter().enumerate() {
        ui.add_space(if i > 0 { 2.0 } else { 0.0 });
        let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), look.height), Sense::hover());
        let r = touch_as(ui, rect, i);
        r.widget_info(|| egui::WidgetInfo::labeled(egui::Role::MenuItem, true, *label));
        let color = if *danger { look.danger } else { theme().text };
        let p = ui.painter();
        if r.hovered() {
            p.rect_filled(rect, look.radius, look.hover);
        }
        Icon::new(icon).size(look.size).color(color).paint_at(p, pos2(rect.left() + look.icon, rect.center().y), Align2::LEFT_CENTER);
        text::draw(p, pos2(rect.left() + look.label, rect.center().y), Align2::LEFT_CENTER, label, text::font(14.0, Regular), color);
        if r.clicked() {
            picked = Some(*value);
        }
    }
    picked
}

pub fn menu_question(ui: &mut Ui, question: &str, yes: &str, red: (Color32, Color32), quiet: (Color32, Color32)) -> Option<bool> {
    let t = theme();
    let (w, p) = (ui.available_width(), ui.painter().clone());
    let g = text::galley(&p, question, text::font(13.0, Regular), t.text, w - 16.0, usize::MAX);
    let height = 6.0 + g.size().y + 8.0 + 30.0 + 4.0;
    let (rect, _) = ui.allocate_exact_size(vec2(w, height), Sense::hover());
    text::put(&p, rect.min + vec2(8.0, 6.0), Align2::LEFT_TOP, g);
    let mut answer = None;
    let mut right = rect.right() - 4.0;
    for (label, value, (base, hover), color) in [(yes, true, red, Color32::WHITE), (tr!("Cancelar"), false, quiet, t.text)] {
        let width = text::width(&p, label, text::font(13.0, SemiBold)) + 24.0;
        let b = Rect::from_min_size(pos2(right - width, rect.bottom() - 34.0), vec2(width, 30.0));
        let r = touch_as(ui, b, label);
        p.rect_filled(b, 8.0, if r.hovered() { hover } else { base });
        text::draw(&p, b.center(), Align2::CENTER_CENTER, label, text::font(13.0, SemiBold), color);
        if r.clicked() {
            answer = Some(value);
        }
        right = b.left() - 6.0;
    }
    answer
}

pub fn close_x(ui: &Ui, at: Pos2) -> bool {
    Icon::new("x").size(18.0).color(theme().text_dim).paint(ui.painter(), at);
    touch_as(ui, Rect::from_center_size(at, vec2(30.0, 30.0)), "cerrar").clicked()
}

pub fn window() -> Option<lk_desktop::HWND> {
    lk_desktop::window::in_front()
}
