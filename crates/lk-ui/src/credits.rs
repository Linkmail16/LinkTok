use crate::app::AppCtx;
use crate::components::{LkButton, Modal, at};
use crate::icons::Icon;
use crate::text::{self, Bold, Regular, SemiBold};
use crate::theme::{alpha, rgb, theme};
use egui::{Align2, Color32, Context, Painter, Rect, Sense, Ui, Vec2, pos2, vec2};
use lk_lang::tr;

const BY: &str = "By Linkmail";
const AUTHOR: &str = "7251063426264302597";
const COLORS: [u32; 4] = [0x25f4ee, 0xfe2c55, 0xffffff, 0xffc93c];

#[derive(Default)]
pub(crate) struct Credits {
    open: Option<f64>,
    insisted: bool,
    taps: u32,
    last: f64,
    mark: crate::logo::Turning,
}

impl Credits {
    pub fn show_now(&mut self, ctx: &Context) {
        (self.open, self.insisted) = (Some(ctx.time()), false);
        ctx.request_repaint();
    }

    pub fn tap(&mut self, ctx: &Context, enough: u32) -> bool {
        let now = ctx.time();
        self.taps = if now - self.last < 1.5 { self.taps + 1 } else { 1 };
        self.last = now;
        let done = self.taps >= enough;
        if done {
            self.taps = 0;
            self.show_now(ctx);
        }
        done
    }

    pub fn insist(&mut self, ctx: &Context) {
        self.insisted = self.tap(ctx, 11) || self.insisted;
    }

    pub fn show(&mut self, ctx: &Context) {
        let Some(since) = self.open else { return };
        let (mut open, age) = (true, (ctx.time() - since) as f32);
        Modal::new("creador")
            .width(340.0)
            .style(24.0, 20.0)
            .show(ctx, &mut open, |ui| if self.insisted { self.obvious(ui, age) } else { self.body(ui, age) });
        if !open {
            self.open = None;
        } else if age < 7.0 {
            crate::anim::keep(ctx);
        }
    }

    fn obvious(&mut self, ui: &mut Ui, age: f32) {
        let t = theme();
        let (r, _) = ui.allocate_exact_size(vec2(ui.available_width(), 190.0), Sense::hover());
        let (p, x) = (ui.painter().clone(), r.center().x);
        confetti(&p, r.expand(22.0), age);
        self.mark.spin(&p, Rect::from_center_size(pos2(x, r.top() + 52.0), Vec2::splat(92.0)));
        let [one, two] =
            if lk_lang::code().starts_with("es") { ["Obvio, by Linkmail", "pero ajá"] } else { ["Obviously, by Linkmail", "but anyway"] };
        text::draw(&p, pos2(x, r.top() + 136.0), Align2::CENTER_CENTER, one, text::font(20.0, Bold), t.text);
        if age > 1.2 {
            text::draw(&p, pos2(x, r.top() + 166.0), Align2::CENTER_CENTER, two, text::font(14.0, Regular), t.text_dim);
        }
    }

    fn body(&mut self, ui: &mut Ui, age: f32) {
        let t = theme();
        let w = ui.available_width();
        let (r, _) = ui.allocate_exact_size(vec2(w, 268.0), Sense::hover());
        let (p, x) = (ui.painter().clone(), r.center().x);
        confetti(&p, r.expand(22.0), age);
        self.mark.spin(&p, Rect::from_center_size(pos2(x, r.top() + 52.0), Vec2::splat(92.0)));
        text::draw(&p, pos2(x, r.top() + 132.0), Align2::CENTER_CENTER, "LinkTok", text::font(26.0, Bold), t.text);
        let said: String = BY.chars().take(((age - 0.4) * 18.0).max(0.0) as usize).collect();
        text::draw(&p, pos2(x, r.top() + 162.0), Align2::CENTER_CENTER, &said, text::font(16.0, SemiBold), t.accent);
        let version = concat!("v", env!("CARGO_PKG_VERSION"));
        text::draw(&p, pos2(x, r.top() + 186.0), Align2::CENTER_CENTER, version, text::font(12.0, Regular), t.text_mute);
        let half = (w - 10.0) / 2.0;
        let slot = |i: f32| Rect::from_min_size(pos2(r.left() + i * (half + 10.0), r.bottom() - 42.0), vec2(half, 42.0));
        let star = LkButton::new(tr!("Dar una estrella")).width(half).min_size(half, 42.0);
        if at(ui, slot(0.0), |ui| ui.push_id("estrella", |ui| ui.add(star)).inner).clicked() {
            visit(lk_update::REPO);
        }
        let follow = LkButton::new(tr!("Seguir en GitHub")).secondary().width(half).min_size(half, 42.0);
        if at(ui, slot(1.0), |ui| ui.push_id("seguir", |ui| ui.add(follow)).inner).clicked() {
            visit(author());
        }
    }
}

