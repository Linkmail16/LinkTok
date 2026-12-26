use super::parts::{card, title};
use crate::app::AppCtx;
use crate::components::{Avatar, LkButton, Spinner, at};
use crate::text::{self, Regular, SemiBold};
use crate::theme::theme;
use egui::{Align2, Rect, Ui, pos2, vec2};
use lk_lang::tr;
use lk_model::User;
use std::collections::HashSet;

pub(super) struct Blocked {
    users: Vec<User>,
    loading: bool,
    more: bool,
    next: i32,
    error: String,
    seen: HashSet<String>,
    freed: HashSet<String>,
}

impl Blocked {
    pub fn new(cx: &AppCtx) -> Self {
        cx.clients.api.fetch_blocked(0);
        Self { users: Vec::new(), loading: true, more: false, next: 0, error: String::new(), seen: HashSet::new(), freed: HashSet::new() }
    }

    fn load(&mut self, cx: &AppCtx) {
        self.loading = true;
        self.error.clear();
        cx.clients.api.fetch_blocked(self.next);
    }

    pub fn retry(&mut self, cx: &AppCtx) {
        if !self.error.is_empty() {
            self.load(cx);
        }
    }

    pub fn event(&mut self, e: &lk_api::Event, cx: &mut AppCtx) {
        match e {
            lk_api::Event::BlockedReceived { users, next_offset, more, error } => {
                self.loading = false;
                self.error.clone_from(error);
                if !error.is_empty() {
                    if !self.users.is_empty() {
                        cx.toast(tr!("No se pudo cargar: %1", error), "alert");
                    }
                    return;
                }
                (self.more, self.next) = (*more, *next_offset);
                self.users.extend(users.iter().filter(|u| self.seen.insert(u.uid.clone())).cloned());
            }
            lk_api::Event::UserBlockResult { ok: false, error, .. } => cx.toast(tr!("No se pudo cambiar: %1", error), "alert"),
            lk_api::Event::UserBlockResult { uid, blocked, .. } => {
                if *blocked {
                    self.freed.remove(uid)
                } else {
                    self.freed.insert(uid.clone())
                };
                cx.toast(if *blocked { tr!("Cuenta bloqueada") } else { tr!("Cuenta desbloqueada") }, "check");
            }
            _ => {}
        }
    }

    pub fn show(&mut self, ui: &mut Ui, cx: &mut AppCtx) {
        let t = theme();
        title(ui, tr!("Cuentas bloqueadas"), tr!("No pueden ver tus videos, comentarte ni escribirte."));
        let failed = !self.error.is_empty();
        let more = self.loading || self.more || failed;
        let lead = if failed && self.users.is_empty() { 44.0 } else { 0.0 };
        let height = lead + self.users.len() as f32 * 64.0 + if more { 56.0 } else { 0.0 } + 8.0;
        let area = card(ui, height.max(80.0));
        if !self.loading && self.users.is_empty() {
            let said =
                if self.error.is_empty() { tr!("No has bloqueado a nadie").into() } else { tr!("No se pudo cargar: %1", self.error) };
            text::elide(
                ui.painter(),
                if failed { pos2(area.center().x, area.top() + 32.0) } else { area.center() },
                Align2::CENTER_CENTER,
                &said,
                text::font(13.0, Regular),
                t.text_mute,
                area.width() - 32.0,
            );
        }
        let mut y = area.top() + 4.0 + lead;
        for u in &self.users {
            let row = Rect::from_min_size(pos2(area.left(), y), vec2(area.width(), 64.0));
            y = row.bottom();
            let c = row.center().y;
            let free = self.freed.contains(&u.uid);
            let label = if free { tr!("Bloquear") } else { tr!("Desbloquear") };
            let bw = (text::width(ui.painter(), label, text::font(14.0, SemiBold)) + 40.0).max(140.0);
            let b = Rect::from_center_size(pos2(row.right() - 16.0 - bw / 2.0, c), vec2(bw, 44.0));
            Avatar::new(&u.avatar).size(42.0).paint(ui.painter(), pos2(row.left() + 41.0, c), cx);
            let (x, w) = (row.left() + 74.0, b.left() - 12.0 - row.left() - 74.0);
            text::elide(ui.painter(), pos2(x, c - 8.8), Align2::LEFT_CENTER, &u.nickname, text::font(14.0, SemiBold), t.text, w);
            text::elide(
                ui.painter(),
                pos2(x, c + 10.1),
                Align2::LEFT_CENTER,
                &format!("@{}", u.username),
                text::font(12.0, Regular),
                t.text_mute,
                w,
            );
            let button = LkButton::new(label);
            if at(ui, b, |ui| ui.push_id(&u.uid, |ui| ui.add(if free { button } else { button.secondary() })).inner).clicked() {
                cx.clients.api.set_user_blocked(&u.uid, free);
            }
        }
        if more {
            let c = pos2(area.center().x, y + 28.0);
            if self.loading {
                Spinner::new().size(22.0).paint(ui.painter(), c);
            } else if super::middle(ui, c, if failed { tr!("Reintentar") } else { tr!("Ver más") }, true) {
                self.load(cx);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn si_falla_una_pagina_no_se_pierde_por_donde_iba() {
        let mut cx = AppCtx::offline(&egui::Context::default());
        let mut b = Blocked::new(&cx);
        let page = |ids: &[&str], next_offset, more, error: &str| {
            let users = ids.iter().map(|i| User { uid: i.to_string(), ..Default::default() }).collect();
            lk_api::Event::BlockedReceived { users, next_offset, more, error: error.into() }
        };
        b.event(&page(&["1", "2"], 20, true, ""), &mut cx);
        b.load(&cx);
        b.event(&page(&[], 0, false, "sin red"), &mut cx);
        assert_eq!((b.users.len(), b.next, b.more, b.error.as_str()), (2, 20, true, "sin red"));
        b.retry(&cx);
        b.event(&page(&["2", "3"], 40, false, ""), &mut cx);
        assert_eq!((b.users.len(), b.more, b.error.as_str()), (3, false, ""));
    }
}
