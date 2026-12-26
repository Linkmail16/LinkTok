use super::explore::kit::{Part, Tiles, Viewer, columns, line, place, retry, touch_text};
use crate::anim::{self, Ease};
use crate::app::{AppCtx, Go, Page};
use crate::clients::Event;
use crate::components::{CoverGlow, LkButton, Spinner, VideoThumb, touch_as, turn};
use crate::icons::Icon;
use crate::mirror;
use crate::paint;
use crate::player::{Input, MediaEvent, Options, Player};
use crate::shared::{FeedAction, Share, SharePopup, sound};
use crate::state::{format_count, format_time};
use crate::text::{self, Bold, Regular, Text};
use crate::theme::{alpha, argb, theme};
use egui::{Align2, Color32, Rect, Ui, Vec2, pos2, vec2};
use lk_lang::tr;
use lk_model::Music;
use std::time::Duration;

struct Sound {
    turn: u64,
    id: String,
    info: Music,
    known: bool,
    videos: Viewer,
    cursor: String,
    error: String,
    glow: CoverGlow,
    share: SharePopup,
    player: Option<Player>,
    volume: f32,
    download: Option<f64>,
    active: bool,
}

pub(crate) fn new(music: &Music, cx: &mut AppCtx) -> Box<dyn Page> {
    let mut s = Sound {
        id: music.id.clone(),
        info: music.clone(),
        known: false,
        videos: Viewer::default(),
        cursor: "0".into(),
        error: String::new(),
        turn: turn(),
        glow: CoverGlow::new(&format!("sonido {}", music.id)),
        share: SharePopup::default(),
        player: None,
        volume: 0.0,
        download: None,
        active: false,
    };
    if !s.id.is_empty() {
        cx.clients.api.fetch_music(&s.id);
        s.more(cx);
    }
    Box::new(s)
}

impl Sound {
    fn more(&mut self, cx: &AppCtx) {
        let m = self.videos.model();
        if m.loading || !m.has_more || self.id.is_empty() {
            return;
        }
        m.loading = true;
        self.error.clear();
        cx.clients.api.fetch_music_videos(&self.id, &self.cursor);
    }

    fn again(&mut self, cx: &AppCtx) {
        self.error.clear();
        if !self.known {
            cx.clients.api.fetch_music(&self.id);
        }
        self.more(cx);
    }

    fn cover(&self) -> &str {
        if self.info.cover.is_empty() { &self.info.cover_large } else { &self.info.cover }
    }

    fn playing(&self) -> bool {
        self.player.as_ref().is_some_and(|p| p.playing() && !p.ended())
    }

    fn toggle(&mut self, cx: &AppCtx) {
        match self.player.as_ref().filter(|p| !p.ended() && p.error().is_none()) {
            Some(p) if p.playing() => p.pause(),
            Some(p) => p.play(),
            None if !self.info.play_url.is_empty() => {
                self.volume = cx.state.output_volume();
                let options = Options { volume: self.volume, ..Default::default() };
                self.player = Some(cx.media.player(Input::Url(self.info.play_url.clone()), options));
            }
            None => {}
        }
    }

    fn download(&mut self, cx: &AppCtx) {
        if self.download.is_some() || self.info.play_url.is_empty() {
            return;
        }
        self.download = Some(0.0);
        let music = Music { id: self.id.clone(), ..self.info.clone() };
        cx.media.download(&self.key(), vec![music.play_url.clone()], &sound::file_name(&music));
    }

    fn key(&self) -> String {
        format!("snd:{}", self.id)
    }

    fn backdrop(&mut self, ui: &Ui, top: f32, cx: &AppCtx) {
        let t = theme();
        let page = ui.clip_rect();
        let rect = Rect::from_min_size(pos2(page.left(), top), vec2(page.width(), 300.0));
        let cover = if self.info.cover.is_empty() { &self.info.cover_large } else { &self.info.cover };
        self.glow.paint(ui.painter(), rect, &cx.images, cover, self.active && cx.shown);
        let [a, b] = if t.light { [0.55, 0.65] } else { [0.35, 0.42] }.map(|k| alpha(t.bg, k));
        let middle = rect.top() + (rect.height() * 0.55).round();
        paint::gradient(ui.painter(), rect.with_max_y(middle), 0.0, a, b, false);
        paint::gradient(ui.painter(), rect.with_min_y(middle), 0.0, b, t.bg, false);
    }

