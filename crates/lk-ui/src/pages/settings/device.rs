use super::parts::{Label, Pick, button, card, head, need, rule, title};
use crate::app::AppCtx;
use crate::components::{LanguagePicker, LkButton, Toggle, at, touch_as};
use crate::text::{self, Regular, Text};
use crate::theme::theme;
use egui::{Align2, Color32, Rect, Stroke, Ui, pos2, vec2};
use lk_api::prefs::Notify;
use lk_lang::{key, tr};

type Field = fn(&mut Notify) -> &mut bool;
const NOTIFY: [(&str, &str, Field); 11] = [
    (key!("Mensajes directos"), "", |n| &mut n.messages),
    (key!("Solicitudes de mensaje"), "", |n| &mut n.requests),
    (key!("Mostrar el texto del mensaje"), key!("Si lo apagas, solo dice quién te escribió"), |n| &mut n.preview),
    (key!("Rachas por vencer"), key!("Cuando quedan 3 h y en la última hora"), |n| &mut n.streaks),
    (key!("Comentarios y respuestas"), "", |n| &mut n.comments),
    (key!("Menciones"), "", |n| &mut n.mentions),
    (key!("Nuevos seguidores"), "", |n| &mut n.follows),
    (key!("Me gusta"), "", |n| &mut n.likes),
    (key!("Avisos de TikTok"), "", |n| &mut n.system),
    (key!("Sonido⟦que los avisos suenen⟧"), "", |n| &mut n.sound),
    (key!("Avisar también con la app abierta"), key!("Si no estás mirando esa sección"), |n| &mut n.when_active),
];

pub(super) fn notices(ui: &mut Ui, cx: &mut AppCtx) {
    title(ui, tr!("Notificaciones"), tr!("Elige qué avisos quieres recibir."));
    head(ui, tr!("Avisos en esta PC"));
    let w = ui.available_width() - 100.0;
    let translated = |s: &'static str| if s.is_empty() { "" } else { lk_lang::text(s) };
    let labels: Vec<Label> = NOTIFY.iter().map(|n| Label::new(ui.painter(), lk_lang::text(n.0), translated(n.1), w)).collect();
    let heights: Vec<f32> =
        NOTIFY.iter().zip(&labels).map(|(n, l)| (l.height() + 24.0).max(if n.1.is_empty() { 56.0 } else { 64.0 })).collect();
    let area = card(ui, heights.iter().sum::<f32>() + 8.0);
    let mut y = area.top() + 4.0;
    for (i, ((name, _, field), (label, height))) in NOTIFY.into_iter().zip(labels.into_iter().zip(heights)).enumerate() {
        let row = Rect::from_min_size(pos2(area.left(), y), vec2(area.width(), height));
        y = row.bottom();
        if i > 0 {
            rule(ui.painter(), row);
        }
        let on = *field(&mut cx.settings.notify);
        if switch(ui, row, name, label, on) {
            *field(&mut cx.settings.notify) = !on;
            cx.settings.save();
        }
    }
    head(ui, tr!("Reproducción"));
    let on = cx.settings.playback.afk_minutes > 0;
    let sub = tr!("Tras 3 min sin mover el mouse ni el teclado, para no contar videos que no viste");
    let away = Label::new(ui.painter(), tr!("Pausar si no estoy en la PC"), sub, w);
    let sub = tr!("La descripción y los textos que van encima del video, en el idioma de la app");
    let translate = Label::new(ui.painter(), tr!("Traducir videos automáticamente"), sub, w);
    let [first, mut second] = [&away, &translate].map(|l| (l.height() + 24.0).max(64.0));
    if !crate::shared::translate_ready() {
        second = 0.0;
    }
    let area = card(ui, first + second + 8.0);
    let row = Rect::from_min_size(area.min + vec2(0.0, 4.0), vec2(area.width(), first));
    if switch(ui, row, "ausente", away, on) {
        cx.settings.playback.afk_minutes = if on { 0 } else { 3 };
        cx.settings.save();
    }
    if second == 0.0 {
        return;
    }
    let row = Rect::from_min_size(row.left_bottom(), vec2(area.width(), second));
    rule(ui.painter(), row);
    let on = cx.settings.playback.translate;
    if switch(ui, row, "traducir", translate, on) {
        cx.settings.playback.translate = !on;
        cx.settings.save();
    }
}

