use super::kit::{act, put_centered};
use crate::anim::{self, Ease};
use crate::app::AppCtx;
use crate::clients::Event;
use crate::components::{Grid, LkInput, Popup, Side, Spinner, at, touch_as};
use crate::icons::Icon;
use crate::images::Img;
use crate::paint;
use crate::text::{self, Bold, Regular};
use crate::theme::theme;
use egui::{Align2, Color32, Context, Key, Painter, Rect, ScrollArea, Sense, Ui, pos2, vec2};
use lk_dm::{Sticker, StickerSet};
use lk_lang::tr;
use lk_model::ProfileSticker;
use std::collections::HashMap;
use std::time::Duration;

#[derive(Default)]
pub struct StickerPicker {
    popup: Popup,
    sets: Vec<StickerSet>,
    current: usize,
    online: Online,
}

#[derive(Default)]
struct Online {
    text: String,
    due: Option<f64>,
    focus: bool,
    query: String,
    chip: usize,
    found: Vec<ProfileSticker>,
    ready: HashMap<String, Vec<ProfileSticker>>,
    popular: Vec<ProfileSticker>,
    cursor: i32,
    ended: bool,
    loading: bool,
    error: String,
}

const SEARCH: &str = "search";
const CHIPS: [&str; 6] = ["", "memes", "😂", "❤️", "🥺", "😡"];

pub enum Choice {
    Saved(String),
    New(Box<Sticker>),
}

fn to_send(s: &ProfileSticker) -> Sticker {
    Sticker {
        id: s.id.clone(),
        kind: s.kind,
        creator: s.creator.clone(),
        set: s.set.clone(),
        uri: s.uri.clone(),
        w: s.w,
        h: s.h,
        reco: s.reco.clone(),
        url: s.url.clone(),
    }
}

impl Online {
    fn wanted(&self) -> &str {
        let t = self.text.trim();
        if t.is_empty() { CHIPS[self.chip] } else { t }
    }

    fn search(&mut self, cx: &AppCtx) {
        self.due = None;
        let word = self.wanted().to_owned();
        if word != self.query {
            self.found = self.ready.get(&word).cloned().unwrap_or_default();
            self.query = word;
            self.error.clear();
            self.loading = false;
        }
        if self.loading || !self.error.is_empty() {
            return;
        }
        if self.query.is_empty() {
            if self.popular.is_empty() {
                self.more_popular(cx);
            }
        } else if self.found.is_empty() {
            self.loading = true;
            cx.clients.api.find_stickers(&self.query, 0);
        }
    }

    fn more_popular(&mut self, cx: &AppCtx) {
        if !self.loading && !self.ended && self.error.is_empty() {
            self.loading = true;
            cx.clients.api.find_stickers("", self.cursor);
        }
    }

    fn shown(&mut self, set: &str, cx: &AppCtx) {
        self.loading = false;
        self.error.clear();
        self.focus = set == SEARCH;
        if set == SEARCH {
            self.search(cx);
        }
    }
}

impl StickerPicker {
    pub fn is_open(&self) -> bool {
        self.popup.is_open()
    }

    pub fn close(&mut self) {
        self.popup.close();
    }

    pub fn open(&mut self, cx: &AppCtx) {
        self.fill(cx);
        self.popup.open(&cx.ctx);
    }

    pub fn select(&mut self, i: usize, cx: &AppCtx) {
        self.current = i.min(self.sets.len().saturating_sub(1));
        self.online.shown(&self.sets[self.current].id, cx);
    }

    pub fn nth(&self, n: usize) -> Option<Sticker> {
        self.online.found.get(n).map(to_send)
    }

    pub fn look(&mut self, text: &str, cx: &AppCtx) {
        self.select(0, cx);
        self.online.text = text.into();
        self.online.search(cx);
    }

