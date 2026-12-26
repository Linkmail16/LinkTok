use super::{Avatar, FollowButton, at};
use crate::anim;
use crate::app::AppCtx;
use crate::icons::Icon;
use crate::state::format_count;
use crate::text::{self, Regular, SemiBold};
use crate::theme::{rgb, theme};
use egui::{Align2, Color32, CursorIcon, Painter, Pos2, Rect, Response, Sense, Ui, pos2, vec2};
use lk_model::User;

pub fn verified(p: &Painter, center: Pos2, size: f32) {
    Icon::new("verified").size(size).color(rgb(0x20d5ec)).paint(p, center);
}

#[must_use]
pub struct UserRow<'a> {
    user: &'a User,
    private: bool,
    followers: i64,
    signature: &'a str,
}

impl<'a> UserRow<'a> {
    pub fn new(user: &'a User) -> Self {
        Self { user, private: false, followers: 0, signature: "" }
    }

    pub fn private(mut self, on: bool) -> Self {
        self.private = on;
        self
    }

    pub fn followers(mut self, n: i64) -> Self {
        self.followers = n;
        self
    }

    pub fn signature(mut self, text: &'a str) -> Self {
        self.signature = text;
        self
    }

    pub fn height(&self) -> f32 {
        if self.signature.is_empty() { 64.0 } else { 72.0 }
    }

    pub fn show(self, ui: &mut Ui, cx: &mut AppCtx) -> Response {
        let t = theme();
        let u = self.user;
        let (rect, r) = ui.allocate_exact_size(vec2(ui.available_width(), self.height()), Sense::click());
        let r = r.on_hover_cursor(CursorIcon::PointingHand);
        if !ui.is_rect_visible(rect) {
            return r;
        }
        r.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, &u.username));
        let button = FollowButton::new(u).small();
        let bw = if FollowButton::visible(u, cx) { button.width(ui, cx) } else { 0.0 };
        let br = Rect::from_center_size(pos2(rect.right() - 14.0 - bw / 2.0, rect.center().y), vec2(bw, 30.0));
        let over = r.hovered() || r.contains_pointer();
        let fill = anim::color(ui.ctx(), r.id.with("c"), if over { t.surface_hover } else { Color32::TRANSPARENT }, 100);
        let p = ui.painter().clone();
        p.rect_filled(rect, 10.0, fill);
        Avatar::new(&u.avatar).size(44.0).paint(&p, pos2(rect.left() + 36.0, rect.center().y), cx);

        let left = rect.left() + 70.0;
        let right = if bw > 0.0 { br.left() - 14.0 } else { rect.right() - 14.0 };
        let w = right - left;
        let name = if u.nickname.is_empty() { &u.username } else { &u.nickname };
        let height = if self.signature.is_empty() { 36.0 } else { 53.0 };
        let top = rect.center().y - height / 2.0;
        let n = text::elide(&p, pos2(left, top), Align2::LEFT_TOP, name, text::font(14.0, SemiBold), t.text, w - 40.0);
        let mut x = n.right() + 5.0;
        if u.verified {
            verified(&p, pos2(x + 7.0, n.center().y), 14.0);
            x += 19.0;
        }
        let end = crate::credits::badge(ui, &u.uid, pos2(x, n.center().y), false, cx);
        if end > x {
            x = end + 5.0;
        }
        if self.private {
            Icon::new("lock").size(12.0).stroke(2.4).color(t.text_mute).paint(&p, pos2(x + 6.0, n.center().y));
        }
        let mut under = format!("@{}", u.username);
        if self.followers > 0 {
            under += &format!("  ·  {}", lk_lang::tr!("%1 seguidores", format_count(self.followers)));
        }
        text::elide(&p, pos2(left, top + 20.0), Align2::LEFT_TOP, &under, text::font(12.0, Regular), t.text_mute, w);
        if !self.signature.is_empty() {
            text::elide(&p, pos2(left, top + 38.0), Align2::LEFT_TOP, self.signature, text::font(12.0, Regular), t.text_dim, w);
        }
        if bw > 0.0 {
            at(ui, br, |ui| button.show(ui, cx));
        }
        r
    }
}
