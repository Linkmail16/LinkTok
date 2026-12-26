use super::explore::kit::{Arrows, Part, Strip, Tiles, TilesOut, Viewer, columns, empty, line, place, retry, rule, tabs, underline};
use super::live::{Peek, live_card, live_card_height};
use crate::app::{AppCtx, Go, Page};
use crate::clients::Event;
use crate::components::{Avatar, FollowButton, List, SearchBox, Spinner, UserRow, VideoThumb, touch_as, turn, verified};
use crate::icons::Icon;
use crate::shared::FeedAction;
use crate::state::format_count;
use crate::text::{self, Bold, Regular, SemiBold};
use crate::theme::theme;
use egui::{Align2, Rect, Ui, pos2, vec2};
use lk_api::Event as Api;
use lk_lang::tr;
use lk_model::{LiveRoom, SearchResults, UserEntry};
use std::collections::HashSet;

const HEADER: f32 = 124.0;
const KINDS: [&str; 4] = ["videos", "users", "photo", "live"];

#[derive(Default)]
struct Source {
    started: bool,
    loading: bool,
    more: bool,
    error: String,
    offset: i32,
    search_id: String,
    seen: HashSet<String>,
}

impl Source {
    fn wants(&self, left: f32, near: f32, moved: bool) -> bool {
        left < near && self.more && !self.loading && (self.error.is_empty() || moved)
    }
}

struct Top {
    user: UserEntry,
    videos: Viewer,
    cursor: String,
    strip: Strip,
}

struct Search {
    query: String,
    field: SearchBox,
    tab: usize,
    sources: [Source; 4],
    videos: Viewer,
    photos: Viewer,
    users: Vec<UserEntry>,
    rooms: Vec<LiveRoom>,
    top: Option<Top>,
    peek: Peek,
    turn: u64,
}

pub(crate) fn new(query: &str, cx: &mut AppCtx) -> Box<dyn Page> {
    let mut s = Search {
        query: String::new(),
        field: SearchBox::default(),
        tab: 0,
        sources: Default::default(),
        videos: Viewer::default(),
        photos: Viewer::default(),
        users: Vec::new(),
        rooms: Vec::new(),
        top: None,
        peek: Peek::default(),
        turn: 0,
    };
    s.field.height = 44.0;
    s.run(query, cx);
    Box::new(s)
}

impl Search {
    fn run(&mut self, q: &str, cx: &mut AppCtx) {
        let q = q.trim();
        if q.is_empty() {
            return;
        }
        for v in self.viewers() {
            v.close(cx);
            v.reset();
        }
        self.query = q.into();
        self.field.text = q.into();
        self.sources = Default::default();
        self.users.clear();
        self.rooms.clear();
        self.top = None;
        self.turn = turn();
        self.load(self.tab, cx);
        if self.tab != 0 {
            self.load(0, cx);
        }
    }

    fn viewers(&mut self) -> impl Iterator<Item = &mut Viewer> {
        [&mut self.videos, &mut self.photos].into_iter().chain(self.top.as_mut().map(|t| &mut t.videos))
    }

    fn load(&mut self, tab: usize, cx: &AppCtx) {
        let s = &mut self.sources[tab];
        if s.loading || self.query.is_empty() {
            return;
        }
        (s.started, s.loading) = (true, true);
        s.error.clear();
        cx.clients.api.fetch_search(&self.query, KINDS[tab], s.offset, &s.search_id);
        self.mirror(tab);
    }

    fn mirror(&mut self, tab: usize) {
        let (loading, more) = (self.sources[tab].loading, self.sources[tab].more);
        let m = match tab {
            0 => self.videos.model(),
            2 => self.photos.model(),
            _ => return,
        };
        (m.loading, m.has_more) = (loading, more);
    }

    fn select(&mut self, tab: usize, cx: &AppCtx) {
        self.tab = tab;
        if !self.sources[tab].started {
            self.load(tab, cx);
        }
    }

