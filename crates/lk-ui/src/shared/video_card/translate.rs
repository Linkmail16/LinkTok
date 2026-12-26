use super::seeker::{Seeker, Sight};
use super::stage::{RADIUS, faded, keep};
use super::{VideoCard, is_images, is_live};
use crate::anim::{self, Ease};
use crate::app::AppCtx;
use crate::components::touch;
use crate::icons::Icon;
use crate::text::{self, Medium, SemiBold, Text};
use crate::theme::argb;
use egui::{Align, Align2, Color32, Galley, Id, Painter, Pos2, Rect, Stroke, Ui, Vec2, pos2, vec2};
use lk_lang::tr;
use lk_model::Item;
use std::collections::HashMap;
use std::sync::Arc;
use std::time::{Duration, Instant};

const PATIENCE: Duration = Duration::from_millis(2500);
const SMALL: f32 = 11.0;
const LARGE: f32 = 44.0;
const BACK: u32 = 0xff161616;

pub(crate) fn ready() -> bool {
    static ON: std::sync::LazyLock<bool> = std::sync::LazyLock::new(|| cfg!(test) || std::env::var_os("LK_DEV_TRANSLATE").is_some());
    *ON
}

#[derive(Default)]
pub(super) struct Translation {
    by_hand: Option<bool>,
    to: &'static str,
    done: HashMap<String, String>,
    seeker: Option<Seeker>,
    seen: Vec<Sight>,
    last: Vec<Option<[f32; 4]>>,
    since: Option<Instant>,
}

impl Translation {
    fn of(&self, text: &str) -> Option<&str> {
        self.done.get(text).map(String::as_str).filter(|t| !t.is_empty())
    }

    fn useless(&self, item: &Item) -> bool {
        let known = |t: &String| self.done.get(t).is_some_and(String::is_empty) || !lk_api::speaks(t);
        !self.done.is_empty() && known(&item.desc) && item.video.texts.iter().all(known)
    }
}

impl VideoCard {
    fn translating(&self, item: &Item, cx: &AppCtx) -> bool {
        ready() && self.translation.by_hand.unwrap_or(cx.settings.playback.translate) && lk_api::translatable(item, lk_lang::code())
    }

    pub(super) fn sync_translation(&mut self, item: &Item, cx: &AppCtx) {
        let on = self.seen && !is_live(item) && self.translating(item, cx);
        let t = &mut self.translation;
        if t.to != lk_lang::code() {
            (t.to, t.seeker) = (lk_lang::code(), None);
            t.done.clear();
        }
        if !on {
            (t.seeker, t.since) = (None, None);
            t.seen.clear();
            t.last.clear();
            return;
        }
        if t.since.is_none() {
            t.since = Some(Instant::now());
            cx.ctx.request_repaint_after(PATIENCE);
            for text in std::iter::once(&item.desc).chain(&item.video.texts) {
                if !t.done.contains_key(text) && lk_api::speaks(text) {
                    cx.clients.api.fetch_translation(text, t.to);
                }
            }
        }
        let texts = &item.video.texts;
        let wanted = !is_images(item) && self.player.is_some() && texts.iter().any(|x| t.of(x).is_some());
        if !wanted {
            t.seeker = None;
        } else if t.seeker.is_none() {
            t.seeker = Some(Seeker::new(texts.clone(), cx.clients.wake.clone()));
        }
    }

    pub(super) fn translated(&mut self, text: &str, to: &str, result: &str, item: &Item, cx: &AppCtx) {
        let mine = item.desc == text || item.video.texts.iter().any(|t| t == text);
        if mine && to == self.translation.to {
            self.translation.done.insert(text.into(), result.into());
            self.sync_translation(item, cx);
        }
    }

    pub(in crate::shared) fn toggle_translation(&mut self, item: &Item, cx: &AppCtx) {
        self.translation.by_hand = Some(!self.translating(item, cx));
        self.sync_translation(item, cx);
    }

    pub(super) fn description<'a>(&'a self, item: &'a Item, cx: &AppCtx) -> &'a str {
        self.translation.of(&item.desc).filter(|_| self.translating(item, cx)).unwrap_or(&item.desc)
    }

