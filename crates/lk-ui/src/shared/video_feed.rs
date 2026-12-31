use super::video_card::{Role, share_link};
use super::{CardAction, CommentsPanel, MenuAction, Share, SharePopup, VideoCard, VideoMenu};
use crate::anim::{self, Ease};
use crate::app::{AppCtx, Go};
use crate::clients::Event;
use crate::components::{IconButton, Spinner};
use crate::text::{self, SemiBold};
use crate::theme::{argb, theme};
use egui::{Align2, Id, Key, Rect, Stroke, Ui, UiBuilder, pos2, vec2};
use lk_api::FeedModel;
use lk_lang::tr;
use lk_model::{Item, VideoKind};
use std::time::Instant;

#[derive(Clone, Debug, PartialEq)]
pub enum FeedAction {
    NearEnd,
    NearStart,
    Saved { id: String, saved: bool },
    LiveGone(String),
    Disliked(String),
}

const COOLDOWN: f64 = 0.45;
const NAV: f32 = 76.0;

fn panel_width(full: Rect) -> f32 {
    (full.width() * 0.34 + 12.0).clamp(332.0, 432.0).round()
}

#[derive(Default)]
pub struct VideoFeed {
    pub model: FeedModel,
    pub saved_mode: bool,
    pub track_plays: bool,
    pub main: bool,
    current: usize,
    current_id: String,
    cards: Vec<VideoCard>,
    slide: Option<(f32, f64)>,
    locked_until: f64,
    wheel: f32,
    asked_end: Option<(String, usize)>,
    asked_start: Option<(String, usize)>,
    comments: Option<CommentsPanel>,
    comments_open: bool,
    opened: Option<Instant>,
    menu: VideoMenu,
    share: SharePopup,
    reposting: Vec<String>,
    shared: String,
    active: bool,
}

fn me(cx: &AppCtx) -> String {
    cx.me.as_ref().map(|m| m.sec_uid.clone()).unwrap_or_default()
}

impl VideoFeed {
    pub fn feed() -> Self {
        Self { track_plays: true, main: true, ..Default::default() }
    }

    pub fn jump_to(&mut self, i: usize) {
        self.current = i;
        self.current_id = self.item().map(|v| v.id.clone()).unwrap_or_default();
        self.slide = None;
    }

    pub fn index(&self) -> usize {
        self.current
    }

    pub fn item(&self) -> Option<&Item> {
        self.model.videos.get(self.current)
    }

    pub fn comments_open(&self) -> bool {
        self.comments_open
    }

    pub fn active(&mut self, on: bool, cx: &mut AppCtx) {
        self.active = on;
        if on && self.main && cx.settings.playback.hide_lives {
            let before = self.model.videos.iter().take(self.current).filter(|v| v.video.kind == VideoKind::Live).count();
            self.model.remove_lives();
            if self.item().is_none_or(|v| v.id != self.current_id) {
                self.jump_to((self.current - before).min(self.model.videos.len().saturating_sub(1)));
            }
        }
        self.place(cx);
    }

    pub fn open_comments(&mut self, first: &str, cx: &AppCtx) {
        let Some(i) = self.model.videos.get(self.current).filter(|i| i.video.kind != VideoKind::Live) else { return };
        let mut panel = CommentsPanel::new(&i.id, i.stats.comments, first, cx).creator(&i.author.avatar);
        if self.track_plays {
            self.opened = Some(Instant::now());
            panel = panel.track();
            cx.clients.api.comments_opened(&i.id);
        }
        self.comments = Some(panel);
        self.comments_open = true;
    }

    pub fn close_comments(&mut self, cx: &AppCtx) {
        if let Some(c) = self.comments.as_ref().filter(|_| self.comments_open && self.track_plays) {
            cx.clients.api.comments_closed(c.video_id(), "click_other");
        }
        self.opened = None;
        self.comments_open = false;
    }

    pub fn clear(&mut self, cx: &AppCtx) {
        self.close_comments(cx);
        self.model.clear();
        self.cards.clear();
        self.jump_to(0);
        (self.asked_end, self.asked_start) = (None, None);
    }