    fn count(&self, tab: usize) -> usize {
        match tab {
            0 => self.videos.videos().len(),
            1 => self.users.len(),
            2 => self.photos.videos().len(),
            _ => self.rooms.len(),
        }
    }

    fn received(&mut self, tab: usize, results: &SearchResults, next: i32, more: bool, search_id: &str, cx: &AppCtx) {
        let before = self.count(tab);
        let s = &mut self.sources[tab];
        let more = more && next != s.offset;
        (s.loading, s.offset, s.more) = (false, next, more);
        if s.search_id.is_empty() {
            s.search_id = search_id.into();
        }
        match results {
            SearchResults::Users(list) => self.users.extend(list.iter().filter(|u| s.seen.insert(u.user.sec_uid.clone())).cloned()),
            SearchResults::Live(list) => self.rooms.extend(list.iter().filter(|r| s.seen.insert(r.id.clone())).cloned()),
            SearchResults::Videos(list) => {
                let fresh = list.iter().filter(|v| s.seen.insert(v.id.clone())).cloned();
                let to = if tab == 2 { &mut self.photos } else { &mut self.videos };
                to.model().videos.extend(fresh);
            }
        }
        self.mirror(tab);
        if self.count(tab) == before && more {
            self.load(tab, cx);
        }
    }

    fn load_top(&mut self, cx: &AppCtx) {
        let Some(t) = &mut self.top else { return };
        if t.videos.model().loading || t.cursor == "-1" {
            return;
        }
        t.videos.model().loading = true;
        cx.clients.api.fetch_user_videos(&t.user.user.sec_uid, &t.cursor, "search");
    }

