use crate::app::{AppCtx, Go, Page};
use crate::clients::Event;
use crate::components::{IconButton, LkButton, Spinner, at, is_new, touch_as, turn};
use crate::icons::Icon;
use crate::pages::settings_look;
use crate::shared::{FeedAction, VideoFeed};
use crate::text::{self, Bold, Regular, SemiBold};
use crate::theme::theme;
use egui::{Align2, Color32, Key, Pos2, Rect, Stroke, Ui, pos2, vec2};
use lk_lang::{key, tr};

mod blocked;
mod comments;
mod content;
mod device;
mod history;
pub(crate) mod parts;
mod privacy;
mod profile;
mod screen_time;

const PARTS: [(&str, &str, &str); 10] = [
    ("profile", key!("Editar perfil"), "pencil"),
    ("privacy", key!("Privacidad"), "shield"),
    ("notifications", key!("Notificaciones"), "bell"),
    ("history", key!("Historial"), "history"),
    ("comments", key!("Mis comentarios"), "message"),
    ("screentime", key!("Tiempo en pantalla"), "clock"),
    ("content", key!("Contenido"), "filter"),
    ("blocked", key!("Cuentas bloqueadas"), "ban"),
    ("look", key!("Apariencia"), "palette"),
    ("app", key!("Aplicación"), "settings"),
];

#[allow(clippy::large_enum_variant)]
enum Part {
    Fixed,
    History(history::History),
    Comments(comments::Comments),
    Time(screen_time::ScreenTime),
    Content(content::Content),
    Blocked(blocked::Blocked),
}

struct Settings {
    index: usize,
    turn: u64,
    part: Part,
    account: privacy::Account,
    edit: profile::Edit,
    device: device::Device,
}

pub(crate) fn new(section: &str, cx: &mut AppCtx) -> Box<dyn Page> {
    let mut s = Settings {
        index: usize::MAX,
        turn: 0,
        part: Part::Fixed,
        account: Default::default(),
        edit: Default::default(),
        device: Default::default(),
    };
    s.account.load(cx);
    s.edit.load(cx);
    s.open(PARTS.iter().position(|p| p.0 == section).unwrap_or(0), cx);
    Box::new(s)
}

impl Settings {
    fn open(&mut self, index: usize, cx: &mut AppCtx) {
        if index == self.index {
            return;
        }
        (self.index, self.turn) = (index, turn());
        self.part = match PARTS[index].0 {
            "history" => Part::History(history::History::new(cx)),
            "comments" => Part::Comments(comments::Comments::new(cx)),
            "screentime" => Part::Time(screen_time::ScreenTime::new(cx)),
            "content" => Part::Content(content::Content::new(cx)),
            "blocked" => Part::Blocked(blocked::Blocked::new(cx)),
            _ => Part::Fixed,
        };
        if PARTS[index].0 == "app" {
            self.device.open(cx);
        }
    }

