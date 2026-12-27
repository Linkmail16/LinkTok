use crate::app::{AppCtx, Page};
use crate::clients::Event;
use crate::components::{LanguagePicker, LkButton, LkInput, Spinner, at, touch_as};
use crate::icons::Icon;
use crate::mirror;
use crate::paint;
use crate::text::{self, Bold, Regular, SemiBold, Text};
use crate::theme::theme;
use egui::{
    Align, Align2, CursorIcon, FontFamily, FontId, Key, Rect, ScrollArea, Sense, Stroke, TextEdit, TextureHandle, TextureOptions, Ui, pos2,
    vec2,
};
use lk_lang::{key, tr};
use lk_model::TwoFactorMethod;
use std::time::Duration;

const WIDTH: f32 = 340.0;
const GAP: f32 = 18.0;
const SCAN: &str = key!("Escanea el código con la app de TikTok");
const ENTERING: &str = key!("Entrando…");
const MONO: &str = "consolas";

#[derive(Clone, Copy, Debug, Default, PartialEq)]
enum Step {
    #[default]
    None,
    Choose,
    Code,
    Password,
}

#[derive(Default)]
struct Login {
    qr: Option<TextureHandle>,
    status: &'static str,
    error: String,
    step: Step,
    methods: Vec<TwoFactorMethod>,
    sent_to: String,
    resend_at: f64,
    busy: bool,
    cookies: bool,
    pasted: String,
    code: String,
    password: String,
    focus: bool,
    height: f32,
    languages: LanguagePicker,
    saved: Vec<lk_api::Saved>,
}

pub(crate) fn new(cx: &mut AppCtx) -> Box<dyn Page> {
    let mut l = Login::default();
    l.restart(cx);
    Box::new(l)
}

impl Login {
    fn restart(&mut self, cx: &AppCtx) {
        self.error.clear();
        (self.step, self.busy, self.qr) = (Step::None, false, None);
        self.status = key!("Generando código…");
        self.saved = cx.clients.api.accounts();
        cx.clients.api.start_qr_login();
    }

    fn wait(&mut self) {
        self.busy = true;
        self.error.clear();
    }

    fn send_code(&mut self, cx: &AppCtx) {
        if !self.code.trim().is_empty() && !self.busy {
            self.wait();
            cx.clients.api.submit_two_factor_code(&self.code);
        }
    }

    fn send_password(&mut self, cx: &AppCtx) {
        if !self.password.is_empty() && !self.busy {
            self.wait();
            cx.clients.api.submit_two_factor_password(&std::mem::take(&mut self.password));
        }
    }

