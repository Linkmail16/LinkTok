use crate::app::AppCtx;
use crate::clients::Event;
use crate::components::{Avatar, LkButton, Modal, Spinner};
use crate::icons::Icon;
use crate::text::{self, Bold, Regular, SemiBold, Text};
use crate::theme::{argb, theme};
use egui::{Align2, Context, Sense, Ui, pos2, vec2};
use lk_lang::tr;
use lk_live::Subscription;
use lk_model::User;

#[derive(Default)]
pub(super) struct SubscriptionPopup {
    open: bool,
    uid: String,
    info: Option<Subscription>,
    error: String,
}

impl SubscriptionPopup {
    pub fn open(&mut self, user: &User, cx: &AppCtx) {
        self.open = true;
        self.uid.clone_from(&user.uid);
        if self.info.is_none() {
            self.error.clear();
            cx.clients.live.fetch_subscription(&user.uid, &user.sec_uid);
        }
        cx.ctx.request_repaint();
    }

    pub fn event(&mut self, e: &Event) {
        if let Event::Live(lk_live::Event::SubscriptionReceived { uid, result }) = e
            && *uid == self.uid
        {
            match result {
                Ok(s) => (self.info, self.error) = (Some(s.clone()), String::new()),
                Err(e) => self.error.clone_from(e),
            }
        }
    }

    pub fn show(&mut self, ctx: &Context, user: &User, cx: &AppCtx) {
        let mut open = self.open;
        Modal::new("suscripción")
            .width(400.0)
            .style(24.0, 18.0)
            .dim(argb(0x99000000))
            .show(ctx, &mut open, |ui| self.content(ui, user, cx));
        self.open = open;
    }

    fn content(&self, ui: &mut Ui, user: &User, cx: &AppCtx) {
        let t = theme();
        let w = ui.available_width();
        let (head, _) = ui.allocate_exact_size(vec2(w, 48.0), Sense::hover());
        let p = ui.painter().clone();
        Avatar::new(&user.avatar).size(48.0).paint(&p, head.left_center() + vec2(24.0, 0.0), cx);
        let at = head.left_center() + vec2(62.0, -21.5);
        text::elide(&p, at, Align2::LEFT_TOP, &user.nickname, text::font(17.0, Bold), t.text, w - 62.0);
        text::draw(&p, at + vec2(0.0, 26.0), Align2::LEFT_TOP, tr!("Suscripción"), text::font(13.0, Regular), t.text_dim);
        ui.add_space(18.0);
        match &self.info {
            _ if !self.error.is_empty() => {
                Text::new(tr!("No se pudo cargar: %1", self.error)).size(13.0).color(t.text_mute).width(w).show(ui);
                ui.add_space(18.0);
            }
            None => {
                let (r, _) = ui.allocate_exact_size(vec2(w, 26.0), Sense::hover());
                Spinner::new().size(26.0).paint(&p, r.center());
                ui.add_space(18.0);
            }
            Some(s) => {
                for plan in &s.plans {
                    let (r, _) = ui.allocate_exact_size(vec2(w, 52.0), Sense::hover());
                    p.rect_filled(r, 12.0, t.surface_hi);
                    let mut right = r.right() - 16.0;
                    if !plan.price.is_empty() {
                        let price = tr!("%1 al mes", plan.price);
                        right =
                            text::draw(&p, pos2(right, r.center().y), Align2::RIGHT_CENTER, &price, text::font(14.0, Bold), t.text).left();
                    }
                    let left = r.left() + 16.0;
                    text::elide(
                        &p,
                        pos2(left, r.center().y),
                        Align2::LEFT_CENTER,
                        &plan.name,
                        text::font(14.0, SemiBold),
                        t.text,
                        right - 10.0 - left,
                    );
                    ui.add_space(18.0);
                }
                for (i, perk) in s.perks.iter().enumerate() {
                    let g = Text::new(perk.as_str()).size(13.0).color(t.text_dim).layout(&p, w - 25.0);
                    let (r, _) = ui.allocate_exact_size(vec2(w, g.size().y.max(15.0)), Sense::hover());
                    Icon::new("check").size(15.0).color(t.accent).paint(&p, r.min + vec2(7.5, 7.5));
                    text::put(&p, r.min + vec2(25.0, 0.0), Align2::LEFT_TOP, g);
                    ui.add_space(if i + 1 < s.perks.len() { 10.0 } else { 18.0 });
                }
            }
        }
        if ui.add(LkButton::new(tr!("Abrir en TikTok")).icon("external").secondary()).clicked() {
            ui.ctx().open_url(egui::OpenUrl::new_tab(format!("https://www.tiktok.com/@{}", user.username)));
        }
    }
}
