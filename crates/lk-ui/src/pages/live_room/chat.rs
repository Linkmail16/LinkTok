use crate::app::AppCtx;
use crate::components::{Avatar, Spinner, touch_as};
use crate::decode::Fit;
use crate::icons::Icon;
use crate::images::Img;
use crate::pages::settings::parts::rows;
use crate::paint;
use crate::text::{self, Regular, SemiBold};
use crate::theme::{alpha, argb, theme};
use egui::{Align2, Color32, CursorIcon, FontId, Galley, Painter, Pos2, Rect, Sense, Ui, pos2, vec2};
use lk_lang::tr;
use lk_live::{Badge, ChatEvent, ChatKind};
use lk_model::User;
use std::collections::HashMap;
use std::sync::Arc;

const KEEP: usize = 400;
const KEEP_READING: usize = 1500;
const POPULAR_MS: i64 = 60_000;
const POPULAR_MIN: u32 = 5;

#[derive(Clone, Debug)]
pub(super) struct Row {
    key: u64,
    e: ChatEvent,
    open: bool,
    size: (f32, f32),
}

pub(super) struct Notice {
    pub kind: ChatKind,
    pub user: User,
    count: i32,
    pub since: f64,
}

impl Notice {
    pub fn text(&self) -> String {
        let name = called(&self.user);
        let said = match self.kind {
            ChatKind::Follow => tr!("%1 siguió al anfitrión", name),
            ChatKind::Share => tr!("%1 compartió el LIVE", name),
            ChatKind::Like if self.count > 1 => tr!("%1 le dio %n me gusta al LIVE", n = self.count, name),
            ChatKind::Like => tr!("%1 le dio me gusta al LIVE", name),
            _ => tr!("%1 se ha unido", name),
        };
        if lk_lang::rtl() { format!("\u{200f}{said}") } else { said }
    }
}

struct Repeated {
    n: u32,
    text: String,
    last: i64,
    order: u64,
}

pub(super) struct Chat {
    pub rows: Vec<Row>,
    pub follow: bool,
    pub joined: Option<Notice>,
    pub act: Option<Notice>,
    popular: HashMap<String, Repeated>,
    pub top: Option<(String, u32)>,
    next: u64,
    offset: f32,
    shift: f32,
    unmeasured: usize,
}

impl Default for Chat {
    fn default() -> Self {
        Self {
            rows: Vec::new(),
            follow: true,
            joined: None,
            act: None,
            popular: HashMap::new(),
            top: None,
            next: 1 << 40,
            offset: 0.0,
            shift: 0.0,
            unmeasured: 0,
        }
    }
}

pub(super) enum Hit {
    User(User),
    History,
}

impl Chat {
    fn row(&mut self, e: ChatEvent) -> Row {
        self.next += 1;
        Row { key: self.next, open: e.kind == ChatKind::Gift && !e.combo.is_empty() && !e.done, e, size: (0.0, 0.0) }
    }

    fn take_gift(&mut self, e: &ChatEvent) -> bool {
        let Some(r) = self.rows.iter_mut().rev().take(199).find(|r| r.open && r.e.combo == e.combo) else { return false };
        r.e.count = r.e.count.max(e.count);
        r.open = !e.done;
        true
    }

    fn notice(&mut self, e: ChatEvent, now: f64) {
        let mut n = Notice { kind: e.kind, user: e.user.user, count: e.count.max(1), since: now };
        if e.kind == ChatKind::Join {
            self.joined = Some(n);
            return;
        }
        let same = |a: &&Notice| a.kind == ChatKind::Like && !a.user.username.is_empty() && a.user.username == n.user.username;
        if let Some(last) = self.act.as_ref().filter(|_| n.kind == ChatKind::Like).filter(same) {
            (n.count, n.since) = (n.count + last.count, last.since);
        }
        self.act = Some(n);
    }

