use super::card::{self, paper};
use super::kit::{self, Canvas};
use super::model::or;
use crate::anim::{self, Ease};
use crate::app::AppCtx;
use crate::components::{LkButton, LkInput, Modal, at, touch_as};
use crate::paint;
use crate::text::{self, Bold, Regular, SemiBold};
use crate::theme::{argb, theme};
use egui::{Align2, Area, Color32, Id, Key, Modifiers, Order, Rect, Sense, Stroke, Ui, Vec2, pos2, vec2};
use lk_dm::{Extra, Message};
use lk_lang::{key, tr};

const DESIGNS: [(&str, &str); 5] = [
    ("normal", key!("Normal")),
    ("christmas", key!("Navidad")),
    ("newyear", key!("Año Nuevo")),
    ("valentines", key!("San Valentín")),
    ("ramadan", key!("Ramadán")),
];
const MAX_BODY: usize = 300;

#[derive(Clone, Copy, Debug, Default, PartialEq)]
enum Mode {
    #[default]
    Closed,
    Card,
    Banner,
    Read,
}

#[derive(Default)]
pub struct CardComposer {
    mode: Mode,
    design: &'static str,
    title: String,
    body: String,
    sign: String,
    can_reply: bool,
    focus: bool,
}

pub enum Made {
    Card { text: String, title: String, signature: String, design: &'static str },
    Banner { title: String, subtitle: String },
}

fn button_width(ui: &Ui, label: &str, icon: f32) -> f32 {
    (text::width(ui.painter(), label, text::font(14.0, SemiBold)) + icon + 40.0).max(140.0)
}

fn known(design: &str) -> &'static str {
    DESIGNS.iter().find(|d| d.0 == design).map_or("normal", |d| d.0)
}

impl CardComposer {
    pub fn write(&mut self, banner: bool, cx: &AppCtx) {
        let sign = cx.me.as_ref().map(|m| m.nickname.clone()).unwrap_or_default();
        *self = Self { mode: if banner { Mode::Banner } else { Mode::Card }, design: "normal", sign, focus: true, ..Default::default() };
        cx.ctx.request_repaint();
    }

    pub fn read(&mut self, m: &Message, can_reply: bool) {
        let (sign, design) = match &m.extra {
            Some(Extra::Card { signature, design }) => (signature.clone(), known(design)),
            _ => (String::new(), "normal"),
        };
        *self = Self { mode: Mode::Read, design, title: m.title.clone(), body: m.text.clone(), sign, can_reply, focus: false };
    }

    pub fn close(&mut self) {
        self.mode = Mode::Closed;
    }

    pub fn show(&mut self, cx: &AppCtx) -> Option<Made> {
        match self.mode {
            Mode::Closed => None,
            Mode::Read => {
                self.reading(cx);
                None
            }
            _ => {
                let mut open = true;
                let mut made = None;
                Modal::new("tarjeta nueva").width(420.0).style(20.0, 18.0).dim(argb(0x99000000)).show(&cx.ctx, &mut open, |ui| {
                    let w = ui.available_width();
                    let (r, _) = ui.allocate_exact_size(vec2(w, 24.0), Sense::hover());
                    let title = if self.mode == Mode::Banner { tr!("Tarjeta con título") } else { tr!("Tarjeta de felicitación") };
                    text::elide(ui.painter(), r.min, Align2::LEFT_TOP, title, text::font(18.0, Bold), theme().text, w - 30.0);
                    if kit::close_x(ui, pos2(r.right() - 9.0, r.center().y)) {
                        self.close();
                        return;
                    }
                    ui.add_space(12.0);
                    made = self.form(ui, w, cx);
                });
                if made.is_some() || !open {
                    self.close();
                }
                made
            }
        }
    }

