use super::chat::called;
use super::outlined;
use crate::anim::{self, Ease};
use crate::app::AppCtx;
use crate::icons::Icon;
use crate::pages::live::turned_rect;
use crate::player::Player;
use crate::text::{self, SemiBold};
use crate::theme::{argb, rgb};
use crossbeam_channel::{Receiver, Sender, unbounded};
use egui::{Align2, Color32, CursorIcon, Painter, Pos2, Rect, Sense, Stroke, StrokeKind, Ui, Vec2, pos2, vec2};
use lk_lang::tr;
use lk_live::{Guest, GuestInfo, Seat, guest_info};
use lk_model::User;
use std::collections::{HashMap, HashSet};

const GONE: f64 = 5.0;
const ASK_AGAIN: f64 = 10.0;

struct Cell {
    seat: Seat,
    talking: bool,
    covered: bool,
}

pub(super) struct Guests {
    tx: Sender<(i64, Vec<u8>)>,
    rx: Receiver<(i64, Vec<u8>)>,
    cells: Vec<Cell>,
    people: HashMap<String, Guest>,
    asked: HashMap<String, f64>,
    circles: bool,
    seen: f64,
}

impl Default for Guests {
    fn default() -> Self {
        let (tx, rx) = unbounded();
        Self { tx, rx, cells: Vec::new(), people: HashMap::new(), asked: HashMap::new(), circles: false, seen: 0.0 }
    }
}

#[derive(Debug, PartialEq)]
enum Ask {
    Room(String),
    Host(String, String),
}

fn covered(s: &Seat, all: &[Seat]) -> bool {
    all.iter().any(|o| {
        o.id != s.id
            && o.w * o.h < s.w * s.h * 0.6
            && o.x < s.x + s.w * 0.75
            && o.x + o.w > s.x
            && o.y < s.y + s.h
            && o.y + o.h > s.y + s.h * 0.8
    })
}

fn coins(n: i64) -> String {
    match n {
        1_000_000.. => format!("{:.1}M", n as f64 / 1e6),
        1000.. => format!("{:.1}K", n as f64 / 1e3),
        _ => n.to_string(),
    }
}

impl Guests {
    pub fn listen(&mut self, player: &Player) {
        *self = Self::default();
        player.on_sei(self.tx.clone());
    }

    pub fn clear(&mut self) {
        self.cells.clear();
        self.people.clear();
        self.asked.clear();
        self.seen = 0.0;
    }

    pub fn entered(&mut self) {
        self.asked.clear();
    }

    pub fn received(&mut self, people: &HashMap<String, Guest>) {
        self.people.extend(people.iter().map(|(k, v)| (k.clone(), v.clone())));
    }

    pub fn paid(&mut self, coins: &HashMap<String, i64>) {
        for g in self.people.values_mut() {
            if let Some(n) = coins.get(&g.user.uid) {
                g.coins = *n;
            }
        }
    }

    fn apply(&mut self, info: GuestInfo, room: &str, now: f64) -> Vec<Ask> {
        let (layout, seats) = match info {
            GuestInfo::End => {
                self.clear();
                return Vec::new();
            }
            GuestInfo::Talk(who) => {
                self.cells.iter_mut().for_each(|c| c.talking = !c.seat.muted && who.contains_key(&c.seat.id));
                return Vec::new();
            }
            GuestInfo::Seats { layout, seats } => (layout, seats),
        };
        self.seen = now;
        self.circles = layout.len() == 4 && layout.starts_with('3');
        let (mut ask, mut rooms) = (Vec::new(), HashSet::new());
        let mut cells = Vec::new();
        for s in &seats {
            if s.w > 0.9 && s.h > 0.9 {
                continue;
            }
            let before = self.cells.iter().find(|c| c.seat.id == s.id).map(|c| c.talking);
            cells.push(Cell { talking: !s.muted && before.unwrap_or(s.talk), covered: covered(s, &seats), seat: s.clone() });
            if !self.people.contains_key(&s.id) && self.asked.get(&s.id).is_none_or(|t| now - t > ASK_AGAIN) {
                self.asked.insert(s.id.clone(), now);
                if !s.room.is_empty() && s.room != room && s.id.ends_with("_0") {
                    ask.push(Ask::Host(s.id.clone(), s.room.clone()));
                } else if rooms.insert(s.room.clone()) {
                    ask.push(Ask::Room(if s.room == room { String::new() } else { s.room.clone() }));
                }
            }
        }
        cells.sort_by(|a, b| (b.seat.w * b.seat.h).total_cmp(&(a.seat.w * a.seat.h)));
        self.cells = cells;
        ask
    }

