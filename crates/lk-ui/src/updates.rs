use crate::app::AppCtx;
use crate::clients::Wake;
use crate::components::{LkButton, Modal, Toggle, at, touch_as};
use crate::icons::Icon;
use crate::pages::settings::parts::{Label, button, card, rule, wrap};
use crate::text::{self, Bold, Regular, SemiBold, Text};
use crate::theme::{alpha, theme};
use egui::{Align, Align2, Color32, Context, Rect, Sense, Ui, pos2, vec2};
use lk_lang::tr;
use lk_update::{Error, News, Options, State, Updater, install::Installed};

pub struct Updates {
    updater: Option<Updater>,
    version: String,
    lang: &'static str,
    asked: String,
    failed: Option<String>,
    later: String,
    restart: bool,
    pub sample: Option<State>,
    pub quit: bool,
    notes: bool,
}

impl Default for Updates {
    fn default() -> Self {
        Self {
            updater: None,
            version: lk_update::VERSION.into(),
            lang: "",
            asked: String::new(),
            failed: None,
            later: String::new(),
            restart: false,
            sample: None,
            quit: false,
            notes: false,
        }
    }
}

enum Act {
    Check,
    Download,
    Restart,
}

impl Updates {
    pub fn start(enabled: bool, wake: Wake) -> Self {
        if crate::dev::hooks().testing && lk_update::test_var("GITHUB").is_none() {
            return Self::default();
        }
        let exe = std::env::current_exe().unwrap_or_default();
        let Some(here) = exe.parent().and_then(Installed::read) else { return Self::default() };
        let lang = lk_lang::code();
        let options = Options { version: here.version.clone(), enabled, auto_download: false, lang: lang.into(), ..Default::default() };
        let updater = Updater::start(options, move || wake());
        if let Some(v) = updater.failed() {
            log::warn!("la versión {v} no arrancó: sigue la {}", here.version);
        }
        let failed = updater.failed().map(Into::into);
        Self { updater: Some(updater), failed, version: here.version, lang, ..Default::default() }
    }

    fn state(&self) -> State {
        self.sample.clone().unwrap_or_else(|| self.updater.as_ref().map_or(State::Off, Updater::state))
    }

    pub fn tick(&mut self, automatic: bool) {
        let Some(u) = &self.updater else { return };
        if self.lang != lk_lang::code() {
            self.lang = lk_lang::code();
            u.set_lang(self.lang);
        }
        match u.state() {
            State::Available(n) if automatic && self.asked != n.version => {
                u.download_now();
                self.asked = n.version;
            }
            State::Available(_) => {}
            _ => self.asked.clear(),
        }
    }

    fn act(&mut self, act: &Act) {
        let Some(u) = &self.updater else { return };
        match act {
            Act::Check => u.check_now(),
            Act::Download => u.download_now(),
            Act::Restart => self.quit |= u.update_now(),
        }
    }
}

fn why(e: &Error) -> String {
    match e {
        Error::Server(code) => tr!("El servidor respondió %1", code),
        Error::Offline(_) => tr!("Sin conexión a internet").into(),
        Error::NoSpace(0) | Error::Disk(_) => tr!("No se pudo escribir en el disco").into(),
        Error::NoSpace(n) => tr!("Faltan %1 MB libres en el disco", n.div_ceil(1 << 20)),
        Error::BadSignature | Error::OldRelease(_) => tr!("La descarga no es de confianza: su firma no es válida").into(),
        Error::Corrupt(_) => tr!("La descarga llegó dañada. Inténtalo otra vez").into(),
        Error::NoPackage => tr!("No hay versión para este equipo").into(),
        Error::TooOld(v) => tr!("Hace falta Windows %1 o más nuevo", v),
        Error::NoRelease | Error::Cancelled => String::new(),
    }
}

fn status(s: &State) -> (String, Option<&News>) {
    match s {
        State::Off | State::Idle => (String::new(), None),
        State::Checking => (tr!("Buscando actualizaciones…").into(), None),
        State::UpToDate | State::Error(Error::NoRelease) => (tr!("LinkTok está al día").into(), None),
        State::Available(n) | State::Manual(n, _) => (tr!("Hay una versión nueva: %1", n.version), Some(n)),
        State::Downloading { news, .. } => (tr!("Descargando la versión %1…", news.version), Some(news)),
        State::Ready(n) => (tr!("La versión %1 está lista", n.version), Some(n)),
        State::Error(e) => (tr!("No se pudo actualizar: %1", why(e)), None),
    }
}

