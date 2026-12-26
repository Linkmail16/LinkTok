use super::explore::kit::{Part, Tiles, Viewer, columns, line, notice, place, rule, tabs, touch_text};
use super::profile::songs::Songs;
use crate::app::{AppCtx, Page};
use crate::clients::Event;
use crate::components::{Spinner, VideoThumb};
use crate::icons::Icon;
use crate::paint;
use crate::shared::{FeedAction, Share, SharePopup, sound};
use crate::text::{self, Bold, Regular, SemiBold, Text};
use crate::theme::theme;
use egui::{Align, Align2, Rect, Stroke, Ui, Vec2, pos2, vec2};
use lk_lang::tr;
use lk_model::{Item, VideoKind};

const HEADER: f32 = 96.0;
const TABS: f32 = 52.0;
const FEW: usize = 4;

#[derive(Clone, Copy, Default, PartialEq, Eq)]
enum Show {
    #[default]
    All,
    Videos,
    Photos,
    Music,
}

const SHOWS: [Show; 4] = [Show::All, Show::Videos, Show::Photos, Show::Music];
impl Show {
    fn keeps(self, item: &Item) -> bool {
        match self {
            Self::All => true,
            Self::Videos => item.video.kind != VideoKind::Images,
            Self::Photos => item.video.kind == VideoKind::Images,
            Self::Music => false,
        }
    }
}

#[derive(Default)]
struct Saved {
    list: Viewer,
    gone: Vec<(usize, Item)>,
    sec_uid: String,
    cursor: String,
    error: String,
    active: bool,
    to_top: bool,
    show: Show,
    songs: Songs,
    music_cursor: String,
    music_more: bool,
    music_loading: bool,
    music_error: String,
    stale: bool,
    music_stale: bool,
    share: SharePopup,
}

pub(crate) fn new(_cx: &mut AppCtx) -> Box<dyn Page> {
    Box::new(Saved { list: Viewer::of_saved(), ..Default::default() })
}

impl Saved {
    fn refresh(&mut self, cx: &AppCtx) {
        let was = std::mem::replace(&mut self.sec_uid, cx.me.as_ref().map(|m| m.sec_uid.clone()).unwrap_or_default());
        self.stale = self.list.model().loading && was == self.sec_uid;
        self.music_stale = self.music_loading;
        self.list.reset();
        (self.list.model().has_more, self.list.model().loading) = (!self.sec_uid.is_empty(), self.stale);
        self.gone.clear();
        self.cursor = "0".into();
        self.error.clear();
        self.to_top = true;
        self.more(cx);
        self.songs.fill(&[], true, cx);
        self.music_error.clear();
        (self.music_cursor, self.music_more) = ("0".into(), !self.sec_uid.is_empty());
        self.more_music(cx);
    }

    fn more_music(&mut self, cx: &AppCtx) {
        if self.music_loading || !self.music_more {
            return;
        }
        self.music_loading = true;
        self.music_error.clear();
        cx.clients.api.fetch_saved_music(&self.music_cursor);
    }

    fn select(&mut self, show: Show) {
        if self.show != show {
            (self.show, self.to_top) = (show, true);
            self.songs.stop();
        }
    }

    fn more(&mut self, cx: &AppCtx) {
        let m = self.list.model();
        if m.loading || !m.has_more || self.sec_uid.is_empty() {
            return;
        }
        m.loading = true;
        self.error.clear();
        cx.clients.api.fetch_user_videos(&self.sec_uid, &self.cursor, "saved");
    }

    fn removed(&mut self, id: &str, cx: &mut AppCtx) {
        if let Some(i) = self.list.videos().iter().position(|v| v.id == id) {
            self.gone.push((i, self.list.model().videos.remove(i)));
        }
        if self.list.videos().is_empty() {
            self.list.close(cx);
        }
    }

    fn put_back(&mut self, id: &str, failed: bool) {
        let Some(i) = self.gone.iter().position(|g| g.1.id == id) else { return };
        let (at, item) = self.gone.remove(i);
        let list = &mut self.list.model().videos;
        if failed && list.iter().all(|v| v.id != id) {
            list.insert(at.min(list.len()), Item { saved: true, ..item });
        }
    }

    fn unsave(&mut self, item: &Item, cx: &mut AppCtx) {
        cx.clients.api.set_save(&item.id, &item.author.sec_uid, false);
        cx.toast(tr!("Quitado de guardados"), "bookmark");
        self.removed(&item.id, cx);
    }

