use super::input::{field, set_cursor};
use super::{IconButton, Popup, Side, at, touch_as};
use crate::anim;
use crate::app::AppCtx;
use crate::icons::Icon;
use crate::text::{self, Regular, SemiBold};
use crate::theme::theme;
use egui::{Align2, Color32, CursorIcon, Key, Modifiers, Rect, Sense, Stroke, Ui, pos2, vec2};
use std::time::{Duration, Instant};

#[derive(Default)]
pub struct SearchBox {
    pub text: String,
    pub height: f32,
    popup: Popup,
    highlighted: Option<usize>,
    asked: String,
    edited: Option<Instant>,
    focus: bool,
    had_focus: bool,
}

struct Line {
    text: String,
    icon: &'static str,
    hot: bool,
    recent: bool,
}

impl SearchBox {
    #[cfg(test)]
    pub(crate) fn is_open(&self) -> bool {
        self.popup.is_open()
    }

    pub fn focus(&mut self) {
        self.focus = true;
    }

    fn lines(&self, cx: &AppCtx) -> Vec<Line> {
        if self.text.trim().is_empty() {
            let recent = cx.settings.searches.iter().take(8).map(|s| Line { text: s.clone(), icon: "clock", hot: false, recent: true });
            let guide = cx.state.guide.iter().map(|(w, hot)| Line {
                text: w.clone(),
                icon: if *hot { "trending" } else { "search" },
                hot: *hot,
                recent: false,
            });
            return recent.chain(guide).collect();
        }
        let (word, list) = &cx.state.suggestions;
        let list = if word == self.text.trim() { list.as_slice() } else { &[] };
        list.iter().map(|s| Line { text: s.clone(), icon: "search", hot: false, recent: false }).collect()
    }

    pub fn show(&mut self, ui: &mut Ui, cx: &mut AppCtx, hint: &str, suggest: bool) -> Option<String> {
        let t = theme();
        let height = if self.height > 0.0 { self.height } else { 42.0 };
        let (rect, back) = ui.allocate_exact_size(vec2(ui.available_width(), height), Sense::click());
        let back = back.on_hover_cursor(CursorIcon::Text);
        let id = back.id.with("buscar");
        let ctx = ui.ctx().clone();
        let focused = ctx.memory(|m| m.has_focus(id));
        let fill = anim::color(&ctx, id.with("f"), if focused { t.surface_hi } else { t.tint }, 120);
        crate::paint::rect(ui.painter(), rect, height / 2.0, fill, Stroke::new(1.0, if focused { t.line } else { Color32::TRANSPARENT }));
        let glass = Icon::new("search").size(17.0).color(if focused { t.text } else { t.text_mute });
        glass.paint_at(ui.painter(), pos2(rect.left() + 14.0, rect.center().y), Align2::LEFT_CENTER);

        let lines = if suggest { self.lines(cx) } else { Vec::new() };
        let mut submit = None;
        if focused {
            let key = |k| ctx.input_mut(|i| i.consume_key(Modifiers::NONE, k));
            if key(Key::Enter) {
                submit = Some(self.highlighted.and_then(|h| lines.get(h)).map_or(self.text.clone(), |l| l.text.clone()));
            }
            if self.popup.is_open() {
                if key(Key::ArrowDown) {
                    self.highlighted = Some(self.highlighted.map_or(0, |h| h + 1).min(lines.len().saturating_sub(1)));
                }
                if key(Key::ArrowUp) {
                    self.highlighted = self.highlighted.and_then(|h| h.checked_sub(1));
                }
            }
        }
        if super::escaped(ui, id) && self.popup.is_open() {
            self.popup.close();
            ctx.memory_mut(|m| m.request_focus(id));
        }
        let clear = Rect::from_center_size(pos2(rect.right() - 21.0, rect.center().y), vec2(26.0, 26.0));
        let inner = Rect::from_min_max(pos2(rect.left() + 41.0, rect.center().y - 9.0), pos2(clear.left() - 6.0, rect.center().y + 9.0));
        let r = super::type_in(ui, inner, field(&mut self.text, id, hint, 14.0));
        if back.clicked() || std::mem::take(&mut self.focus) {
            r.request_focus();
            set_cursor(&ctx, id, self.text.chars().count());
        }
        let mut blank = self.text.trim().is_empty();
        if !self.text.is_empty() {
            let b = IconButton::new("x").size(26.0).icon_size(13.0).color(t.text_dim).fill(Color32::TRANSPARENT, t.tint_hi);
            if at(ui, clear, |ui| ui.add(b)).clicked() {
                self.text.clear();
                blank = true;
                self.had_focus = false;
                r.request_focus();
            }
        }

        if suggest {
            let gained = r.has_focus() && !self.had_focus;
            if r.changed() {
                self.highlighted = None;
                self.edited = Some(Instant::now());
            }
            if blank && (gained || r.changed() || back.clicked()) {
                self.highlighted = None;
                self.edited = None;
                if cx.state.guide_at.is_none_or(|t| t.elapsed() > Duration::from_secs(60)) {
                    cx.state.guide_at = Some(Instant::now());
                    cx.clients.services.fetch_search_guide(&cx.settings.searches);
                }
                self.popup.open(&ctx);
            }
            if let Some(at) = self.edited {
                let left = Duration::from_millis(250).saturating_sub(at.elapsed());
                if left.is_zero() {
                    self.edited = None;
                    let q = self.text.trim();
                    if !q.is_empty() && q != self.asked {
                        self.asked = q.to_owned();
                        cx.clients.services.fetch_suggestions(q);
                    }
                    self.popup.open(&ctx);
                } else {
                    ctx.request_repaint_after(left);
                }
            }
            self.had_focus = r.has_focus();
        }
        if lines.is_empty() || !suggest {
            if !r.has_focus() || !suggest {
                self.popup.close();
            }
        } else if let Some(q) = self.show_lines(ui, cx, rect, &lines, blank) {
            submit = Some(q);
        }

        let q = submit?.trim().to_owned();
        if q.is_empty() {
            return None;
        }
        self.text.clone_from(&q);
        self.popup.close();
        self.edited = None;
        ctx.memory_mut(|m| m.surrender_focus(id));
        cx.settings.add_search(&q);
        Some(q)
    }