    pub fn add(&mut self, events: Vec<ChatEvent>, now: f64, ms: i64) {
        for e in events {
            match e.kind {
                ChatKind::Join | ChatKind::Follow | ChatKind::Share | ChatKind::Like => {
                    self.notice(e, now);
                    continue;
                }
                ChatKind::Gift if self.take_gift(&e) => continue,
                ChatKind::Chat => self.note(&e.text, ms),
                ChatKind::System if e.text.trim().is_empty() => continue,
                _ => {}
            }
            let row = self.row(e);
            self.rows.push(row);
        }
        self.update_popular(ms);
        let max = if self.follow { KEEP } else { KEEP_READING };
        if let Some(extra) = self.rows.len().checked_sub(max).filter(|n| *n > 0) {
            self.shift -= self.rows.drain(..extra).map(|r| r.size.1 + 2.0).sum::<f32>();
        }
    }

    pub fn add_history(&mut self, mut events: Vec<ChatEvent>) {
        events.retain(|e| !matches!(e.kind, ChatKind::Join | ChatKind::Follow | ChatKind::Share | ChatKind::Like));
        events.sort_by_key(|e| e.time);
        let old: Vec<Row> = events.into_iter().map(|e| self.row(e)).collect();
        self.unmeasured += old.len();
        self.rows.splice(0..0, old);
    }

    fn note(&mut self, text: &str, ms: i64) {
        let Some(text) = plain(text) else { return };
        self.next += 1;
        let order = self.next;
        let e = self.popular.entry(text.to_lowercase()).or_insert(Repeated { n: 0, text, last: ms, order });
        (e.n, e.last) = (e.n + 1, ms);
    }

    fn update_popular(&mut self, ms: i64) {
        self.popular.retain(|_, e| ms - e.last <= POPULAR_MS);
        if self.popular.len() > 400 {
            let mut all: Vec<(u32, u64)> = self.popular.values().map(|e| (e.n, e.order)).collect();
            all.sort_by_key(|(n, order)| (std::cmp::Reverse(*n), *order));
            let last = all[299];
            self.popular.retain(|_, e| (std::cmp::Reverse(e.n), e.order) <= (std::cmp::Reverse(last.0), last.1));
        }
        let best = self.popular.values().max_by_key(|e| (e.n, std::cmp::Reverse(e.order)));
        self.top = best.filter(|e| e.n >= POPULAR_MIN).map(|e| (e.text.clone(), e.n));
    }

    pub fn go_to_end(&mut self) {
        self.follow = true;
    }

    pub fn show(&mut self, ui: &mut Ui, area: Rect, more: bool, loading: bool, cx: &AppCtx) -> Option<Hit> {
        let p = ui.painter().clone();
        let w = area.width();
        for r in &mut self.rows {
            if r.size.0 != w {
                r.size = (w, Laid::new(&p, r, w).height);
            }
        }
        let fresh = std::mem::take(&mut self.unmeasured).min(self.rows.len());
        let shift = std::mem::take(&mut self.shift) + self.rows[..fresh].iter().map(|r| r.size.1 + 2.0).sum::<f32>();
        let mut heights = Vec::with_capacity(self.rows.len() + 1);
        let head = more && !self.rows.is_empty();
        heights.push(if head { 38.0 } else { 6.0 });
        heights.extend(self.rows.iter().map(|r| r.size.1 + 2.0));
        let go = if self.follow {
            Some((heights.iter().sum::<f32>() - 2.0 - area.height()).max(0.0))
        } else {
            (shift != 0.0).then(|| (self.offset + shift).max(0.0))
        };
        if let Some(h) = heights.last_mut() {
            *h -= 2.0;
        }
        let mut hit = None;
        let list = &self.rows;
        let out = rows(
            ui,
            "chat",
            &heights,
            go,
            |i| i.checked_sub(1).map_or(0, |i| list[i].key),
            |ui, i, r| {
                let Some(i) = i.checked_sub(1) else {
                    if head && loading {
                        Spinner::new().size(18.0).paint(ui.painter(), pos2(r.center().x, r.top() + 18.0));
                    } else if head && older(ui, r) {
                        hit = Some(Hit::History);
                    }
                    return;
                };
                let row = &list[i];
                let laid = Laid::new(ui.painter(), row, w);
                if let Some(u) = laid.draw(ui, r.min, row, cx) {
                    hit = Some(Hit::User(u));
                }
            },
        );
        self.offset = out.offset;
        self.follow = !loading && out.offset >= out.max - 1.0;
        hit
    }
}

