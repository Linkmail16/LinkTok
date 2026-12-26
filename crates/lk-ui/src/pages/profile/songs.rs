use super::super::explore::kit::{line, place};
use crate::app::{AppCtx, Go};
use crate::clients::Event;
use crate::components::{IconButton, MenuItem, Popup, Side, Spinner, menu, touch_as};
use crate::icons::Icon;
use crate::images::Img;
use crate::mirror;
use crate::paint;
use crate::player::{Input, MediaEvent, Options, Player};
use crate::shared::sound;
use crate::state::format_count;
use crate::text::{self, Bold, Regular};
use crate::theme::{rgb, theme};
use egui::{Align2, Color32, CursorIcon, Pos2, Rect, Sense, Ui, Vec2, pos2, vec2};
use lk_lang::tr;
use lk_model::{Music, Song, User};
use std::collections::{HashMap, HashSet};
use std::time::Duration;

const ROW: f32 = 96.0;

#[derive(Clone, Copy)]
enum Do {
    Send,
    Download,
    Folder,
    Save,
    CopyLink,
    Videos,
}

#[derive(Default)]
pub(in crate::pages) struct Songs {
    uid: String,
    pub list: Vec<Song>,
    pub loading: bool,
    pub started: bool,
    pub error: String,
    playing: Option<usize>,
    player: Option<Player>,
    volume: f32,
    menu: Popup,
    chosen: usize,
    on_disk: HashSet<String>,
    loading_files: HashMap<String, f64>,
    pub send: Option<Music>,
    drag: Option<f32>,
}

fn clock(secs: f64) -> String {
    let s = secs.max(0.0).round() as u64;
    format!("{:02}:{:02}", s / 60, s % 60)
}

impl Songs {
    pub fn load(&mut self, user: &User, cx: &AppCtx) {
        if self.started && self.error.is_empty() {
            return;
        }
        (self.started, self.loading) = (true, true);
        self.error.clear();
        self.uid.clone_from(&user.uid);
        cx.clients.api.fetch_artist_music(&user.uid, &user.sec_uid);
    }

    pub fn fill(&mut self, songs: &[Song], fresh: bool, cx: &AppCtx) {
        if fresh {
            self.stop();
            (self.playing, self.menu) = (None, Popup::default());
            self.list.clear();
        }
        let new: Vec<_> = songs.iter().filter(|s| self.list.iter().all(|o| o.music.id != s.music.id)).cloned().collect();
        self.list.extend(new);
        self.on_disk = sound::downloaded(&cx.media.downloads_dir());
    }

    pub fn remove(&mut self, id: &str) {
        let Some(at) = self.list.iter().position(|s| s.music.id == id) else { return };
        self.list.remove(at);
        self.menu.close();
        match self.playing {
            Some(i) if i == at => (self.playing, self.player) = (None, None),
            Some(i) if i > at => self.playing = Some(i - 1),
            _ => {}
        }
    }

    pub fn count(&self) -> usize {
        self.list.len()
    }

    pub fn stop(&mut self) {
        (self.player, self.drag) = (None, None);
    }

    fn pause(&self) {
        if let Some(p) = &self.player {
            p.pause();
        }
    }

    fn sounding(&self) -> bool {
        self.player.as_ref().is_some_and(|p| p.playing())
    }

    pub fn toggle(&mut self, i: usize, cx: &mut AppCtx) {
        if self.playing != Some(i) {
            self.drag = None;
        }
        let Some(song) = self.list.get(i) else {
            (self.playing, self.player) = (None, None);
            return;
        };
        if self.playing == Some(i)
            && let Some(p) = &self.player
        {
            if p.playing() {
                p.pause()
            } else {
                p.play()
            }
            return;
        }
        self.playing = Some(i);
        self.volume = cx.state.output_volume();
        let options = Options { volume: self.volume, ..Default::default() };
        self.player = Some(cx.media.player(Input::Url(song.music.play_url.clone()), options));
        cx.state.floating = false;
    }

