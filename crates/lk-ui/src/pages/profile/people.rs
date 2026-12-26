use super::super::explore::kit::{place, retry, rule};
use crate::anim::{self, Ease};
use crate::app::{AppCtx, Go};
use crate::clients::Event;
use crate::components::{IconButton, List, Spinner, UserRow, overlay, touch_as, turn};
use crate::icons::Icon;
use crate::paint;
use crate::state::format_count;
use crate::text::{self, Bold, SemiBold, Text};
use crate::theme::{argb, theme};
use egui::{Align, Align2, Color32, Key, Order, Rect, Sense, Stroke, Ui, Vec2, pos2, vec2};
use lk_lang::tr;
use lk_model::UserEntry;
use std::collections::HashSet;

const KINDS: [&str; 2] = ["following", "followers"];

#[derive(Default)]
struct Source {
    users: Vec<UserEntry>,
    seen: HashSet<String>,
    loading: bool,
    started: bool,
    error: String,
    cursor: String,
    more: bool,
}

impl Source {
    fn add(&mut self, users: &[UserEntry]) {
        self.users.extend(users.iter().filter(|u| self.seen.insert(u.user.sec_uid.clone())).cloned());
    }
}

pub(super) struct People {
    sec_uid: String,
    tab: usize,
    counts: [i64; 2],
    turn: u64,
    sources: [Source; 2],
}

impl People {
    pub fn new(sec_uid: &str, followers: bool, counts: [i64; 2], cx: &mut AppCtx) -> Self {
        let mut p = Self { sec_uid: sec_uid.into(), tab: followers as usize, counts, turn: turn(), sources: Default::default() };
        p.ensure(cx);
        p
    }

    fn cache_key(&self, tab: usize) -> String {
        format!("{}|{}", self.sec_uid, KINDS[tab])
    }

    fn ensure(&mut self, cx: &mut AppCtx) {
        if self.sec_uid.is_empty() || self.sources[self.tab].started {
            return;
        }
        if let Some(saved) = cx.state.cached_user_list(&self.cache_key(self.tab)) {
            let s = &mut self.sources[self.tab];
            s.started = true;
            s.add(&saved.users);
            s.cursor.clone_from(&saved.cursor);
            s.more = saved.has_more;
        } else {
            self.load(self.tab, cx);
        }
    }

    fn load(&mut self, tab: usize, cx: &AppCtx) {
        let s = &mut self.sources[tab];
        if s.loading || self.sec_uid.is_empty() {
            return;
        }
        (s.started, s.loading) = (true, true);
        s.error.clear();
        cx.clients.api.fetch_user_list(&self.sec_uid, KINDS[tab], &s.cursor);
    }

    pub fn event(&mut self, e: &Event, cx: &mut AppCtx) {
        if matches!(e, Event::Recovered) {
            (0..KINDS.len()).filter(|t| !self.sources[*t].error.is_empty()).collect::<Vec<_>>().into_iter().for_each(|t| self.load(t, cx));
        }
        let Event::Api(e) = e else { return };
        let tab = |kind: &str| (kind == KINDS[1]) as usize;
        match e {
            lk_api::Event::UserListReceived { sec_uid, kind, users, next_cursor, has_more, .. } if *sec_uid == self.sec_uid => {
                let key = self.cache_key(tab(kind));
                let s = &mut self.sources[tab(kind)];
                let more = *has_more && *next_cursor != s.cursor;
                let first = s.cursor.is_empty() || s.cursor == "0";
                cx.state.store_user_list(&key, users.clone(), next_cursor.clone(), more, first);
                (s.loading, s.more) = (false, more);
                s.cursor.clone_from(next_cursor);
                s.add(users);
            }
            lk_api::Event::UserListError { sec_uid, kind, message } if *sec_uid == self.sec_uid => {
                let s = &mut self.sources[tab(kind)];
                s.loading = false;
                s.error.clone_from(message);
            }
            _ => {}
        }
    }

