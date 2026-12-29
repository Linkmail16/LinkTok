use super::kit::{self, MenuLook, menu_rows};
use super::people::{Asked, Choice};
use super::{Messages, many, when};
use crate::app::AppCtx;
use crate::components::{Avatar, IconButton, List, Popup, Side, Spinner, at, touch_as};
use crate::icons::Icon;
use crate::state::{format_left, format_when};
use crate::text::{self, Bold, Regular, SemiBold};
use crate::theme::{rgb, theme};
use crate::{anim, paint};
use egui::{Align2, Color32, CursorIcon, Painter, Pos2, Rect, Sense, Stroke, Ui, pos2, vec2};
use lk_dm::Conversation;
use lk_lang::tr;
use std::collections::HashSet;
use std::time::Duration;

#[derive(Default)]
pub struct ChatList {
    shown: Vec<Conversation>,
    pub requests: bool,
    filter: String,
    pub error: String,
    pub new_menu: Popup,
    pub allowed: HashSet<String>,
}

impl ChatList {
    pub fn is_empty(&self) -> bool {
        self.shown.is_empty()
    }

    pub fn all(&self) -> &[Conversation] {
        &self.shown
    }

    pub fn find(&self, id: &str) -> Option<Conversation> {
        self.shown.iter().find(|c| c.id == id).cloned()
    }

    pub fn sync(&mut self, marked: &mut many::Marked, cx: &AppCtx) {
        let dm = &cx.clients.dm;
        self.shown = if self.requests { dm.requests() } else { dm.conversations() };
        if !self.requests {
            marked.settle(&mut self.shown);
        }
        let q = self.filter.trim().to_lowercase();
        if !q.is_empty() {
            self.shown.retain(|c| format!("{} {}", c.name, c.username).to_lowercase().contains(&q));
        }
        if self.requests && self.shown.is_empty() && q.is_empty() {
            self.requests = false;
            self.shown = dm.conversations();
        }
    }

    pub fn fake(&mut self, list: Vec<Conversation>) {
        self.shown = list;
    }
}

impl Messages {
    pub(super) fn list_ui(&mut self, ui: &mut Ui, full: Rect, line: bool, cx: &mut AppCtx) {
        let t = theme();
        if line {
            ui.painter().vline(full.right() - 0.5, full.y_range(), Stroke::new(1.0, t.border_soft));
        }
        let head = Rect::from_min_size(full.min, vec2(full.width(), 76.0));
        if self.marked.is_on() {
            let shown = std::mem::take(&mut self.list.shown);
            self.many_head(ui, head, &shown);
            self.list.shown = shown;
            if !self.marked.is_on() {
                self.sync(cx);
            }
        } else {
            self.list_head(ui, head, cx);
        }
        let search = Rect::from_min_size(pos2(full.left() + 16.0, head.bottom()), vec2(full.width() - 32.0, 38.0));
        if self.list_search(ui, search) {
            self.sync(cx);
        }

        let area = Rect::from_min_max(pos2(full.left() + 8.0, search.bottom() + 8.0), pos2(full.right() - 8.0, full.bottom()));
        let marking = self.marked.is_on();
        let bar = Rect::from_min_max(pos2(full.left(), full.bottom() - many::BAR), pos2(full.right() - 1.0, full.bottom()));
        let area = if marking { area.with_max_y(bar.top()) } else { area };
        let requests = cx.clients.dm.request_count();
        let extra = usize::from(self.list.requests || requests > 0);
        let chats = std::mem::take(&mut self.list.shown);
        let (mut open, mut menu, mut see_requests, mut marks) = (None, None, false, None);
        let menu_for = self.chat_menu.conv.as_ref().filter(|_| self.chat_menu.popup.is_open()).map(|c| c.id.clone());
        let name = if self.list.requests { "solicitudes" } else { "chats" };
        at(ui, area, |ui| {
            ui.set_clip_rect(area);
            List::new(name, chats.len() + extra).of((self.list.requests, self.list.filter.trim())).estimate(72.0).spacing(2.0).show(
                ui,
                |ui, i| {
                    let Some(i) = i.checked_sub(extra) else {
                        if self.list.requests {
                            request_note(ui)
                        } else {
                            see_requests = request_row(ui, cx)
                        }
                        return;
                    };
                    let c = &chats[i];
                    let (row, _) = ui.allocate_exact_size(vec2(ui.available_width(), 72.0), Sense::hover());
                    match chat_row(
                        ui,
                        row,
                        c,
                        c.id == self.conv_id,
                        menu_for.as_ref() == Some(&c.id),
                        self.list.requests,
                        marking.then(|| self.marked.has(&c.id)),
                        cx,
                    ) {
                        Some(Tap::Open) => open = Some(c.id.clone()),
                        Some(Tap::Mark(range)) => marks = Some((c.id.clone(), range)),
                        Some(Tap::Menu(at)) => menu = Some((c.id.clone(), at)),
                        None => {}
                    }
                },
            );
        });
        let empty = chats.is_empty();
        if let Some((id, range)) = marks {
            if marking {
                self.marked.tap(&id, range, &chats);
            } else {
                self.marked.start(&id, &chats);
            }
            ui.ctx().request_repaint();
        }
        self.list.shown = chats;
        if marking {
            self.many_bar(ui, bar, cx);
        }
        if empty {
            let q = !self.list.filter.trim().is_empty();
            if cx.clients.dm.loading() {
                Spinner::new().size(30.0).paint(ui.painter(), area.center());
            } else if requests == 0 || q {
                let s = if !self.list.error.is_empty() {
                    format!("{}\n{}", tr!("No se pudieron cargar los mensajes"), self.list.error)
                } else if q {
                    tr!("Sin resultados").into()
                } else {
                    tr!("Aún no tienes mensajes").into()
                };
                kit::put_centered(
                    ui.painter(),
                    area.center() - vec2(0.0, 9.0),
                    &s,
                    text::font(13.0, Regular),
                    t.text_mute,
                    area.width() - 48.0,
                    6,
                    1.0,
                );
            }
        }
        if see_requests {
            self.marked.stop();
            self.list.requests = true;
            self.sync(cx);
        }
        if let Some(id) = open {
            self.pick(&id, cx);
        }
        if let Some((id, at)) = menu {
            self.open_chat_menu(&id, at, cx);
        }
    }