    fn nav(&mut self, ui: &mut Ui, nav: Rect, cx: &mut AppCtx) {
        let t = theme();
        let p = ui.painter().clone();
        p.vline(nav.right() - 0.5, nav.y_range(), Stroke::new(1.0, t.border_soft));
        text::elide(&p, nav.min + vec2(24.0, 28.0), Align2::LEFT_TOP, tr!("Configuración"), text::font(18.0, Bold), t.text, 182.0);
        let mut y = nav.top() + 28.0 + 23.0 + 14.0 + 4.0;
        for (i, (_, label, icon)) in PARTS.iter().enumerate() {
            let r = Rect::from_min_size(pos2(nav.left() + 14.0, y), vec2(202.0, 42.0));
            y += 46.0;
            let m = touch_as(ui, r, i);
            let on = i == self.index;
            p.rect_filled(
                r,
                10.0,
                if on {
                    t.surface_hi
                } else if m.hovered() {
                    t.tint
                } else {
                    Color32::TRANSPARENT
                },
            );
            Icon::new(icon).size(18.0).color(if on { t.accent } else { t.text_dim }).paint(&p, pos2(r.left() + 21.0, r.center().y));
            let (w, c) = if on { (SemiBold, t.text) } else { (Regular, t.text_dim) };
            let name = text::galley(&p, lk_lang::text(label), text::font(14.0, w), c, 152.0, 2);
            text::put(&p, pos2(r.left() + 42.0, r.center().y), Align2::LEFT_CENTER, name);
            if m.clicked() {
                self.open(i, cx);
            }
        }
        if !cx.clients.api.has_session() {
            return;
        }
        p.hline(nav.left() + 24.0..=nav.left() + 206.0, y + 5.0, Stroke::new(1.0, t.border_soft));
        let r = Rect::from_min_size(pos2(nav.left() + 14.0, y + 15.0), vec2(202.0, 42.0));
        let m = touch_as(ui, r, "cuentas");
        p.rect_filled(r, 10.0, if m.hovered() { t.tint } else { Color32::TRANSPARENT });
        Icon::new("users").size(18.0).color(t.text_dim).paint(&p, pos2(r.left() + 21.0, r.center().y));
        let name = text::galley(&p, tr!("Cuentas"), text::font(14.0, Regular), t.text_dim, 152.0, 2);
        text::put(&p, pos2(r.left() + 42.0, r.center().y), Align2::LEFT_CENTER, name);
        if m.clicked() {
            cx.go(Go::Accounts);
        }
        let r = r.translate(vec2(0.0, 46.0));
        let m = touch_as(ui, r, "cerrar sesión");
        let color = if m.hovered() { t.accent } else { t.text_dim };
        p.rect_filled(r, 10.0, if m.hovered() { t.tint } else { Color32::TRANSPARENT });
        Icon::new("log-out").size(18.0).color(color).paint(&p, pos2(r.left() + 21.0, r.center().y));
        let name = text::galley(&p, tr!("Cerrar sesión"), text::font(14.0, Regular), color, 152.0, 2);
        text::put(&p, pos2(r.left() + 42.0, r.center().y), Align2::LEFT_CENTER, name);
        if m.clicked() {
            let ask = tr!("Se cierra la sesión en TikTok y se borra la sesión guardada en este equipo.");
            cx.confirm("cerrar sesión", ask, tr!("Cerrar sesión"));
        }
        if cx.confirmed("cerrar sesión") == Some(true) {
            cx.clients.api.logout();
        }
    }
}

impl Page for Settings {
    fn active(&mut self, on: bool, cx: &mut AppCtx) {
        match &mut self.part {
            Part::History(p) => p.active(on, cx),
            Part::Comments(p) => p.active(on, cx),
            _ => {}
        }
    }

    fn event(&mut self, e: &Event, cx: &mut AppCtx) {
        match &mut self.part {
            Part::History(p) => p.event(e, cx),
            Part::Comments(p) => p.event(e, cx),
            _ => {}
        }
        if matches!(e, Event::Language) {
            self.device.relabel(cx);
        }
        if matches!(e, Event::Recovered) {
            self.account.retry(cx);
            self.edit.retry(cx);
            match &mut self.part {
                Part::Time(p) => p.retry(cx),
                Part::Content(p) => p.retry(cx),
                Part::Blocked(p) => p.retry(cx),
                _ => {}
            }
        }
        let Event::Api(e) = e else { return };
        self.account.event(e, cx);
        self.edit.event(e, cx);
        match &mut self.part {
            Part::Time(p) => p.event(e, cx),
            Part::Content(p) => p.event(e, cx),
            Part::Blocked(p) => p.event(e, cx),
            _ => {}
        }
    }

    fn goto(&mut self, to: &Go, cx: &mut AppCtx) {
        if let Go::Settings(s) = to
            && let Some(i) = PARTS.iter().position(|p| p.0 == s)
        {
            self.open(i, cx);
        }
    }