    fn header(&self, ui: &Ui, rect: Rect) {
        let t = theme();
        let p = ui.painter();
        let (x, top) = (rect.left() + 36.0, rect.center().y - 27.5);
        let title = text::draw(p, pos2(x, top + 17.0), Align2::LEFT_CENTER, tr!("Guardados"), text::font(26.0, Bold), t.text);
        let videos = self.list.videos().iter().filter(|v| self.show.keeps(v)).count();
        let n = videos + if matches!(self.show, Show::All | Show::Music) { self.songs.count() } else { 0 };
        if n > 0 {
            let g = text::galley(p, &n.to_string(), text::font(12.0, SemiBold), t.text_dim, f32::INFINITY, 1);
            let pill = Rect::from_min_size(pos2(title.right() + 10.0, top + 6.0), vec2(g.size().x + 16.0, 22.0));
            p.rect_filled(pill, 11.0, t.surface_hi);
            text::put(p, pill.center(), Align2::CENTER_CENTER, g);
        }
        let about = tr!("Lo que guardaste en tu cuenta de TikTok, del más reciente al más antiguo");
        text::elide(p, pos2(x, top + 38.0), Align2::LEFT_TOP, about, text::font(13.0, Regular), t.text_mute, rect.width() - 72.0);
        rule(ui, rect);
    }

    fn nothing(ui: &Ui, page: Rect, music: bool) {
        let t = theme();
        let p = ui.painter();
        let w = (page.width() - 48.0).min(340.0);
        let title = if music { tr!("Todavía no tienes sonidos guardados") } else { tr!("Todavía no tienes videos guardados") };
        let title = Text::new(title).size(18.0).weight(Bold).align(Align::Center).layout(p, w);
        let about = if music { "" } else { tr!("Toca el ícono de guardar en cualquier video del feed y aparecerá aquí.") };
        let about = Text::new(about).size(13.0).color(t.text_mute).line_height(1.2).align(Align::Center).layout(p, w);
        let c = page.center();
        let mut y = c.y - (80.0 + 14.0 + title.size().y + 14.0 + about.size().y) / 2.0;
        let circle = pos2(c.x, y + 40.0);
        paint::rect(p, Rect::from_center_size(circle, Vec2::splat(80.0)), 40.0, t.surface_hi, Stroke::new(1.0, t.border));
        Icon::new("bookmark").size(34.0).color(t.gold).paint(p, circle);
        y += 94.0;
        let h = title.size().y;
        p.galley(pos2(c.x, y), title, t.text);
        p.galley(pos2(c.x, y + h + 14.0), about, t.text);
    }
}

impl Page for Saved {
    fn active(&mut self, on: bool, cx: &mut AppCtx) {
        self.active = on;
        if on && !self.list.is_open() {
            self.refresh(cx);
        }
        if !on {
            self.songs.stop();
        }
        self.list.active(on, cx);
    }

    fn event(&mut self, e: &Event, cx: &mut AppCtx) {
        if matches!(e, Event::Recovered) {
            if !self.error.is_empty() {
                self.more(cx);
            }
            if !self.music_error.is_empty() {
                self.more_music(cx);
            }
        }
        self.list.feed.event(e, cx);
        self.share.event(e, cx);
        self.songs.event(e, cx);
        let Event::Api(e) = e else { return };
        match e {
            lk_api::Event::UserVideosReceived { sec_uid, kind, .. } | lk_api::Event::UserVideosError { sec_uid, kind, .. }
                if self.stale && kind == "saved" && *sec_uid == self.sec_uid =>
            {
                (self.stale, self.list.model().loading) = (false, false);
                self.more(cx);
            }
            lk_api::Event::SavedMusicReceived { .. } if self.music_stale => {
                (self.music_stale, self.music_loading) = (false, false);
                self.more_music(cx);
            }
            lk_api::Event::SaveResult { item_id, saved: false, ok } => self.put_back(item_id, !ok),
            lk_api::Event::MeReceived(me) if me.sec_uid != self.sec_uid && self.active && !self.list.is_open() => self.refresh(cx),
            lk_api::Event::UserVideosReceived { sec_uid, kind, items, next_cursor, has_more }
                if kind == "saved" && *sec_uid == self.sec_uid && self.list.feed.model.loading =>
            {
                let from = std::mem::replace(&mut self.cursor, next_cursor.clone());
                self.list.page(items.clone(), &from, next_cursor, *has_more);
            }
            lk_api::Event::UserVideosError { sec_uid, kind, message }
                if kind == "saved" && *sec_uid == self.sec_uid && self.list.feed.model.loading =>
            {
                self.list.model().loading = false;
                self.error.clone_from(message);
            }
            lk_api::Event::SavedMusicReceived { songs, next_cursor, has_more, error } if self.music_loading => {
                self.music_loading = false;
                self.music_error.clone_from(error);
                if error.is_empty() {
                    self.songs.fill(songs, false, cx);
                    self.music_more = *has_more && *next_cursor != self.music_cursor;
                    self.music_cursor.clone_from(next_cursor);
                }
            }
            lk_api::Event::MusicSaved { music_id, saved: false, error } if error.is_empty() => self.songs.remove(music_id),
            _ => {}
        }
    }

