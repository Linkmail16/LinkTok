use super::kit;
use super::model::or;
use crate::app::AppCtx;
use crate::clients::Event;
use crate::components::{Avatar, List, LkButton, LkInput, Modal, Spinner, at, touch_as, turn};
use crate::icons::Icon;
use crate::paint;
use crate::text::{self, Bold, Regular, SemiBold};
use crate::theme::theme;
use egui::{Align2, Color32, Rect, Sense, Stroke, Ui, pos2, vec2};
use lk_dm::Member;
use lk_lang::tr;
use lk_model::{SearchResults, User};
use std::collections::HashSet;
use std::time::Duration;

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Person {
    pub uid: String,
    pub username: String,
    pub nickname: String,
    pub avatar: String,
    pub group_nick: String,
}

impl Person {
    pub fn name(&self) -> &str {
        or(or(&self.group_nick, &self.nickname), or(&self.username, tr!("…")))
    }
}

impl From<&User> for Person {
    fn from(u: &User) -> Self {
        Self {
            uid: u.uid.clone(),
            username: u.username.clone(),
            nickname: u.nickname.clone(),
            avatar: u.avatar.clone(),
            ..Default::default()
        }
    }
}

impl From<&Member> for Person {
    fn from(m: &Member) -> Self {
        Self { group_nick: m.group_nick.clone(), ..Self::from(&m.user) }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub enum Asked {
    Chat,
    Group,
    Add { conv_id: String },
    Whisper { except: bool },
}

pub struct Choice {
    pub asked: Asked,
    pub title: String,
    pub action: &'static str,
    pub multi: bool,
    pub ask_name: bool,
    pub exclude: Vec<String>,
    pub people: Option<Vec<Person>>,
    pub picked: Vec<Person>,
}

impl Choice {
    pub fn new(asked: Asked) -> Self {
        Self {
            asked,
            title: String::new(),
            action: tr!("Listo"),
            multi: true,
            ask_name: false,
            exclude: Vec::new(),
            people: None,
            picked: Vec::new(),
        }
    }
}

#[derive(Default)]
pub struct PeoplePicker {
    now: Option<Choice>,
    friends: Vec<Person>,
    chats: Vec<Person>,
    found: Vec<Person>,
    list: Vec<Person>,
    filter: String,
    name: String,
    searching: bool,
    focus: bool,
    later: Option<f64>,
    turn: u64,
}

impl PeoplePicker {
    pub fn choose(&mut self, c: Choice, cx: &AppCtx) {
        if c.people.is_none() {
            if self.friends.is_empty() {
                cx.clients.api.fetch_mention_candidates();
            }
            let chats = cx.clients.dm.conversations().into_iter().filter(|c| !c.is_group && c.name != "…");
            self.chats = chats
                .map(|c| Person { uid: c.peer_uid, username: c.username, nickname: c.name, avatar: c.avatar, ..Default::default() })
                .collect();
        }
        (self.now, self.turn) = (Some(c), turn());
        self.found.clear();
        self.filter.clear();
        self.name.clear();
        (self.searching, self.focus, self.later) = (false, true, None);
        self.fill(cx);
        cx.ctx.request_repaint();
    }

    pub fn forget_whisper(&mut self) {
        if self.now.as_ref().is_some_and(|c| matches!(c.asked, Asked::Whisper { .. })) {
            self.close();
        }
    }

    pub fn close(&mut self) {
        self.now = None;
        self.list = Vec::new();
    }

    fn fill(&mut self, cx: &AppCtx) {
        let Some(c) = &self.now else { return };
        let q = self.filter.trim().to_lowercase();
        let q = q.strip_prefix('@').unwrap_or(&q);
        let own = cx.clients.dm.own_uid();
        let mut seen: HashSet<&str> = c.exclude.iter().map(String::as_str).chain([own.as_str(), ""]).collect();
        let hit = |p: &Person| q.is_empty() || format!("{} {}", p.nickname, p.username).to_lowercase().contains(q);
        let mut out = Vec::new();
        let near = match &c.people {
            Some(p) => p.iter().chain(&[]),
            None => self.chats.iter().chain(&self.friends),
        };
        for p in near.filter(|p| hit(p)) {
            if seen.insert(&p.uid) {
                out.push(p.clone());
            }
        }
        if c.people.is_none() && !q.is_empty() {
            for p in &self.found {
                if seen.insert(&p.uid) {
                    out.push(p.clone());
                }
            }
        }
        self.list = out;
    }

    pub fn event(&mut self, e: &Event, cx: &AppCtx) {
        if self.now.is_none() {
            return;
        }
        let mine = |keyword: &str, kind: &str| kind == "users" && keyword == self.filter.trim();
        match e {
            Event::Api(lk_api::Event::MentionCandidatesReceived(users)) => self.friends = users.iter().map(Person::from).collect(),
            Event::Api(lk_api::Event::SearchReceived { keyword, kind, results: SearchResults::Users(u), .. }) if mine(keyword, kind) => {
                self.searching = false;
                self.found = u.iter().map(|u| Person::from(&u.user)).collect();
            }
            Event::Api(lk_api::Event::SearchError { keyword, kind, .. }) if mine(keyword, kind) => self.searching = false,
            _ => return,
        }
        self.fill(cx);
    }

    pub fn show(&mut self, cx: &AppCtx) -> Option<(Asked, Vec<Person>, String)> {
        self.now.as_ref()?;
        let ctx = cx.ctx.clone();
        if let Some(at) = self.later {
            let left = at - ctx.time();
            if left > 0.0 {
                ctx.request_repaint_after(Duration::from_secs_f64(left));
            } else {
                self.later = None;
                let q = self.filter.trim();
                if q.chars().count() > 1 && self.now.as_ref().is_some_and(|c| c.people.is_none()) {
                    self.searching = true;
                    cx.clients.api.fetch_search(q, "users", 0, "");
                }
            }
        }
        let (mut open, mut done) = (true, false);
        let height = (ctx.content_rect().height() - 60.0).min(600.0);
        Modal::new("personas").width(400.0).style(18.0, 18.0).show(&ctx, &mut open, |ui| {
            let (r, _) = ui.allocate_exact_size(vec2(ui.available_width(), height - 36.0), Sense::hover());
            match self.content(ui, r, cx) {
                Some(true) => done = true,
                Some(false) => self.close(),
                None => {}
            }
        });
        if done {
            let c = self.now.take()?;
            self.close();
            return Some((c.asked, c.picked, self.name.trim().to_owned()));
        }
        if !open {
            self.close();
        }
        None
    }

    fn content(&mut self, ui: &mut Ui, r: Rect, cx: &AppCtx) -> Option<bool> {
        let t = theme();
        let c = self.now.as_mut()?;
        let p = ui.painter().clone();
        let head = text::elide(&p, r.min, Align2::LEFT_TOP, &c.title, text::font(17.0, Bold), t.text, r.width() - 34.0);
        if kit::close_x(ui, pos2(r.right() - 9.0, head.center().y)) {
            return Some(false);
        }
        let mut y = head.bottom() + 14.0;
        let line = |y: f32| Rect::from_min_size(pos2(r.left(), y), vec2(r.width(), 46.0));
        if c.ask_name {
            at(ui, line(y), |ui| LkInput::new(&mut self.name).hint(tr!("Nombre del grupo (opcional)")).limit(50).width(r.width()).show(ui));
            y += 44.0 + 8.0;
        }
        let hint = if c.people.is_some() { tr!("Buscar") } else { tr!("Buscar por nombre o @usuario") };
        let search =
            ui.push_id("buscar", |ui| at(ui, line(y), |ui| LkInput::new(&mut self.filter).hint(hint).width(r.width()).show(ui))).inner;
        if std::mem::take(&mut self.focus) {
            search.request_focus();
        }
        let mut refill = false;
        if search.changed() {
            self.found.clear();
            (self.searching, refill) = (false, true);
            self.later = Some(ui.ctx().time() + 0.6);
        }
        y += 44.0;

        let mut toggle: Option<Person> = None;
        if !c.picked.is_empty() {
            y += 10.0;
            let mut x = r.left();
            for (i, who) in c.picked.iter().enumerate() {
                let g = text::galley(&p, or(&who.nickname, &who.username), text::font(12.0, Regular), t.text, 130.0, 1);
                let w = g.size().x + 34.0;
                if x > r.left() && x + w > r.right() {
                    (x, y) = (r.left(), y + 34.0);
                }
                let b = Rect::from_min_size(pos2(x, y), vec2(w, 28.0));
                let hit = touch_as(ui, b, ("elegido", i));
                p.rect_filled(b, 14.0, if hit.hovered() { t.surface_hover } else { t.surface_hi });
                text::put(&p, pos2(x + 11.0, b.center().y), Align2::LEFT_CENTER, g);
                Icon::new("x").size(10.0).color(t.text_dim).paint(&p, pos2(b.right() - 14.0, b.center().y));
                if hit.clicked() {
                    toggle = Some(who.clone());
                }
                x += w + 6.0;
            }
            y += 28.0;
        }

        let mut done = false;
        let bottom = r.bottom() - if c.multi { 56.0 } else { 0.0 };
        let area = Rect::from_min_max(pos2(r.left(), y + 8.0), pos2(r.right(), bottom));
        let footer = if self.searching || self.list.is_empty() { 56.0 } else { 0.0 };
        let list = &self.list;
        let out = at(ui, area, |ui| {
            ui.set_clip_rect(area);
            List::new("personas", list.len()).of((self.turn, &self.filter)).estimate(54.0).footer(footer).show(ui, |ui, i| {
                let who = &list[i];
                let (row, _) = ui.allocate_exact_size(vec2(ui.available_width(), 54.0), Sense::hover());
                let hit = touch_as(ui, row, "persona");
                let p = ui.painter();
                if hit.hovered() {
                    p.rect_filled(row, 10.0, t.surface_hover);
                }
                let cy = row.center().y;
                Avatar::new(&who.avatar).size(40.0).paint(p, pos2(row.left() + 26.0, cy), cx);
                let (x, w) = (row.left() + 56.0, row.width() - 56.0 - if c.multi { 44.0 } else { 22.0 });
                let up = if who.username.is_empty() { 0.0 } else { 8.0 };
                text::elide(
                    p,
                    pos2(x, cy - up),
                    Align2::LEFT_CENTER,
                    or(&who.nickname, &who.username),
                    text::font(14.0, SemiBold),
                    t.text,
                    w,
                );
                if up > 0.0 {
                    text::elide(
                        p,
                        pos2(x, cy + 9.0),
                        Align2::LEFT_CENTER,
                        &format!("@{}", who.username),
                        text::font(12.0, Regular),
                        t.text_mute,
                        w,
                    );
                }
                if c.multi {
                    let on = c.picked.iter().any(|p| p.uid == who.uid);
                    let m = Rect::from_center_size(pos2(row.right() - 23.0, cy), vec2(22.0, 22.0));
                    let (fill, border) = if on { (t.accent, t.accent) } else { (Color32::TRANSPARENT, t.text_mute) };
                    paint::rect(p, m, 11.0, fill, Stroke::new(1.0, border));
                    if on {
                        Icon::new("check").size(12.0).stroke(3.0).color(Color32::WHITE).paint(p, m.center());
                    }
                }
                if hit.clicked() {
                    toggle = Some(who.clone());
                }
            })
        });
        if footer > 0.0 {
            let at = pos2(area.center().x, area.top() + self.list.len() as f32 * 54.0 - out.offset + 28.0);
            let p = ui.painter().with_clip_rect(area);
            if self.searching {
                Spinner::new().size(22.0).paint(&p, at);
            } else {
                text::draw(&p, at, Align2::CENTER_CENTER, tr!("Sin resultados"), text::font(13.0, Regular), t.text_mute);
            }
        }
        if let Some(who) = toggle {
            if !c.multi {
                c.picked = vec![who];
                return Some(true);
            }
            match c.picked.iter().position(|p| p.uid == who.uid) {
                Some(i) => _ = c.picked.remove(i),
                None => c.picked.push(who),
            }
        }
        if c.multi {
            let n = c.picked.len();
            let label = if n > 1 { format!("{} ({n})", c.action) } else { c.action.to_owned() };
            let b = Rect::from_min_size(pos2(r.left(), r.bottom() - 44.0), vec2(r.width(), 44.0));
            done = at(ui, b, |ui| ui.add(LkButton::new(&label).width(r.width()).enabled(n > 0).faded(0.45))).clicked();
        }
        if refill {
            self.fill(cx);
        }
        done.then_some(true)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sin_repetidos_ni_excluidos() {
        let ctx = egui::Context::default();
        let cx = AppCtx::offline(&ctx);
        let who =
            |uid: &str, name: &str| Person { uid: uid.into(), nickname: name.into(), username: name.to_lowercase(), ..Default::default() };
        let mut p = PeoplePicker::default();
        p.choose(Choice { exclude: vec!["3".into()], ..Choice::new(Asked::Group) }, &cx);
        p.chats = vec![who("1", "Ana"), who("2", "Luis")];
        p.friends = vec![who("2", "Luis"), who("3", "Eva"), who("4", "Anabel")];
        p.fill(&cx);
        let names = |p: &PeoplePicker| p.list.iter().map(|p| p.nickname.clone()).collect::<Vec<_>>();
        assert_eq!(names(&p), ["Ana", "Luis", "Anabel"]);
        p.filter = "@ana".into();
        p.found = vec![who("9", "Otra"), who("1", "Ana")];
        p.fill(&cx);
        assert_eq!(names(&p), ["Ana", "Anabel", "Otra"]);
    }
}
