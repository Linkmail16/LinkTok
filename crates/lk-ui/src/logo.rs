use crate::theme::theme;
use egui::{Color32, Context, Painter, Rect, TextureHandle, TextureOptions, Vec2, pos2, vec2};

pub fn logo(p: &Painter, rect: Rect) {
    crate::icons::paint_mark(p, rect, theme().light);
}

const COLUMNS: usize = 15;
const ROWS: usize = 12;
const FRAMES: usize = COLUMNS * ROWS;
const CELL: f32 = 84.0 / 76.0;
const REST: f64 = 7.0;
const SPIN: f64 = 3.5;

#[derive(Default)]
pub(crate) struct Turning {
    strip: Option<(TextureHandle, bool)>,
    since: Option<f64>,
}

impl Turning {
    pub fn paint(&mut self, p: &Painter, rect: Rect, active: bool) {
        let (ctx, light) = (p.ctx(), theme().light);
        if self.strip.as_ref().is_none_or(|s| s.1 != light) {
            self.strip = load(ctx, light).map(|t| (t, light));
        }
        let now = ctx.time();
        self.since = active.then(|| self.since.unwrap_or(now));
        let at = self.since.map_or(0.0, |s| (now - s) % (REST + SPIN));
        if at >= REST {
            crate::anim::keep(ctx);
        } else if active {
            ctx.request_repaint_after(std::time::Duration::from_secs_f64(REST - at));
        }
        self.draw(p, rect, frame((at - REST) / SPIN));
    }

    pub fn spin(&mut self, p: &Painter, rect: Rect) {
        let light = theme().light;
        if self.strip.as_ref().is_none_or(|s| s.1 != light) {
            self.strip = load(p.ctx(), light).map(|t| (t, light));
        }
        crate::anim::keep(p.ctx());
        self.draw(p, rect, frame(p.ctx().time() % SPIN / SPIN));
    }

    fn draw(&self, p: &Painter, rect: Rect, n: usize) {
        let Some((strip, _)) = &self.strip else { return logo(p, rect) };
        let cell = vec2(1.0 / COLUMNS as f32, 1.0 / ROWS as f32);
        let uv = Rect::from_min_size(pos2((n % COLUMNS) as f32 * cell.x, (n / COLUMNS) as f32 * cell.y), cell);
        p.image(strip.id(), Rect::from_center_size(rect.center(), Vec2::splat(rect.height() * CELL)), uv, Color32::WHITE);
    }
}

fn frame(step: f64) -> usize {
    if step <= 0.0 || step >= 1.0 {
        return 0;
    }
    let e = (step * step * step * (step * (6.0 * step - 15.0) + 10.0)).powf(0.8) - 1.0;
    let turn = 1.0 + 1.6 * e * e * e + 0.6 * e * e;
    ((turn * FRAMES as f64).round() as i64).rem_euclid(FRAMES as i64) as usize
}

fn load(ctx: &Context, light: bool) -> Option<TextureHandle> {
    let png: &[u8] = if light {
        include_bytes!("../../../assets/app/marca_giro_claro.png")
    } else {
        include_bytes!("../../../assets/app/marca_giro.png")
    };
    let i = image::load_from_memory(png).map_err(|e| log::error!("marca_giro: {e}")).ok()?.into_rgba8();
    let pixels = egui::ColorImage::from_rgba_unmultiplied([i.width() as usize, i.height() as usize], &i);
    Some(ctx.load_texture("marca_giro", pixels, TextureOptions::LINEAR))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn el_giro_da_una_vuelta_y_se_pasa_un_pelo() {
        assert_eq!((frame(-1.0), frame(0.0), frame(1.0)), (0, 0, 0));
        let turn: Vec<usize> = (1..100).map(|i| frame(f64::from(i) / 100.0)).collect();
        assert!(turn[1] < 3 && turn[40] > 60, "{turn:?}");
        assert!(turn[60..].iter().any(|n| (1..25).contains(n)) && [0, 1].contains(&turn[98]), "{turn:?}");
    }

    #[test]
    fn solo_repinta_seguido_mientras_gira() {
        let ctx = Context::default();
        let mut mark = Turning::default();
        let mut wait = |time: f64, active: bool| {
            let input = egui::RawInput { time: Some(time), ..Default::default() };
            let mut out = ctx.run_ui(input, |ui| mark.paint(ui.painter(), Rect::from_min_size(pos2(21.0, 24.0), vec2(38.0, 38.0)), active));
            out.textures_delta.clear();
            out.viewport_output[&egui::ViewportId::ROOT].repaint_delay.as_secs_f64()
        };
        for t in [0.0, 0.1, 0.2, 0.3] {
            wait(t, true);
        }
        assert!((5.5..=6.01).contains(&wait(1.0, true)), "descansa");
        assert!(wait(8.0, true) < 0.02, "gira");
        assert!(wait(11.0, true) > 5.0, "vuelve a descansar");
        assert!(wait(18.0, false) > 1e6, "sin la ventana activa, nada");
    }
}