    fn ui(&mut self, ui: &mut Ui, cx: &mut AppCtx) {
        self.list.begin(ui);
        if self.list.is_open() {
            for a in self.list.show(ui, cx) {
                match a {
                    FeedAction::NearEnd => self.more(cx),
                    FeedAction::Saved { id, saved: false } => self.removed(&id, cx),
                    _ => {}
                }
            }
            return;
        }
        self.songs.follow(ui, cx);
        let page = ui.max_rect();
        self.header(ui, page.with_max_y(page.top() + HEADER));
        let loading = self.list.feed.model.loading;
        let area = page.with_min_y(page.top() + HEADER + TABS);
        let width = area.width() - 56.0;
        let labels = [(tr!("Todo"), "bookmark"), (tr!("Videos"), "video"), (tr!("Fotos"), "images"), (tr!("Música"), "music")];
        let now = SHOWS.iter().position(|s| *s == self.show).unwrap_or(0);
        if let Some(i) = tabs(ui, pos2(page.left() + 28.0, page.top() + HEADER + 4.0), &labels, now, width) {
            self.select(SHOWS[i]);
        }
        let show = self.show;
        let blank = show == Show::All && self.list.videos().is_empty() && self.songs.count() == 0 && self.error.is_empty();
        let shown: Vec<usize> = (0..self.list.videos().len()).filter(|i| show.keeps(&self.list.videos()[*i])).collect();
        let count = shown.len();
        let music = show == Show::Music;
        let mut all_music = false;
        let (n, cell) = columns(width, 210.0, 2);
        let size = vec2(cell, ((cell - 16.0) * 16.0 / 9.0).round() + 78.0);
        let (mut open, mut unsave) = (None, None);
        let mut again = false;
        let to_top = std::mem::take(&mut self.to_top);
        let out = place(ui, "guardados", area, |ui| {
            ui.shrink_clip_rect(area);
            Tiles::new("guardados", count, n, size).area(28.0, width).margin(20.0, 28.0).to_top(to_top).show(ui, |ui, part| match part {
                Part::Header => {
                    let corner = ui.max_rect().min;
                    if music {
                        return self.songs.show(ui, corner, width - 16.0, usize::MAX, cx);
                    }
                    if show != Show::All || self.songs.count() == 0 {
                        return 0.0;
                    }
                    let t = theme();
                    let title = |ui: &Ui, y: f32, s: &str| {
                        text::draw(ui.painter(), pos2(corner.x, y), Align2::LEFT_TOP, s, text::font(18.0, Bold), t.text)
                    };
                    title(ui, corner.y, tr!("Música"));
                    if self.songs.count() > FEW {
                        let at = pos2(corner.x + width - 16.0, corner.y + 2.0);
                        let (_, r) = touch_text(
                            ui,
                            "toda la música",
                            at,
                            Align2::RIGHT_TOP,
                            tr!("Ver todos"),
                            text::font(14.0, SemiBold),
                            [t.text_dim, t.text],
                            200.0,
                        );
                        all_music = r.clicked();
                    }
                    let y = corner.y + line(18.0) + 12.0;
                    let y = y + self.songs.show(ui, pos2(corner.x, y), width - 16.0, FEW, cx) + 22.0;
                    if count > 0 {
                        title(ui, y, tr!("Videos"));
                    }
                    y + line(18.0) + 12.0 - corner.y
                }
                Part::Footer => {
                    let c = ui.max_rect().min + vec2(width / 2.0, 35.0);
                    let error = if music || blank { &self.music_error } else { &self.error };
                    if if music { self.music_loading } else { loading || blank && self.music_loading } {
                        Spinner::new().size(26.0).paint(ui.painter(), c);
                    } else if !error.is_empty() {
                        again = notice(ui, c, &tr!("No se pudieron cargar los guardados de tu cuenta: %1", error), 13.0).clicked();
                    } else {
                        return 0.0;
                    }
                    70.0
                }
                Part::Cell(i) => {
                    let i = shown[i];
                    let o = VideoThumb::new(&self.list.videos()[i]).unsave(true).show(ui, cx);
                    if o.unsave {
                        unsave = Some(i);
                    } else if o.response.clicked() {
                        open = Some(i);
                    }
                    0.0
                }
            })
        });
        let some_music = matches!(show, Show::All | Show::Music) && (self.songs.count() > 0 || self.music_loading);
        let empty = if music { true } else { count == 0 && !loading && !(self.list.feed.model.has_more && self.error.is_empty()) };
        let failed = !music && !self.error.is_empty() || matches!(show, Show::All | Show::Music) && !self.music_error.is_empty();
        if empty && !some_music && !failed {
            Self::nothing(ui, area, music);
        }
        if music {
            if again || out.left < 600.0 && self.music_error.is_empty() {
                self.more_music(cx);
            }
        } else if again && blank {
            self.more_music(cx);
        } else if again || out.wants(600.0, &self.list.feed.model, &self.error) {
            self.more(cx);
        }
        if all_music {
            self.select(Show::Music);
        }
        if let Some(m) = self.songs.send.take() {
            self.share.open(tr!("Compartir sonido"), &sound::link(&m.id), Share::Music(Box::new(m)), cx);
        }
        self.share.show(ui.ctx(), cx);
        if let Some(i) = unsave {
            let item = self.list.videos()[i].clone();
            self.unsave(&item, cx);
        } else if let Some(i) = open {
            self.songs.stop();
            self.list.open(i, cx);
        }
    }