    fn top_card(&mut self, ui: &mut Ui, width: f32, cx: &mut AppCtx) -> f32 {
        let Some(top) = &mut self.top else { return 0.0 };
        let t = theme();
        let p = ui.painter().clone();
        let area = Rect::from_min_size(ui.max_rect().min + vec2(8.0, 0.0), vec2(width - 16.0, 0.0));
        let (left, right) = (area.left(), area.right());

        let y = area.top() + 13.0;
        text::draw(&p, pos2(left, y), Align2::LEFT_CENTER, tr!("Usuarios"), text::font(17.0, Bold), t.text);
        let font = text::font(14.0, SemiBold);
        let w = text::width(&p, tr!("Ver más"), font.clone()) + 19.0;
        let more = touch_as(ui, Rect::from_min_max(pos2(right - w, y - 9.5), pos2(right, y + 9.5)), "ver más");
        let color = if more.hovered() { t.text } else { t.text_dim };
        text::draw(&p, pos2(right - w, y), Align2::LEFT_CENTER, tr!("Ver más"), font, color);
        Icon::new("chevron-right").size(15.0).color(color).paint(&p, pos2(right - 7.5, y));

        let u = &top.user.user;
        let row = Rect::from_min_size(area.min + vec2(0.0, 40.0), vec2(area.width(), 80.0));
        Avatar::new(&u.avatar).size(80.0).paint(&p, row.left_center() + vec2(40.0, 0.0), cx);
        let x = left + 96.0;
        let y = row.center().y - (line(17.0) + 2.0 * line(14.0) + 6.0) / 2.0;
        let name = if u.nickname.is_empty() { &u.username } else { &u.nickname };
        let title = text::elide(&p, pos2(x, y), Align2::LEFT_TOP, name, text::font(17.0, Bold), t.text, row.width() - 96.0 - 180.0);
        let mut end = title.right();
        if u.verified {
            verified(&p, pos2(end + 12.5, title.center().y), 15.0);
            end += 20.0;
        }
        if top.user.private {
            Icon::new("lock").size(13.0).stroke(2.4).color(t.text_mute).paint(&p, pos2(end + 11.5, title.center().y));
            end += 18.0;
        }
        let y = y + line(17.0) + 3.0;
        let font = text::font(14.0, Regular);
        let user = text::draw(&p, pos2(x, y), Align2::LEFT_TOP, &u.username, font.clone(), t.text_dim);
        let numbers = tr!("%1 Seguidores  ·  %2 Me gusta", format_count(top.user.followers), format_count(top.user.likes.unwrap_or(0)));
        let numbers = text::draw(&p, pos2(x, y + line(14.0) + 3.0), Align2::LEFT_TOP, &numbers, font, t.text_dim);
        let info = row.with_max_x(end.max(user.right()).max(numbers.right()));
        let r = touch_as(ui, info, "perfil");
        if r.hovered() {
            underline(ui, title, 17.0, t.text);
        }
        if r.clicked() {
            cx.go(Go::user(u));
        }
        if FollowButton::visible(u, cx) {
            let b = FollowButton::new(u).small();
            let w = b.width(ui, cx);
            place(ui, "seguir", Rect::from_min_size(pos2(right - w, row.center().y - 15.0), vec2(w, 30.0)), |ui| b.show(ui, cx));
        }

        let mut y = row.bottom() + 14.0;
        let (count, loading, has_more) = (top.videos.videos().len(), top.videos.feed.model.loading, top.videos.feed.model.has_more);
        let (mut open, mut next) = (None, false);
        if count > 0 || loading {
            const EACH: f32 = 170.0;
            let height = ((EACH - 16.0) * 4.0 / 3.0).round() + 16.0;
            let strip = Rect::from_min_max(pos2(left - 8.0, y), pos2(right + 8.0, y + height));
            let mut widths = vec![EACH; count];
            if loading {
                widths.push(64.0);
            }
            let at = [pos2(left + 24.0, strip.center().y), pos2(right - 24.0, strip.center().y)];
            let arrows = Arrows { size: 36.0, icon: 18.0, fill: t.glass_dark, hover: t.glass_hover, at, jump: 0.8, ms: 320 };
            let Top { videos, strip: state, .. } = &mut *top;
            let left = state.show(ui, "videos de la cuenta", strip, &widths, 0.0, false, &arrows, |ui, i| match videos.videos().get(i) {
                Some(v) => {
                    if VideoThumb::new(v).aspect(4.0 / 3.0).bare().show(ui, cx).response.clicked() {
                        open = Some(i);
                    }
                }
                None => Spinner::new().size(22.0).paint(ui.painter(), ui.max_rect().center()),
            });
            next = left < 400.0 && has_more && !loading && count > 0;
            y = strip.bottom() + 14.0;
        }
        p.rect_filled(Rect::from_min_size(pos2(left, y), vec2(area.width(), 1.0)), 0.0, t.border_soft);
        if let Some(i) = open {
            top.videos.open(i, cx);
        }
        if next {
            self.load_top(cx);
        }
        if more.clicked() {
            self.select(1, cx);
        }
        y + 1.0 - area.top() + 20.0
    }

    fn grid(&mut self, ui: &mut Ui, area: Rect, cx: &mut AppCtx) -> TilesOut {
        let tab = self.tab;
        let width = area.width() - 56.0;
        let (n, cell) = columns(width, 210.0, 2);
        let size = vec2(cell, ((cell - 16.0) * 4.0 / 3.0).round() + 78.0);
        let count = self.count(tab);
        let mut open = None;
        let out =
            Tiles::new(KINDS[tab], count, n, size).area(28.0, width).margin(16.0, 24.0).of(self.turn, 0).show(ui, |ui, part| match part {
                Part::Header if tab == 0 => self.top_card(ui, width, cx),
                Part::Header => 0.0,
                Part::Footer => {
                    if !self.sources[tab].loading || count == 0 {
                        return 0.0;
                    }
                    Spinner::new().size(24.0).paint(ui.painter(), ui.max_rect().min + vec2(width / 2.0, 32.0));
                    64.0
                }
                Part::Cell(i) => {
                    let list = if tab == 2 { &self.photos } else { &self.videos };
                    if let Some(v) = list.videos().get(i)
                        && VideoThumb::new(v).aspect(4.0 / 3.0).show(ui, cx).response.clicked()
                    {
                        open = Some(i);
                    }
                    0.0
                }
            });
        if let Some(i) = open {
            if tab == 2 { &mut self.photos } else { &mut self.videos }.open(i, cx);
        }
        out
    }