pub(crate) fn author() -> &'static str {
    lk_update::REPO.split('/').next().unwrap_or_default()
}

pub(crate) fn visit(page: &str) {
    lk_desktop::shell::open_url(&format!("https://github.com/{page}"));
}

fn confetti(p: &Painter, area: Rect, age: f32) {
    let p = p.with_clip_rect(area.intersect(p.clip_rect()));
    for i in 0..70u32 {
        let of = |n: u32| {
            let mut h = (i * 8 + n).wrapping_mul(0x9e37_79b9);
            h = (h ^ (h >> 16)).wrapping_mul(0x85eb_ca6b);
            h = (h ^ (h >> 13)).wrapping_mul(0xc2b2_ae35);
            (h ^ (h >> 16)) as f32 / u32::MAX as f32
        };
        let fall = age - of(1) * 1.8;
        let y = area.top() + fall * (90.0 + 80.0 * of(2));
        if fall < 0.0 || y > area.bottom() {
            continue;
        }
        let x = area.left() + of(3) * area.width() + (fall * 3.0 + of(4) * 6.0).sin() * 9.0;
        let color = alpha(rgb(COLORS[i as usize % COLORS.len()]), 0.85 * (1.0 - (y - area.top()) / area.height()).clamp(0.0, 1.0));
        let turn = (fall * 6.0 + of(5) * 6.0).cos().abs().max(0.2);
        p.rect_filled(Rect::from_center_size(pos2(x, y), vec2(6.0 * turn, 9.0)), 1.5, color);
    }
}

pub(crate) fn asked(q: &str) -> bool {
    ["linkmail", "by linkmail", "creador", "creditos", "creator", "credits"].contains(&q)
}

pub(crate) fn badge(ui: &Ui, uid: &str, left: egui::Pos2, big: bool, cx: &mut AppCtx) -> f32 {
    if uid != AUTHOR {
        return left.x;
    }
    let (size, high) = if big { (13.0, 26.0) } else { (10.0, 18.0) };
    let p = ui.painter();
    let g = text::galley(p, tr!("Creador"), text::font(size, Bold), Color32::WHITE, 200.0, 1);
    let r = Rect::from_min_size(pos2(left.x, left.y - high / 2.0), vec2(g.size().x + high * 1.35, high));
    p.rect_filled(r, high / 2.0, theme().accent);
    Icon::new("star").size(size).color(Color32::WHITE).paint(p, pos2(r.left() + high * 0.52, r.center().y));
    text::put(p, pos2(r.left() + high * 0.9, r.center().y), Align2::LEFT_CENTER, g);
    if big {
        let m = crate::components::touch_as(ui, r, "creador").on_hover_text(BY);
        if m.clicked() {
            cx.credits.show_now(ui.ctx());
        }
    }
    r.right()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn solo_si_se_buscan() {
        assert!(asked("linkmail") && asked("creador") && !asked("link") && !asked(""));
        assert_eq!(author(), "Linkmail16");
        let ctx = Context::default();
        let mut c = Credits::default();
        (0..4).for_each(|_| assert!(!c.tap(&ctx, 5)));
        assert!(c.open.is_none());
        assert!(c.tap(&ctx, 5) && c.open.is_some() && !c.insisted);
        let mut c = Credits::default();
        (0..10).for_each(|_| c.insist(&ctx));
        assert!(c.open.is_none());
        c.insist(&ctx);
        assert!(c.open.is_some() && c.insisted);
        c.show_now(&ctx);
        assert!(!c.insisted);
    }
}