    fn qr(&self, ui: &mut Ui) {
        let (row, _) = ui.allocate_exact_size(vec2(WIDTH, 232.0), Sense::hover());
        let r = Rect::from_center_size(row.center(), vec2(232.0, 232.0));
        ui.painter().rect_filled(r, 14.0, egui::Color32::WHITE);
        match &self.qr {
            Some(q) => {
                let uv = Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0));
                ui.painter().image(q.id(), r.shrink(10.0), uv, egui::Color32::WHITE);
            }
            None if self.error.is_empty() => Spinner::new().size(36.0).paint(ui.painter(), r.center()),
            None => {}
        }
    }

    fn choose(&mut self, ui: &mut Ui, cx: &AppCtx) {
        let t = theme();
        Text::new(tr!("Elige cómo quieres verificar tu identidad:")).size(13.0).show(ui);
        let mut picked = None;
        for (i, m) in self.methods.iter().enumerate() {
            ui.add_space(8.0);
            let (r, _) = ui.allocate_exact_size(vec2(WIDTH, 48.0), Sense::hover());
            let on = !self.busy && !m.rate_limited;
            let touch = ui.interact(r, ui.unique_id().with(("método", i)), if on { Sense::click() } else { Sense::hover() });
            let touch = if on { touch.on_hover_cursor(CursorIcon::PointingHand) } else { touch };
            let mut p = ui.painter().clone();
            p.multiply_opacity(if on { 1.0 } else { 0.5 });
            let border = if m.is_default { t.accent } else { t.border };
            paint::rect(&p, r, 10.0, if touch.hovered() { t.surface_hover } else { t.surface_hi }, Stroke::new(1.0, border));
            let icon = match m.kind {
                1 => "phone",
                2 => "mail",
                _ => "lock",
            };
            Icon::new(icon).size(18.0).color(t.text).paint(&p, pos2(r.left() + 23.0, r.center().y));
            let (x, w) = (r.left() + 44.0, r.width() - 56.0);
            let up = if m.rate_limited { 7.2 } else { 0.0 };
            text::elide(&p, pos2(x, r.center().y - up), Align2::LEFT_CENTER, &m.label, text::font(14.0, Regular), t.text, w);
            if m.rate_limited {
                text::elide(
                    &p,
                    pos2(x, r.center().y + 9.1),
                    Align2::LEFT_CENTER,
                    tr!("Demasiados intentos, prueba otro método"),
                    text::font(11.0, Regular),
                    t.text_mute,
                    w,
                );
            }
            if touch.clicked() {
                picked = Some(m.pseudo_id.clone());
            }
        }
        if self.busy {
            ui.add_space(8.0);
            let (r, _) = ui.allocate_exact_size(vec2(WIDTH, 22.0), Sense::hover());
            Spinner::new().size(22.0).paint(ui.painter(), r.center());
        }
        if let Some(id) = picked {
            self.wait();
            cx.clients.api.choose_two_factor_method(&id);
        }
    }

    fn code(&mut self, ui: &mut Ui, cx: &AppCtx) {
        let t = theme();
        let said = if self.sent_to.is_empty() {
            tr!("TikTok envió un código. Escríbelo aquí:").into()
        } else {
            tr!("TikTok envió un código a %1. Escríbelo aquí:", self.sent_to)
        };
        Text::new(said).size(13.0).show(ui);
        ui.add_space(10.0);
        let enter = self.field(ui, false);
        ui.add_space(10.0);
        let b = LkButton::new(if self.busy { tr!("Verificando…") } else { tr!("Verificar") }).width(WIDTH);
        if ui.add(b).clicked() || enter {
            self.send_code(cx);
        }
        ui.add_space(10.0);
        let left = (self.resend_at - ui.ctx().time()).ceil().max(0.0);
        if left > 0.0 {
            ui.ctx().request_repaint_after(Duration::from_millis(250));
        }
        let again = if left > 0.0 { tr!("Reenviar código en %1 s", left) } else { tr!("Reenviar código").into() };
        let small = || text::font(12.0, Regular);
        let other = self.methods.len() > 1;
        let a = text::width(ui.painter(), &again, small());
        let b = if other { text::width(ui.painter(), tr!("Usar otro método"), small()) } else { 0.0 };
        let stacked = other && a + b + GAP > WIDTH;
        let (row, _) = ui.allocate_exact_size(vec2(WIDTH, if stacked { 41.2 } else { 15.6 }), Sense::hover());
        let wide = if other && !stacked { a + GAP + b } else { a };
        let r = Rect::from_min_size(pos2(row.center().x - wide / 2.0, row.top()), vec2(a, 15.6));
        let on = left == 0.0 && !self.busy;
        let m = ui.interact(r, ui.unique_id().with("reenviar"), if on { Sense::click() } else { Sense::hover() });
        let m = if on { m.on_hover_cursor(CursorIcon::PointingHand) } else { m };
        let color = if left > 0.0 {
            t.text_mute
        } else if m.hovered() && on {
            t.text
        } else {
            t.text_dim
        };
        text::draw(ui.painter(), r.min, Align2::LEFT_TOP, &again, small(), color);
        if m.clicked() {
            self.wait();
            cx.clients.api.resend_two_factor_code();
        }
        if other {
            let at = if stacked { pos2(row.center().x - b / 2.0, r.bottom() + 10.0) } else { pos2(r.right() + GAP, r.top()) };
            self.other(ui, Rect::from_min_size(at, vec2(b, 15.6)));
        }
    }

    fn other(&mut self, ui: &Ui, r: Rect) {
        let t = theme();
        let m = touch_as(ui, r, "otro método");
        text::draw(
            ui.painter(),
            r.min,
            Align2::LEFT_TOP,
            tr!("Usar otro método"),
            text::font(12.0, Regular),
            if m.hovered() { t.text } else { t.text_dim },
        );
        if m.clicked() {
            self.error.clear();
            self.step = Step::Choose;
        }
    }

    fn field(&mut self, ui: &mut Ui, password: bool) -> bool {
        let input = if password {
            LkInput::new(&mut self.password).hint(tr!("Contraseña")).password()
        } else {
            LkInput::new(&mut self.code).hint(tr!("Código de 6 dígitos"))
        };
        let r = input.width(WIDTH).show(ui);
        if std::mem::take(&mut self.focus) {
            r.request_focus();
        }
        r.lost_focus() && ui.input(|i| i.key_pressed(Key::Enter))
    }

    fn password(&mut self, ui: &mut Ui, cx: &AppCtx) {
        Text::new(tr!("Escribe la contraseña de tu cuenta de TikTok para confirmar que eres tú:")).size(13.0).show(ui);
        ui.add_space(10.0);
        let enter = self.field(ui, true);
        ui.add_space(10.0);
        let b = LkButton::new(if self.busy { tr!("Verificando…") } else { tr!("Confirmar") }).width(WIDTH);
        if ui.add(b).clicked() || enter {
            self.send_password(cx);
        }
        if self.methods.len() > 1 {
            ui.add_space(10.0);
            let (row, _) = ui.allocate_exact_size(vec2(WIDTH, 15.6), Sense::hover());
            let w = text::width(ui.painter(), tr!("Usar otro método"), text::font(12.0, Regular));
            self.other(ui, Rect::from_center_size(row.center(), vec2(w, 15.6)));
        }
    }

    fn browser(&mut self, ui: &mut Ui, cx: &AppCtx) {
        let t = theme();
        let steps = [
            tr!("1. En el navegador, entra a tiktok.com con tu cuenta."),
            tr!("2. Con una extensión como Cookie-Editor, exporta las cookies (Export → JSON)."),
            tr!("3. Pégalas aquí. También sirve la línea \"Cookie:\" de las herramientas de desarrollador."),
        ]
        .join("\n");
        Text::new(steps).size(12.0).color(t.text_dim).line_height(1.2).show(ui);
        ui.add_space(10.0);
        let (r, back) = ui.allocate_exact_size(vec2(WIDTH, 120.0), Sense::click());
        let id = back.id.with("cookies");
        let on = ui.memory(|m| m.has_focus(id));
        paint::rect(ui.painter(), r, 10.0, t.surface_hi, Stroke::new(1.0, if on { t.accent } else { t.border }));
        let inner = r.shrink2(vec2(18.0, 14.0));
        mirror::island(ui, inner, |ui| {
            at(ui, inner, |ui| {
                ui.set_clip_rect(inner);
                ScrollArea::vertical().id_salt("cookies").auto_shrink(false).show(ui, |ui| {
                    let font = mono(ui);
                    let hint = format!(
                        "{}\n\n{}",
                        tr!("Pega aquí las cookies…"),
                        tr!("Sirve cualquier formato: JSON, cookies.txt, la cabecera Cookie o un cURL.")
                    );
                    let hint = egui::RichText::new(hint).font(font.clone()).color(t.text_mute);
                    let align = Align2([text::typing_align(&self.pasted), Align::TOP]);
                    let edit =
                        TextEdit::multiline(&mut self.pasted).align(align).id(id).font(font).text_color(t.text).frame(egui::Frame::NONE);
                    ui.add(edit.margin(egui::Margin::ZERO).desired_width(inner.width()).desired_rows(6).hint_text(hint));
                });
            })
        });
        if back.clicked() {
            ui.memory_mut(|m| m.request_focus(id));
        }
        ui.add_space(10.0);
        if ui.add(LkButton::new(tr!("Entrar con esta sesión")).width(WIDTH)).clicked() && !self.pasted.trim().is_empty() {
            self.error.clear();
            match cx.clients.api.import_browser_session(&self.pasted) {
                Ok(()) => {
                    self.status = ENTERING;
                    self.pasted.clear();
                }
                Err(e) => self.error = e,
            }
        }
        ui.add_space(10.0);
        let note = tr!("Las cookies dan acceso total a tu cuenta: no las compartas con nadie.");
        Text::new(note).size(11.0).color(t.text_mute).align(Align::Center).width(WIDTH).show(ui);
    }

    fn column(&mut self, ui: &mut Ui, cx: &AppCtx) {
        let t = theme();
        let line =
            |ui: &mut Ui, s: &str, size: f32, color| _ = Text::new(s).size(size).color(color).align(Align::Center).width(WIDTH).show(ui);
        let (row, _) = ui.allocate_exact_size(vec2(WIDTH, 72.0), Sense::hover());
        crate::logo::logo(ui.painter(), Rect::from_center_size(row.center(), vec2(72.0, 72.0)));
        ui.add_space(6.0);
        Text::new("LinkTok").size(36.0).weight(Bold).align(Align::Center).width(WIDTH).show(ui);
        ui.add_space(6.0);
        line(ui, tr!("Inicia sesión con el código QR"), 13.0, t.text_dim);
        ui.add_space(GAP);
        let plain = self.step == Step::None && !self.cookies;
        if plain {
            self.qr(ui);
            ui.add_space(GAP);
        }
        let status =
            if self.cookies && self.status != ENTERING { key!("Inicia sesión con las cookies de tu navegador") } else { self.status };
        if !status.is_empty() {
            line(ui, lk_lang::text(status), 13.0, t.text_dim);
            ui.add_space(GAP);
        }
        if plain {
            line(ui, tr!("Abre TikTok en el teléfono → Perfil → menú ≡ → Mi código QR → Escanear"), 11.0, t.text_mute);
            ui.add_space(GAP);
        }
        match self.step {
            Step::None => {}
            Step::Choose => self.choose(ui, cx),
            Step::Code => self.code(ui, cx),
            Step::Password => self.password(ui, cx),
        }
        if self.step != Step::None {
            ui.add_space(GAP);
        }
        if !self.error.is_empty() {
            line(ui, &self.error, 12.0, t.accent);
            ui.add_space(GAP);
        }
        if self.cookies {
            self.browser(ui, cx);
            ui.add_space(GAP);
        } else {
            let label = tr!("Generar otro código");
            let w = text::width(ui.painter(), label, text::font(14.0, SemiBold)) + 65.0;
            let (row, _) = ui.allocate_exact_size(vec2(WIDTH, 44.0), Sense::hover());
            if at(ui, Rect::from_center_size(row.center(), vec2(w, 44.0)), |ui| {
                ui.add(LkButton::new(label).icon("refresh").secondary().width(w))
            })
            .clicked()
            {
                self.restart(cx);
            }
            if self.step == Step::None {
                ui.add_space(GAP);
            }
        }
        if self.step == Step::None {
            let label = if self.cookies {
                format!("{} {}", if lk_lang::rtl() { "→" } else { "←" }, tr!("Volver al código QR"))
            } else {
                tr!("Usar la sesión del navegador").into()
            };
            let g = text::galley(ui.painter(), &label, text::font(13.0, Regular), egui::Color32::PLACEHOLDER, f32::INFINITY, 1);
            let (row, _) = ui.allocate_exact_size(vec2(WIDTH, g.size().y), Sense::hover());
            let r = Rect::from_center_size(row.center(), g.size());
            let m = touch_as(ui, r.expand(4.0), "otra forma");
            if m.hovered() {
                ui.painter().hline(r.x_range(), r.bottom() - 2.0, Stroke::new(1.0, t.text));
            }
            ui.painter().galley(r.min, g, if m.hovered() { t.text } else { t.text_dim });
            if m.clicked() {
                self.error.clear();
                self.cookies = !self.cookies;
                if !self.cookies {
                    self.restart(cx);
                }
            }
        }
        if self.step == Step::None && !self.cookies && !self.saved.is_empty() {
            ui.add_space(GAP * 1.5);
            line(ui, tr!("Cuentas guardadas"), 13.0, t.text_dim);
            ui.add_space(8.0);
            for a in &self.saved {
                if crate::accounts::account_row(ui, a, cx) {
                    self.status = ENTERING;
                    self.error.clear();
                    cx.clients.api.switch_account(&a.user.uid);
                }
            }
        }
    }
}

