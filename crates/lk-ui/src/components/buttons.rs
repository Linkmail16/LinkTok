use super::Spinner;
use crate::anim::{self, Ease};
use crate::app::AppCtx;
use crate::icons::Icon;
use crate::state::AppState;
use crate::text::{self, SemiBold};
use crate::theme::{alpha, theme};
use egui::{Align2, Color32, CursorIcon, Id, Response, Sense, Stroke, Ui, Vec2, Widget, pos2, vec2};
use lk_model::User;

fn sense(enabled: bool) -> Sense {
    if enabled { Sense::click() } else { Sense::hover() }
}

#[must_use]
pub struct IconButton<'a> {
    icon: &'a str,
    size: f32,
    icon_size: f32,
    color: Option<Color32>,
    hover_color: Option<Color32>,
    filled: bool,
    base: Option<Color32>,
    hover: Option<Color32>,
    enabled: bool,
    busy: bool,
    spin: bool,
}

impl<'a> IconButton<'a> {
    pub fn new(icon: &'a str) -> Self {
        Self {
            icon,
            size: 40.0,
            icon_size: 20.0,
            color: None,
            hover_color: None,
            filled: false,
            base: None,
            hover: None,
            enabled: true,
            busy: false,
            spin: false,
        }
    }

    pub fn size(mut self, size: f32) -> Self {
        self.size = size;
        self
    }

    pub fn icon_size(mut self, size: f32) -> Self {
        self.icon_size = size;
        self
    }

    pub fn color(mut self, c: Color32) -> Self {
        self.color = Some(c);
        self
    }

    pub fn hover_color(mut self, c: Color32) -> Self {
        self.hover_color = Some(c);
        self
    }

    pub fn filled(mut self, on: bool) -> Self {
        self.filled = on;
        self
    }

    pub fn fill(mut self, base: Color32, hover: Color32) -> Self {
        (self.base, self.hover) = (Some(base), Some(hover));
        self
    }

    pub fn plain(self) -> Self {
        let t = theme();
        let c = self.color.unwrap_or(t.text_dim);
        self.fill(Color32::TRANSPARENT, t.tint).color(c)
    }

    pub fn enabled(mut self, on: bool) -> Self {
        self.enabled = on;
        self
    }

    pub fn busy(mut self, on: bool) -> Self {
        self.busy = on;
        self
    }

    pub fn spin(mut self, on: bool) -> Self {
        self.spin = on;
        self
    }
}

impl Widget for IconButton<'_> {
    fn ui(self, ui: &mut Ui) -> Response {
        let (rect, mut r) = ui.allocate_exact_size(Vec2::splat(self.size), sense(self.enabled));
        if self.enabled {
            r = r.on_hover_cursor(CursorIcon::PointingHand);
        }
        r.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, self.enabled, self.icon));
        if !ui.is_rect_visible(rect) {
            return r;
        }
        let t = theme();
        let base = self.base.unwrap_or(t.glass);
        let hot = self.enabled && r.hovered();
        let id = r.id;
        let fill = anim::color(ui.ctx(), id.with("c"), if hot { self.hover.unwrap_or(t.glass_hover) } else { base }, 120);
        let scale = anim::value(ui.ctx(), id.with("s"), if r.is_pointer_button_down_on() { 0.9 } else { 1.0 }, 90, Ease::OutQuad);
        let show = anim::value(ui.ctx(), id.with("o"), if self.enabled { 1.0 } else { 0.35 }, 150, Ease::Linear);
        let mut p = ui.painter().clone();
        p.multiply_opacity(show);
        p.circle_filled(rect.center(), self.size / 2.0 * scale, fill);
        let color = self.color.unwrap_or(if base == t.glass || base == t.glass_dark { t.on_media } else { t.text });
        let color = if hot { self.hover_color.unwrap_or(color) } else { color };
        if self.busy {
            Spinner::new().size((self.icon_size * 0.9).round()).color(color).paint(ui.painter(), rect.center());
        } else {
            let angle = if self.spin {
                anim::keep(ui.ctx());
                (ui.ctx().time() / 0.8).fract() as f32 * std::f32::consts::TAU
            } else {
                0.0
            };
            Icon::new(self.icon)
                .size(self.icon_size)
                .color(color)
                .filled(self.filled)
                .stroke(if self.icon == "dots" { 3.2 } else { 2.0 })
                .scale(scale)
                .angle(angle)
                .paint(&p, rect.center());
        }
        r
    }
}

