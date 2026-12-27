use crate::app::AppCtx;
use crate::components::{Avatar, IconButton, LkButton, Modal, at, touch_as};
use crate::icons::Icon;
use crate::text::{self, Bold, Regular, SemiBold, Text};
use crate::theme::theme;
use egui::{Align, Align2, Context, Rect, ScrollArea, Sense, Ui, pos2, vec2};
use lk_api::Saved;
use lk_lang::tr;

const ROW: f32 = 60.0;

#[derive(Default)]
pub(crate) struct Accounts {
    open: bool,
    list: Vec<Saved>,
    removing: String,
}

enum Do {
    Enter,
    Ask,
    Remove,
}

pub(crate) fn account_row(ui: &mut Ui, a: &Saved, cx: &AppCtx) -> bool {
    row(ui, a, false, false, cx).is_some()
}

fn row(ui: &mut Ui, a: &Saved, edit: bool, sure: bool, cx: &AppCtx) -> Option<Do> {
    let t = theme();
    let (r, _) = ui.allocate_exact_size(vec2(ui.available_width(), ROW), Sense::hover());
    let mut done = None;
    ui.push_id(("cuenta", &a.user.uid), |ui| {
        let p = ui.painter().clone();
        let hit = (!a.current).then(|| touch_as(ui, r, "entrar"));
        let hot = hit.as_ref().is_some_and(|h| h.hovered());
        if a.current || hot {
            p.rect_filled(r, 12.0, if a.current { t.surface_hi } else { t.tint });
        }
        Avatar::new(&a.user.avatar).size(40.0).paint(&p, pos2(r.left() + 30.0, r.center().y), cx);
        let label = tr!("¿Seguro?");
        let bw = text::width(&p, label, text::font(13.0, SemiBold)) + 28.0;
        let right = if !edit {
            12.0
        } else if sure {
            bw + 16.0
        } else {
            52.0
        };
        let (x, w) = (r.left() + 62.0, r.width() - 62.0 - right);
        let name = if a.user.nickname.is_empty() { &a.user.username } else { &a.user.nickname };
        text::elide(&p, pos2(x, r.center().y - 9.0), Align2::LEFT_CENTER, name, text::font(14.0, SemiBold), t.text, w);
        let user = format!("@{}", a.user.username);
        text::elide(&p, pos2(x, r.center().y + 10.0), Align2::LEFT_CENTER, &user, text::font(12.0, Regular), t.text_mute, w);
        if hit.is_some_and(|h| h.clicked()) {
            done = Some(Do::Enter);
        }
        if a.current {
            Icon::new("check").size(18.0).color(t.accent).paint(&p, pos2(r.right() - 24.0, r.center().y));
        } else if edit && sure {
            let b = Rect::from_center_size(pos2(r.right() - 10.0 - bw / 2.0, r.center().y), vec2(bw, 34.0));
            if at(ui, b, |ui| ui.add(LkButton::new(label).width(bw).min_size(bw, 34.0))).clicked() {
                done = Some(Do::Remove);
            }
        } else if edit {
            let b = Rect::from_center_size(pos2(r.right() - 26.0, r.center().y), vec2(36.0, 36.0));
            if at(ui, b, |ui| ui.add(IconButton::new("trash").size(36.0).color(t.text_mute))).clicked() {
                done = Some(Do::Ask);
            }
        }
    });
    done
}

fn invented() -> Vec<Saved> {
    let one = |uid: &str, name: &str, current| {
        let user = lk_model::User { uid: uid.into(), username: name.to_lowercase(), nickname: name.into(), ..Default::default() };
        Saved { user, current }
    };
    vec![one("1", "Ana", true), one("2", "Beto", false), one("3", "Caro", false)]
}

impl Accounts {
    pub fn open(&mut self, cx: &AppCtx) {
        (self.open, self.list) = (true, cx.clients.api.accounts());
        if self.list.is_empty() && crate::dev::hooks().testing {
            self.list = invented();
        }
        self.removing.clear();
        cx.ctx.request_repaint();
    }

    pub fn show(&mut self, ctx: &Context, cx: &mut AppCtx) {
        if !self.open {
            return;
        }
        let (t, mut open) = (theme(), true);
        let (mut act, mut add) = (None, false);
        let most = (ctx.content_rect().height() - 260.0).max(ROW * 2.0);
        Modal::new("cuentas").width(400.0).style(20.0, 18.0).show(ctx, &mut open, |ui| {
            let w = ui.available_width();
            Text::new(tr!("Cuentas")).size(18.0).weight(Bold).width(w).show(ui);
            ui.add_space(12.0);
            ScrollArea::vertical().id_salt("lista de cuentas").max_height(most).auto_shrink([false, true]).show(ui, |ui| {
                ui.spacing_mut().item_spacing.y = 4.0;
                for a in &self.list {
                    if let Some(what) = row(ui, a, true, self.removing == a.user.uid, cx) {
                        act = Some((what, a.user.uid.clone()));
                    }
                }
            });
            ui.add_space(12.0);
            add = ui.add(LkButton::new(tr!("Añadir cuenta")).icon("plus").secondary().width(w).min_size(w, 44.0)).clicked();
            ui.add_space(12.0);
            let note = tr!("Solo llegan mensajes y avisos de la cuenta abierta.");
            Text::new(note).size(12.0).color(t.text_mute).align(Align::Center).width(w).show(ui);
        });
        let testing = crate::dev::hooks().testing;
        match act {
            Some((Do::Ask, uid)) => self.removing = uid,
            Some((what, uid)) => {
                if testing {
                    println!("dev: no se manda: cambiar o quitar una cuenta");
                } else if matches!(what, Do::Enter) {
                    cx.clients.api.switch_account(&uid);
                } else {
                    cx.clients.api.remove_account(&uid);
                }
                if matches!(what, Do::Enter) {
                    open = false;
                } else {
                    self.list.retain(|a| a.user.uid != uid);
                }
            }
            None if add => {
                if testing {
                    println!("dev: no se manda: añadir una cuenta");
                } else {
                    cx.clients.api.add_account();
                }
                open = false;
            }
            None => {}
        }
        self.open = open;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn se_ven_todas() {
        let ctx = Context::default();
        crate::install(&ctx);
        let mut cx = AppCtx::offline(&ctx);
        let mut a = Accounts { open: true, list: invented(), ..Default::default() };
        let mut words: Vec<String> = Vec::new();
        for _ in 0..3 {
            let screen = Rect::from_min_size(egui::Pos2::ZERO, vec2(900.0, 700.0));
            let out =
                ctx.run_ui(egui::RawInput { screen_rect: Some(screen), ..Default::default() }, |ui| a.show(&ui.ctx().clone(), &mut cx));
            words = out
                .shapes
                .iter()
                .filter_map(|s| if let egui::Shape::Text(t) = &s.shape { Some(t.galley.job.text.clone()) } else { None })
                .collect();
            out.drop_without_applying_deltas();
        }
        for s in ["Ana", "@beto", "Añadir cuenta"] {
            assert!(words.iter().any(|w| w == s), "{s}: {words:?}");
        }
    }
}