    pub fn event(&mut self, e: &Event, cx: &mut AppCtx) {
        match e {
            Event::Api(lk_api::Event::LikeResult { item_id, liked, ok }) => self.model.set_liked(item_id, *liked == *ok),
            Event::Api(lk_api::Event::SaveResult { item_id, saved, ok }) => self.model.set_saved(item_id, *saved == *ok),
            Event::Api(lk_api::Event::RepostResult { item_id, reposted, ok, error }) => self.reposted(item_id, *reposted, *ok, error, cx),
            _ => {}
        }
        if let Some(c) = &mut self.comments {
            c.event(e, cx);
        }
        for c in &mut self.cards {
            if let Some(i) = self.model.videos.iter().find(|v| v.id == c.id()) {
                c.notice(e, i, cx);
            }
        }
        self.share.event(e, cx);
    }

    fn place(&mut self, cx: &mut AppCtx) {
        let list = &self.model.videos;
        let near = self.current.saturating_sub(1)..(self.current + 2).min(list.len());
        self.cards.retain(|c| list.get(near.clone()).is_some_and(|l| l.iter().any(|v| v.id == c.id())));
        for i in near {
            let item = &list[i];
            if !self.cards.iter().any(|c| c.id() == item.id) {
                self.cards.push(VideoCard::new(item));
            }
            let role = Role {
                page: self.active,
                current: i == self.current,
                next: i == self.current + 1,
                index: i as i32,
                track: self.track_plays,
                busy: self.comments_open || self.menu.is_open() || self.share.is_open(),
                comments: self.comments_open && i == self.current,
                sharing: self.share.is_open() && i == self.current,
                dislike: self.main,
            };
            if let Some(c) = self.cards.iter_mut().find(|c| c.id() == item.id) {
                c.place(role, item, cx);
            }
        }
    }

    fn step(&mut self, down: bool, how: &str, cx: &mut AppCtx, out: &mut Vec<FeedAction>) {
        let now = cx.ctx.time();
        if now < self.locked_until {
            return;
        }
        let next = if down { Some(self.current + 1).filter(|n| *n < self.model.videos.len()) } else { self.current.checked_sub(1) };
        let Some(next) = next else {
            return out.push(if down { FeedAction::NearEnd } else { FeedAction::NearStart });
        };
        self.slide = Some((self.offset(now).unwrap_or(self.current as f32), now));
        self.current = next;
        self.locked_until = now + COOLDOWN;
        let Some(item) = self.model.videos.get(next) else { return };
        self.current_id.clone_from(&item.id);
        let live = item.video.kind == VideoKind::Live;
        if self.track_plays && !live && how != "auto" {
            cx.clients.api.video_slide(down, &item.id, &item.author.uid, how);
        }
        if live && self.comments_open {
            self.close_comments(cx);
        } else if self.comments_open
            && let Some(c) = &mut self.comments
        {
            c.follow(item, cx);
        }
    }

    fn offset(&self, now: f64) -> Option<f32> {
        let (from, start) = self.slide?;
        let k = ((now - start) / 0.32) as f32;
        (k < 1.0).then(|| from + (self.current as f32 - from) * Ease::InOutQuad.at(k))
    }

    fn follow_current(&mut self) {
        let list = &self.model.videos;
        if list.get(self.current).is_some_and(|v| v.id == self.current_id) {
            return;
        }
        if let Some(i) = list.iter().position(|v| v.id == self.current_id).filter(|_| !self.current_id.is_empty()) {
            self.current = i;
        }
        self.jump_to(self.current.min(list.len().saturating_sub(1)));
    }

