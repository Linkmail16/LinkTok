use crate::app::AppCtx;
use crate::components::{IconButton, LkButton, Spinner, at, overlay, touch_as};
use crate::icons::Icon;
use crate::paint;
use crate::text::{self, Bold, Regular, SemiBold, Text};
use crate::theme::{argb, theme};
use egui::{
    Align, Align2, Color32, Context, CornerRadius, CursorIcon, Order, Rect, Sense, Stroke, TextureHandle, TextureOptions, Ui, pos2, vec2,
};
use lk_api::{Component, MouseAction, Place};
use lk_lang::tr;

const SIZE: egui::Vec2 = vec2(400.0, 520.0);

#[derive(Default)]
pub(crate) struct CaptchaView {
    texture: Option<TextureHandle>,
    seen: u64,
    pressed: bool,
    pub window: isize,
}

impl CaptchaView {
    pub fn show(&mut self, ctx: &Context, cx: &AppCtx, content: Rect) {
        let c = &cx.clients.captcha;
        let (pending, busy) = (c.pending(), c.busy());
        if pending && c.component() != Component::Fine {
            overlay(ctx, "captcha", Order::Foreground, ctx.content_rect(), |ui| self.component(ui, cx));
            return;
        }
        if busy && c.embedded() {
            overlay(ctx, "captcha", Order::Foreground, ctx.content_rect(), |ui| self.card(ui, cx));
            return;
        }
        (self.texture, self.seen, self.pressed) = (None, 0, false);
        if pending || busy {
            let w = (content.width() - 32.0).min(560.0);
            let height = if c.missing() && !busy { 116.0 + if c.command().is_some() { 26.0 } else { 0.0 } } else { 60.0 };
            let bar = Rect::from_min_size(pos2(content.center().x - w / 2.0, content.top() + 14.0), vec2(w, height));
            overlay(ctx, "aviso del captcha", Order::Foreground, bar, |ui| notice(ui, cx, bar, busy, self.window));
        }
    }

    fn card(&mut self, ui: &mut Ui, cx: &AppCtx) {
        let (t, c) = (theme(), &cx.clients.captcha);
        let (card, head) = frame(ui, cx, SIZE.y);
        let area = Rect::from_min_size(pos2(card.left() + 1.0, head.bottom()), SIZE);
        if c.native() {
            c.place(place(ui, area, self.window));
        }
        let no = c.frame_no();
        if no != self.seen
            && let Some(f) = c.frame()
        {
            self.seen = no;
            let image = egui::ColorImage::from_rgba_unmultiplied([f.width() as usize, f.height() as usize], f.as_raw());
            match &mut self.texture {
                Some(t) => t.set(image, TextureOptions::LINEAR),
                None => self.texture = Some(ui.ctx().load_texture("captcha", image, TextureOptions::LINEAR)),
            }
        }
        crate::mirror::island(ui, area, |ui| self.page(ui, cx, area));

        let label = tr!("¿No carga? Abrir en una ventana aparte");
        let font = text::font(12.0, Regular);
        let size = vec2(text::width(ui.painter(), label, font.clone()), 16.0);
        let link = Align2::CENTER_TOP.anchor_size(pos2(card.center().x, card.bottom() + 12.0), size);
        let r = touch_as(ui, link, "ventana");
        text::draw(ui.painter(), link.min, Align2::LEFT_TOP, label, font, if r.hovered() { t.text } else { t.text_mute });
        if r.hovered() {
            ui.painter().hline(link.x_range(), link.bottom(), Stroke::new(1.0, t.text));
        }
        if r.clicked() {
            c.reopen_in_window();
        }
    }

