use super::kit::Canvas;
use super::model::or;
use super::row::Act;
use crate::app::{AppCtx, Go};
use crate::components::{Avatar, Spinner, verified};
use crate::decode::Fit;
use crate::icons::{Icon, paint_photos};
use crate::images::{Img, WEB_IMAGE};
use crate::links::{self, Found, Target};
use crate::paint;
use crate::state::{format_count, format_time};
use crate::text::{self, Bold, Regular, SemiBold};
use crate::theme::{argb, rgb, theme};
use egui::{Align2, Color32, Pos2, Rect, Stroke, Vec2, pos2, vec2};
use lk_lang::tr;
use lk_model::{Item, LiveRoom, Music, Profile, User, VideoKind};
use parking_lot::Mutex;
use regex::Regex;
use std::collections::HashMap;
use std::sync::{Arc, LazyLock};
use std::time::{Duration, Instant};
use tokio::sync::Semaphore;
use url::Url;

const LIVE_FRESH: Duration = Duration::from_secs(90);
const RETRY: Duration = Duration::from_secs(60);
const MOST: usize = 200;

#[derive(Clone, Debug, PartialEq)]
enum Want {
    User(String),
    Live(String),
    Video(String),
    Music(String, String),
    Group(String),
    Search(String),
    Short,
    TikTok,
    Page,
}

#[derive(Clone, Debug)]
enum Got {
    User(Box<Profile>, bool),
    Live(Box<User>, Option<Box<LiveRoom>>),
    Video(Box<Item>),
    Music(Box<Music>),
    Page(Arc<Page>),
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Page {
    site: String,
    title: String,
    text: String,
    image: String,
    square: bool,
}

#[derive(Clone)]
struct Entry {
    want: Want,
    got: Option<Got>,
    busy: bool,
    at: Option<Instant>,
    asked: bool,
}

#[derive(Clone)]
pub struct Previews {
    all: Arc<Mutex<HashMap<String, Entry>>>,
    turn: Arc<Semaphore>,
}

impl Default for Previews {
    fn default() -> Self {
        Self { all: Arc::default(), turn: Arc::new(Semaphore::new(3)) }
    }
}

pub fn pick(found: &[Found]) -> Option<&str> {
    let ours = |f: &&Found| Url::parse(&f.url).is_ok_and(|u| links::is_tiktok(&u));
    found.iter().find(ours).or(found.first()).map(|f| f.url.as_str())
}

fn want(url: &Url) -> Want {
    match links::read(url) {
        Some(t) => from_target(t),
        None if links::is_short(url) => Want::Short,
        None if links::is_tiktok(url) => Want::TikTok,
        None => Want::Page,
    }
}

fn from_target(t: Target) -> Want {
    match t {
        Target::Profile(name) => Want::User(name),
        Target::Live(name) => Want::Live(name),
        Target::Video { id, .. } => Want::Video(id),
        Target::Music { id, title } => Want::Music(id, title),
        Target::Group(g) => Want::Group(g.name),
        Target::Search(q) => Want::Search(q),
        Target::Web(_) => Want::TikTok,
    }
}

fn known(url: &Url) -> bool {
    const SITES: [&str; 44] = [
        "youtube.com",
        "youtu.be",
        "instagram.com",
        "facebook.com",
        "fb.watch",
        "threads.net",
        "threads.com",
        "x.com",
        "twitter.com",
        "t.co",
        "reddit.com",
        "redd.it",
        "pinterest.com",
        "pin.it",
        "snapchat.com",
        "bsky.app",
        "tumblr.com",
        "discord.com",
        "discord.gg",
        "telegram.org",
        "t.me",
        "whatsapp.com",
        "twitch.tv",
        "kick.com",
        "vimeo.com",
        "dailymotion.com",
        "netflix.com",
        "spotify.com",
        "spotify.link",
        "soundcloud.com",
        "deezer.com",
        "apple.com",
        "steampowered.com",
        "steamcommunity.com",
        "epicgames.com",
        "roblox.com",
        "minecraft.net",
        "github.com",
        "wikipedia.org",
        "imdb.com",
        "tenor.com",
        "giphy.com",
        "imgur.com",
        "microsoft.com",
    ];
    let host = url.host_str().unwrap_or("");
    SITES.iter().any(|s| host.strip_suffix(s).is_some_and(|sub| sub.is_empty() || sub.ends_with('.')))
}

fn host(url: &str) -> String {
    Url::parse(url).ok().and_then(|u| Some(u.host_str()?.trim_start_matches("www.").to_owned())).unwrap_or_default()
}

impl Previews {
    pub fn ask(&self, url: &str) {
        if let Some(e) = self.all.lock().get_mut(url) {
            (e.asked, e.at) = (true, None);
        }
    }

    pub fn retry(&self) {
        self.all.lock().values_mut().filter(|e| e.got.is_none()).for_each(|e| e.at = None);
    }

