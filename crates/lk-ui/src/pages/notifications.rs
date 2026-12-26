use super::explore::kit::{empty, line, place, rule};
use crate::app::{AppCtx, Go, Page};
use crate::clients::Event;
use crate::components::{Avatar, List, Spinner, touch, touch_as, turn};
use crate::icons::Icon;
use crate::paint;
use crate::text::{self, Bold, Medium, Regular, Text};
use crate::theme::{rgb, theme};
use egui::{Align2, Color32, CursorIcon, Rect, Sense, Stroke, Ui, Vec2, pos2, vec2};
use lk_lang::tr;
use lk_model::{Notice, NoticeKind};
use std::collections::HashSet;
use std::time::{SystemTime, UNIX_EPOCH};

const GROUPS: [i32; 6] = [500, 505, 2, 6, 7, 661];
fn group_name(group: i32) -> &'static str {
    match group {
        500 => tr!("Todo"),
        505 => tr!("Me gusta"),
        2 => tr!("Comentarios"),
        6 => tr!("Menciones"),
        7 => tr!("Seguidores"),
        _ => tr!("Avisos"),
    }
}

struct Notices {
    turn: u64,
    group: i32,
    list: Vec<Notice>,
    seen: HashSet<String>,
    loading: bool,
    more: bool,
    max_time: i64,
    error: String,
}

pub(crate) fn new(_cx: &mut AppCtx) -> Box<dyn Page> {
    Box::new(Notices {
        group: 500,
        list: Vec::new(),
        seen: HashSet::new(),
        loading: false,
        more: false,
        max_time: 0,
        turn: 0,
        error: String::new(),
    })
}

fn ago(ts: i64, now: i64) -> String {
    let d = (now - ts).max(0);
    match d {
        _ if ts <= 0 => String::new(),
        0..60 => tr!("ahora").into(),
        60..3600 => tr!("hace %1 min", d / 60),
        3600..86_400 => tr!("hace %1 h", d / 3600),
        86_400..604_800 => tr!("hace %1 d", d / 86_400),
        604_800..2_592_000 => tr!("hace %1 sem", d / 604_800),
        _ => lk_lang::day_month(ts * 1000, true),
    }
}

fn phrase(what: &str, who: &str, others: i32, text: &str) -> String {
    let more = others > 0;
    match what {
        "like_video" if more => return tr!("%1 y %n persona(s) más le gustó tu video", n = others, who),
        "like_video" => return tr!("%1 le gustó tu video", who),
        "like_comment" if more => return tr!("%1 y %n persona(s) más le gustó tu comentario", n = others, who),
        "like_comment" => return tr!("%1 le gustó tu comentario", who),
        _ => {}
    }
    let who = if more { tr!("%1 y %n persona(s) más", n = others, who) } else { who.to_owned() };
    match what {
        "comment" => tr!("%1 comentó tu video", who),
        "reply" => tr!("%1 respondió a tu comentario", who),
        "mention" => tr!("%1 te mencionó", who),
        "follow" => tr!("%1 empezó a seguirte", who),
        _ => format!("{who} {text}"),
    }
}

impl Notices {
    fn load(&mut self, reset: bool, cx: &AppCtx) {
        if self.loading && !reset {
            return;
        }
        if reset {
            self.list.clear();
            self.seen.clear();
            (self.max_time, self.more, self.turn) = (0, false, turn());
        }
        self.loading = true;
        self.error.clear();
        let read = reset && !crate::dev::hooks().testing;
        cx.clients.api.fetch_notifications(self.group, self.max_time, 0, read, "page");
    }

