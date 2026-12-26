use super::parts::{day_key, day_name, rows, wrap};
use super::{Look, viewer};
use crate::app::AppCtx;
use crate::clients::Event;
use crate::components::{LkInput, VideoThumb, at};
use crate::icons::Icon;
use crate::shared::{FeedAction, VideoFeed};
use crate::text::{self, Bold, Regular};
use crate::theme::theme;
use egui::{Align2, Key, Rect, Stroke, Ui, pos2, vec2};
use lk_lang::tr;
use lk_model::Item;
use std::collections::HashSet;
use std::time::Duration;

#[derive(Clone, Debug, PartialEq)]
struct Row {
    head: String,
    from: usize,
    n: usize,
}

#[derive(Default)]
pub(super) struct History {
    items: Vec<Item>,
    seen: HashSet<String>,
    cursor: String,
    keyword: String,
    text: String,
    typed: Option<f64>,
    more: bool,
    loading: bool,
    error: String,
    request: i32,
    misses: u32,
    rows: Vec<Row>,
    columns: usize,
    top: bool,
    feed: Option<VideoFeed>,
    asked: HashSet<String>,
}

fn layout(items: &[Item], columns: usize) -> Vec<Row> {
    let mut out: Vec<Row> = Vec::new();
    let mut day = String::new();
    for (i, v) in items.iter().enumerate() {
        let name = day_key(seen_at(v));
        match out.last_mut() {
            Some(last) if name == day && last.n < columns => last.n += 1,
            Some(_) if name == day => out.push(Row { head: String::new(), from: i, n: 1 }),
            _ => {
                day.clone_from(&name);
                out.push(Row { head: name, from: i, n: 0 });
                out.push(Row { head: String::new(), from: i, n: 1 });
            }
        }
    }
    out
}

fn seen_at(v: &Item) -> i64 {
    v.extra["viewed_at"].as_i64().unwrap_or(0)
}

impl History {
    pub fn new(cx: &AppCtx) -> Self {
        let mut h = Self { more: true, ..Default::default() };
        h.load_more(cx);
        h
    }

    fn load_more(&mut self, cx: &AppCtx) {
        if self.loading || !self.more {
            return;
        }
        (self.loading, self.error) = (true, String::new());
        self.request += 1;
        cx.clients.api.fetch_watch_history(self.request, &self.cursor, &self.keyword);
    }

    fn search(&mut self, cx: &AppCtx) {
        self.typed = None;
        let q = self.text.trim();
        if q == self.keyword {
            return;
        }
        self.keyword = q.into();
        self.items.clear();
        self.seen.clear();
        self.rows.clear();
        self.cursor.clear();
        (self.more, self.loading, self.misses, self.top) = (true, false, 0, true);
        self.load_more(cx);
    }

    fn received(&mut self, items: &[Item], cursor: &str, more: bool, error: &str) {
        self.loading = false;
        if !error.is_empty() {
            self.error = error.into();
            return;
        }
        let fresh: Vec<Item> = items.iter().filter(|v| self.seen.insert(v.id.clone())).cloned().collect();
        self.misses = if fresh.is_empty() { self.misses + 1 } else { 0 };
        self.more = more && !cursor.is_empty() && cursor != self.cursor && self.misses < 5;
        self.cursor = cursor.into();
        if let Some(f) = &mut self.feed {
            f.model.append_videos(fresh.clone(), "", self.more);
        }
        self.items.extend(fresh);
        self.rows = layout(&self.items, self.columns);
    }

    pub fn event(&mut self, e: &Event, cx: &mut AppCtx) {
        use lk_api::Event::*;
        if let Some(f) = &mut self.feed {
            f.event(e, cx);
        }
        let Event::Api(e) = e else { return };
        match e {
            WatchHistoryReceived { request, items, cursor, more, error } if *request == self.request => {
                self.received(items, cursor, *more, error);
            }
            ItemDetailReceived { item_id, item } if self.asked.contains(item_id) => {
                if let Some(f) = &mut self.feed {
                    f.model.update_video(item_id, (**item).clone());
                }
            }
            ItemDetailError { item_id, message } if self.feed.as_ref().and_then(|f| f.item()).is_some_and(|i| i.id == *item_id) => {
                cx.toast(message, "alert")
            }
            LikeResult { item_id, liked, ok: true } => {
                self.items.iter_mut().filter(|i| i.id == *item_id).for_each(|i| i.liked = *liked);
            }
            SaveResult { item_id, saved, ok: true } => {
                self.items.iter_mut().filter(|i| i.id == *item_id).for_each(|i| i.saved = *saved);
            }
            _ => {}
        }
    }