    fn get(&self, url: &str, mine: bool, ready: bool, cx: &AppCtx) -> Option<(Entry, bool)> {
        let parsed = Url::parse(url).ok()?;
        let mut all = self.all.lock();
        if !all.contains_key(url) {
            if all.len() >= MOST {
                let mut ages: Vec<_> = all.values().map(|e| e.at).collect();
                ages.sort();
                let half = ages[MOST / 2];
                all.retain(|_, e| e.busy || e.at > half);
            }
            all.insert(url.into(), Entry { want: want(&parsed), got: None, busy: false, at: None, asked: false });
        }
        let e = all.get_mut(url)?;
        let waits = e.want == Want::Page && !mine && !e.asked && !known(&parsed);
        let nothing =
            matches!(e.want, Want::Group(_) | Want::Search(_) | Want::TikTok) || e.want == Want::Page && !lk_net::outside::allowed(&parsed);
        let old = e.at.is_none_or(|at| match &e.got {
            None => at.elapsed() > RETRY,
            Some(Got::Live(..) | Got::User(..)) => at.elapsed() > LIVE_FRESH,
            Some(_) => false,
        });
        if ready && old && !e.busy && !waits && !nothing && cx.clients.online() {
            (e.busy, e.at) = (true, Some(Instant::now()));
            self.load(url.to_owned(), e.want.clone(), mine || e.asked, cx);
        }
        Some((e.clone(), waits))
    }

    fn load(&self, url: String, want: Want, anywhere: bool, cx: &AppCtx) {
        let (api, live, wake) = (cx.clients.api.clone(), cx.clients.live.clone(), cx.clients.wake.clone());
        let (all, turn) = (self.all.clone(), self.turn.clone());
        lk_net::rt().spawn(async move {
            let _turn = turn.acquire().await;
            let mut want = want;
            if want == Want::Short
                && let Ok(u) = Url::parse(&url)
            {
                want = match links::follow(u).await {
                    Target::Web(_) => Want::Short,
                    t => from_target(t),
                };
            }
            let got = match &want {
                Want::User(name) => {
                    let (user, room) = tokio::join!(api.profile(name), live.user_room(name));
                    user.map(|u| Got::User(u.into(), matches!(room, Ok(Some(_)))))
                }
                Want::Live(name) => match live.user_room(name).await {
                    Ok(Some(room)) => Ok(Got::Live(room.owner.clone().into(), Some(room.into()))),
                    Ok(None) => api.profile(name).await.map(|p| Got::Live(p.user.into(), None)),
                    Err(e) => Err(e),
                },
                Want::Video(id) => api.item(id).await.map(|i| Got::Video(i.into())),
                Want::Music(id, _) => api.music(id).await.map(|m| Got::Music(m.into())),
                Want::Page => page(&url, anywhere).await.map(|p| Got::Page(p.into())),
                _ => Err(String::new()),
            };
            if let Some(e) = all.lock().get_mut(&url) {
                e.busy = false;
                e.want = want;
                match got {
                    Ok(got) => e.got = Some(got),
                    Err(e) => log::debug!("vista previa: {e}"),
                }
            }
            wake();
        });
    }