    pub fn show(&mut self, ui: &mut Ui, cx: &mut AppCtx) -> Vec<FeedAction> {
        let mut out = Vec::new();
        let t = theme();
        let ctx = ui.ctx().clone();
        let full = ui.max_rect();
        let id = ui.scope_id().with("videos");
        self.follow_current();
        ui.painter().rect_filled(full, 0.0, t.media_bg);
        self.keys(ui, full, cx, &mut out);

        let panel = panel_width(full);
        let open = anim::toggle(&ctx, id.with("panel"), self.comments_open, 240, Ease::OutCubic);
        if open == 0.0 && !self.comments_open {
            self.comments = None;
        }
        if open == 1.0
            && let Some(t) = self.opened.take()
        {
            cx.clients.api.comments_shown(t.elapsed().as_millis() as i32);
        }
        let side = (panel * open).round();
        let list = Rect::from_min_max(full.min, pos2(full.right() - NAV - side, full.bottom()));
        self.place(cx);
        self.cards(ui, list, cx, &mut out);
        self.near(&mut out);

        let nav = Rect::from_min_max(list.right_top(), pos2(list.right() + NAV, full.bottom()));
        ui.painter().rect_filled(Rect::from_min_size(nav.min, vec2(1.0, nav.height())), 0.0, argb(0x14ffffff));
        let last = self.model.videos.len().saturating_sub(1);
        if !self.model.videos.is_empty() {
            for (name, icon, y, on) in
                [("subir", "chevron-up", -27.0, self.current > 0), ("bajar", "chevron-down", 27.0, self.current < last)]
            {
                let r = Rect::from_center_size(nav.center() + vec2(0.0, y), vec2(44.0, 44.0));
                let mut child = ui.new_child(UiBuilder::new().scope_id(id.with(name)).max_rect(r));
                if egui::Widget::ui(IconButton::new(icon).size(44.0).icon_size(22.0).enabled(on), &mut child).clicked() {
                    self.step(name == "bajar", "click", cx, &mut out);
                }
            }
        }
        self.loading_pill(ui, list, id);

        if let Some(c) = self.comments.as_mut().filter(|_| open > 0.0) {
            let r = Rect::from_min_size(pos2(full.right() - side, full.top()), vec2(panel, full.height()));
            let mut child = ui.new_child(UiBuilder::new().scope_id(id.with("comentarios")).max_rect(r));
            let item = self.model.videos.get(self.current);
            let card = self.cards.iter().find(|k| k.id() == self.current_id && k.id() == c.video_id());
            c.search_word = item.zip(card).map(|(i, k)| k.comment_word(i).to_owned()).unwrap_or_default();
            if c.show(&mut child, cx) {
                self.close_comments(cx);
            }
        }
        self.share.show(&ctx, cx);
        if let Some(on) = self.share.take_repost() {
            self.repost(on, cx);
        }
        if ctx.time() < self.locked_until || self.offset(ctx.time()).is_some() {
            ctx.request_repaint();
        }
        out
    }

    fn keys(&mut self, ui: &Ui, full: Rect, cx: &mut AppCtx, out: &mut Vec<FeedAction>) {
        if !self.active || !cx.play_allowed() || cx.under_image || self.share.is_open() {
            return;
        }
        let side = if self.comments_open { panel_width(full) } else { 0.0 };
        if ui.rect_contains_pointer(Rect::from_min_max(full.min, pos2(full.right() - NAV - side, full.bottom()))) {
            self.roll(ui, cx, out);
        } else {
            self.wheel = 0.0;
        }
        if [Key::ArrowDown, Key::J, Key::PageDown].into_iter().any(|k| cx.key(k)) {
            self.step(true, "keyboard", cx, out);
        }
        if [Key::ArrowUp, Key::K, Key::PageUp].into_iter().any(|k| cx.key(k)) {
            self.step(false, "keyboard", cx, out);
        }
        for (key, forward) in [(Key::ArrowRight, true), (Key::ArrowLeft, false)] {
            if cx.key(key)
                && let Some(item) = self.item().cloned()
                && let Some(c) = self.card()
            {
                c.jump(forward, &item);
            }
        }
        if cx.key(Key::Space)
            && let Some(c) = self.card()
        {
            c.toggle_pause();
        }
        if cx.key(Key::M) {
            cx.state.toggle_mute();
        }
        if cx.key(Key::L)
            && let Some(item) = self.item().filter(|i| i.video.kind != VideoKind::Live)
        {
            let (id, on) = (item.id.clone(), !item.liked);
            if on && let Some(c) = self.card() {
                c.pop_like(&cx.ctx);
            }
            self.like(&id, on, cx);
        }
        let theirs = self.comments.as_ref().is_some_and(CommentsPanel::menu_open);
        if self.comments_open && !theirs && !self.menu.is_open() && !cx.typing && cx.key(Key::Escape) {
            self.close_comments(cx);
        }
    }

    fn roll(&mut self, ui: &Ui, cx: &mut AppCtx, out: &mut Vec<FeedAction>) {
        let d = ui.input(|i| i.smooth_scroll_delta().y);
        if d == 0.0 {
            return;
        }
        self.wheel += d;
        if self.wheel.abs() >= 72.0 {
            let down = self.wheel < 0.0;
            self.wheel = 0.0;
            self.step(down, "scroll", cx, out);
        }
    }

