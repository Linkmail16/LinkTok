use super::bubble::{Bubble, style_of};
use super::card::{self, CardTap};
use super::kit::{Canvas, italic, over_photo, put_centered, selectable};
use super::model::{Row, Status, or, thumb};
use super::peek::Peeks;
use super::preview::{self, Previews};
use super::when;
use crate::anim::{self, Ease};
use crate::app::{AppCtx, Go};
use crate::components::{Avatar, IconButton, ProgressSpinner, Spinner, at};
use crate::decode::Fit;
use crate::icons::{Icon, paint_photos};
use crate::images::Img;
use crate::paint;
use crate::state::{format_count, format_time};
use crate::text::{self, Bold, Regular, SemiBold};
use crate::theme::{alpha, argb, rgb, theme};
use egui::{Align2, Color32, Pos2, Rect, Sense, Stroke, Vec2, pos2, vec2};
use lk_dm::{Conversation, Extra, GroupInvite, Kind, Quote, Reaction, url_key};
use lk_lang::tr;
use lk_model::User;

#[derive(Clone, Debug)]
pub enum Act {
    Reply(usize),
    React(usize, String),
    Picker(usize, Rect),
    Menu(usize, Rect),
    MenuAt(usize, Pos2),
    Jump(String),
    Video(String),
    Photo(usize),
    Clip(usize),
    Read(usize),
    Mention(String, String),
    Link(String),
    Preview(String),
    Sound(String),
    Seen,
    Restore(i32, i64),
    Go(Go),
}

#[derive(Default)]
pub struct Seen {
    pub id: String,
    pub by: Vec<User>,
    pub due: Option<f64>,
    pub count: usize,
}

#[derive(Clone, Copy, Default, PartialEq)]
pub struct Sound<'a> {
    pub id: &'a str,
    pub loading: bool,
    pub playing: bool,
}

pub struct View<'a> {
    pub conv: &'a Conversation,
    pub background: bool,
    pub width: f32,
    pub sound: Sound<'a>,
    pub moving: bool,
    pub peer_read: i64,
    pub previews: &'a Previews,
    pub seen: &'a Seen,
    pub last_streak: &'a str,
    pub flash: &'a str,
    pub picker: &'a str,
}

const GAP: f32 = 4.0;
const QUARTER: i64 = 15 * 60_000;
const TOOLS: f32 = 94.0;

pub struct Neighbors<'a> {
    pub older: Option<&'a Row>,
    pub newer: Option<&'a Row>,
}