    #[allow(clippy::too_many_arguments)]
    pub fn show(&self, c: &mut Canvas, min: Pos2, url: &str, mine: bool, ready: bool, cx: &AppCtx, acts: &mut Vec<Act>) -> Vec2 {
        let Some((e, waits)) = self.get(url, mine, ready && c.live, cx) else { return Vec2::ZERO };
        let open = || Act::Link(url.to_owned());
        match (&e.want, &e.got) {
            (Want::User(name), got) => {
                let (p, on) = match got {
                    Some(Got::User(p, on)) => (Some(&**p), *on),
                    _ => (None, false),
                };
                if user(c, min, name, p, on, e.busy, cx) {
                    acts.push(if on { Act::Go(Go::LiveUser(name.clone())) } else { open() });
                }
                USER + FRAME
            }
            (Want::Live(name), got) => {
                let (u, room) = match got {
                    Some(Got::Live(u, room)) => (Some(&**u), room.as_deref()),
                    _ => (None, None),
                };
                if live(c, min, name, u, room, e.busy, cx) {
                    acts.push(if u.is_some() && room.is_none() { Act::Go(Go::profile(name, "", "")) } else { open() });
                }
                TALL + FRAME
            }
            (Want::Video(_), got) => {
                let item = if let Some(Got::Video(i)) = got { Some(&**i) } else { None };
                if video(c, min, item, e.busy, cx) {
                    acts.push(open());
                }
                TALL + FRAME
            }
            (Want::Music(_, title), got) => {
                let m = if let Some(Got::Music(m)) = got { Some(&**m) } else { None };
                let title = or(m.map_or("", |m| &m.title), title);
                if music(c, min, or(title, tr!("Sonido")), m, e.busy, cx) {
                    acts.push(open());
                }
                WIDE + FRAME
            }
            (Want::Group(name), _) => small_ours(c, min, "users", or(name, tr!("Grupo")), tr!("Abrir el grupo"), false, open, acts),
            (Want::Search(q), _) => small_ours(c, min, "search", q, tr!("Buscar en TikTok"), false, open, acts),
            (Want::Short | Want::TikTok, _) => small_ours(c, min, "play", "TikTok", tr!("Abrir"), e.busy, open, acts),
            (Want::Page, Some(Got::Page(p))) => {
                let (size, hit) = web(c, min, p, cx);
                if hit {
                    acts.push(open());
                }
                size
            }
            (Want::Page, _) => {
                if !c.live {
                    return SMALL;
                }
                let r = Rect::from_min_size(min, SMALL);
                let hit = plate(c, r);
                let sub = if waits { tr!("Cargar vista previa") } else { tr!("Abrir en el navegador") };
                line(c, r, "globe", &host(url), sub, theme().text, theme().text_mute, e.busy);
                if hit {
                    acts.push(if waits { Act::Preview(url.to_owned()) } else { open() });
                }
                SMALL
            }
        }
    }
}

const CYAN: Color32 = Color32::from_rgb(0x25, 0xf4, 0xee);
const PINK: Color32 = Color32::from_rgb(0xfe, 0x2c, 0x55);
const NIGHT: Color32 = Color32::from_rgb(0x12, 0x12, 0x14);
const FAINT: Color32 = Color32::from_rgb(0xb4, 0xb4, 0xba);
const FRAME: Vec2 = vec2(4.0, 4.0);
const USER: Vec2 = vec2(272.0, 222.0);
const TALL: Vec2 = vec2(228.0, 320.0);
const WIDE: Vec2 = vec2(288.0, 84.0);
const SMALL: Vec2 = vec2(272.0, 60.0);

fn stage(c: &Canvas, min: Pos2, size: Vec2, radius: f32) -> (Rect, bool, bool) {
    let r = Rect::from_min_size(min + FRAME / 2.0, size);
    let hit = c.touch(r, "vista previa");
    let hot = hit.as_ref().is_some_and(|h| h.hovered());
    let off = vec2(2.0, 2.0);
    c.p.rect_filled(r.translate(-off), radius, CYAN);
    c.p.rect_filled(r.translate(off), radius, PINK);
    c.p.rect_filled(r, radius, NIGHT);
    (r, hit.is_some_and(|h| h.clicked()), hot)
}

fn haze(c: &Canvas, r: Rect, radius: f32, url: &str, cx: &AppCtx) {
    if let Img::Ready(i) = cx.images.get(url, Fit::Width(12)) {
        paint::image(&c.p, r, radius, i.texture.id(), i.texture.size_vec2(), Color32::WHITE);
        c.p.rect_filled(r, radius, argb(0x59000000));
    }
}

fn button(c: &Canvas, r: Rect, label: &str, live: bool, hot: bool) {
    let t = theme();
    let fill = match (live, hot) {
        (true, false) => t.like,
        (true, true) => crate::anim::mix(t.like, Color32::WHITE, 0.12),
        (false, false) => t.accent,
        (false, true) => t.accent_hover,
    };
    c.p.rect_filled(r, r.height() / 2.0, fill);
    c.elide(r.center(), Align2::CENTER_CENTER, label, 13.0, Bold, Color32::WHITE, r.width() - 16.0);
}

fn on_air(c: &Canvas, center: Pos2) {
    let w = text::width(&c.p, tr!("EN VIVO"), text::font(10.0, Bold)) + 14.0;
    let b = Rect::from_center_size(center, vec2(w, 19.0));
    c.p.rect_filled(b.expand(2.0), 7.0, NIGHT);
    c.p.rect_filled(b, 5.0, theme().like);
    c.text(b.center(), Align2::CENTER_CENTER, tr!("EN VIVO"), 10.0, Bold, Color32::WHITE);
}

fn glass(c: &Canvas, at: Pos2, icon: &str, s: &str) {
    let w = text::width(&c.p, s, text::font(11.0, SemiBold));
    let i = if icon.is_empty() { 0.0 } else { 17.0 };
    let r = Rect::from_min_max(pos2(at.x - w - i - 16.0, at.y), pos2(at.x, at.y + 24.0));
    c.p.rect_filled(r, 12.0, argb(0x8c000000));
    if !icon.is_empty() {
        Icon::new(icon).size(13.0).color(Color32::WHITE).paint(&c.p, pos2(r.left() + 15.0, r.center().y));
    }
    c.text(pos2(r.right() - 8.0, r.center().y), Align2::RIGHT_CENTER, s, 11.0, SemiBold, Color32::WHITE);
}

fn name(c: &Canvas, mid: f32, y: f32, s: &str, size: f32, badge: bool, width: f32) -> f32 {
    let room = width - if badge { 20.0 } else { 0.0 };
    let w = text::width(&c.p, s, text::font(size, Bold)).min(room);
    let x = mid - if badge { 10.0 } else { 0.0 };
    let n = c.elide(pos2(x, y), Align2::CENTER_TOP, s, size, Bold, Color32::WHITE, room);
    if badge {
        verified(&c.p, pos2(x + w / 2.0 + 12.0, n.center().y), 15.0);
    }
    n.bottom()
}

fn user(c: &Canvas, min: Pos2, username: &str, p: Option<&Profile>, on: bool, busy: bool, cx: &AppCtx) -> bool {
    if !c.live {
        return false;
    }
    let (r, clicked, hot) = stage(c, min, USER, 18.0);
    let photo = p.map_or("", |p| or(&p.avatar_thumb, &p.user.avatar));
    if !photo.is_empty() {
        haze(c, r, 18.0, photo, cx);
        let cut = r.top() + 96.0;
        paint::gradient(&c.p, Rect::from_min_max(r.min, pos2(r.right(), cut)), [18.0, 18.0, 0.0, 0.0], Color32::TRANSPARENT, NIGHT, false);
        paint::gradient(&c.p, Rect::from_min_max(pos2(r.left(), cut), r.max), [0.0, 0.0, 18.0, 18.0], NIGHT, NIGHT, false);
    }
    let mid = r.center().x;
    let face = pos2(mid, r.top() + 56.0);
    c.p.circle_filled(face, 39.0, NIGHT);
    let (a, b) = if on { (theme().like, theme().like) } else { (CYAN, PINK) };
    paint::ring(&c.p, face, 39.0, 2.5, a, b);
    if p.is_none() && busy {
        Spinner::new().size(24.0).paint(&c.p, face);
    } else {
        Avatar::new(photo).size(68.0).paint(&c.p, face, cx);
    }
    if on {
        on_air(c, pos2(mid, face.y + 38.0));
    }
    let shown = p.map_or(username, |p| or(&p.user.nickname, username));
    let y = name(c, mid, r.top() + 106.0, shown, 17.0, p.is_some_and(|p| p.user.verified), r.width() - 32.0);
    c.elide(pos2(mid, y + 1.0), Align2::CENTER_TOP, &format!("@{username}"), 12.0, Regular, FAINT, r.width() - 32.0);
    if let Some(p) = p.filter(|p| p.followers >= 0) {
        let s = tr!("%1 Seguidores  ·  %2 Me gusta", format_count(p.followers), format_count(p.likes));
        c.elide(pos2(mid, y + 20.0), Align2::CENTER_TOP, &s, 12.0, SemiBold, Color32::WHITE, r.width() - 24.0);
    }
    let b = Rect::from_min_max(pos2(r.left() + 16.0, r.bottom() - 50.0), r.max - vec2(16.0, 14.0));
    button(c, b, if on { tr!("Ver LIVE") } else { tr!("Ver perfil") }, on, hot);
    clicked
}

fn live(c: &Canvas, min: Pos2, username: &str, u: Option<&User>, room: Option<&LiveRoom>, busy: bool, cx: &AppCtx) -> bool {
    if !c.live {
        return false;
    }
    let (r, clicked, hot) = stage(c, min, TALL, 18.0);
    let photo = u.map_or("", |u| &u.avatar);
    let cover = room.map_or("", |l| &l.cover);
    if cover.is_empty() || !cx.images.paint(&c.p, cover, r, 18.0) {
        haze(c, r, 18.0, photo, cx);
    }
    let mid = r.center().x;
    let low = Rect::from_min_max(pos2(r.left(), r.bottom() - 210.0), r.max);
    paint::gradient(&c.p, low, [0.0, 0.0, 18.0, 18.0], Color32::TRANSPARENT, argb(0xeb000000), false);
    if let Some(l) = room {
        let w = text::width(&c.p, tr!("EN VIVO"), text::font(10.0, Bold)) + 14.0;
        on_air(c, pos2(r.left() + 13.0 + w / 2.0, r.top() + 23.0));
        glass(c, pos2(r.right() - 11.0, r.top() + 11.0), "eye", &format_count(l.viewers));
    } else {
        c.p.rect_filled(r, 18.0, argb(0x66000000));
        if u.is_some() {
            c.elide(pos2(mid, r.top() + 24.0), Align2::CENTER_TOP, tr!("LIVE terminado"), 14.0, SemiBold, FAINT, r.width() - 24.0);
        }
    }
    let face = pos2(mid, r.bottom() - 160.0);
    c.p.circle_filled(face, 34.0, NIGHT);
    let (a, b) = if room.is_some() { (theme().like, PINK) } else { (FAINT, FAINT) };
    paint::ring(&c.p, face, 34.0, 2.5, a, b);
    if u.is_none() && busy {
        Spinner::new().size(22.0).paint(&c.p, face);
    } else {
        Avatar::new(photo).size(58.0).paint(&c.p, face, cx);
    }
    let shown = u.map_or(username, |u| or(&u.nickname, username));
    let y = name(c, mid, face.y + 42.0, shown, 15.0, u.is_some_and(|u| u.verified), r.width() - 28.0);
    let under = room.map_or(String::new(), |l| l.title.replace('\n', " "));
    let under = if under.trim().is_empty() { format!("@{username}") } else { under };
    c.elide(pos2(mid, y + 2.0), Align2::CENTER_TOP, &under, 12.0, Regular, FAINT, r.width() - 28.0);
    let b = Rect::from_min_max(pos2(r.left() + 14.0, r.bottom() - 48.0), r.max - vec2(14.0, 12.0));
    let over = u.is_some() && room.is_none();
    button(c, b, if over { tr!("Ver perfil") } else { tr!("Ver LIVE") }, !over, hot);
    clicked
}

fn video(c: &Canvas, min: Pos2, item: Option<&Item>, busy: bool, cx: &AppCtx) -> bool {
    if !c.live {
        return false;
    }
    let (r, clicked, hot) = stage(c, min, TALL, 18.0);
    let Some(i) = item else {
        if busy {
            Spinner::new().size(26.0).paint(&c.p, r.center());
        } else {
            Icon::new("play").size(30.0).color(FAINT).paint(&c.p, r.center() - vec2(0.0, 12.0));
            c.centered(r.center().x, r.center().y + 14.0, tr!("Ver video"), 13.0, SemiBold, Color32::WHITE, r.width() - 28.0, 2);
        }
        return clicked;
    };
    let v = &i.video;
    if !cx.images.paint(&c.p, &v.cover, r, 18.0) {
        Spinner::new().size(26.0).paint(&c.p, r.center());
    }
    let low = Rect::from_min_max(pos2(r.left(), r.bottom() - 150.0), r.max);
    paint::gradient(&c.p, low, [0.0, 0.0, 18.0, 18.0], Color32::TRANSPARENT, argb(0xe6000000), false);
    if v.kind == VideoKind::Images {
        paint_photos(&c.p, pos2(r.right() - 22.0, r.top() + 22.0), 18.0, Color32::WHITE);
    } else {
        if v.duration > 0 {
            glass(c, pos2(r.right() - 11.0, r.top() + 11.0), "", &format_time(f64::from(v.duration)));
        }
        let at = r.center() - vec2(0.0, 24.0);
        c.p.circle_filled(at, 26.0, argb(if hot { 0xb3000000 } else { 0x80000000 }));
        Icon::new("play").size(22.0).color(Color32::WHITE).paint(&c.p, at + vec2(1.5, 0.0));
    }
    let (left, width) = (r.left() + 13.0, r.width() - 26.0);
    let mut x = left;
    let cy = r.bottom() - 19.0;
    for (icon, n) in [("heart", i.stats.likes), ("message", i.stats.comments), ("play", i.stats.plays)] {
        Icon::new(icon).size(13.0).filled(icon != "message").color(Color32::WHITE).paint(&c.p, pos2(x + 6.5, cy));
        x = c.text(pos2(x + 17.0, cy), Align2::LEFT_CENTER, &format_count(n), 11.0, SemiBold, Color32::WHITE).right() + 12.0;
    }
    let mut y = r.bottom() - 34.0;
    let said = or(i.desc.trim(), v.title.trim());
    if !said.is_empty() {
        let g = text::galley(&c.p, &said.replace('\n', " "), text::font(12.0, Regular), rgb(0xe8e8ec), width, 2);
        y -= g.size().y;
        text::put(&c.p, pos2(left, y), Align2::LEFT_TOP, g);
        y -= 7.0;
    }
    Avatar::new(&i.author.avatar).size(26.0).border(1.5, Color32::WHITE).paint(&c.p, pos2(left + 13.0, y - 13.0), cx);
    let who = or(&i.author.nickname, &i.author.username);
    let badge = if i.author.verified { 20.0 } else { 0.0 };
    let n = c.elide(pos2(left + 34.0, y - 13.0), Align2::LEFT_CENTER, who, 13.0, Bold, Color32::WHITE, width - 34.0 - badge);
    if i.author.verified {
        verified(&c.p, pos2(n.right() + 11.0, n.center().y), 14.0);
    }
    clicked
}

fn music(c: &Canvas, min: Pos2, title: &str, m: Option<&Music>, busy: bool, cx: &AppCtx) -> bool {
    if !c.live {
        return false;
    }
    let (r, clicked, hot) = stage(c, min, WIDE, 16.0);
    let pic = Rect::from_min_size(r.min + vec2(10.0, 10.0), vec2(64.0, 64.0));
    c.p.rect_filled(pic, 10.0, rgb(0x2a2a2e));
    match m {
        Some(m) => _ = cx.images.paint(&c.p, &m.cover, pic, 10.0),
        None if busy => Spinner::new().size(20.0).paint(&c.p, pic.center()),
        None => {}
    }
    if m.is_some() || !busy {
        c.p.circle_filled(pic.center(), 14.0, argb(0x8c000000));
        Icon::new("music").size(15.0).color(Color32::WHITE).paint(&c.p, pic.center());
    }
    let (x, w) = (pic.right() + 12.0, r.right() - pic.right() - 24.0);
    let mid = r.center().y;
    c.elide(pos2(x, mid - 18.0), Align2::LEFT_CENTER, title, 14.0, Bold, Color32::WHITE, w);
    if let Some(m) = m {
        c.elide(pos2(x, mid + 1.0), Align2::LEFT_CENTER, &m.author, 12.0, Regular, FAINT, w);
    }
    let color = if hot { theme().accent_hover } else { theme().accent };
    c.elide(pos2(x, mid + 20.0), Align2::LEFT_CENTER, tr!("Ver sonido"), 12.0, SemiBold, color, w);
    clicked
}

#[allow(clippy::too_many_arguments)]
fn line(c: &Canvas, r: Rect, icon: &str, title: &str, sub: &str, color: Color32, faint: Color32, busy: bool) {
    let at = pos2(r.left() + 30.0, r.center().y);
    c.p.circle_filled(at, 18.0, crate::theme::alpha(color, 0.1));
    if busy {
        Spinner::new().size(18.0).paint(&c.p, at);
    } else {
        Icon::new(icon).size(18.0).color(color).paint(&c.p, at);
    }
    let (x, w) = (r.left() + 58.0, r.width() - 70.0);
    c.elide(pos2(x, at.y - 9.0), Align2::LEFT_CENTER, title, 14.0, Bold, color, w);
    c.elide(pos2(x, at.y + 10.0), Align2::LEFT_CENTER, sub, 12.0, Regular, faint, w);
}

#[allow(clippy::too_many_arguments)]
fn small_ours(c: &Canvas, min: Pos2, icon: &str, title: &str, sub: &str, busy: bool, open: impl Fn() -> Act, acts: &mut Vec<Act>) -> Vec2 {
    if c.live {
        let (r, clicked, _) = stage(c, min, SMALL, 16.0);
        line(c, r, icon, title, sub, Color32::WHITE, FAINT, busy);
        if clicked {
            acts.push(open());
        }
    }
    SMALL + FRAME
}

const WEB: f32 = 296.0;

fn plate(c: &Canvas, r: Rect) -> bool {
    let t = theme();
    let hit = c.touch(r, "vista previa");
    let hot = hit.as_ref().is_some_and(|h| h.hovered());
    paint::rect(&c.p, r, 16.0, if hot { t.surface_hover } else { t.surface_hi }, Stroke::new(1.0, t.border));
    hit.is_some_and(|h| h.clicked())
}

fn web(c: &Canvas, min: Pos2, page: &Page, cx: &AppCtx) -> (Vec2, bool) {
    let t = theme();
    let url = if page.image.is_empty() { String::new() } else { format!("{WEB_IMAGE}{}", page.image) };
    let img = if url.is_empty() { Img::Failed } else { cx.images.cover(&url, vec2(WEB, WEB * 0.525)) };
    let (has, square) = match &img {
        Img::Failed => (false, false),
        Img::Ready(i) => (true, page.square || i.natural.x < i.natural.y * 1.25),
        Img::Loading => (true, page.square),
    };
    let side = if has && square { 76.0 } else { 0.0 };
    let top = if has && !square { (WEB * 0.525).round() } else { 0.0 };
    let width = WEB - 28.0 - if side > 0.0 { side + 12.0 } else { 0.0 };
    let title = text::galley(&c.p, &page.title, text::font(14.0, Bold), t.text, width, 2);
    let body = (!page.text.is_empty()).then(|| text::galley(&c.p, &page.text, text::font(12.0, Regular), t.text_dim, width, 2));
    let words = 15.0 + 4.0 + title.size().y + body.as_ref().map_or(0.0, |b| 4.0 + b.size().y);
    let size = vec2(WEB, (top + 24.0 + words.max(side)).ceil());
    if !c.live {
        return (size, false);
    }
    let r = Rect::from_min_size(min, size);
    let clicked = plate(c, r);
    if has {
        let at = if square {
            Rect::from_min_size(r.min + vec2(12.0, 12.0), vec2(side, side))
        } else {
            Rect::from_min_size(r.min + vec2(1.0, 1.0), vec2(WEB - 2.0, top - 1.0))
        };
        match &img {
            Img::Ready(i) if square => paint::image(&c.p, at, 10.0, i.texture.id(), i.texture.size_vec2(), Color32::WHITE),
            Img::Ready(i) => {
                let p = c.p.with_clip_rect(at.intersect(c.p.clip_rect()));
                let uv = paint::crop_uv(i.texture.size_vec2(), at.size());
                let more = 16.0;
                let uv = Rect::from_min_max(uv.min, pos2(uv.max.x, uv.max.y + uv.height() * more / at.height()));
                paint::image_uv(&p, Rect::from_min_max(at.min, at.max + vec2(0.0, more)), 15.0, i.texture.id(), uv, Color32::WHITE);
            }
            _ => Spinner::new().size(20.0).paint(&c.p, at.center()),
        }
    }
    let x = r.left() + if side > 0.0 { side + 24.0 } else { 14.0 };
    let mut y = r.top() + top + 12.0 + if side > words { (side - words) / 2.0 } else { 0.0 };
    c.elide(pos2(x, y), Align2::LEFT_TOP, &page.site, 11.0, SemiBold, t.accent, width);
    y += 19.0;
    y += text::put(&c.p, pos2(x, y), Align2::LEFT_TOP, title).height();
    if let Some(b) = body {
        text::put(&c.p, pos2(x, y + 4.0), Align2::LEFT_TOP, b);
    }
    (size, clicked)
}

async fn page(url: &str, anywhere: bool) -> Result<Page, String> {
    let go = |u: &Url| anywhere || known(u);
    if let Some((api, site)) = oembed(url)
        && let Ok(o) = lk_net::outside::outside(&api, false, go).await
        && let Some(p) = from_oembed(&o.body, site)
    {
        return Ok(p);
    }
    let o = lk_net::outside::outside(url, false, go).await?;
    if o.kind.starts_with("image/") && !o.kind.contains("svg") {
        let file = o.url.path_segments().and_then(|mut s| s.next_back()).unwrap_or("");
        let title = or(file, o.url.host_str().unwrap_or("")).to_owned();
        return Ok(Page { site: host(o.url.as_str()), title, image: o.url.into(), ..Default::default() });
    }
    from_html(&decode(&o.body, &o.kind), &o.url).ok_or_else(|| "sin título".into())
}

fn oembed(url: &str) -> Option<(String, &'static str)> {
    let u = Url::parse(url).ok()?;
    let h = u.host_str()?.trim_start_matches("www.").trim_start_matches("m.");
    let (api, site) = match h {
        "youtube.com" | "youtu.be" | "music.youtube.com" => ("https://www.youtube.com/oembed?format=json&url=", "YouTube"),
        "open.spotify.com" => ("https://open.spotify.com/oembed?url=", "Spotify"),
        "x.com" | "twitter.com" => ("https://publish.twitter.com/oembed?omit_script=1&url=", "X"),
        "soundcloud.com" => ("https://soundcloud.com/oembed?format=json&url=", "SoundCloud"),
        "vimeo.com" => ("https://vimeo.com/api/oembed.json?url=", "Vimeo"),
        _ => return None,
    };
    let q: String = url::form_urlencoded::byte_serialize(url.as_bytes()).collect();
    Some((format!("{api}{q}"), site))
}

fn from_oembed(body: &[u8], site: &str) -> Option<Page> {
    let o: serde_json::Value = serde_json::from_slice(body).ok()?;
    let s = |k: &str| tidy(o[k].as_str().unwrap_or(""), 300);
    let (author, mut title) = (s("author_name"), s("title"));
    let mut text = author.clone();
    if title.is_empty() {
        static TAGS: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(?s)<p[^>]*>(.*?)</p>").unwrap());
        static TAG: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"<[^>]*>").unwrap());
        let html = o["html"].as_str().unwrap_or("");
        text = TAGS.captures(html).map_or(String::new(), |c| tidy(&TAG.replace_all(&c[1], " "), 300));
        title = author;
    }
    let (w, h) = (o["thumbnail_width"].as_f64().unwrap_or(0.0), o["thumbnail_height"].as_f64().unwrap_or(0.0));
    let image = o["thumbnail_url"].as_str().unwrap_or("").to_owned();
    (!title.is_empty()).then(|| Page { site: site.into(), title, text, image, square: w > 0.0 && w < h * 1.25 })
}

