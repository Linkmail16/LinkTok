use super::kit::act;
use super::when;
use crate::anim::{self, Ease};
use crate::app::AppCtx;
use crate::components::{Avatar, LkButton, Modal};
use crate::icons::Icon;
use crate::text::{Bold, Text};
use crate::theme::theme;
use egui::{Align, Id, Layout, Sense, vec2};
use lk_dm::Conversation;
use lk_lang::tr;
use std::collections::HashSet;
use std::time::Duration;

#[derive(Default)]
pub struct Restore {
    open: bool,
    conv: Conversation,
    days: i32,
    before: i64,
    busy: bool,
    error: String,
    closes: Option<f64>,
    restored: HashSet<String>,
}

impl Restore {
    pub fn pending(&self, conv_id: &str) -> bool {
        !self.restored.contains(conv_id)
    }

    pub fn ask(&mut self, conv: &Conversation, days: i32, before: i64) {
        *self = Self { open: true, conv: conv.clone(), days, before, restored: std::mem::take(&mut self.restored), ..Self::default() };
    }

    pub fn done(&mut self, conv_id: &str, error: &str, now: f64) {
        if !self.open || conv_id != self.conv.id {
            return;
        }
        self.busy = false;
        self.error = error.into();
        if error.is_empty() {
            self.restored.insert(conv_id.into());
            self.closes = Some(now + 2.2);
        }
    }

    pub fn show(&mut self, cx: &AppCtx) {
        if !self.open {
            return;
        }
        let ctx = cx.ctx.clone();
        let ok = self.closes.is_some();
        if let Some(at) = self.closes {
            let left = at - ctx.time();
            if left <= 0.0 {
                self.open = false;
                return;
            }
            ctx.request_repaint_after(Duration::from_secs_f64(left));
        }
        let mut open = true;
        let mut modal = Modal::new("recuperar racha").width(360.0).style(24.0, 18.0);
        if self.busy {
            modal = modal.stay();
        }
        let picked = modal.show(&ctx, &mut open, |ui| {
            let t = theme();
            let w = ui.available_width();
            ui.with_layout(Layout::top_down(Align::Center), |ui| {
                ui.spacing_mut().item_spacing.y = 12.0;
                let both = !self.conv.is_group;
                let (r, _) = ui.allocate_exact_size(vec2(if both { 132.0 } else { 74.0 }, 74.0), Sense::hover());
                Avatar::new(&self.conv.avatar).size(74.0).border(3.0, t.surface).paint(ui.painter(), r.left_center() + vec2(37.0, 0.0), cx);
                if both {
                    let mine = cx.me.as_ref().map_or("", |m| m.avatar.as_str());
                    Avatar::new(mine).size(74.0).border(3.0, t.surface).paint(ui.painter(), r.right_center() - vec2(37.0, 0.0), cx);
                }
                let id = Id::unique("llama de la racha");
                let size = anim::value(ui.ctx(), id, if ok { 40.0 } else { 30.0 }, 260, Ease::OutBack);
                let color = anim::color(ui.ctx(), id.with("color"), if ok { t.gold } else { t.text_mute }, 260);
                let (r, _) = ui.allocate_exact_size(vec2(w, size), Sense::hover());
                Icon::new("flame").filled(true).size(size).color(color).paint(ui.painter(), r.center());
                let title = if ok {
                    tr!("¡Racha recuperada!").into()
                } else if self.days > 0 {
                    tr!("Recupera tu racha de %n día(s)", n = self.days)
                } else {
                    tr!("Recupera tu racha").into()
                };
                Text::new(title).size(19.0).weight(Bold).width(w).align(Align::Center).show(ui);
                let hours = ((self.before - when::now_ms() / 1000) as f64 / 3600.0).ceil().max(1.0) as i64;
                let said = if !self.error.is_empty() {
                    self.error.clone()
                } else if ok {
                    tr!("Escríbanse hoy para no perderla otra vez.").into()
                } else {
                    tr!("Queda(n) %n hora(s) para hacerlo. TikTok solo da unas pocas recuperaciones al mes por chat.", n = hours)
                };
                let color = if self.error.is_empty() { t.text_dim } else { t.accent };
                Text::new(said).size(13.0).color(color).line_height(1.15).width(w).align(Align::Center).show(ui);
                ui.add_space(2.0);
                if ok {
                    return (false, false);
                }
                let go = LkButton::new(if self.busy { tr!("Recuperando…") } else { tr!("Recuperar") }).width(w).enabled(!self.busy);
                let go = ui.add(go).clicked();
                (go, ui.add(LkButton::new(tr!("Ahora no")).secondary().width(w).enabled(!self.busy)).clicked())
            })
            .inner
        });
        self.open = open && !matches!(picked, Some((_, true)));
        if matches!(picked, Some((true, _))) {
            self.busy = true;
            self.error.clear();
            act(cx, "recuperar la racha", |dm| dm.restore_streak(&self.conv.id));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn recuperada_o_no() {
        let conv = Conversation { id: "a".into(), ..Default::default() };
        let mut s = Restore::default();
        s.ask(&conv, 12, 100);
        s.busy = true;
        s.done("b", "", 0.0);
        assert!(s.busy && s.pending("b"));
        s.done("a", "Esta racha ya no se puede recuperar", 0.0);
        assert!(!s.busy && s.open && s.pending("a"));
        s.done("a", "", 5.0);
        assert!(!s.pending("a") && s.closes == Some(7.2));
        s.ask(&Conversation::default(), 0, 0);
        assert!(!s.pending("a") && s.closes.is_none());
    }
}