    fn picture(&mut self, ui: &mut Ui, rect: Rect, cx: &AppCtx) {
        let t = theme();
        let p = ui.painter().clone();
        let started = self.player.as_ref().is_some_and(|p| !p.ended() && p.error().is_none());
        let r = touch_as(ui, Rect::from_center_size(rect.center(), Vec2::splat(56.0)), "escuchar");
        let ring = anim::toggle(ui.ctx(), r.id.with("borde"), started, 200, Ease::Linear);
        if ring > 0.0 {
            let mut p = p.clone();
            p.multiply_opacity(ring);
            let done = self.player.as_ref().map_or(0.0, |p| p.position() as f32 / p.duration().max(1) as f32);
            paint::square_progress(&p, rect.expand(8.0), done, 20.0, 4.0, t.text, alpha(t.text, 0.25));
        }
        p.rect_filled(rect, 14.0, t.surface_hi);
        cx.images.paint(&p, self.cover(), rect, 14.0);
        if self.info.play_url.is_empty() {
            return;
        }
        let playing = self.playing();
        r.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, if playing { tr!("Pausar") } else { "play" }));
        p.circle_filled(rect.center(), 28.0, argb(if r.hovered() { 0xcc000000 } else { 0x99000000 }));
        let (icon, dx) = if playing { ("pause", 0.0) } else { ("play", 2.0) };
        Icon::new(icon).size(24.0).filled(true).color(Color32::WHITE).paint(&p, rect.center() + vec2(dx, 0.0));
        if r.clicked() {
            self.toggle(cx);
        }
        if self.playing() {
            ui.ctx().request_repaint_after(Duration::from_millis(33));
        }
    }

    fn header(&mut self, ui: &mut Ui, width: f32, cx: &mut AppCtx) -> f32 {
        const TOP: f32 = 32.0;
        let t = theme();
        let corner = ui.max_rect().min;
        self.backdrop(ui, corner.y, cx);
        let picture = Rect::from_min_size(corner + vec2(8.0, TOP), Vec2::splat(180.0));
        mirror::island(ui, picture.expand(8.0), |ui| self.picture(ui, picture, cx));

        let p = ui.painter().clone();
        let (x, w) = (picture.right() + 26.0, width - 214.0);
        let title = if self.info.title.is_empty() { tr!("Sonido") } else { &self.info.title };
        let title = Text::new(title).size(28.0).weight(Bold).lines(2).layout(&p, w);
        let high = title.size().y.ceil();
        let mut y = picture.center().y - (high + 10.0 + line(16.0) + 10.0 + line(14.0) + 10.0 + 44.0) / 2.0;
        text::put(&p, pos2(x, y), Align2::LEFT_TOP, title);
        y += high + 10.0;
        let m = &self.info;
        let (font, plain) = (text::font(16.0, Regular), alpha(t.text, 0.85));
        if m.author_username.is_empty() {
            text::elide(&p, pos2(x, y), Align2::LEFT_TOP, &m.author, font, plain, w);
        } else if touch_text(ui, "autor", pos2(x, y), Align2::LEFT_TOP, &m.author, font, [plain, t.text], w).1.clicked() {
            cx.go(Go::profile(&m.author_username, &m.author_nickname, &m.author_avatar));
        }
        y += line(16.0) + 10.0;
        let mut at = x;
        let total = m.video_count;
        let videos = if total < 1000 { tr!("%n video(s)", n = total) } else { tr!("%1 videos", format_count(total)) };
        let facts = [
            (self.known, videos, 0.8),
            (m.duration > 0, format_time(f64::from(m.duration)), 0.65),
            (m.original, tr!("Sonido original").into(), 0.65),
        ];
        for (_, s, k) in facts.iter().filter(|f| f.0) {
            at = text::draw(&p, pos2(at, y), Align2::LEFT_TOP, s, text::font(14.0, Regular), alpha(t.text, *k)).right() + 14.0;
        }
        y += line(14.0) + 10.0;
        let button = |x: f32| Rect::from_min_size(pos2(x, y), vec2(w, 44.0));
        let share = place(ui, "compartir", button(x), |ui| ui.add(LkButton::new(tr!("Compartir")).icon("share")));
        if share.clicked() {
            let link = sound::link(&self.id);
            let music = Music { id: self.id.clone(), ..self.info.clone() };
            self.share.open(tr!("Compartir sonido"), &link, Share::Music(Box::new(music)), cx);
        }
        if !self.info.play_url.is_empty() {
            let label = self.download.map_or(tr!("Descargar").into(), |k| format!("{:.0}%", k * 100.0));
            let b = LkButton::new(&label).icon("download").glass();
            if place(ui, "descargar", button(share.rect.right() + 10.0), |ui| ui.add(b)).clicked() {
                self.download(cx);
            }
        }
        let y = picture.bottom() + 24.0;
        text::draw(&p, pos2(corner.x + 8.0, y), Align2::LEFT_TOP, tr!("Videos con este sonido"), text::font(18.0, Bold), t.text);
        y + line(18.0) + 16.0 - corner.y
    }
}

