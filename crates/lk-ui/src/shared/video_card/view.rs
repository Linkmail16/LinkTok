use super::{CardAction, HOLD, VideoCard, is_images, is_live, stage};
use crate::anim::{self, Ease};
use crate::app::AppCtx;
use crate::components::{ActionButton, Avatar, Spinner, pop, touch};
use crate::icons::Icon;
use crate::state::format_count;
use crate::theme::theme;
use egui::{Color32, Id, Rect, Sense, Ui, UiBuilder, Vec2, pos2, vec2};
use lk_lang::tr;
use lk_model::Item;
use std::time::{Duration, Instant};

fn spot<R>(ui: &mut Ui, id: Id, rect: Rect, add: impl FnOnce(&mut Ui) -> R) -> R {
    add(&mut ui.new_child(UiBuilder::new().scope_id(id).max_rect(rect)))
}

const FOLLOWED: Duration = Duration::from_millis(1200);

impl VideoCard {
    pub fn show(&mut self, ui: &mut Ui, item: &Item, cx: &mut AppCtx) -> Option<CardAction> {
        let full = ui.max_rect();
        let id = ui.scope_id().with(("tarjeta", self.id.as_str()));
        let frame = if is_images(item) { None } else { self.player.as_ref().and_then(|p| p.frame(ui.ctx())) };
        self.framed |= frame.is_some();
        if std::mem::take(&mut self.toggle) {
            self.do_toggle(item, cx);
        }
        self.sync(item, cx);
        let mut action = self.pending.take();

        let p = ui.painter().clone();
        p.rect_filled(full, 0.0, theme().media_bg);
        self.backdrop.paint(&p, full, &cx.images, &item.video.cover);
        let back = ui.interact(full, id.with("fondo"), Sense::click());
        let stage = stage::rect(full, item);
        if self.covered(item, cx) {
            action = self.cover(ui, stage, id, item, cx).or(action);
            return self.actions(ui, stage, id, item, cx).or(action);
        }
        self.paint_media(&p, stage, id, item, frame, cx);
        let r = touch(ui, stage, id.with("video"));
        let held = self.hold_fast(ui, &r, item);
        for r in [&back, &r] {
            if r.secondary_clicked() && !is_live(item) && !self.id.is_empty() {
                action = r.interact_pointer_pos().map(CardAction::Menu);
            }
        }
        if r.clicked() && !held {
            if is_live(item) { self.open_live(item, cx) } else { self.do_toggle(item, cx) }
        }
        self.paint_translation(&p, stage, id, item);
        self.paint_states(&p, stage, full, id, item, cx);
        if self.fast {
            self.fast_label(&p, stage);
        }
        self.captions_button(ui, stage, id, item, cx);
        if is_live(item) {
            self.live_labels(ui, stage, id, item, cx);
        }
        self.volume(ui, stage, id, cx);
        let top = self.info(ui, stage, id, item, cx);
        if is_images(item) {
            self.photo_nav(ui, stage.center().x, top - 14.0, id, item);
        } else if !is_live(item) {
            self.progress(ui, stage, id);
        }
        self.actions(ui, stage, id, item, cx).or(action)
    }

    fn hold_fast(&mut self, ui: &Ui, r: &egui::Response, item: &Item) -> bool {
        let (now, pressed, down, touch) = ui.input(|i| (i.time, i.pointer.primary_pressed(), i.pointer.primary_down(), i.any_touches()));
        let was = self.fast;
        if pressed && r.is_pointer_button_down_on() && !touch && !is_images(item) && !is_live(item) && self.playing() {
            self.hold = Some(now);
        }
        if !down {
            self.hold = None;
        }
        self.fast = self.hold.is_some_and(|t| now - t >= HOLD);
        if self.fast != was {
            ui.ctx().request_repaint();
        } else if let Some(t) = self.hold.filter(|_| !self.fast) {
            ui.ctx().request_repaint_after(Duration::from_secs_f64((HOLD - (now - t)).max(0.0) + 0.005));
        }
        was || self.fast
    }

    pub(in crate::shared) fn pop_like(&self, ctx: &egui::Context) {
        if let Some(id) = self.like_id {
            pop(ctx, id);
        }
    }

