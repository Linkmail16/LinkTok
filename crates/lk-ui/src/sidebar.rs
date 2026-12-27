use crate::anim::{self, Ease};
use crate::app::{AppCtx, Go, Section};
use crate::components::{Avatar, IconButton, Popup, SearchBox, Side, at, touch_as};
use crate::icons::{self, Icon};
use crate::state::Story;
use crate::text::{self, Bold, Medium, Regular, SemiBold};
use crate::theme::{alpha, theme};
use egui::{Align2, Color32, Rect, Stroke, Ui, pos2, vec2};
use lk_lang::tr;

pub const WIDE: f32 = 232.0;
pub const NARROW: f32 = 76.0;

const ORDER: [Section; 8] = [
    Section::ForYou,
    Section::Explore,
    Section::Following,
    Section::Friends,
    Section::Saved,
    Section::Notifications,
    Section::Live,
    Section::Messages,
];

#[derive(Default)]
pub(crate) struct Sidebar {
    search: SearchBox,
    small: SearchBox,
    popup: Popup,
    mark: crate::logo::Turning,
}

pub(crate) struct Marks {
    pub section: Option<Section>,
    pub settings: bool,
}

impl Sidebar {
    pub fn show(&mut self, ui: &mut Ui, cx: &mut AppCtx, rect: Rect, compact: bool, marks: &Marks) {
        let t = theme();
        let ctx = ui.ctx().clone();
        ui.set_clip_rect(rect);
        let p = ui.painter().clone();
        p.rect_filled(rect, 0.0, if cx.settings.look.ambient { alpha(t.surface, 0.55) } else { t.surface });
        p.vline(rect.right() - 0.5, rect.y_range(), Stroke::new(1.0, t.border_soft));
        let words = anim::toggle(&ctx, ui.unique_id().with("textos"), !compact, 150, Ease::Linear);
        let mut wp = p.clone();
        wp.multiply_opacity(words);
        let row_h = (((rect.height() - 250.0) / 10.0).floor() - 4.0).clamp(31.0, 48.0);

        let logo = Rect::from_min_size(rect.min + vec2(if compact { 19.0 } else { 21.0 }, 24.0), vec2(38.0, 38.0));
        self.mark.paint(&p, logo, cx.focused && cx.shown || crate::dev::hooks().spin);
        if ui.interact(logo, ui.unique_id().with("marca"), egui::Sense::click()).clicked() {
            cx.credits.insist(&ctx);
        }
        let mut job = egui::text::LayoutJob::simple_singleline("LinkTok".into(), text::font(19.0, Bold), t.text);
        job.sections[0].format.extra_letter_spacing = -0.3;
        text::put(&wp, pos2(logo.right() + 11.0, logo.center().y), Align2::LEFT_CENTER, wp.layout_job(job));

        let area = Rect::from_min_max(pos2(rect.left() + 12.0, rect.top() + 86.0), pos2(rect.right() - 12.0, rect.top() + 128.0));
        if !compact {
            if let Some(q) = at(ui, area, |ui| self.search.show(ui, cx, tr!("Buscar"), true)) {
                self.search.text.clear();
                cx.go(Go::Search(q));
            }
        } else {
            let b = Rect::from_center_size(area.center(), vec2(42.0, 42.0));
            if at(ui, b, |ui| ui.add(IconButton::new("search").size(42.0).plain())).clicked() {
                self.popup.toggle(&ctx);
                self.small.focus();
            }
            let anchor = Rect::from_min_size(pos2(area.right() + 8.0, area.top() - 12.0), vec2(0.0, 0.0));
            self.popup.width(320.0).style(8.0, 14.0);
            if let Some(Some(q)) = self.popup.show(&ctx, anchor, Side::Below, |ui| self.small.show(ui, cx, tr!("Buscar"), true)) {
                self.popup.close();
                self.small.text.clear();
                cx.go(Go::Search(q));
            }
        }

        let icon_x = |r: Rect| if compact { r.center().x } else { r.left() + 25.0 };
        let mut y = area.bottom() + 16.0;
        let mut row = |h: f32| {
            let r = Rect::from_min_size(pos2(rect.left() + 12.0, y), vec2(rect.width() - 24.0, h));
            y += h + 4.0;
            r
        };
        let story = cx.state.story_users.iter().find(|u| cx.state.story_of(&u.uid) == Story::New).cloned();
        for s in ORDER {
            let r = row(row_h);
            let on = marks.section == Some(s);
            let m = touch_as(ui, r, s);
            m.widget_info(|| egui::WidgetInfo::selected(egui::Role::Button, true, on, s.title()));
            let fill = if on {
                t.surface_hi
            } else if m.hovered() {
                t.tint
            } else {
                Color32::TRANSPARENT
            };
            p.rect_filled(r, 12.0, anim::color(&ctx, m.id.with("c"), fill, 120));
            let c = pos2(icon_x(r), r.center().y);
            match &story {
                Some(u) if s == Section::Following => {
                    Avatar::new(&u.avatar).size(24.0).story(&u.uid).ring(1.5, 1.8).paint(&p, c, cx);
                }
                _ => {
                    let color = anim::color(&ctx, m.id.with("i"), if on { t.accent } else { t.text_dim }, 120);
                    Icon::new(s.icon())
                        .size(22.0)
                        .color(color)
                        .filled(on && s == Section::Saved)
                        .stroke(if on { 2.3 } else { 2.0 })
                        .paint(&p, c);
                }
            }
            let (weight, color) = if on { (Bold, t.text) } else { (Medium, t.text_dim) };
            text::elide(&wp, pos2(r.left() + 50.0, c.y), Align2::LEFT_CENTER, s.title(), text::font(15.0, weight), color, r.width() - 62.0);
            match s {
                Section::Notifications if cx.unread > 0 => {
                    let w = badge_width(&p, cx.unread);
                    let min = if compact { c + vec2(3.0, -17.0) } else { pos2(r.right() - w - 12.0, c.y - 9.0) };
                    badge(&p, Rect::from_min_size(min, vec2(w, 18.0)), cx.unread, Stroke::NONE);
                }
                Section::Messages if cx.messages_unread > 0 => {
                    let w = badge_width(&p, cx.messages_unread);
                    let b = Rect::from_min_size(pos2(c.x - w + 6.0, c.y - 19.0), vec2(w, 18.0));
                    badge(&p, b, cx.messages_unread, Stroke::new(2.0, t.surface));
                }
                _ => {}
            }
            if m.clicked() {
                cx.go(Go::Section(s));
            }
        }

        if let Some(me) = cx.me.clone() {
            let r = row(52.0);
            let m = touch_as(ui, r, "yo");
            p.rect_filled(r, 12.0, anim::color(&ctx, m.id.with("c"), if m.hovered() { t.tint } else { Color32::TRANSPARENT }, 120));
            Avatar::new(&me.avatar).size(30.0).border(1.0, t.border).paint(&p, pos2(icon_x(r), r.center().y), cx);
            let (x, w) = (r.left() + 52.0, r.width() - 60.0 - 32.0);
            let name = if me.nickname.is_empty() { &me.username } else { &me.nickname };
            text::elide(&wp, pos2(x, r.center().y - 7.8), Align2::LEFT_CENTER, name, text::font(14.0, SemiBold), t.text, w);
            text::elide(
                &wp,
                pos2(x, r.center().y + 9.4),
                Align2::LEFT_CENTER,
                &format!("@{}", me.username),
                text::font(11.0, Regular),
                t.text_mute,
                w,
            );
            let b = Rect::from_center_size(pos2(r.right() - 22.0, r.center().y), vec2(32.0, 32.0));
            let swap = !compact && at(ui, b, |ui| ui.add(IconButton::new("chevron-down").size(32.0).color(t.text_mute))).clicked();
            if swap || m.secondary_clicked() {
                cx.go(Go::Accounts);
            } else if m.clicked() {
                cx.go(Go::user(&me));
            }
        }

        let r = row(row_h);
        let m = touch_as(ui, r, "ajustes");
        let on = marks.settings;
        let fill = if on {
            t.surface_hi
        } else if m.hovered() {
            t.tint
        } else {
            Color32::TRANSPARENT
        };
        p.rect_filled(r, 12.0, anim::color(&ctx, m.id.with("c"), fill, 120));
        let c = pos2(icon_x(r), r.center().y);
        Icon::new("settings").size(22.0).color(if on { t.accent } else { t.text_dim }).stroke(if on { 2.3 } else { 2.0 }).paint(&p, c);
        let (weight, color) = if on { (Bold, t.text) } else { (Medium, t.text_dim) };
        text::elide(
            &wp,
            pos2(r.left() + 50.0, c.y),
            Align2::LEFT_CENTER,
            tr!("Configuración"),
            text::font(15.0, weight),
            color,
            r.width() - 62.0,
        );
        if m.clicked() {
            cx.go(Go::Settings(String::new()));
        }
        if !compact {
            shortcuts(&wp, rect, r.bottom());
        }
    }
}