#[allow(clippy::too_many_arguments)]
pub fn show(
    c: &mut Canvas,
    min: Pos2,
    i: usize,
    row: &Row,
    near: &Neighbors,
    v: &View,
    cx: &AppCtx,
    peeks: &mut Peeks,
    acts: &mut Vec<Act>,
) -> f32 {
    let t = theme();
    let m = &row.m;
    let (older, newer) = (near.older, near.newer);
    let show_time = older.is_none_or(|o| m.time - o.m.time > QUARTER);
    let first = show_time || older.is_none_or(|o| o.m.sender != m.sender || o.is_system());
    let last = newer.is_none_or(|n| n.m.sender != m.sender || n.is_system() || n.m.time - m.time > QUARTER);
    let group_other = v.conv.is_group && !m.mine;
    let can_act = row.can_act() && !v.conv.request;
    let max = (v.width * 0.68).min(520.0);
    let mid = min.x + v.width / 2.0;
    let mut y = min.y + if first && !show_time { 6.0 } else { 0.0 };
    let mut body_top = y;

    let height = if c.live { c.dry(|c| show(c, min, i, row, near, v, cx, peeks, &mut Vec::new())) } else { 0.0 };
    let full = Rect::from_min_size(min, vec2(v.width, height));
    let mut hovered = false;
    if c.live {
        hovered = c.ui.rect_contains_pointer(full);
        let on = !v.flash.is_empty() && v.flash == m.id;
        let show = anim::toggle(c.ui.ctx(), c.id.with("aviso"), on, 350, Ease::Linear);
        let time_h = if show_time { 12.0 + 11.0 * 1.3 + 6.0 + GAP } else { 0.0 };
        if show > 0.0 {
            let r = Rect::from_min_max(pos2(min.x - 10.0, y + time_h - 4.0), pos2(full.right() + 10.0, full.bottom()));
            c.p.rect_filled(r, 10.0, t.accent_at(0.15 * show));
        }
        body_top += (time_h - GAP).max(0.0);
        if can_act {
            let r = c.ui.interact(full, c.id.with("fila"), Sense::click());
            if r.double_clicked() && r.interact_pointer_pos().is_some_and(|p| p.y >= body_top) {
                acts.push(Act::Reply(i));
            }
        }
    }

    if show_time {
        y = loose(c, v, mid, y + 12.0, &when::long(m.time), 11.0, v.width) + 6.0 + GAP;
    }
    if row.is_system() {
        y = loose(c, v, mid, y, &m.text, 12.0, v.width - 80.0);
        if let Some(Extra::Streak { days, restore_before }) = m.extra
            && v.last_streak == m.id
            && restore_before * 1000 > when::now_ms()
        {
            let label = tr!("Recuperar racha");
            let size = vec2(text::width(&c.p, label, text::font(13.0, SemiBold)), 17.0);
            let r = Rect::from_center_size(pos2(mid, y + GAP + 11.5), size);
            if v.background {
                over_photo(&c.p, r);
            }
            let hit = c.touch(r.expand(6.0), "racha");
            let color = if hit.as_ref().is_some_and(|h| h.hovered()) { t.link_hover } else { t.link };
            c.text(r.center(), Align2::CENTER_CENTER, label, 13.0, SemiBold, color);
            if hit.is_some_and(|h| h.clicked()) {
                acts.push(Act::Restore(days, restore_before));
            }
            y = r.bottom();
        }
        return y - min.y;
    }
    if group_other && first {
        let g = text::galley(&c.p, or(row.sender(), tr!("…")), text::font(11.0, Regular), t.text_mute, max, 1);
        let r = Rect::from_min_size(pos2(min.x + 40.0, y), g.size());
        if v.background {
            over_photo(&c.p, r);
        }
        text::put(&c.p, r.min, Align2::LEFT_TOP, g);
        y = r.bottom() + GAP;
    }

    let top = y;
    let side = if group_other { 40.0 } else { 0.0 };
    let mut column = 0.0f32;
    let id = c.id;
    let live = c.live;
    let mut part = |c: &mut Canvas, add: &mut dyn FnMut(&mut Canvas, Pos2) -> Vec2| {
        let size = c.dry(|c| add(c, Pos2::ZERO));
        if live {
            add(c, pos2(if m.mine { min.x + v.width - size.x } else { min.x + side }, y));
        }
        column = column.max(size.x);
        y += size.y + 2.0;
    };
    let faded = if row.status == Status::Sending { 0.6 } else { 1.0 };

    if let Some(q) = m.quote.as_ref().filter(|q| !q.text.is_empty()) {
        part(c, &mut |c, at| quote(c, at, q, max, v.background, cx, acts));
    }
    let plain = matches!(m.kind, Kind::Text | Kind::Unknown | Kind::Hidden | Kind::Unsupported | Kind::Recalled)
        || (m.kind == Kind::Audio && m.music_id.is_empty())
        || (m.kind == Kind::Profile && m.profile_username.is_empty());
    if plain {
        let said = match m.kind {
            Kind::Text => m.text.clone(),
            Kind::Recalled if !row.old_text.is_empty() => tr!("Eliminó: %1", row.old_text),
            Kind::Recalled if m.mine => tr!("Anulaste el envío de este mensaje").into(),
            Kind::Recalled if v.conv.is_group && m.sender_name.is_empty() => tr!("Alguien eliminó un mensaje").into(),
            Kind::Recalled if v.conv.is_group => tr!("%1 eliminó un mensaje", m.sender_name),
            Kind::Recalled => tr!("Se eliminó este mensaje").into(),
            Kind::Audio => format!("🎵 {}", or(&m.title, tr!("Sonido"))),
            Kind::Profile => tr!("👤 Perfil compartido: %1", m.title),
            Kind::Unsupported => tr!("Mensaje no disponible en la web").into(),
            _ => tr!("Mensaje no compatible").into(),
        };
        let links = if m.kind == Kind::Text && said.contains('.') { crate::links::find(&said) } else { Vec::new() };
        let bubble = Bubble {
            text: &said,
            mine: m.mine,
            style: style_of(&m.bubble),
            max,
            italic: m.kind != Kind::Text,
            ghost: m.kind == Kind::Recalled,
            mentions: if m.kind == Kind::Text { &m.mentions } else { &[] },
            links: &links,
        };
        part(c, &mut |c, at| {
            let out = fade(c, faded, |c| bubble.show(c, at, cx));
            if out.double_clicked && can_act {
                acts.push(Act::Reply(i));
            }
            if let Some((uid, name)) = out.mention {
                acts.push(Act::Mention(uid, name));
            }
            if let Some(url) = out.link {
                acts.push(Act::Link(url));
            }
            out.size
        });
        if let Some(url) = preview::pick(&links) {
            let (mine, ready) = (m.mine, !v.conv.request);
            part(c, &mut |c, at| fade(c, faded, |c| v.previews.show(c, at, url, mine, ready, cx, acts)));
        }
    }
    if card::is_card(m.kind) {
        let mut tap = None;
        part(c, &mut |c, at| card::show(c, at, m, cx, &mut tap));
        match tap {
            Some(CardTap::Open) => acts.push(Act::Read(i)),
            Some(CardTap::Join) => {
                if let Some(Extra::Invite { members, invite_id, conv_id, .. }) = &m.extra {
                    let (name, avatar) = (m.title.clone(), m.image.clone());
                    acts.push(Act::Go(Go::Group(GroupInvite {
                        conv_id: conv_id.clone(),
                        invite_id: invite_id.clone(),
                        name,
                        avatar,
                        members: *members,
                    })));
                }
            }
            Some(CardTap::Video) => acts.push(Act::Video(m.video_id.clone())),
            None => {}
        }
    }
    match m.kind {
        Kind::Image => part(c, &mut |c, at| fade(c, faded, |c| photo(c, at, i, row, cx, acts))),
        Kind::Clip => part(c, &mut |c, at| fade(c, faded, |c| clip(c, at, i, row, cx, peeks, acts))),
        Kind::Profile if !plain => part(c, &mut |c, at| fade(c, faded, |c| profile(c, at, row, cx, acts))),
        Kind::Audio if !plain => part(c, &mut |c, at| sound(c, at, row, v.sound, cx, acts)),
        Kind::Voice => part(c, &mut |c, at| voice(c, at, row)),
        Kind::Call => part(c, &mut |c, at| call(c, at, row)),
        Kind::Live => part(c, &mut |c, at| live_card(c, at, row, cx, acts)),
        Kind::Video | Kind::Photo => part(c, &mut |c, at| video(c, at, row, cx, acts)),
        Kind::Sticker => {
            part(c, &mut |c, at| sticker(c, at, row, v.moving, cx));
            if !m.text.is_empty() {
                let s = if m.mine { tr!("Tú: %1", m.text) } else { m.text.clone() };
                part(c, &mut |c, at| {
                    let g = italic(&c.p, &s, 12.0, Regular, t.text_mute, f32::INFINITY, 1);
                    text::put(&c.p, at, Align2::LEFT_TOP, g).size()
                });
            }
        }
        _ => {}
    }
    if !row.translation.is_empty() {
        part(c, &mut |c, at| {
            let g = italic(&c.p, &row.translation, 13.0, Regular, t.text_dim, max - 8.0, usize::MAX);
            let size = g.size();
            if c.live {
                selectable(c.ui, id.with("traducción"), at + vec2(4.0, 0.0), g, t.text_dim, t.accent_at(0.5));
            }
            vec2(size.x.ceil() + 8.0, size.y)
        });
    }
    if let Some(w) = m.whisper.as_ref().filter(|w| !w.text.is_empty()) {
        part(c, &mut |c, at| {
            let r = c.elide(at + vec2(16.0, 0.0), Align2::LEFT_TOP, &w.text, 11.0, Regular, t.cyan_text, max - 16.0);
            Icon::new("eye").size(12.0).color(t.cyan_text).paint(&c.p, pos2(at.x + 6.0, r.center().y));
            vec2(16.0 + r.width(), r.height())
        });
    }
    if !m.reactions.is_empty() {
        part(c, &mut |c, at| reactions(c, at, i, &m.reactions, can_act, acts));
    }
    if row.status == Status::Failed {
        let s = if row.error.is_empty() { tr!("No enviado").into() } else { format!("{} · {}", tr!("No enviado"), row.error) };
        part(c, &mut |c, at| {
            let g = text::galley(&c.p, &s, text::font(11.0, Regular), t.accent, max, usize::MAX);
            text::put(&c.p, at, Align2::LEFT_TOP, g).size()
        });
    }

    let bottom = (y - 2.0).max(top + if group_other { 32.0 } else { 0.0 }).max(top + if can_act { 30.0 } else { 0.0 });
    if group_other && last && c.live {
        Avatar::new(&m.sender_avatar).size(32.0).paint(&c.p, pos2(min.x + 16.0, bottom - 16.0), cx);
    }
    if can_act && c.live {
        let on = hovered || v.picker == m.id;
        let show = anim::toggle(c.ui.ctx(), c.id.with("botones"), on, 120, Ease::Linear);
        if show > 0.0 {
            let x = if m.mine { min.x + v.width - column - 8.0 - TOOLS } else { min.x + side + column + 8.0 };
            let cy = (top + bottom) / 2.0;
            for (n, icon) in ["smile", "reply", "dots"].into_iter().enumerate() {
                let r = Rect::from_min_size(pos2(x + n as f32 * 32.0, cy - 15.0), vec2(30.0, 30.0));
                let hit = at(c.ui, r, |ui| {
                    ui.set_opacity(show);
                    ui.push_id((id, n), |ui| ui.add(IconButton::new(icon).size(30.0).icon_size(16.0).plain())).inner
                });
                if hit.clicked() {
                    acts.push(match n {
                        0 => Act::Picker(i, r),
                        1 => Act::Reply(i),
                        _ => Act::Menu(i, r),
                    });
                }
            }
        }
    }
    let mut end = bottom;
    if i == 0 && m.mine && row.status == Status::Sent && !m.id.is_empty() && !v.conv.is_group {
        let read = v.peer_read > 0 && m.index > 0 && m.index <= v.peer_read;
        let right = pos2(min.x + v.width - 4.0, bottom + GAP);
        end = c.text(right, Align2::RIGHT_TOP, if read { tr!("Leído") } else { tr!("Enviado") }, 11.0, Regular, t.text_mute).bottom();
    }
    if !m.id.is_empty() && m.id == v.seen.id && !v.seen.by.is_empty() {
        let by = &v.seen.by;
        let (cy, mut x) = (bottom + GAP + 9.0, min.x + v.width - 4.0);
        let right = x;
        if by.len() > 5 {
            x = c.text(pos2(x, cy), Align2::RIGHT_CENTER, &format!("+{}", by.len() - 5), 11.0, SemiBold, t.text_mute).left() - 4.0;
        }
        x -= by.len().min(5) as f32 * 13.0 + 5.0;
        let r = Rect::from_min_max(pos2(x, cy - 9.0), pos2(right, cy + 9.0));
        for (i, u) in by.iter().take(5).enumerate() {
            Avatar::new(&u.avatar).size(18.0).border(1.5, t.bg).paint(&c.p, pos2(x + 9.0 + i as f32 * 13.0, cy), cx);
        }
        if c.touch(r, "lo vieron").is_some_and(|r| r.clicked()) {
            acts.push(Act::Seen);
        }
        end = r.bottom();
    }
    end - min.y
}