    fn form(&mut self, ui: &mut Ui, w: f32, cx: &AppCtx) -> Option<Made> {
        let t = theme();
        let banner = self.mode == Mode::Banner;
        if banner {
            let id = ui.unique_id().with("muestra");
            let (title, body) = (or(&self.title, tr!("Título")).to_owned(), or(&self.body, tr!("Subtítulo")).to_owned());
            let min = ui.cursor().min + vec2((w - 300.0) / 2.0, 0.0);
            let size = card::banner(&mut Canvas::new(ui, id), min, &title, &body, &[], cx);
            ui.allocate_exact_size(vec2(w, size.y), Sense::hover());
        } else {
            self.paper(ui, w, false);
        }
        ui.add_space(12.0);
        if !banner {
            let (r, _) = ui.allocate_exact_size(vec2(w, 48.0), Sense::hover());
            let cell = (w - 24.0) / 5.0;
            for (i, (key, label)) in DESIGNS.into_iter().enumerate() {
                let b = Rect::from_min_size(pos2(r.left() + i as f32 * (cell + 6.0), r.top()), vec2(cell, 48.0));
                let hit = touch_as(ui, b, key);
                let on = self.design == key;
                let mut p = ui.painter().clone();
                p.multiply_opacity(if on || hit.hovered() { 1.0 } else { 0.65 });
                paint::rect(&p, b, 10.0, paper(key).paper, Stroke::new(2.0, if on { Color32::WHITE } else { Color32::TRANSPARENT }));
                let label = lk_lang::text(label);
                let room = vec2(cell - 6.0, 42.0);
                let fits = |size: &f32| {
                    let font = text::font(*size, SemiBold);
                    label.split_whitespace().all(|w| text::width(&p, w, font.clone()) <= room.x)
                        && text::galley(&p, label, font.clone(), Color32::WHITE, room.x, 9).size().y <= room.y
                };
                let font = text::font([11.0, 10.0, 9.0, 8.0].into_iter().find(fits).unwrap_or(7.0), SemiBold);
                let height = text::galley(&p, label, font.clone(), Color32::WHITE, room.x, 9).size().y;
                kit::put_centered(&p, b.center() - vec2(0.0, height / 2.0), label, font, Color32::WHITE, room.x, 9, 1.0);
                if hit.clicked() {
                    self.design = key;
                }
            }
            ui.add_space(12.0);
        }
        let title = ui.push_id("título", |ui| {
            LkInput::new(&mut self.title).hint(if banner { tr!("Título") } else { tr!("Saludo (opcional)") }).limit(120).width(w).show(ui)
        });
        ui.add_space(12.0);
        let body = ui.push_id("texto", |ui| {
            let hint = if banner { tr!("Subtítulo (opcional)") } else { tr!("Mensaje") };
            LkInput::new(&mut self.body).hint(hint).limit(MAX_BODY).rows(if banner { 1 } else { 3 }).width(w).show(ui)
        });
        if std::mem::take(&mut self.focus) {
            if banner { title.inner.request_focus() } else { body.inner.request_focus() }
        }
        ui.add_space(12.0);
        if banner {
            let s = tr!("Es la tarjeta de colecciones de TikTok: en el teléfono, al tocarla dirá que la colección no está disponible.");
            text::Text::new(s).size(11.0).color(t.text_mute).width(w).show(ui);
        } else {
            ui.push_id("firma", |ui| LkInput::new(&mut self.sign).hint(tr!("Firma (opcional)")).limit(120).width(w).show(ui));
        }
        ui.add_space(12.0);
        let (r, _) = ui.allocate_exact_size(vec2(w, 44.0), Sense::hover());
        let ready = !(if banner { &self.title } else { &self.body }).trim().is_empty() && super::input::connected(cx);
        let b = Rect::from_min_max(pos2(r.right() - button_width(ui, tr!("Enviar"), 25.0), r.top()), r.max);
        let sent = at(ui, b, |ui| ui.add(LkButton::new(tr!("Enviar")).icon("send").enabled(ready).faded(0.4))).clicked();
        let s = |s: &str| s.trim().to_owned();
        sent.then(|| {
            if banner {
                Made::Banner { title: s(&self.title), subtitle: s(&self.body) }
            } else {
                Made::Card { text: s(&self.body), title: s(&self.title), signature: s(&self.sign), design: self.design }
            }
        })
    }