    pub fn tick(&mut self, room: &str, now: f64, cx: &AppCtx) {
        let fresh: Vec<GuestInfo> = self.rx.try_iter().filter_map(|(_, data)| guest_info(&data)).collect();
        for info in fresh {
            for ask in self.apply(info, room, now) {
                match ask {
                    Ask::Room(other) => cx.clients.live.fetch_guests(room, &other),
                    Ask::Host(seat, other) => cx.clients.live.fetch_cohost(room, &seat, &other),
                }
            }
        }
        if self.seen > 0.0 && now - self.seen > GONE {
            self.clear();
        }
    }

    pub fn show(&self, ui: &Ui, video: Rect, turn: u32) -> Option<User> {
        let mut hit = None;
        for c in &self.cells {
            let (s, who) = (&c.seat, self.people.get(&c.seat.id));
            let at = turned_rect(Rect::from_min_size(pos2(s.x, s.y), vec2(s.w, s.h)), turn);
            let r = Rect::from_min_size(video.min + at.min.to_vec2() * video.size(), at.size() * video.size());
            let m = who.filter(|w| !w.user.uid.is_empty()).map(|_| {
                ui.interact(r, ui.unique_id().with(("invitado", &s.id)), Sense::click()).on_hover_cursor(CursorIcon::PointingHand)
            });
            let hot = m.as_ref().is_some_and(|m| m.hovered());
            let name = who.map_or("", |w| called(&w.user));
            let paid = who.map_or(0, |w| w.coins);
            if self.circles {
                c.voice(ui.painter(), r, name, paid, hot)
            } else {
                c.camera(ui, r, name, paid, hot)
            }
            if m.is_some_and(|m| m.clicked()) {
                hit = who.map(|w| w.user.clone());
            }
        }
        hit
    }

    pub fn pretend(&mut self) {
        let person = |name: &str, coins| Guest { user: User { uid: "1".into(), nickname: name.into(), ..Default::default() }, coins };
        let names = [("a", "Ana", 0), ("b", "Leo", 1200), ("c", "Un nombre bastante largo para su sitio", 0), ("d", "Mia", 35)];
        self.people = names.map(|(id, name, coins)| (id.to_owned(), person(name, coins))).into();
        let grid = |(i, (id, ..)): (usize, (&str, &str, i64))| {
            let (x, y) = ((i % 2) as f32 * 0.4 + 0.1, (i / 2) as f32 * 0.3 + 0.2);
            serde_json::json!({ "uid_str": id, "x": x, "y": y, "w": 0.4, "h": 0.25, "mute_a": i == 1, "talk": i % 3 == 0 })
        };
        let grids: Vec<_> = names.into_iter().enumerate().map(grid).collect();
        let data = serde_json::json!({ "app_data": { "channel_id": "", "anchor_link_mic_id": "a", "DSLData": { "layoutId": "3001" }, "grids": grids } });
        let _ = self.tx.send((0, data.to_string().into_bytes()));
    }

    pub fn nth(&self, n: usize) -> Option<User> {
        println!(
            "dev: {} invitados, {} con nombre",
            self.cells.len(),
            self.cells.iter().filter(|c| self.people.contains_key(&c.seat.id)).count()
        );
        self.people.get(&self.cells.get(n)?.seat.id).map(|g| g.user.clone())
    }
}

