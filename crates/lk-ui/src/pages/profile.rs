mod people;
pub(super) mod songs;
mod stickers;
mod subscription;

use super::explore::kit::{Part, Tiles, Viewer, button_width, columns, line, place, retry, retry_width, tabs, touch_text, underline};
use crate::anim;
use crate::app::{AppCtx, Go, Page};
use crate::clients::Event;
use crate::components::{Avatar, FollowButton, IconButton, LkButton, Spinner, VideoThumb, touch_as, turn, verified};
use crate::icons::Icon;
use crate::paint;
use crate::shared::{FeedAction, Share, SharePopup};
use crate::state::{BLOCKED, Story, format_count};
use crate::text::{self, Bold, Medium, Regular, SemiBold, Text};
use crate::theme::{argb, rgb, theme};
use egui::{Align, Align2, Color32, OpenUrl, Pos2, Rect, Stroke, Ui, Vec2, pos2, vec2};
use lk_api::Event as Api;
use lk_lang::tr;
use lk_live::Event as Live;
use lk_model::{LiveRoom, Profile};
use people::People;
use songs::Songs;
use stickers::Stickers;
use subscription::SubscriptionPopup;

const KINDS: [&str; 4] = ["posts", "reposts", "saved", "liked"];
const MUSIC: usize = 4;
const STICKERS: usize = 5;
fn tab_look(tab: usize) -> (&'static str, &'static str) {
    match tab {
        0 => (tr!("Videos"), "grid"),
        1 => (tr!("Reposts"), "repeat"),
        2 => (tr!("Guardados"), "bookmark"),
        3 => (tr!("Me gusta⟦pestaña con los videos que te gustaron⟧"), "heart"),
        MUSIC => (tr!("Música"), "music"),
        _ => (tr!("Stickers"), "sticker"),
    }
}

#[derive(Default)]
struct Source {
    list: Viewer,
    started: bool,
    error: String,
    cursor: String,
}

struct Person {
    turn: u64,
    username: String,
    nickname: String,
    avatar: String,
    profile: Option<Profile>,
    loading: bool,
    error: String,
    tab: usize,
    sources: [Source; 6],
    songs: Songs,
    stickers: Stickers,
    no_story: bool,
    live: Option<Box<LiveRoom>>,
    subscription: bool,
    plans: SubscriptionPopup,
    people: Option<People>,
    share: SharePopup,
    was_blocked: bool,
    follow_width: f32,
}

pub(crate) fn new(username: &str, nickname: &str, avatar: &str, cx: &mut AppCtx) -> Box<dyn Page> {
    let mut p = Person {
        username: username.into(),
        nickname: nickname.into(),
        avatar: avatar.into(),
        profile: None,
        loading: false,
        error: String::new(),
        tab: 0,
        turn: turn(),
        sources: Default::default(),
        songs: Songs::default(),
        stickers: Stickers::default(),
        no_story: false,
        live: None,
        subscription: false,
        plans: SubscriptionPopup::default(),
        people: None,
        share: SharePopup::default(),
        was_blocked: false,
        follow_width: 0.0,
    };
    p.sources.iter_mut().for_each(|s| s.list.reset());
    p.load(cx);
    Box::new(p)
}

fn flow(sizes: &[Vec2], width: f32, gap: f32) -> (Vec<Pos2>, f32) {
    let (mut x, mut y, mut tall) = (0.0, 0.0, 0.0f32);
    let mut out = Vec::with_capacity(sizes.len());
    for s in sizes {
        if x > 0.0 && s.x > 0.0 && x + s.x > width {
            (x, y, tall) = (0.0, y + tall + gap, 0.0);
        }
        out.push(pos2(x, y));
        if s.x > 0.0 {
            x += s.x + gap;
            tall = tall.max(s.y);
        }
    }
    (out, y + tall)
}

fn story_ring(ui: &Ui, center: Pos2, story: Story) {
    let (a, b) = match story {
        Story::None => return,
        Story::New => (rgb(0x0ff5b0), rgb(0x16a8ff)),
        Story::Seen => (theme().text_mute, theme().text_mute),
    };
    paint::ring(ui.painter(), center, 74.0, 3.5, a, b);
}

fn tiktok(ui: &Ui, username: &str) {
    ui.ctx().open_url(OpenUrl::new_tab(format!("https://www.tiktok.com/@{username}")));
}

impl Person {
    fn load(&mut self, cx: &AppCtx) {
        if self.username.is_empty() {
            return;
        }
        self.loading = true;
        self.error.clear();
        cx.clients.api.fetch_profile(&self.username);
    }

    fn is_blocked(&self, cx: &AppCtx) -> bool {
        self.profile.as_ref().is_some_and(|p| cx.state.relation_of(&p.user.uid, p.user.relation) == BLOCKED)
    }

    fn follow_block(&mut self, cx: &AppCtx) {
        let now = self.is_blocked(cx);
        if std::mem::replace(&mut self.was_blocked, now) == now {
            return;
        }
        for s in self.sources.iter_mut().filter(|s| !s.list.is_open()) {
            *s = Source::default();
            s.list.reset();
        }
        if !now {
            self.load_videos(self.tab, true, cx);
        }
    }