    fn card(&mut self) -> Option<&mut VideoCard> {
        let id = &self.current_id;
        self.cards.iter_mut().find(|c| c.id() == id)
    }

    fn like(&mut self, id: &str, on: bool, cx: &AppCtx) {
        self.model.set_liked(id, on);
        cx.clients.api.set_like(id, on);
    }

    fn cards(&mut self, ui: &mut Ui, area: Rect, cx: &mut AppCtx, out: &mut Vec<FeedAction>) {
        let pos = self.offset(ui.ctx().time()).unwrap_or(self.current as f32);
        let mut actions = Vec::new();
        for i in pos.floor() as usize..=pos.ceil() as usize {
            let Some(item) = self.model.videos.get(i) else { continue };
            let Some(card) = self.cards.iter_mut().find(|c| c.id() == item.id) else { continue };
            let r = area.translate(vec2(0.0, ((i as f32 - pos) * area.height()).round()));
            let mut child = ui.new_child(UiBuilder::new().id_salt("lista").max_rect(r));
            child.set_clip_rect(r.intersect(area).intersect(ui.clip_rect()));
            if self.saved_mode && !item.saved {
                let item = Item { saved: true, ..item.clone() };
                actions.extend(card.show(&mut child, &item, cx).map(|a| (item, a)));
            } else {
                actions.extend(card.show(&mut child, item, cx).map(|a| (item.clone(), a)));
            }
        }
        for (item, a) in actions {
            self.act(&item, a, cx, out);
        }
        if self.menu.is_open()
            && let Some((list, chosen)) =
                self.item().zip(self.cards.iter().find(|c| c.id() == self.current_id)).map(|(i, c)| c.qualities(i))
        {
            self.menu.set_qualities(&list, chosen.as_ref());
        }
        if let Some(a) = self.menu.show(ui.ctx(), cx) {
            self.picked(a, cx);
        }
    }

    fn act(&mut self, item: &Item, a: CardAction, cx: &mut AppCtx, out: &mut Vec<FeedAction>) {
        match a {
            CardAction::Comments if self.comments_open => self.close_comments(cx),
            CardAction::Comments => self.open_comments("", cx),
            CardAction::Like(on) => self.like(&item.id, on, cx),
            CardAction::Save(on) => {
                self.model.set_saved(&item.id, on);
                cx.clients.api.set_save(&item.id, &item.author.sec_uid, on);
                cx.toast(if on { tr!("Guardado en tu colección") } else { tr!("Quitado de guardados") }, "bookmark");
                out.push(FeedAction::Saved { id: item.id.clone(), saved: on });
            }
            CardAction::Share => self.open_share(item, cx),
            CardAction::Menu(at) => self.menu.open(&cx.ctx, at, item),
            CardAction::Dislike => {
                if let Some(s) = &cx.clients.storage {
                    s.dislike_video(&item.id);
                }
                cx.clients.api.dislike_video(&item.id, &item.author.uid);
                self.model.remove_video(&item.id);
                cx.toast(tr!("Eliminamos este video de tu feed"), "thumbs-down");
                out.push(FeedAction::Disliked(item.id.clone()));
            }
            CardAction::LiveGone => {
                if self.main {
                    self.model.remove_video(&item.id);
                }
                out.push(FeedAction::LiveGone(item.id.clone()));
            }
            CardAction::Skipped => self.step(true, "click", cx, out),
            CardAction::Finished => self.step(true, "auto", cx, out),
        }
        cx.ctx.request_repaint();
    }

    fn open_share(&mut self, item: &Item, cx: &AppCtx) {
        let title = if item.video.kind == VideoKind::Images { tr!("Compartir publicación") } else { tr!("Compartir video") };
        self.share.open(title, &share_link(item), Share::Video(Box::new(item.clone())), cx);
        self.shared.clone_from(&item.id);
        let me = me(cx);
        if item.video.kind != VideoKind::Live && !item.no_repost && !me.is_empty() {
            self.share.offer_repost(item.reposters.contains(&me), self.reposting.contains(&item.id));
        }
    }