    fn ui(&mut self, ui: &mut Ui, cx: &mut AppCtx) {
        let covered = match &mut self.part {
            Part::History(p) => p.viewer(ui, cx),
            Part::Comments(p) => p.viewer(ui, cx),
            _ => false,
        };
        if covered {
            return;
        }
        let full = ui.max_rect();
        self.nav(ui, Rect::from_min_size(full.min, vec2(230.0, full.height())), cx);
        let body = Rect::from_min_max(pos2(full.left() + 230.0, full.top()), full.max);
        let mut child = ui.new_child(egui::UiBuilder::new().id_salt(("parte", self.index)).max_rect(body));
        child.set_clip_rect(body);
        match &mut self.part {
            Part::History(p) => return p.show(&mut child, cx),
            Part::Comments(p) => return p.show(&mut child, cx),
            _ => {}
        }
        let mut area = egui::ScrollArea::vertical().auto_shrink(false);
        if is_new(&child, "parte", self.turn) {
            area = area.vertical_scroll_offset(0.0);
        }
        area.show(&mut child, |ui| {
            let w = (body.width() - 64.0).min(640.0);
            let at = ui.max_rect().min + vec2(32.0, 32.0);
            let mut inner = ui.new_child(egui::UiBuilder::new().max_rect(Rect::from_min_size(at, vec2(w, f32::INFINITY))));
            inner.set_width(w);
            match (&mut self.part, PARTS[self.index].0) {
                (Part::Time(p), _) => p.show(&mut inner, cx),
                (Part::Content(p), _) => p.show(&mut inner, cx),
                (Part::Blocked(p), _) => p.show(&mut inner, cx),
                (_, "privacy") => self.account.privacy(&mut inner, cx),
                (_, "notifications") => {
                    device::notices(&mut inner, cx);
                    self.account.push(&mut inner, cx);
                }
                (_, "look") => settings_look::ui(&mut inner, cx),
                (_, "app") => self.device.show(&mut inner, cx),
                _ => self.edit.show(&mut inner, cx),
            }
            let used = inner.min_rect().expand2(vec2(0.0, 32.0));
            ui.allocate_rect(used, egui::Sense::hover());
        });
    }

    fn dev(&mut self, act: &str, cx: &mut AppCtx) -> Option<u32> {
        match &mut self.part {
            Part::History(p) => p.dev(act, cx),
            Part::Comments(p) => p.dev(act, cx),
            _ => None,
        }
    }
}

fn viewer(ui: &mut Ui, feed: &mut VideoFeed, cx: &mut AppCtx) -> (bool, Vec<FeedAction>) {
    let full = ui.max_rect();
    ui.painter().rect_filled(full, 0.0, theme().bg);
    let actions = feed.show(ui, cx);
    let b = Rect::from_min_size(full.min + vec2(20.0, 20.0), vec2(44.0, 44.0));
    let back = at(ui, b, |ui| ui.add(IconButton::new("arrow-left").size(44.0))).clicked();
    (back || cx.key(Key::Escape), actions)
}

struct Look<'a> {
    loading: bool,
    icon: &'a str,
    title: &'a str,
    error: &'a str,
}

fn empty(ui: &mut Ui, area: Rect, look: &Look) -> bool {
    let t = theme();
    let c = area.center();
    if look.loading {
        Spinner::new().size(34.0).paint(ui.painter(), c);
        return false;
    }
    let failed = !look.error.is_empty();
    let height = 34.0 + 14.0 + 19.5 + if failed { 14.0 + 15.6 + 14.0 + 44.0 } else { 0.0 };
    let mut y = c.y - height / 2.0;
    Icon::new(look.icon).size(34.0).color(t.text_mute).paint(ui.painter(), pos2(c.x, y + 17.0));
    y += 48.0;
    text::elide(ui.painter(), pos2(c.x, y), Align2::CENTER_TOP, look.title, text::font(15.0, SemiBold), t.text, area.width());
    if !failed {
        return false;
    }
    y += 33.5;
    text::elide(ui.painter(), pos2(c.x, y), Align2::CENTER_TOP, look.error, text::font(12.0, Regular), t.text_mute, area.width());
    middle(ui, pos2(c.x, y + 51.6), tr!("Reintentar"), false)
}

fn middle(ui: &mut Ui, c: Pos2, label: &str, secondary: bool) -> bool {
    let w = parts::button(ui.painter(), label);
    let b = LkButton::new(label);
    at(ui, Rect::from_center_size(c, vec2(w, 44.0)), |ui| ui.add(if secondary { b.secondary() } else { b })).clicked()
}

