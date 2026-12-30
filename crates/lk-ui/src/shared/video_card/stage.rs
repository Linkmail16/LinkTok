use super::{VideoCard, aspect, caption, is_images, is_live};
use crate::anim::{self, Ease};
use crate::app::AppCtx;
use crate::components::{Spinner, touch};
use crate::icons::Icon;
use crate::images::Img;
use crate::mirror;
use crate::paint;
use crate::player::VideoFrame;
use crate::state::{format_count, format_time};
use crate::text::{self, Bold, Regular, SemiBold};
use crate::theme::{argb, theme};
use egui::epaint::{Mesh, Vertex, WHITE_UV};
use egui::{Align2, Color32, CornerRadius, Id, Painter, Rect, Sense, Shape, Stroke, Ui, pos2, vec2};
use lk_lang::tr;
use lk_model::Item;

pub(super) const RADIUS: f32 = 16.0;
const JUMPED: std::time::Duration = std::time::Duration::from_millis(900);

pub(crate) fn fade(p: &Painter, rect: Rect, top: f32, bottom: f32, stops: &[(f32, Color32)]) {
    let mut ys: Vec<f32> = stops.iter().map(|s| rect.top() + rect.height() * s.0).collect();
    let steps = |r: f32| (0..=(r * 1.5) as usize).map(move |i| r * i as f32 / (r * 1.5).floor().max(1.0));
    ys.extend(steps(top).map(|d| rect.top() + d));
    ys.extend(steps(bottom).map(|d| rect.bottom() - d));
    ys.sort_by(f32::total_cmp);
    ys.dedup_by(|a, b| (*a - *b).abs() < 0.01);
    let color = |y: f32| {
        let k = (y - rect.top()) / rect.height();
        let i = stops.iter().rposition(|s| s.0 <= k + 1e-4).unwrap_or(0);
        match stops.get(i + 1) {
            Some(b) => anim::mix(stops[i].1, b.1, ((k - stops[i].0) / (b.0 - stops[i].0)).clamp(0.0, 1.0)),
            None => stops[i].1,
        }
    };
    let inset = |y: f32| {
        let of = |r: f32, d: f32| if d >= r { 0.0 } else { r - (r * r - (r - d) * (r - d)).max(0.0).sqrt() };
        of(top, y - rect.top()).max(of(bottom, rect.bottom() - y))
    };
    let f = 0.5 / p.pixels_per_point();
    let mut m = Mesh::default();
    for y in &ys {
        let (c, i) = (color(*y), inset(*y));
        for (x, c) in [
            (rect.left() + i - f, Color32::TRANSPARENT),
            (rect.left() + i + f, c),
            (rect.right() - i - f, c),
            (rect.right() - i + f, Color32::TRANSPARENT),
        ] {
            m.vertices.push(Vertex { pos: pos2(x, *y), uv: WHITE_UV, color: c });
        }
    }
    for r in 0..ys.len().saturating_sub(1) as u32 {
        for s in 0..3 {
            let a = r * 4 + s;
            m.indices.extend([a, a + 1, a + 4, a + 4, a + 1, a + 5]);
        }
    }
    p.add(Shape::mesh(m));
}

pub(crate) fn keep(outer: Rect, r: Rect) -> Rect {
    if mirror::on() { r.translate(vec2(outer.left() + outer.right() - r.left() - r.right(), 0.0)) } else { r }
}

pub(super) fn rect(full: Rect, item: &Item) -> Rect {
    let room = vec2((full.width() - 168.0).max(160.0), (full.height() - 40.0).max(200.0));
    let a = aspect(item);
    let h = room.y.min(room.x / a);
    let r = Rect::from_center_size(full.center(), vec2(h * a, h));
    Rect::from_min_size(pos2(r.left().floor(), r.top().floor()), r.size())
}

fn centered(p: &Painter, label: &str, px: f32, weight: text::Weight, color: Color32, width: f32) -> std::sync::Arc<egui::Galley> {
    text::Text::new(label).size(px).weight(weight).color(color).align(egui::Align::Center).layout(p, width)
}

pub(super) fn faded(p: &Painter, k: f32) -> Painter {
    let mut p = p.clone();
    p.multiply_opacity(k);
    p
}