    fn repost(&mut self, on: bool, cx: &AppCtx) {
        let id = self.shared.clone();
        self.model.set_reposted(&id, &me(cx), on);
        let h = crate::dev::hooks();
        if cfg!(test) || (h.testing && h.repost != id) {
            let done = lk_api::Event::RepostResult { item_id: id.clone(), reposted: on, ok: true, error: String::new() };
            let _ = cx.clients.sender().send(Event::Api(done));
            cx.ctx.request_repaint();
        } else {
            cx.clients.api.set_repost(&id, on);
        }
        self.reposting.push(id);
    }

    fn reposted(&mut self, id: &str, on: bool, ok: bool, error: &str, cx: &mut AppCtx) {
        let mine = self.reposting.iter().position(|i| i == id).map(|i| self.reposting.remove(i)).is_some();
        let now = on == ok;
        self.model.set_reposted(id, &me(cx), now);
        if !mine {
            return;
        }
        if self.shared == id && self.share.is_open() {
            self.share.offer_repost(now, false);
        }
        if !ok {
            cx.toast(if error.is_empty() { tr!("No se pudo repostear") } else { error }, "alert");
        } else {
            cx.toast(if on { tr!("Video reposteado") } else { tr!("Repost quitado") }, "repeat");
        }
    }

    fn picked(&mut self, a: MenuAction, cx: &mut AppCtx) {
        let Some(item) = self.item().cloned() else { return };
        match a {
            MenuAction::Share => self.open_share(&item, cx),
            MenuAction::CopyLink => cx.copy_text(&share_link(&item), tr!("Enlace copiado")),
            _ => {
                let Some(card) = self.card() else { return };
                match a {
                    MenuAction::Float => {
                        let video = card.floating(&item);
                        if !video.url.is_empty() {
                            cx.go(Go::Floating(Box::new(video)));
                        }
                    }
                    MenuAction::Captions => card.toggle_captions(&item, cx),
                    _ => card.download(&item, cx),
                }
            }
        }
    }

    fn near(&mut self, out: &mut Vec<FeedAction>) {
        let n = self.model.videos.len();
        if n == 0 {
            return;
        }
        let key = Some((self.current_id.clone(), n));
        if self.current + 3 >= n && self.model.has_more && !self.model.loading && self.asked_end != key {
            self.asked_end.clone_from(&key);
            out.push(FeedAction::NearEnd);
        }
        if self.current <= 1 && self.asked_start != key {
            self.asked_start = key;
            out.push(FeedAction::NearStart);
        }
    }

    fn loading_pill(&self, ui: &Ui, area: Rect, id: Id) {
        let show = anim::toggle(ui.ctx(), id.with("cargando"), self.model.loading && !self.model.videos.is_empty(), 180, Ease::Linear);
        if show <= 0.0 {
            return;
        }
        let t = theme();
        let mut p = ui.painter().clone();
        p.multiply_opacity(show);
        let g = text::galley(&p, tr!("Cargando más videos"), text::font(12.0, SemiBold), t.text_dim, 300.0, 1);
        let r = Rect::from_center_size(pos2(area.center().x, area.bottom() - 36.0), vec2(g.size().x + 54.0, 36.0));
        crate::paint::rect(&p, r, 18.0, t.surface_hi, Stroke::new(1.0, t.border));
        Spinner::new().size(16.0).stroke(2.0).paint(&p, pos2(r.left() + 22.0, r.center().y));
        text::put(&p, pos2(r.left() + 40.0, r.center().y), Align2::LEFT_CENTER, g);
    }