    pub fn event(&mut self, e: &Event, cx: &mut AppCtx) {
        match e {
            Event::Api(lk_api::Event::ArtistMusicReceived { uid, songs, error }) if self.started && *uid == self.uid => {
                self.loading = false;
                self.error.clone_from(error);
                self.list.clone_from(songs);
                self.on_disk = sound::downloaded(&cx.media.downloads_dir());
                (self.playing, self.player) = (None, None);
            }
            Event::Api(lk_api::Event::MusicSaved { music_id, saved, error }) => {
                let Some(s) = self.list.iter_mut().find(|s| s.music.id == *music_id) else { return };
                if error.is_empty() {
                    cx.toast(if *saved { tr!("Sonido guardado en tu cuenta") } else { tr!("Sonido quitado de guardados") }, "bookmark");
                } else {
                    s.saved = !saved;
                    cx.toast(error.as_str(), "alert");
                }
            }
            Event::Media(MediaEvent::DownloadProgress { key, fraction }) => {
                if let Some(k) = key.strip_prefix("snd:").and_then(|id| self.loading_files.get_mut(id)) {
                    *k = *fraction;
                }
            }
            Event::Media(MediaEvent::DownloadFinished { key, error, .. }) => {
                let Some(id) = key.strip_prefix("snd:") else { return };
                self.loading_files.remove(id);
                if error.is_empty() {
                    self.on_disk.insert(id.into());
                }
            }
            Event::Shown(false) => self.pause(),
            _ => {}
        }
    }

    pub fn follow(&mut self, ui: &Ui, cx: &mut AppCtx) {
        let Some(p) = &self.player else { return };
        if self.volume != cx.state.output_volume() {
            self.volume = cx.state.output_volume();
            p.set_volume(self.volume);
        }
        if p.error().is_some() {
            (self.playing, self.player) = (None, None);
            cx.toast(tr!("No se pudo reproducir la canción"), "alert");
        } else if p.ended() {
            self.toggle(self.playing.map_or(usize::MAX, |i| i + 1), cx);
        } else if p.playing() {
            if !cx.play_allowed() || cx.state.floating {
                p.pause();
            } else {
                ui.ctx().request_repaint_after(Duration::from_millis(100));
            }
        }
    }

    pub fn show(&mut self, ui: &mut Ui, corner: egui::Pos2, width: f32, limit: usize, cx: &mut AppCtx) -> f32 {
        self.follow(ui, cx);
        let columns = if width > 700.0 { 2 } else { 1 };
        let each = (width - (columns - 1) as f32 * 12.0) / columns as f32;
        let count = self.list.len().min(limit);
        for i in 0..count {
            let at = corner + vec2((i % columns) as f32 * (each + 12.0), (i / columns) as f32 * (ROW + 4.0));
            let rect = Rect::from_min_size(at, vec2(each, ROW));
            if ui.is_rect_visible(rect) {
                place(ui, ("canción", i), rect, |ui| self.row(ui, i, rect, cx));
            }
        }
        self.options(ui, cx);
        let rows = count.div_ceil(columns);
        (rows as f32 * (ROW + 4.0) - 4.0).max(0.0)
    }

    fn options(&mut self, ui: &Ui, cx: &mut AppCtx) {
        let Some(song) = self.list.get(self.chosen).filter(|_| self.menu.is_open()) else { return };
        let (id, saved) = (song.music.id.clone(), song.saved);
        let session = cx.clients.services.has_session();
        let mut items = Vec::new();
        if session {
            items.push(MenuItem::new(Do::Send, "send", tr!("Enviar a amigos")));
        }
        if self.on_disk.contains(&id) {
            items.push(MenuItem::new(Do::Folder, "check", tr!("Mostrar en la carpeta")));
        } else {
            items.push(MenuItem::new(Do::Download, "download", tr!("Descargar")));
        }
        if session {
            items.push(MenuItem::new(Do::Save, "bookmark", if saved { tr!("Quitar de favoritos") } else { tr!("Guardar") }));
        }
        items.push(MenuItem::new(Do::CopyLink, "link", tr!("Copiar enlace")));
        items.push(MenuItem::new(Do::Videos, "list", tr!("Videos con este sonido")));
        self.menu.width(250.0);
        let picked = self.menu.show(ui.ctx(), Rect::from_min_size(Pos2::ZERO, Vec2::ZERO), Side::Below, |ui| menu(ui, &items)).flatten();
        let Some(what) = picked else { return };
        self.menu.close();
        let i = self.chosen;
        match what {
            Do::Send => self.send = Some(self.list[i].music.clone()),
            Do::Download => self.download(i, cx),
            Do::Folder => cx.media.open_downloads_dir(),
            Do::Save => self.save(i, cx),
            Do::CopyLink => {
                ui.ctx().copy_text(sound::link(&id));
                cx.toast(tr!("Enlace copiado"), "link");
            }
            Do::Videos => cx.go(Go::Music(self.list[i].music.clone())),
        }
    }

    fn download(&mut self, i: usize, cx: &AppCtx) {
        let m = &self.list[i].music;
        if !m.play_url.is_empty() && self.loading_files.insert(m.id.clone(), 0.0).is_none() {
            cx.media.download(&format!("snd:{}", m.id), vec![m.play_url.clone()], &sound::file_name(m));
        }
    }