    fn component(&mut self, ui: &mut Ui, cx: &AppCtx) {
        let (t, c) = (theme(), &cx.clients.captcha);
        let browser = c.component() == Component::Missing { browser: true };
        let body = Text::new(tr!(
            "Es un componente gratuito de Microsoft que hace falta para resolver los captchas de TikTok. No pide permisos de administrador."
        ))
        .size(14.0)
        .line_height(1.3)
        .color(t.text_dim)
        .align(Align::Center)
        .width(SIZE.x - 56.0);
        let text = body.layout(ui.painter(), SIZE.x - 56.0).size().y;
        let (card, head) = frame(ui, cx, 64.0 + text + 24.0 + 44.0 + if browser { 52.0 } else { 0.0 } + 24.0);
        let title = pos2(card.center().x, head.bottom() + 38.0);
        text::draw(ui.painter(), title, Align2::CENTER_CENTER, tr!("Falta WebView2"), text::font(19.0, Bold), t.text);
        let id = ui.unique_id();
        body.show_in(ui, id.with("texto"), pos2(card.left() + 29.0, head.bottom() + 64.0), SIZE.x - 56.0);
        let row = |y: f32| Rect::from_min_size(pos2(card.left() + 29.0, y), vec2(SIZE.x - 56.0, 44.0));
        let main = row(head.bottom() + 64.0 + text + 24.0);
        if c.component() == Component::Installing {
            let label = tr!("Instalando WebView2…");
            let w = text::width(ui.painter(), label, text::font(14.0, SemiBold)) + 34.0;
            let left = main.center().x - w / 2.0;
            Spinner::new().size(22.0).paint(ui.painter(), pos2(left + 11.0, main.center().y));
            text::draw(ui.painter(), pos2(left + 34.0, main.center().y), Align2::LEFT_CENTER, label, text::font(14.0, SemiBold), t.text);
            return;
        }
        if at(ui, main, |ui| ui.add(LkButton::new(tr!("Instalar WebView2")).width(main.width()))).clicked() {
            c.install_component();
        }
        if browser {
            let other = row(main.bottom() + 8.0);
            if at(ui, other, |ui| ui.add(LkButton::new(tr!("Abrir en el navegador")).secondary().width(other.width()))).clicked() {
                c.use_browser();
            }
        }
    }

    fn page(&mut self, ui: &mut Ui, cx: &AppCtx, area: Rect) {
        let (t, c) = (theme(), &cx.clients.captcha);
        match &self.texture {
            _ if c.native() && c.shown() => _ = ui.painter().rect_filled(area.shrink2(vec2(0.0, 7.0)), 0.0, argb(0xff161616)),
            Some(tex) => {
                let uv = Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0));
                ui.painter().image(tex.id(), area, uv, Color32::WHITE);
            }
            None => {
                Spinner::new().size(28.0).paint(ui.painter(), area.center() - vec2(0.0, 14.0));
                let status = c.status();
                let status = if status.is_empty() { tr!("Cargando el captcha…") } else { &status };
                text::draw(
                    ui.painter(),
                    area.center() + vec2(0.0, 20.0),
                    Align2::CENTER_CENTER,
                    status,
                    text::font(13.0, Regular),
                    t.text_dim,
                );
            }
        }
        if c.native() {
            return;
        }
        let r = ui.interact(area, ui.unique_id().with("captcha"), Sense::click_and_drag());
        let (pos, moved, down, wheel) =
            ui.input(|i| (i.pointer.latest_pos(), i.pointer.is_moving(), i.pointer.primary_down(), i.smooth_scroll_delta()));
        if let Some(p) = pos.map(|p| p - area.min) {
            let (x, y) = (f64::from(p.x), f64::from(p.y));
            let on = r.is_pointer_button_down_on() && down;
            if on != self.pressed {
                self.pressed = on;
                c.mouse(if on { MouseAction::Press } else { MouseAction::Release }, x, y, on);
            } else if moved && (r.contains_pointer() || self.pressed) {
                c.mouse(MouseAction::Move, x, y, self.pressed);
            }
            if r.contains_pointer() && wheel != egui::Vec2::ZERO {
                c.wheel(x, y, f64::from(-wheel.x), f64::from(-wheel.y));
            }
        }
        if self.pressed {
            ui.ctx().set_cursor_icon(CursorIcon::Grabbing);
        }
    }
}