    fn load_videos(&mut self, tab: usize, reset: bool, cx: &AppCtx) {
        if self.is_blocked(cx) {
            return;
        }
        let Some(p) = self.profile.as_ref().filter(|p| !p.user.sec_uid.is_empty()) else { return };
        if tab == MUSIC {
            return self.songs.load(&p.user, cx);
        }
        if tab == STICKERS {
            return self.stickers.load(&p.user.sec_uid, cx);
        }
        let s = &mut self.sources[tab];
        if s.list.model().loading {
            return;
        }
        if reset {
            if s.list.is_open() {
                return;
            }
            s.list.reset();
            s.cursor = "0".into();
        }
        s.started = true;
        s.error.clear();
        s.list.model().loading = true;
        if KINDS[tab] == "reposts" {
            cx.clients.api.fetch_reposts(&p.user.uid, &p.user.sec_uid, &s.cursor);
        } else {
            cx.clients.api.fetch_user_videos(&p.user.sec_uid, &s.cursor, KINDS[tab]);
        }
    }

    fn is_closed(&self, profile: &Profile, cx: &AppCtx) -> bool {
        profile.private && !self.is_me(cx) && !matches!(cx.state.relation_of(&profile.user.uid, profile.user.relation), 1 | 2)
    }

    fn select(&mut self, tab: usize, cx: &AppCtx) {
        if self.tab == MUSIC && tab != MUSIC {
            self.songs.stop();
        }
        self.tab = tab;
        let started = match tab {
            MUSIC => self.songs.started,
            STICKERS => self.stickers.started,
            _ => self.sources[tab].started,
        };
        if !started {
            self.load_videos(tab, true, cx);
        }
    }

    fn tabs(&self, cx: &AppCtx) -> Vec<usize> {
        let artist = self.profile.as_ref().is_some_and(|p| p.artist);
        let stickers = !self.stickers.list.is_empty();
        let mine = self.is_me(cx);
        [(artist, MUSIC), (true, 0), (stickers, STICKERS), (true, 1), (mine, 2), (mine, 3)]
            .into_iter()
            .filter_map(|(on, tab)| on.then_some(tab))
            .collect()
    }

    fn is_me(&self, cx: &AppCtx) -> bool {
        cx.me.as_ref().is_some_and(|m| m.username == self.username)
    }

    fn nickname(&self) -> &str {
        match &self.profile {
            Some(p) if p.user.nickname.is_empty() => &p.user.username,
            Some(p) => &p.user.nickname,
            None => &self.nickname,
        }
    }

    fn avatar(&self) -> &str {
        self.profile.as_ref().map(|p| p.user.avatar.as_str()).filter(|a| !a.is_empty()).unwrap_or(&self.avatar)
    }

    fn story(&self, cx: &AppCtx) -> Story {
        let Some(p) = &self.profile else { return Story::None };
        match (cx.state.story_of(&p.user.uid), p.story) {
            (Story::None, 1) if !self.no_story => Story::New,
            (Story::None, 2) if !self.no_story => Story::Seen,
            (known, _) => known,
        }
    }

    fn open_story(&mut self, cx: &mut AppCtx) {
        if let Some(p) = &self.profile {
            cx.go(Go::Stories { uid: p.user.uid.clone(), username: self.username.clone(), from: cx.state.story_users.clone() });
        }
    }

    fn open_share(&mut self, cx: &AppCtx) {
        let mut user = self.profile.as_ref().map(|p| p.user.clone()).unwrap_or_default();
        user.username.clone_from(&self.username);
        user.nickname = self.nickname().into();
        if let Some(thumb) = self.profile.as_ref().map(|p| &p.avatar_thumb).filter(|a| !a.is_empty()) {
            user.avatar.clone_from(thumb);
        }
        let link = format!("https://www.tiktok.com/@{}", self.username);
        self.share.open(tr!("Compartir perfil"), &link, Share::Profile(Box::new(user)), cx);
    }

    fn open_people(&mut self, followers: bool, cx: &mut AppCtx) {
        if let Some(p) = &self.profile {
            self.people = Some(People::new(&p.user.sec_uid, followers, [p.following, p.followers], cx));
        }
    }

    fn header(&mut self, ui: &mut Ui, w: f32, cx: &mut AppCtx) -> f32 {
        let corner = ui.max_rect().min + vec2(8.0, 0.0);
        let mut y = corner.y + 40.0;
        let buttons = self.button_sizes(ui, cx);
        let (_, tall) = flow(&buttons, w - 160.0, 10.0);
        let row = Rect::from_min_size(pos2(corner.x, y), vec2(w, (self.name_height() + tall).max(132.0)));
        self.photo(ui, row.min + Vec2::splat(66.0), cx);
        self.names(ui, row.with_min_x(row.left() + 160.0), cx);
        y = row.bottom() + 28.0;
        y += self.numbers(ui, pos2(corner.x, y), w, cx) + 28.0;
        if let Some(h) = self.bio(ui, pos2(corner.x, y), w, cx) {
            y += h + 28.0;
        }
        if self.live.is_some() || self.subscription {
            self.tags(ui, pos2(corner.x, y), cx);
            y += 36.0 + 28.0;
        }
        let problem = self.trouble();
        if !problem.is_empty() {
            y += self.problem(ui, pos2(corner.x, y), w, &problem, cx) + 28.0;
        }
        let kinds = self.tabs(cx);
        let items: Vec<_> = kinds.iter().map(|k| tab_look(*k)).collect();
        let on = kinds.iter().position(|k| *k == self.tab).unwrap_or(0);
        ui.painter().rect_filled(Rect::from_min_size(pos2(corner.x, y + 43.0), vec2(w, 1.0)), 0.0, theme().border_soft);
        if let Some(i) = tabs(ui, pos2(corner.x, y), &items, on, w) {
            self.select(kinds[i], cx);
        }
        y + 44.0 + 14.0 - corner.y
    }