impl VideoCard {
    pub(super) fn paint_media(&self, p: &Painter, stage: Rect, id: Id, item: &Item, frame: Option<VideoFrame>, cx: &AppCtx) {
        let shadow = egui::Shadow { offset: [0, 10], blur: 40, spread: 0, color: argb(0x99000000) };
        p.add(shadow.as_shape(stage, CornerRadius::from(RADIUS)));
        p.rect_filled(stage, RADIUS, Color32::BLACK);
        if is_images(item) {
            self.paint_photos(p, stage, id, item, cx);
        } else {
            if let Some(f) = frame {
                paint::image(p, stage, RADIUS, f.texture, f.size, Color32::WHITE);
            }
            let hide = self.framed && !item.video.audio_only;
            let k = anim::value(p.ctx(), id.with("portada"), if hide { 0.0 } else { 1.0 }, 250, Ease::Linear);
            if k > 0.0
                && let Img::Ready(r) = cx.images.cover(&item.video.cover, stage.size())
            {
                paint::image(p, stage, RADIUS, r.texture.id(), r.texture.size_vec2(), Color32::WHITE.gamma_multiply(k));
            }
        }
        let top = Rect::from_min_size(stage.min, vec2(stage.width(), 90.0));
        fade(p, top, RADIUS, 0.0, &[(0.0, argb(0x66000000)), (1.0, Color32::TRANSPARENT)]);
        let h = (stage.height() * 0.45).min(260.0).round();
        let bottom = Rect::from_min_max(pos2(stage.left(), stage.bottom() - h), stage.max);
        fade(p, bottom, 0.0, RADIUS, &[(0.0, Color32::TRANSPARENT), (0.6, argb(0x80000000)), (1.0, argb(0xcc000000))]);
    }

    pub(super) fn paint_states(&mut self, p: &Painter, stage: Rect, card: Rect, id: Id, item: &Item, cx: &AppCtx) {
        let t = theme();
        let (ctx, c) = (p.ctx().clone(), stage.center());
        let glyph = |p: &Painter, k: f32| {
            p.circle_filled(c, 38.0 * k, t.glass_dark);
            Icon::new("play").size(34.0).color(Color32::WHITE).scale(k).paint(p, c + vec2(if mirror::on() { -3.0 } else { 3.0 } * k, 0.0));
        };
        let show = anim::toggle(&ctx, id.with("pausa"), self.paused, 160, Ease::Linear);
        let scale = anim::value(&ctx, id.with("pausa-t"), if self.paused { 1.0 } else { 0.8 }, 200, Ease::OutBack);
        if show > 0.0 {
            glyph(&faded(p, show), scale);
        }
        if self.afk {
            let a = text::galley(p, tr!("¿Sigues ahí?"), text::font(15.0, Bold), Color32::WHITE, stage.width() - 48.0, 1);
            let b = centered(
                p,
                tr!("Pausamos el video por inactividad. Tócalo para seguir."),
                12.0,
                Regular,
                argb(0xd0ffffff),
                stage.width() - 48.0,
            );
            let size = vec2(a.size().x.max(b.size().x) + 32.0, a.size().y + b.size().y + 22.0);
            let r = Rect::from_center_size(c + vec2(0.0, 70.0), size);
            p.rect_filled(r, 14.0, t.glass_dark);
            let y = text::put(p, pos2(c.x, r.top() + 10.0), Align2::CENTER_TOP, a).bottom();
            p.galley(pos2(c.x, y + 2.0), b, Color32::WHITE);
        }
        if let Some(start) = self.flash {
            let ms = ((ctx.time() - start) * 1000.0) as f32;
            if ms < 440.0 {
                glyph(&faded(p, 1.0 - ((ms - 120.0) / 320.0).clamp(0.0, 1.0)), 1.0 + 0.35 * Ease::OutQuad.at(ms / 440.0));
                ctx.request_repaint();
            } else {
                self.flash = None;
            }
        }
        let cue = self.cue(cx);
        if !cue.is_empty() {
            let g = text::Text::new(cue)
                .size(15.0)
                .weight(SemiBold)
                .color(Color32::WHITE)
                .align(egui::Align::Center)
                .layout(p, (stage.width() - 64.0).min(card.width() - 64.0));
            let size = vec2((g.size().x + 24.0).min(stage.width() - 40.0), g.size().y + 12.0);
            let bottom = stage.bottom() - (stage.height() * 0.22).max(110.0);
            let r = Rect::from_center_size(pos2(c.x, bottom - size.y / 2.0), size);
            p.rect_filled(r, 8.0, argb(0xb3000000));
            p.galley(pos2(c.x, r.top() + 6.0), g, Color32::WHITE);
        }
        if self.is_failed(item) {
            let label =
                if is_live(item) { tr!("Este LIVE ya terminó o no se pudo cargar") } else { tr!("No se pudo reproducir este video") };
            let g = centered(p, label, 13.0, SemiBold, t.on_media, stage.width() - 32.0);
            let top = c.y - (66.0 + g.size().y) / 2.0;
            p.circle_filled(pos2(c.x, top + 28.0), 28.0, t.glass_dark);
            Icon::new("alert").size(26.0).color(t.on_media).paint(p, pos2(c.x, top + 28.0));
            p.galley(pos2(c.x, top + 66.0), g, t.on_media);
        } else if self.sound_only(item) {
            let g = text::Text::new(tr!("Este equipo no puede mostrar este video (formato H.265); solo se escucha"))
                .size(13.0)
                .weight(SemiBold);
            let g = g.color(Color32::WHITE).align(egui::Align::Center).layout(p, stage.width() - 56.0);
            let r = Rect::from_center_size(c, g.size() + vec2(24.0, 16.0));
            p.rect_filled(r, 8.0, argb(0xb3000000));
            p.galley(pos2(c.x, r.top() + 8.0), g, Color32::WHITE);
        } else if self.buffering(item) && !self.paused {
            Spinner::new().size(40.0).color(Color32::WHITE).paint(p, c);
        }
    }