fn badge_width(p: &egui::Painter, n: i64) -> f32 {
    (text::width(p, &badge_text(n), text::font(10.0, Bold)) + 10.0).max(18.0)
}

fn badge_text(n: i64) -> String {
    if n > 99 { "99+".into() } else { n.to_string() }
}

fn badge(p: &egui::Painter, rect: Rect, n: i64, border: Stroke) {
    crate::paint::rect(p, rect, 9.0, theme().accent, border);
    text::draw(p, rect.center(), Align2::CENTER_CENTER, &badge_text(n), text::font(10.0, Bold), Color32::WHITE);
}

fn shortcuts(p: &egui::Painter, rect: Rect, used: f32) {
    let t = theme();
    let rows: [(&[&str], &str); 5] = [
        (&["chevron-up", "chevron-down"], tr!("Cambiar video")),
        (&[tr!("Espacio")], tr!("Pausar")),
        (&["M"], tr!("Silenciar")),
        (&["L"], tr!("Me gusta")),
        (&["Ctrl+K"], tr!("Ir a…")),
    ];
    let height = 15.0 + rows.len() as f32 * 29.0;
    if rect.bottom() - used <= height + 40.0 {
        return;
    }
    let x = rect.left() + 24.0;
    let mut y = rect.bottom() - 22.0 - height;
    let mut job = egui::text::LayoutJob::simple_singleline(tr!("ATAJOS").into(), text::font(10.0, Bold), t.text_mute);
    job.sections[0].format.extra_letter_spacing = 1.2;
    text::put(p, pos2(x, y), Align2::LEFT_TOP, p.layout_job(job));
    y += 15.0 + 9.0;
    for (keys, label) in rows {
        let mut kx = x;
        for k in keys {
            let icon = icons::exists(k);
            let font = text::font(10.0, SemiBold);
            let w = if icon { 20.0 } else { text::width(p, k, font.clone()) + 12.0 };
            let r = Rect::from_min_size(pos2(kx, y), vec2(w, 20.0));
            crate::paint::rect(p, r, 5.0, t.surface_hi, Stroke::new(1.0, t.border));
            if icon {
                Icon::new(k).size(12.0).stroke(2.5).color(t.text_dim).paint(p, r.center());
            } else {
                text::draw(p, r.center(), Align2::CENTER_CENTER, k, font, t.text_dim);
            }
            kx += w + 4.0;
        }
        let lx = (x + 70.0).max(kx + 6.0);
        text::elide(p, pos2(lx, y + 10.0), Align2::LEFT_CENTER, label, text::font(12.0, Regular), t.text_mute, rect.right() - 12.0 - lx);
        y += 29.0;
    }
}