    fn header(&mut self, ui: &mut Ui, page: Rect, cx: &AppCtx) -> f32 {
        let t = theme();
        let p = ui.painter().clone();
        text::draw(&p, page.min + vec2(36.0, 26.0), Align2::LEFT_TOP, tr!("Notificaciones"), text::font(26.0, Bold), t.text);
        let (left, right) = (page.left() + 36.0, page.right() - 36.0);
        let (mut x, mut y) = (left, page.top() + 74.0 + 17.0);
        for group in GROUPS {
            let label = group_name(group);
            let on = self.group == group;
            let unread = if on { 0 } else { cx.unread_by_group.get(&group).copied().unwrap_or(0) };
            let color = if on { t.bg } else { t.text_dim };
            let name = text::galley(&p, label, text::font(13.0, if on { Bold } else { Medium }), color, f32::INFINITY, 1);
            let badge = (unread > 0).then(|| {
                let n = if unread > 99 { "99+".into() } else { unread.to_string() };
                text::galley(&p, &n, text::font(10.0, Bold), Color32::WHITE, f32::INFINITY, 1)
            });
            let mark = badge.as_ref().map_or(0.0, |b| (b.size().x + 10.0).max(18.0));
            let width = name.size().x.ceil() + if mark > 0.0 { mark + 6.0 } else { 0.0 } + 28.0;
            if x > left && x + width > right {
                (x, y) = (left, y + 42.0);
            }
            let chip = Rect::from_min_size(pos2(x, y - 17.0), vec2(width, 34.0));
            let r = touch_as(ui, chip, ("grupo", group));
            r.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Tab, true, label));
            p.rect_filled(
                chip,
                17.0,
                if on {
                    t.text
                } else if r.hovered() {
                    t.surface_hover
                } else {
                    t.surface_hi
                },
            );
            text::put(&p, pos2(x + 14.0, y), Align2::LEFT_CENTER, name);
            if let Some(b) = badge {
                let r = Rect::from_center_size(pos2(chip.right() - 14.0 - mark / 2.0, y), vec2(mark, 18.0));
                p.rect_filled(r, 9.0, t.accent);
                text::put(&p, r.center(), Align2::CENTER_CENTER, b);
            }
            if r.clicked() && !on {
                self.group = group;
                self.load(true, cx);
            }
            x = chip.right() + 8.0;
        }
        let height = y + 17.0 + 16.0 - page.top();
        rule(ui, page.with_max_y(page.top() + height));
        height
    }
}