    fn users(&mut self, ui: &mut Ui, area: Rect, cx: &mut AppCtx) {
        let width = (area.width() - 48.0).min(640.0);
        let column = Rect::from_center_size(area.center(), vec2(width, area.height()));
        let loading = self.sources[1].loading && !self.users.is_empty();
        let failed = !self.sources[1].loading && !self.sources[1].error.is_empty() && !self.users.is_empty();
        let out = place(ui, "usuarios", column, |ui| {
            let list = List::new("usuarios", self.users.len()).of(self.turn).estimate(64.0).spacing(2.0).margin(0.0, 12.0);
            list.footer(if loading || failed { 68.0 } else { 12.0 }).show(ui, |ui, i| {
                let u = &self.users[i];
                let row = UserRow::new(&u.user).private(u.private).followers(u.followers).signature(&u.signature);
                if row.show(ui, cx).clicked() {
                    cx.go(Go::user(&u.user));
                }
            })
        });
        if loading && out.last + 1 == self.users.len() {
            Spinner::new().size(22.0).paint(ui.painter(), pos2(column.center().x, column.bottom() - 40.0));
        }
        let again = failed && out.last + 1 == self.users.len() && retry(ui, pos2(column.center().x, column.bottom() - 60.0));
        if again || out.near_end && self.sources[1].wants(0.0, 1.0, false) && !self.users.is_empty() {
            self.load(1, cx);
        }
    }

    fn live(&mut self, ui: &mut Ui, area: Rect, cx: &mut AppCtx) {
        let width = area.width() - 40.0;
        let n = if width > 1300.0 { 4 } else { 3 };
        let cell = (width / n as f32).floor();
        let size = vec2(cell, live_card_height(cell - 16.0) + 22.0);
        let mut open = None;
        let out =
            Tiles::new("live", self.rooms.len(), n, size).area(28.0, width).margin(16.0, 0.0).of(self.turn, 0).show(ui, |ui, part| {
                if let Part::Cell(i) = part {
                    let rect = ui.max_rect().with_max_x(ui.max_rect().right() - 16.0);
                    if place(ui, "live", rect, |ui| live_card(ui, &self.rooms[i], cx.play_allowed(), &mut self.peek, cx)).clicked() {
                        open = Some(i);
                    }
                }
                0.0
            });
        if self.sources[3].wants(out.left, 500.0, out.moved) && !self.rooms.is_empty() {
            self.load(3, cx);
        }
        if let Some(index) = open {
            cx.go(Go::Live { list: self.rooms.clone(), index });
        }
    }
}

impl Page for Search {
    fn title(&self) -> Option<(String, String)> {
        Some((self.query.clone(), String::new()))
    }

    fn active(&mut self, on: bool, cx: &mut AppCtx) {
        self.viewers().for_each(|v| v.active(on, cx));
        if !on {
            self.peek = Peek::default();
        }
    }

    fn goto(&mut self, to: &Go, cx: &mut AppCtx) {
        if let Go::Search(q) = to
            && q.trim().to_lowercase() != self.query.to_lowercase()
        {
            self.run(q, cx);
        }
    }