fn footer(ui: &mut Ui, r: Rect, loading: bool, any: bool, more: bool, error: &str, end: &str) -> bool {
    if !any {
        return false;
    }
    let c = r.center();
    if loading {
        Spinner::new().size(26.0).paint(ui.painter(), c);
    } else if !error.is_empty() {
        return middle(ui, c, tr!("Reintentar"), true);
    } else if !more {
        text::draw(ui.painter(), c, Align2::CENTER_CENTER, end, text::font(13.0, Regular), theme().text_mute);
    }
    false
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use egui::{Context, RawInput};
    use lk_api::Event::*;
    use lk_model::*;
    use serde_json::json;

    pub fn draw(page: &mut dyn Page, cx: &mut AppCtx, frames: usize) -> Vec<String> {
        thread_local!(static TIME: std::cell::Cell<f64> = const { std::cell::Cell::new(1.0) });
        let ctx = cx.ctx.clone();
        let mut words = Vec::new();
        for _ in 0..frames {
            TIME.set(TIME.get() + 0.2);
            let screen = Rect::from_min_size(egui::Pos2::ZERO, vec2(1048.0, 758.0));
            let out =
                ctx.run_ui(RawInput { time: Some(TIME.get()), screen_rect: Some(screen), ..Default::default() }, |ui| page.ui(ui, cx));
            words = out
                .shapes
                .iter()
                .filter_map(|s| if let egui::Shape::Text(t) = &s.shape { Some(t.galley.job.text.clone()) } else { None })
                .collect();
            out.drop_without_applying_deltas();
        }
        words
    }

    pub fn context() -> AppCtx {
        let ctx = Context::default();
        crate::install(&ctx);
        let mut cx = AppCtx::offline(&ctx);
        cx.me = Some(User { uid: "1".into(), username: "yo".into(), ..Default::default() });
        cx
    }

    #[test]
    fn todas_las_partes_se_dibujan() {
        let mut cx = context();
        let mut page = new("profile", &mut cx);
        let item =
            Item { id: "9".into(), desc: "un video".into(), extra: json!({ "viewed_at": 1_700_000_000_000_i64 }), ..Default::default() };
        let mine = HistoryComment {
            cid: "5".into(),
            at: 1_700_000_000_000,
            text: "mi comentario".into(),
            reply_to: "Ana".into(),
            ..Default::default()
        };
        let map = |v: serde_json::Value| v.as_object().cloned().unwrap();
        let account = AccountSettings { privacy: map(json!({ "comment": 1 })), push: map(json!({ "diggPush": 1 })), ..Default::default() };
        let cases: Vec<(&str, lk_api::Event, &str)> = vec![
            (
                "profile",
                ProfileReceived { username: "yo".into(), profile: Profile { signature: "mi bio".into(), ..Default::default() } },
                "mi bio",
            ),
            ("privacy", AccountSettingsReceived(account), "Quién puede comentar tus videos"),
            ("notifications", MeError(String::new()), "Actividad durante directos"),
            (
                "history",
                WatchHistoryReceived { request: 1, items: vec![item], cursor: "1".into(), more: false, error: String::new() },
                "un video",
            ),
            (
                "comments",
                CommentHistoryReceived { request: 1, items: vec![mine], offset: 1, more: false, error: String::new() },
                "mi comentario",
            ),
            ("screentime", WellbeingReceived(Wellbeing { sleep_on: true, sleep_start: 1350, limit: 45, ..Default::default() }), "22:30"),
            (
                "content",
                MutedWordsReceived { words: vec![MutedWord { text: "spoiler".into(), scenes: vec![0] }], error: String::new() },
                "spoiler",
            ),
            (
                "blocked",
                BlockedReceived {
                    users: vec![User { nickname: "Pesado".into(), ..Default::default() }],
                    next_offset: 0,
                    more: true,
                    error: String::new(),
                },
                "Pesado",
            ),
            ("look", MeError(String::new()), "Color de acento"),
            ("app", MeError(String::new()), "Descargas"),
        ];
        for (part, event, seen) in cases {
            page.goto(&Go::Settings(part.into()), &mut cx);
            draw(&mut *page, &mut cx, 2);
            page.event(&Event::Api(event), &mut cx);
            let words = draw(&mut *page, &mut cx, 3);
            assert!(words.iter().any(|w| w == seen), "{part}: {words:?}");
        }
    }

    #[test]
    fn si_falla_se_puede_reintentar() {
        let mut cx = context();
        for (part, event) in [
            ("history", WatchHistoryReceived { request: 1, items: vec![], cursor: String::new(), more: false, error: "sin red".into() }),
            ("comments", CommentHistoryReceived { request: 1, items: vec![], offset: 0, more: false, error: "sin red".into() }),
            ("privacy", AccountSettingsError("sin red".into())),
        ] {
            let mut page = new(part, &mut cx);
            page.event(&Event::Api(event), &mut cx);
            let words = draw(&mut *page, &mut cx, 3);
            assert!(words.contains(&"Reintentar".to_owned()) && words.iter().any(|w| w.contains("sin red")), "{part}: {words:?}");
        }
    }
}
