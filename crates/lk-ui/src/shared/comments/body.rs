use crate::anim::{self, Ease};
use crate::app::{AppCtx, Go};
use crate::components::{Avatar, CommentInput, Spinner, Submitted, touch};
use crate::icons::Icon;
use crate::images::Img;
use crate::paint;
use crate::shared::{MentionText, UserCard};
use crate::state::format_count;
use crate::text::{self, Bold, Regular, SemiBold};
use crate::theme::theme;
use egui::{Align2, Color32, Id, Rect, Response, Sense, Stroke, Ui, UiBuilder, Vec2, pos2, vec2};
use lk_lang::tr;
use lk_model::Comment;

pub(super) enum Act {
    Like,
    Reply,
    Share,
    Translate,
    Delete,
    Post(Submitted),
}

pub(super) struct ReplyBox<'a> {
    pub input: &'a mut CommentInput,
    pub hint: String,
    pub busy: bool,
    pub reveal: bool,
}

pub(super) enum Translated<'a> {
    Offered,
    Waiting,
    Shown(&'a Comment),
}

pub(super) struct Body<'a> {
    pub c: &'a Comment,
    pub id: Id,
    pub avatar: f32,
    pub reply: bool,
    pub top: f32,
    pub thread: bool,
    pub focused: bool,
    pub confirm: bool,
    pub creator: &'a str,
    pub translation: Option<Translated<'a>>,
    pub reply_box: Option<ReplyBox<'a>>,
}

pub(super) fn time_ago(ts: i64) -> String {
    use chrono::{DateTime, Datelike, Local};
    if ts == 0 {
        return String::new();
    }
    let now = Local::now();
    match (now.timestamp() - ts).max(0) {
        d if d < 60 => tr!("ahora").into(),
        d if d < 3600 => tr!("hace %1 min", d / 60),
        d if d < 86400 => tr!("hace %1 h", d / 3600),
        d if d < 604_800 => tr!("hace %1 d", d / 86400),
        d if d < 1_209_600 => tr!("hace %1 sem", 1),
        _ => {
            let year = DateTime::from_timestamp(ts, 0).map(|t| t.with_timezone(&Local).year());
            lk_lang::day_month(ts * 1000, year != Some(now.year()))
        }
    }
}

pub(super) fn count_label(n: i64) -> String {
    if n < 10_000 { n.to_string() } else { format_count(n) }
}

fn tap(ui: &Ui, id: Id, pos: egui::Pos2, label: &str, px: f32, colors: [Color32; 2], width: f32) -> (Rect, Response) {
    let g = text::galley(ui.painter(), label, text::font(px, SemiBold), Color32::PLACEHOLDER, width, 1);
    let r = Align2::LEFT_CENTER.anchor_size(pos, g.size());
    let m = touch(ui, r.expand(if px < 13.0 { 5.0 } else { 0.0 }), id);
    ui.painter().galley(r.min - vec2(0.0, 0.01), g, colors[m.hovered() as usize]);
    (r, m)
}

fn heart_at(r: Rect, x: f32, need: f32) -> Rect {
    let end = r.right() - 25.0;
    let left = (end - 58.0).max(x.min(end - need));
    Rect::from_min_max(pos2(left, r.top()), pos2(end, r.top() + 24.0))
}