fn mono(ui: &Ui) -> FontId {
    let family = FontFamily::Name(MONO.into());
    if ui.fonts(|f| f.definitions().families.contains_key(&family)) {
        return FontId::new(11.0, family);
    }
    let dir = std::env::var_os("WINDIR").unwrap_or_else(|| r"C:\Windows".into());
    if let Ok(bytes) = std::fs::read(std::path::Path::new(&dir).join("Fonts").join("consola.ttf")) {
        use egui::epaint::text::{FontInsert, FontPriority, InsertFontFamily};
        let place = InsertFontFamily { family, priority: FontPriority::Highest };
        ui.ctx().add_font(FontInsert::new(MONO, egui::FontData::from_owned(bytes), vec![place]));
    }
    text::font(11.0, Regular)
}

impl Page for Login {
    fn event(&mut self, e: &Event, cx: &mut AppCtx) {
        if matches!(e, Event::Recovered) && self.qr.is_none() && self.step == Step::None && !self.cookies && !self.error.is_empty() {
            self.restart(cx);
        }
        use lk_api::Event::*;
        let Event::Api(e) = e else { return };
        match e {
            QrLoginQr { png, .. } => {
                self.status = SCAN;
                self.qr = image::load_from_memory(png).ok().map(|i| {
                    let i = i.to_rgba8();
                    let size = [i.width() as usize, i.height() as usize];
                    cx.ctx.load_texture("qr", egui::ColorImage::from_rgba_unmultiplied(size, i.as_raw()), TextureOptions::NEAREST)
                });
            }
            QrLoginStatus(s) => {
                let said = match s.as_str() {
                    "new" => SCAN,
                    "scanned" => key!("Código leído. Confirma en tu teléfono"),
                    "expired" => key!("El código caducó, generando otro…"),
                    "confirmed" => ENTERING,
                    "2fa" => key!("TikTok pide verificar tu identidad"),
                    "error" => key!("TikTok no respondió, reintentando…"),
                    _ => return,
                };
                self.status = said;
            }
            QrLoginTwoFactorMethods(methods) => {
                self.methods.clone_from(methods);
                (self.step, self.busy) = (Step::Choose, false);
                self.error.clear();
                self.status = key!("TikTok pide verificar que eres tú");
            }
            QrLoginTwoFactorCodeSent { contact, retry_seconds } => {
                (self.busy, self.step, self.focus) = (false, Step::Code, true);
                self.sent_to.clone_from(contact);
                self.resend_at = cx.ctx.time() + f64::from(*retry_seconds);
                self.error.clear();
                self.code.clear();
            }
            QrLoginTwoFactorPassword => {
                (self.busy, self.step, self.focus) = (false, Step::Password, true);
                self.error.clear();
                self.password.clear();
            }
            QrLoginTwoFactorError(m) => (self.busy, self.error) = (false, m.clone()),
            QrLoginTwoFactorResult { ok: true, .. } => {
                (self.busy, self.step, self.status) = (false, Step::None, key!("Verificado. Entrando…"))
            }
            QrLoginTwoFactorResult { message, .. } => (self.busy, self.error) = (false, message.clone()),
            LoginSuccess { .. } => self.status = key!("Sesión iniciada"),
            LoginError(m) | AccountError(m) => {
                self.error.clone_from(m);
                self.status = "";
            }
            _ => {}
        }
    }

