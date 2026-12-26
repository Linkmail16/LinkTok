use super::kit::{Canvas, fitted, italic, turned};
use super::model::or;
use super::when::now_ms;
use crate::anim::{self, Ease};
use crate::app::AppCtx;
use crate::components::Avatar;
use crate::icons::Icon;
use crate::images::Img;
use crate::paint;
use crate::state::{format_count, format_when};
use crate::text::{self, Bold, Regular, SemiBold};
use crate::theme::{rgb, theme};
use egui::emath::Rot2;
use egui::epaint::RectShape;
use egui::{Align2, Color32, Pos2, Rect, Stroke, StrokeKind, Vec2, pos2, vec2};
use lk_dm::{Extra, Kind, Message};
use lk_lang::tr;
use std::time::Duration;

pub struct Paper {
    pub paper: Color32,
    pub dark: Color32,
    pub ink: Color32,
    pub accent: Color32,
    pub label: &'static str,
    pub emoji: &'static str,
}

pub fn paper(design: &str) -> Paper {
    let p = |paper, dark, ink, accent, label, emoji| Paper {
        paper: rgb(paper),
        dark: rgb(dark),
        ink: rgb(ink),
        accent: rgb(accent),
        label,
        emoji,
    };
    match design {
        "christmas" => p(0xb3261e, 0x8f1b15, 0xfff4e0, 0xf5c451, tr!("Feliz Navidad"), "🎄"),
        "newyear" => p(0x1d2a5e, 0x141d45, 0xfdf3d0, 0xf5c451, tr!("Feliz Año Nuevo"), "🎆"),
        "valentines" => p(0xd6336c, 0xad2456, 0xfff0f5, 0xffc2d6, tr!("Con amor"), "💘"),
        "ramadan" => p(0x0f5e56, 0x0a4640, 0xf3ecd2, 0xe7c873, tr!("Ramadán Mubarak"), "🌙"),
        _ => p(0xfe5c7c, 0xe03a5d, 0xffffff, 0xffd9e1, tr!("Para ti⟦tarjeta de felicitación⟧"), "💌"),
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum CardTap {
    Open,
    Video,
    Join,
}

pub fn is_card(k: Kind) -> bool {
    matches!(k, Kind::Card | Kind::Comment | Kind::Banner | Kind::Pet | Kind::Poll | Kind::Invite | Kind::AppCard)
}

pub fn show(c: &mut Canvas, min: Pos2, m: &Message, cx: &AppCtx, tap: &mut Option<CardTap>) -> Vec2 {
    match m.kind {
        Kind::Card => envelope(c, min, m, tap),
        Kind::Comment => comment(c, min, m, cx, tap),
        Kind::Banner => banner(c, min, &m.title, &m.text, m.covers(), cx),
        Kind::Pet => pet(c, min, m, cx),
        Kind::Poll => poll(c, min, m),
        Kind::Invite => invite(c, min, m, cx, tap),
        _ => app_card(c, min, m),
    }
}

fn boxed(c: &mut Canvas, min: Pos2, width: f32, add: impl Fn(&mut Canvas, Rect) -> f32) -> Vec2 {
    let t = theme();
    let area = |h: f32| Rect::from_min_size(min, vec2(width, h));
    let height = c.dry(|c| add(c, area(0.0))).ceil();
    if c.live {
        paint::rect(&c.p, area(height), 18.0, t.surface_hi, Stroke::new(1.0, t.border));
        add(c, area(height));
    }
    vec2(width, height)
}

fn pill(c: &Canvas, rect: Rect, label: &str, active: bool) -> bool {
    let t = theme();
    let r = if active { c.touch(rect, "pill") } else { None };
    let hot = r.as_ref().is_some_and(|r| r.hovered());
    c.p.rect_filled(rect, 17.0, if !active || hot { t.border } else { t.surface_hover });
    let color = if active { t.text } else { t.text_mute };
    c.elide(rect.center(), Align2::CENTER_CENTER, label, 13.0, SemiBold, color, rect.width() - 16.0);
    r.is_some_and(|r| r.clicked())
}

fn pill_room(c: &Canvas, label: &str) -> f32 {
    (text::width(&c.p, label, text::font(13.0, SemiBold)) + 48.0).clamp(230.0, 300.0).ceil()
}

fn envelope(c: &mut Canvas, min: Pos2, m: &Message, tap: &mut Option<CardTap>) -> Vec2 {
    let design = match &m.extra {
        Some(Extra::Card { design, .. }) => design.as_str(),
        _ => "",
    };
    let look = paper(design);
    let button = text::width(&c.p, tr!("Abrir"), text::font(13.0, SemiBold)) + 32.0;
    let size = vec2(178.0 + 14.0 + button, 132.0);
    if !c.live {
        return size;
    }
    let (env_x, pill_x) = if m.mine { (min.x + button + 14.0, min.x) } else { (min.x, min.x + 192.0) };
    let zone = Rect::from_min_size(pos2(env_x, min.y), vec2(178.0, 132.0));
    let r = c.touch(zone, "sobre");
    let (hot, down) = r.as_ref().map_or((false, false), |r| (r.hovered(), r.is_pointer_button_down_on()));
    let ctx = c.ui.ctx().clone();
    let angle = anim::value(&ctx, c.id.with("giro"), if hot { -2.0 } else { -6.0 }, 140, Ease::OutQuad).to_radians();
    let k = anim::value(&ctx, c.id.with("escala"), if down { 0.97 } else { 1.0 }, 90, Ease::Linear);
    let (center, rot) = (zone.center(), Rot2::from_angle(angle));
    let place = |x: f32, y: f32| center + rot * (vec2(x - 82.0, y - 55.0) * k);
    let mut shape = RectShape::new(
        Rect::from_center_size(center, vec2(164.0, 110.0) * k),
        8.0,
        look.paper,
        Stroke::new(1.0, look.dark),
        StrokeKind::Inside,
    );
    shape.angle = angle;
    c.p.add(shape);
    c.p.line(vec![place(4.0, 4.0), place(82.0, 57.2), place(160.0, 4.0)], Stroke::new(1.5, look.dark));
    let font = fitted(&c.p, look.label, 15.0, 10.0, Bold, 144.0).size;
    let label = italic(&c.p, look.label, font, Bold, look.ink, 144.0, 1);
    let at = vec2(12.0 - 82.0, 100.0 - label.size().y - 55.0) * k;
    turned(&c.p, label, center, at, angle, look.ink);
    c.p.circle_filled(place(82.0, 56.0), 18.0 * k, look.accent);
    let emoji = text::galley(&c.p, look.emoji, text::font(18.0, Regular), look.ink, f32::INFINITY, 1);
    let at = vec2(-emoji.size().x / 2.0, 1.0 - emoji.size().y / 2.0);
    turned(&c.p, emoji, center, at, angle, look.ink);
    let button = Rect::from_min_size(pos2(pill_x, min.y + 49.0), vec2(button, 34.0));
    if pill(c, button, tr!("Abrir"), true) || r.is_some_and(|r| r.clicked()) {
        *tap = Some(CardTap::Open);
    }
    size
}

fn comment(c: &mut Canvas, min: Pos2, m: &Message, cx: &AppCtx, tap: &mut Option<CardTap>) -> Vec2 {
    let t = theme();
    let (likes, picture) = match &m.extra {
        Some(Extra::Comment { likes, picture }) => (*likes, picture.as_str()),
        _ => (0, ""),
    };
    let has_post = !m.cover.is_empty() || !m.video_id.is_empty();
    let head = if m.title.is_empty() { tr!("Comentario de alguien").into() } else { tr!("Comentario de %1", m.title) };
    let head_w = text::width(&c.p, &head, text::font(12.0, SemiBold)).min(250.0);
    let body = (!m.text.is_empty()).then(|| text::galley(&c.p, &m.text, text::font(14.0, Regular), t.text, 292.5, 10));
    let body_w = if m.text.is_empty() {
        0.0
    } else {
        text::galley(&c.p, &m.text, text::font(14.0, Regular), t.text, f32::INFINITY, usize::MAX).size().x
    };
    let width = (body_w.max(24.0 + head_w) + 28.0).clamp(200.0, 320.0).ceil();
    let right = |w: f32| if m.mine { min.x + width - w } else { min.x };
    let mut y = min.y;
    if has_post {
        let wide = (text::width(&c.p, tr!("Ver video"), text::font(12.0, SemiBold)) + 64.0).max(150.0);
        let r = Rect::from_min_size(pos2(right(wide), y), vec2(wide, 58.0));
        let hit = c.touch(r, "ver video");
        paint::rect(
            &c.p,
            r,
            12.0,
            if hit.as_ref().is_some_and(|h| h.hovered()) { t.surface_hover } else { Color32::TRANSPARENT },
            Stroke::new(1.0, t.border),
        );
        c.text(pos2(r.left() + 14.0, r.center().y), Align2::LEFT_CENTER, tr!("Ver video"), 12.0, SemiBold, t.text_dim);
        let thumb = Rect::from_min_size(pos2(r.right() - 40.0, r.center().y - 22.0), vec2(32.0, 44.0));
        c.p.rect_filled(thumb, 6.0, t.surface_hi);
        if c.live && !m.cover.is_empty() {
            cx.images.paint(&c.p, &m.cover, thumb, 0.0);
        }
        Icon::new("play").size(14.0).color(Color32::WHITE).paint(&c.p, thumb.center());
        if hit.is_some_and(|h| h.clicked()) {
            *tap = Some(CardTap::Video);
        }
        y += 58.0 + 4.0;
    }
    let size = boxed(c, pos2(min.x, y), width, |c, r| {
        let x = r.left() + 14.0;
        let mut y = r.top() + 12.0;
        Avatar::new(&m.image).size(18.0).paint(&c.p, pos2(x + 9.0, y + 9.0), cx);
        c.elide(pos2(x + 24.0, y + 9.0), Align2::LEFT_CENTER, &head, 12.0, SemiBold, t.text_dim, 250.0);
        y += 18.0;
        if let Some(g) = &body {
            y = text::put(&c.p, pos2(x, y + 7.0), Align2::LEFT_TOP, g.clone()).bottom();
        }
        if !picture.is_empty() {
            let area = Rect::from_min_size(pos2(x, y + 7.0), vec2(110.0, 110.0));
            if c.live {
                fit_image(c, cx, picture, area);
            }
            y = area.bottom();
        }
        if likes > 0 {
            y = c.text(pos2(x, y + 7.0), Align2::LEFT_TOP, &tr!("%1 me gusta", format_count(likes)), 11.0, Regular, t.text_mute).bottom();
        }
        y + 12.0 - r.top()
    });
    vec2(width, y - min.y + size.y)
}

pub fn fit_image(c: &Canvas, cx: &AppCtx, url: &str, area: Rect) -> Img {
    let img = cx.images.cover(url, area.size());
    if let Img::Ready(r) = &img {
        let k = (area.width() / r.natural.x).min(area.height() / r.natural.y);
        paint::image(
            &c.p,
            Rect::from_center_size(area.center(), r.natural * k),
            0.0,
            r.texture.id(),
            r.texture.size_vec2(),
            Color32::WHITE,
        );
    }
    img
}

pub fn banner(c: &mut Canvas, min: Pos2, title: &str, body: &str, covers: &[String], cx: &AppCtx) -> Vec2 {
    let t = theme();
    let covers = &covers[..covers.len().min(3)];
    boxed(c, min, 300.0, |c, r| {
        let title = text::galley(&c.p, title, text::font(15.0, Bold), t.text, 218.0, 3);
        let body = (!body.is_empty()).then(|| text::galley(&c.p, body, text::font(13.0, Regular), t.text_dim, 218.0, 3));
        let height = title.size().y + body.as_ref().map_or(0.0, |b| b.size().y + 3.0);
        let row = (height + 26.0).max(72.0);
        let cy = r.top() + row / 2.0;
        let icon = pos2(r.left() + 35.0, cy);
        c.p.circle_filled(icon, 21.0, t.surface_hover);
        Icon::new("bookmark").size(19.0).color(t.text).paint(&c.p, icon);
        let bottom = text::put(&c.p, pos2(r.left() + 68.0, cy - height / 2.0), Align2::LEFT_TOP, title).bottom();
        if let Some(b) = body {
            text::put(&c.p, pos2(r.left() + 68.0, bottom + 3.0), Align2::LEFT_TOP, b);
        }
        if covers.is_empty() {
            return row;
        }
        let n = covers.len() as f32;
        let w = (r.width() - 24.0 - (n - 1.0) * 6.0) / n;
        for (i, url) in covers.iter().enumerate() {
            let at = Rect::from_min_size(pos2(r.left() + 12.0 + i as f32 * (w + 6.0), r.top() + row), vec2(w, 118.0));
            c.p.rect_filled(at, 8.0, t.border);
            if c.live {
                cx.images.paint(&c.p, url, at, 0.0);
            }
        }
        row + 118.0 + 12.0
    })
}

fn sway(time: f64) -> (f32, f64) {
    const STEPS: [(f64, f32); 4] = [(0.11, 9.0), (0.16, -8.0), (0.14, 5.0), (0.12, 0.0)];
    let mut at = time % 3.13;
    if at < 2.6 {
        return (0.0, 2.6 - at);
    }
    at -= 2.6;
    let mut from = 0.0;
    for (len, to) in STEPS {
        if at < len {
            return (from + (to - from) * (at / len) as f32, 0.0);
        }
        (at, from) = (at - len, to);
    }
    (0.0, 0.0)
}

fn pet(c: &mut Canvas, min: Pos2, m: &Message, cx: &AppCtx) -> Vec2 {
    let t = theme();
    let expired = matches!(&m.extra, Some(Extra::App { state, .. }) if state == "EXPIRED");
    let label = if expired {
        tr!("Invitación vencida")
    } else if m.mine {
        tr!("Invitación enviada")
    } else {
        tr!("Acéptala en el teléfono")
    };
    boxed(c, min, pill_room(c, label), |c, r| {
        let (cx_, w) = (r.center().x, r.width() - 32.0);
        let egg = text::galley(&c.p, "🥚", text::font(54.0, Regular), t.text, f32::INFINITY, 1);
        let size = egg.size();
        let mut p = c.p.clone();
        let mut angle = 0.0;
        if expired {
            p.multiply_opacity(0.45);
        } else if c.live && cx.focused {
            let (a, wait) = sway(c.ui.ctx().time());
            angle = a.to_radians();
            if wait > 0.0 { c.ui.ctx().request_repaint_after(Duration::from_secs_f64(wait)) } else { anim::keep(c.ui.ctx()) }
        }
        turned(&p, egg, pos2(cx_, r.top() + 16.0 + size.y), vec2(-size.x / 2.0, -size.y), angle, t.text);
        let title = if m.mine { tr!("Invitaste a cuidar una Mascota de racha") } else { tr!("Te invitaron a cuidar una Mascota de racha") };
        let mut y = c.centered(cx_, r.top() + 16.0 + size.y + 8.0, title, 15.0, Bold, t.text, w, usize::MAX);
        if !expired {
            y = c.centered(cx_, y + 8.0, tr!("Hablen 3 días seguidos para conseguirla"), 12.0, Regular, t.text_dim, w, usize::MAX);
        }
        pill(c, Rect::from_min_size(pos2(r.left() + 16.0, y + 8.0), vec2(w, 34.0)), label, false);
        y + 8.0 + 34.0 + 16.0 - r.top()
    })
}

fn poll(c: &mut Canvas, min: Pos2, m: &Message) -> Vec2 {
    let t = theme();
    let (options, ends) = match &m.extra {
        Some(Extra::Poll { options, ends_at, .. }) => (options.as_slice(), *ends_at),
        _ => (&[][..], 0),
    };
    let ended = ends > 0 && ends < now_ms();
    boxed(c, min, 290.0, |c, r| {
        let (mid, w) = (r.center().x, r.width() - 32.0);
        let mut y = c.centered(mid, r.top() + 16.0, &m.text, 16.0, Bold, t.text, w, usize::MAX);
        let when = if ended {
            tr!("Encuesta terminada").into()
        } else if ends > 0 {
            tr!("Termina %1", format_when(ends))
        } else {
            tr!("Encuesta").into()
        };
        y = c.centered(mid, y + 8.0, &when, 11.0, Regular, t.text_mute, w, usize::MAX);
        for o in options {
            let g = text::galley(&c.p, o, text::font(13.0, SemiBold), t.text, w - 24.0, usize::MAX);
            let b = Rect::from_min_size(pos2(r.left() + 16.0, y + 8.0), vec2(w, g.size().y + 20.0));
            c.p.rect_filled(b, 10.0, t.surface);
            text::put(&c.p, pos2(b.left() + 12.0, b.center().y), Align2::LEFT_CENTER, g);
            y = b.bottom();
        }
        if !ended {
            y = c.centered(mid, y + 8.0, tr!("Vota desde el teléfono"), 11.0, Regular, t.text_mute, w, usize::MAX);
        }
        y + 16.0 - r.top()
    })
}

fn invite(c: &mut Canvas, min: Pos2, m: &Message, cx: &AppCtx, tap: &mut Option<CardTap>) -> Vec2 {
    let t = theme();
    let (members, inviter, invite_id, group) = match &m.extra {
        Some(Extra::Invite { members, inviter, invite_id, conv_id }) => (*members, inviter.as_str(), invite_id.as_str(), conv_id.as_str()),
        _ => (0, "", "", ""),
    };
    let label = if cx.clients.dm.conversation(group).is_some() { tr!("Abrir el grupo") } else { tr!("Unirse") };
    let join = std::cell::Cell::new(false);
    let size = boxed(c, min, if m.mine { 230.0 } else { pill_room(c, label) }, |c, r| {
        let (mid, w) = (r.center().x, r.width() - 32.0);
        Avatar::new(&m.image).size(62.0).paint(&c.p, pos2(mid, r.top() + 47.0), cx);
        let mut y = c.elide(pos2(mid, r.top() + 85.0), Align2::CENTER_TOP, or(&m.title, tr!("Grupo")), 16.0, Bold, t.text, w).bottom();
        let who = or(inviter, or(&m.sender_name, &m.sender_username));
        let said = if m.mine {
            tr!("Enviaste una invitación a este grupo").into()
        } else if who.is_empty() {
            tr!("Alguien te invitó a unirte a este grupo").into()
        } else {
            tr!("%1 te invitó a unirte a este grupo", who)
        };
        y = c.centered(mid, y + 7.0, &said, 12.0, Regular, t.text_dim, w, usize::MAX);
        if members > 0 {
            let s = tr!("%n miembro(s)", n = members);
            y = c.centered(mid, y + 7.0, &s, 11.0, Regular, t.text_mute, w, 1);
        }
        if !m.mine && !invite_id.is_empty() {
            if pill(c, Rect::from_min_size(pos2(r.left() + 16.0, y + 7.0), vec2(w, 34.0)), label, true) {
                join.set(true);
            }
            y += 41.0;
        }
        y + 16.0 - r.top()
    });
    if join.get() {
        *tap = Some(CardTap::Join);
    }
    size
}

fn app_card(c: &mut Canvas, min: Pos2, m: &Message) -> Vec2 {
    let t = theme();
    let g = text::galley(&c.p, &m.text, text::font(13.0, Regular), t.text, 244.0, usize::MAX);
    let width =
        (text::galley(&c.p, &m.text, text::font(13.0, Regular), t.text, f32::INFINITY, usize::MAX).size().x + 56.0).min(300.0).ceil();
    boxed(c, min, width, |c, r| {
        let height = g.size().y + 24.0;
        let cy = r.top() + height / 2.0;
        Icon::new("grid").size(16.0).color(t.text_dim).paint(&c.p, pos2(r.left() + 22.0, cy));
        text::put(&c.p, pos2(r.left() + 40.0, cy), Align2::LEFT_CENTER, g.clone());
        height
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn el_huevo_se_mece_y_vuelve() {
        assert_eq!(sway(1.0), (0.0, 1.6));
        assert!((sway(2.71 - 1e-6).0 - 9.0).abs() < 0.01);
        assert!((sway(2.87 - 1e-6).0 + 8.0).abs() < 0.01);
        assert!(sway(3.13 - 1e-6).0.abs() < 0.01);
    }
}