    pub fn show(&mut self, ui: &Ui, page: Rect, cx: &mut AppCtx) -> bool {
        let ctx = ui.ctx().clone();
        let mut keep = true;
        overlay(&ctx, "personas", Order::Middle, page, |ui| {
            let back = ui.interact(page, ui.unique_id().with("fondo"), Sense::click());
            ui.painter().rect_filled(page, 0.0, argb(0x99000000));
            let size = vec2((page.width() - 48.0).min(460.0), (page.height() - 64.0).min(640.0));
            let card = Rect::from_center_size(page.center(), size);
            ui.interact(card, ui.unique_id().with("tarjeta"), Sense::click());
            keep = !back.clicked() && self.card(ui, card, cx);
        });
        keep && !cx.key(Key::Escape)
    }

    fn card(&mut self, ui: &mut Ui, card: Rect, cx: &mut AppCtx) -> bool {
        let t = theme();
        paint::rect(ui.painter(), card, 16.0, t.surface, Stroke::new(1.0, t.border));
        let head = card.with_max_y(card.top() + 56.0);
        rule(ui, head.shrink2(vec2(1.0, 0.0)));
        let mut x = head.left() + 8.0;
        for (i, label) in [tr!("Siguiendo"), tr!("Seguidores")].into_iter().enumerate() {
            let on = i == self.tab;
            let n = self.counts[i];
            let label = if n > 0 { format!("{label}  {}", format_count(n)) } else { label.into() };
            let font = text::font(14.0, if on { Bold } else { SemiBold });
            let w = text::width(ui.painter(), &label, font.clone()) + 32.0;
            let rect = Rect::from_min_size(pos2(x, head.top()), vec2(w, head.height()));
            let r = touch_as(ui, rect, ("lista", i));
            let color = if on {
                t.text
            } else if r.hovered() {
                t.text_dim
            } else {
                t.text_mute
            };
            text::draw(ui.painter(), rect.center(), Align2::CENTER_CENTER, &label, font, color);
            let k = anim::toggle(ui.ctx(), r.id.with("línea"), on, 160, Ease::OutCubic);
            if k > 0.0 {
                let line = Rect::from_center_size(pos2(rect.center().x, rect.bottom() - 1.0), vec2((w - 16.0) * k, 2.0));
                ui.painter().rect_filled(line, 1.0, t.text);
            }
            if r.clicked() {
                self.tab = i;
                self.ensure(cx);
            }
            x = rect.right();
        }
        let close = IconButton::new("x").size(34.0).icon_size(18.0).color(t.text_dim).fill(Color32::TRANSPARENT, t.surface_hover);
        let at = Rect::from_center_size(pos2(head.right() - 29.0, head.center().y), Vec2::splat(34.0));
        if place(ui, "cerrar", at, |ui| ui.add(close)).clicked() {
            return false;
        }

        let area = Rect::from_min_max(head.left_bottom(), card.max - vec2(0.0, 8.0));
        let tab = self.tab;
        let s = &self.sources[tab];
        if s.users.is_empty() {
            if s.loading {
                Spinner::new().size(30.0).paint(ui.painter(), area.center());
            } else if s.started && self.nothing(ui, area) {
                self.load(tab, cx);
            }
            return true;
        }
        let mut visit = None;
        let out = place(ui, ("personas", tab), area, |ui| {
            ui.shrink_clip_rect(area);
            let foot = if s.loading || !s.error.is_empty() { 56.0 } else { 0.0 };
            let list = List::new("personas", s.users.len()).of(self.turn).estimate(64.0).margin(4.0, 6.0).footer(foot);
            list.show(ui, |ui, i| {
                let u = &s.users[i];
                if UserRow::new(&u.user).private(u.private).followers(u.followers).show(ui, cx).clicked() {
                    visit = Some(Go::user(&u.user));
                }
            })
        });
        if s.loading && out.last + 1 == s.users.len() {
            Spinner::new().size(22.0).paint(ui.painter(), pos2(area.center().x, area.bottom() - 34.0));
        }
        let failed = !s.loading && !s.error.is_empty() && out.last + 1 == s.users.len();
        let again = failed && retry(ui, pos2(area.center().x, area.bottom() - 52.0));
        if again || out.near_end && s.more && !s.loading && s.error.is_empty() {
            self.load(tab, cx);
        }
        if let Some(to) = visit {
            cx.go(to);
            return false;
        }
        true
    }