    pub(super) fn captions_button(&mut self, ui: &Ui, stage: Rect, id: Id, item: &Item, cx: &mut AppCtx) {
        if caption(item).is_none() || is_live(item) {
            return;
        }
        let (p, on) = (ui.painter(), cx.state.captions);
        let g = text::galley(p, "CC", text::font(12.0, Bold), if on { Color32::BLACK } else { Color32::WHITE }, 99.0, 1);
        let r = Rect::from_min_size(pos2(stage.right() - 34.0 - g.size().x, stage.top() + 14.0), vec2(g.size().x + 20.0, 30.0));
        let r = keep(stage, r);
        p.rect_filled(r, 15.0, if on { Color32::WHITE } else { theme().glass_dark });
        text::put(p, r.center(), Align2::CENTER_CENTER, g);
        if touch(ui, r, id.with("cc")).clicked() {
            self.toggle_captions(item, cx);
        }
    }

    pub(super) fn live_labels(&mut self, ui: &mut Ui, stage: Rect, id: Id, item: &Item, cx: &mut AppCtx) {
        let p = ui.painter();
        let viewers = item.video.room.as_ref().map_or(0, |r| r.viewers);
        let n = text::galley(p, &format_count(viewers), text::font(12.0, SemiBold), Color32::WHITE, 200.0, 1);
        let l = text::galley(p, "LIVE", text::font(12.0, Bold), Color32::WHITE, 99.0, 1);
        let size = vec2(n.size().x + l.size().x + 38.0, 22.0);
        let r = keep(stage, Rect::from_min_size(pos2(stage.right() - 14.0 - size.x, stage.top() + 16.0), size));
        mirror::island(ui, r, |ui| {
            let p = ui.painter();
            let red = r.with_max_x(r.left() + l.size().x + 12.0);
            let dark = r.with_min_x(red.right());
            p.rect_filled(red, 4.0, theme().like);
            text::put(p, red.center(), Align2::CENTER_CENTER, l);
            p.rect_filled(dark, 4.0, argb(0x99000000));
            Icon::new("user").size(12.0).stroke(2.6).color(Color32::WHITE).paint(p, pos2(dark.left() + 11.0, dark.center().y));
            text::put(p, pos2(dark.left() + 21.0, dark.center().y), Align2::LEFT_CENTER, n);
        });
        if self.is_failed(item) {
            return;
        }
        let g = text::galley(
            ui.painter(),
            tr!("Haz clic para ver el LIVE"),
            text::font(14.0, SemiBold),
            Color32::WHITE,
            stage.width() - 84.0,
            1,
        );
        let r = Rect::from_center_size(stage.center() + vec2(0.0, 60.0), vec2(g.size().x + 60.0, 44.0));
        let m = touch(ui, r, id.with("ver"));
        mirror::island(ui, r, |ui| {
            let p = ui.painter();
            paint::rect(p, r, 22.0, argb(if m.hovered() { 0x99000000 } else { 0x66000000 }), Stroke::new(1.0, argb(0x50ffffff)));
            Icon::new("tv").size(16.0).color(Color32::WHITE).paint(p, pos2(r.left() + 26.0, r.center().y));
            text::put(p, pos2(r.left() + 42.0, r.center().y), Align2::LEFT_CENTER, g);
        });
        if m.clicked() {
            self.open_live(item, cx);
        }
    }