    pub fn active(&mut self, on: bool, cx: &mut AppCtx) {
        if let Some(f) = &mut self.feed {
            f.active(on, cx);
        }
    }

    fn open(&mut self, i: usize, cx: &mut AppCtx) {
        let mut f = VideoFeed::default();
        f.model.append_videos(self.items.clone(), "", self.more);
        f.jump_to(i);
        f.active(true, cx);
        self.asked.clear();
        self.feed = Some(f);
        self.prefetch(i, cx);
    }

    fn prefetch(&mut self, i: usize, cx: &AppCtx) {
        for d in [0, 1, -1, 2] {
            if let Some(it) = i.checked_add_signed(d).and_then(|n| self.items.get(n))
                && self.asked.insert(it.id.clone())
            {
                cx.clients.api.fetch_item_detail(&it.id);
            }
        }
    }

    pub fn viewer(&mut self, ui: &mut Ui, cx: &mut AppCtx) -> bool {
        let Some(f) = &mut self.feed else { return false };
        let (close, actions) = viewer(ui, f, cx);
        let i = f.index();
        self.prefetch(i, cx);
        if actions.contains(&FeedAction::NearEnd) {
            self.load_more(cx);
        }
        if close && let Some(mut f) = self.feed.take() {
            f.active(false, cx);
        }
        true
    }

    pub fn show(&mut self, ui: &mut Ui, cx: &mut AppCtx) {
        let t = theme();
        let body = ui.max_rect();
        let p = ui.painter().clone();
        let (x, w) = (body.left() + 32.0, body.width() - 64.0);
        let title = text::draw(&p, pos2(x, body.top() + 32.0), Align2::LEFT_TOP, tr!("Historial"), text::font(22.0, Bold), t.text);
        let notice =
            tr!("Aquí solo sale lo que viste en el celular. TikTok ya no guarda en el historial lo que ves en la web ni en esta app.");
        let note = wrap(&p, notice, 13.0, Regular, t.text_dim, w - 58.0);
        let r = Rect::from_min_size(pos2(x, title.bottom() + 12.0), vec2(w, note.size().y + 22.0));
        crate::paint::rect(&p, r, 12.0, t.surface, Stroke::new(1.0, t.border_soft));
        Icon::new("alert").size(18.0).color(t.gold).paint(&p, pos2(r.left() + 23.0, r.center().y));
        text::put(&p, pos2(r.left() + 44.0, r.center().y), Align2::LEFT_CENTER, note);

        let r = Rect::from_min_size(pos2(x, r.bottom() + 14.0), vec2(w.min(420.0), 46.0));
        let input = at(ui, r, |ui| LkInput::new(&mut self.text).hint(tr!("Buscar en tu historial")).width(r.width()).show(ui));
        let now = ui.ctx().time();
        if input.changed() {
            self.typed = Some(now);
        }
        match self.typed.map(|t| 0.6 - (now - t)) {
            Some(left) if left > 0.0 => ui.ctx().request_repaint_after(Duration::from_secs_f64(left)),
            Some(_) => self.search(cx),
            None => {}
        }
        if input.lost_focus() && ui.input(|i| i.key_pressed(Key::Enter)) {
            self.search(cx);
        }

        let area = Rect::from_min_max(pos2(body.left() + 24.0, r.bottom() + 12.0), pos2(body.right() - 24.0, body.bottom()));
        self.list(ui, area, cx);
        if !self.items.is_empty() {
            return;
        }
        let failed = !self.error.is_empty();
        let said = match (failed, self.keyword.as_str()) {
            (true, _) => tr!("No se pudo cargar el historial").to_owned(),
            (_, "") => tr!("Aún no has visto videos").to_owned(),
            (_, k) => tr!("No viste nada con “%1”", k),
        };
        let look = Look { loading: self.loading, icon: if failed { "alert" } else { "clock" }, title: &said, error: &self.error };
        if super::empty(ui, area, &look) {
            self.load_more(cx);
        }
    }