    fn nothing(&self, ui: &mut Ui, area: Rect) -> bool {
        let t = theme();
        let s = &self.sources[self.tab];
        let failed = !s.error.is_empty();
        let w = area.width() - 64.0;
        let p = ui.painter().clone();
        let title = if failed {
            tr!("No se pudo cargar la lista")
        } else if self.tab == 1 {
            tr!("Aún no tiene seguidores")
        } else {
            tr!("No sigue a nadie todavía")
        };
        let title = Text::new(title).size(14.0).weight(SemiBold).align(Align::Center).layout(&p, w);
        let detail = failed.then(|| Text::new(s.error.as_str()).size(12.0).color(t.text_mute).align(Align::Center).layout(&p, w));
        let height = 28.0 + 12.0 + title.size().y + detail.as_ref().map_or(0.0, |d| 12.0 + d.size().y + 12.0 + 44.0);
        let c = area.center();
        let mut y = (c.y - height / 2.0).round();
        Icon::new(if failed { "lock" } else { "user" }).size(28.0).color(t.text_mute).paint(&p, pos2(c.x, y + 14.0));
        y += 40.0;
        let high = title.size().y;
        p.galley(pos2(c.x, y), title, t.text);
        let Some(detail) = detail else { return false };
        y += high + 12.0;
        let high = detail.size().y;
        p.galley(pos2(c.x, y), detail, t.text);
        retry(ui, pos2(c.x, y + high + 12.0))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use lk_model::User;

    #[test]
    fn si_falla_a_la_mitad_se_puede_seguir() {
        let ctx = egui::Context::default();
        crate::install(&ctx);
        let mut cx = AppCtx::offline(&ctx);
        let mut p = People::new("s", true, [0, 90], &mut cx);
        let page = |id: &str, next: &str| {
            let users =
                vec![UserEntry { user: User { sec_uid: id.into(), username: id.into(), ..Default::default() }, ..Default::default() }];
            let (sec_uid, kind, next_cursor) = ("s".into(), "followers".into(), next.into());
            Event::Api(lk_api::Event::UserListReceived { sec_uid, kind, users, next_cursor, has_more: true, total: 90 })
        };
        p.event(&page("a", "10"), &mut cx);
        p.load(1, &cx);
        let (sec_uid, kind, message) = ("s".into(), "followers".into(), "límite".into());
        p.event(&Event::Api(lk_api::Event::UserListError { sec_uid, kind, message }), &mut cx);
        let mut words = Vec::new();
        for i in 0..3 {
            let screen = Rect::from_min_size(egui::Pos2::ZERO, vec2(1000.0, 800.0));
            let input = egui::RawInput { time: Some(i as f64), screen_rect: Some(screen), ..Default::default() };
            let out = ctx.run_ui(input, |ui| _ = p.show(ui, screen, &mut cx));
            let text =
                |s: &egui::epaint::ClippedShape| if let egui::Shape::Text(t) = &s.shape { Some(t.galley.job.text.clone()) } else { None };
            words = out.shapes.iter().filter_map(text).collect();
            out.drop_without_applying_deltas();
        }
        assert!(words.iter().any(|w| w == "Reintentar"), "{words:?}");
        p.event(&Event::Recovered, &mut cx);
        assert!(p.sources[1].loading);
        p.event(&page("a", "10"), &mut cx);
        assert!(!p.sources[1].more);
    }
}