impl Cell {
    fn voice(&self, p: &Painter, r: Rect, name: &str, paid: i64, hot: bool) {
        let side = r.width().min(r.height()) * 0.571;
        let face = Rect::from_min_size(pos2(r.center().x - side / 2.0, r.top()), Vec2::splat(side));
        if self.talking {
            waves(p, face.center(), side / 2.0);
        }
        if self.talking || hot {
            p.circle_stroke(
                face.center(),
                side / 2.0 - 1.0,
                Stroke::new(2.0, if self.talking { Color32::WHITE } else { argb(0x80ffffff) }),
            );
        }
        if self.seat.muted {
            let c = face.max - Vec2::splat(11.0);
            p.circle_filled(c, 11.0, argb(0xb3000000));
            Icon::new("mic-off").size(12.0).color(Color32::WHITE).paint(p, c);
        }
        let x = r.center().x;
        let mut y = face.bottom() + 5.0;
        if !name.is_empty() {
            y = outlined(p, pos2(x, y), Align2::CENTER_TOP, name, text::font(13.0, SemiBold), argb(0x66000000), r.width() - 4.0).bottom()
                + 1.0;
        }
        if self.seat.host {
            outlined(p, pos2(x, y), Align2::CENTER_TOP, tr!("Anfitrión"), text::font(11.0, SemiBold), argb(0x66000000), r.width() - 4.0);
        } else if !name.is_empty() {
            let w = coins_width(p, paid);
            coins_at(p, pos2(x - w / 2.0, y + 7.8), paid);
        }
    }

    fn camera(&self, ui: &Ui, r: Rect, name: &str, paid: i64, hot: bool) {
        let p = ui.painter();
        let show = anim::toggle(ui.ctx(), ui.unique_id().with(("marco", &self.seat.id)), self.talking || hot, 180, Ease::Linear);
        if show > 0.0 {
            let (w, color) = if self.talking { (2.0, rgb(0x25f4ee)) } else { (1.0, argb(0x80ffffff)) };
            p.rect_stroke(r, 4.0, Stroke::new(w, color.gamma_multiply(show)), StrokeKind::Inside);
        }
        if name.is_empty() {
            return;
        }
        let mic = if self.seat.muted { 16.0 } else { 0.0 };
        let pay = if !self.seat.host && paid > 0 && r.width() > 110.0 { coins_width(p, paid) + 5.0 } else { 0.0 };
        let g = text::galley(p, name, text::font(12.0, SemiBold), Color32::WHITE, r.width() - 26.0 - mic - pay, 1);
        let w = (mic + g.size().x + pay + 14.0).min(r.width() - 12.0);
        let y = if self.covered { r.top() + 6.0 } else { r.bottom() - 28.0 };
        let tag = Rect::from_min_size(pos2(r.left() + 6.0, y), vec2(w, 22.0));
        let p = p.with_clip_rect(tag.intersect(p.clip_rect()));
        p.rect_filled(tag, 11.0, argb(0x80000000));
        let mut x = tag.left() + 7.0;
        if self.seat.muted {
            Icon::new("mic-off").size(11.0).color(Color32::WHITE).paint(&p, pos2(x + 5.5, tag.center().y));
            x += mic;
        }
        x = text::put(&p, pos2(x, tag.center().y), Align2::LEFT_CENTER, g).right() + 5.0;
        if pay > 0.0 {
            coins_at(&p, pos2(x, tag.center().y), paid);
        }
    }
}

fn waves(p: &Painter, c: Pos2, radius: f32) {
    let t = (p.ctx().time() / 1.35).fract() as f32 * 1.35;
    for delay in [0.0, 0.45] {
        let k = (t - delay) / 0.9;
        if (0.0..1.0).contains(&k) {
            let e = Ease::OutQuad.at(k);
            p.circle_stroke(c, radius * (1.02 + 0.22 * e) - 1.0, Stroke::new(2.0, Color32::WHITE.gamma_multiply(0.75 * (1.0 - e))));
        }
    }
    anim::keep(p.ctx());
}