    fn show_lines(&mut self, ui: &Ui, cx: &mut AppCtx, anchor: Rect, lines: &[Line], blank: bool) -> Option<String> {
        let t = theme();
        let mut picked = None;
        let highlighted = self.highlighted;
        self.popup.width(anchor.width().max(280.0));
        self.popup.show_filled(ui.ctx(), anchor.translate(vec2(0.0, -2.0)), Side::Below, t.surface_hi, |ui| {
            let w = ui.available_width();
            let recents = lines.iter().filter(|l| l.recent).count();
            for (i, l) in lines.iter().enumerate() {
                if blank && (i == 0 || i == recents) {
                    let (head, _) = ui.allocate_exact_size(vec2(w, 30.0), Sense::hover());
                    let title = if l.recent { lk_lang::tr!("Búsquedas recientes") } else { lk_lang::tr!("Te puede gustar") };
                    let clear = if l.recent {
                        text::width(ui.painter(), lk_lang::tr!("Borrar todo"), text::font(12.0, Regular)) + 8.0
                    } else {
                        0.0
                    };
                    text::elide(
                        ui.painter(),
                        pos2(head.left() + 10.0, head.center().y),
                        Align2::LEFT_CENTER,
                        title,
                        text::font(12.0, SemiBold),
                        t.text_dim,
                        w - 20.0 - clear,
                    );
                    if l.recent {
                        let font = text::font(12.0, Regular);
                        let end = pos2(head.right() - 10.0, head.center().y);
                        let size = vec2(text::width(ui.painter(), lk_lang::tr!("Borrar todo"), font.clone()), 16.0);
                        let r = touch_as(ui, Align2::RIGHT_CENTER.anchor_size(end, size).expand(4.0), "borrar");
                        text::draw(
                            ui.painter(),
                            end,
                            Align2::RIGHT_CENTER,
                            lk_lang::tr!("Borrar todo"),
                            font,
                            if r.hovered() { t.text } else { t.text_mute },
                        );
                        if r.clicked() {
                            cx.settings.clear_searches();
                        }
                    }
                }
                let (row, _) = ui.allocate_exact_size(vec2(w, 38.0), Sense::hover());
                let r = touch_as(ui, row, i);
                let del = Rect::from_center_size(pos2(row.right() - 18.0, row.center().y), vec2(24.0, 24.0));
                let x = l.recent.then(|| touch_as(ui, del, ("quitar", i)));
                let over = r.hovered() || x.as_ref().is_some_and(|x| x.hovered());
                let current = highlighted == Some(i);
                let p = ui.painter();
                if over || current {
                    p.rect_filled(row, 8.0, t.surface_hover);
                }
                let color = if l.hot { t.accent } else { t.text_mute };
                Icon::new(l.icon).size(14.0).color(color).paint_at(p, pos2(row.left() + 10.0, row.center().y), Align2::LEFT_CENTER);
                let show_x = x.is_some() && (over || current);
                let room = w - 34.0 - if show_x { 40.0 } else { 10.0 };
                text::elide(
                    p,
                    pos2(row.left() + 34.0, row.center().y),
                    Align2::LEFT_CENTER,
                    &l.text,
                    text::font(13.0, Regular),
                    t.text,
                    room,
                );
                if let Some(x) = x.filter(|_| show_x) {
                    if x.hovered() {
                        p.circle_filled(del.center(), 12.0, t.tint_hi);
                    }
                    Icon::new("x").size(12.0).color(t.text_dim).paint(p, del.center());
                    if x.clicked() {
                        cx.settings.remove_search(&l.text);
                        continue;
                    }
                }
                if r.clicked() {
                    picked = Some(l.text.clone());
                }
            }
        });
        picked
    }
}