fn plain(text: &str) -> Option<String> {
    let mut s = text.to_owned();
    while let Some(i) = s.to_ascii_lowercase().find("(copy)") {
        s.replace_range(i..i + 6, "");
    }
    let s = s.split_whitespace().collect::<Vec<_>>().join(" ");
    (s.encode_utf16().count() >= 2).then_some(s)
}

fn older(ui: &Ui, r: Rect) -> bool {
    let t = theme();
    let g =
        text::galley(ui.painter(), tr!("Ver comentarios anteriores"), text::font(12.0, SemiBold), Color32::PLACEHOLDER, f32::INFINITY, 1);
    let at = Rect::from_center_size(pos2(r.center().x, r.top() + 18.0), g.size());
    let m = touch_as(ui, at.expand(6.0), "anteriores");
    ui.painter().galley(at.min, g, if m.hovered() { t.text } else { t.text_dim });
    m.clicked()
}

pub(super) fn count(p: &Painter, n: i32, size: f32, color: Color32) -> Arc<Galley> {
    slanted(p, format!("x{n}"), size, color)
}

pub(super) fn slanted(p: &Painter, text: String, size: f32, color: Color32) -> Arc<Galley> {
    let format = egui::text::TextFormat { italics: true, ..egui::text::TextFormat::simple(text::font(size, text::Bold), color) };
    p.layout_job(egui::text::LayoutJob::single_section(text, format))
}

struct Tag<'a> {
    badge: &'a Badge,
    text: Arc<Galley>,
    width: f32,
}

impl<'a> Tag<'a> {
    fn new(p: &Painter, badge: &'a Option<Badge>) -> Option<Self> {
        let badge = badge.as_ref().filter(|b| !b.text.is_empty() || !b.icon.is_empty())?;
        let text = text::galley(p, &badge.text, text::font(10.0, text::Bold), Color32::WHITE, f32::INFINITY, 1);
        let icon = if badge.icon.is_empty() { 0.0 } else { 12.0 };
        let gap = if icon > 0.0 && !badge.text.is_empty() { 2.0 } else { 0.0 };
        Some(Self { width: icon + gap + text.size().x + 8.0, badge, text })
    }

    fn paint(&self, p: &Painter, at: Pos2, cx: &AppCtx) {
        let r = Rect::from_min_size(at, vec2(self.width, 16.0));
        p.rect_filled(r, 8.0, color(&self.badge.color).unwrap_or(argb(0x995f90ef)));
        let mut x = r.left() + 4.0;
        if !self.badge.icon.is_empty() {
            fitted(p, &self.badge.icon, Rect::from_min_size(pos2(x, r.top() + 2.0), vec2(12.0, 12.0)), cx);
            x += 14.0;
        }
        text::put(p, pos2(x, r.center().y), Align2::LEFT_CENTER, self.text.clone());
    }
}

fn color(s: &str) -> Option<Color32> {
    let hex = s.strip_prefix('#')?;
    let n = u32::from_str_radix(hex, 16).ok()?;
    match hex.len() {
        8 => Some(argb(n)),
        6 => Some(argb(n | 0xff00_0000)),
        _ => None,
    }
}