    fn event(&mut self, e: &Event, cx: &mut AppCtx) {
        self.viewers().for_each(|v| v.feed.event(e, cx));
        if matches!(e, Event::Recovered) {
            (0..KINDS.len()).filter(|t| !self.sources[*t].error.is_empty()).collect::<Vec<_>>().into_iter().for_each(|t| self.load(t, cx));
        }
        let Event::Api(e) = e else { return };
        let tab = |kind: &str| KINDS.iter().position(|k| *k == kind).unwrap_or(0);
        match e {
            Api::SearchReceived { keyword, kind, results, next_cursor, has_more, search_id } if *keyword == self.query => {
                self.received(tab(kind), results, *next_cursor, *has_more, search_id, cx);
            }
            Api::SearchError { keyword, kind, message } if *keyword == self.query => {
                let s = &mut self.sources[tab(kind)];
                s.loading = false;
                s.error.clone_from(message);
                self.mirror(tab(kind));
            }
            Api::SearchTopUser { keyword, user } if *keyword == self.query => {
                let user = user.clone().filter(|u| !u.user.sec_uid.is_empty());
                self.top = user.map(|user| Top { user, videos: Viewer::default(), cursor: "0".into(), strip: Strip::default() });
                self.load_top(cx);
            }
            Api::UserVideosReceived { sec_uid, kind, items, next_cursor, has_more } if kind == "search" => {
                if let Some(t) = self.top.as_mut().filter(|t| t.user.user.sec_uid == *sec_uid && t.videos.feed.model.loading) {
                    t.cursor = if *has_more { next_cursor.clone() } else { "-1".into() };
                    t.videos.model().append_videos(items.clone(), next_cursor, *has_more);
                }
            }
            Api::UserVideosError { sec_uid, kind, .. } if kind == "search" => {
                if let Some(t) = self.top.as_mut().filter(|t| t.user.user.sec_uid == *sec_uid) {
                    (t.videos.model().loading, t.videos.model().has_more) = (false, false);
                }
            }
            _ => {}
        }
    }

    fn ui(&mut self, ui: &mut Ui, cx: &mut AppCtx) {
        self.viewers().for_each(|v| v.begin(ui));
        if let Some(t) = self.top.as_mut().filter(|t| t.videos.is_open()) {
            if t.videos.show(ui, cx).contains(&FeedAction::NearEnd) {
                self.load_top(cx);
            }
            return;
        }
        for tab in [0, 2] {
            let list = if tab == 0 { &mut self.videos } else { &mut self.photos };
            if list.is_open() {
                if list.show(ui, cx).contains(&FeedAction::NearEnd) {
                    self.load(tab, cx);
                }
                return;
            }
        }

        let page = ui.max_rect();
        let header = page.with_max_y(page.top() + HEADER);
        let area = page.with_min_y(header.bottom());
        rule(ui, header);
        let names = [(tr!("Videos"), "grid"), (tr!("Usuarios"), "user"), (tr!("Fotos"), "camera"), ("LIVE", "tv")];
        if let Some(i) = tabs(ui, pos2(page.left() + 36.0, header.bottom() - 44.0), &names, self.tab, f32::INFINITY)
            && i != self.tab
        {
            self.select(i, cx);
        }

        place(ui, ("resultados", self.tab), area, |ui| {
            ui.shrink_clip_rect(area);
            match self.tab {
                1 => self.users(ui, area, cx),
                3 => self.live(ui, area, cx),
                tab => {
                    let out = self.grid(ui, area, cx);
                    if self.sources[tab].wants(out.left, 600.0, out.moved) && self.count(tab) > 0 {
                        self.load(tab, cx);
                    }
                }
            }
        });

        let s = &self.sources[self.tab];
        if self.count(self.tab) == 0 {
            if s.loading {
                Spinner::new().size(32.0).paint(ui.painter(), area.center());
            } else if s.started {
                let title =
                    if s.error.is_empty() { tr!("Sin resultados para “%1”", self.query) } else { tr!("No se pudo buscar").into() };
                if empty(ui, area, "search", &title, &s.error) {
                    self.load(self.tab, cx);
                }
            }
        }

        let w = (page.width() - 64.0).min(560.0);
        let field = Rect::from_min_size(pos2(page.center().x - w / 2.0, page.top() + 24.0), vec2(w, 44.0));
        if let Some(q) = place(ui, "buscador", field, |ui| self.field.show(ui, cx, tr!("Buscar en TikTok"), true)) {
            self.run(&q, cx);
        }
    }