pub(crate) fn settings(ui: &mut Ui, cx: &mut AppCtx) {
    let t = theme();
    let state = cx.updates.state();
    let (said, news) = status(&state);
    let width = ui.available_width();
    let action = match &state {
        _ if cx.updates.updater.is_none() => None,
        State::Downloading { .. } | State::Manual(..) => None,
        State::Available(_) => Some((tr!("Actualizar ahora"), Act::Download)),
        State::Ready(_) => Some((tr!("Reiniciar y actualizar"), Act::Restart)),
        _ => Some((tr!("Buscar ahora"), Act::Check)),
    };
    let checking = matches!(state, State::Checking);
    let bw = action.as_ref().map_or(0.0, |a| button(ui.painter(), a.0));
    let label = Label::new(ui.painter(), &tr!("Versión %1", cx.updates.version), &said, width - 56.0 - bw);
    let first = (label.height() + 24.0).max(64.0);
    let bar = if matches!(state, State::Downloading { .. }) { 18.0 } else { 0.0 };
    let link = if news.is_some() { 26.0 } else { 0.0 };
    let notes = news
        .filter(|n| cx.updates.notes && !n.notes.is_empty())
        .map(|n| wrap(ui.painter(), &n.notes, 13.0, Regular, t.text_dim, width - 40.0));
    let notes_h = notes.as_ref().map_or(0.0, |g| g.size().y + 14.0);
    let auto = Label::new(ui.painter(), tr!("Buscar actualizaciones automáticamente"), "", width - 100.0);
    let second = if cx.updates.updater.is_some() { (auto.height() + 24.0).max(56.0) } else { 0.0 };
    let area = card(ui, first + bar + link + notes_h + second + 8.0);

    let x = area.left() + 20.0;
    let row = Rect::from_min_size(area.min + vec2(0.0, 4.0), vec2(width, first));
    label.paint(ui.painter(), x, row.center().y);
    if ui.interact(row.with_max_x(x + 120.0), ui.unique_id().with("versión"), egui::Sense::click()).clicked() {
        cx.credits.tap(ui.ctx(), 7);
    }
    if let Some((name, act)) = action {
        let b = Rect::from_center_size(pos2(row.right() - 20.0 - bw / 2.0, row.center().y), vec2(bw, 36.0));
        let look = LkButton::new(name).width(bw).min_size(bw, 36.0).busy(checking);
        let look = if matches!(act, Act::Check) { look.secondary() } else { look };
        if at(ui, b, |ui| ui.push_id("actualizar", |ui| ui.add(look)).inner).clicked() {
            cx.updates.act(&act);
        }
    }
    let mut y = row.bottom();
    if let State::Downloading { done, total, .. } = &state {
        let line = Rect::from_min_size(pos2(x, y), vec2(width - 40.0, 6.0));
        ui.painter().rect_filled(line, 3.0, t.surface_hi);
        let done = Rect::from_min_size(line.min, vec2(line.width() * (*done as f32 / (*total).max(1) as f32).clamp(0.0, 1.0), 6.0));
        ui.painter().rect_filled(done, 3.0, t.accent);
        y += bar;
    }
    if let Some(n) = news {
        let g = text::galley(ui.painter(), tr!("Ver novedades"), text::font(13.0, SemiBold), Color32::PLACEHOLDER, width - 40.0, 1);
        let r = Rect::from_min_size(pos2(x, y), g.size());
        let m = touch_as(ui, r.expand(4.0), "novedades");
        ui.painter().galley(r.min, g, if m.hovered() { t.text } else { t.accent });
        if m.clicked() {
            if n.notes.is_empty() || matches!(state, State::Manual(..)) {
                ui.ctx().open_url(egui::OpenUrl::new_tab(&n.page));
            } else {
                cx.updates.notes = !cx.updates.notes;
            }
        }
        y += link;
    }
    if let Some(g) = notes {
        text::put(ui.painter(), pos2(x, y), Align2::LEFT_TOP, g);
        y += notes_h;
    }
    if second == 0.0 {
        return;
    }
    let row = Rect::from_min_size(pos2(area.left(), y), vec2(width, second));
    rule(ui.painter(), row);
    auto.paint(ui.painter(), x, row.center().y);
    let on = cx.settings.app.check_updates;
    let r = Rect::from_center_size(pos2(row.right() - 42.0, row.center().y), vec2(44.0, 26.0));
    if at(ui, r, |ui| ui.push_id("automáticas", |ui| ui.add(Toggle::new(on))).inner).clicked() {
        cx.settings.app.check_updates = !on;
        cx.settings.save();
        if let Some(u) = &cx.updates.updater {
            u.set_enabled(!on);
        }
    }
}

