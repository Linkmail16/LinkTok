use crate::app::{AppCtx, Go};
use crate::clients::Event;
use crate::components::{Avatar, Modal, Spinner, touch, touch_as};
use crate::icons::Icon;
use crate::images::Img;
use crate::state::format_count;
use crate::text::{self, Bold, Regular, SemiBold, Text};
use crate::theme::{argb, theme};
use egui::{Align2, Color32, Context, Rect, Sense, Ui, Vec2, pos2, vec2};
use lk_lang::tr;
use lk_live::CardBadge;
use lk_model::User;

#[derive(Default)]
pub struct UserCard {
    open: bool,
    loading: bool,
    failed: bool,
    user: User,
    bio: String,
    badges: Vec<CardBadge>,
    followers: i64,
    likes: i64,
}

impl UserCard {
    pub fn open(&mut self, uid: &str, username: &str, nickname: &str, avatar: &str, cx: &mut AppCtx) {
        if uid.is_empty() && username.is_empty() {
            return;
        }
        let user =
            User { uid: uid.into(), username: username.into(), nickname: nickname.into(), avatar: avatar.into(), ..Default::default() };
        *self = Self { open: true, loading: true, user, followers: -1, likes: -1, ..Default::default() };
        if uid.is_empty() || uid == "0" {
            cx.clients.api.fetch_profile(username);
        } else {
            cx.clients.live.fetch_user_card(uid);
        }
        cx.ctx.request_repaint();
    }

    pub fn is_open(&self) -> bool {
        self.open
    }

    pub fn event(&mut self, e: &Event, cx: &mut AppCtx) {
        if !self.open || !self.loading {
            return;
        }
        let keep = |new: &str, old: &mut String| {
            if !new.is_empty() {
                *old = new.into();
            }
        };
        match e {
            Event::Live(lk_live::Event::UserCardReceived { uid, result }) if *uid == self.user.uid => match result {
                Ok(c) => {
                    keep(&c.user.username, &mut self.user.username);
                    keep(&c.user.nickname, &mut self.user.nickname);
                    keep(&c.user.avatar, &mut self.user.avatar);
                    (self.followers, self.likes, self.loading) = (c.followers, c.likes, false);
                    self.bio.clone_from(&c.bio);
                    self.badges.clone_from(&c.badges);
                }
                Err(_) if !self.user.username.is_empty() => cx.clients.api.fetch_profile(&self.user.username),
                Err(_) => (self.loading, self.failed) = (false, true),
            },
            Event::Api(lk_api::Event::ProfileReceived { username, profile }) if *username == self.user.username => {
                keep(&profile.user.nickname, &mut self.user.nickname);
                keep(&profile.user.avatar, &mut self.user.avatar);
                (self.followers, self.likes, self.loading) = (profile.followers, profile.likes, false);
                self.bio.clone_from(&profile.signature);
            }
            Event::Api(lk_api::Event::ProfileError { username, .. }) if *username == self.user.username => {
                (self.loading, self.failed) = (false, true)
            }
            _ => {}
        }
    }

    pub fn show(&mut self, ctx: &Context, cx: &mut AppCtx) {
        let mut open = self.open;
        let (mut close, mut visit) = (false, false);
        Modal::new("tarjeta").width(self.width(ctx)).style(18.0, 16.0).dim(argb(0x66000000)).show(ctx, &mut open, |ui| {
            let w = ui.available_width();
            close = self.head(ui, w, cx);
            ui.add_space(16.0);
            if !self.badges.is_empty() {
                self.badges(ui, w, cx);
                ui.add_space(16.0);
            }
            if !self.bio.is_empty() && self.bio != "No bio yet" {
                Text::new(self.bio.as_str()).size(13.0).color(theme().text_dim).lines(3).width(w).show(ui);
                ui.add_space(16.0);
            }
            self.numbers(ui, w);
            ui.add_space(16.0);
            visit = self.button(ui, w);
        });
        self.open = open && !close && !visit;
        if visit {
            cx.go(Go::user(&self.user));
        }
    }