    fn dev(&mut self, act: &str, cx: &mut AppCtx) -> Option<u32> {
        let (name, arg) = act.split_once(':').unwrap_or((act, ""));
        let n = arg.parse::<usize>().unwrap_or(0);
        match name {
            "t" => self.select(n.min(3), cx),
            "find" => self.run(arg, cx),
            "open" if self.tab == 2 => self.photos.open(n, cx),
            "open" => self.videos.open(n, cx),
            "top" => self.top.as_mut()?.videos.open(n, cx),
            "back" => self.viewers().for_each(|v| v.close(cx)),
            "count" => println!("dev: {:?}", [0, 1, 2, 3].map(|t| (self.count(t), self.sources[t].more))),
            _ => return None,
        }
        Some(5000)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use lk_model::{Item, User};

    fn setup() -> (AppCtx, Search) {
        let ctx = egui::Context::default();
        crate::install(&ctx);
        let mut cx = AppCtx::offline(&ctx);
        let mut s = Search {
            query: String::new(),
            field: SearchBox::default(),
            tab: 0,
            sources: Default::default(),
            videos: Viewer::default(),
            photos: Viewer::default(),
            users: vec![],
            rooms: vec![],
            top: None,
            peek: Peek::default(),
            turn: 0,
        };
        s.run(" gatos ", &mut cx);
        (cx, s)
    }

    fn page(ids: &[&str], next_cursor: i32, id: &str) -> Event {
        let results = SearchResults::Videos(ids.iter().map(|i| Item { id: i.to_string(), ..Default::default() }).collect());
        Event::Api(Api::SearchReceived {
            keyword: "gatos".into(),
            kind: "videos".into(),
            results,
            next_cursor,
            has_more: true,
            search_id: id.into(),
        })
    }

    #[test]
    fn paginas_sin_repetidos() {
        let (mut cx, mut s) = setup();
        assert!(s.sources[0].loading && s.query == "gatos");
        s.event(&page(&["1", "2"], 12, "primero"), &mut cx);
        s.load(0, &cx);
        s.event(&page(&["2", "3"], 24, "segundo"), &mut cx);
        let src = &s.sources[0];
        assert_eq!((s.count(0), src.offset, src.search_id.as_str(), src.loading), (3, 24, "primero", false));
        s.event(&page(&["3"], 36, ""), &mut cx);
        assert!(s.sources[0].loading);
        s.event(&page(&["3"], 36, ""), &mut cx);
        assert!(!s.sources[0].loading && !s.sources[0].more);
        s.run("perros", &mut cx);
        s.event(&page(&["9"], 12, "x"), &mut cx);
        assert_eq!(s.count(0), 0);
    }

    #[test]
    fn la_cuenta_que_coincide() {
        let (mut cx, mut s) = setup();
        let user = UserEntry { user: User { sec_uid: "s".into(), ..Default::default() }, ..Default::default() };
        s.event(&Event::Api(Api::SearchTopUser { keyword: "gatos".into(), user: Some(user) }), &mut cx);
        let items = vec![Item::default()];
        let e = Api::UserVideosReceived { sec_uid: "s".into(), kind: "search".into(), items, next_cursor: "5".into(), has_more: false };
        s.event(&Event::Api(e), &mut cx);
        let t = s.top.as_ref().unwrap();
        assert_eq!((t.videos.videos().len(), t.cursor.as_str(), t.videos.feed.model.loading), (1, "-1", false));
    }
}
