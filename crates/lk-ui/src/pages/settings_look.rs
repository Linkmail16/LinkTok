use super::settings::parts::{Label, card, rule};
use crate::app::AppCtx;
use crate::components::{Toggle, at, touch_as};
use crate::icons::Icon;
use crate::paint;
use crate::settings::Mode;
use crate::text::{self, Bold, Regular, SemiBold, Text};
use crate::theme::{self, ACCENTS, Look, THEMES, alpha, theme};
use egui::{Align2, Color32, CursorIcon, Rect, Sense, Stroke, Ui, pos2, vec2};
use lk_lang::tr;

pub(super) fn ui(ui: &mut Ui, cx: &mut AppCtx) {
    let t = theme();
    let width = ui.available_width();
    Text::new(tr!("Apariencia")).size(22.0).weight(Bold).show(ui);
    ui.add_space(4.0);
    Text::new(tr!("Solo para esta PC. Los videos, las historias y los LIVE siempre van sobre fondo oscuro."))
        .size(13.0)
        .color(t.text_mute)
        .show(ui);
    ui.add_space(22.0);
    head(ui, tr!("Temas oscuros"), 0.0);
    shelf(ui, cx, width, false);
    head(ui, tr!("Temas claros"), 6.0);
    shelf(ui, cx, width, true);

    head(ui, tr!("Color de acento"), 6.0);
    let (row, _) = ui.allocate_exact_size(vec2(width, 38.0), Sense::hover());
    for (i, hex) in std::iter::once("").chain(ACCENTS).enumerate() {
        let r = Rect::from_min_size(row.min + vec2(i as f32 * 50.0, 0.0), vec2(38.0, 38.0));
        let m = touch_as(ui, r, ("acento", i));
        let on = cx.settings.look.accent == hex;
        let p = ui.painter();
        if on {
            p.circle_stroke(r.center(), 18.0, Stroke::new(2.0, t.text));
        } else if m.hovered() {
            p.circle_stroke(r.center(), 18.5, Stroke::new(1.0, t.text_mute));
        }
        p.circle_filled(r.center(), 14.0, theme::parse_hex(hex).unwrap_or(t.look.accent));
        if hex.is_empty() {
            Icon::new("palette").size(15.0).color(Color32::WHITE).paint(p, r.center());
        }
        if m.clicked() {
            cx.settings.look.accent = hex.into();
            cx.settings.save();
        }
    }
    ui.add_space(18.0);
    let note = if cx.settings.look.accent.is_empty() {
        tr!("El del tema")
    } else {
        tr!("El mismo color en todos los temas. La paleta vuelve al de cada tema.")
    };
    Text::new(note).size(12.0).color(t.text_mute).show(ui);
    ui.add_space(18.0);

    head(ui, tr!("Más⟦más opciones⟧"), 6.0);
    let (light, dark) = (name_of(&cx.settings.look.light), name_of(&cx.settings.look.dark));
    let system = tr!("Cambia solo entre %1 y %2, los últimos que elegiste", light, dark);
    let rows = [
        (tr!("Colores del video"), tr!("Los colores del video que ves tiñen un poco toda la app"), cx.settings.look.ambient),
        (tr!("Claro u oscuro según el sistema"), system.as_str(), cx.settings.look.mode == Mode::System),
    ]
    .map(|(title, sub, on)| (Label::new(ui.painter(), title, sub, width - 100.0), on));
    let height = |l: &Label| (l.height() + 24.0).max(64.0);
    let card = card(ui, rows.iter().map(|r| height(&r.0)).sum::<f32>() + 8.0);
    let mut flip = None;
    let mut y = card.top() + 4.0;
    for (i, (label, on)) in rows.into_iter().enumerate() {
        let r = Rect::from_min_size(pos2(card.left(), y), vec2(width, height(&label)));
        y = r.bottom();
        let m = touch_as(ui, r, ("opción", i));
        let p = ui.painter();
        if i > 0 {
            rule(p, r);
        }
        label.paint(p, r.left() + 20.0, r.center().y);
        let g = at(ui, Rect::from_center_size(pos2(r.right() - 42.0, r.center().y), vec2(44.0, 26.0)), |ui| ui.add(Toggle::new(on)));
        if m.clicked() || g.clicked() {
            flip = Some(i);
        }
    }
    match flip {
        Some(0) => cx.settings.look.ambient = !cx.settings.look.ambient,
        Some(_) => {
            cx.settings.look.mode = match (cx.settings.look.mode, t.light) {
                (Mode::System, true) => Mode::Light,
                (Mode::System, false) => Mode::Dark,
                _ => Mode::System,
            }
        }
        None => return,
    }
    cx.settings.save();
}