    fn stats(&self) -> [(i64, &'static str); 2] {
        [(self.followers, tr!("Seguidores")), (self.likes, tr!("Me gusta⟦cifra del perfil⟧"))]
    }

    fn width(&self, ctx: &Context) -> f32 {
        if self.loading || self.failed || self.followers < 0 {
            return 300.0;
        }
        let p = ctx.debug_painter();
        let one = |(n, label): (i64, &str)| {
            text::width(&p, &format_count(n.max(0)), text::font(15.0, Bold)) + 6.0 + text::width(&p, label, text::font(14.0, Regular))
        };
        (self.stats().map(one).iter().sum::<f32>() + 22.0 + 36.0).ceil().max(300.0)
    }

    fn head(&self, ui: &mut Ui, w: f32, cx: &AppCtx) -> bool {
        let t = theme();
        let u = &self.user;
        let (r, _) = ui.allocate_exact_size(vec2(w, 56.0), Sense::hover());
        let p = ui.painter();
        Avatar::new(&u.avatar).size(56.0).paint(p, r.left_center() + vec2(28.0, 0.0), cx);
        let (x, room) = (r.left() + 68.0, w - 68.0 - 26.0);
        let big = text::font(16.0, Bold);
        if u.username.is_empty() {
            text::elide(p, pos2(x, r.center().y), Align2::LEFT_CENTER, &u.nickname, big, t.text, room);
        } else {
            text::elide(p, pos2(x, r.center().y - 20.0), Align2::LEFT_TOP, &u.username, big, t.text, room);
            text::elide(p, pos2(x, r.center().y + 3.0), Align2::LEFT_TOP, &u.nickname, text::font(13.0, Regular), t.text_dim, room);
        }
        let c = pos2(r.right() - 9.0, r.top() + 9.0);
        Icon::new("x").size(18.0).color(t.text_dim).paint(p, c);
        touch_as(ui, Rect::from_center_size(c, Vec2::splat(30.0)), "cerrar").clicked()
    }

    fn badges(&self, ui: &mut Ui, w: f32, cx: &AppCtx) {
        const HEIGHT: f32 = 22.0;
        let p = ui.painter().clone();
        let start = ui.cursor().min;
        let mut at = start;
        for b in &self.badges {
            let label = if b.scene == 8 { tr!("Nivel %1", b.text) } else { b.text.clone() };
            let g = text::galley(&p, &label, text::font(11.0, Bold), Color32::WHITE, f32::INFINITY, 1);
            let icon = if b.icon.is_empty() { 0.0 } else { 20.0 };
            let width = g.size().x + icon + 14.0;
            if at.x > start.x && at.x + width > start.x + w {
                at = pos2(start.x, at.y + HEIGHT + 6.0);
            }
            let r = Rect::from_min_size(at, vec2(width, HEIGHT));
            p.rect_filled(r, HEIGHT / 2.0, color(&b.color).unwrap_or(theme().surface_hi));
            if icon > 0.0 {
                let room = Rect::from_center_size(r.left_center() + vec2(15.0, 0.0), Vec2::splat(16.0));
                if let Img::Ready(i) = cx.images.get(&b.icon, crate::decode::Fit::Width(32)) {
                    let size = i.natural * (16.0 / i.natural.max_elem().max(1.0));
                    crate::paint::image(
                        &p,
                        Rect::from_center_size(room.center(), size),
                        0.0,
                        i.texture.id(),
                        i.texture.size_vec2(),
                        Color32::WHITE,
                    );
                }
            }
            text::put(&p, r.left_center() + vec2(7.0 + icon, 0.0), Align2::LEFT_CENTER, g);
            at.x += width + 6.0;
        }
        ui.allocate_exact_size(vec2(w, at.y + HEIGHT - start.y), Sense::hover());
    }

    fn numbers(&self, ui: &mut Ui, w: f32) {
        let t = theme();
        let (r, _) = ui.allocate_exact_size(vec2(w, 22.0), Sense::hover());
        let p = ui.painter();
        if self.loading {
            Spinner::new().size(18.0).paint(p, r.left_center() + vec2(9.0, 0.0));
        } else if self.failed {
            text::elide(
                p,
                r.left_center(),
                Align2::LEFT_CENTER,
                tr!("No se pudo cargar la información"),
                text::font(13.0, Regular),
                t.text_mute,
                w,
            );
        } else if self.followers >= 0 {
            let mut x = r.left();
            for (n, label) in self.stats() {
                let n = text::draw(p, pos2(x, r.top()), Align2::LEFT_TOP, &format_count(n.max(0)), text::font(15.0, Bold), t.text);
                x = text::draw(p, pos2(n.right() + 6.0, r.top()), Align2::LEFT_TOP, label, text::font(14.0, Regular), t.text_dim).right()
                    + 22.0;
            }
        }
    }

    fn button(&self, ui: &mut Ui, w: f32) -> bool {
        let t = theme();
        let ready = !self.user.username.is_empty();
        let (r, _) = ui.allocate_exact_size(vec2(w, 42.0), Sense::hover());
        let id = ui.unique_id().with("ver perfil");
        let b = if ready { touch(ui, r, id) } else { ui.interact(r, id, Sense::hover()) };
        b.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, ready, tr!("Ver perfil")));
        let mut p = ui.painter().clone();
        p.multiply_opacity(if ready { 1.0 } else { 0.5 });
        p.rect_filled(r, 10.0, if ready && b.hovered() { t.accent_hover } else { t.accent });
        text::draw(&p, r.center(), Align2::CENTER_CENTER, tr!("Ver perfil"), text::font(14.0, SemiBold), Color32::WHITE);
        ready && b.clicked()
    }
}