    pub(super) fn volume(&self, ui: &mut Ui, stage: Rect, id: Id, cx: &mut AppCtx) {
        let r = keep(stage, Rect::from_min_size(stage.min + vec2(14.0, 14.0), vec2(148.0, 36.0)));
        mirror::island(ui, r, |ui| Self::volume_pill(ui, r.min, id, cx));
    }

    fn volume_pill(ui: &Ui, min: egui::Pos2, id: Id, cx: &mut AppCtx) {
        let t = theme();
        let ctx = ui.ctx().clone();
        let sid = id.with("volumen-barra");
        let dragging = ctx.is_being_dragged(sid);
        let wide = |w: f32| Rect::from_min_size(min, vec2(w, 36.0));
        let w = anim::value(
            &ctx,
            id.with("volumen-ancho"),
            if ctx.data(|d| d.get_temp(sid)).unwrap_or(false) { 148.0 } else { 36.0 },
            200,
            Ease::OutCubic,
        );
        let pill = wide(w);
        let hover = touch(ui, pill, id.with("volumen"));
        let open = hover.contains_pointer() || dragging;
        if ctx.data(|d| d.get_temp::<bool>(sid)) != Some(open) {
            ctx.data_mut(|d| d.insert_temp(sid, open));
            ctx.request_repaint();
        }
        let p = ui.painter().with_clip_rect(pill.intersect(ui.clip_rect()));
        p.rect_filled(pill, 18.0, t.glass_dark);
        let (volume, muted) = (cx.state.volume, cx.state.muted);
        let name = if muted || volume == 0.0 {
            "volume-x"
        } else if volume < 0.5 {
            "volume-1"
        } else {
            "volume-2"
        };
        let icon = Rect::from_min_size(min, vec2(36.0, 36.0));
        Icon::new(name).size(19.0).color(Color32::WHITE).paint(&p, icon.center());
        if touch(ui, icon, id.with("silencio")).clicked() {
            cx.state.toggle_mute();
        }
        let show = anim::toggle(&ctx, id.with("volumen-op"), open, 150, Ease::Linear);
        if show <= 0.0 {
            return;
        }
        let bar = Rect::from_min_size(min + vec2(46.0, 0.0), vec2(84.0, 36.0));
        if open {
            let r = ui.interact(bar.expand2(vec2(6.0, 0.0)), sid, Sense::click_and_drag()).on_hover_cursor(egui::CursorIcon::PointingHand);
            if (r.is_pointer_button_down_on() || r.clicked())
                && let Some(at) = r.interact_pointer_pos()
            {
                let v = ((at.x - bar.left()) / bar.width()).clamp(0.0, 1.0);
                (cx.state.volume, cx.state.muted) = (v, v == 0.0);
            }
        }
        let p = faded(&p, show);
        let value = if cx.state.muted { 0.0 } else { cx.state.volume };
        let track = Rect::from_center_size(bar.center(), vec2(bar.width(), 4.0));
        p.rect_filled(track, 2.0, argb(0x4dffffff));
        let x = track.left() + track.width() * value;
        p.rect_filled(Rect::from_min_max(track.min, pos2(x, track.bottom())), 2.0, Color32::WHITE);
        let k = anim::value(&ctx, id.with("volumen-bola"), if dragging { 1.25 } else { 1.0 }, 100, Ease::Linear);
        p.circle_filled(pos2(x, bar.center().y), 6.0 * k, Color32::WHITE);
    }