fn name_of(id: &str) -> &'static str {
    match id {
        "negro" => tr!("Negro puro⟦tema⟧"),
        "grafito" => tr!("Grafito⟦tema⟧"),
        "noche" => tr!("Medianoche⟦tema⟧"),
        "bosque" => tr!("Bosque⟦tema⟧"),
        "uva" => tr!("Uva⟦tema⟧"),
        "vino" => tr!("Vino⟦tema⟧"),
        "cafe" => tr!("Café⟦tema⟧"),
        "claro" => tr!("Claro⟦tema⟧"),
        "papel" => tr!("Papel⟦tema⟧"),
        "cielo" => tr!("Cielo⟦tema⟧"),
        _ => "LinkTok",
    }
}

fn head(ui: &mut Ui, title: &str, top: f32) {
    ui.add_space(top);
    Text::new(title).lines(1).size(13.0).weight(SemiBold).color(theme().text_dim).show(ui);
    ui.add_space(18.0);
}

fn shelf(ui: &mut Ui, cx: &mut AppCtx, width: f32, bright: bool) {
    let looks: Vec<Look> = THEMES.into_iter().filter(|l| l.is_light() == bright).collect();
    let w = ((width - 36.0) / 4.0).floor();
    let h = (w * 0.6).round() + 30.0;
    let rows = looks.len().div_ceil(4) as f32;
    let (area, _) = ui.allocate_exact_size(vec2(width, rows * h + (rows - 1.0) * 14.0), Sense::hover());
    for (i, l) in looks.iter().enumerate() {
        let at = area.min + vec2((i % 4) as f32 * (w + 12.0), (i / 4) as f32 * (h + 14.0));
        preview(ui, cx, l, Rect::from_min_size(at, vec2(w, h)));
    }
    ui.add_space(18.0);
}

fn preview(ui: &Ui, cx: &mut AppCtx, l: &Look, card: Rect) {
    let t = theme();
    let on = t.look.id == l.id;
    let m = touch_as(ui, card, l.id).on_hover_cursor(CursorIcon::PointingHand);
    let p = ui.painter();
    let mock = Rect::from_min_size(card.min, vec2(card.width(), card.height() - 30.0));
    let border = if on {
        t.accent
    } else if m.hovered() {
        t.text_mute
    } else {
        t.border
    };
    paint::rect(p, mock, 12.0, l.bg, Stroke::new(if on { 2.0 } else { 1.0 }, border));

    let menu = Rect::from_min_size(mock.min + vec2(6.0, 6.0), vec2(mock.width() * 0.27, mock.height() - 12.0));
    p.rect_filled(menu, 7.0, l.between(0.06));
    let at = menu.min + vec2(7.0, 8.0);
    p.rect_filled(Rect::from_min_size(at, vec2(10.0, 10.0)), 3.0, l.accent);
    for (i, k) in [0.17, 0.13, 0.15, 0.11].into_iter().enumerate() {
        let r = Rect::from_min_size(at + vec2(0.0, 16.0 + i as f32 * 10.0), vec2(mock.width() * k, 4.0));
        p.rect_filled(r, 2.0, l.between(if i == 0 { 0.85 } else { 0.32 }));
    }
    let video = Rect::from_min_size(mock.min + vec2(mock.width() * 0.42, 9.0), vec2(mock.width() * 0.27, mock.height() - 18.0));
    paint::gradient(p, video, 7.0, alpha(l.accent, 0.95), l.between(0.2), false);
    Icon::new("play").size(16.0).color(Color32::WHITE).paint(p, video.center());
    for i in 0..3 {
        let c = pos2(mock.right() - mock.width() * 0.12 - 5.5, mock.center().y + (i as f32 - 1.0) * 17.0);
        p.circle_filled(c, 5.5, if i == 0 { l.accent } else { l.between(0.18) });
    }
    if on {
        let c = pos2(mock.right() - 17.0, mock.top() + 17.0);
        p.circle_filled(c, 10.0, t.accent);
        Icon::new("check").size(12.0).stroke(3.0).color(Color32::WHITE).paint(p, c);
    }
    let (weight, color) = if on { (SemiBold, t.text) } else { (Regular, t.text_dim) };
    text::elide(
        p,
        pos2(card.left() + 2.0, card.bottom()),
        Align2::LEFT_BOTTOM,
        name_of(l.id),
        text::font(13.0, weight),
        color,
        card.width() - 2.0,
    );
    if m.clicked() {
        cx.settings.choose_theme(l.id);
    }
}