pub(super) fn fitted(p: &Painter, url: &str, r: Rect, cx: &AppCtx) {
    let px = (r.width() * p.pixels_per_point()).ceil().max(33.0) as u16;
    if let Img::Ready(i) = cx.images.get(url, Fit::Width(px)) {
        let k = (r.width() / i.natural.x).min(r.height() / i.natural.y);
        let at = Rect::from_center_size(r.center(), i.natural * k);
        paint::image(p, at, 0.0, i.texture.id(), at.size(), Color32::WHITE);
    }
}

struct Laid<'a> {
    height: f32,
    small: bool,
    tags: [Option<Tag<'a>>; 2],
    name: Option<Arc<Galley>>,
    body: Option<Arc<Galley>>,
    count: Option<Arc<Galley>>,
}

const LEFT: f32 = 10.0;

impl<'a> Laid<'a> {
    fn new(p: &Painter, r: &'a Row, width: f32) -> Self {
        let t = theme();
        let e = &r.e;
        let small = e.kind == ChatKind::System;
        let w = width - 20.0 - if small { 28.0 } else { 38.0 };
        let name = called(&e.user.user);
        let wrapped = |s: &str, font: FontId, color| Some(text::galley(p, s, font, color, w, usize::MAX));
        let tags = if small { [None, None] } else { [Tag::new(p, &e.user.level), Tag::new(p, &e.user.fans)] };
        let used: f32 = tags.iter().flatten().map(|b| b.width).sum();
        let title = (!small).then(|| text::galley(p, name, text::font(13.0, SemiBold), Color32::PLACEHOLDER, w - used - 8.0, 1));
        let gift = e.kind == ChatKind::Gift;
        let count = (gift && e.count > 0).then(|| count(p, e.count, 16.0, t.gold));
        let body = match e.kind {
            ChatKind::Chat => wrapped(&e.text, text::font(14.0, Regular), t.text),
            ChatKind::Emote => None,
            ChatKind::Gift => {
                let what = if e.gift.is_empty() && !e.describe.is_empty() { e.describe.clone() } else { sent(&e.gift) };
                let room = width - 20.0 - 38.0 - 34.0 - count.as_ref().map_or(0.0, |c| c.size().x) - 12.0;
                Some(text::galley(p, &what, text::font(14.0, SemiBold), t.gold, room, 1))
            }
            _ => wrapped(&e.text, text::font(12.0, Regular), t.text_dim),
        };
        let head = title.as_ref().map_or(0.0, |n| if used > 0.0 { n.size().y.max(16.0) } else { n.size().y } + 1.0);
        let body_h = match e.kind {
            ChatKind::Gift => 34.0,
            ChatKind::Emote => 44.0,
            _ => body.as_ref().map_or(0.0, |b| b.size().y),
        };
        Self { height: (head + body_h).max(if small { 20.0 } else { 30.0 }) + 8.0, small, tags, name: title, body, count }
    }

