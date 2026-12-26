use crate::anim::{self, Ease};
use crate::app::{AppCtx, Floating, Page};
use crate::clients::Event;
use crate::components::{IconButton, Spinner, at};
use crate::icons::Icon;
use crate::pages::{live::paint_turned, live_room};
use crate::player::{Input, Options, Player};
use crate::shared::fade;
use crate::text::{self, SemiBold};
use crate::theme::{argb, theme};
use egui::{Align2, Color32, Id, Pos2, Rect, Sense, Ui, Vec2, ViewportBuilder, ViewportCommand, ViewportId, pos2, vec2};
use lk_lang::tr;

const RETRIES: u32 = 4;
const STEADY: f64 = 20.0;
const REOPEN: f64 = 0.2;

struct Window {
    video: Floating,
    player: Option<Player>,
    again: Option<f64>,
    retries: u32,
    since: f64,
    size: Vec2,
    place: Pos2,
    playing: bool,
    styled: bool,
    done: bool,
    told_at: f64,
}

const TITLE: &str = "LinkTok — flotante";

pub(crate) fn new(video: &Floating, cx: &mut AppCtx) -> Box<dyn Page> {
    let a = if video.aspect > 0.0 { video.aspect.clamp(0.4, 2.2) } else { 9.0 / 16.0 };
    let w = if a < 1.0 { 250.0 } else { 400.0 };
    let size = vec2(w, (w / a).round());
    cx.state.floating = true;
    if std::env::var_os("LK_DEV_EMBED").is_some() {
        cx.ctx.set_embed_viewports(true);
    }
    Box::new(Window {
        player: Some(open(video, cx)),
        video: video.clone(),
        again: None,
        retries: 0,
        since: cx.ctx.time(),
        size,
        place: corner() - size - vec2(24.0, 24.0),
        playing: true,
        styled: false,
        done: false,
        told_at: 0.0,
    })
}

fn open(v: &Floating, cx: &AppCtx) -> Player {
    let volume = cx.state.output_volume();
    if v.room.is_some() {
        return cx.media.player(Input::Live(v.url.clone()), Options { volume, ..Default::default() });
    }
    cx.media.player(
        Input::Url(v.url.clone()),
        Options { loops: true, volume, speed: cx.state.speed, start_at: v.position, ..Default::default() },
    )
}

fn corner() -> Pos2 {
    let a = lk_desktop::window::work_area(None);
    pos2((a.x + a.width) as f32 / a.scale, (a.y + a.height) as f32 / a.scale)
}

impl Window {
    fn dev(&mut self, ctx: &egui::Context) {
        if crate::dev::hooks().testing && ctx.time() >= self.told_at {
            self.told_at = ctx.time() + 3.0;
            let position = self.player.as_ref().map_or(0, |p| p.position());
            println!("dev: flotante pos={position} sonando={} giro={}", self.is_playing(), self.video.turn);
        }
    }

    fn is_playing(&self) -> bool {
        self.player.as_ref().is_some_and(|p| p.playing())
    }

    fn toggle(&mut self, now: f64) {
        match &self.player {
            Some(p) if p.playing() => p.pause(),
            Some(p) if self.video.room.is_none() => p.play(),
            _ => self.reopen(now),
        }
    }

    fn reopen(&mut self, now: f64) {
        self.player = None;
        self.again = Some(now + REOPEN);
    }

    fn failed(&mut self, now: f64, cx: &AppCtx) -> bool {
        match &self.video.room {
            Some(room) if self.retries < RETRIES => cx.clients.live.check_alive(&room.id),
            _ => return true,
        }
        self.retries += 1;
        self.reopen(now);
        false
    }

    fn draw(&mut self, ui: &mut Ui) -> bool {
        let t = theme();
        let ctx = ui.ctx().clone();
        self.dev(&ctx);
        let full = ui.max_rect();
        let p = ui.painter().clone();
        p.rect_filled(full, 0.0, Color32::BLACK);
        let shown = self.player.as_ref().is_some_and(|v| paint_turned(v, &p, full, self.video.turn).is_some());
        let playing = self.is_playing() || self.again.is_some();
        if !shown && playing {
            Spinner::new().size(28.0).color(Color32::WHITE).paint(&p, full.center());
        }

        let r = ui.interact(full, Id::unique("flotante"), Sense::click_and_drag());
        if r.drag_started() {
            ctx.send_viewport_cmd(ViewportCommand::StartDrag);
        } else if r.clicked() {
            self.toggle(ctx.time());
            ctx.request_repaint();
        }

        let over = ctx.input(|i| i.pointer.latest_pos().is_some_and(|p| full.contains(p))) || !playing;
        let show = anim::toggle(&ctx, Id::unique("flotante-op"), over, 150, Ease::Linear);
        if show <= 0.0 {
            return false;
        }
        ui.set_opacity(show);
        let p = ui.painter().clone();
        fade(
            &p,
            Rect::from_min_size(full.min, vec2(full.width(), 64.0)),
            0.0,
            0.0,
            &[(0.0, argb(0xb3000000)), (1.0, Color32::TRANSPARENT)],
        );
        if !playing {
            Icon::new("play").size(44.0).filled(true).color(Color32::WHITE).paint(&p, full.center());
        }
        let y = full.top() + 23.0;
        text::elide(
            &p,
            pos2(full.left() + 12.0, y),
            Align2::LEFT_CENTER,
            &self.video.name,
            text::font(12.0, SemiBold),
            Color32::WHITE,
            full.width() - 92.0,
        );
        let button = |ui: &mut Ui, icon: &str, size: f32, x: f32| {
            let b = IconButton::new(icon).size(30.0).icon_size(size).color(Color32::WHITE).fill(t.glass_dark, t.glass_hover);
            at(ui, Rect::from_center_size(pos2(full.right() - x, y), vec2(30.0, 30.0)), |ui| ui.add(b)).clicked()
        };
        let back = button(ui, "maximize", 14.0, 59.0);
        self.done |= back | button(ui, "x", 15.0, 23.0);

        let Some(v) = self.player.as_ref().filter(|_| self.video.room.is_none()) else { return back };
        let line = Rect::from_min_max(pos2(full.left(), full.bottom() - 3.0), full.max);
        p.rect_filled(line, 0.0, argb(0x66ffffff));
        let duration = v.duration();
        if duration > 0 {
            let w = full.width() * (v.position() as f32 / duration as f32).clamp(0.0, 1.0);
            p.rect_filled(Rect::from_min_size(line.min, vec2(w, 3.0)), 0.0, t.accent);
        }
        back
    }
}