    pub(super) fn translation_label(&self, item: &Item, cx: &AppCtx) -> Option<&'static str> {
        if !ready() || is_live(item) || !lk_api::translatable(item, lk_lang::code()) || self.translation.useless(item) {
            return None;
        }
        Some(if self.translating(item, cx) { tr!("Ver original") } else { tr!("Ver traducción") })
    }

    pub(super) fn translation_link(&mut self, ui: &Ui, at: Pos2, id: Id, label: &str, item: &Item, cx: &AppCtx) {
        let p = ui.painter();
        let g = text::galley(p, label, text::font(12.0, SemiBold), Color32::PLACEHOLDER, 260.0, 1);
        let r = Rect::from_min_size(at, vec2(g.size().x + 19.0, LINK));
        let m = touch(ui, r.expand2(vec2(4.0, 3.0)), id.with("traducir"));
        let color = if m.hovered() { Color32::WHITE } else { argb(0xccffffff) };
        Icon::new("translate").size(13.0).stroke(2.2).color(color).paint(p, pos2(r.left() + 6.5, r.center().y));
        let to = Align2::LEFT_CENTER.anchor_size(pos2(r.left() + 19.0, r.center().y), g.size());
        p.galley(to.min, g, color);
        if m.hovered() {
            p.hline(to.x_range(), to.bottom() - 2.0, Stroke::new(1.0, Color32::WHITE));
        }
        if m.clicked() {
            self.toggle_translation(item, cx);
        }
    }

    pub(super) fn paint_translation(&mut self, p: &Painter, stage: Rect, id: Id, item: &Item) {
        let t = &mut self.translation;
        let Some(since) = t.since else { return };
        if let (Some(s), Some(player)) = (&mut t.seeker, &self.player) {
            s.tick(player);
            t.seen = s.seen();
        }
        let texts = &item.video.texts;
        let mut last = std::mem::take(&mut t.last);
        last.resize(texts.len(), None);
        let mut lost: Vec<&str> = Vec::new();
        let any = t.seen.iter().any(|s| s.ever);
        let late = since.elapsed() >= PATIENCE && (!any || self.loops > 0);
        for (i, text) in texts.iter().enumerate() {
            let sight = t.seen.get(i).copied().unwrap_or_default();
            if let Some(s) = sight.spot {
                last[i] = Some(s.area);
            }
            let Some(said) = t.of(text) else { continue };
            let show = anim::toggle(p.ctx(), id.with(("traducido", i)), sight.spot.is_some(), 140, Ease::Linear);
            if let Some(a) = last[i].filter(|_| show > 0.0) {
                let at = |x: f32, y: f32| stage.min + stage.size() * vec2(x, y);
                let lines = text.trim().lines().count().max(sight.spot.map_or(1, |s| s.lines));
                over(&faded(p, show), stage, keep(stage, Rect::from_min_max(at(a[0], a[1]), at(a[2], a[3]))), lines, said);
            }
            if late && !sight.ever {
                lost.push(said);
            }
        }
        let show = anim::toggle(p.ctx(), id.with("traducido-arriba"), !lost.is_empty(), 180, Ease::Linear);
        if show > 0.0 && !lost.is_empty() {
            above(&faded(p, show), stage, &lost.join("\n"));
        }
        t.last = last;
    }

    pub(super) fn dev_translation(&self) -> String {
        let t = &self.translation;
        let spot = |s: &Sight| s.spot.map_or(if s.ever { "se fue" } else { "-" }.into(), |s| format!("{:.2?}", s.area));
        let seen: Vec<String> = t.seen.iter().map(spot).collect();
        format!(
            " traducción={} textos={} [{}] {}",
            t.since.is_some(),
            t.done.values().filter(|d| !d.is_empty()).count(),
            seen.join(" "),
            t.seeker.as_ref().map_or("sin buscar".into(), Seeker::report)
        )
    }
}

pub(super) const LINK: f32 = 16.0;

fn lay(p: &Painter, text: &str, px: f32, width: f32, lines: usize) -> Arc<Galley> {
    Text::new(text).size(px).weight(SemiBold).color(Color32::WHITE).align(Align::Center).lines(lines).layout(p, width)
}