    fn draw(self, ui: &mut Ui, min: Pos2, row: &Row, cx: &AppCtx) -> Option<User> {
        let t = theme();
        let (e, p) = (&row.e, ui.painter().clone());
        let user = &e.user.user;
        let known = !user.username.is_empty();
        let mut hit = false;
        let mut touch = |r: Rect, name: &str| {
            let m = ui.interact(r, ui.unique_id().with(name), if known { Sense::click() } else { Sense::hover() });
            let m = if known { m.on_hover_cursor(CursorIcon::PointingHand) } else { m };
            hit |= known && m.clicked();
            known && m.hovered()
        };
        if e.kind == ChatKind::Gift {
            let back = Rect::from_min_size(min + vec2(4.0, 0.0), vec2(row.size.0 - 8.0, self.height));
            p.rect_filled(back, 10.0, alpha(t.gold, 0.13));
        }
        let at = min + vec2(LEFT, 4.0);
        if self.small {
            Icon::new("tv").size(15.0).color(t.text_mute).paint(&p, at + vec2(10.0, 10.0));
            if let Some(body) = self.body {
                text::put(&p, at + vec2(28.0, 0.0), Align2::LEFT_TOP, body);
            }
            return None;
        }
        let spot = Rect::from_min_size(at, vec2(30.0, 30.0));
        touch(spot, "foto");
        Avatar::new(&user.avatar).size(30.0).paint(&p, spot.center(), cx);
        let (mut x, mut y) = (at.x + 38.0, at.y);
        if let Some(name) = self.name {
            let h = if self.tags.iter().any(Option::is_some) { name.size().y.max(16.0) } else { name.size().y };
            for tag in self.tags.iter().flatten() {
                tag.paint(&p, pos2(x, y + (h - 16.0) / 2.0), cx);
                x += tag.width + 4.0;
            }
            let r = Rect::from_min_size(pos2(x, y + (h - name.size().y) / 2.0), name.size());
            let color = if touch(r, "nombre") {
                t.text
            } else if e.mine {
                t.accent
            } else {
                t.text_dim
            };
            p.galley(r.min, name, color);
            y += h + 1.0;
        }
        x = at.x + 38.0;
        match (e.kind, self.body) {
            (ChatKind::Emote, _) => fitted(&p, &e.image, Rect::from_min_size(pos2(x, y), vec2(44.0, 44.0)), cx),
            (ChatKind::Gift, Some(body)) => {
                let end = text::put(&p, pos2(x, y + 17.0), Align2::LEFT_CENTER, body).right();
                fitted(&p, &e.image, Rect::from_min_size(pos2(end + 6.0, y), vec2(34.0, 34.0)), cx);
                if let Some(n) = self.count {
                    text::put(&p, pos2(end + 46.0, y + 17.0), Align2::LEFT_CENTER, n);
                }
            }
            (_, Some(body)) => _ = text::put(&p, pos2(x, y), Align2::LEFT_TOP, body),
            _ => {}
        }
        hit.then(|| user.clone())
    }
}

pub(super) fn called(u: &User) -> &str {
    if u.nickname.is_empty() { &u.username } else { &u.nickname }
}