fn loose(c: &Canvas, v: &View, mid: f32, top: f32, s: &str, size: f32, width: f32) -> f32 {
    let color = theme().text_mute;
    let put = |p: &egui::Painter| put_centered(p, pos2(mid, top), s, text::font(size, Regular), color, width, usize::MAX, 1.0);
    if v.background {
        let mut p = c.p.clone();
        p.set_invisible();
        over_photo(&c.p, put(&p));
    }
    put(&c.p).bottom()
}

fn fade<R>(c: &mut Canvas, opacity: f32, add: impl FnOnce(&mut Canvas) -> R) -> R {
    if opacity >= 1.0 || !c.live {
        return add(c);
    }
    let old = (c.p.clone(), c.ui.opacity());
    c.ui.multiply_opacity(opacity);
    c.p.multiply_opacity(opacity);
    let out = add(c);
    c.ui.set_opacity(old.1);
    c.p = old.0;
    out
}

fn quote(c: &mut Canvas, min: Pos2, q: &Quote, max: f32, background: bool, cx: &AppCtx, acts: &mut Vec<Act>) -> Vec2 {
    let t = theme();
    let has = !q.image.is_empty();
    let square = matches!(q.kind, Kind::Sticker | Kind::Audio | Kind::Profile);
    let thumb = match (has, square) {
        (false, _) => Vec2::ZERO,
        (_, true) => vec2(40.0, 40.0),
        _ => vec2(34.0, 46.0),
    };
    let extra = if has { thumb.x + 10.0 } else { 0.0 };
    let title = if q.mine {
        tr!("Respondiendo a ti").into()
    } else if q.name.is_empty() {
        tr!("Respondiendo a un mensaje").into()
    } else {
        tr!("Respondiendo a %1", q.name)
    };
    let title = text::galley(&c.p, &title, text::font(11.0, Regular), t.text_mute, max - 24.0 - extra, 1);
    let lines: Vec<_> =
        q.text.lines().map(|l| text::galley(&c.p, l, text::font(12.0, Regular), t.text_dim, max - 24.0 - extra, 1)).collect();
    let inner = lines.iter().map(|g| g.size().x).fold(title.size().x, f32::max);
    let text_h = title.size().y + lines.iter().map(|g| g.size().y).sum::<f32>();
    let size = vec2((inner + 24.0 + extra).min(max).ceil(), text_h.max(thumb.y).ceil() + 14.0);
    if !c.live {
        return size;
    }
    let r = Rect::from_min_size(min, size);
    let hit = if q.id.is_empty() { None } else { c.touch(r, "cita") };
    let hot = hit.as_ref().is_some_and(|h| h.hovered());
    paint::rect(
        &c.p,
        r,
        12.0,
        if background {
            alpha(t.surface, 0.8)
        } else if hot {
            t.tint
        } else {
            Color32::TRANSPARENT
        },
        Stroke::new(1.0, t.border),
    );
    let mut x = r.left() + 12.0;
    if has {
        let at = Rect::from_min_size(pos2(r.left() + 8.0, r.center().y - thumb.y / 2.0), thumb);
        x = at.right() + 10.0;
        let img = if square {
            card::fit_image(c, cx, &q.image, at)
        } else {
            c.p.rect_filled(at, 6.0, t.surface_hi);
            cx.images.paint(&c.p, &q.image, at, 0.0);
            cx.images.cover(&q.image, at.size())
        };
        if matches!(img, Img::Loading) {
            Spinner::new().size(14.0).stroke(2.0).paint(&c.p, at.center());
        } else if q.kind == Kind::Video {
            Icon::new("play").size(14.0).color(Color32::WHITE).paint(&c.p, at.center());
        } else if q.kind == Kind::Photo {
            paint_photos(&c.p, at.center(), 13.0, Color32::WHITE);
        }
    }
    let mut y = r.center().y - text_h / 2.0;
    for g in std::iter::once(title).chain(lines) {
        y = text::put(&c.p, pos2(x, y), Align2::LEFT_TOP, g).bottom();
    }
    if hit.is_some_and(|h| h.clicked()) {
        acts.push(Act::Jump(q.id.clone()));
    }
    size
}