#[derive(Clone, Copy, PartialEq)]
enum Look {
    Accent,
    Secondary,
    Glass,
}

#[must_use]
pub struct LkButton<'a> {
    text: &'a str,
    icon: &'a str,
    look: Look,
    accent: Option<Color32>,
    min: Vec2,
    width: Option<f32>,
    enabled: bool,
    faded: f32,
    busy: bool,
}

impl<'a> LkButton<'a> {
    pub fn new(text: &'a str) -> Self {
        Self {
            text,
            icon: "",
            look: Look::Accent,
            accent: None,
            min: vec2(140.0, 44.0),
            width: None,
            enabled: true,
            faded: 1.0,
            busy: false,
        }
    }

    pub fn icon(mut self, name: &'a str) -> Self {
        self.icon = name;
        self
    }

    pub fn secondary(mut self) -> Self {
        self.look = Look::Secondary;
        self
    }

    pub fn glass(mut self) -> Self {
        self.look = Look::Glass;
        self
    }

    pub fn accent(mut self, c: Color32) -> Self {
        self.accent = Some(c);
        self
    }

    pub fn min_size(mut self, w: f32, h: f32) -> Self {
        self.min = vec2(w, h);
        self
    }

    pub fn width(mut self, w: f32) -> Self {
        self.width = Some(w);
        self
    }

    pub fn enabled(mut self, on: bool) -> Self {
        self.enabled = on;
        self
    }

    pub fn faded(mut self, opacity: f32) -> Self {
        self.faded = opacity;
        self
    }

    pub fn busy(mut self, on: bool) -> Self {
        self.busy = on;
        self
    }
}

impl Widget for LkButton<'_> {
    fn ui(self, ui: &mut Ui) -> Response {
        let t = theme();
        let fg = if self.look == Look::Accent { Color32::WHITE } else { t.text };
        let label = text::galley(ui.painter(), self.text, text::font(14.0, SemiBold), fg, f32::INFINITY, 1);
        let lead = if self.icon.is_empty() { 0.0 } else { 25.0 };
        let inner = lead + label.size().x;
        let w = self.width.unwrap_or((inner + 40.0).max(self.min.x));
        let on = self.enabled && !self.busy;
        let (rect, r) = ui.allocate_exact_size(vec2(w, self.min.y), sense(on));
        let r = r.on_hover_cursor(CursorIcon::PointingHand);
        r.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, on, self.text));
        if !ui.is_rect_visible(rect) {
            return r;
        }
        let hot = r.hovered() && on;
        let accent = self.accent.unwrap_or(t.accent);
        let fill = match (self.look, hot) {
            (Look::Glass, h) => alpha(t.text, if h { 0.2 } else { 0.12 }),
            (Look::Secondary, h) => {
                if h {
                    t.surface_hover
                } else {
                    Color32::TRANSPARENT
                }
            }
            (Look::Accent, h) => {
                if h {
                    t.accent_hover
                } else {
                    accent
                }
            }
        };
        let fill = anim::color(ui.ctx(), r.id.with("c"), fill, 120);
        let scale = anim::value(ui.ctx(), r.id.with("s"), if r.is_pointer_button_down_on() { 0.97 } else { 1.0 }, 90, Ease::Linear);
        let border = if self.look == Look::Secondary { Stroke::new(1.0, t.border) } else { Stroke::NONE };
        let mut p = ui.painter().clone();
        p.multiply_opacity(if self.enabled { 1.0 } else { self.faded });
        let c = rect.center();
        crate::paint::rect(&p, egui::Rect::from_center_size(c, rect.size() * scale), 12.0, fill, border);
        if self.busy {
            Spinner::new().size(20.0).color(fg).paint(&p, c);
            return r;
        }
        let x = c.x - inner / 2.0;
        if lead > 0.0 {
            Icon::new(self.icon).size(17.0).color(fg).paint(&p, pos2(x + 8.5, c.y));
        }
        text::put(&p, pos2(x + lead, c.y), Align2::LEFT_CENTER, label);
        r
    }
}