    pub fn event(&mut self, e: &Event) {
        let Event::Api(lk_api::Event::StickersFound { query, stickers, cursor, more, error }) = e else { return };
        let o = &mut self.online;
        if query.is_empty() {
            let new: Vec<_> = stickers.iter().filter(|s| o.popular.iter().all(|p| p.id != s.id)).cloned().collect();
            o.popular.extend(new);
            if error.is_empty() {
                (o.cursor, o.ended) = (*cursor, !more || stickers.is_empty());
            }
            if !o.query.is_empty() {
                return;
            }
        } else {
            if error.is_empty() && CHIPS.contains(&query.as_str()) {
                o.ready.insert(query.clone(), stickers.clone());
            }
            if *query != o.query {
                return;
            }
            o.found.clone_from(stickers);
        }
        o.loading = false;
        o.error.clone_from(error);
    }

    pub fn reload(&mut self, cx: &AppCtx) {
        if self.is_open() {
            self.fill(cx);
        }
    }

    fn fill(&mut self, cx: &AppCtx) {
        self.online.error.clear();
        let key = self.sets.get(self.current).map(|s| s.id.clone());
        let online = |id: &str, name: &str, icon| StickerSet { id: id.into(), name: name.into(), icon, ..Default::default() };
        self.sets = cx.clients.dm.sticker_sets();
        self.sets.insert(0, online(SEARCH, "", "search"));
        let same = self.sets.iter().position(|s| Some(&s.id) == key.as_ref());
        self.current = same.unwrap_or(1).min(self.sets.len() - 1);
        if same.is_none() {
            self.online.shown(&self.sets[self.current].id, cx);
        } else {
            self.online.focus = self.current == 0;
            if self.current == 0 {
                self.online.search(cx);
            }
        }
    }

    pub fn show(&mut self, ctx: &Context, anchor: Rect, cx: &AppCtx) -> Option<Choice> {
        self.popup.width(372.0).style(0.0, 16.0);
        let (sets, online, before) = (&self.sets, &mut self.online, self.current);
        let current = &mut self.current;
        let anchor = Rect::from_min_max(pos2(anchor.left(), anchor.top() - 6.0), pos2(anchor.right() + 4.0, anchor.bottom()));
        let picked = self.popup.show(ctx, anchor, Side::AboveRight, |ui| {
            let (r, _) = ui.allocate_exact_size(vec2(ui.available_width(), 430.0), Sense::hover());
            content(ui, r, sets, current, online, cx)
        });
        let picked = picked.flatten();
        if self.current != before {
            self.online.shown(&self.sets[self.current].id, cx);
        }
        if picked.is_some() {
            self.popup.close();
        }
        picked
    }
}

fn image(p: &Painter, r: Rect, file: &str, scale: f32, cx: &AppCtx) {
    let shown = cx.images.cover(file, r.size());
    if let Img::Ready(i) = &shown {
        let k = (r.width() / i.natural.x).min(r.height() / i.natural.y) * scale;
        paint::image(p, Rect::from_center_size(r.center(), i.natural * k), 0.0, i.texture.id(), i.texture.size_vec2(), Color32::WHITE);
    } else if matches!(shown, Img::Loading) {
        Spinner::new().size(18.0).paint(p, r.center());
    }
}