    fn list_head(&mut self, ui: &mut Ui, r: Rect, cx: &mut AppCtx) {
        let t = theme();
        let cy = r.center().y;
        let button =
            |ui: &mut Ui, x: f32, b: IconButton| at(ui, Rect::from_center_size(pos2(x, cy), vec2(36.0, 36.0)), |ui| ui.add(b.size(36.0)));
        let (mut x, mut size, mut title) = (r.left() + 24.0, 24.0, tr!("Mensajes"));
        if self.list.requests {
            if button(ui, r.left() + 30.0, IconButton::new("arrow-left").icon_size(18.0).color(t.text).plain()).clicked() {
                self.list.requests = false;
                self.sync(cx);
            }
            (x, size, title) = (r.left() + 54.0, 18.0, tr!("Solicitudes de mensajes"));
        }
        let room = r.right() - if self.list.requests { 60.0 } else { 98.0 } - x;
        let font = kit::fitted(ui.painter(), title, size, 13.0, Bold, room);
        text::elide(ui.painter(), pos2(x, cy), Align2::LEFT_CENTER, title, font, t.text, room);
        let refresh = ui.push_id("recargar", |ui| button(ui, r.right() - 34.0, IconButton::new("refresh").icon_size(17.0).plain())).inner;
        if refresh.clicked() {
            cx.clients.dm.refresh_inbox();
        }
        if self.list.requests {
            return;
        }
        let on = self.list.new_menu.is_open();
        let plus =
            IconButton::new("plus").icon_size(19.0).color(t.text).fill(if on { t.surface_hover } else { Color32::TRANSPARENT }, t.tint);
        let plus = ui.push_id("nuevo", |ui| button(ui, r.right() - 76.0, plus)).inner;
        if plus.clicked() {
            self.list.new_menu.toggle(ui.ctx());
        }
        let items = [(false, "pencil", tr!("Nuevo mensaje"), false), (true, "users", tr!("Nuevo grupo"), false)];
        self.list.new_menu.width(kit::menu_width(ui.ctx(), &items, 230.0)).style(6.0, 14.0);
        let anchor = plus.rect.with_max_y(plus.rect.bottom() - 2.0);
        if let Some(Some(group)) = self.list.new_menu.show(ui.ctx(), anchor, Side::BelowRight, |ui| menu_rows(ui, MenuLook::plus(), &items))
        {
            self.list.new_menu.close();
            if group {
                self.new_group(None, cx);
            } else {
                self.people.choose(Choice { title: tr!("Nuevo mensaje").into(), multi: false, ..Choice::new(Asked::Chat) }, cx);
            }
        }
    }