    fn photo(&mut self, ui: &mut Ui, c: Pos2, cx: &mut AppCtx) {
        let t = theme();
        let story = self.story(cx);
        story_ring(ui, c, story);
        Avatar::new(self.avatar()).size(132.0).border(1.0, t.border).paint(ui.painter(), c, cx);
        if self.profile.as_ref().is_some_and(|p| cx.state.story_loading == p.user.uid) {
            ui.painter().circle_filled(c, 66.0, argb(0x80000000));
            Spinner::new().size(32.0).paint(ui.painter(), c);
        }
        if self.avatar().is_empty() && story == Story::None {
            return;
        }
        let r = touch_as(ui, Rect::from_center_size(c, Vec2::splat(132.0)), "foto");
        r.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, tr!("Foto de perfil")));
        if r.clicked() && story != Story::None {
            self.open_story(cx);
        } else if (r.clicked() || r.secondary_clicked()) && !self.avatar().is_empty() {
            cx.go(Go::Image { url: self.avatar().into(), name: format!("{}_foto_de_perfil", self.username) });
        }
    }

    fn trouble(&self) -> String {
        match &self.profile {
            Some(p) if self.error.is_empty() && !self.loading && p.partial => {
                tr!("TikTok no entregó las cifras del perfil: %1", p.partial_reason)
            }
            _ => self.error.clone(),
        }
    }

    fn second_line(&self) -> f32 {
        if self.profile.as_ref().is_some_and(|p| p.private) { 22.0 } else { line(15.0) }
    }

    fn name_height(&self) -> f32 {
        line(28.0) + 10.0 + self.second_line() + 10.0 + 6.0
    }

    fn names(&mut self, ui: &mut Ui, area: Rect, cx: &mut AppCtx) {
        let t = theme();
        let private = self.profile.as_ref().is_some_and(|p| p.private);
        let second = self.second_line();
        let x = area.left();
        let (_, tall) = flow(&self.button_sizes(ui, cx), area.width(), 10.0);
        let mut y = area.center().y - (self.name_height() + tall) / 2.0;

        let name = if self.nickname().is_empty() { format!("@{}", self.username) } else { self.nickname().to_owned() };
        let at = pos2(x, y + line(28.0) / 2.0);
        let (r, touched) =
            touch_text(ui, "nombre", at, Align2::LEFT_CENTER, &name, text::font(28.0, Bold), [t.text, t.text_dim], area.width() - 40.0);
        if touched.clicked() {
            let s = if self.nickname().is_empty() { self.username.clone() } else { name };
            cx.copy_text(&s, tr!("Nombre copiado"));
        }
        if self.profile.as_ref().is_some_and(|p| p.user.verified) {
            verified(ui.painter(), pos2(r.right() + 19.0, at.y), 22.0);
        }
        if let Some(p) = &self.profile {
            let after = if p.user.verified { 42.0 } else { 12.0 };
            crate::credits::badge(ui, &p.user.uid, pos2(r.right() + after, at.y), true, cx);
        }
        y += line(28.0) + 10.0;

        let at = pos2(x, y + second / 2.0);
        let user = format!("@{}", self.username);
        let (r, touched) =
            touch_text(ui, "usuario", at, Align2::LEFT_CENTER, &user, text::font(15.0, Medium), [t.text_dim, t.text], area.width() - 140.0);
        if touched.clicked() {
            cx.copy_text(&self.username, tr!("Usuario copiado"));
        }
        let mut end = r.right();
        if self.profile.as_ref().is_some_and(|p| p.artist) {
            end = text::draw(
                ui.painter(),
                pos2(end + 10.0, at.y),
                Align2::LEFT_CENTER,
                &format!("· {}", tr!("Artista")),
                text::font(15.0, Medium),
                t.text_dim,
            )
            .right();
        }
        if private {
            let p = ui.painter();
            let g = text::galley(p, tr!("Cuenta privada"), text::font(11.0, SemiBold), t.text_dim, f32::INFINITY, 1);
            let pill = Rect::from_min_size(pos2(end + 10.0, at.y - 11.0), vec2(g.size().x + 17.0 + 16.0, 22.0));
            p.rect_filled(pill, 11.0, t.surface_hi);
            Icon::new("lock").size(12.0).stroke(2.4).color(t.text_dim).paint(p, pill.left_center() + vec2(14.0, 0.0));
            text::put(p, pill.left_center() + vec2(25.0, 0.0), Align2::LEFT_CENTER, g);
        }
        y += second + 10.0 + 6.0;
        self.buttons(ui, pos2(x, y), area.width(), cx);
    }

    fn button_sizes(&self, ui: &Ui, cx: &AppCtx) -> [Vec2; 4] {
        let me = self.is_me(cx);
        let user = self.profile.as_ref().map(|p| &p.user).filter(|u| !me && FollowButton::visible(u, cx));
        let first = match user {
            _ if me => vec2(button_width(ui, tr!("Editar perfil")), 44.0),
            Some(u) => vec2(self.follow_width.max(FollowButton::new(u).width(ui, cx)), 40.0),
            None => Vec2::ZERO,
        };
        let plain = |label| vec2(button_width(ui, label), 44.0);
        [first, plain(tr!("Abrir en TikTok")), plain(tr!("Compartir")), if me { Vec2::splat(44.0) } else { Vec2::ZERO }]
    }

    fn buttons(&mut self, ui: &mut Ui, at: Pos2, width: f32, cx: &mut AppCtx) {
        let t = theme();
        let me = self.is_me(cx);
        let sizes = self.button_sizes(ui, cx);
        let (places, _) = flow(&sizes, width, 10.0);
        let rect = |i: usize| Rect::from_min_size(at + places[i].to_vec2(), sizes[i]);
        let add = |ui: &mut Ui, i: usize, name: &str, b: LkButton| place(ui, name, rect(i), |ui| ui.add(b.width(sizes[i].x))).clicked();
        if me && add(ui, 0, "editar", LkButton::new(tr!("Editar perfil")).icon("pencil")) {
            cx.go(Go::Settings("profile".into()));
        }
        self.follow_width = 0.0;
        if let Some(user) = self.profile.as_ref().map(|p| &p.user).filter(|u| !me && FollowButton::visible(u, cx)) {
            let relation = cx.state.relation_of(&user.uid, user.relation);
            let r = place(ui, "seguir", rect(0), |ui| FollowButton::new(user).show(ui, cx));
            if r.is_some_and(|r| r.hovered()) && crate::state::AppState::is_following(relation) {
                let label = if relation == 3 { tr!("Cancelar") } else { tr!("Dejar de seguir") };
                self.follow_width = text::width(ui.painter(), label, text::font(14.0, SemiBold)) + 32.0;
                ui.ctx().request_repaint();
            }
        }
        if add(ui, 1, "tiktok", LkButton::new(tr!("Abrir en TikTok")).icon("external").secondary()) {
            tiktok(ui, &self.username);
        }
        if add(ui, 2, "compartir", LkButton::new(tr!("Compartir")).icon("share").secondary()) {
            self.open_share(cx);
        }
        if me {
            let r = rect(3);
            let b = IconButton::new("settings").size(44.0).color(t.text).fill(Color32::TRANSPARENT, t.surface_hover);
            let clicked = place(ui, "ajustes", r, |ui| ui.add(b)).clicked();
            paint::rect(ui.painter(), r, 22.0, Color32::TRANSPARENT, Stroke::new(1.0, t.border));
            if clicked {
                cx.go(Go::Settings("privacy".into()));
            }
        }
    }

    fn numbers(&mut self, ui: &mut Ui, at: Pos2, width: f32, cx: &mut AppCtx) -> f32 {
        let t = theme();
        let height = line(17.0);
        let values = self.profile.as_ref().map(|p| [p.following, p.followers, p.likes, p.videos]);
        let mut open = None;
        let labels = [tr!("Siguiendo⟦cifra del perfil⟧"), tr!("Seguidores"), tr!("Me gusta⟦cifra del perfil⟧"), tr!("Videos")];
        let shown = values.map(|v| v.map(|n| if n < 0 { "—".into() } else { format_count(n) }));
        let sizes: Vec<Vec2> = labels
            .iter()
            .enumerate()
            .map(|(i, label)| {
                let value = shown.as_ref().map_or(34.0, |s| text::width(ui.painter(), &s[i], text::font(17.0, Bold)));
                vec2(value + 6.0 + text::width(ui.painter(), label, text::font(14.0, Regular)), height)
            })
            .collect();
        let (places, tall) = flow(&sizes, width, 28.0);
        for (i, label) in labels.into_iter().enumerate() {
            let left = at.x + places[i].x;
            let top = at.y + places[i].y;
            let (mut x, y) = (left, top + height / 2.0);
            let p = ui.painter().clone();
            match &shown {
                Some(s) => {
                    x = text::draw(&p, pos2(x, y), Align2::LEFT_CENTER, &s[i], text::font(17.0, Bold), t.text).right() + 6.0;
                }
                None => {
                    let k = if self.loading {
                        anim::keep(ui.ctx());
                        let k = (ui.ctx().time() / 0.6 % 2.0) as f32;
                        1.0 - 0.6 * anim::Ease::InOutQuad.at(if k > 1.0 { 2.0 - k } else { k })
                    } else {
                        1.0
                    };
                    p.rect_filled(Rect::from_min_size(pos2(x, y - 9.0), vec2(34.0, 18.0)), 5.0, t.surface_hi.gamma_multiply(k));
                    x += 40.0;
                }
            }
            let g = text::galley(&p, label, text::font(14.0, Regular), t.text_dim, f32::INFINITY, 1);
            let word = Align2::LEFT_CENTER.anchor_size(pos2(x, y), g.size());
            if i < 2 && values.is_some() {
                let r = touch_as(ui, Rect::from_min_max(pos2(left, top), pos2(word.right(), top + height)), ("cifra", i));
                if r.hovered() {
                    text::draw(&p, pos2(x, y), Align2::LEFT_CENTER, label, text::font(14.0, Regular), t.text);
                    underline(ui, word, 14.0, t.text);
                } else {
                    text::put(&p, pos2(x, y), Align2::LEFT_CENTER, g);
                }
                if r.clicked() {
                    open = Some(i == 1);
                }
            } else {
                text::put(&p, pos2(x, y), Align2::LEFT_CENTER, g);
            }
        }
        if let Some(followers) = open {
            self.open_people(followers, cx);
        }
        tall
    }

    fn bio(&self, ui: &mut Ui, at: Pos2, w: f32, cx: &mut AppCtx) -> Option<f32> {
        let t = theme();
        let profile = self.profile.as_ref()?;
        let p = ui.painter().clone();
        let some = !profile.signature.is_empty();
        let words = if some { &profile.signature } else { tr!("Sin biografía.") };
        let text = Text::new(words).size(14.0).line_height(1.3).color(if some { t.text } else { t.text_mute });
        let mut g = text.layout(&p, w);
        let size = g.size();
        if some {
            let r = touch_as(ui, Rect::from_min_size(at, size), "biografía");
            if r.hovered() {
                g = text.color(t.text_dim).layout(&p, w);
            }
            if r.clicked() {
                cx.copy_text(&profile.signature, tr!("Descripción copiada"));
            }
        }
        text::put(&p, at - vec2(0.0, line(14.0) * 0.15), Align2::LEFT_TOP, g);
        let mut height = size.y;
        if !profile.bio_link.is_empty() {
            let link = &profile.bio_link;
            let shown = link.strip_prefix("https://").or(link.strip_prefix("http://")).unwrap_or(link);
            let y = at.y + height + 10.0 + line(14.0) / 2.0;
            Icon::new("link").size(14.0).color(t.accent).paint(&p, pos2(at.x + 7.0, y));
            let font = text::font(14.0, SemiBold);
            let (rect, r) =
                touch_text(ui, "enlace", pos2(at.x + 20.0, y), Align2::LEFT_CENTER, shown, font, [t.accent, t.accent_hover], w - 20.0);
            if r.hovered() {
                underline(ui, rect, 14.0, t.accent_hover);
            }
            if r.clicked() {
                let web = link.starts_with("https:") || link.starts_with("http:");
                ui.ctx().open_url(OpenUrl::new_tab(if web { link.clone() } else { format!("https://{link}") }));
            }
            height += 10.0 + line(14.0);
        }
        Some(height)
    }

    fn tags(&mut self, ui: &mut Ui, at: Pos2, cx: &mut AppCtx) {
        let t = theme();
        let mut x = at.x;
        for (on, label, icon) in [(self.live.is_some(), "LIVE", "tv"), (self.subscription, tr!("Suscripción"), "star")] {
            if !on {
                continue;
            }
            let g = text::galley(ui.painter(), label, text::font(14.0, SemiBold), t.text, f32::INFINITY, 1);
            let tag = Rect::from_min_size(pos2(x, at.y), vec2(g.size().x + 22.0 + 28.0, 36.0));
            let r = touch_as(ui, tag, label);
            let p = ui.painter();
            paint::rect(p, tag, 18.0, if r.hovered() { t.surface_hover } else { Color32::TRANSPARENT }, Stroke::new(1.0, t.border));
            Icon::new(icon).size(15.0).color(t.accent).paint(p, tag.left_center() + vec2(21.5, 0.0));
            text::put(p, tag.left_center() + vec2(36.0, 0.0), Align2::LEFT_CENTER, g);
            if r.clicked() {
                match &self.live {
                    Some(room) if icon == "tv" => cx.go(Go::LiveTab { room: room.clone(), focus: true }),
                    _ => self.open_plans(cx),
                }
            }
            x = tag.right() + 10.0;
        }
    }

    fn open_plans(&mut self, cx: &AppCtx) {
        if let Some(p) = &self.profile {
            self.plans.open(&p.user, cx);
        }
    }

    fn problem(&mut self, ui: &mut Ui, at: Pos2, w: f32, problem: &str, cx: &AppCtx) -> f32 {
        let t = theme();
        let p = ui.painter().clone();
        let button = retry_width(ui);
        let room = w - button - 68.0;
        let title = if self.profile.is_some() { tr!("Perfil cargado parcialmente") } else { tr!("No se pudo cargar el perfil") };
        let detail = Text::new(problem).size(12.0).color(t.text_mute).layout(&p, room);
        let text = line(14.0) + 2.0 + detail.size().y;
        let tall = text.max(44.0);
        let y = at.y + tall / 2.0;
        p.circle_filled(pos2(at.x + 20.0, y), 20.0, t.surface_hi);
        Icon::new("alert").size(20.0).color(t.accent).paint(&p, pos2(at.x + 20.0, y));
        let top = y - text / 2.0;
        let x = at.x + 54.0;
        let a = text::elide(&p, pos2(x, top), Align2::LEFT_TOP, title, text::font(14.0, SemiBold), t.text, room);
        let b = text::put(&p, pos2(x, top + line(14.0) + 2.0), Align2::LEFT_TOP, detail);
        if retry(ui, pos2(a.right().max(b.right()) + 14.0 + button / 2.0, y - 22.0)) {
            self.load(cx);
        }
        tall
    }

    fn blocked_card(&self, ui: &mut Ui, corner: Pos2, w: f32, cx: &AppCtx) -> f32 {
        let t = theme();
        let p = ui.painter().clone();
        let area = Rect::from_min_size(corner, vec2(w, 196.0));
        paint::rect(&p, area, 14.0, t.surface, Stroke::new(1.0, t.border_soft));
        let x = area.center().x;
        Icon::new("ban").size(28.0).color(t.text_mute).paint(&p, pos2(x, area.top() + 38.0));
        let line = |y: f32, s: &str, size: f32, weight, color| {
            let g = Text::new(s).size(size).weight(weight).color(color).align(Align::Center).lines(2).layout(&p, w - 48.0);
            p.galley(pos2(x, area.top() + y), g, color);
        };
        line(64.0, tr!("Has bloqueado a este usuario"), 15.0, SemiBold, t.text);
        line(90.0, tr!("Desbloquéalo para escribirle o ver sus videos"), 13.0, Regular, t.text_dim);
        let label = tr!("Desbloquear");
        let bw = (text::width(&p, label, text::font(14.0, SemiBold)) + 32.0).max(150.0);
        let b = Rect::from_min_size(pos2(x - bw / 2.0, area.bottom() - 58.0), vec2(bw, 40.0));
        let clicked = place(ui, "desbloquear", b, |ui| ui.add(LkButton::new(label).secondary().width(bw).min_size(bw, 40.0))).clicked();
        if let Some(uid) = self.profile.as_ref().map(|p| &p.user.uid).filter(|_| clicked) {
            if crate::dev::hooks().testing {
                println!("dev: no se manda: desbloquear");
            } else {
                cx.clients.api.set_user_blocked(uid, false);
            }
        }
        area.height()
    }

    fn footer(&mut self, ui: &mut Ui, w: f32, cx: &mut AppCtx) -> f32 {
        let t = theme();
        let corner = ui.max_rect().min + vec2(8.0, 14.0);
        if self.was_blocked {
            return 14.0 + self.blocked_card(ui, corner, w, cx) + 64.0;
        }
        let (mut loading, started, count, error) = if self.tab == MUSIC {
            let height = self.songs.show(ui, corner, w, usize::MAX, cx);
            if let Some(m) = self.songs.send.take() {
                self.share.open(tr!("Compartir sonido"), &crate::shared::sound::link(&m.id), Share::Music(Box::new(m)), cx);
            }
            if height > 0.0 {
                return 14.0 + height + 64.0;
            }
            (self.songs.loading, self.songs.started, 0, &self.songs.error)
        } else if self.tab == STICKERS {
            let height = self.stickers.show(ui, corner, w, cx);
            if height > 0.0 {
                return 14.0 + height + 64.0;
            }
            (self.stickers.loading, self.stickers.started, 0, &self.stickers.error)
        } else {
            let s = &self.sources[self.tab];
            (s.list.feed.model.loading, s.started, s.list.videos().len(), &s.error)
        };
        loading |= count == 0 && error.is_empty() && self.sources[self.tab].list.feed.model.has_more;
        if loading || self.profile.is_none() && self.loading {
            Spinner::new().size(28.0).paint(ui.painter(), corner + vec2(w / 2.0, 40.0));
            return 14.0 + 80.0 + 64.0;
        }
        let Some(profile) = self.profile.as_ref().filter(|_| started && count == 0) else { return 14.0 + 64.0 };
        let failed = !error.is_empty();
        let p = ui.painter().clone();
        let area = Rect::from_min_size(corner, vec2(w, 140.0));
        paint::rect(&p, area, 14.0, t.surface, Stroke::new(1.0, t.border_soft));
        let words = match self.tab {
            _ if failed => tr!("No se pudo cargar: %1", error),
            _ if self.is_closed(profile, cx) => tr!("Esta cuenta es privada").into(),
            0 => tr!("Este usuario aún no ha publicado videos").into(),
            1 => tr!("Este usuario no ha reposteado videos").into(),
            2 => tr!("No tienes videos guardados en tu cuenta").into(),
            STICKERS => String::new(),
            MUSIC => tr!("Este artista no tiene canciones disponibles").into(),
            _ => tr!("Todavía no te ha gustado ningún video").into(),
        };
        let g = Text::new(words).size(13.0).color(t.text_dim).align(Align::Center).layout(&p, w - 48.0);
        let high = g.size().y;
        let mut y = area.center().y - (26.0 + 10.0 + high + if failed { 54.0 } else { 0.0 }) / 2.0;
        let icon = if failed {
            "alert"
        } else if self.is_closed(profile, cx) {
            "lock"
        } else {
            tab_look(self.tab).1
        };
        Icon::new(icon).size(26.0).color(if failed { t.accent } else { t.text_mute }).paint(&p, pos2(area.center().x, y + 13.0));
        y += 36.0;
        p.galley(pos2(area.center().x, y), g, t.text);
        if failed && retry(ui, pos2(area.center().x, y + high + 10.0)) {
            self.load_videos(self.tab, true, cx);
        }
        14.0 + 140.0 + 64.0
    }
}