fn content(ui: &mut Ui, r: Rect, sets: &[StickerSet], current: &mut usize, online: &mut Online, cx: &AppCtx) -> Option<Choice> {
    let t = theme();
    let set = sets.get(*current)?;
    let head = if set.id == SEARCH {
        let input = Rect::from_min_size(r.min + vec2(12.0, 12.0), vec2(r.width() - 24.0, 40.0));
        at(ui, input, |ui| search_box(ui, input.width(), online, cx));
        chips(ui, pos2(input.left(), input.bottom() + 8.0), input.width(), online, cx)
    } else {
        text::elide(ui.painter(), r.min + vec2(16.0, 14.0), Align2::LEFT_TOP, &set.name, text::font(14.0, Bold), t.text, r.width() - 32.0)
    };
    let line = r.bottom() - 55.0;
    let grid = Rect::from_min_max(pos2(r.left() + 10.0, head.bottom() + 8.0), pos2(r.right() - 6.0, line));
    let list = match set.id.as_str() {
        SEARCH if online.query.is_empty() => Some(&online.popular),
        SEARCH => Some(&online.found),
        _ => None,
    };
    let count = list.map_or(set.stickers.len(), Vec::len);
    if list.is_some() && count == 0 {
        if online.loading {
            Spinner::new().size(26.0).paint(ui.painter(), grid.center());
        } else {
            let said = if !online.error.is_empty() {
                online.error.clone()
            } else if online.query.is_empty() {
                String::new()
            } else {
                tr!("No hay stickers para “%1”", online.query)
            };
            put_centered(
                ui.painter(),
                grid.center() - vec2(0.0, 9.0),
                &said,
                text::font(13.0, Regular),
                t.text_mute,
                grid.width() - 40.0,
                6,
                1.0,
            );
        }
    }
    let mut picked = None;
    let mut near_end = false;
    at(ui, grid, |ui| {
        ui.set_clip_rect(grid);
        let name = if set.id == SEARCH { format!("stickers de {}", online.query) } else { format!("stickers {}", set.id) };
        let out = Grid::new(&name, count).columns(4).min_width(88.0).show(
            ui,
            |_| 88.0,
            |ui, i| {
                let new = list.map(|l| &l[i]);
                let (id, file) = match new {
                    Some(s) => (s.id.as_str(), s.url.as_str()),
                    None => (set.stickers[i].id.as_str(), set.stickers[i].image.as_str()),
                };
                let cell = Rect::from_min_size(ui.max_rect().min, vec2(84.0, 84.0));
                let hit = touch_as(ui, cell, "sticker");
                let p = ui.painter().clone();
                let over = hit.contains_pointer();
                if over {
                    p.rect_filled(cell, 12.0, t.surface_hover);
                }
                let k = anim::value(ui.ctx(), hit.id.with("s"), if hit.is_pointer_button_down_on() { 0.9 } else { 1.0 }, 90, Ease::Linear);
                image(&p, cell.shrink(7.0), file, k, cx);
                if star(ui, cell.right_top() + vec2(-13.0, 13.0), id, over, cx) {
                    let s = new.map_or_else(|| Sticker { id: id.into(), ..Default::default() }, to_send);
                    act(cx, "sticker favorito", |dm| dm.toggle_favorite_sticker(&s));
                } else if hit.clicked() {
                    picked = Some(new.map_or_else(|| Choice::Saved(id.into()), |s| Choice::New(Box::new(to_send(s)))));
                }
            },
        );
        near_end = out.near_end;
    });
    if set.id == SEARCH && online.query.is_empty() && count > 0 && near_end {
        online.more_popular(cx);
    }
    ui.painter().hline(r.x_range(), line + 0.5, egui::Stroke::new(1.0, t.border));
    let tabs = Rect::from_min_max(pos2(r.left() + 8.0, line + 1.0), pos2(r.right() - 8.0, r.bottom()));
    at(ui, tabs, |ui| {
        ui.set_clip_rect(tabs);
        if ui.rect_contains_pointer(tabs) {
            ui.input_mut(|i| {
                if i.smooth_scroll_delta.x == 0.0 {
                    i.smooth_scroll_delta.x = std::mem::take(&mut i.smooth_scroll_delta.y);
                }
            });
        }
        ScrollArea::horizontal().id_salt("paquetes").auto_shrink(false).show(ui, |ui| {
            let (all, _) = ui.allocate_exact_size(vec2(sets.len() as f32 * 46.0 - 4.0, 54.0), Sense::hover());
            for (i, s) in sets.iter().enumerate() {
                let b = Rect::from_min_size(all.min + vec2(i as f32 * 46.0, 6.0), vec2(42.0, 42.0));
                if !ui.is_rect_visible(b) {
                    continue;
                }
                let hit = touch_as(ui, b, i);
                let on = i == *current;
                let p = ui.painter();
                if on || hit.hovered() {
                    p.rect_filled(b, 10.0, if on { t.surface_hi } else { t.surface_hover });
                }
                if !s.icon.is_empty() {
                    Icon::new(s.icon).size(20.0).color(if on { t.text } else { t.text_dim }).paint(p, b.center());
                } else {
                    image(p, b.shrink(5.0), &s.icon_url, 1.0, cx);
                }
                if hit.clicked() {
                    *current = i;
                }
            }
        });
    });
    picked
}