    fn list_search(&mut self, ui: &mut Ui, r: Rect) -> bool {
        let t = theme();
        let id = ui.unique_id().with("buscar chat");
        let back = ui.interact(r, id.with("fondo"), Sense::click()).on_hover_cursor(CursorIcon::Text);
        let focus = ui.memory(|m| m.has_focus(id));
        ui.painter().rect_filled(r, 19.0, if focus { t.surface_hi } else { t.tint });
        Icon::new("search").size(15.0).color(t.text_mute).paint(ui.painter(), pos2(r.left() + 20.5, r.center().y));
        let inner = Rect::from_min_max(pos2(r.left() + 38.0, r.top()), pos2(r.right() - 34.0, r.bottom()));
        let esc = kit::escaped(ui, id);
        let e = kit::field(ui, inner, id, &mut self.list.filter, tr!("Buscar un chat"), 13.0, usize::MAX);
        if back.clicked() {
            e.request_focus();
        }
        let mut changed = e.changed();
        if !self.list.filter.is_empty() {
            let x = Rect::from_center_size(pos2(r.right() - 19.5, r.center().y), vec2(29.0, 29.0));
            Icon::new("x").size(13.0).color(t.text_dim).paint(ui.painter(), x.center());
            if touch_as(ui, x, "borrar").clicked() || esc {
                self.list.filter.clear();
                e.request_focus();
                changed = true;
            }
        }
        changed
    }
}

enum Tap {
    Open,
    Mark(bool),
    Menu(Result<Rect, Pos2>),
}

fn request_note(ui: &mut Ui) {
    let s = tr!("Abrirlas aquí no avisa que las viste. Solo se aceptan con el botón Aceptar.");
    let g = text::galley(ui.painter(), s, text::font(12.0, Regular), theme().text_mute, ui.available_width() - 28.0, 9);
    let (r, _) = ui.allocate_exact_size(vec2(ui.available_width(), (g.size().y + 12.0).max(52.0) - 2.0), Sense::hover());
    text::put(ui.painter(), pos2(r.left() + 14.0, r.center().y + 1.0), Align2::LEFT_CENTER, g);
}

fn request_row(ui: &mut Ui, cx: &AppCtx) -> bool {
    let t = theme();
    let (r, _) = ui.allocate_exact_size(vec2(ui.available_width(), 72.0), Sense::hover());
    let hit = touch_as(ui, r, "solicitudes");
    let (count, unread) = (cx.clients.dm.request_count(), cx.clients.dm.request_unread());
    let p = ui.painter();
    if hit.hovered() {
        p.rect_filled(r, 12.0, t.tint);
    }
    let c = pos2(r.left() + 38.0, r.center().y);
    p.circle_filled(c, 26.0, t.surface_hi);
    Icon::new("mail").size(22.0).color(t.text).paint(p, c);
    let x = r.left() + 76.0;
    let w = if unread > 0 { badge(p, pos2(r.right() - 12.0, c.y), unread, t.accent) } else { 0.0 };
    let weight = if unread > 0 { Bold } else { SemiBold };
    text::elide(
        p,
        pos2(x, c.y - 10.0),
        Align2::LEFT_CENTER,
        tr!("Solicitudes de mensajes"),
        text::font(15.0, weight),
        t.text,
        r.right() - 20.0 - w - x,
    );
    let s = tr!("%n solicitud(es)", n = count);
    text::draw(p, pos2(x, c.y + 11.4), Align2::LEFT_CENTER, &s, text::font(13.0, Regular), t.text_mute);
    hit.clicked()
}

fn badge(p: &Painter, right: Pos2, n: i32, color: Color32) -> f32 {
    let s = if n > 99 { "99+".into() } else { n.to_string() };
    let w = (text::width(p, &s, text::font(10.0, Bold)) + 10.0).max(18.0);
    let r = Rect::from_min_size(pos2(right.x - w, right.y - 9.0), vec2(w, 18.0));
    p.rect_filled(r, 9.0, color);
    text::draw(p, r.center(), Align2::CENTER_CENTER, &s, text::font(10.0, Bold), Color32::WHITE);
    w
}