fn color(s: &str) -> Option<Color32> {
    let n = u32::from_str_radix(s.strip_prefix('#')?, 16).ok()?;
    match s.len() {
        9 => Some(argb(n)),
        7 => Some(argb(n | 0xff00_0000)),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn la_tarjeta_se_completa() {
        let ctx = Context::default();
        crate::install(&ctx);
        let mut cx = AppCtx::offline(&ctx);
        let mut card = UserCard::default();
        card.open("7", "ana", "", "", &mut cx);
        let badges = vec![CardBadge { scene: 8, text: "12".into(), color: "#ff3366".into(), ..Default::default() }];
        let got = lk_live::UserCard { followers: 1500, likes: 3, bio: "hola".into(), badges, ..Default::default() };
        card.event(&Event::Live(lk_live::Event::UserCardReceived { uid: "7".into(), result: Ok(Box::new(got)) }), &mut cx);
        let mut words = Vec::new();
        for i in 0..3 {
            let input = egui::RawInput {
                time: Some(i as f64),
                screen_rect: Some(Rect::from_min_size(egui::Pos2::ZERO, vec2(900.0, 600.0))),
                ..Default::default()
            };
            let out = ctx.run_ui(input, |ui| card.show(ui.ctx(), &mut cx));
            words = out
                .shapes
                .iter()
                .filter_map(|s| if let egui::Shape::Text(t) = &s.shape { Some(t.galley.job.text.clone()) } else { None })
                .collect();
            out.drop_without_applying_deltas();
        }
        for s in ["ana", "hola", "Nivel 12", "1.5K", "Ver perfil"] {
            assert!(words.iter().any(|w| w == s), "{s}: {words:?}");
        }
        assert_eq!((color("#80ff0000"), color("#ff0000"), color("rojo")), (Some(argb(0x80ff0000)), Some(argb(0xffff0000)), None));
    }
}