fn row(ui: &mut Ui, n: &Notice, now: i64, cx: &mut AppCtx) {
    let t = theme();
    let system = n.kind == NoticeKind::System;
    let user = n.user.as_ref().map(|u| &u.user);
    let thumb = n.video.as_ref().filter(|v| !v.cover.is_empty());
    let trailing = match (thumb, n.read) {
        (Some(_), _) => 44.0,
        (None, false) => 10.0,
        (None, true) => 0.0,
    };
    let width = ui.available_width();
    let p = ui.painter().clone();
    let w = width - 76.0 - 12.0 - trailing - 14.0;

    let mut what = Text::new("").size(14.0).color(t.text_dim).lines(3);
    if system {
        if !n.title.is_empty() {
            what = what.push_styled(format!("{}\n", n.title), t.text, Bold);
        }
        what = what.push(n.text.as_str());
    } else {
        let who = user.map_or("", |u| if u.nickname.is_empty() { &u.username } else { &u.nickname });
        const NAME: &str = "\u{1}";
        let all = phrase(&n.what, NAME, n.users_count - 1, &n.text);
        for (k, piece) in all.split(NAME).enumerate() {
            if k > 0 {
                what = what.push_styled(who, t.text, Bold);
            }
            what = what.push(piece);
        }
    }
    let what = what.layout(&p, w);
    let comment = (!n.comment.is_empty()).then(|| Text::new(format!("“{}”", n.comment)).size(13.0).lines(2).layout(&p, w));
    let tall = what.size().y.ceil() + comment.as_ref().map_or(0.0, |c| 4.0 + c.size().y.ceil()) + 4.0 + line(12.0);
    let (rect, r) = ui.allocate_exact_size(vec2(width, (tall + 24.0).max(76.0)), Sense::click());
    if !ui.is_rect_visible(rect) {
        return;
    }
    let user = user.filter(|u| !system && !u.username.is_empty());
    let r = if system { r } else { r.on_hover_cursor(CursorIcon::PointingHand) };
    let fill = if r.contains_pointer() {
        t.surface_hover
    } else if n.read {
        Color32::TRANSPARENT
    } else {
        t.accent_at(0.06)
    };
    p.rect_filled(rect, 12.0, fill);

    let c = rect.left_center() + vec2(38.0, 0.0);
    if system {
        p.circle_filled(c, 24.0, t.surface_hi);
        Icon::new("bell").size(22.0).color(t.text_dim).paint(&p, c);
    } else {
        Avatar::new(n.user.as_ref().map_or("", |u| &u.user.avatar)).size(48.0).paint(&p, c, cx);
        let b = c + Vec2::splat(16.0);
        let (icon, fill, color) = match n.kind {
            NoticeKind::Like => ("heart", t.like, Color32::WHITE),
            NoticeKind::Comment => ("message", rgb(0x7c3aed), Color32::WHITE),
            NoticeKind::Mention => ("user", rgb(0x7c3aed), Color32::WHITE),
            NoticeKind::Follow => ("user", t.cyan, rgb(0x09090b)),
            _ => ("bell", rgb(0x7c3aed), Color32::WHITE),
        };
        paint::rect(&p, Rect::from_center_size(b, Vec2::splat(22.0)), 11.0, fill, Stroke::new(2.0, t.bg));
        Icon::new(icon).size(11.0).stroke(2.6).color(color).filled(n.kind == NoticeKind::Like).paint(&p, b);
    }

    let x = rect.left() + 76.0;
    let mut y = rect.center().y - tall / 2.0;
    y += text::put(&p, pos2(x, y), Align2::LEFT_TOP, what).height().ceil() + 4.0;
    if let Some(g) = comment {
        y += text::put(&p, pos2(x, y), Align2::LEFT_TOP, g).height().ceil() + 4.0;
    }
    let small = text::font(12.0, Regular);
    let when = text::draw(&p, pos2(x, y), Align2::LEFT_TOP, &ago(n.time, now), small.clone(), t.text_mute);
    if n.kind == NoticeKind::Follow {
        let following = n.user.as_ref().is_some_and(|u| u.following);
        let (s, color) = if following { (tr!("Se siguen mutuamente"), t.cyan_text) } else { (tr!("Te sigue"), t.text_mute) };
        text::draw(&p, pos2(when.right() + 10.0, y), Align2::LEFT_TOP, s, small, color);
    }

    if let Some(v) = thumb {
        let at = Rect::from_center_size(pos2(rect.right() - 36.0, rect.center().y), vec2(44.0, 58.0));
        p.rect_filled(at, 6.0, t.surface_hi);
        cx.images.paint(&p, &v.cover, at, 6.0);
        if touch(ui, at, r.id.with("video")).clicked() {
            ui.ctx().open_url(egui::OpenUrl::new_tab(format!("https://www.tiktok.com/@{}/video/{}", v.author, v.id)));
            return;
        }
    } else if !n.read {
        p.circle_filled(pos2(rect.right() - 19.0, rect.center().y), 5.0, t.accent);
    }
    if r.clicked()
        && let Some(u) = user
    {
        cx.go(Go::user(u));
    }
}

impl Page for Notices {
    fn active(&mut self, on: bool, cx: &mut AppCtx) {
        if on {
            self.load(true, cx);
        }
    }

    fn event(&mut self, e: &Event, cx: &mut AppCtx) {
        if matches!(e, Event::Recovered) && !self.error.is_empty() {
            self.load(self.list.is_empty(), cx);
        }
        match e {
            Event::Api(lk_api::Event::NotificationsReceived { group, tag, items, has_more, max_time })
                if tag == "page" && *group == self.group =>
            {
                (self.loading, self.more) = (false, *has_more);
                if *max_time > 0 {
                    self.max_time = *max_time;
                }
                self.list.extend(items.iter().filter(|n| self.seen.insert(n.nid.clone())).cloned());
                cx.clients.api.fetch_notice_count();
            }
            Event::Api(lk_api::Event::NotificationsError { group, tag, message }) if tag == "page" && *group == self.group => {
                self.loading = false;
                self.error = if message.is_empty() { tr!("TikTok no respondió").into() } else { message.clone() };
            }
            _ => {}
        }
    }