    fn save(&mut self, i: usize, cx: &AppCtx) {
        let s = &mut self.list[i];
        s.saved = !s.saved;
        cx.clients.api.save_music(&s.music.id, s.saved);
    }

    fn bar(&mut self, ui: &mut Ui, rect: Rect, total: f64, position: f64) -> bool {
        let t = theme();
        let hit = Rect::from_min_max(pos2(rect.left(), rect.bottom() - 12.0), rect.max);
        let r = ui.interact(hit, ui.unique_id().with("barra"), Sense::click_and_drag()).on_hover_cursor(CursorIcon::PointingHand);
        mirror::island(ui, rect, |ui| {
            let at = r.interact_pointer_pos().map(|p| ((p.x - rect.left()) / rect.width()).clamp(0.0, 1.0));
            if (r.dragged() || r.is_pointer_button_down_on()) && at.is_some() {
                self.drag = at;
            } else if let Some(k) = at.filter(|_| r.clicked())
                && let Some(p) = &self.player
            {
                self.drag = None;
                p.seek((f64::from(k) * total * 1000.0) as i64);
            } else if let Some(k) = self.drag.take()
                && let Some(p) = &self.player
            {
                p.seek((f64::from(k) * total * 1000.0) as i64);
            }
            let done = self.drag.unwrap_or((position / total).min(1.0) as f32);
            let high = if r.hovered() || self.drag.is_some() { 5.0 } else { 3.0 };
            let strip = Rect::from_min_max(pos2(rect.left(), rect.bottom() - high), rect.max);
            let fill = |to: f32, color| {
                let part = strip.with_max_x(rect.left() + rect.width() * to);
                ui.painter().with_clip_rect(part.intersect(ui.clip_rect())).rect_filled(rect, 12.0, color);
            };
            fill(1.0, t.tint);
            fill(done, t.accent);
            if high > 3.0 {
                let x = (rect.left() + rect.width() * done).clamp(rect.left() + 8.0, rect.right() - 8.0);
                ui.painter().circle_filled(pos2(x, strip.center().y), 6.0, t.accent);
            }
        });
        r.hovered() || self.drag.is_some() || r.clicked()
    }