pub(crate) fn offer_shortcuts(cx: &mut AppCtx) {
    const KEY: &str = "accesos directos";
    if cx.confirmed(KEY) == Some(true) {
        let (text, icon) = if lk_desktop::shortcut::create() {
            (tr!("Accesos directos creados"), "check")
        } else {
            (tr!("No se pudo escribir en el disco"), "alert")
        };
        cx.toast(text, icon);
    }
    if cx.settings.app.shortcuts_told || cx.updates.updater.is_none() || cx.me.is_none() || cx.confirm.is_some() {
        return;
    }
    cx.settings.app.shortcuts_told = true;
    cx.settings.save();
    if lk_desktop::shortcut::missing() {
        cx.confirm(
            KEY,
            tr!("¿Quieres un acceso directo a LinkTok en el escritorio y en el menú de inicio?"),
            tr!("Crear accesos directos"),
        );
    }
}

pub(crate) fn popup(ctx: &Context, cx: &mut AppCtx) -> bool {
    if let Some(v) = cx.updates.failed.take() {
        cx.toast(tr!("La versión %1 no pudo arrancar y se volvió a la anterior", v), "alert");
    }
    let state = cx.updates.state();
    if cx.updates.restart {
        match &state {
            State::Ready(_) => cx.updates.act(&Act::Restart),
            State::Error(_) => {
                cx.updates.restart = false;
                cx.toast(status(&state).0, "alert");
            }
            _ => {}
        }
    }
    let news = match &state {
        State::Ready(n) => n,
        State::Available(n) | State::Downloading { news: n, .. } if cx.settings.app.check_updates => n,
        _ => return false,
    };
    if cx.updates.later == news.version || cx.updates.quit {
        return false;
    }
    let (t, mut open) = (theme(), true);
    let (mut go, mut later) = (false, false);
    let waiting = cx.updates.restart;
    Modal::new("versión nueva").width(440.0).style(26.0, 18.0).show(ctx, &mut open, |ui| {
        let w = ui.available_width();
        let (r, _) = ui.allocate_exact_size(vec2(w, 60.0), Sense::hover());
        ui.painter().circle_filled(r.center(), 28.0, alpha(t.accent, 0.15));
        Icon::new("download").size(28.0).color(t.accent).paint(ui.painter(), r.center());
        ui.add_space(12.0);
        let title = tr!("Hay una versión nueva: %1", news.version);
        Text::new(&title).size(20.0).weight(Bold).align(Align::Center).width(w).show(ui);
        if !news.notes.is_empty() {
            ui.add_space(12.0);
            Text::new(&news.notes).size(14.0).weight(Regular).color(t.text_dim).line_height(1.3).lines(12).width(w).show(ui);
        }
        ui.add_space(20.0);
        let label = if waiting { status(&state).0 } else { tr!("Reiniciar y actualizar").into() };
        go = ui.add(LkButton::new(&label).width(w).min_size(w, 44.0).busy(waiting)).clicked();
        ui.add_space(10.0);
        let b = LkButton::new(tr!("Más tarde")).secondary().width(w).min_size(w, 44.0);
        later = ui.push_id("tarde", |ui| ui.add(b)).inner.clicked();
    });
    if later || !open {
        (cx.updates.later, cx.updates.restart) = (news.version.clone(), false);
    } else if go {
        cx.updates.restart = true;
        if matches!(state, State::Available(_)) {
            cx.updates.act(&Act::Download);
        }
        ctx.request_repaint();
    }
    true
}

#[cfg(test)]
mod tests {
    use super::*;

    fn news() -> News {
        News { version: "1.2.0".into(), ..Default::default() }
    }

    #[test]
    fn que_se_dice() {
        let said = |s: State| status(&s).0;
        assert_eq!(said(State::Available(news())), "Hay una versión nueva: 1.2.0");
        assert_eq!(said(State::Downloading { news: news(), done: 1, total: 2 }), "Descargando la versión 1.2.0…");
        assert_eq!(said(State::Error(Error::NoRelease)), "LinkTok está al día");
        assert_eq!(said(State::Error(Error::Server(500))), "No se pudo actualizar: El servidor respondió 500");
        assert_eq!(said(State::Off), "");
    }

    #[test]
    fn avisa_al_detectarla() {
        let ctx = Context::default();
        crate::install(&ctx);
        let mut cx = AppCtx::offline(&ctx);
        let seen = |cx: &mut AppCtx| {
            let mut seen = false;
            ctx.run_ui(Default::default(), |ui| seen = popup(&ui.ctx().clone(), cx)).drop_without_applying_deltas();
            seen
        };
        assert!(!seen(&mut cx));
        for s in [State::Available(news()), State::Downloading { news: news(), done: 1, total: 2 }, State::Ready(news())] {
            cx.updates.sample = Some(s);
            assert!(seen(&mut cx));
        }
        cx.updates.later = "1.2.0".into();
        assert!(!seen(&mut cx));
    }

    #[test]
    fn a_mano_no_busca_nada() {
        let u = Updates::start(true, std::sync::Arc::new(|| {}));
        assert!(u.updater.is_none() && u.state() == State::Off);
    }
}