fn over(p: &Painter, stage: Rect, spot: Rect, lines: usize, said: &str) {
    let line = spot.height() / lines as f32;
    let pad = vec2((line * 0.3).clamp(5.0, 14.0), (line * 0.12).clamp(3.0, 8.0));
    let inner = Vec2::new(spot.width().max(stage.width() * 0.22), spot.height());
    let mut px = (line * 0.8).clamp(SMALL, LARGE);
    let mut g = lay(p, said, px, inner.x, 99);
    while px > SMALL && (g.size().y > inner.y + 2.0 || g.size().x > inner.x + 1.0) {
        px = (px * 0.93).max(SMALL);
        g = lay(p, said, px, inner.x, 99);
    }
    if g.size().y > inner.y * 1.6 {
        g = lay(p, said, px, (stage.width() - 32.0).max(inner.x).min(inner.x * 1.6), 99);
    }
    let size = vec2(spot.width().max(g.size().x), spot.height().max(g.size().y)) + pad * 2.0;
    let mut r = Rect::from_center_size(spot.center(), size.min(stage.size() - vec2(8.0, 8.0)));
    let fix = |a: f32, b: f32, lo: f32, hi: f32| (lo - a).max(0.0) - (b - hi).max(0.0);
    r = r.translate(vec2(
        fix(r.left(), r.right(), stage.left() + 4.0, stage.right() - 4.0),
        fix(r.top(), r.bottom(), stage.top() + 4.0, stage.bottom() - 4.0),
    ));
    p.rect_filled(r, (line * 0.25).clamp(5.0, 12.0), argb(BACK));
    p.galley(pos2(r.center().x, r.center().y - g.size().y / 2.0), g, Color32::WHITE);
}

fn above(p: &Painter, stage: Rect, said: &str) {
    let width = (stage.width() - 92.0).clamp(80.0, 420.0);
    let g = Text::new(said).size(13.0).weight(Medium).color(Color32::WHITE).lines(5).layout(p, width);
    let size = vec2(g.size().x + 46.0, g.size().y + 16.0);
    let r = Rect::from_min_size(pos2(stage.center().x - size.x / 2.0, stage.top() + 58.0), size);
    p.rect_filled(r, RADIUS.min(r.height() / 2.0), argb(0xd9161616));
    Icon::new("translate").size(15.0).stroke(2.0).color(argb(0xd0ffffff)).paint(p, pos2(r.left() + 21.0, r.top() + 16.0));
    p.galley(pos2(r.left() + 36.0, r.top() + 8.0), g, Color32::WHITE);
}

#[cfg(test)]
mod tests {
    use super::*;
    use lk_model::Video;

    fn item() -> Item {
        let video = Video { lang: "en".into(), translatable: true, texts: vec!["wait for it".into()], ..Default::default() };
        Item { id: "1".into(), desc: "Good morning #fyp".into(), video, ..Default::default() }
    }

    #[test]
    fn se_pide_se_ve_y_se_quita() {
        lk_lang::only_here(Some("es"));
        let cx = AppCtx::offline(&egui::Context::default());
        let (item, mut card) = (item(), VideoCard::new(&item()));
        card.seen = true;
        card.sync_translation(&item, &cx);
        assert!(card.translation.since.is_none() && card.translation.seeker.is_none());
        assert_eq!(card.translation_label(&item, &cx), Some("Ver traducción"));

        card.toggle_translation(&item, &cx);
        assert_eq!((card.translation_label(&item, &cx), card.description(&item, &cx)), (Some("Ver original"), "Good morning #fyp"));
        card.translated("Good morning #fyp", "fr", "Bonjour #fyp", &item, &cx);
        card.translated("otra cosa", "es", "nada", &item, &cx);
        assert_eq!(card.description(&item, &cx), "Good morning #fyp");
        card.translated("Good morning #fyp", "es", "Buenos días #fyp", &item, &cx);
        assert_eq!(card.description(&item, &cx), "Buenos días #fyp");
        assert!(card.translation.seeker.is_none());

        card.toggle_translation(&item, &cx);
        assert_eq!((card.translation_label(&item, &cx), card.description(&item, &cx)), (Some("Ver traducción"), "Good morning #fyp"));
        assert!(card.translation.since.is_none());
    }

    #[test]
    fn con_el_ajuste_puesto_y_sin_nada_que_traducir() {
        lk_lang::only_here(Some("es"));
        let mut cx = AppCtx::offline(&egui::Context::default());
        cx.settings.playback.translate = true;
        let (item, mut card) = (item(), VideoCard::new(&item()));
        assert_eq!(card.translation_label(&item, &cx), Some("Ver original"));
        card.seen = true;
        card.sync_translation(&item, &cx);
        card.translated("Good morning #fyp", "es", "", &item, &cx);
        assert!(card.translation_label(&item, &cx).is_some());
        card.translated("wait for it", "es", "", &item, &cx);
        assert_eq!(card.translation_label(&item, &cx), None);
        let mut own = item.clone();
        own.video.lang = "es".into();
        assert_eq!(VideoCard::new(&own).translation_label(&own, &cx), None);
    }
}