fn coins_width(p: &Painter, n: i64) -> f32 {
    14.0 + text::width(p, &coins(n), text::font(12.0, SemiBold))
}

fn coins_at(p: &Painter, at: Pos2, n: i64) {
    let c = at + vec2(5.5, 0.0);
    p.circle_filled(c, 5.5, rgb(0x20b8f0));
    p.circle_filled(c, 2.5, Color32::WHITE);
    outlined(p, at + vec2(14.0, 0.0), Align2::LEFT_CENTER, &coins(n), text::font(12.0, SemiBold), argb(0x66000000), f32::INFINITY);
}

#[cfg(test)]
mod tests {
    use super::*;

    fn seat(id: &str, room: &str, [x, y, w, h]: [f32; 4]) -> Seat {
        Seat { id: id.into(), room: room.into(), x, y, w, h, ..Default::default() }
    }

    #[test]
    fn a_quien_se_pregunta_y_quien_habla() {
        let mut g = Guests::default();
        let seats = vec![
            seat("1_0", "9", [0.0, 0.0, 1.0, 1.0]),
            seat("2_5", "9", [0.7, 0.1, 0.25, 0.2]),
            Seat { talk: true, ..seat("3_5", "9", [0.7, 0.3, 0.25, 0.2]) },
            seat("4_0", "8", [0.0, 0.0, 0.5, 0.5]),
            seat("5_7", "8", [0.0, 0.5, 0.5, 0.5]),
        ];
        let info = |seats: &[Seat]| GuestInfo::Seats { layout: "3001".into(), seats: seats.to_vec() };
        let ask = g.apply(info(&seats), "9", 100.0);
        assert_eq!(ask, [Ask::Room(String::new()), Ask::Host("4_0".into(), "8".into()), Ask::Room("8".into())]);
        assert!(g.circles && g.cells.len() == 4 && g.cells.last().unwrap().seat.w < 0.3);
        assert!(g.apply(info(&seats), "9", 105.0).is_empty());
        assert_eq!(g.apply(info(&seats), "9", 111.0).len(), 3);

        let talking = |g: &Guests| g.cells.iter().filter(|c| c.talking).map(|c| c.seat.id.clone()).collect::<Vec<_>>();
        assert_eq!(talking(&g), ["3_5"]);
        g.apply(GuestInfo::Talk([("2_5".into(), 40), ("4_0".into(), 9)].into()), "9", 112.0);
        assert_eq!(talking(&g), ["4_0", "2_5"]);
        let mut quiet = seats.clone();
        quiet[1].muted = true;
        g.apply(info(&quiet), "9", 113.0);
        assert_eq!(talking(&g), ["4_0"]);
        g.apply(GuestInfo::End, "9", 114.0);
        assert!(g.cells.is_empty() && g.asked.is_empty());
    }

    #[test]
    fn monedas_y_esquinas_tapadas() {
        assert_eq!([999, 1000, 1240, 2_000_000].map(coins), ["999", "1.0K", "1.2K", "2.0M"]);
        let big = seat("1", "9", [0.0, 0.0, 0.8, 1.0]);
        let small = seat("2", "9", [0.1, 0.8, 0.2, 0.2]);
        let all = [big.clone(), small.clone()];
        assert!(covered(&big, &all) && !covered(&small, &all));
        let mut g = Guests::default();
        let user = User { uid: "7".into(), ..Default::default() };
        g.received(&[("5_1".to_owned(), Guest { user, coins: 3 })].into());
        g.paid(&[("7".to_owned(), 90), ("8".to_owned(), 1)].into());
        assert_eq!(g.people["5_1"].coins, 90);
    }
}