pub(super) fn sent(gift: &str) -> String {
    if gift.is_empty() {
        tr!("envió un regalo⟦debajo del nombre de quien lo manda⟧").into()
    } else {
        tr!("envió %1⟦un regalo; debajo del nombre de quien lo manda⟧", gift)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use lk_live::LiveUser;

    fn event(kind: ChatKind, who: &str) -> ChatEvent {
        let user = User { username: who.into(), nickname: who.to_uppercase(), ..Default::default() };
        ChatEvent { kind, user: LiveUser { user, ..Default::default() }, ..Default::default() }
    }

    fn gift(who: &str, combo: &str, count: i32, done: bool) -> ChatEvent {
        ChatEvent { combo: combo.into(), count, done, gift: "Rosa".into(), ..event(ChatKind::Gift, who) }
    }

    fn say(text: &str) -> ChatEvent {
        ChatEvent { text: text.into(), ..event(ChatKind::Chat, "ana") }
    }

    #[test]
    fn los_combos_suben_en_su_fila() {
        let mut c = Chat::default();
        c.add(vec![gift("ana", "1", 1, false), say("hola"), gift("leo", "2", 1, true), gift("ana", "1", 5, false)], 0.0, 0);
        assert_eq!(c.rows.iter().map(|r| r.e.count).collect::<Vec<_>>(), [5, 0, 1]);
        c.add(vec![gift("ana", "1", 3, true), gift("ana", "1", 1, false)], 0.0, 0);
        assert_eq!(c.rows.iter().map(|r| r.e.count).collect::<Vec<_>>(), [5, 0, 1, 1]);
        c.add(vec![gift("x", "", 1, false), gift("x", "", 1, false)], 0.0, 0);
        assert_eq!(c.rows.len(), 6);
    }

    #[test]
    fn los_avisos_van_aparte() {
        let like = |who: &str, count| ChatEvent { count, ..event(ChatKind::Like, who) };
        let mut c = Chat::default();
        let shown = |c: &Chat| c.act.as_ref().map(|a| (a.text(), a.since)).unwrap();
        c.add(vec![like("ana", 3), like("ana", 0), event(ChatKind::Join, "leo")], 7.0, 0);
        c.add(vec![say("hola"), like("ana", 2)], 8.0, 0);
        assert_eq!(shown(&c), ("ANA le dio 6 me gusta al LIVE".into(), 7.0));
        assert_eq!(c.joined.as_ref().map(|j| (j.text(), j.since)), Some(("LEO se ha unido".into(), 7.0)));
        c.add(vec![like("leo", 1)], 9.0, 0);
        assert_eq!(shown(&c), ("LEO le dio me gusta al LIVE".into(), 9.0));
        c.add(vec![event(ChatKind::Share, "leo"), like("leo", 4)], 10.0, 0);
        assert_eq!(shown(&c).0, "LEO le dio 4 me gusta al LIVE");
        c.add(vec![event(ChatKind::Follow, "mia")], 11.0, 0);
        assert_eq!(shown(&c).0, "MIA siguió al anfitrión");
        c.add_history(vec![like("x", 1), event(ChatKind::Join, "y"), event(ChatKind::Follow, "z"), say("antes")]);
        assert_eq!(c.rows.iter().map(|r| r.e.text.as_str()).collect::<Vec<_>>(), ["antes", "hola"]);
        assert_eq!(shown(&c).0, "MIA siguió al anfitrión");
    }

    #[test]
    fn el_mas_repetido() {
        let mut c = Chat::default();
        c.add(vec![say("Hola  a todos"), say("hola a todos (COPY)"), say("HOLA A TODOS(copy)"), say("x"), say("hola a todos")], 0.0, 1000);
        assert_eq!(c.top, None);
        c.add(vec![say("hola a todos")], 0.0, 2000);
        assert_eq!(c.top, Some(("Hola a todos".into(), 5)));
        c.add(vec![say("otra")], 0.0, 62_001);
        assert_eq!(c.top, None);
    }

    #[test]
    fn muchos_textos_distintos() {
        let mut c = Chat::default();
        c.add((0..6).map(|_| say("gana este")).collect(), 0.0, 0);
        c.add((0..900).map(|i| say(&format!("texto {i}"))).collect(), 0.0, 0);
        assert_eq!((c.popular.len(), c.top.as_ref().map(|t| t.1)), (300, Some(6)));
    }

    #[test]
    fn tope_de_mensajes() {
        let mut c = Chat::default();
        let many = |n: usize| (0..n).map(|i| say(&format!("m{i}"))).collect::<Vec<_>>();
        c.add(many(450), 0.0, 0);
        assert_eq!((c.rows.len(), c.rows[0].e.text.as_str()), (400, "m50"));
        c.follow = false;
        c.add(many(900), 0.0, 0);
        assert_eq!(c.rows.len(), 1300);
        c.add(many(900), 0.0, 0);
        assert_eq!(c.rows.len(), 1500);
    }

    #[test]
    fn historial_arriba_y_en_orden() {
        let mut c = Chat::default();
        c.add(vec![say("ahora")], 0.0, 0);
        let old = |text: &str, time| ChatEvent { time, ..say(text) };
        c.add_history(vec![old("segundo", 2), old("primero", 1)]);
        assert_eq!(c.rows.iter().map(|r| r.e.text.as_str()).collect::<Vec<_>>(), ["primero", "segundo", "ahora"]);
        assert!(c.rows[0].key != c.rows[1].key);
    }

    #[test]
    fn color_de_las_insignias() {
        assert_eq!(
            (color("#ff102030"), color("#102030"), color("")),
            (Some(Color32::from_rgb(16, 32, 48)), Some(Color32::from_rgb(16, 32, 48)), None)
        );
    }
}