#[must_use]
pub struct ActionButton<'a> {
    icon: &'a str,
    label: &'a str,
    active: bool,
    color: Option<Color32>,
    fill: bool,
}

impl<'a> ActionButton<'a> {
    pub fn new(icon: &'a str, label: &'a str) -> Self {
        Self { icon, label, active: false, color: None, fill: true }
    }

    pub fn active(mut self, on: bool) -> Self {
        self.active = on;
        self
    }

    pub fn color(mut self, c: Color32) -> Self {
        self.color = Some(c);
        self
    }

    pub fn outline(mut self) -> Self {
        self.fill = false;
        self
    }
}

pub fn pop(ctx: &egui::Context, id: Id) {
    anim::restart(ctx, id.with("pop"), 0.0);
}

impl Widget for ActionButton<'_> {
    fn ui(self, ui: &mut Ui) -> Response {
        let t = theme();
        let font = text::font(12.0, SemiBold);
        let color = if self.active { self.color.unwrap_or(t.accent) } else { t.on_media_dim };
        let height = 54.0 + 12.0 * 1.3;
        let (rect, _) = ui.allocate_exact_size(vec2(56.0, height), Sense::hover());
        let circle = egui::Rect::from_center_size(pos2(rect.center().x, rect.top() + 24.0), Vec2::splat(48.0));
        let r = super::touch_as(ui, circle, ("accion", self.icon));
        r.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, self.icon));
        if !ui.is_rect_visible(rect) {
            return r;
        }
        let ctx = ui.ctx().clone();
        let fill = anim::color(&ctx, r.id.with("c"), if r.hovered() { t.glass_hover } else { t.glass }, 120);
        let scale = anim::value(&ctx, r.id.with("s"), if r.is_pointer_button_down_on() { 0.9 } else { 1.0 }, 90, Ease::OutQuad);
        let k = anim::value(&ctx, r.id.with("pop"), 1.0, 330, Ease::Linear);
        let hop =
            if k < 1.0 / 3.0 { 1.0 + 0.35 * Ease::OutQuad.at(k * 3.0) } else { 1.35 - 0.35 * Ease::OutBack.at((k - 1.0 / 3.0) * 1.5) };
        let glyph = anim::color(&ctx, r.id.with("g"), if self.active { color } else { t.on_media }, 140);
        let label = anim::color(&ctx, r.id.with("l"), color, 140);
        let p = ui.painter();
        p.circle_filled(circle.center(), 24.0 * scale, fill);
        Icon::new(self.icon).color(glyph).filled(self.active && self.fill).scale(scale * hop).paint(p, circle.center());
        text::elide(p, pos2(rect.center().x, circle.bottom() + 6.0), Align2::CENTER_TOP, self.label, font, label, 72.0);
        r
    }
}

#[must_use]
pub struct Toggle {
    on: bool,
    busy: bool,
    enabled: bool,
}

impl Toggle {
    pub fn new(on: bool) -> Self {
        Self { on, busy: false, enabled: true }
    }

    pub fn busy(mut self, busy: bool) -> Self {
        self.busy = busy;
        self
    }

    pub fn enabled(mut self, on: bool) -> Self {
        self.enabled = on;
        self
    }
}