    pub fn dev(&mut self, act: &str, cx: &mut AppCtx) -> Option<u32> {
        let (name, arg) = act.split_once(':').unwrap_or((act, ""));
        let mut wait = 1500;
        match name {
            "next" | "prev" => self.step(name == "next", "auto", cx, &mut Vec::new()),
            "comments" => {
                self.open_comments(arg, cx);
                wait = 4000;
            }
            "close-comments" => self.close_comments(cx),
            "menu" => {
                let item = self.item()?.clone();
                self.menu.open(&cx.ctx, cx.ctx.content_rect().lerp_inside(vec2(0.45, 0.35)), &item);
            }
            "share" => self.picked(MenuAction::Share, cx),
            "float" => {
                self.picked(MenuAction::Float, cx);
                wait = 4000;
            }
            "captions" => self.picked(MenuAction::Captions, cx),
            "translate" => {
                let item = self.item()?.clone();
                self.card()?.toggle_translation(&item, cx);
                wait = 6000;
            }
            "photo" => {
                let item = self.item()?.clone();
                self.card()?.dev_photo(&item);
            }
            "speed" => cx.state.speed = arg.parse().ok()?,
            "quality" => {
                cx.settings.playback.quality = arg.parse().ok()?;
                wait = 5000;
            }
            "auto" => cx.settings.playback.auto_next = arg == "1",
            "state" => {
                let item = self.item()?.clone();
                let state = self.card()?.dev_state(&item, cx);
                println!("dev: videos {} actual {} cargando {} {state}", self.model.videos.len(), self.current, self.model.loading);
                wait = 100;
            }
            "suggest" => self.card()?.dev_suggest(arg),
            "live" => {
                let video = lk_model::Video { kind: VideoKind::Live, room: Some(Default::default()), ..Default::default() };
                let live = Item { id: "live_1".into(), desc: "prueba".into(), video, ..Default::default() };
                self.model.videos.insert(self.current + 1, live);
            }
            "volume" => cx.state.volume = arg.parse().ok()?,
            _ => return self.comments.as_mut()?.dev(act, cx),
        }
        cx.ctx.request_repaint();
        Some(wait)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use egui::{Context, Event as Input, RawInput};
    use lk_model::{Quality, Video};

    fn videos(ids: &[&str]) -> Vec<Item> {
        ids.iter().map(|id| Item { id: id.to_string(), ..Default::default() }).collect()
    }

    struct Bench {
        ctx: Context,
        cx: AppCtx,
        feed: VideoFeed,
        time: f64,
    }

    impl Bench {
        fn new(ids: &[&str]) -> Self {
            let ctx = Context::default();
            crate::install(&ctx);
            let cx = AppCtx::offline(&ctx);
            let mut b = Self { ctx, cx, feed: VideoFeed::default(), time: 1.0 };
            b.feed.model.append_videos(videos(ids), "", true);
            b.feed.active(true, &mut b.cx);
            b
        }

        fn frame(&mut self, events: Vec<Input>) -> Vec<FeedAction> {
            self.time += 1.0;
            let screen_rect = Some(Rect::from_min_size(egui::Pos2::ZERO, vec2(1000.0, 700.0)));
            let input = RawInput { time: Some(self.time), events, screen_rect, ..Default::default() };
            let mut out = Vec::new();
            self.ctx.clone().run_ui(input, |ui| out.extend(self.feed.show(ui, &mut self.cx))).drop_without_applying_deltas();
            out
        }

        fn key(&mut self, key: Key) -> Vec<FeedAction> {
            self.frame(vec![Input::Key { key, physical_key: None, pressed: true, repeat: false, modifiers: Default::default() }])
        }

        fn id(&self) -> &str {
            &self.feed.current_id
        }
    }

    #[test]
    fn no_me_gusta_solo_en_el_feed() {
        for main in [false, true] {
            let mut b = Bench::new(&["a"]);
            b.feed.main = main;
            b.feed.active(true, &mut b.cx);
            let screen_rect = Some(Rect::from_min_size(egui::Pos2::ZERO, vec2(1000.0, 700.0)));
            let input = RawInput { time: Some(2.0), screen_rect, ..Default::default() };
            let out = b.ctx.clone().run_ui(input, |ui| _ = b.feed.show(ui, &mut b.cx));
            let seen = |s: &str| out.shapes.iter().any(|x| matches!(&x.shape, egui::Shape::Text(t) if t.galley.job.text == s));
            assert!(seen("Descargar"));
            assert_eq!(seen("No me gusta"), main);
            out.drop_without_applying_deltas();
        }
    }

    #[test]
    fn repostear() {
        let mut b = Bench::new(&["a", "b"]);
        let texts = |b: &mut Bench, events: Vec<Input>| {
            b.time += 0.2;
            let screen_rect = Some(Rect::from_min_size(egui::Pos2::ZERO, vec2(1000.0, 700.0)));
            let input = RawInput { time: Some(b.time), events, screen_rect, ..Default::default() };
            let out = b.ctx.clone().run_ui(input, |ui| _ = b.feed.show(ui, &mut b.cx));
            let all: Vec<(String, egui::Pos2)> = out
                .shapes
                .iter()
                .filter_map(|x| match &x.shape {
                    egui::Shape::Text(t) => Some((t.galley.job.text.clone(), t.pos)),
                    _ => None,
                })
                .collect();
            out.drop_without_applying_deltas();
            all
        };
        let open = |b: &mut Bench| {
            let item = b.feed.item().unwrap().clone();
            b.feed.open_share(&item, &b.cx);
            texts(b, vec![]);
            texts(b, vec![])
        };
        let at = |l: &[(String, egui::Pos2)], s: &str| l.iter().find(|x| x.0 == s).map(|x| x.1);
        let shown = open(&mut b);
        assert!(at(&shown, "Copiar enlace").is_some() && at(&shown, "Repostear").is_none());

        b.cx.me = Some(lk_model::User { uid: "7".into(), sec_uid: "yo".into(), ..Default::default() });
        b.feed.model.videos[0].no_repost = true;
        assert!(at(&open(&mut b), "Repostear").is_none());
        b.feed.model.videos[0].no_repost = false;
        let pos = at(&open(&mut b), "Repostear").unwrap() + vec2(5.0, 5.0);
        let button = |pressed| Input::PointerButton { pos, button: egui::PointerButton::Primary, pressed, modifiers: Default::default() };
        let click = |b: &mut Bench| {
            texts(b, vec![Input::PointerMoved(pos)]);
            texts(b, vec![button(true)]);
            texts(b, vec![button(false)]);
            texts(b, vec![])
        };
        assert!(at(&click(&mut b), "Quitar repost").is_some());
        assert_eq!((b.feed.model.videos[0].reposters.as_slice(), b.feed.reposting.len()), (["yo".to_owned()].as_slice(), 1));
        assert!(at(&click(&mut b), "Quitar repost").is_some());
        assert_eq!(b.feed.reposting.len(), 1);

        let done = |reposted, ok| lk_api::Event::RepostResult { item_id: "a".into(), reposted, ok, error: String::new() };
        b.feed.event(&Event::Api(done(true, false)), &mut b.cx);
        assert_eq!(b.cx.toast.as_ref().unwrap().text, "No se pudo repostear");
        assert!(b.feed.model.videos[0].reposters.is_empty() && at(&texts(&mut b, vec![]), "Repostear").is_some());

        click(&mut b);
        b.feed.event(&Event::Api(done(true, true)), &mut b.cx);
        assert_eq!(b.cx.toast.as_ref().unwrap().text, "Video reposteado");
        click(&mut b);
        b.feed.event(&Event::Api(done(false, true)), &mut b.cx);
        assert_eq!(b.cx.toast.as_ref().unwrap().text, "Repost quitado");
        assert!(b.feed.model.videos[0].reposters.is_empty() && b.feed.reposting.is_empty());
    }

    #[test]
    fn sin_los_live_que_ya_estaban() {
        let mut b = Bench::new(&["a", "b", "c", "d"]);
        for i in [0, 2] {
            b.feed.model.videos[i].video.kind = VideoKind::Live;
        }
        b.feed.jump_to(1);
        b.cx.settings.playback.hide_lives = true;
        b.feed.active(true, &mut b.cx);
        assert_eq!(b.feed.model.videos.len(), 4);
        b.feed.main = true;
        b.feed.active(true, &mut b.cx);
        assert_eq!((b.feed.model.videos.len(), b.feed.current_id.as_str()), (2, "b"));
        b.feed.model.videos[0].video.kind = VideoKind::Live;
        b.feed.active(true, &mut b.cx);
        assert_eq!(b.feed.current_id, "d");
    }

    #[test]
    fn el_que_se_completa_despues_se_reproduce() {
        let mut b = Bench::new(&["a", "b"]);
        b.frame(vec![]);
        assert!(b.cx.media.report().is_empty());
        for id in ["a", "b"] {
            let q = |p| Quality { p, kbps: 900, hevc: false, url: format!("https://prueba.invalid/{id}_{p}.mp4") };
            let video = Video { qualities: vec![q(720), q(540)], play_url: q(540).url, ..Default::default() };
            b.feed.model.update_video(id, Item { id: id.into(), video, ..Default::default() });
        }
        b.frame(vec![]);
        assert_eq!(b.cx.media.report().len(), 2);
        let item = b.feed.item().unwrap().clone();
        assert!(b.feed.card().unwrap().floating(&item).url.starts_with("https://prueba.invalid/a_"));
    }

    #[test]
    fn se_queda_en_el_mismo_video_aunque_cambie_la_lista() {
        let mut b = Bench::new(&["a", "b", "c"]);
        b.feed.jump_to(1);
        b.frame(vec![]);
        b.feed.model.prepend_videos(videos(&["x", "y"]));
        b.frame(vec![]);
        assert_eq!((b.id(), b.feed.index()), ("b", 3));
        b.feed.model.remove_video("b");
        b.frame(vec![]);
        assert_eq!((b.id(), b.feed.index()), ("c", 3));
        b.feed.model.remove_video("c");
        b.frame(vec![]);
        assert_eq!((b.id(), b.feed.index()), ("a", 2));
    }

    #[test]
    fn se_piden_mas_una_sola_vez() {
        let mut b = Bench::new(&["a", "b", "c", "d", "e", "f"]);
        assert_eq!(b.frame(vec![]), [FeedAction::NearStart]);
        assert!(b.frame(vec![]).is_empty());
        for _ in 0..2 {
            assert!(!b.key(Key::J).contains(&FeedAction::NearEnd));
        }
        assert!(b.key(Key::ArrowDown).contains(&FeedAction::NearEnd));
        assert!(b.frame(vec![]).is_empty());
        b.feed.model.append_videos(videos(&["g"]), "", true);
        assert!(b.frame(vec![]).is_empty());
        assert!(b.key(Key::ArrowDown).contains(&FeedAction::NearEnd));
        b.feed.jump_to(6);
        b.frame(vec![]);
        assert_eq!(b.key(Key::PageDown), [FeedAction::NearEnd]);
        assert_eq!(b.id(), "g");
    }

    #[test]
    fn solo_viven_el_que_se_ve_y_sus_vecinos() {
        let mut b = Bench::new(&["a", "b", "c", "d", "e"]);
        b.feed.jump_to(2);
        b.frame(vec![]);
        let mut ids: Vec<&str> = b.feed.cards.iter().map(|c| c.id()).collect();
        ids.sort();
        assert_eq!(ids, ["b", "c", "d"]);
    }

    #[test]
    fn los_comentarios_siguen_al_video() {
        let mut b = Bench::new(&["a", "b", "c"]);
        b.frame(vec![]);
        b.feed.open_comments("", &b.cx);
        b.frame(vec![]);
        b.key(Key::ArrowDown);
        assert_eq!(b.feed.comments.as_ref().map(|c| c.video_id()), Some("b"));
        b.cx.typing = true;
        b.key(Key::Escape);
        assert!(b.feed.comments_open());
        b.cx.typing = false;
        b.key(Key::Escape);
        assert!(!b.feed.comments_open());
    }

    #[test]
    fn un_live_que_no_abre_se_quita_y_sigue_el_siguiente() {
        let mut b = Bench::new(&["a", "live", "b"]);
        b.feed.main = true;
        let live = &mut b.feed.model.videos[1];
        live.video.kind = VideoKind::Live;
        live.author.username = "ana".into();
        b.feed.jump_to(1);
        b.frame(vec![]);
        let result = Err("terminó".to_owned());
        let e = Event::Live(lk_live::Event::UserRoomReceived { username: "ana".into(), result });
        b.feed.event(&e, &mut b.cx);
        assert!(b.frame(vec![]).contains(&FeedAction::LiveGone("live".into())));
        b.frame(vec![]);
        assert_eq!(b.id(), "b");
    }

    #[test]
    fn uno_tapado_no_cuenta_como_visto_y_al_omitirlo_pasa_al_siguiente() {
        let mut b = Bench::new(&["a", "b", "c"]);
        b.feed.model.videos[0].video.mask = Some(lk_model::Mask::Sensitive);
        b.frame(vec![]);
        let state = |b: &mut Bench| {
            let item = b.feed.item().unwrap().clone();
            b.feed.card().unwrap().dev_state(&item, &b.cx)
        };
        assert!(state(&mut b).contains("tapado"));
        b.key(Key::Space);
        assert!(state(&mut b).contains("tapado"));
        let (item, mut out) = (b.feed.item().unwrap().clone(), Vec::new());
        b.feed.act(&item, CardAction::Skipped, &mut b.cx, &mut out);
        assert_eq!(b.id(), "b");
        b.feed.jump_to(0);
        b.cx.state.uncovered.insert("a".into());
        b.frame(vec![]);
        assert!(!state(&mut b).contains("tapado"));
    }
}
