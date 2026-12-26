use crate::app::AppCtx;
use crate::icons::Icon;
use crate::player::{Input, Options, Player};
use crate::state::format_time;
use crate::text::{self, SemiBold};
use crate::theme::{argb, theme};
use egui::{Align2, Color32, Painter, Rect, vec2};
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::rc::Rc;

#[derive(Default)]
pub struct Peeks(HashMap<PathBuf, (Rc<Peek>, f64)>);

pub struct Peek(Player);

impl Peeks {
    pub fn get(&mut self, file: &Path, cx: &AppCtx) -> Rc<Peek> {
        let now = cx.ctx.time();
        if let Some((p, seen)) = self.0.get_mut(file) {
            *seen = now;
            return p.clone();
        }
        let options = Options { audio: false, play: false, volume: 0.0, ..Default::default() };
        let p = Rc::new(Peek(cx.media.player(Input::File(file.into()), options)));
        self.0.insert(file.into(), (p.clone(), now));
        p
    }

    pub fn tidy(&mut self, now: f64) {
        self.0.retain(|_, (_, seen)| now - *seen < 1.0);
    }
}

impl Peek {
    pub fn aspect(&self) -> f32 {
        let (w, h) = self.0.size();
        if h > 0 { w as f32 / h as f32 } else { 0.0 }
    }

    pub fn paint(&self, p: &Painter, rect: Rect, radius: f32, size: f32) {
        match self.0.frame(p.ctx()) {
            Some(f) => crate::paint::image(p, rect, radius, f.texture, f.size, Color32::WHITE),
            None => Icon::new("video").size(22.0).color(theme().text_dim).paint(p, rect.center()),
        }
        let ms = self.0.duration();
        if ms > 0 {
            let (s, font, at) = (format_time(ms as f64 / 1000.0), text::font(size, SemiBold), rect.max - vec2(5.0, 5.0));
            for d in [vec2(1.0, 0.0), vec2(-1.0, 0.0), vec2(0.0, 1.0), vec2(0.0, -1.0)] {
                text::draw(p, at + d, Align2::RIGHT_BOTTOM, &s, font.clone(), argb(0x99000000));
            }
            text::draw(p, at, Align2::RIGHT_BOTTOM, &s, font, Color32::WHITE);
        }
    }
}