    pub(super) fn fast_label(&self, p: &Painter, stage: Rect) {
        let g = text::galley(p, "2x", text::font(13.0, SemiBold), Color32::WHITE, 100.0, 1);
        let r = Rect::from_center_size(pos2(stage.center().x, stage.top() + 30.0), g.size() + vec2(28.0, 12.0));
        p.rect_filled(r, r.height() / 2.0, theme().glass_dark);
        text::put(p, r.center(), Align2::CENTER_CENTER, g);
    }

    pub(super) fn progress(&mut self, ui: &mut Ui, stage: Rect, id: Id) {
        let Some((duration, seekable)) = self.player.as_ref().map(|p| (p.duration(), p.seekable())) else { return };
        let bar = Rect::from_min_max(pos2(stage.left() + 12.0, stage.bottom() - 24.0), pos2(stage.right() - 12.0, stage.bottom() - 6.0));
        let zone = bar.expand2(vec2(0.0, 4.0));
        let (show, frac) =
            mirror::island(ui, zone, |ui| self.progress_bar(ui, bar, zone, id, if seekable { duration } else { 0 }, duration));
        if show > 0.0 {
            let p = faded(ui.painter(), show);
            let secs = duration as f64 / 1000.0;
            let label = format!("{} / {}", format_time(f64::from(frac) * secs), format_time(secs));
            let g = text::galley(&p, &label, text::font(11.0, SemiBold), Color32::WHITE, 200.0, 1);
            let r = Rect::from_min_max(pos2(bar.right() - g.size().x - 14.0, bar.top() - 24.0), pos2(bar.right(), bar.top() - 2.0));
            let r = keep(stage, r);
            p.rect_filled(r, 11.0, theme().glass_dark);
            text::put(&p, r.center(), Align2::CENTER_CENTER, g);
        }
    }

    fn progress_bar(&mut self, ui: &Ui, bar: Rect, zone: Rect, id: Id, jump: i64, duration: i64) -> (f32, f32) {
        let Some(player) = &self.player else { return (0.0, 0.0) };
        let ctx = ui.ctx();
        let mut hot = false;
        if jump > 0 {
            let r = ui.interact(zone, id.with("avance"), Sense::click_and_drag()).on_hover_cursor(egui::CursorIcon::PointingHand);
            let at = r.interact_pointer_pos().map(|p| ((p.x - bar.left()) / bar.width()).clamp(0.0, 1.0));
            if r.is_pointer_button_down_on() {
                self.drag = at.or(self.drag);
            } else if let Some(k) = at.filter(|_| r.clicked()) {
                self.drag = None;
                player.seek((f64::from(k) * jump as f64).round() as i64);
            } else if let Some(k) = self.drag.take() {
                player.seek((k as f64 * jump as f64).round() as i64);
            }
            hot = r.hovered() || self.drag.is_some();
            if let Some(left) = self.jumped.and_then(|t| JUMPED.checked_sub(t.elapsed())) {
                hot = true;
                ctx.request_repaint_after(left);
            }
        } else {
            self.drag = None;
        }
        let frac = self.drag.unwrap_or(if duration > 0 { player.position() as f32 / duration as f32 } else { 0.0 }).clamp(0.0, 1.0);
        let h = anim::value(ctx, id.with("avance-alto"), if hot { 5.0 } else { 3.0 }, 120, Ease::Linear);
        let fill = anim::color(ctx, id.with("avance-color"), if hot { theme().accent } else { argb(0xe6ffffff) }, 120);
        let show = anim::toggle(ctx, id.with("avance-op"), hot, 120, Ease::Linear);
        let p = ui.painter();
        let track = Rect::from_center_size(bar.center(), vec2(bar.width(), h));
        let x = track.left() + track.width() * frac;
        p.rect_filled(track, h / 2.0, argb(0x40ffffff));
        p.rect_filled(Rect::from_min_max(track.min, pos2(x, track.bottom())), h / 2.0, fill);
        if show > 0.0 {
            faded(p, show).circle_filled(pos2(x, bar.center().y), 6.5, Color32::WHITE);
        }
        (show, frac)
    }
}