fn decode(body: &[u8], kind: &str) -> String {
    let head = String::from_utf8_lossy(&body[..body.len().min(2048)]).to_lowercase();
    let old = ["iso-8859-1", "windows-1252"]
        .iter()
        .any(|c| kind.contains(c) || head.contains(&format!("charset={c}")) || head.contains(&format!("charset=\"{c}")));
    if old { body.iter().map(|b| *b as char).collect() } else { String::from_utf8_lossy(body).into_owned() }
}

fn from_html(html: &str, at: &Url) -> Option<Page> {
    static META: LazyLock<Regex> = LazyLock::new(|| Regex::new(r#"(?is)<meta\b((?:[^>"']|"[^"]*"|'[^']*')*)>"#).unwrap());
    static ATTR: LazyLock<Regex> = LazyLock::new(|| Regex::new(r#"(?s)([\w:-]+)\s*=\s*(?:"([^"]*)"|'([^']*)'|([^\s"'>]+))"#).unwrap());
    static TITLE: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(?is)<title[^>]*>(.*?)</title>").unwrap());
    let mut all: HashMap<String, String> = HashMap::new();
    for m in META.captures_iter(html) {
        let (mut key, mut value) = (String::new(), String::new());
        for a in ATTR.captures_iter(&m[1]) {
            let v = a.get(2).or(a.get(3)).or(a.get(4)).map_or("", |v| v.as_str());
            match a[1].to_lowercase().as_str() {
                "property" | "name" if key.is_empty() => key = v.to_lowercase(),
                "content" => value = v.to_owned(),
                _ => {}
            }
        }
        if !key.is_empty() && !value.trim().is_empty() {
            all.entry(key).or_insert(value);
        }
    }
    let first = |keys: &[&str]| keys.iter().find_map(|k| all.get(*k)).map_or("", String::as_str);
    let own = TITLE.captures(html).map_or(String::new(), |c| c[1].to_owned());
    let title = tidy(or(first(&["og:title", "twitter:title"]), &own), 200);
    if title.is_empty() {
        return None;
    }
    let image = unescape(first(&["og:image:secure_url", "og:image", "og:image:url", "twitter:image", "twitter:image:src"]));
    let image = at.join(image.trim()).ok().filter(|u| !image.trim().is_empty() && lk_net::outside::allowed(u));
    let n = |k: &str| first(&[k]).trim().parse::<f64>().unwrap_or(0.0);
    let (w, h) = (n("og:image:width"), n("og:image:height"));
    let text = tidy(first(&["og:description", "twitter:description", "description"]), 300);
    Some(Page {
        site: or(&tidy(first(&["og:site_name"]), 60), &host(at.as_str())).to_owned(),
        text: if text == title { String::new() } else { text },
        title,
        image: image.map_or(String::new(), Into::into),
        square: w > 0.0 && w < h * 1.25,
    })
}

fn tidy(s: &str, most: usize) -> String {
    let s = unescape(s);
    let words: Vec<&str> = s.split(|c: char| c.is_whitespace() || c.is_control()).filter(|w| !w.is_empty()).collect();
    let hidden = |c: &char| !matches!(c, '\u{202a}'..='\u{202e}' | '\u{2066}'..='\u{2069}' | '\u{200b}' | '\u{feff}');
    words.join(" ").chars().filter(hidden).take(most).collect()
}

fn unescape(s: &str) -> String {
    static ENTITY: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"&(#[xX]?[0-9a-fA-F]{1,7}|[a-zA-Z]{2,8});").unwrap());
    ENTITY
        .replace_all(s, |c: &regex::Captures| {
            let e = &c[1];
            let code = e.strip_prefix('#').and_then(|n| match n.strip_prefix(['x', 'X']) {
                Some(h) => u32::from_str_radix(h, 16).ok(),
                None => n.parse().ok(),
            });
            let named = match e {
                "amp" => "&",
                "quot" => "\"",
                "apos" => "'",
                "lt" => "<",
                "gt" => ">",
                "nbsp" => " ",
                "ndash" => "–",
                "mdash" => "—",
                "hellip" => "…",
                "middot" => "·",
                "laquo" => "«",
                "raquo" => "»",
                "copy" => "©",
                "aacute" => "á",
                "eacute" => "é",
                "iacute" => "í",
                "oacute" => "ó",
                "uacute" => "ú",
                "ntilde" => "ñ",
                _ => "",
            };
            match code.and_then(char::from_u32) {
                Some(ch) => ch.to_string(),
                None if !named.is_empty() => named.into(),
                None => c[0].to_owned(),
            }
        })
        .into_owned()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at(s: &str) -> Url {
        Url::parse(s).unwrap()
    }

    #[test]
    fn a_que_lleva_cada_enlace() {
        let w = |s: &str| want(&at(s));
        assert_eq!(w("https://www.tiktok.com/@user_"), Want::User("user_".into()));
        assert_eq!(w("https://www.tiktok.com/@user_/live"), Want::Live("user_".into()));
        assert_eq!(w("https://www.tiktok.com/@a/video/7400000000000000001"), Want::Video("7400000000000000001".into()));
        assert_eq!(w("https://vm.tiktok.com/ZMabc/"), Want::Short);
        assert_eq!(w("https://www.tiktok.com/about"), Want::TikTok);
        assert_eq!(w("https://tiktok.com.evil.com/@a"), Want::Page);
        let found = links::find("mira https://a.com/x y https://www.tiktok.com/@ana");
        assert_eq!(pick(&found), Some("https://www.tiktok.com/@ana"));
        assert_eq!(pick(&found[..1]), Some("https://a.com/x"));
    }

    #[test]
    fn uno_desconocido_espera_a_que_se_toque() {
        let ctx = egui::Context::default();
        let cx = AppCtx::offline(&ctx);
        let p = Previews::default();
        let waits = |url: &str, mine| p.get(url, mine, true, &cx).unwrap().1;
        assert!(waits("https://desconocido.com/a", false));
        assert!(!waits("https://desconocido.com/a", true), "los que mando yo, no");
        assert!(!waits("https://www.youtube.com/watch?v=a", false));
        assert!(waits("https://youtube.com.evil.com/", false) && waits("https://noyoutube.com/", false));
        p.ask("https://desconocido.com/a");
        assert!(!waits("https://desconocido.com/a", false));
        for i in 0..MOST * 3 {
            p.get(&format!("https://a{i}.com/"), false, true, &cx);
        }
        assert!(p.all.lock().len() <= MOST);
    }

    #[test]
    fn lo_que_dice_una_pagina() {
        let html = r#"<html><head><title>El t&iacute;tulo &#8211; web</title>
            <META content='Una > cosa &amp; "otra"' property="og:title"><meta name=description content="  Dos
            renglones  "><meta property="og:image" content="/img/a.jpg?x=1&amp;y=2">
            <meta property="og:image:width" content="300"><meta property="og:image:height" content="300"></head>"#;
        let p = from_html(html, &at("https://www.ejemplo.com/nota")).unwrap();
        assert_eq!((p.site.as_str(), p.title.as_str(), p.text.as_str()), ("ejemplo.com", "Una > cosa & \"otra\"", "Dos renglones"));
        assert_eq!((p.image.as_str(), p.square), ("https://www.ejemplo.com/img/a.jpg?x=1&y=2", true));
        let p = from_html(
            "<title>El t&iacute;tulo &#8211; web</title><meta property=og:image content=http://192.168.1.1/a>",
            &at("https://a.com/"),
        )
        .unwrap();
        assert_eq!((p.title.as_str(), p.image.as_str()), ("El título – web", ""));
        assert_eq!(from_html("<p>nada</p>", &at("https://a.com/")), None);
        assert_eq!(tidy("a\u{202e}b\u{0}c", 9), "ab c");
        assert_eq!(decode(b"<meta charset=iso-8859-1>a\xf1o", ""), "<meta charset=iso-8859-1>año");
        let x = r##"{"author_name":"Ana","html":"<blockquote><p lang=\"es\">Hola <a href=\"#\">#dos<\/a><\/p>&mdash; Ana<\/blockquote>"}"##;
        let p = from_oembed(x.as_bytes(), "X").unwrap();
        assert_eq!((p.title.as_str(), p.text.as_str()), ("Ana", "Hola #dos"));
    }
}