fn place(ui: &Ui, area: Rect, window: isize) -> Place {
    let k = ui.pixels_per_point();
    let px = |v: f32| (v * k).round() as i32;
    let (x, y) = (px(area.left()), px(area.top()));
    Place { window, x, y, w: px(area.right()) - x, h: px(area.bottom()) - y, scale: f64::from(k) }
}

fn frame(ui: &mut Ui, cx: &AppCtx, height: f32) -> (Rect, Rect) {
    let t = theme();
    let full = ui.max_rect();
    ui.painter().rect_filled(full, 0.0, argb(0xb3000000));
    ui.interact(full, ui.unique_id().with("fondo"), Sense::click_and_drag());
    let card = Rect::from_center_size(full.center(), vec2(SIZE.x + 2.0, height + 52.0));
    paint::rect(ui.painter(), card, 14.0, t.surface, Stroke::new(1.0, t.border));
    let head = Rect::from_min_size(card.min, vec2(card.width(), 50.0));
    Icon::new("shield").size(18.0).color(t.accent).paint(ui.painter(), pos2(head.left() + 25.0, head.center().y));
    text::draw(
        ui.painter(),
        pos2(head.left() + 44.0, head.center().y),
        Align2::LEFT_CENTER,
        tr!("Verificación de TikTok"),
        text::font(15.0, Bold),
        t.text,
    );
    let x = Rect::from_center_size(pos2(head.right() - 24.0, head.center().y), vec2(32.0, 32.0));
    if at(ui, x, |ui| ui.add(IconButton::new("x").size(32.0).icon_size(15.0).plain())).clicked() {
        cx.clients.captcha.dismiss();
    }
    ui.painter().hline(head.x_range(), head.bottom() - 0.5, Stroke::new(1.0, t.border_soft));
    (card, head)
}