impl Widget for Toggle {
    fn ui(self, ui: &mut Ui) -> Response {
        let active = self.enabled && !self.busy;
        let (rect, mut r) = ui.allocate_exact_size(vec2(44.0, 26.0), sense(active));
        if active {
            r = r.on_hover_cursor(CursorIcon::PointingHand);
        }
        r.widget_info(|| egui::WidgetInfo::selected(egui::Role::Switch, active, self.on, ""));
        let t = theme();
        let k = anim::toggle(ui.ctx(), r.id.with("x"), self.on, 150, Ease::OutCubic);
        let fill = anim::color(ui.ctx(), r.id.with("c"), if self.on { t.accent } else { t.line }, 150);
        let mut p = ui.painter().clone();
        p.multiply_opacity(if self.enabled { 1.0 } else { 0.4 });
        p.rect_filled(rect, 13.0, fill);
        let knob = pos2(rect.left() + 13.0 + 18.0 * k, rect.center().y);
        p.circle_filled(knob, 10.0, Color32::WHITE);
        if self.busy {
            Spinner::new().size(14.0).stroke(1.6).color(t.accent).paint(&p, knob);
        }
        r
    }
}

#[must_use]
pub struct FollowButton<'a> {
    user: &'a User,
    small: bool,
}

impl<'a> FollowButton<'a> {
    pub fn new(user: &'a User) -> Self {
        Self { user, small: false }
    }

    pub fn small(mut self) -> Self {
        self.small = true;
        self
    }

    pub fn visible(user: &User, cx: &AppCtx) -> bool {
        let me = cx.me.as_ref().is_some_and(|m| m.uid == user.uid);
        !user.uid.is_empty() && !me && !matches!(cx.state.relation_of(&user.uid, user.relation), 4 | 5)
    }

    fn label(state: i32) -> &'static str {
        match state {
            1 => lk_lang::tr!("Siguiendo⟦botón: ya la sigo⟧"),
            2 => lk_lang::tr!("Amigos"),
            3 => lk_lang::tr!("Solicitado"),
            6 => lk_lang::tr!("Seguir también"),
            _ => lk_lang::tr!("Seguir"),
        }
    }

    fn size(&self, p: &egui::Painter, label: &str) -> Vec2 {
        let (min, pad, h, px) = if self.small { (84.0, 24.0, 30.0, 12.0) } else { (112.0, 32.0, 40.0, 14.0) };
        vec2((text::width(p, label, text::font(px, SemiBold)) + pad).max(min), h)
    }

    pub fn width(&self, ui: &Ui, cx: &AppCtx) -> f32 {
        self.size(ui.painter(), Self::label(cx.state.relation_of(&self.user.uid, self.user.relation))).x
    }

    pub fn show(self, ui: &mut Ui, cx: &mut AppCtx) -> Option<Response> {
        if !Self::visible(self.user, cx) {
            return None;
        }
        let t = theme();
        let state = cx.state.relation_of(&self.user.uid, self.user.relation);
        let following = AppState::is_following(state);
        let size = self.size(ui.painter(), Self::label(state));
        let (mut rect, r) = ui.allocate_exact_size(size, Sense::click());
        let r = r.on_hover_cursor(CursorIcon::PointingHand);
        let hot = r.hovered();
        let label = match (following && hot, state) {
            (true, 3) => lk_lang::tr!("Cancelar"),
            (true, _) => lk_lang::tr!("Dejar de seguir"),
            _ => Self::label(state),
        };
        let extra = (self.size(ui.painter(), label).x - size.x).max(0.0);
        if self.small {
            rect.min.x -= extra;
        } else {
            rect.max.x += extra;
        }
        let fill = match (following, hot) {
            (true, true) => t.surface_hover,
            (true, false) => t.surface_hi,
            (false, true) => t.accent_hover,
            (false, false) => t.accent,
        };
        let fill = anim::color(ui.ctx(), r.id.with("c"), fill, 120);
        let border = if following { Stroke::new(1.0, t.border) } else { Stroke::NONE };
        let p = ui.painter();
        crate::paint::rect(p, rect, if self.small { 8.0 } else { 10.0 }, fill, border);
        r.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, label));
        let font = text::font(if self.small { 12.0 } else { 14.0 }, SemiBold);
        text::draw(p, rect.center(), Align2::CENTER_CENTER, label, font, if following { t.text } else { Color32::WHITE });
        if r.clicked() {
            cx.follow(self.user, !following);
        }
        Some(r)
    }
}