fn switch(ui: &mut Ui, row: Rect, name: &str, label: Label, on: bool) -> bool {
    label.paint(ui.painter(), row.left() + 20.0, row.center().y);
    let r = Rect::from_center_size(pos2(row.right() - 42.0, row.center().y), vec2(44.0, 26.0));
    at(ui, r, |ui| ui.push_id(name, |ui| ui.add(Toggle::new(on))).inner).clicked()
}

fn guard(ui: &mut Ui, cx: &mut AppCtx) {
    head(ui, tr!("Protección de la cuenta"));
    let w = ui.available_width();
    let sub = tr!(
        "Con una VPN o un proxy, TikTok puede creer que robaron tu cuenta y cerrar tus sesiones. LinkTok se pone en pausa y te pregunta."
    );
    let label = Label::new(ui.painter(), tr!("Avisar si la conexión cambia de país"), sub, w - 100.0);
    let row = card(ui, (label.height() + 24.0).max(64.0) + 8.0).shrink2(vec2(0.0, 4.0));
    let on = cx.settings.app.guard_country;
    if switch(ui, row, "país", label, on) {
        cx.settings.app.guard_country = !on;
        cx.settings.save();
        if cx.clients.api.has_session() {
            cx.clients.watch_country();
        }
    }
}

const QUALITIES: [i32; 4] = [0, 1080, 720, 540];
const LIMITS: [i32; 5] = [256, 512, 1024, 2048, 5120];

fn cache_bytes(cx: &AppCtx) -> u64 {
    cx.media.cache_bytes() + cx.images.disk_bytes() + cx.clients.dm.cache_bytes()
}

fn support(ui: &mut Ui) {
    head(ui, tr!("Apoya LinkTok"));
    let label = Label::new(
        ui.painter(),
        tr!("¿Te gusta LinkTok?"),
        tr!("Es gratis. Una estrella en GitHub ayuda a que más gente lo encuentre."),
        ui.available_width() - 40.0,
    );
    let height = label.height();
    let area = card(ui, height + 86.0);
    label.paint(ui.painter(), area.left() + 20.0, area.top() + 18.0 + height / 2.0);
    let (star, follow) = (tr!("Dar una estrella"), tr!("Seguir en GitHub"));
    let mut x = area.left() + 20.0;
    for (name, icon, page) in [(star, "star", lk_update::REPO), (follow, "user-plus", crate::credits::author())] {
        let w = need(ui.painter(), name) + 65.0;
        let r = Rect::from_min_size(pos2(x, area.top() + height + 32.0), vec2(w, 38.0));
        x = r.right() + 10.0;
        let b = LkButton::new(name).icon(icon).width(w).min_size(w, 38.0);
        let b = if icon == "star" { b } else { b.secondary() };
        if at(ui, r, |ui| ui.push_id(icon, |ui| ui.add(b)).inner).clicked() {
            crate::credits::visit(page);
        }
    }
}

#[derive(Default)]
pub(super) struct Device {
    stored: u64,
    session: Option<&'static str>,
    asking: bool,
    cached: u64,
    limit: Pick,
    quality: Pick,
    tray: bool,
    languages: LanguagePicker,
}

impl Device {
    pub fn relabel(&mut self, cx: &AppCtx) {
        self.session = cx.clients.api.session_protection();
    }

    pub fn open(&mut self, cx: &AppCtx) {
        (self.stored, self.asking) = (cx.clients.dm.stored_bytes(), false);
        self.session = cx.clients.api.session_protection();
        self.tray = lk_desktop::tray::possible();
        self.cached = cache_bytes(cx);
    }

    pub fn show(&mut self, ui: &mut Ui, cx: &mut AppCtx) {
        title(ui, tr!("Aplicación"), tr!("Solo para esta PC."));
        if self.tray {
            self.closing(ui, cx);
        }
        self.language(ui, cx);
        guard(ui, cx);
        head(ui, tr!("Actualizaciones"));
        crate::updates::settings(ui, cx);
        self.downloads(ui, cx);
        self.cache(ui, cx);
        self.messages(ui, cx);
        support(ui);
        if let Some(how) = self.session {
            Text::new(how).size(12.0).color(theme().text_mute).show(ui);
        }
    }