    fn ui(&mut self, ui: &mut Ui, cx: &mut AppCtx) {
        let page = ui.max_rect();
        let height = self.header(ui, page, cx);
        let area = page.with_min_y(page.top() + height);
        if self.list.is_empty() {
            if self.loading {
                Spinner::new().size(32.0).paint(ui.painter(), area.center());
            } else {
                let title = if self.error.is_empty() {
                    tr!("No hay notificaciones aquí")
                } else {
                    tr!("No se pudieron cargar las notificaciones")
                };
                if empty(ui, area, "bell", title, &self.error) {
                    self.load(true, cx);
                }
            }
            return;
        }
        let now = SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_secs() as i64);
        let column = Rect::from_center_size(area.center(), vec2((area.width() - 48.0).min(720.0), area.height()));
        let again = self.error.is_empty() || ui.input(|i| i.smooth_scroll_delta().y != 0.0);
        let out = place(ui, ("lista", self.group), column, |ui| {
            ui.shrink_clip_rect(column);
            let list = List::new("avisos", self.list.len()).of(self.turn).estimate(76.0).spacing(2.0).margin(0.0, 10.0);
            list.footer(if self.loading { 70.0 } else { 14.0 }).show(ui, |ui, i| row(ui, &self.list[i], now, cx))
        });
        if self.loading && out.last + 1 == self.list.len() {
            Spinner::new().size(22.0).paint(ui.painter(), pos2(column.center().x, column.bottom() - 52.0));
        }
        if out.near_end && self.more && !self.loading && again {
            self.load(false, cx);
        }
    }

    fn dev(&mut self, act: &str, cx: &mut AppCtx) -> Option<u32> {
        match act.split_once(':').unwrap_or((act, "")) {
            ("group", n) => {
                self.group = n.parse().unwrap_or(500);
                self.load(true, cx);
            }
            ("count", _) => println!("dev: {} avisos, más {}", self.list.len(), self.more),
            _ => return None,
        }
        Some(4000)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hace_cuanto() {
        let now = 1_800_000_000;
        assert_eq!(
            [0, now - 59, now - 3599, now - 86_399, now - 604_799, now - 2_591_999].map(|t| ago(t, now)),
            ["", "ahora", "hace 59 min", "hace 23 h", "hace 6 d", "hace 4 sem"]
        );
        assert_eq!(ago(1_763_000_000, now), lk_lang::day_month(1_763_000_000_000, true));
    }

    #[test]
    fn la_frase_entera() {
        assert_eq!(phrase("like_video", "Ana", 0, ""), "Ana le gustó tu video");
        assert_eq!(phrase("like_comment", "Ana", 1, ""), "Ana y 1 persona más le gustó tu comentario");
        assert_eq!(phrase("comment", "Ana", 3, ""), "Ana y 3 personas más comentó tu video");
        assert_eq!(phrase("", "Ana", 0, "hizo algo"), "Ana hizo algo");
        lk_lang::only_here(Some("ja"));
        assert!(phrase("follow", "Ana", 0, "").contains("Ana"));
        lk_lang::only_here(None);
    }

    #[test]
    fn cada_grupo_lo_suyo() {
        let ctx = egui::Context::default();
        crate::install(&ctx);
        let mut cx = AppCtx::offline(&ctx);
        let mut n = Notices {
            group: 2,
            list: vec![],
            seen: HashSet::new(),
            loading: true,
            more: false,
            max_time: 0,
            turn: 0,
            error: String::new(),
        };
        let mut arrive = |n: &mut Notices, group, tag: &str, ids: &[&str]| {
            let items = ids.iter().map(|i| Notice { nid: i.to_string(), ..Default::default() }).collect();
            n.event(
                &Event::Api(lk_api::Event::NotificationsReceived { group, tag: tag.into(), items, has_more: true, max_time: 9 }),
                &mut cx,
            );
        };
        arrive(&mut n, 500, "page", &["1"]);
        arrive(&mut n, 2, "poll", &["1"]);
        assert!(n.loading && n.list.is_empty());
        arrive(&mut n, 2, "page", &["1", "2"]);
        arrive(&mut n, 2, "page", &["2", "3"]);
        assert_eq!((n.list.len(), n.more, n.max_time, n.loading), (3, true, 9, false));
    }
}
