use crate::app::{AppCtx, Go};
use crate::clients::Event;
use crate::components::{Avatar, LkButton, Modal};
use crate::text::{Bold, Regular, Text};
use crate::theme::theme;
use egui::{Align, Context, Layout};
use lk_dm::{Event as DmEvent, GroupInvite};
use lk_lang::tr;

#[derive(Default)]
pub struct GroupJoin {
    open: bool,
    group: GroupInvite,
    busy: bool,
    error: String,
}

impl GroupJoin {
    pub fn ask(&mut self, group: GroupInvite) {
        *self = Self { open: true, group, ..Self::default() };
    }

    pub fn event(&mut self, e: &Event, cx: &mut AppCtx) {
        let Event::Dm(DmEvent::GroupJoined { conv_id, pending, error }) = e else { return };
        if !self.open || *conv_id != self.group.conv_id {
            return;
        }
        self.busy = false;
        self.error.clone_from(error);
        if !error.is_empty() {
            return;
        }
        self.open = false;
        if *pending {
            cx.toast(tr!("Solicitud enviada: entrarás cuando te aprueben"), "clock");
        } else {
            cx.go(Go::Chat(conv_id.clone()));
        }
    }

    pub fn show(&mut self, ctx: &Context, cx: &AppCtx) {
        let mut open = self.open;
        let picked = Modal::new("entrar a un grupo").width(320.0).style(22.0, 16.0).show(ctx, &mut open, |ui| {
            let t = theme();
            let g = &self.group;
            let w = ui.available_width();
            ui.with_layout(Layout::top_down(Align::Center), |ui| {
                ui.spacing_mut().item_spacing.y = 10.0;
                Avatar::new(&g.avatar).size(72.0).show(ui, cx);
                Text::new(if g.name.is_empty() { tr!("Grupo") } else { &g.name })
                    .size(17.0)
                    .weight(Bold)
                    .width(w)
                    .align(Align::Center)
                    .show(ui);
                if g.members > 0 {
                    Text::new(tr!("%n miembro(s)", n = g.members)).size(12.0).weight(Regular).color(t.text_mute).show(ui);
                }
                let (said, color) = if self.error.is_empty() {
                    (tr!("¿Quieres unirte a este grupo?"), t.text_dim)
                } else {
                    (self.error.as_str(), t.accent)
                };
                Text::new(said).size(13.0).color(color).width(w).align(Align::Center).show(ui);
                ui.add_space(4.0);
                let join = LkButton::new(if self.busy { tr!("Entrando…") } else { tr!("Unirse") }).width(w).enabled(!self.busy);
                let join = ui.add(join).clicked();
                (join, ui.add(LkButton::new(tr!("Cancelar")).secondary().width(w)).clicked())
            })
            .inner
        });
        self.open = open;
        match picked {
            Some((true, _)) => {
                self.busy = true;
                self.error.clear();
                if crate::dev::hooks().testing {
                    println!("dev: no se manda: entrar al grupo");
                } else {
                    cx.clients.dm.join_group(&self.group.invite_id, &self.group.conv_id);
                }
            }
            Some((_, true)) => self.open = false,
            _ => {}
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn entrar_esperar_o_fallar() {
        let ctx = Context::default();
        crate::install(&ctx);
        let mut cx = AppCtx::offline(&ctx);
        let mut g = GroupJoin::default();
        let joined = |id: &str, pending, error: &str| Event::Dm(DmEvent::GroupJoined { conv_id: id.into(), pending, error: error.into() });
        let ask = |g: &mut GroupJoin| {
            g.ask(GroupInvite { conv_id: "9".into(), invite_id: "1".into(), ..Default::default() });
            g.busy = true;
        };
        ask(&mut g);
        g.event(&joined("8", false, ""), &mut cx);
        assert!(g.open && g.busy);
        g.event(&joined("9", false, "El grupo está lleno"), &mut cx);
        assert!(g.open && !g.busy && g.error == "El grupo está lleno");
        g.event(&joined("9", true, ""), &mut cx);
        assert!(!g.open && cx.going.is_empty() && cx.toast.is_some());
        ask(&mut g);
        g.event(&joined("9", false, ""), &mut cx);
        assert!(!g.open && matches!(&cx.going[..], [Go::Chat(id)] if id == "9"));
    }
}