    fn list(&mut self, ui: &mut Ui, area: Rect, cx: &mut AppCtx) {
        let t = theme();
        let columns = ((area.width() / 180.0) as usize).max(2);
        if columns != self.columns {
            self.columns = columns;
            self.rows = layout(&self.items, columns);
        }
        let cell = (area.width() / columns as f32).floor();
        let height = ((cell - 16.0) * 4.0 / 3.0).round() + 74.0;
        let mut heights: Vec<f32> = self.rows.iter().map(|r| if r.head.is_empty() { height } else { 48.0 }).collect();
        heights.push(90.0);
        let go = std::mem::take(&mut self.top).then_some(0.0);
        let (mut open, mut again) = (None, false);
        let out = at(ui, area, |ui| {
            ui.set_clip_rect(area);
            rows(
                ui,
                "historial",
                &heights,
                go,
                |i| i as u64,
                |ui, i, r| {
                    let Some(row) = self.rows.get(i) else {
                        again =
                            super::footer(ui, r, self.loading, !self.items.is_empty(), self.more, &self.error, tr!("No hay más videos"));
                        return;
                    };
                    if !row.head.is_empty() {
                        text::draw(
                            ui.painter(),
                            pos2(r.left() + 8.0, r.bottom() - 6.0),
                            Align2::LEFT_BOTTOM,
                            &self.items.get(row.from).map(|v| day_name(seen_at(v))).unwrap_or_default(),
                            text::font(16.0, Bold),
                            t.text,
                        );
                        return;
                    }
                    for k in 0..row.n {
                        let c = Rect::from_min_size(r.min + vec2(k as f32 * cell, 0.0), vec2(cell, height));
                        let thumb = VideoThumb::new(&self.items[row.from + k]).aspect(4.0 / 3.0);
                        if at(ui, c, |ui| ui.push_id(k, |ui| thumb.show(ui, cx)).inner).response.clicked() {
                            open = Some(row.from + k);
                        }
                    }
                },
            )
        });
        if again || self.error.is_empty() && !self.items.is_empty() && out.offset > out.max - 900.0 {
            self.load_more(cx);
        }
        if let Some(i) = open {
            self.open(i, cx);
        }
    }

    pub fn dev(&mut self, act: &str, cx: &mut AppCtx) -> Option<u32> {
        match act.split_once(':').unwrap_or((act, "")) {
            ("play", n) => self.open(n.parse().unwrap_or(1), cx),
            ("find", q) => {
                self.text = q.into();
                self.search(cx);
            }
            _ => return None,
        }
        Some(4000)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn item(id: &str, at: i64) -> Item {
        Item { id: id.into(), extra: json!({ "viewed_at": at }), ..Default::default() }
    }

    #[test]
    fn filas_por_dia() {
        let old = 1_600_000_000_000;
        let items: Vec<Item> = (0..5).map(|i| item(&i.to_string(), if i < 4 { old } else { old + 3 * 86_400_000 })).collect();
        let r = layout(&items, 3);
        assert_eq!(
            r.iter().map(|r| (r.head.is_empty(), r.from, r.n)).collect::<Vec<_>>(),
            [(false, 0, 0), (true, 0, 3), (true, 3, 1), (false, 4, 0), (true, 4, 1)]
        );
    }

    #[test]
    fn paginas_sin_repetidos() {
        let mut cx = AppCtx::offline(&egui::Context::default());
        let mut h = History::new(&cx);
        let page = |request, ids: &[&str], cursor: &str| {
            let items = ids.iter().map(|i| item(i, 1)).collect();
            Event::Api(lk_api::Event::WatchHistoryReceived { request, items, cursor: cursor.into(), more: true, error: String::new() })
        };
        h.event(&page(9, &["x"], "1"), &mut cx);
        assert!(h.items.is_empty() && h.loading);
        h.event(&page(1, &["a", "b"], "1"), &mut cx);
        h.load_more(&cx);
        h.event(&page(2, &["b", "c"], "2"), &mut cx);
        assert_eq!((h.items.len(), h.more, h.misses), (3, true, 0));
        h.load_more(&cx);
        h.event(&page(3, &["c"], "2"), &mut cx);
        assert_eq!((h.items.len(), h.more, h.misses), (3, false, 1));
        h.text = "gato".into();
        h.search(&cx);
        assert_eq!((h.items.len(), h.keyword.as_str(), h.request, h.more), (0, "gato", 4, true));
    }
}
