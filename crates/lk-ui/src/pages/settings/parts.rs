use crate::components::{Popup, Side, at, touch_as};
use crate::icons::Icon;
use crate::text::{self, Bold, Regular, SemiBold, Text};
use crate::theme::theme;
use chrono::{DateTime, Datelike, Local};
use egui::{Align2, Color32, Galley, Painter, Rect, ScrollArea, Sense, Stroke, Ui, UiBuilder, pos2, vec2};
use lk_lang::tr;
use std::hash::Hash;
use std::sync::Arc;

pub(super) fn title(ui: &mut Ui, title: &str, sub: &str) {
    Text::new(title).size(22.0).weight(Bold).show(ui);
    if !sub.is_empty() {
        ui.add_space(4.0);
        Text::new(sub).size(13.0).color(theme().text_mute).show(ui);
    }
    ui.add_space(26.0);
}

pub(super) fn head(ui: &mut Ui, title: &str) {
    Text::new(title).size(13.0).weight(SemiBold).color(theme().text_dim).show(ui);
    ui.add_space(18.0);
}

pub(crate) fn card(ui: &mut Ui, height: f32) -> Rect {
    let t = theme();
    let (r, _) = ui.allocate_exact_size(vec2(ui.available_width(), height), Sense::hover());
    ui.add_space(18.0);
    crate::paint::rect(ui.painter(), r, 14.0, t.surface, Stroke::new(1.0, t.border_soft));
    r
}

pub(crate) fn rule(p: &Painter, row: Rect) {
    p.hline((row.left() + 20.0)..=(row.right() - 20.0), row.top() + 0.5, Stroke::new(1.0, theme().border_soft));
}

pub(crate) struct Label {
    title: Arc<Galley>,
    sub: Option<Arc<Galley>>,
    gap: f32,
}

impl Label {
    pub fn new(p: &Painter, title: &str, sub: &str, width: f32) -> Self {
        let t = theme();
        let sub = (!sub.is_empty()).then(|| wrap(p, sub, 12.0, Regular, t.text_mute, width));
        Self { title: wrap(p, title, 14.0, Regular, t.text, width), sub, gap: 2.0 }
    }

    pub fn bold(p: &Painter, title: &str, sub: &str, width: f32) -> Self {
        Self { title: wrap(p, title, 14.0, SemiBold, theme().text, width), ..Self::new(p, "", sub, width) }
    }

    pub fn gap(mut self, v: f32) -> Self {
        self.gap = v;
        self
    }

    pub fn height(&self) -> f32 {
        self.title.size().y + self.sub.as_ref().map_or(0.0, |s| self.gap + s.size().y)
    }

    pub fn paint(self, p: &Painter, x: f32, y: f32) {
        let top = y - self.height() / 2.0;
        let under = text::put(p, pos2(x, top), Align2::LEFT_TOP, self.title).bottom();
        if let Some(sub) = self.sub {
            text::put(p, pos2(x, under + self.gap), Align2::LEFT_TOP, sub);
        }
    }
}

pub(super) fn need(p: &Painter, label: &str) -> f32 {
    text::width(p, label, text::font(14.0, SemiBold))
}

pub(crate) fn button(p: &Painter, label: &str) -> f32 {
    (need(p, label) + 40.0).max(140.0)
}

pub(crate) fn wrap(p: &Painter, s: &str, size: f32, weight: text::Weight, color: Color32, width: f32) -> Arc<Galley> {
    text::galley(p, s, text::font(size, weight), color, width, usize::MAX)
}

#[derive(Default)]
pub(super) struct Pick(Popup);
impl Pick {
    pub fn show(&mut self, ui: &mut Ui, r: Rect, name: &str, options: &[String], current: usize, on: bool) -> Option<usize> {
        let t = theme();
        let m = ui.interact(r, ui.unique_id().with(("desplegable", name)), if on { Sense::click() } else { Sense::hover() });
        let hot = on && m.hovered();
        crate::paint::rect(ui.painter(), r, 10.0, if hot { t.surface_hover } else { t.surface_hi }, Stroke::new(1.0, t.border));
        let shown = options.get(current).map_or("", String::as_str);
        text::elide(
            ui.painter(),
            pos2(r.left() + 14.0, r.center().y),
            Align2::LEFT_CENTER,
            shown,
            text::font(13.0, Regular),
            t.text,
            r.width() - 44.0,
        );
        Icon::new("chevron-down").size(15.0).color(t.text_dim).paint(ui.painter(), pos2(r.right() - 17.5, r.center().y));
        if on && m.clicked() {
            self.0.toggle(ui.ctx());
        }
        let mut picked = None;
        let height = (options.len() as f32 * 34.0).min(272.0);
        self.0.width(r.width()).style(4.0, 10.0);
        let anchor = Rect::from_min_max(r.min, r.max - vec2(0.0, 4.0));
        self.0.show(ui.ctx(), anchor, Side::Below, |ui| {
            let (area, _) = ui.allocate_exact_size(vec2(ui.available_width(), height), Sense::hover());
            at(ui, area, |ui| {
                ui.set_clip_rect(area);
                ScrollArea::vertical().auto_shrink(false).show(ui, |ui| {
                    for (i, o) in options.iter().enumerate() {
                        let (row, _) = ui.allocate_exact_size(vec2(ui.available_width(), 34.0), Sense::hover());
                        let m = touch_as(ui, row, i);
                        if m.hovered() {
                            ui.painter().rect_filled(row, 0.0, t.surface_hover);
                        }
                        text::elide(
                            ui.painter(),
                            pos2(row.left() + 12.0, row.center().y),
                            Align2::LEFT_CENTER,
                            o,
                            text::font(13.0, Regular),
                            t.text,
                            row.width() - 20.0,
                        );
                        if m.clicked() {
                            picked = Some(i);
                        }
                    }
                });
            });
        });
        if picked.is_some() {
            self.0.close();
        }
        picked
    }
}