    fn paper(&self, ui: &mut Ui, w: f32, reading: bool) {
        let look = paper(self.design);
        let p = ui.painter().clone();
        let inner = w - 60.0;
        let body = if reading || !self.body.is_empty() { self.body.as_str() } else { tr!("Tu mensaje") };
        let mut parts = vec![(look.emoji, 26.0, Regular, look.ink)];
        if !self.title.is_empty() {
            parts.push((&self.title, 14.0, SemiBold, look.accent));
        }
        parts.push((body, 21.0, Bold, look.ink));
        let height = |(s, size, weight, c): &(&str, f32, text::Weight, Color32)| {
            text::galley(&p, s, text::font(*size, *weight), *c, inner, 14).size().y
        };
        let sign = (!self.sign.is_empty()).then(|| kit::italic(&p, &self.sign, 13.0, Regular, look.ink, inner, 1));
        let total = parts.iter().map(|x| height(x) + 12.0).sum::<f32>() - 12.0 + sign.as_ref().map_or(0.0, |g| g.size().y + 12.0);
        let (r, _) = ui.allocate_exact_size(vec2(w, (total + 48.0).max(210.0)), Sense::hover());
        paint::rect(&p, r, 16.0, look.paper, Stroke::new(1.0, look.dark));
        paint::rect(&p, r.shrink(9.0), 10.0, Color32::TRANSPARENT, Stroke::new(1.0, look.accent.gamma_multiply(0.55)));
        let mut y = r.center().y - total / 2.0;
        for (i, (s, size, weight, color)) in parts.iter().enumerate() {
            let color = if i + 1 == parts.len() && self.body.is_empty() && !reading { color.gamma_multiply(0.5) } else { *color };
            y = kit::put_centered(&p, pos2(r.center().x, y), s, text::font(*size, *weight), color, inner, 14, 1.0).bottom() + 12.0;
        }
        if let Some(g) = sign {
            let mut p = p.clone();
            p.multiply_opacity(0.85);
            text::put(&p, pos2(r.center().x, y), Align2::CENTER_TOP, g);
        }
    }

    fn reading(&mut self, cx: &AppCtx) {
        let ctx = &cx.ctx;
        let screen = ctx.content_rect();
        let id = Id::unique("leer tarjeta");
        let area = Area::new(id).order(Order::Foreground).fixed_pos(screen.min).constrain(false).fade_in(false).sense(Sense::hover());
        let r = area.show(ctx, |ui| {
            let back = ui.allocate_rect(screen, Sense::click_and_drag());
            ui.painter().rect_filled(screen, 0.0, argb(0x99000000));
            let height: f32 = ctx.data(|d| d.get_temp(id)).unwrap_or(0.0);
            let min = pos2((screen.center().x - 190.0).round(), (screen.center().y - height / 2.0).round());
            let rect = Rect::from_min_size(min, vec2(380.0, height));
            ui.interact(rect.expand(20.0), id.with("papel"), Sense::click_and_drag());
            let mut child = ui.new_child(egui::UiBuilder::new().max_rect(Rect::from_min_size(min, vec2(380.0, f32::INFINITY))));
            child.set_opacity(if height == 0.0 { 0.0 } else { anim::toggle(ctx, id.with("entra"), true, 140, Ease::Linear) });
            self.paper(&mut child, 380.0, true);
            child.add_space(12.0);
            let (row, _) = child.allocate_exact_size(vec2(380.0, 44.0), Sense::hover());
            let mut right = row.right();
            let mut shut = false;
            if self.can_reply {
                let b = LkButton::new(tr!("Responder")).icon("mail");
                let w = button_width(&child, tr!("Responder"), 25.0);
                if at(&mut child, Rect::from_min_size(pos2(right - w, row.top()), vec2(w, 44.0)), |ui| ui.add(b)).clicked() {
                    let design = self.design;
                    self.write(false, cx);
                    self.design = design;
                    return false;
                }
                right -= w + 10.0;
            }
            let w = button_width(&child, tr!("Cerrar"), 0.0);
            let b = Rect::from_min_size(pos2(right - w, row.top()), vec2(w, 44.0));
            shut |= child.push_id("cerrar", |ui| at(ui, b, |ui| ui.add(LkButton::new(tr!("Cerrar")).secondary()))).inner.clicked();
            let now = child.min_rect().height();
            if (now - height).abs() > 0.5 {
                ctx.data_mut(|d| d.insert_temp(id, now));
                ctx.request_repaint();
            }
            ctx.input_mut(|i| i.smooth_scroll_delta = Vec2::ZERO);
            shut || back.clicked()
        });
        ctx.move_to_top(r.response.layer_id);
        if r.inner || ctx.input_mut(|i| i.consume_key(Modifiers::NONE, Key::Escape)) {
            self.close();
            ctx.data_mut(|d| d.remove_temp::<f32>(id));
        }
    }
}
