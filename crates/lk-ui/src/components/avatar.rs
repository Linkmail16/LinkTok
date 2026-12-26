use crate::app::AppCtx;
use crate::icons::Icon;
use crate::images::{Images, Img};
use crate::paint;
use crate::state::Story;
use crate::theme::{rgb, theme};
use egui::{Color32, CursorIcon, Painter, Pos2, Rect, Response, Sense, Stroke, Ui, Vec2};

#[must_use]
pub struct Avatar<'a> {
    url: &'a str,
    size: f32,
    border: Stroke,
    story: Option<&'a str>,
    gap: f32,
    thick: f32,
    sense: Sense,
}

impl<'a> Avatar<'a> {
    pub fn new(url: &'a str) -> Self {
        Self { url, size: 40.0, border: Stroke::NONE, story: None, gap: 2.0, thick: 2.0, sense: Sense::hover() }
    }

    pub fn size(mut self, size: f32) -> Self {
        self.size = size;
        self
    }

    pub fn border(mut self, width: f32, color: Color32) -> Self {
        self.border = Stroke::new(width, color);
        self
    }

    pub fn story(mut self, uid: &'a str) -> Self {
        self.story = Some(uid);
        self
    }

    pub fn ring(mut self, gap: f32, thick: f32) -> Self {
        (self.gap, self.thick) = (gap, thick);
        self
    }

    pub fn button(mut self) -> Self {
        self.sense = Sense::click();
        self
    }

    pub fn show(self, ui: &mut Ui, cx: &AppCtx) -> Response {
        let (rect, mut r) = ui.allocate_exact_size(Vec2::splat(self.size), self.sense);
        if self.sense.senses_click() {
            r = r.on_hover_cursor(CursorIcon::PointingHand);
        }
        if ui.is_rect_visible(rect.expand(6.0)) {
            self.paint(ui.painter(), rect.center(), cx);
        }
        r
    }

    pub fn paint(&self, p: &Painter, center: Pos2, cx: &AppCtx) {
        if let Some(uid) = self.story.filter(|u| !u.is_empty() && *u != "0") {
            cx.clients.services.ask_stories(uid);
            story_ring(p, center, self.size, self.gap, self.thick, cx.state.story_of(uid));
        }
        self.paint_photo(p, center, &cx.images);
    }

    pub fn paint_photo(&self, p: &Painter, center: Pos2, images: &Images) {
        let t = theme();
        let rect = Rect::from_center_size(center, Vec2::splat(self.size));
        match images.cover(self.url, rect.size()) {
            Img::Ready(r) => {
                paint::image(p, rect, self.size / 2.0, r.texture.id(), r.texture.size_vec2(), Color32::WHITE);
            }
            _ => {
                p.circle_filled(center, self.size / 2.0, t.surface_hi);
                Icon::new("user").size((self.size * 0.5).round()).color(t.text_mute).paint(p, center);
            }
        }
        if self.border.width > 0.0 {
            p.circle_stroke(center, self.size / 2.0 - self.border.width, self.border);
        }
    }
}

pub fn story_ring(p: &Painter, center: Pos2, size: f32, gap: f32, thick: f32, story: Story) {
    let (a, b) = match story {
        Story::None => return,
        Story::New => (rgb(0x16a8ff), rgb(0x0ff5b0)),
        Story::Seen => (rgb(0x6b6b76), rgb(0x6b6b76)),
    };
    paint::ring(p, center, size / 2.0 + gap + thick, thick, a, b);
}