    fn closing(&self, ui: &mut Ui, cx: &mut AppCtx) {
        let t = theme();
        head(ui, tr!("Al cerrar la ventana"));
        let w = ui.available_width() - 74.0;
        let labels = [
            (tr!("Cerrar LinkTok"), tr!("Se cierra del todo y dejan de llegar avisos")),
            (
                tr!("Dejarla abierta junto al reloj"),
                tr!("Sigue recibiendo mensajes y avisos. Para salir: clic derecho en su ícono › Salir"),
            ),
        ]
        .map(|(name, sub)| Label::new(ui.painter(), name, sub, w));
        let height = |l: &Label| (l.height() + 24.0).max(64.0);
        let area = card(ui, labels.iter().map(height).sum::<f32>() + 8.0);
        let mut y = area.top() + 4.0;
        for (i, label) in labels.into_iter().enumerate() {
            let row = Rect::from_min_size(pos2(area.left(), y), vec2(area.width(), height(&label)));
            y = row.bottom();
            let m = touch_as(ui, row, ("cerrar", i));
            if i > 0 {
                rule(ui.painter(), row);
            }
            let tray = i == 1;
            let on = cx.settings.app.close_to_tray == tray;
            let dot = Rect::from_center_size(pos2(row.left() + 30.0, row.center().y), vec2(20.0, 20.0));
            let border = if on { Stroke::new(6.0, t.accent) } else { Stroke::new(2.0, t.text_mute) };
            crate::paint::rect(ui.painter(), dot, 10.0, Color32::TRANSPARENT, border);
            label.paint(ui.painter(), row.left() + 54.0, row.center().y);
            if m.clicked() {
                cx.settings.app.close_to_tray = tray;
                cx.settings.save();
            }
        }
    }

    fn language(&mut self, ui: &mut Ui, cx: &mut AppCtx) {
        let t = theme();
        head(ui, tr!("Idioma"));
        let row = card(ui, 76.0).shrink2(vec2(0.0, 4.0));
        let label = tr!("Cambiar");
        let bw = button(ui.painter(), label);
        let b = Rect::from_center_size(pos2(row.right() - 20.0 - bw / 2.0, row.center().y), vec2(bw, 36.0));
        let auto = lk_lang::chosen() == "auto";
        let (x, w, c) = (row.left() + 20.0, b.left() - 36.0 - row.left(), row.center().y);
        text::elide(
            ui.painter(),
            pos2(x, if auto { c - 9.0 } else { c }),
            Align2::LEFT_CENTER,
            lk_lang::name(),
            text::font(14.0, Regular),
            t.text,
            w,
        );
        if auto {
            let sub = tr!("Automático: el mismo de tu sistema");
            text::elide(ui.painter(), pos2(x, c + 10.0), Align2::LEFT_CENTER, sub, text::font(12.0, Regular), t.text_mute, w);
        }
        if at(ui, b, |ui| ui.push_id("idioma", |ui| ui.add(LkButton::new(label).secondary().width(bw).min_size(bw, 36.0))).inner).clicked()
        {
            self.languages.open();
        }
        self.languages.show(ui.ctx(), cx);
    }

    fn downloads(&mut self, ui: &mut Ui, cx: &mut AppCtx) {
        head(ui, tr!("Descargas"));
        let names = QUALITIES.map(|p| if p == 0 { tr!("La más alta").to_owned() } else { format!("{p}p") });
        let widest = names.iter().map(|n| need(ui.painter(), n)).fold(0.0, f32::max);
        let bw = (widest + 52.0).max(110.0);
        let note = tr!("Los de más calidad pueden venir en H.265, que no todos los programas abren.");
        let label = Label::new(ui.painter(), tr!("Calidad de los videos"), note, ui.available_width() - bw - 56.0);
        let row = card(ui, (label.height() + 24.0).max(64.0) + 8.0).shrink2(vec2(0.0, 4.0));
        label.paint(ui.painter(), row.left() + 20.0, row.center().y);
        let b = Rect::from_center_size(pos2(row.right() - 20.0 - bw / 2.0, row.center().y), vec2(bw, 36.0));
        let now = QUALITIES.iter().position(|p| *p == cx.settings.app.download_quality).unwrap_or(0);
        if let Some(i) = self.quality.show(ui, b, "calidad", &names, now, true) {
            cx.settings.app.download_quality = QUALITIES[i];
            cx.settings.save();
        }
    }