impl Page for Sound {
    fn active(&mut self, on: bool, cx: &mut AppCtx) {
        self.active = on;
        self.videos.active(on, cx);
        if !on {
            self.player = None;
        }
    }

    fn event(&mut self, e: &Event, cx: &mut AppCtx) {
        if matches!(e, Event::Recovered) && !self.error.is_empty() {
            self.again(cx);
        }
        self.videos.feed.event(e, cx);
        self.share.event(e, cx);
        match e {
            Event::Api(lk_api::Event::MusicReceived { music_id, music }) if *music_id == self.id => {
                let old = std::mem::replace(&mut self.info, music.clone());
                let new = &mut self.info;
                let known = [(&mut new.play_url, old.play_url), (&mut new.title, old.title), (&mut new.author, old.author)];
                known.into_iter().filter(|(new, _)| new.is_empty()).for_each(|(new, old)| *new = old);
                if new.cover.is_empty() && new.cover_large.is_empty() {
                    (new.cover, new.cover_large) = (old.cover, old.cover_large);
                }
                self.known = true;
            }
            Event::Api(lk_api::Event::MusicVideosReceived { music_id, items, cursor, has_more }) if *music_id == self.id => {
                let from = std::mem::replace(&mut self.cursor, cursor.clone());
                self.videos.page(items.clone(), &from, cursor, *has_more);
            }
            Event::Api(lk_api::Event::MusicError { music_id, message }) if *music_id == self.id => {
                self.videos.model().loading = false;
                self.error.clone_from(message);
            }
            Event::Shown(false) => self.player = None,
            Event::Media(MediaEvent::DownloadProgress { key, fraction }) if *key == self.key() => self.download = Some(*fraction),
            Event::Media(MediaEvent::DownloadFinished { key, .. }) if *key == self.key() => self.download = None,
            _ => {}
        }
    }

    fn ui(&mut self, ui: &mut Ui, cx: &mut AppCtx) {
        self.videos.begin(ui);
        if !cx.play_allowed() {
            self.player = None;
        }
        if self.player.as_ref().is_some_and(|p| p.error().is_some()) {
            self.player = None;
            cx.toast(tr!("No se pudo reproducir la canción"), "alert");
        }
        if let Some(p) = &self.player
            && self.volume != cx.state.output_volume()
        {
            self.volume = cx.state.output_volume();
            p.set_volume(self.volume);
        }
        if self.videos.is_open() {
            if self.videos.show(ui, cx).contains(&FeedAction::NearEnd) {
                self.more(cx);
            }
            return;
        }
        let page = ui.max_rect();
        ui.painter().rect_filled(page, 0.0, theme().bg);
        let width = page.width() - 72.0;
        let (n, cell) = columns(width, 210.0, 2);
        let size = vec2(cell, ((cell - 16.0) * 4.0 / 3.0).round() + 78.0);
        let count = self.videos.videos().len();
        let (mut open, mut again) = (None, false);
        let out = Tiles::new("sonido", count, n, size).of(self.turn, 0).area(36.0, width).bar().show(ui, |ui, part| match part {
            Part::Header => self.header(ui, width, cx),
            Part::Footer => {
                let c = ui.max_rect().min + vec2(width / 2.0, 30.0);
                let m = &self.videos.feed.model;
                if m.loading || count == 0 && m.has_more && self.error.is_empty() {
                    Spinner::new().size(26.0).paint(ui.painter(), c);
                } else if count == 0 {
                    let s = if self.error.is_empty() { tr!("No hay videos con este sonido") } else { &self.error };
                    text::draw(ui.painter(), c, Align2::CENTER_CENTER, s, text::font(14.0, Regular), theme().text_mute);
                    if !self.error.is_empty() {
                        again = retry(ui, c + vec2(0.0, 22.0));
                        return 130.0;
                    }
                }
                60.0
            }
            Part::Cell(i) => {
                if VideoThumb::new(&self.videos.videos()[i]).aspect(4.0 / 3.0).show(ui, cx).response.clicked() {
                    open = Some(i);
                }
                0.0
            }
        });
        if again {
            self.again(cx);
        } else if out.wants(600.0, &self.videos.feed.model, &self.error) {
            self.more(cx);
        }
        if let Some(i) = open {
            if let Some(p) = &self.player {
                p.pause();
            }
            self.videos.open(i, cx);
        }
        self.share.show(ui.ctx(), cx);
    }