pub(crate) struct Scrolled {
    pub offset: f32,
    pub max: f32,
}

pub(crate) fn rows(
    ui: &mut Ui,
    name: impl Hash + std::fmt::Debug,
    heights: &[f32],
    go: Option<f32>,
    key: impl Fn(usize) -> u64,
    mut row: impl FnMut(&mut Ui, usize, Rect),
) -> Scrolled {
    let total: f32 = heights.iter().sum();
    let mut area = ScrollArea::vertical().id_salt(name).auto_shrink(false);
    if let Some(y) = go {
        area = area.vertical_scroll_offset(y);
    }
    let out = area.show_viewport(ui, |ui, view| {
        let (origin, w) = (ui.max_rect().min, ui.available_width());
        ui.allocate_rect(Rect::from_min_size(origin, vec2(w, total)), Sense::hover());
        let mut y = 0.0;
        for (i, h) in heights.iter().enumerate() {
            if *h > 0.0 && y + h >= view.top() && y <= view.bottom() {
                let r = Rect::from_min_size(origin + vec2(0.0, y), vec2(w, *h));
                let mut child = ui.new_child(UiBuilder::new().id_salt(("fila", key(i))).max_rect(r));
                row(&mut child, i, r);
            }
            y += h;
        }
        view.height()
    });
    Scrolled { offset: out.state.unclamped_offset().y, max: (total - out.inner).max(0.0) }
}

pub(super) fn capital(s: &str) -> String {
    let mut c = s.chars();
    c.next().map_or(String::new(), |f| f.to_uppercase().chain(c).collect())
}

fn day_of(ms: i64) -> Option<chrono::NaiveDate> {
    Some(DateTime::from_timestamp_millis(ms).filter(|_| ms > 0)?.with_timezone(&Local).date_naive())
}

pub(super) fn day_key(ms: i64) -> String {
    day_of(ms).map_or("-".into(), |d| d.to_string())
}

pub(super) fn day_name(ms: i64) -> String {
    match day_of(ms) {
        Some(d) => day_from(ms, d, Local::now().date_naive()),
        None => tr!("Sin fecha").into(),
    }
}

fn day_from(ms: i64, d: chrono::NaiveDate, today: chrono::NaiveDate) -> String {
    let other = d.year() != today.year();
    match (today - d).num_days() {
        ..=0 => tr!("Hoy").into(),
        1 => tr!("Ayer").into(),
        _ if lk_lang::code() == "es" => capital(&lk_lang::date(ms, if other { "d 'de' MMMM 'de' yyyy" } else { "dddd d 'de' MMMM" })),
        _ if other => capital(&lk_lang::day_month(ms, true)),
        _ => capital(&tr!("%1, %2⟦día de la semana y fecha⟧", lk_lang::date(ms, "dddd"), lk_lang::day_month(ms, false))),
    }
}

pub(super) fn minutes(m: i64) -> String {
    match (m / 60, m % 60) {
        (0, m) => tr!("%1 min", m),
        (h, 0) => tr!("%1 h", h),
        (h, m) => tr!("%1 h %2 min", h, m),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::{NaiveDate, TimeZone};

    #[test]
    fn nombres_de_los_dias() {
        let today = NaiveDate::from_ymd_opt(2026, 12, 26).unwrap();
        let name = |y, m, d| {
            let day = NaiveDate::from_ymd_opt(y, m, d).unwrap();
            let ms = Local.from_local_datetime(&day.and_hms_opt(12, 0, 0).unwrap()).unwrap().timestamp_millis();
            day_from(ms, day, today)
        };
        assert_eq!(
            [name(2026, 12, 26), name(2026, 12, 25), name(2026, 12, 23), name(2025, 9, 3)],
            ["Hoy", "Ayer", "Miércoles 23 de diciembre", "3 de septiembre de 2025"]
        );
        assert_eq!(
            (day_name(0), minutes(192), minutes(180), minutes(5)),
            ("Sin fecha".into(), "3 h 12 min".into(), "3 h".into(), "5 min".into())
        );
        lk_lang::only_here(Some("en"));
        assert_eq!([name(2026, 12, 26), name(2026, 12, 23), name(2025, 9, 3)], ["Today", "Wednesday, Dec 23", "Sep 3, 2025"]);
        lk_lang::only_here(None);
    }
}