fn fitted(w: f32, h: f32) -> Vec2 {
    let k = (240.0 / w).min(320.0 / h);
    (vec2(w, h) * k).round()
}

fn percent(cx: &AppCtx, key: &str) -> Option<u32> {
    u32::try_from(cx.clients.dm.transfers().value(key)).ok()
}

fn open_or_menu(hit: Option<egui::Response>, open: Act, i: usize, row: &Row, acts: &mut Vec<Act>) {
    let Some(h) = hit else { return };
    if h.clicked() {
        acts.push(open);
    } else if let Some(at) = h.interact_pointer_pos().filter(|_| h.secondary_clicked() && row.can_act()) {
        acts.push(Act::MenuAt(i, at));
    }
}

fn photo(c: &mut Canvas, min: Pos2, i: usize, row: &Row, cx: &AppCtx, acts: &mut Vec<Act>) -> Vec2 {
    let (t, media) = (theme(), &row.m.media);
    let local = row.local.as_ref().map(|p| crate::images::local(p));
    let url = local.clone().unwrap_or_else(|| thumb(media));
    let sending = row.status == Status::Sending;
    let img = if url.is_empty() { None } else { Some(cx.images.cover(&url, vec2(240.0, 320.0))) };
    let size = match &img {
        _ if media.w > 0 && media.h > 0 => fitted(media.w as f32, media.h as f32),
        Some(Img::Ready(r)) if local.is_some() => fitted(r.natural.x, r.natural.y),
        _ => fitted(3.0, 4.0),
    };
    if !c.live {
        return size;
    }
    let r = Rect::from_min_size(min, size);
    match &img {
        Some(Img::Ready(i)) => paint::image(&c.p, r, 16.0, i.texture.id(), i.texture.size_vec2(), Color32::WHITE),
        _ => _ = c.p.rect_filled(r, 16.0, t.surface_hi),
    }
    let gave_up = img.is_none() && when::now_ms() - row.m.time > 90_000;
    if (gave_up || matches!(img, Some(Img::Failed))) && !sending {
        Icon::new("camera").size(22.0).color(t.text_mute).paint(&c.p, r.center() - vec2(0.0, 9.0));
        c.centered(r.center().x, r.center().y + 6.0, tr!("No se pudo cargar la foto"), 11.0, Regular, t.text_mute, r.width() - 16.0, 3);
    } else if sending || img.is_none() || matches!(img, Some(Img::Loading)) {
        let key = if sending { &row.m.client_id } else { url_key(&media.thumb_url) };
        ProgressSpinner::new(percent(cx, key)).paint(&c.p, r.center());
    }
    if gave_up || !media.url.is_empty() || !media.thumb_url.is_empty() {
        open_or_menu(c.touch(r, "foto"), Act::Photo(i), i, row, acts);
    }
    size
}