    fn row(&mut self, ui: &mut Ui, i: usize, rect: Rect, cx: &mut AppCtx) {
        let t = theme();
        let song = self.list[i].clone();
        let m = &song.music;
        let mine = self.playing == Some(i);
        let sounding = mine && self.sounding();
        let (position, total) = match &self.player {
            Some(p) if mine => (p.position() as f64 / 1000.0, p.duration() as f64 / 1000.0),
            _ => (0.0, 0.0),
        };
        let p = ui.painter().clone();
        let r = ui.interact(rect, ui.unique_id().with("fila"), Sense::click()).on_hover_cursor(CursorIcon::PointingHand);
        r.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, &m.title));
        let mut open = r.clicked();
        let mut options = r.secondary_clicked().then(|| r.interact_pointer_pos()).flatten();
        p.rect_filled(
            rect,
            12.0,
            if mine {
                t.surface_hi
            } else if r.hovered() {
                t.surface_hover
            } else {
                Color32::TRANSPARENT
            },
        );

        let art = Rect::from_center_size(pos2(rect.left() + 48.0, rect.center().y), Vec2::splat(76.0));
        let play = touch_as(ui, art, "escuchar");
        play.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, if sounding { tr!("Pausar") } else { "play" }));
        match cx.images.cover(&m.cover, art.size()) {
            Img::Ready(tex) => paint::image(&p, art, 0.0, tex.texture.id(), tex.texture.size_vec2(), Color32::WHITE),
            _ => _ = p.rect_filled(art, 8.0, t.surface),
        }
        let dark = if mine {
            0.45
        } else if play.hovered() {
            0.35
        } else {
            0.15
        };
        p.rect_filled(art, 0.0, Color32::BLACK.gamma_multiply(dark));
        if sounding && position == 0.0 {
            Spinner::new().size(22.0).color(Color32::WHITE).paint(&p, art.center());
        } else {
            Icon::new(if sounding { "pause" } else { "play" }).size(26.0).filled(true).color(Color32::WHITE).paint(&p, art.center());
        }

        let session = cx.clients.services.has_session();
        let tools = if session { 114.0 } else { 76.0 };
        let left = rect.right() - 8.0 - tools;
        let button = |k: f32| Rect::from_min_size(pos2(rect.right() - 8.0 - 38.0 * k, rect.center().y - 19.0), Vec2::splat(38.0));
        let look = |icon| IconButton::new(icon).size(38.0).icon_size(19.0).fill(Color32::TRANSPARENT, t.tint);
        if session {
            let color = if song.saved { rgb(0xfa_ce15) } else { t.text };
            if place(ui, "guardar", button(3.0), |ui| ui.add(look("bookmark").filled(song.saved).color(color))).clicked() {
                self.save(i, cx);
            }
        }
        open |= place(ui, "videos", button(2.0), |ui| ui.add(look("list").color(t.text))).clicked();
        let dots = place(ui, "opciones", button(1.0), |ui| ui.add(look("dots").color(t.text)));
        if dots.clicked() {
            options = Some(pos2(dots.rect.right() - 250.0, dots.rect.bottom() + 4.0));
        }

        let x = art.right() + 14.0;
        let w = left - 8.0 - x;
        let mut y = rect.center().y - (line(16.0) + 2.0 * line(13.0) + 8.0) / 2.0;
        text::elide(&p, pos2(x, y), Align2::LEFT_TOP, &m.title, text::font(16.0, Bold), if mine { t.accent } else { t.text }, w);
        y += line(16.0) + 4.0;
        let small = text::font(13.0, Regular);
        let uses = if m.video_count < 1000 {
            tr!("Se usa en %n video(s)", n = m.video_count)
        } else {
            tr!("Se usa en %1 videos", format_count(m.video_count))
        };
        text::elide(&p, pos2(x, y), Align2::LEFT_TOP, &uses, small.clone(), t.text_dim, w);
        y += line(13.0) + 4.0;
        let long = clock(f64::from(m.duration));
        let shown = self.drag.filter(|_| mine).map_or(position, |k| f64::from(k) * total);
        let time = if mine { format!("{} / {long}", clock(shown)) } else { long };
        let after = text::draw(&p, pos2(x, y), Align2::LEFT_TOP, &time, small.clone(), t.text_mute).right() + 12.0;
        let state = match self.loading_files.get(&m.id) {
            Some(k) => Some(("download", format!("{:.0}%", k * 100.0), t.text_dim)),
            None => self.on_disk.contains(&m.id).then(|| ("check", tr!("Descargado").to_owned(), rgb(0x2e_cc71))),
        };
        if let Some((icon, label, color)) = state {
            Icon::new(icon).size(13.0).color(color).paint_at(&p, pos2(after, y + line(13.0) / 2.0), Align2::LEFT_CENTER);
            text::elide(&p, pos2(after + 17.0, y), Align2::LEFT_TOP, &label, small, color, (left - 8.0 - after - 17.0).max(0.0));
        }

        let on_bar = mine && total > 0.0 && self.bar(ui, rect, total, position);
        if let Some(at) = options {
            self.chosen = i;
            self.on_disk = sound::downloaded(&cx.media.downloads_dir());
            self.menu.open_at(ui.ctx(), at);
        } else if on_bar {
        } else if play.clicked() {
            self.toggle(i, cx);
        } else if open {
            cx.go(Go::Music(song.music));
        }
    }

    pub fn dev(&self) {
        println!("dev: {} canciones, suena {:?}", self.list.len(), self.playing);
        if let Some(p) = &self.player {
            println!("dev: canción {} de {} ms, suena {}, error {:?}", p.position(), p.duration(), p.playing(), p.error());
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use lk_model::Music;

    #[test]
    fn relojes() {
        assert_eq!([0.0, 9.4, 187.0, 3600.0].map(clock), ["00:00", "00:09", "03:07", "60:00"]);
    }

    #[test]
    fn llegan_y_guardar_se_deshace() {
        let ctx = egui::Context::default();
        let mut cx = AppCtx::offline(&ctx);
        let mut s = Songs::default();
        s.load(&User { uid: "7".into(), ..Default::default() }, &cx);
        let song = Song { music: Music { id: "1".into(), ..Default::default() }, saved: true };
        let arrive = |uid: &str| {
            Event::Api(lk_api::Event::ArtistMusicReceived {
                uid: uid.into(),
                songs: vec![song.clone(), song.clone()],
                error: String::new(),
            })
        };
        s.event(&arrive("8"), &mut cx);
        assert!(s.loading && s.list.is_empty());
        s.event(&arrive("7"), &mut cx);
        assert_eq!((s.loading, s.list.len()), (false, 2));
        s.event(&Event::Api(lk_api::Event::MusicSaved { music_id: "1".into(), saved: true, error: "límite".into() }), &mut cx);
        assert!(!s.list[0].saved);
        s.drag = Some(0.9);
        s.toggle(1, &mut cx);
        assert_eq!((s.playing, s.drag), (Some(1), None));
        s.toggle(2, &mut cx);
        assert!(s.playing.is_none() && s.player.is_none());
    }
}