#[allow(clippy::too_many_arguments)]
fn chat_row(
    ui: &mut Ui,
    r: Rect,
    c: &Conversation,
    selected: bool,
    menu_open: bool,
    requests: bool,
    marked: Option<bool>,
    cx: &AppCtx,
) -> Option<Tap> {
    let t = theme();
    let hit = touch_as(ui, r, "chat");
    hit.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, &c.name));
    let over = hit.contains_pointer();
    let p = ui.painter().clone();
    let cy = r.center().y;
    p.rect_filled(
        r,
        12.0,
        if marked.unwrap_or(selected) {
            t.surface_hi
        } else if over {
            t.tint
        } else {
            Color32::TRANSPARENT
        },
    );
    Avatar::new(&c.avatar).size(52.0).paint(&p, pos2(r.left() + 38.0, cy), cx);
    let unread = c.unread > 0;
    if let Some(on) = marked {
        many::mark(&p, pos2(r.left() + 57.0, cy + 18.0), on, if on { t.surface_hi } else { t.surface });
    }
    let has_menu = !requests && !c.request && marked.is_none();
    let tools = has_menu && (over || menu_open);

    let time = when::short(c.last_time);
    let time_w = text::width(&p, &time, text::font(11.0, Regular));
    let marks: Vec<(&str, f32, f32, Color32)> = [
        (c.starred, ("star", 11.0, 2.0, t.gold)),
        (c.pinned, ("pin", 12.0, 2.2, t.text_mute)),
        (c.muted, ("bell-off", 12.0, 2.2, t.text_mute)),
    ]
    .into_iter()
    .filter_map(|(on, m)| on.then_some(m))
    .collect();
    let line = time_w + marks.iter().map(|m| m.1 + 4.0).sum::<f32>();
    let state = (!unread && c.last_mine && c.read_known).then_some(if c.last_seen {
        (tr!("Visto"), SemiBold, t.text)
    } else {
        (tr!("Enviado"), Regular, t.text_mute)
    });
    let mut meta = line;
    let right = r.right() - 12.0;
    let below = if unread { 18.0 } else { 14.3 };
    let top = if unread || state.is_some() { cy - (14.3 + 6.0 + below) / 2.0 } else { cy - 7.15 };
    let mut q = p.clone();
    if tools {
        q.set_invisible();
    }
    text::draw(&q, pos2(right, top), Align2::RIGHT_TOP, &time, text::font(11.0, Regular), if unread { t.accent } else { t.text_mute });
    let mut x = right - line;
    for (icon, size, stroke, color) in marks {
        Icon::new(icon).size(size).stroke(stroke).color(color).paint(&q, pos2(x + size / 2.0, top + 7.15));
        x += size + 4.0;
    }
    let y = top + 14.3 + 6.0;
    if unread {
        meta = meta.max(badge(&q, pos2(right, y + 9.0), c.unread, if c.muted { t.text_mute } else { t.accent }));
    } else if let Some((s, weight, color)) = state {
        meta = meta.max(text::draw(&q, pos2(right, y), Align2::RIGHT_TOP, s, text::font(11.0, weight), color).width());
    }

    let left = r.left() + 76.0;
    let width = right - meta - 8.0 - left;
    let flame = streak_width(&p, c, STREAK_SMALL);
    let room = width - if flame > 0.0 { flame + 6.0 } else { 0.0 };
    let name = text::elide(
        &p,
        pos2(left, cy - 10.0),
        Align2::LEFT_CENTER,
        &c.name,
        text::font(15.0, if unread { Bold } else { SemiBold }),
        t.text,
        room,
    );
    let y = cy + 11.4;
    if c.typing {
        dots(&p, pos2(left + 10.5, y + 2.0), 5.0, t.accent);
        let s = if c.is_group { when::typing(&cx.clients.dm.typing_names(&c.id)) } else { tr!("Escribiendo…").into() };
        text::elide(&p, pos2(left + 27.0, y), Align2::LEFT_CENTER, &s, text::font(13.0, SemiBold), t.accent, width - 27.0);
    } else {
        let (weight, color) = if unread { (SemiBold, t.text) } else { (Regular, t.text_mute) };
        text::elide(&p, pos2(left, y), Align2::LEFT_CENTER, &kit::first_line(&c.last_text), text::font(13.0, weight), color, width);
    }
    streak(ui, pos2(name.right() + 6.0, name.center().y), c, STREAK_SMALL);

    if tools {
        let b = Rect::from_center_size(pos2(r.right() - 25.0, cy), vec2(30.0, 30.0));
        let hit = touch_as(ui, b, "opciones");
        p.circle_filled(b.center(), 15.0, if hit.hovered() || menu_open { t.border } else { t.surface_hi });
        Icon::new("dots").size(18.0).stroke(3.2).color(t.text).paint(&p, b.center());
        if hit.clicked() {
            return Some(Tap::Menu(Ok(b)));
        }
    }
    if has_menu && hit.secondary_clicked() {
        return hit.interact_pointer_pos().map(|p| Tap::Menu(Err(p)));
    }
    let keys = ui.input(|i| i.modifiers);
    let marks = marked.is_some() || (has_menu && keys.command);
    hit.clicked().then_some(if marks { Tap::Mark(marked.is_some() && keys.shift) } else { Tap::Open })
}