fn clip(c: &mut Canvas, min: Pos2, i: usize, row: &Row, cx: &AppCtx, peeks: &mut Peeks, acts: &mut Vec<Act>) -> Vec2 {
    let (t, media) = (theme(), &row.m.media);
    let url = thumb(media);
    let shown = !url.is_empty() && matches!(cx.images.cover(&url, vec2(240.0, 320.0)), Img::Ready(_));
    let peek = row.local.as_ref().filter(|_| !shown).map(|f| peeks.get(f, cx));
    let size = match &peek {
        _ if media.w > 0 && media.h > 0 => fitted(media.w as f32, media.h as f32),
        Some(p) if p.aspect() > 0.0 => fitted(p.aspect() * 100.0, 100.0),
        _ => fitted(9.0, 12.0),
    };
    if !c.live {
        return size;
    }
    let r = Rect::from_min_size(min, size);
    paint::rect(&c.p, r, 14.0, t.surface_hi, Stroke::new(1.0, t.border));
    match &peek {
        Some(p) => p.paint(&c.p, r.shrink(1.0), 0.0, 12.0),
        None if shown => _ = cx.images.paint(&c.p, &url, r.shrink(1.0), 0.0),
        None => {}
    }
    let sending = row.status == Status::Sending;
    let done = percent(cx, if sending { &row.m.client_id } else { &row.m.id });
    if sending || done.is_some() {
        ProgressSpinner::new(done).size(48.0).paint(&c.p, r.center());
    } else {
        c.p.circle_filled(r.center(), 24.0, argb(0x8c000000));
        Icon::new("play").size(20.0).color(Color32::WHITE).paint(&c.p, r.center() + vec2(1.0, 0.0));
    }
    if row.m.voice_secs > 0 && peek.is_none() {
        let s = format_time(f64::from(row.m.voice_secs));
        let at = r.max - vec2(9.0, 9.0);
        c.text(at + vec2(0.0, 1.0), Align2::RIGHT_BOTTOM, &s, 12.0, SemiBold, argb(0x80000000));
        c.text(at, Align2::RIGHT_BOTTOM, &s, 12.0, SemiBold, Color32::WHITE);
    }
    if !media.url.is_empty() || row.local.is_some() {
        open_or_menu(c.touch(r, "video"), Act::Clip(i), i, row, acts);
    }
    size
}

fn profile(c: &mut Canvas, min: Pos2, row: &Row, cx: &AppCtx, acts: &mut Vec<Act>) -> Vec2 {
    let (t, m) = (theme(), &row.m);
    let size = vec2(240.0, 150.0);
    if !c.live {
        return size;
    }
    let r = Rect::from_min_size(min, size);
    let hit = c.touch(r, "perfil");
    paint::rect(
        &c.p,
        r,
        18.0,
        if hit.as_ref().is_some_and(|h| h.hovered()) { t.surface_hover } else { t.surface_hi },
        Stroke::new(1.0, t.border),
    );
    let mid = r.center().x;
    let height = 56.0 + 14.0 * 1.3 + 12.0 * 1.3 * 2.0 + 18.0;
    let mut y = r.center().y - height / 2.0;
    Avatar::new(&m.image).size(56.0).paint(&c.p, pos2(mid, y + 28.0), cx);
    y += 62.0;
    y = c.elide(pos2(mid, y), Align2::CENTER_TOP, or(&m.title, &m.profile_username), 14.0, Bold, t.text, 210.0).bottom() + 6.0;
    y = c.elide(pos2(mid, y), Align2::CENTER_TOP, &format!("@{}", m.profile_username), 12.0, Regular, t.text_dim, 210.0).bottom() + 6.0;
    c.text(pos2(mid, y), Align2::CENTER_TOP, tr!("Ver perfil"), 12.0, SemiBold, t.accent);
    if hit.is_some_and(|h| h.clicked()) {
        acts.push(Act::Go(Go::profile(&m.profile_username, &m.title, &m.image)));
    }
    size
}