    fn dev(&mut self, act: &str, cx: &mut AppCtx) -> Option<u32> {
        match act.split_once(':').unwrap_or((act, "")) {
            ("play", _) => self.toggle(cx),
            ("open", i) => self.videos.open(i.parse().unwrap_or(0), cx),
            ("back", _) => self.videos.close(cx),
            ("count", _) => {
                println!("dev: {} videos", self.videos.videos().len());
                if let Some(p) = &self.player {
                    println!("dev: sonido {} de {} ms, suena {}, error {:?}", p.position(), p.duration(), p.playing(), p.error());
                }
            }
            _ => return None,
        }
        Some(3500)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn se_dibuja_con_lo_que_se_sabe_y_se_completa() {
        let ctx = egui::Context::default();
        crate::install(&ctx);
        let mut cx = AppCtx::offline(&ctx);
        let mut p = new(&Music { id: "5".into(), title: "sonido original".into(), ..Default::default() }, &mut cx);
        let words = |p: &mut Box<dyn Page>, cx: &mut AppCtx, time: f64| {
            let input = egui::RawInput {
                time: Some(time),
                screen_rect: Some(Rect::from_min_size(egui::Pos2::ZERO, vec2(1000.0, 800.0))),
                ..Default::default()
            };
            let out = cx.ctx.clone().run_ui(input, |ui| p.ui(ui, cx));
            let list: Vec<_> = out
                .shapes
                .iter()
                .filter_map(|s| if let egui::Shape::Text(t) = &s.shape { Some(t.galley.job.text.clone()) } else { None })
                .collect();
            out.drop_without_applying_deltas();
            list
        };
        let has = |list: &[String], s: &str| list.iter().any(|w| w == s);
        let first = words(&mut p, &mut cx, 1.0);
        assert!(has(&first, "sonido original") && has(&first, "Compartir") && !has(&first, "Descargar"));
        let music = Music {
            id: "5".into(),
            play_url: "https://x/a.mp3".into(),
            video_count: 1200,
            duration: 61,
            original: true,
            ..Default::default()
        };
        p.event(&Event::Api(lk_api::Event::MusicReceived { music_id: "5".into(), music }), &mut cx);
        let then = words(&mut p, &mut cx, 2.0);
        for s in ["1.2K videos", "1:01", "Sonido original", "Descargar"] {
            assert!(has(&then, s), "{s}: {then:?}");
        }
        p.event(&Event::Api(lk_api::Event::MusicReceived { music_id: "5".into(), music: Music::default() }), &mut cx);
        let then = words(&mut p, &mut cx, 3.0);
        assert!(has(&then, "sonido original") && has(&then, "Descargar"));
        assert!(!has(&then, "Reintentar"));
        p.event(&Event::Api(lk_api::Event::MusicError { music_id: "5".into(), message: "límite".into() }), &mut cx);
        let then = words(&mut p, &mut cx, 4.0);
        assert!(has(&then, "límite") && has(&then, "Reintentar"), "{then:?}");
    }
}