    fn actions(&mut self, ui: &mut Ui, stage: Rect, id: Id, item: &Item, cx: &mut AppCtx) -> Option<CardAction> {
        let t = theme();
        let left = stage.right() + 16.0;
        let mut y = stage.bottom() - 4.0;
        let mut action = None;
        if !is_live(item) {
            let s = &item.stats;
            let count = [s.likes, s.comments, s.collects].map(format_count);
            let shares = if s.shares > 0 { format_count(s.shares) } else { tr!("Compartir").into() };
            let saved = self.downloading.is_none() && self.is_saved(cx);
            let down = match self.downloading {
                Some(f) => format!("{}%", (f * 100.0).round()),
                None => if saved { tr!("Descargado") } else { tr!("Descargar") }.into(),
            };
            let b = ActionButton::new;
            let mut put = |name: &str, button: ActionButton<'_>| {
                let r = Rect::from_min_max(pos2(left, y - 70.0), pos2(left + 56.0, y));
                y = r.top() - 14.0;
                spot(ui, id.with(name), r, |ui| ui.add(button))
            };
            if self.role.dislike && put("no me gusta", b("thumbs-down", tr!("No me gusta")).outline()).clicked() {
                action = Some(CardAction::Dislike);
            }
            let down = b(if saved { "downloaded" } else { "download" }, &down)
                .active(saved || self.downloading.is_some())
                .color(if saved { t.accent } else { t.on_media })
                .outline();
            if put("descargar", down).clicked() {
                self.save_or_show(item, cx);
            }
            if put("compartir", b("share", &shares).active(self.role.sharing).color(t.on_media)).clicked() {
                action = Some(CardAction::Share);
            }
            let r = put("guardar", b("bookmark", &count[2]).active(item.saved).color(t.gold));
            if r.clicked() {
                if !item.saved {
                    pop(&cx.ctx, r.id);
                }
                action = Some(CardAction::Save(!item.saved));
            }
            if put("comentarios", b("message", &count[1]).active(self.role.comments).color(t.on_media)).clicked() {
                action = Some(CardAction::Comments);
            }
            let r = put("me gusta", b("heart", &count[0]).active(item.liked).color(t.like));
            self.like_id = Some(r.id);
            if r.clicked() {
                if !item.liked {
                    pop(&cx.ctx, r.id);
                }
                action = Some(CardAction::Like(!item.liked));
            }
        }
        self.author(ui, pos2(left + 28.0, y - 56.0), id, item, cx);
        action
    }

    fn author(&mut self, ui: &mut Ui, top: egui::Pos2, id: Id, item: &Item, cx: &mut AppCtx) {
        let t = theme();
        let a = &item.author;
        let p = ui.painter().clone();
        let c = top + vec2(0.0, 24.0);
        let story = if is_live(item) { "" } else { a.uid.as_str() };
        let ring = cx.state.story_of(story) != crate::state::Story::None;
        let photo = Avatar::new(&a.avatar).size(48.0).story(story).ring(2.5, 3.0).border(if ring { 0.0 } else { 2.0 }, Color32::WHITE);
        photo.paint(&p, c, cx);
        if touch(ui, Rect::from_center_size(c, Vec2::splat(48.0)), id.with("foto")).clicked() {
            cx.open_author(a);
        }
        if !a.uid.is_empty() && cx.state.story_loading == a.uid {
            Spinner::new().size(24.0).color(Color32::WHITE).paint(&p, c);
        }

        let done = self.followed.is_some_and(|t| t.elapsed() < FOLLOWED);
        let me = cx.me.as_ref().is_some_and(|m| m.uid == a.uid);
        if is_live(item) || a.uid.is_empty() || me || !(done || matches!(cx.state.relation_of(&a.uid, a.relation), 0 | 6)) {
            return;
        }
        let c = top + vec2(0.0, 53.0);
        let r = touch(ui, Rect::from_center_size(c, Vec2::splat(30.0)), id.with("seguir"));
        let k = anim::value(ui.ctx(), r.id.with("s"), if r.is_pointer_button_down_on() { 0.85 } else { 1.0 }, 90, Ease::Linear);
        let (icon, back, front) = match (done, r.hovered()) {
            (true, _) => ("check", Color32::WHITE, t.accent),
            (_, true) => ("user-plus", t.accent_hover, Color32::WHITE),
            _ => ("user-plus", t.accent, Color32::WHITE),
        };
        p.circle_filled(c, 11.0 * k, back);
        Icon::new(icon).size(12.0).stroke(2.6).color(front).scale(k).paint(&p, c);
        if done {
            ui.ctx().request_repaint_after(FOLLOWED);
        } else if r.clicked() {
            self.followed = Some(Instant::now());
            cx.follow(a, true);
        }
    }
}