fn sound(c: &mut Canvas, min: Pos2, row: &Row, sound: Sound, cx: &AppCtx, acts: &mut Vec<Act>) -> Vec2 {
    let (t, m) = (theme(), &row.m);
    let title = text::galley(&c.p, &m.title, text::font(14.0, Bold), t.text, 168.0, 2);
    let count = (m.music_count > 0).then(|| tr!("%1 videos", format_count(m.music_count)));
    let info = 11.0 * 1.3 + 3.0 + title.size().y + if count.is_some() { 3.0 + 12.0 * 1.3 } else { 0.0 };
    let top = info.max(56.0);
    let cover_w = (236.0 - 12.0) / 3.0;
    let covers = if m.music_covers.is_empty() { 0.0 } else { cover_w * 4.0 / 3.0 + 10.0 };
    let size = vec2(260.0, (12.0 + top + 10.0 + covers + 34.0 + 12.0).ceil());
    if !c.live {
        return size;
    }
    let r = Rect::from_min_size(min, size);
    paint::rect(&c.p, r, 18.0, t.surface_hi, Stroke::new(1.0, t.border));
    let cover = Rect::from_min_size(r.min + vec2(12.0, 12.0), vec2(56.0, 56.0));
    let hit = c.touch(cover, "escuchar");
    let mine = sound.id == m.music_id;
    let (playing, loading) = (mine && sound.playing, mine && sound.loading);
    c.p.rect_filled(cover, 10.0, t.border);
    cx.images.paint(&c.p, &m.image, cover, 0.0);
    c.p.rect_filled(cover, 10.0, argb(if playing || hit.as_ref().is_some_and(|h| h.hovered()) { 0x80000000 } else { 0x4d000000 }));
    if loading {
        Spinner::new().size(20.0).color(Color32::WHITE).paint(&c.p, cover.center());
    } else {
        let (icon, dx) = if playing { ("pause", 0.0) } else { ("play", 2.0) };
        Icon::new(icon).size(22.0).filled(true).color(Color32::WHITE).paint(&c.p, cover.center() + vec2(dx, 0.0));
    }
    let x = cover.right() + 12.0;
    let y = r.top() + 12.0 + (top - info) / 2.0;
    Icon::new("music").size(13.0).color(t.accent).paint(&c.p, pos2(x + 6.5, y + 7.0));
    let b = c.text(pos2(x + 18.0, y), Align2::LEFT_TOP, tr!("Sonido"), 11.0, SemiBold, t.text_dim).bottom();
    let b = text::put(&c.p, pos2(x, b + 3.0), Align2::LEFT_TOP, title).bottom();
    if let Some(s) = count {
        c.text(pos2(x, b + 3.0), Align2::LEFT_TOP, &s, 12.0, Regular, t.text_mute);
    }
    let y = r.top() + 12.0 + top + 10.0;
    for (n, url) in m.music_covers.iter().enumerate() {
        let at = Rect::from_min_size(pos2(r.left() + 12.0 + n as f32 * (cover_w + 6.0), y), vec2(cover_w, cover_w * 4.0 / 3.0));
        if at.right() > r.right() {
            break;
        }
        c.p.rect_filled(at, 8.0, t.border);
        cx.images.paint(&c.p, url, at, 0.0);
    }
    let open = Rect::from_min_size(pos2(r.left() + 12.0, y + covers), vec2(236.0, 34.0));
    let o = c.touch(open, "ver sonido");
    c.p.rect_filled(open, 10.0, if o.as_ref().is_some_and(|h| h.hovered()) { t.border } else { t.surface_hover });
    c.text(open.center(), Align2::CENTER_CENTER, tr!("Ver sonido"), 13.0, SemiBold, t.text);
    if hit.is_some_and(|h| h.clicked()) {
        acts.push(Act::Sound(m.music_id.clone()));
    }
    if o.is_some_and(|h| h.clicked()) {
        let music = lk_model::Music { id: m.music_id.clone(), title: m.title.clone(), cover: m.image.clone(), ..Default::default() };
        acts.push(Act::Go(Go::Music(music)));
    }
    size
}