    fn dev(&mut self, act: &str, cx: &mut AppCtx) -> Option<u32> {
        match act.split_once(':').unwrap_or((act, "")) {
            ("open", i) => self.list.open(i.parse().unwrap_or(0), cx),
            ("back", _) => self.list.close(cx),
            ("show", i) => self.select(SHOWS[i.parse::<usize>().unwrap_or(0).min(3)]),
            ("song", i) => self.songs.toggle(i.parse().unwrap_or(0), cx),
            ("count", _) => println!("dev: {} guardados", self.list.videos().len()),
            _ => return None,
        }
        Some(3000)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use lk_model::User;

    #[test]
    fn llega_la_cuenta_y_no_se_repiten() {
        let ctx = egui::Context::default();
        crate::install(&ctx);
        let mut cx = AppCtx::offline(&ctx);
        let mut s = Saved::default();
        s.active(true, &mut cx);
        assert!(!s.list.feed.model.loading);
        let me = User { sec_uid: "yo".into(), ..Default::default() };
        cx.me = Some(me.clone());
        s.event(&Event::Api(lk_api::Event::MeReceived(me)), &mut cx);
        let page = |ids: [&str; 2]| {
            let items = ids.map(|id| Item { id: id.into(), ..Default::default() }).to_vec();
            Event::Api(lk_api::Event::UserVideosReceived {
                sec_uid: "yo".into(),
                kind: "saved".into(),
                items,
                next_cursor: "2".into(),
                has_more: true,
            })
        };
        s.event(&page(["1", "2"]), &mut cx);
        s.event(&page(["8", "9"]), &mut cx);
        s.more(&cx);
        s.event(&page(["2", "3"]), &mut cx);
        assert_eq!(s.list.videos().iter().map(|v| v.id.as_str()).collect::<Vec<_>>(), ["1", "2", "3"]);
        let song = |id: &str| lk_model::Song { music: lk_model::Music { id: id.into(), ..Default::default() }, saved: true };
        let songs = |ids: &[&str], cursor: &str, more| {
            let songs = ids.iter().map(|id| song(id)).collect();
            Event::Api(lk_api::Event::SavedMusicReceived { songs, next_cursor: cursor.into(), has_more: more, error: String::new() })
        };
        s.event(&songs(&["a", "b"], "30", true), &mut cx);
        s.more_music(&cx);
        s.event(&songs(&["b", "c"], "60", false), &mut cx);
        assert_eq!((s.songs.count(), s.music_more), (3, false));
        s.event(&Event::Api(lk_api::Event::MusicSaved { music_id: "b".into(), saved: false, error: String::new() }), &mut cx);
        assert_eq!(s.songs.list.iter().map(|s| s.music.id.as_str()).collect::<Vec<_>>(), ["a", "c"]);
        s.removed("2", &mut cx);
        assert_eq!(s.list.videos().len(), 2);
        s.event(&Event::Api(lk_api::Event::SaveResult { item_id: "2".into(), saved: false, ok: false }), &mut cx);
        assert_eq!(s.list.videos().iter().map(|v| v.id.as_str()).collect::<Vec<_>>(), ["1", "2", "3"]);
    }

    #[test]
    fn volver_a_entrar_con_una_pagina_en_camino() {
        let ctx = egui::Context::default();
        crate::install(&ctx);
        let mut cx = AppCtx::offline(&ctx);
        cx.me = Some(User { sec_uid: "yo".into(), ..Default::default() });
        let mut s = Saved { list: Viewer::of_saved(), ..Default::default() };
        let videos = |id: &str, next: &str| {
            let items = vec![Item { id: id.into(), ..Default::default() }];
            let (sec_uid, kind, next_cursor) = ("yo".into(), "saved".into(), next.into());
            Event::Api(lk_api::Event::UserVideosReceived { sec_uid, kind, items, next_cursor, has_more: true })
        };
        let songs = |id: &str, next: &str| {
            let music = lk_model::Music { id: id.into(), ..Default::default() };
            let songs = vec![lk_model::Song { music, saved: true }];
            Event::Api(lk_api::Event::SavedMusicReceived { songs, next_cursor: next.into(), has_more: true, error: String::new() })
        };
        s.active(true, &mut cx);
        s.event(&videos("1", "24"), &mut cx);
        s.event(&songs("a", "30"), &mut cx);
        s.more(&cx);
        s.more_music(&cx);
        s.active(false, &mut cx);
        s.active(true, &mut cx);
        s.event(&videos("2", "48"), &mut cx);
        s.event(&songs("b", "60"), &mut cx);
        assert!(s.list.videos().is_empty() && s.songs.count() == 0);
        assert!(s.list.feed.model.loading && s.music_loading && s.cursor == "0" && s.music_cursor == "0");
        s.event(&videos("1", "24"), &mut cx);
        s.event(&songs("a", "30"), &mut cx);
        assert_eq!((s.list.videos()[0].id.as_str(), s.songs.list[0].music.id.as_str()), ("1", "a"));
    }

    #[test]
    fn si_fallan_los_sonidos_se_dice() {
        let ctx = egui::Context::default();
        crate::install(&ctx);
        let mut cx = AppCtx::offline(&ctx);
        cx.me = Some(User { sec_uid: "yo".into(), ..Default::default() });
        let mut s = Saved { list: Viewer::of_saved(), ..Default::default() };
        s.active(true, &mut cx);
        let (sec_uid, kind, next_cursor) = ("yo".into(), "saved".into(), "-1".into());
        s.event(&Event::Api(lk_api::Event::UserVideosReceived { sec_uid, kind, items: vec![], next_cursor, has_more: false }), &mut cx);
        let (next_cursor, error) = (String::new(), "límite".to_owned());
        s.event(&Event::Api(lk_api::Event::SavedMusicReceived { songs: vec![], next_cursor, has_more: false, error }), &mut cx);
        let mut words = Vec::new();
        for i in 0..2 {
            let screen_rect = Some(Rect::from_min_size(egui::Pos2::ZERO, vec2(1000.0, 800.0)));
            let out = ctx.run_ui(egui::RawInput { time: Some(i as f64), screen_rect, ..Default::default() }, |ui| s.ui(ui, &mut cx));
            let text =
                |s: &egui::epaint::ClippedShape| if let egui::Shape::Text(t) = &s.shape { Some(t.galley.job.text.clone()) } else { None };
            words = out.shapes.iter().filter_map(text).collect();
            out.drop_without_applying_deltas();
        }
        assert!(words.iter().any(|w| w.contains("límite")), "{words:?}");
    }
}
