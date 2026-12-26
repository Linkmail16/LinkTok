use crate::app::AppCtx;
use crate::components::{LkButton, Modal};
use crate::icons::Icon;
use crate::text::{Bold, Regular, Text};
use crate::theme::{alpha, theme};
use egui::{Align, Context, Sense, vec2};
use lk_lang::{place::country_name, tr};
use lk_net::guard::{self, State};

pub(crate) fn show(ctx: &Context, cx: &mut AppCtx) {
    let State::Moved { from, to } = guard::state() else { return };
    let (t, mut open) = (theme(), true);
    Modal::new("otro país").width(440.0).style(26.0, 18.0).stay().show(ctx, &mut open, |ui| {
        let w = ui.available_width();
        let (r, _) = ui.allocate_exact_size(vec2(w, 60.0), Sense::hover());
        ui.painter().circle_filled(r.center(), 28.0, alpha(t.accent, 0.15));
        Icon::new("shield").size(28.0).color(t.accent).paint(ui.painter(), r.center());
        ui.add_space(12.0);
        Text::new(tr!("Tu conexión cambió de país")).size(20.0).weight(Bold).align(Align::Center).width(w).show(ui);
        ui.add_space(12.0);
        let what = tr!(
            "Antes salías por %1 y ahora por %2, quizá por una VPN o un proxy. TikTok puede creer que robaron tu cuenta y cerrar la sesión en todos tus dispositivos.",
            country_name(&from),
            country_name(&to)
        );
        Text::new(&what).size(14.0).weight(Regular).color(t.text_dim).line_height(1.3).align(Align::Center).width(w).show(ui);
        ui.add_space(10.0);
        let wait = tr!("LinkTok está en pausa. Si vuelves a la conexión de antes, sigue solo.");
        Text::new(wait).size(14.0).weight(Regular).color(t.text_dim).line_height(1.3).align(Align::Center).width(w).show(ui);
        ui.add_space(20.0);
        if ui.add(LkButton::new(tr!("Comprobar otra vez")).width(w).min_size(w, 44.0)).clicked() {
            guard::check_again();
            cx.toast(tr!("Comprobando la conexión…"), "refresh");
        }
        ui.add_space(10.0);
        if ui.push_id("seguir", |ui| ui.add(LkButton::new(tr!("Continuar con esta conexión")).secondary().width(w).min_size(w, 44.0))).inner.clicked() {
            guard::accept();
        }
    });
}