    fn ui(&mut self, ui: &mut Ui, cx: &mut AppCtx) {
        let t = theme();
        let full = ui.max_rect();
        ui.painter().rect_filled(full, 0.0, t.bg);
        ui.interact(full, ui.unique_id().with("fondo"), Sense::click_and_drag());
        ui.painter().circle_filled(pos2(full.center().x, full.top() + 60.0), 180.0, t.accent_at(0.07));
        let top = (full.center().y - self.height / 2.0).max(full.top() + 12.0);
        let area = Rect::from_min_size(pos2((full.center().x - WIDTH / 2.0).round(), top.round()), vec2(WIDTH, f32::INFINITY));
        let used = at(ui, area, |ui| {
            ui.set_width(WIDTH);
            self.column(ui, cx);
            ui.min_rect().height()
        });
        if (used - self.height).abs() > 0.5 {
            self.height = used;
            ui.ctx().request_discard("centrar la entrada");
            ui.ctx().request_repaint();
        }

        let p = ui.painter().clone();
        let w = text::width(&p, lk_lang::name(), text::font(13.0, SemiBold));
        let r = Rect::from_min_size(pos2(full.right() - 18.0 - w - 48.0, full.top() + 18.0), vec2(w + 48.0, 36.0));
        let m = touch_as(ui, r, "idioma");
        p.rect_filled(r, 18.0, if m.hovered() { t.surface_hover } else { t.surface_hi });
        Icon::new("globe").size(16.0).color(t.text).paint(&p, pos2(r.left() + 20.0, r.center().y));
        text::draw(&p, pos2(r.left() + 36.0, r.center().y), Align2::LEFT_CENTER, lk_lang::name(), text::font(13.0, SemiBold), t.text);
        if m.clicked() {
            self.languages.open();
        }
        self.languages.show(ui.ctx(), cx);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::pages::settings::tests::{context, draw};

    #[test]
    fn cada_paso_se_dibuja() {
        let mut cx = context();
        let mut l = Login::default();
        l.restart(&cx);
        l.methods =
            vec![TwoFactorMethod { label: "Código por SMS".into(), rate_limited: true, ..Default::default() }, TwoFactorMethod::default()];
        for (step, cookies, seen) in [
            (Step::None, false, "Usar la sesión del navegador"),
            (Step::None, true, "Entrar con esta sesión"),
            (Step::Choose, false, "Demasiados intentos, prueba otro método"),
            (Step::Code, false, "Verificar"),
            (Step::Password, false, "Confirmar"),
        ] {
            (l.step, l.cookies) = (step, cookies);
            let words = draw(&mut l, &mut cx, 4);
            assert!(words.iter().any(|w| w == seen), "{seen}: {words:?}");
        }
    }

    #[test]
    fn verificacion_en_dos_pasos() {
        let ctx = egui::Context::default();
        let mut cx = AppCtx::offline(&ctx);
        let mut l = Login::default();
        l.restart(&cx);
        let mut go = |l: &mut Login, e| l.event(&Event::Api(e), &mut cx);
        use lk_api::Event::*;
        go(&mut l, QrLoginStatus("scanned".into()));
        assert_eq!(l.status, "Código leído. Confirma en tu teléfono");
        go(&mut l, QrLoginTwoFactorMethods(vec![TwoFactorMethod::default(); 2]));
        assert_eq!((l.step, l.status), (Step::Choose, "TikTok pide verificar que eres tú"));
        l.wait();
        go(&mut l, QrLoginTwoFactorCodeSent { contact: "a***@b.c".into(), retry_seconds: 60 });
        assert_eq!((l.step, l.busy, l.sent_to.as_str(), l.focus), (Step::Code, false, "a***@b.c", true));
        l.code = "123456".into();
        go(&mut l, QrLoginTwoFactorResult { ok: false, message: "Código incorrecto".into() });
        assert_eq!((l.step, l.error.as_str()), (Step::Code, "Código incorrecto"));
        go(&mut l, QrLoginTwoFactorPassword);
        assert_eq!((l.step, l.error.as_str()), (Step::Password, ""));
        go(&mut l, QrLoginTwoFactorResult { ok: true, message: String::new() });
        assert_eq!((l.step, l.status), (Step::None, "Verificado. Entrando…"));
        go(&mut l, LoginError("no".into()));
        assert_eq!((l.status, l.error.as_str()), ("", "no"));
    }
}