fn search_box(ui: &mut Ui, width: f32, online: &mut Online, cx: &AppCtx) {
    let r = LkInput::new(&mut online.text).hint(tr!("Buscar stickers")).limit(60).height(40.0).width(width).show(ui);
    if std::mem::take(&mut online.focus) {
        r.request_focus();
    }
    let now = ui.input(|i| i.time);
    if r.changed() {
        online.due = Some(now + 0.35);
    }
    let enter = r.lost_focus() && ui.input(|i| i.key_pressed(Key::Enter));
    if enter {
        online.error.clear();
    }
    if enter || online.due.is_some_and(|t| now >= t) {
        online.search(cx);
    } else if let Some(t) = online.due {
        ui.ctx().request_repaint_after(Duration::from_secs_f64(t - now));
    }
}

fn chips(ui: &mut Ui, corner: egui::Pos2, width: f32, online: &mut Online, cx: &AppCtx) -> Rect {
    let t = theme();
    let row = Rect::from_min_size(corner, vec2(width, 32.0));
    let typed = !online.text.trim().is_empty();
    let font = text::font(13.0, Bold);
    let label = |i: usize| match i {
        0 => tr!("Popular⟦el comentario que más se repite⟧"),
        1 => "Memes",
        i => CHIPS[i],
    };
    let words = [0, 1].map(|i| text::width(ui.painter(), label(i), font.clone()).ceil() + 24.0);
    let each = ((width - words[0] - words[1] - 5.0 * 6.0) / 4.0).max(36.0);
    let mut x = row.left();
    for i in 0..CHIPS.len() {
        let b = Rect::from_min_size(pos2(x, row.top()), vec2(words.get(i).copied().unwrap_or(each), 32.0));
        x = b.right() + 6.0;
        let hit = touch_as(ui, b, ("rápido", i));
        hit.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Tab, true, label(i)));
        let on = !typed && i == online.chip;
        let back = if on {
            t.accent.gamma_multiply(0.25)
        } else if hit.hovered() {
            t.surface_hover
        } else {
            t.surface_hi
        };
        ui.painter().rect_filled(b, 8.0, back);
        let color = if on { t.accent } else { t.text_dim };
        text::elide(ui.painter(), b.center(), Align2::CENTER_CENTER, label(i), font.clone(), color, b.width() - 8.0);
        if hit.clicked() {
            online.text.clear();
            online.chip = i;
            online.focus = true;
            online.error.clear();
            online.search(cx);
        }
    }
    row
}

fn star(ui: &Ui, center: egui::Pos2, id: &str, shown: bool, cx: &AppCtx) -> bool {
    let t = theme();
    let show = anim::toggle(ui.ctx(), ui.unique_id().with("estrella"), shown, 120, Ease::Linear);
    if show <= 0.0 {
        return false;
    }
    let hit = touch_as(ui, Rect::from_center_size(center, vec2(22.0, 22.0)), "estrella");
    let mut p = ui.painter().clone();
    p.multiply_opacity(show);
    p.circle_filled(center, 11.0, if hit.hovered() { t.surface_hover } else { t.surface_hi });
    Icon::new("star").size(12.0).color(if cx.clients.dm.is_favorite_sticker(id) { t.gold } else { t.text_dim }).paint(&p, center);
    hit.clicked()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tras_un_fallo_se_vuelve_a_intentar() {
        let ctx = Context::default();
        let cx = AppCtx::offline(&ctx);
        let mut p = StickerPicker::default();
        p.fill(&cx);
        p.select(0, &cx);
        assert!(p.online.loading);
        let failed =
            lk_api::Event::StickersFound { query: String::new(), stickers: vec![], cursor: 0, more: false, error: "sin red".into() };
        p.event(&Event::Api(failed));
        assert_eq!((p.online.loading, p.online.error.as_str()), (false, "sin red"));
        p.close();
        p.open(&cx);
        assert!(p.online.loading && p.online.error.is_empty());
    }
}