impl Body<'_> {
    pub fn show(self, ui: &mut Ui, card: &mut UserCard, cx: &mut AppCtx) -> Option<Act> {
        let t = theme();
        let c = self.c;
        let origin = ui.max_rect().min;
        let width = ui.max_rect().width();
        let p = ui.painter().clone();
        let back = p.add(egui::Shape::Noop);
        let mut act = None;
        let big = self.avatar > 30.0;

        let y0 = origin.y + self.top;
        let photo = Rect::from_min_size(pos2(origin.x, y0), Vec2::splat(self.avatar));
        let (gap, thick) = if big { (2.0, 2.0) } else { (1.5, 1.6) };
        Avatar::new(&c.user.avatar).size(self.avatar).story(&c.user.uid).ring(gap, thick).paint(&p, photo.center(), cx);
        if touch(ui, photo, self.id.with("foto")).clicked() {
            cx.open_author(&c.user);
        }

        let x = photo.right() + if big { 12.0 } else { 10.0 };
        let w = origin.x + width - x;
        let mut y = y0 + self.name(ui, pos2(x, y0), w, cx) + 4.0;
        if !c.text.is_empty() {
            let c = if let Some(Translated::Shown(c)) = self.translation { c } else { c };
            let line = if c.mentions.is_empty() { 1.0 } else { 1.2 };
            let out = MentionText::comment(c).line_height(line).text().show_in(ui, self.id.with("texto"), pos2(x, y), w);
            y = out.response.rect.bottom() + 4.0;
            if let Some(uid) = out.link.as_deref().and_then(|l| l.strip_prefix("mention:")).filter(|u| !u.is_empty() && *u != "0") {
                let wide: Vec<u16> = c.text.encode_utf16().collect();
                let m = c.mentions.iter().find(|m| m.uid == uid).and_then(|m| wide.get(m.start..m.end));
                let name = m.map(String::from_utf16_lossy).unwrap_or_default();
                card.open(uid, "", name.trim_start_matches('@'), "", cx);
            }
        }
        if let Some(state) = &self.translation {
            let label = if matches!(state, Translated::Shown(_)) { tr!("Ver original") } else { tr!("Ver traducción") };
            let (r, m) = tap(ui, self.id.with("traducir"), pos2(x, y + 9.0), label, 12.0, [t.text_dim, t.text], w - 24.0);
            if matches!(state, Translated::Waiting) {
                Spinner::new().size(12.0).stroke(1.6).paint(&p, pos2(r.right() + 14.0, r.center().y));
            } else if m.clicked() {
                act = Some(Act::Translate);
            }
            y += 22.0;
        }
        if !c.sticker.is_empty() {
            y += self.sticker(ui, pos2(x, y), cx) + 4.0;
        }
        if !c.image.is_empty() {
            y += self.image(ui, pos2(x, y), cx) + 4.0;
        }
        act = self.foot(ui, Rect::from_min_size(pos2(x, y), vec2(w, 24.0)), cx).or(act);
        y += 24.0;
        if c.pinned {
            y = text::draw(&p, pos2(x, y + 4.0), Align2::LEFT_TOP, tr!("Fijado"), text::font(12.0, Regular), t.text_mute).bottom();
        }
        let (top, thread, focused, avatar) = (self.top, self.thread, self.focused, self.avatar);
        if let Some(b) = self.reply_box {
            let r = Rect::from_min_size(pos2(x, y + 4.0), vec2(w, b.input.height()));
            let mut child = ui.new_child(UiBuilder::new().scope_id(self.id.with("responder")).max_rect(r));
            if let Some(s) = b.input.show(&mut child, cx, &b.hint, true, b.busy) {
                act = Some(Act::Post(s));
            }
            if b.reveal {
                ui.scroll_to_rect(r.expand2(vec2(0.0, 12.0)), None);
            }
            y = r.bottom();
        }

        let height = (y - y0).max(avatar);
        ui.allocate_rect(Rect::from_min_size(origin, vec2(width, height + top)), Sense::hover());
        if focused {
            let r = Rect::from_min_max(pos2(origin.x - 8.0, y0 - 6.0), pos2(origin.x + width + 8.0, y0 + height + 6.0));
            let shape =
                egui::epaint::RectShape::new(r, 10.0, t.accent_at(0.12), Stroke::new(1.0, t.accent_at(0.4)), egui::StrokeKind::Inside);
            p.set(back, shape);
        }
        if thread {
            let top = photo.bottom() + 6.0;
            let line =
                Rect::from_min_max(pos2(origin.x + avatar / 2.0, top), pos2(origin.x + avatar / 2.0 + 1.0, (y0 + height - 2.0).max(top)));
            p.rect_filled(line, 0.0, t.line);
        }
        act
    }

    fn name(&self, ui: &Ui, at: egui::Pos2, w: f32, cx: &mut AppCtx) -> f32 {
        let t = theme();
        let c = self.c;
        let p = ui.painter();
        let to = match (self.reply, c.reply_to_nick.as_str()) {
            (false, _) => "",
            (_, "") => &c.reply_to,
            (_, nick) => nick,
        };
        let u = &c.user;
        let who = [&u.nickname, &u.username].into_iter().find(|n| !n.is_empty()).map_or(tr!("usuario"), |n| n);
        let h = text::galley(p, "A", text::font(13.0, SemiBold), t.text, 99.0, 1).size().y;
        let y = at.y + h / 2.0;
        let creator = if c.is_creator { text::width(p, tr!("Creador"), text::font(13.0, SemiBold)) } else { 0.0 };
        let most = w * if to.is_empty() { 0.68 } else { 0.45 };
        let most = if c.is_creator { most.min((w - creator - 20.0).max(40.0)) } else { most };
        let (r, m) = tap(ui, self.id.with("nombre"), pos2(at.x, y), who, 13.0, [t.text_dim, t.text], most);
        if m.clicked() {
            cx.go(Go::user(u));
        }
        let mut x = r.right() + 5.0;
        if c.is_creator {
            x = text::draw(p, pos2(x, y), Align2::LEFT_CENTER, "·", text::font(13.0, Bold), t.text_dim).right() + 5.0;
            x = text::draw(p, pos2(x, y), Align2::LEFT_CENTER, tr!("Creador"), text::font(13.0, SemiBold), t.cyan_text).right() + 5.0;
        }
        if !to.is_empty() {
            Icon::new("play").size(8.0).color(t.text_mute).paint(p, pos2(x + 4.0, y));
            x += 13.0;
            let left = (at.x + w - x).max(30.0);
            text::elide(p, pos2(x, y), Align2::LEFT_CENTER, to, text::font(13.0, SemiBold), t.text_dim, left);
        }
        h
    }

    fn sticker(&self, ui: &Ui, at: egui::Pos2, cx: &mut AppCtx) -> f32 {
        let (t, c) = (theme(), self.c);
        let h = if c.media_w > 0 { 96.0 * c.media_h as f32 / c.media_w as f32 } else { 96.0 };
        let r = Rect::from_min_size(at, vec2(96.0, h));
        match cx.images.cover(&c.sticker, r.size()) {
            Img::Ready(i) => {
                let k = (r.width() / i.natural.x).min(r.height() / i.natural.y);
                paint::image(
                    ui.painter(),
                    Rect::from_center_size(r.center(), i.natural * k),
                    0.0,
                    i.texture.id(),
                    i.texture.size_vec2(),
                    Color32::WHITE,
                );
            }
            Img::Loading => Spinner::new().size(18.0).paint(ui.painter(), r.center()),
            Img::Failed => {}
        }
        let m = touch(ui, r, self.id.with("sticker"));
        if m.clicked() {
            cx.go(Go::Image { url: c.sticker.clone(), name: format!("sticker_{}", c.id) });
        }
        if c.sticker_json.is_empty() {
            return h;
        }
        let star = Rect::from_min_size(pos2(r.right() - 28.0, r.top() + 2.0), vec2(26.0, 26.0));
        let s = touch(ui, star, self.id.with("estrella"));
        let Ok(sticker) = serde_json::from_str::<lk_dm::Sticker>(&c.sticker_json) else { return h };
        let favorite = cx.clients.dm.is_favorite_sticker(&sticker.id);
        let show = anim::toggle(
            ui.ctx(),
            self.id.with("estrella-op"),
            favorite || m.contains_pointer() || s.contains_pointer(),
            120,
            Ease::Linear,
        );
        if show > 0.0 {
            let mut p = ui.painter().clone();
            p.multiply_opacity(show);
            p.circle_filled(star.center(), 13.0, if s.hovered() { t.surface_hover } else { t.surface_hi });
            Icon::new("star").size(14.0).color(if favorite { t.gold } else { t.text_dim }).paint(&p, star.center());
        }
        if s.clicked() {
            cx.clients.dm.toggle_favorite_sticker(&sticker);
        }
        h
    }

    fn image(&self, ui: &Ui, at: egui::Pos2, cx: &mut AppCtx) -> f32 {
        let c = self.c;
        let (w, h) = (c.media_w as f32, c.media_h as f32);
        let k = if w > 0.0 && h > 0.0 { (160.0 / w).min(200.0 / h) } else { 1.0 };
        let r = Rect::from_min_size(at, vec2(if w > 0.0 { w * k } else { 140.0 }, if h > 0.0 { h * k } else { 140.0 }));
        ui.painter().rect_filled(r, 8.0, theme().surface_hi);
        match cx.images.cover(&c.image, r.size()) {
            Img::Ready(i) => paint::image(ui.painter(), r, 8.0, i.texture.id(), i.texture.size_vec2(), Color32::WHITE),
            Img::Loading => Spinner::new().size(18.0).paint(ui.painter(), r.center()),
            Img::Failed => {}
        }
        if touch(ui, r, self.id.with("imagen")).clicked() {
            let url = if c.image_full.is_empty() { &c.image } else { &c.image_full };
            cx.go(Go::Image { url: url.clone(), name: format!("comentario_{}", c.id) });
        }
        r.height()
    }

    fn foot(&self, ui: &Ui, r: Rect, cx: &AppCtx) -> Option<Act> {
        let (t, c) = (theme(), self.c);
        let p = ui.painter();
        let y = r.center().y;
        let mut act = None;
        let mut x = r.left();
        let when = time_ago(c.time);
        let mine = cx.me.as_ref().is_some_and(|m| m.username == c.user.username);
        let delete = if self.confirm { tr!("¿Eliminar?") } else { tr!("Eliminar") };
        let wide = |s: &str, w| text::width(p, s, text::font(12.0, w));
        let tight = r.width() < 270.0
            || mine
                && wide(&when, Regular)
                    + wide(tr!("Responder"), SemiBold)
                    + wide(delete, SemiBold)
                    + if c.author_liked { 62.0 } else { 28.0 }
                    > r.width() - 90.0;
        let gap = if tight { 7.0 } else { 14.0 };
        if !when.is_empty() {
            x = text::draw(p, pos2(x, y), Align2::LEFT_CENTER, &when, text::font(12.0, Regular), t.text_mute).right() + gap;
        }
        if c.id.is_empty() {
            return None;
        }
        if !(tight && self.confirm) {
            let (r, m) = tap(ui, self.id.with("responder"), pos2(x, y), tr!("Responder"), 12.0, [t.text_dim, t.text], 200.0);
            x = r.right() + gap;
            if m.clicked() {
                act = Some(Act::Reply);
            }
        }
        if c.author_liked {
            Avatar::new(self.creator).size(18.0).paint(p, pos2(x + 9.0, y), cx);
            let at = pos2(x + 15.0, y + 5.0);
            Icon::new("heart").size(10.0).stroke(6.0).filled(true).color(t.surface).paint(p, at);
            Icon::new("heart").size(10.0).filled(true).color(t.like).paint(p, at);
            x += 34.0;
        }
        if mine {
            let color = if self.confirm { t.accent } else { t.text_dim };
            let hot = if self.confirm { t.accent } else { t.text };
            let id = self.id.with("eliminar");
            let m = if self.confirm || !tight {
                let (r, m) = tap(ui, id, pos2(x, y), delete, 12.0, [color, hot], 200.0);
                x = r.right() + gap;
                m
            } else {
                let at = Rect::from_center_size(pos2(x + 7.0, y), vec2(14.0, 16.0));
                let m = touch(ui, at.expand(5.0), id);
                Icon::new("trash").size(14.0).color(if m.hovered() { hot } else { color }).paint(p, at.center());
                x = at.right() + gap;
                m
            };
            if m.clicked() {
                act = Some(Act::Delete);
            }
        }

        let send = pos2(r.right() - 8.5, y);
        let m = touch(ui, Rect::from_center_size(send, vec2(29.0, 29.0)), self.id.with("enviar"));
        Icon::new("forward").size(17.0).color(if m.hovered() { t.text } else { t.text_dim }).paint(p, send);
        if m.clicked() {
            act = Some(Act::Share);
        }
        let likes = if c.likes > 0 { count_label(c.likes) } else { String::new() };
        let heart = heart_at(r, x, if likes.is_empty() { 17.0 } else { 22.0 + wide(&likes, Regular) });
        let m = touch(ui, heart.expand(3.0), self.id.with("corazon"));
        let k = anim::value(ui.ctx(), m.id.with("s"), if m.is_pointer_button_down_on() { 0.8 } else { 1.0 }, 90, Ease::Linear);
        let color = if c.liked {
            t.like
        } else if m.hovered() {
            t.text
        } else {
            t.text_dim
        };
        Icon::new("heart").size(17.0).filled(c.liked).color(color).scale(k).paint(p, pos2(heart.left() + 8.5, y));
        if c.likes > 0 {
            let color = if c.liked { t.like } else { t.text_dim };
            text::draw(p, pos2(heart.left() + 22.0, y), Align2::LEFT_CENTER, &likes, text::font(12.0, Regular), color);
        }
        if m.clicked() {
            act = Some(Act::Like);
        }
        act
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn el_corazon_deja_sitio() {
        let r = Rect::from_min_size(pos2(0.0, 0.0), vec2(204.0, 24.0));
        let left = |x| heart_at(r, x, 28.0).left();
        assert_eq!((left(80.0), left(143.0), left(190.0)), (121.0, 143.0, 151.0));
    }

    #[test]
    fn hace_cuanto() {
        let now = chrono::Local::now().timestamp();
        let ago = |s: i64| time_ago(now - s);
        assert_eq!(
            [ago(5), ago(130), ago(8 * 3600), ago(3 * 86400), ago(8 * 86400)],
            ["ahora", "hace 2 min", "hace 8 h", "hace 3 d", "hace 1 sem"]
        );
        assert_eq!((time_ago(0), time_ago(1_600_000_000)), (String::new(), lk_lang::day_month(1_600_000_000_000, true)));
        assert_eq!([9_999, 10_000].map(count_label), ["9999", "10K"]);
    }
}