fn voice(c: &mut Canvas, min: Pos2, row: &Row) -> Vec2 {
    let (t, m) = (theme(), &row.m);
    let n = m.voice_wave.len() as f32;
    let wave = (n * 5.0 - 2.0).max(0.0);
    let time = format_time(f64::from(m.voice_secs));
    let width = 26.0 + 10.0 + wave + 10.0 + text::width(&c.p, &time, text::font(12.0, SemiBold));
    let hint = tr!("Escúchala en el teléfono");
    let size = vec2(width.max(text::width(&c.p, hint, text::font(10.0, Regular))) + 28.0, 54.0);
    if !c.live {
        return size;
    }
    let r = Rect::from_min_size(min, size);
    let pick = |mine, other| if m.mine { mine } else { other };
    c.p.rect_filled(r, 18.0, pick(t.accent, t.surface_hi));
    let (mut x, y) = (r.left() + 14.0, r.center().y - 6.0);
    c.p.circle_filled(pos2(x + 13.0, y), 13.0, pick(argb(0x33ffffff), t.border));
    c.text(pos2(x + 13.0, y), Align2::CENTER_CENTER, "🎤", 12.0, Regular, t.text);
    x += 36.0;
    let (p, wave) = (c.p.clone(), Rect::from_min_size(pos2(x, y - 11.0), vec2(wave, 22.0)));
    crate::mirror::island(c.ui, wave, |_| {
        for v in &m.voice_wave {
            let bar = Rect::from_center_size(pos2(x + 1.5, y), vec2(3.0, (v * 22.0).max(3.0)));
            p.rect_filled(bar, 1.5, pick(argb(0xccffffff), t.text_dim));
            x += 5.0;
        }
    });
    x += if n > 0.0 { 8.0 } else { 10.0 };
    c.text(pos2(x, y), Align2::LEFT_CENTER, &time, 12.0, SemiBold, pick(Color32::WHITE, t.text));
    c.text(pos2(r.left() + 14.0, r.bottom() - 5.0), Align2::LEFT_BOTTOM, hint, 10.0, Regular, pick(argb(0xb3ffffff), t.text_mute));
    size
}

fn call(c: &mut Canvas, min: Pos2, row: &Row) -> Vec2 {
    let (t, m) = (theme(), &row.m);
    let info = m.call.clone().unwrap_or_default();
    let time = (info.duration > 0).then(|| when::call(info.duration));
    let w = text::width(&c.p, &m.text, text::font(14.0, SemiBold))
        .max(time.as_ref().map_or(0.0, |s| text::width(&c.p, s, text::font(12.0, Regular))));
    let size = vec2(38.0 + 12.0 + w + 28.0, 60.0);
    if !c.live {
        return size;
    }
    let r = Rect::from_min_size(min, size);
    c.p.rect_filled(r, 20.0, t.surface_hi);
    let at = pos2(r.left() + 31.0, r.center().y);
    let color = if info.missed { t.accent } else { t.text };
    c.p.circle_filled(at, 19.0, t.surface_hover);
    Icon::new(if info.missed {
        "phone-missed"
    } else if info.video {
        "video"
    } else {
        "phone"
    })
    .size(18.0)
    .color(color)
    .paint(&c.p, at);
    let (x, up) = (r.left() + 62.0, if time.is_some() { 9.0 } else { 0.0 });
    c.text(pos2(x, at.y - up), Align2::LEFT_CENTER, &m.text, 14.0, SemiBold, color);
    if let Some(s) = time {
        c.text(pos2(x, at.y + 10.5), Align2::LEFT_CENTER, &s, 12.0, Regular, t.text_mute);
    }
    size
}

fn live_card(c: &mut Canvas, min: Pos2, row: &Row, cx: &AppCtx, acts: &mut Vec<Act>) -> Vec2 {
    let (t, m) = (theme(), &row.m);
    let size = vec2(210.0, 280.0);
    if !c.live {
        return size;
    }
    let r = Rect::from_min_size(min, size);
    let state = cx.clients.dm.live_state(&m.room_id);
    c.p.rect_filled(r, 18.0, rgb(0x3a3330));
    if !m.cover.is_empty() {
        match cx.images.get(&m.cover, Fit::Width(12)) {
            Img::Ready(i) => {
                paint::image(&c.p, r, 18.0, i.texture.id(), i.texture.size_vec2(), Color32::WHITE);
                c.p.rect_filled(r, 18.0, argb(0x73000000));
            }
            Img::Loading => Spinner::new().size(24.0).paint(&c.p, r.center()),
            Img::Failed => {}
        }
    }
    let mid = r.center().x;
    let title_h = 13.0 * 1.3;
    let head = if state == 1 { 22.0 } else { 15.0 * 1.3 };
    let button = !m.live_username.is_empty();
    let height = head + 10.0 + 18.0 + 10.0 + 52.0 + 10.0 + title_h + if button { 44.0 } else { 0.0 };
    let mut y = r.center().y - height / 2.0;
    if state == 1 {
        let w = text::width(&c.p, tr!("EN VIVO"), text::font(11.0, Bold)) + 16.0;
        let b = Rect::from_min_size(pos2(mid - w / 2.0, y), vec2(w, 22.0));
        c.p.rect_filled(b, 6.0, t.like);
        c.text(b.center(), Align2::CENTER_CENTER, tr!("EN VIVO"), 11.0, Bold, Color32::WHITE);
    } else {
        c.elide(
            pos2(mid, y),
            Align2::CENTER_TOP,
            if state == 0 { tr!("LIVE terminado") } else { "LIVE" },
            15.0,
            SemiBold,
            argb(0xb3ffffff),
            r.width() - 28.0,
        );
    }
    y += head + 38.0;
    Avatar::new(&m.image).size(52.0).border(1.5, Color32::WHITE).paint(&c.p, pos2(mid, y + 26.0), cx);
    y += 62.0;
    c.elide(pos2(mid, y), Align2::CENTER_TOP, &m.title, 13.0, Bold, Color32::WHITE, r.width() - 28.0);
    y += title_h + 10.0;
    if button {
        let label = if state == 1 { tr!("Ver LIVE") } else { tr!("Ver perfil") };
        let wide = (text::width(&c.p, label, text::font(13.0, SemiBold)) + 28.0).max(150.0).min(r.width() - 28.0);
        let b = Rect::from_min_size(pos2(mid - wide / 2.0, y), vec2(wide, 34.0));
        let hit = c.touch(b, "ver");
        c.p.rect_filled(b, 17.0, if hit.as_ref().is_some_and(|h| h.hovered()) { t.accent_hover } else { t.accent });
        c.text(b.center(), Align2::CENTER_CENTER, label, 13.0, SemiBold, Color32::WHITE);
        if hit.is_some_and(|h| h.clicked()) {
            acts.push(Act::Go(if state == 1 {
                Go::LiveUser(m.live_username.clone())
            } else {
                Go::profile(&m.live_username, &m.title, &m.image)
            }));
        }
    }
    size
}