    fn cache(&mut self, ui: &mut Ui, cx: &mut AppCtx) {
        head(ui, tr!("Caché"));
        let label = tr!("Borrar");
        let bw = (need(ui.painter(), label) + 32.0).max(110.0);
        let name = tr!("%1 MB en esta PC", format!("{:.0}", self.cached as f64 / 1_048_576.0));
        let note = tr!("Videos, imágenes y fotos de los chats que ya viste. Cuando no cabe más, se borra sola lo más viejo.");
        let w = ui.available_width();
        let text = Label::new(ui.painter(), &name, note, w - bw - 56.0);
        let limit = Label::new(ui.painter(), tr!("Espacio máximo"), "", w - bw - 56.0);
        let first = (text.height() + 20.0).max(72.0);
        let area = card(ui, first + 60.0 + 8.0).shrink2(vec2(0.0, 4.0));
        let row = area.with_max_y(area.top() + first);
        text.paint(ui.painter(), row.left() + 20.0, row.center().y);
        let slot = |row: Rect| Rect::from_center_size(pos2(row.right() - 20.0 - bw / 2.0, row.center().y), vec2(bw, 36.0));
        let b = LkButton::new(label).secondary().width(bw).min_size(bw, 36.0);
        if at(ui, slot(row), |ui| ui.push_id("borrar caché", |ui| ui.add(b)).inner).clicked() {
            cx.media.clear_cache();
            cx.images.clear_disk();
            cx.clients.dm.clear_cache();
            self.cached = cache_bytes(cx);
            cx.toast(tr!("Caché borrada"), "trash");
        }
        let row = area.with_min_y(row.bottom());
        rule(ui.painter(), row);
        limit.paint(ui.painter(), row.left() + 20.0, row.center().y);
        let names = LIMITS.map(|mb| if mb < 1024 { format!("{mb} MB") } else { format!("{} GB", mb / 1024) });
        let now = LIMITS.iter().position(|mb| *mb >= cx.settings.app.cache_mb).unwrap_or(LIMITS.len() - 1);
        if let Some(i) = self.limit.show(ui, slot(row), "límite", &names, now, true) {
            cx.settings.app.cache_mb = LIMITS[i];
            cx.settings.save();
            cx.media.trim_cache();
            cx.images.trim_disk();
            cx.clients.dm.trim_cache();
        }
    }

    fn messages(&mut self, ui: &mut Ui, cx: &mut AppCtx) {
        head(ui, tr!("Mensajes guardados"));
        let label = if self.asking { tr!("¿Seguro?") } else { tr!("Borrar") };
        let bw = (need(ui.painter(), label) + 32.0).max(110.0);
        let name = tr!("%1 MB en esta PC", format!("{:.1}", self.stored as f64 / 1_048_576.0));
        let note = tr!("Los chats que abres se guardan aquí para no volver a pedirlos. Se borran solos al cerrar la sesión.");
        let text = Label::new(ui.painter(), &name, note, ui.available_width() - bw - 56.0);
        let row = card(ui, (text.height() + 20.0).max(72.0) + 8.0).shrink2(vec2(0.0, 4.0));
        text.paint(ui.painter(), row.left() + 20.0, row.center().y);
        let b = Rect::from_center_size(pos2(row.right() - 20.0 - bw / 2.0, row.center().y), vec2(bw, 36.0));
        let button = LkButton::new(label).width(bw).min_size(bw, 36.0);
        if at(ui, b, |ui| ui.push_id("borrar", |ui| ui.add(if self.asking { button } else { button.secondary() })).inner).clicked() {
            if self.asking {
                cx.clients.dm.clear_stored();
                self.stored = cx.clients.dm.stored_bytes();
                cx.toast(tr!("Mensajes guardados borrados"), "trash");
            }
            self.asking = !self.asking;
        }
    }
}
