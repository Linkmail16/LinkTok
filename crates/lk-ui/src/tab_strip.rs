use crate::anim;
use crate::app::{AppCtx, Section};
use crate::components::{Avatar, IconButton, at, touch_as};
use crate::icons::Icon;
use crate::text::{self, Regular, SemiBold};
use crate::theme::{alpha, theme};
use egui::{Align2, Color32, Rect, Stroke, Ui, pos2, vec2};

pub const HEIGHT: f32 = 42.0;

pub(crate) struct TabInfo<'a> {
    pub title: &'a str,
    pub avatar: &'a str,
    pub icon: &'a str,
}

pub(crate) enum TabAction {
    Select(usize),
    Close(usize),
}

pub(crate) fn show(ui: &mut Ui, cx: &AppCtx, rect: Rect, home: Section, tabs: &[TabInfo], current: usize) -> Option<TabAction> {
    let t = theme();
    let ambient = cx.settings.look.ambient;
    let p = ui.painter().clone();
    p.rect_filled(rect, 0.0, if ambient { alpha(t.surface, 0.55) } else { t.surface });
    p.hline(rect.x_range(), rect.bottom() - 0.5, Stroke::new(1.0, t.border_soft));
    let width = ((rect.width() - 16.0) / (tabs.len() + 1) as f32).clamp(96.0, 224.0);
    let hidden = (rect.left() + 8.0 + (current + 1) as f32 * (width + 2.0) - rect.right() + 8.0).max(0.0);
    let mut action = None;
    let first = TabInfo { title: home.title(), avatar: "", icon: home.icon() };
    for (i, tab) in std::iter::once(&first).chain(tabs).enumerate() {
        let r = Rect::from_min_size(
            pos2(rect.left() + 8.0 + i as f32 * (width + 2.0) - hidden, rect.top() + 6.0),
            vec2(width, rect.height() - 6.0),
        );
        if !rect.intersects(r) {
            continue;
        }
        let (on, closable) = (i == current, i > 0);
        let m = touch_as(ui, r, ("pestaña", i));
        m.widget_info(|| egui::WidgetInfo::selected(egui::Role::Tab, true, on, tab.title));
        let x = Rect::from_center_size(pos2(r.right() - 19.0, r.center().y), vec2(22.0, 22.0));
        let hot = m.contains_pointer();
        let fill = match (on, hot) {
            (true, _) => {
                if ambient {
                    alpha(t.bg, 0.6)
                } else {
                    t.bg
                }
            }
            (_, true) => t.surface_hover,
            _ => Color32::TRANSPARENT,
        };
        let fill = anim::color(ui.ctx(), m.id.with("c"), fill, 110);
        let low = if on { 0 } else { 10 };
        let radius = egui::CornerRadius { nw: 10, ne: 10, sw: low, se: low };
        p.rect_filled(r, radius, fill);
        if !on && !hot {
            p.vline(r.right() - 0.5, (r.center().y - 8.0)..=(r.center().y + 8.0), Stroke::new(1.0, t.border));
        }
        let c = pos2(r.left() + 12.0, r.center().y);
        let after = if tab.icon.is_empty() {
            Avatar::new(tab.avatar).size(18.0).paint(&p, c + vec2(9.0, 0.0), cx);
            26.0
        } else {
            Icon::new(tab.icon).size(16.0).color(if on { t.accent } else { t.text_dim }).paint(&p, c + vec2(8.0, 0.0));
            24.0
        };
        let (color, weight) = if on { (t.text, SemiBold) } else { (t.text_dim, Regular) };
        let room = width - 38.0 - if closable { 34.0 } else { 12.0 };
        text::elide(&p, c + vec2(after, 0.0), Align2::LEFT_CENTER, tab.title, text::font(12.0, weight), color, room);
        if closable {
            let b = IconButton::new("x")
                .size(22.0)
                .icon_size(13.0)
                .color(t.text_mute)
                .hover_color(t.text)
                .fill(Color32::TRANSPARENT, t.tint_hi);
            let closed = at(ui, x, |ui| {
                ui.set_opacity(if on || hot { 1.0 } else { 0.6 });
                ui.add(b).clicked()
            });
            if closed || m.middle_clicked() {
                action = Some(TabAction::Close(i));
                continue;
            }
        }
        if m.clicked() {
            action = Some(TabAction::Select(i));
        }
    }
    action
}