impl Page for Person {
    fn title(&self) -> Option<(String, String)> {
        let p = self.profile.as_ref()?;
        let name = if p.user.nickname.is_empty() { format!("@{}", p.user.username) } else { p.user.nickname.clone() };
        Some((name, if p.avatar_thumb.is_empty() { p.user.avatar.clone() } else { p.avatar_thumb.clone() }))
    }

    fn active(&mut self, on: bool, cx: &mut AppCtx) {
        self.sources.iter_mut().for_each(|s| s.list.active(on, cx));
        if !on {
            self.songs.stop();
        }
    }

    fn event(&mut self, e: &Event, cx: &mut AppCtx) {
        self.sources.iter_mut().for_each(|s| s.list.feed.event(e, cx));
        self.share.event(e, cx);
        self.plans.event(e);
        self.songs.event(e, cx);
        self.stickers.event(e, cx);
        if let Some(p) = &mut self.people {
            p.event(e, cx);
        }
        let id = self.profile.as_ref().map(|p| (p.user.uid.clone(), p.user.sec_uid.clone())).unwrap_or_default();
        let kind_of =
            |sec_uid: &str, kind: &str| (!id.1.is_empty() && *sec_uid == id.1).then(|| KINDS.iter().position(|k| *k == kind)).flatten();
        match e {
            Event::Recovered if !self.loading && (!self.error.is_empty() || self.profile.as_ref().is_some_and(|p| p.partial)) => {
                self.load(cx)
            }
            Event::Recovered if self.tab == MUSIC && !self.songs.error.is_empty() => self.load_videos(MUSIC, true, cx),
            Event::Recovered if self.sources.get(self.tab).is_some_and(|s| !s.error.is_empty()) => self.load_videos(self.tab, false, cx),
            Event::Api(Api::ProfileReceived { username, profile })
                if *username == self.username && (self.loading || self.profile.is_none()) =>
            {
                self.loading = false;
                self.error.clear();
                self.profile = Some(profile.clone());
                self.was_blocked = self.is_blocked(cx);
                self.load_videos(self.tab, true, cx);
                if !self.was_blocked {
                    self.stickers.load(&profile.user.sec_uid, cx);
                }
                if !profile.partial {
                    cx.clients.live.fetch_user_room(&self.username);
                    cx.clients.live.fetch_creator(&profile.user.uid, &profile.user.sec_uid);
                }
            }
            Event::Api(Api::ProfileError { username, message }) if *username == self.username => {
                self.loading = false;
                self.error.clone_from(message);
            }
            Event::Api(Api::UserVideosReceived { sec_uid, kind, items, next_cursor, has_more }) => {
                let Some(tab) = kind_of(sec_uid, kind).filter(|t| self.sources[*t].list.feed.model.loading) else { return };
                let s = &mut self.sources[tab];
                let from = std::mem::replace(&mut s.cursor, next_cursor.clone());
                let mut items = items.clone();
                if tab > 0 {
                    items.iter_mut().for_each(|v| v.pinned = false);
                }
                s.list.page(items, &from, next_cursor, *has_more);
            }
            Event::Api(Api::UserVideosError { sec_uid, kind, message }) => {
                let Some(tab) = kind_of(sec_uid, kind).filter(|t| self.sources[*t].list.feed.model.loading) else { return };
                let s = &mut self.sources[tab];
                s.list.model().loading = false;
                s.error.clone_from(message);
            }
            Event::Api(Api::StoriesKnown(found)) => {
                if let Some(ids) = found.get(&id.0) {
                    self.no_story = ids.is_empty();
                }
            }
            Event::Live(Live::UserRoomReceived { username, result }) if *username == self.username => {
                self.live = result.as_ref().ok().filter(|r| !r.id.is_empty()).cloned();
            }
            Event::Live(Live::CreatorReceived { uid, subscription }) if *uid == id.0 => self.subscription = *subscription,
            _ => {}
        }
    }