fn video(c: &mut Canvas, min: Pos2, row: &Row, cx: &AppCtx, acts: &mut Vec<Act>) -> Vec2 {
    let (t, m) = (theme(), &row.m);
    let size = vec2(168.0, 224.0);
    if !c.live {
        return size;
    }
    let r = Rect::from_min_size(min, size);
    let hit = c.touch(r, "publicación");
    let img = if m.cover.is_empty() { Img::Failed } else { cx.images.cover(&m.cover, size) };
    match &img {
        Img::Ready(i) => paint::image(&c.p, r, 14.0, i.texture.id(), i.texture.size_vec2(), Color32::WHITE),
        _ => _ = c.p.rect_filled(r, 14.0, t.surface_hi),
    }
    if matches!(img, Img::Loading) {
        Spinner::new().size(26.0).paint(&c.p, r.center());
    }
    let shade = Rect::from_min_max(pos2(r.left(), r.bottom() - 64.0), r.max);
    paint::gradient(&c.p, shade, [0.0, 0.0, 14.0, 14.0], Color32::TRANSPARENT, argb(0xcc000000), false);
    if m.gone {
        c.p.rect_filled(r, 14.0, argb(0xb3000000));
        Icon::new("ban").size(26.0).color(Color32::WHITE).paint(&c.p, r.center() - vec2(0.0, 19.5));
        c.centered(r.center().x, r.center().y + 1.0, tr!("Ya no está\ndisponible"), 12.0, SemiBold, Color32::WHITE, 148.0, 4);
    }
    if m.kind == Kind::Photo {
        paint_photos(&c.p, pos2(r.right() - 18.5, r.top() + 18.5), 17.0, Color32::WHITE);
    } else if !m.gone {
        Icon::new("play").size(18.0).color(Color32::WHITE).paint(&c.p, r.min + vec2(19.0, 19.0));
    }
    let title = text::galley(&c.p, &m.title, text::font(11.0, Regular), Color32::WHITE, 148.0, 2);
    text::put(&c.p, pos2(r.left() + 10.0, r.bottom() - 10.0), Align2::LEFT_BOTTOM, title);
    if hit.is_some_and(|h| h.clicked()) {
        acts.push(Act::Video(m.video_id.clone()));
    }
    size
}

fn sticker(c: &mut Canvas, min: Pos2, row: &Row, moving: bool, cx: &AppCtx) -> Vec2 {
    let size = vec2(120.0, 120.0);
    if !c.live || !moving {
        return size;
    }
    let r = Rect::from_min_size(min, size);
    match card::fit_image(c, cx, &row.m.image, r) {
        Img::Loading => Spinner::new().size(24.0).paint(&c.p, r.center()),
        Img::Failed => {
            let g = italic(&c.p, tr!("Sticker"), 12.0, Regular, theme().text_mute, 120.0, 1);
            text::put(&c.p, r.center(), Align2::CENTER_CENTER, g);
        }
        Img::Ready(_) => {}
    }
    size
}

fn reactions(c: &mut Canvas, min: Pos2, i: usize, list: &[Reaction], can_act: bool, acts: &mut Vec<Act>) -> Vec2 {
    let t = theme();
    let mut x = min.x;
    for (n, e) in list.iter().enumerate() {
        let s = if e.count > 1 { format!("{} {}", e.emoji, e.count) } else { e.emoji.clone() };
        let w = text::width(&c.p, &s, text::font(12.0, Regular)) + 14.0;
        let r = Rect::from_min_size(pos2(x, min.y + 2.0), vec2(w, 24.0));
        let (fill, border) = if e.mine { (t.accent_at(0.2), t.accent) } else { (t.surface_hi, t.border_soft) };
        paint::rect(&c.p, r, 12.0, fill, Stroke::new(1.0, border));
        c.text(r.center(), Align2::CENTER_CENTER, &s, 12.0, Regular, t.text);
        if can_act && c.touch(r, ("reacción", n)).is_some_and(|h| h.clicked()) {
            acts.push(Act::React(i, e.emoji.clone()));
        }
        x += w + 4.0;
    }
    vec2(x - 4.0 - min.x, 26.0)
}
