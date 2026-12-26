use crate::paint;
use crate::text::{self, SemiBold};
use crate::theme::{alpha, argb, theme};
use egui::{Align2, Color32, Painter, Pos2, Response, Sense, Ui, Vec2, Widget};
use std::f32::consts::{PI, TAU};

#[must_use]
#[derive(Clone, Copy)]
pub struct Spinner {
    size: f32,
    stroke: f32,
    color: Option<Color32>,
}

impl Default for Spinner {
    fn default() -> Self {
        Self::new()
    }
}

impl Spinner {
    pub fn new() -> Self {
        Self { size: 28.0, stroke: 2.5, color: None }
    }

    pub fn size(mut self, size: f32) -> Self {
        self.size = size;
        self
    }

    pub fn stroke(mut self, width: f32) -> Self {
        self.stroke = width;
        self
    }

    pub fn color(mut self, c: Color32) -> Self {
        self.color = Some(c);
        self
    }

    pub fn paint(self, p: &Painter, center: Pos2) {
        let color = self.color.unwrap_or(theme().accent);
        let r = self.size * 9.0 / 24.0;
        p.circle_stroke(center, r - self.stroke / 2.0, egui::Stroke::new(self.stroke, alpha(color, 0.18)));
        let a = ((p.ctx().time() / 0.8).fract() as f32) * TAU - PI / 2.0;
        paint::arc(p, center, r, self.stroke, a, a + PI / 2.0, color);
        crate::anim::keep(p.ctx());
    }
}

impl Widget for Spinner {
    fn ui(self, ui: &mut Ui) -> Response {
        let (rect, r) = ui.allocate_exact_size(Vec2::splat(self.size), Sense::hover());
        if ui.is_rect_visible(rect) {
            self.paint(ui.painter(), rect.center());
        }
        r
    }
}

#[must_use]
pub struct ProgressSpinner {
    size: f32,
    percent: Option<u32>,
}

impl ProgressSpinner {
    pub fn new(percent: Option<u32>) -> Self {
        Self { size: 46.0, percent }
    }

    pub fn size(mut self, size: f32) -> Self {
        self.size = size;
        self
    }

    pub fn paint(self, p: &Painter, center: Pos2) {
        p.circle_filled(center, self.size / 2.0, argb(0x8c000000));
        Spinner::new().size(self.size - 6.0).color(Color32::WHITE).paint(p, center);
        if let Some(v) = self.percent {
            let font = text::font((self.size * 0.24).round(), SemiBold);
            text::draw(p, center, Align2::CENTER_CENTER, &format!("{v}%"), font, Color32::WHITE);
        }
    }
}

impl Widget for ProgressSpinner {
    fn ui(self, ui: &mut Ui) -> Response {
        let (rect, r) = ui.allocate_exact_size(Vec2::splat(self.size), Sense::hover());
        self.paint(ui.painter(), rect.center());
        r
    }
}