    fn ui(&mut self, ui: &mut Ui, cx: &mut AppCtx) {
        self.follow_block(cx);
        let tab = self.tab;
        self.sources[tab].list.begin(ui);
        if self.sources[tab].list.is_open() {
            if self.sources[tab].list.show(ui, cx).contains(&FeedAction::NearEnd) {
                self.load_videos(tab, false, cx);
            }
            return;
        }
        let page = ui.max_rect();
        let inner = (page.width() - 64.0).min(880.0);
        let width = inner + 16.0;
        let (n, cell) = columns(width, 200.0, 2);
        let size = vec2(cell, ((cell - 16.0) * 4.0 / 3.0).round() + if tab == 0 { 52.0 } else { 78.0 });
        let count = self.sources[tab].list.videos().len();
        let mut open = None;
        let left = ((page.width() - width) / 2.0).round();
        let out = Tiles::new("perfil", count, n, size).of(self.turn, tab).area(left, width).show(ui, |ui, part| match part {
            Part::Header => self.header(ui, inner, cx),
            Part::Footer => self.footer(ui, inner, cx),
            Part::Cell(i) => {
                if VideoThumb::new(&self.sources[tab].list.videos()[i]).aspect(4.0 / 3.0).author(tab != 0).show(ui, cx).response.clicked() {
                    open = Some(i);
                }
                0.0
            }
        });
        let s = &self.sources[tab];
        if tab == self.tab && out.wants(600.0, &s.list.feed.model, &s.error) {
            self.load_videos(tab, false, cx);
        }
        if let Some(i) = open {
            self.sources[tab].list.open(i, cx);
        }
        self.share.show(ui.ctx(), cx);
        self.stickers.popups(ui.ctx(), cx);
        if let Some(p) = &self.profile {
            self.plans.show(ui.ctx(), &p.user, cx);
        }
        if let Some(mut p) = self.people.take()
            && p.show(ui, page, cx)
        {
            self.people = Some(p);
        }
    }