pub const STREAK_SMALL: f32 = 14.0;
pub const STREAK_BIG: f32 = 15.0;

fn streak_color(level: i32) -> Color32 {
    rgb(match level {
        200.. => 0xa855f7,
        100.. => 0xff4fa3,
        30.. => 0xff3b30,
        10.. => 0xff8a00,
        _ => 0xffb800,
    })
}

fn streak_text(c: &Conversation) -> String {
    format!("{}{}", c.streak, if c.streak_warn { " ⏳" } else { "" })
}

fn streak_width(p: &Painter, c: &Conversation, size: f32) -> f32 {
    if c.streak <= 0 { 0.0 } else { size + 2.0 + text::width(p, &streak_text(c), text::font(size - 1.0, Bold)) }
}

fn streak_tip(c: &Conversation, now: i64) -> String {
    let (days, lit, end) = (c.streak, c.streak_lit_until, c.streak_deadline);
    if lit <= 0 {
        return tr!("Racha de %n día(s)", n = days);
    }
    if now < lit {
        return if end > 0 {
            tr!(
                "Racha de %n día(s), encendida hoy.\nSe apaga %1 y desde ahí tendrán hasta %2 para mantenerla.",
                n = days,
                format_when(lit),
                format_when(end)
            )
        } else {
            tr!("Racha de %n día(s), encendida hoy.\nSe apaga %1.", n = days, format_when(lit))
        };
    }
    if end > 0 && now < end {
        return tr!(
            "Racha de %n día(s) apagada.\nTienen hasta %1 (quedan %2) para escribirse y revivirla.",
            n = days,
            format_when(end),
            format_left(end - now)
        );
    }
    tr!("Racha de %n día(s): el plazo para revivirla ya pasó.", n = days)
}

pub fn streak(ui: &Ui, at: Pos2, c: &Conversation, size: f32) {
    if c.streak <= 0 {
        return;
    }
    let now = when::now_ms();
    let lit = c.streak_lit_until <= 0 || now < c.streak_lit_until;
    let color = if lit { streak_color(c.streak_level) } else { rgb(0x8e8e93) };
    let p = ui.painter();
    Icon::new("flame").size(size).color(color).paint(p, pos2(at.x + size / 2.0, at.y));
    let r = text::draw(p, pos2(at.x + size + 2.0, at.y), Align2::LEFT_CENTER, &streak_text(c), text::font(size - 1.0, Bold), color);
    let zone = Rect::from_min_max(pos2(at.x, at.y - size / 2.0 - 1.0), pos2(r.right(), at.y + size / 2.0 + 1.0));
    ui.interact(zone, ui.unique_id().with("racha"), Sense::hover()).on_hover_text(streak_tip(c, now));
    if lit && c.streak_lit_until > now {
        ui.ctx().request_repaint_after(Duration::from_millis((c.streak_lit_until - now).min(86_400_000) as u64));
    }
}

pub fn dots(p: &Painter, at: Pos2, size: f32, color: Color32) {
    let time = p.ctx().time();
    for i in 0..3 {
        let ms = ((time * 1000.0) % 1120.0) as f32 - i as f32 * 160.0;
        let k = match ms {
            0.0..260.0 => anim::Ease::OutQuad.at(ms / 260.0),
            260.0..520.0 => 1.0 - ((ms - 260.0) / 260.0).powi(2),
            _ => 0.0,
        };
        let c = at + vec2((i as f32 - 1.0) * size * 1.6, -size * 0.55 * k);
        paint::rect(p, Rect::from_center_size(c, vec2(size, size)), size / 2.0, color.gamma_multiply(0.45 + 0.55 * k), Stroke::NONE);
    }
    anim::keep(p.ctx());
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn la_racha_explica_cuanto_falta() {
        let now = when::now_ms();
        let c = |lit, end| Conversation { streak: 12, streak_lit_until: lit, streak_deadline: end, ..Default::default() };
        assert_eq!(streak_tip(&c(0, 0), now), "Racha de 12 días");
        assert!(streak_tip(&c(now + 60_000, now + 120_000), now).contains("encendida hoy.\nSe apaga"));
        assert!(streak_tip(&c(now - 60_000, now + 3_600_000), now).contains("(quedan 1 h)"));
        assert!(streak_tip(&c(now - 60_000, now - 1), now).ends_with("ya pasó."));
        assert_eq!([1, 10, 30, 100, 250].map(streak_color), [0xffb800, 0xff8a00, 0xff3b30, 0xff4fa3, 0xa855f7].map(rgb));
    }
}