impl Page for Window {
    fn event(&mut self, e: &Event, cx: &mut AppCtx) {
        if let (Event::Live(lk_live::Event::RoomEnded { room_id }), Some(room)) = (e, &self.video.room)
            && *room_id == room.id
            && !self.done
        {
            self.done = true;
            cx.state.floating = false;
            cx.toast(tr!("El LIVE terminó"), "tv");
        }
    }

    fn ui(&mut self, ui: &mut Ui, cx: &mut AppCtx) {
        let now = cx.ctx.time();
        let live = self.video.room.is_some();
        if let Some(at) = self.again {
            if now >= at {
                (self.again, self.since) = (None, now);
                self.player = Some(open(&self.video, cx));
                cx.state.floating = true;
            } else {
                cx.ctx.request_repaint_after(std::time::Duration::from_secs_f64(at - now));
            }
        }
        if let Some(p) = &self.player {
            p.set_volume(cx.state.output_volume());
            p.set_speed(if live { 1.0 } else { cx.state.speed });
            if !cx.state.floating && self.playing {
                p.pause();
            }
            if self.retries > 0 && p.position() > 0 && now - self.since > STEADY {
                self.retries = 0;
            }
            if (p.error().is_some() || live && p.ended()) && self.failed(now, cx) {
                (self.done, cx.state.floating) = (true, false);
                return cx.toast(tr!("No se pudo reproducir en la ventana flotante"), "alert");
            }
        }
        let builder = ViewportBuilder::default()
            .with_title(TITLE)
            .with_decorations(false)
            .with_has_shadow(false)
            .with_always_on_top()
            .with_taskbar(false)
            .with_resizable(false)
            .with_active(false)
            .with_visible(!crate::dev::hooks().hide)
            .with_inner_size(self.size)
            .with_position(self.place);
        let (back, closed) = ui.ctx().show_viewport_immediate(ViewportId::from_hash_of("flotante"), builder, |ui, _| {
            let full = ui.max_rect();
            (crate::mirror::island(ui, full, |ui| self.draw(ui)), ui.ctx().input(|i| i.viewport().close_requested()))
        });
        self.done |= closed;
        if !self.styled {
            self.styled = crate::shell::overlay_style(TITLE);
        }
        self.playing = self.is_playing() && !self.done;
        cx.state.floating = self.playing;
        if back {
            cx.ctx.send_viewport_cmd(ViewportCommand::Minimized(false));
            cx.ctx.send_viewport_cmd(ViewportCommand::Visible(true));
            cx.ctx.send_viewport_cmd(ViewportCommand::Focus);
            if let Some(room) = &self.video.room {
                live_room::back_to(room, cx);
            }
        }
    }

    fn done(&self) -> bool {
        self.done
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use lk_model::LiveRoom;

    fn window(room: Option<&str>) -> (AppCtx, Window) {
        let mut cx = AppCtx::offline(&egui::Context::default());
        cx.clients.live.set_anonymous(true);
        let room = room.map(|id| Box::new(LiveRoom { id: id.into(), ..Default::default() }));
        let video = Floating { url: "x".into(), room, ..Default::default() };
        let w = Window {
            player: Some(open(&video, &cx)),
            video,
            again: None,
            retries: 0,
            since: 0.0,
            size: Vec2::ZERO,
            place: Pos2::ZERO,
            playing: true,
            styled: false,
            done: false,
            told_at: 0.0,
        };
        cx.state.floating = true;
        (cx, w)
    }

    #[test]
    fn un_live_se_reintenta_y_un_video_no() {
        let (cx, mut w) = window(Some("1"));
        for n in 1..=RETRIES {
            assert!(!w.failed(5.0, &cx));
            assert_eq!((w.retries, w.again, w.player.is_none()), (n, Some(5.0 + REOPEN), true));
        }
        assert!(w.failed(6.0, &cx));
        let (cx, mut w) = window(None);
        assert!(w.failed(5.0, &cx) && w.again.is_none());
    }

    #[test]
    fn al_terminar_el_live_se_cierra() {
        let (mut cx, mut w) = window(Some("1"));
        let ended = |id: &str| Event::Live(lk_live::Event::RoomEnded { room_id: id.into() });
        w.event(&ended("2"), &mut cx);
        assert!(!w.done && cx.state.floating);
        w.event(&ended("1"), &mut cx);
        assert!(w.done && !cx.state.floating);
        assert_eq!(cx.toast.as_ref().unwrap().text, "El LIVE terminó");
    }
}