fn notice(ui: &mut Ui, cx: &AppCtx, bar: Rect, busy: bool, window: isize) {
    let (t, c) = (theme(), &cx.clients.captcha);
    paint::rect(ui.painter(), bar, 14.0, t.surface_hi, Stroke::new(1.0, t.accent));
    let whole = bar;
    let bar = Rect::from_min_size(bar.min, vec2(bar.width(), 60.0));
    Icon::new("shield").size(20.0).color(t.accent).paint(ui.painter(), pos2(bar.left() + 26.0, bar.center().y));
    let close = Rect::from_center_size(pos2(bar.right() - 26.0, bar.center().y), vec2(32.0, 32.0));
    if at(ui, close, |ui| ui.add(IconButton::new("x").size(32.0).icon_size(15.0).plain())).clicked() {
        c.dismiss();
    }
    let mut right = close.left() - 4.0;
    if busy {
        Spinner::new().size(22.0).paint(ui.painter(), pos2(right - 11.0, bar.center().y));
        right -= 22.0;
    } else {
        let label = tr!("Resolver captcha");
        let g = text::galley(ui.painter(), label, text::font(13.0, SemiBold), Color32::WHITE, f32::INFINITY, 1);
        let b = Align2::RIGHT_CENTER.anchor_size(pos2(right, bar.center().y), vec2(g.size().x + 28.0, 34.0));
        let r = touch_as(ui, b, "resolver");
        ui.painter().rect_filled(b, 17.0, if r.hovered() { t.accent_hover } else { t.accent });
        text::put(ui.painter(), b.center(), Align2::CENTER_CENTER, g);
        if r.clicked() {
            c.place(place(ui, Rect::from_center_size(ui.ctx().content_rect().center(), SIZE), window));
            c.solve_embedded(SIZE.x as i32, SIZE.y as i32, f64::from(ui.pixels_per_point()));
        }
        right = b.left();
    }
    let (x, w) = (bar.left() + 48.0, right - bar.left() - 60.0);
    text::elide(
        ui.painter(),
        pos2(x, bar.center().y - 9.0),
        Align2::LEFT_CENTER,
        tr!("TikTok pide verificación"),
        text::font(14.0, Bold),
        t.text,
        w,
    );
    let status = c.status();
    let missing = c.missing() && !busy;
    let line = if status.is_empty() || missing { tr!("Resuelve el captcha para seguir usando la app") } else { &status };
    text::elide(ui.painter(), pos2(x, bar.center().y + 10.0), Align2::LEFT_CENTER, line, text::font(12.0, Regular), t.text_dim, w);
    if !missing {
        return;
    }
    let width = whole.width() - 64.0;
    let said = text::paragraph(ui.painter(), pos2(x, bar.bottom() - 2.0), &status, text::font(13.0, Regular), t.text, width, 3);
    if let Some(command) = c.command() {
        let r = Rect::from_min_size(pos2(x, said.bottom() + 6.0), vec2(width, 26.0));
        crate::mirror::island(ui, r, |ui| {
            let hit = touch_as(ui, r, "orden");
            ui.painter().rect_filled(r, 6.0, if hit.hovered() { t.surface_hover } else { t.surface });
            let font = egui::FontId::monospace(12.0);
            text::elide(ui.painter(), pos2(r.left() + 10.0, r.center().y), Align2::LEFT_CENTER, &command, font, t.text, width - 40.0);
            let done = hit.id.with("copiada");
            if hit.clicked() {
                ui.ctx().copy_text(command.clone());
                ui.data_mut(|d| d.insert_temp(done, true));
            }
            if ui.data(|d| d.get_temp(done)).unwrap_or(false) {
                Icon::new("check").size(14.0).color(t.accent).paint(ui.painter(), pos2(r.right() - 16.0, r.center().y));
            }
        });
    }
}

pub(crate) fn expired(ctx: &Context, title: &str, message: &str) -> bool {
    overlay(ctx, "estado de la cuenta", Order::Foreground, ctx.content_rect(), |ui| {
        let t = theme();
        let full = ui.max_rect();
        ui.painter().rect_filled(full, 0.0, argb(0x99000000));
        ui.interact(full, ui.unique_id().with("fondo"), Sense::click_and_drag());
        let w = 366.0 - 56.0;
        let title = Text::new(title).size(21.0).weight(Bold).align(Align::Center).width(w);
        let body = Text::new(message).size(15.0).line_height(1.25).color(t.text_dim).align(Align::Center).width(w);
        let (a, b) = (title.layout(ui.painter(), w).size().y, body.layout(ui.painter(), w).size().y);
        let card = Rect::from_center_size(full.center(), vec2(366.0, a + b + 18.0 * 2.0 + 8.0 + 26.0 + 56.0));
        paint::rect(ui.painter(), card, 12.0, t.surface_hi, Stroke::NONE);
        let min = card.min + vec2(28.0, 26.0);
        let id = ui.unique_id();
        title.show_in(ui, id.with("título"), min, w);
        body.show_in(ui, id.with("texto"), min + vec2(0.0, a + 18.0), w);
        let ok = Rect::from_min_max(pos2(card.left(), card.bottom() - 56.0), card.max);
        let r = touch_as(ui, ok, "aceptar");
        if r.hovered() {
            ui.painter().rect_filled(ok, CornerRadius { nw: 0, ne: 0, sw: 12, se: 12 }, t.surface_hover);
        }
        ui.painter().hline(ok.x_range(), ok.top() - 0.5, Stroke::new(1.0, t.border));
        text::draw(ui.painter(), ok.center(), Align2::CENTER_CENTER, tr!("Aceptar"), text::font(15.0, SemiBold), t.text);
        r.clicked()
    })
}