    fn dev(&mut self, act: &str, cx: &mut AppCtx) -> Option<u32> {
        let (name, arg) = act.split_once(':').unwrap_or((act, ""));
        let n = arg.parse::<usize>().unwrap_or(0);
        match name {
            "t" => self.select(n.min(3), cx),
            "music" => self.select(MUSIC, cx),
            "song" => self.songs.toggle(n, cx),
            "songs" => self.songs.dev(),
            "stickers" => self.select(STICKERS, cx),
            "sticker" => self.stickers.pick(n, Pos2::new(500.0, 400.0), &cx.ctx),
            "people" => self.open_people(false, cx),
            "followers" => self.open_people(true, cx),
            "open" | "photo" => self.sources[self.tab].list.open(n, cx),
            "back" => {
                self.people = None;
                self.sources[self.tab].list.close(cx);
            }
            "share" => self.open_share(cx),
            "sub" => self.open_plans(cx),
            "story" => self.open_story(cx),
            "count" => {
                let lists: Vec<_> = self.sources.iter().map(|s| (s.list.videos().len(), s.list.feed.model.has_more)).collect();
                println!(
                    "dev: {lists:?}, en vivo {}, suscripción {}, historia {:?}",
                    self.live.is_some(),
                    self.subscription,
                    self.story(cx)
                );
            }
            _ => return None,
        }
        Some(4500)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use lk_model::{Item, User};

    fn words(p: &mut Box<dyn Page>, cx: &mut AppCtx, time: f64) -> Vec<String> {
        let ctx = cx.ctx.clone();
        let input = egui::RawInput {
            time: Some(time),
            screen_rect: Some(Rect::from_min_size(egui::Pos2::ZERO, vec2(1100.0, 900.0))),
            ..Default::default()
        };
        let out = ctx.run_ui(input, |ui| p.ui(ui, cx));
        let list = out
            .shapes
            .iter()
            .filter_map(|s| if let egui::Shape::Text(t) = &s.shape { Some(t.galley.job.text.clone()) } else { None })
            .collect();
        out.drop_without_applying_deltas();
        list
    }

    fn setup() -> (AppCtx, Box<dyn Page>) {
        let ctx = egui::Context::default();
        crate::install(&ctx);
        let mut cx = AppCtx::offline(&ctx);
        let p = new("ana", "Ana", "", &mut cx);
        (cx, p)
    }

    fn received(profile: Profile) -> Event {
        Event::Api(Api::ProfileReceived { username: "ana".into(), profile })
    }

    fn ana() -> User {
        User { uid: "7".into(), sec_uid: "s7".into(), username: "ana".into(), nickname: "Ana".into(), ..Default::default() }
    }

    fn has(list: &[String], s: &str) -> bool {
        list.iter().any(|w| w == s)
    }

    #[test]
    fn se_dice_si_esta_bloqueado() {
        let (mut cx, mut p) = setup();
        let blocked = User { relation: BLOCKED, ..ana() };
        p.event(&received(Profile { user: blocked, ..Default::default() }), &mut cx);
        let seen = words(&mut p, &mut cx, 1.0);
        assert!(has(&seen, "Has bloqueado a este usuario") && has(&seen, "Desbloquear"), "{seen:?}");
        cx.state.set_relation("7", 0);
        let seen = words(&mut p, &mut cx, 2.0);
        assert!(!has(&seen, "Has bloqueado a este usuario"), "{seen:?}");
        p.event(&Event::Api(Api::UserVideosError { sec_uid: "s7".into(), kind: "posts".into(), message: "se pidieron".into() }), &mut cx);
        assert!(words(&mut p, &mut cx, 3.0).iter().any(|w| w.contains("se pidieron")));
    }

    #[test]
    fn de_lo_que_se_sabe_al_perfil_entero() {
        let (mut cx, mut p) = setup();
        let first = words(&mut p, &mut cx, 1.0);
        assert!(has(&first, "Ana") && has(&first, "@ana") && !has(&first, "Seguir"));
        assert!(p.title().is_none());
        p.event(
            &received(Profile { user: ana(), private: true, followers: 1500, bio_link: "https://a.com/x".into(), ..Default::default() }),
            &mut cx,
        );
        let e = |items: Vec<Item>| {
            Event::Api(Api::UserVideosReceived {
                sec_uid: "s7".into(),
                kind: "posts".into(),
                items,
                next_cursor: "1".into(),
                has_more: false,
            })
        };
        p.event(&e(vec![]), &mut cx);
        let then = words(&mut p, &mut cx, 2.0);
        for s in ["1.5K", "Cuenta privada", "Seguir", "Sin biografía.", "a.com/x", "Esta cuenta es privada", "Reposts"] {
            assert!(has(&then, s), "{s}: {then:?}");
        }
        assert!(!has(&then, "Guardados"));
        p.event(&e(vec![Item::default()]), &mut cx);
        assert!(has(&words(&mut p, &mut cx, 3.0), "Esta cuenta es privada"));
        assert_eq!(p.title().unwrap().0, "Ana");
    }

    #[test]
    fn una_pagina_vacia_no_es_el_final() {
        let (mut cx, mut p) = setup();
        p.event(&received(Profile { user: ana(), ..Default::default() }), &mut cx);
        let page = |ids: &[&str], next: &str| {
            let items = ids.iter().map(|id| Item { id: id.to_string(), desc: format!("video {id}"), ..Default::default() }).collect();
            let (sec_uid, kind, next_cursor) = ("s7".into(), "posts".into(), next.into());
            Event::Api(Api::UserVideosReceived { sec_uid, kind, items, next_cursor, has_more: true })
        };
        p.event(&page(&[], "16"), &mut cx);
        let list = words(&mut p, &mut cx, 1.0);
        assert!(!has(&list, "Este usuario aún no ha publicado videos"), "{list:?}");
        p.event(&page(&["1", "1"], "32"), &mut cx);
        let list = words(&mut p, &mut cx, 2.0);
        assert_eq!(list.iter().filter(|w| *w == "video 1").count(), 1);
        p.event(&received(Profile { user: ana(), ..Default::default() }), &mut cx);
        assert!(has(&words(&mut p, &mut cx, 3.0), "video 1"));
    }

    #[test]
    fn la_musica_solo_en_los_artistas() {
        let (mut cx, mut p) = setup();
        p.event(&received(Profile { user: ana(), artist: true, ..Default::default() }), &mut cx);
        let list = words(&mut p, &mut cx, 1.0);
        assert!(has(&list, "· Artista") && has(&list, "Música") && !has(&list, "Se usa en 12.3K videos"));
        p.dev("music", &mut cx);
        let music = lk_model::Music { id: "1".into(), title: "Una".into(), video_count: 12_345, duration: 187, ..Default::default() };
        let songs = vec![lk_model::Song { music, saved: false }];
        p.event(&Event::Api(Api::ArtistMusicReceived { uid: "7".into(), songs, error: String::new() }), &mut cx);
        let list = words(&mut p, &mut cx, 2.0);
        for s in ["Una", "Se usa en 12.3K videos", "03:07"] {
            assert!(has(&list, s), "{s}: {list:?}");
        }
        p.event(&Event::Api(Api::ArtistMusicReceived { uid: "7".into(), songs: vec![], error: "límite".into() }), &mut cx);
        assert!(has(&words(&mut p, &mut cx, 3.0), "No se pudo cargar: límite"));
    }

    #[test]
    fn el_propio_a_medias() {
        let (mut cx, mut p) = setup();
        cx.me = Some(ana());
        let partial = Profile {
            user: ana(),
            partial: true,
            partial_reason: "vacío".into(),
            followers: -1,
            following: -1,
            likes: -1,
            videos: -1,
            ..Default::default()
        };
        p.event(&received(partial), &mut cx);
        let list = words(&mut p, &mut cx, 1.0);
        for s in ["Editar perfil", "Guardados", "Me gusta", "Perfil cargado parcialmente", "Reintentar"] {
            assert!(has(&list, s), "{s}: {list:?}");
        }
        assert_eq!(list.iter().filter(|w| *w == "—").count(), 4);
    }
}
