use super::parts::{Label, button, card, title};
use crate::app::AppCtx;
use crate::components::{IconButton, LkButton, LkInput, Spinner, Toggle, at, touch_as};
use crate::text::{self, Regular, SemiBold};
use crate::theme::theme;
use egui::{Align2, Color32, Key, Rect, Stroke, Ui, pos2, vec2};
use lk_lang::{key, tr};
use lk_model::MutedWord;

const FEEDS: [(i32, &str); 4] = [(0, key!("Para ti")), (1, key!("Siguiendo")), (4, key!("Amigos")), (3, "LIVE")];

pub(super) struct Content {
    words: Vec<MutedWord>,
    loading: bool,
    error: String,
    saving: bool,
    scenes: Vec<i32>,
    text: String,
}

impl Content {
    pub fn new(cx: &AppCtx) -> Self {
        cx.clients.api.fetch_muted_words();
        Self { words: Vec::new(), loading: true, error: String::new(), saving: false, scenes: vec![0, 1, 4], text: String::new() }
    }

    pub fn retry(&mut self, cx: &AppCtx) {
        if !self.error.is_empty() {
            self.loading = true;
            self.error.clear();
            cx.clients.api.fetch_muted_words();
        }
    }

    pub fn event(&mut self, e: &lk_api::Event, cx: &mut AppCtx) {
        match e {
            lk_api::Event::MutedWordsReceived { words, error } => {
                self.loading = false;
                self.error.clone_from(error);
                if error.is_empty() {
                    self.words.clone_from(words);
                } else {
                    cx.toast(tr!("No se pudieron cargar las palabras: %1", error), "alert");
                }
            }
            lk_api::Event::MutedWordSaved { added, ok, error, .. } => {
                self.saving = false;
                match (ok, added) {
                    (false, _) => cx.toast(tr!("No se pudo guardar: %1", error), "alert"),
                    (_, true) => cx.toast(tr!("Palabra filtrada"), "check"),
                    _ => cx.toast(tr!("Palabra quitada"), "check"),
                }
                if *ok && *added {
                    self.text.clear();
                }
                cx.clients.api.fetch_muted_words();
            }
            _ => {}
        }
    }

    fn refuse(&self) -> Option<&'static str> {
        let new = self.text.trim().to_lowercase();
        if self.words.iter().any(|w| w.text.to_lowercase() == new) {
            return Some(tr!("Esa palabra ya está en la lista"));
        }
        self.scenes.is_empty().then(|| tr!("Elige al menos un feed"))
    }

    fn add(&mut self, cx: &mut AppCtx) {
        if self.text.trim().is_empty() || self.saving {
            return;
        }
        if let Some(why) = self.refuse() {
            cx.toast(why, "alert");
            return;
        }
        self.saving = true;
        cx.clients.api.add_muted_word(self.text.trim(), &self.scenes);
    }

    pub fn show(&mut self, ui: &mut Ui, cx: &mut AppCtx) {
        let t = theme();
        let note =
            tr!("No verás publicaciones con estas palabras en el título, la descripción o los stickers. TikTok no deja filtrar algunas.");
        title(ui, tr!("Preferencias de contenido"), note);

        let font = || text::font(13.0, Regular);
        let w = ui.available_width() - 40.0;
        let lead = tr!("En:⟦en qué feeds se filtra⟧");
        let mut spot = vec2(text::width(ui.painter(), lead, font()) + 8.0, 0.0);
        let chips = FEEDS.map(|(id, name)| {
            let name = feed_name(id, name);
            let wide = text::width(ui.painter(), name, font()) + 26.0;
            if spot.x + wide > w {
                spot = vec2(0.0, spot.y + 40.0);
            }
            let at = spot;
            spot.x += wide + 8.0;
            (id, name, Rect::from_min_size(at.to_pos2(), vec2(wide, 32.0)))
        });
        let area = card(ui, 40.0 + 46.0 + 14.0 + 32.0 + spot.y);
        let x = area.left() + 20.0;
        let label = tr!("Filtrar⟦no ver videos con esa palabra⟧");
        let bw = button(ui.painter(), label);
        let r = Rect::from_min_size(pos2(x, area.top() + 20.0), vec2(w - bw - 10.0, 46.0));
        let input = at(ui, r, |ui| LkInput::new(&mut self.text).hint(tr!("Palabra o hashtag")).limit(70).width(w - bw - 10.0).show(ui));
        let enter = input.lost_focus() && ui.input(|i| i.key_pressed(Key::Enter));
        let b = Rect::from_min_size(pos2(x + w - bw, area.top() + 20.0), vec2(bw, 44.0));
        if at(ui, b, |ui| ui.add(LkButton::new(label))).clicked() || enter {
            self.add(cx);
            if enter {
                input.request_focus();
            }
        }
        let y = area.top() + 80.0;
        text::draw(ui.painter(), pos2(x, y + 16.0), Align2::LEFT_CENTER, lead, font(), t.text_dim);
        for (id, name, r) in chips {
            let r = r.translate(vec2(x, y));
            let on = self.scenes.contains(&id);
            let (fill, border) = if on { (t.accent_at(0.2), t.accent) } else { (t.surface_hi, t.border) };
            crate::paint::rect(ui.painter(), r, 16.0, fill, Stroke::new(1.0, border));
            text::draw(ui.painter(), r.center(), Align2::CENTER_CENTER, name, font(), t.text);
            if touch_as(ui, r, ("feed", id)).clicked() {
                if on { self.scenes.retain(|s| *s != id) } else { self.scenes.push(id) }
            }
        }

        let area = card(ui, (self.words.len() as f32 * 54.0 + 8.0).max(70.0));
        if self.loading {
            Spinner::new().size(22.0).paint(ui.painter(), area.center());
        } else if self.words.is_empty() {
            let said = if self.error.is_empty() {
                tr!("No has filtrado ninguna palabra").into()
            } else {
                tr!("No se pudieron cargar las palabras: %1", self.error)
            };
            text::elide(ui.painter(), area.center(), Align2::CENTER_CENTER, &said, font(), t.text_mute, area.width() - 32.0);
        }
        for (i, word) in self.words.iter().enumerate() {
            let row = Rect::from_min_size(area.min + vec2(0.0, 4.0 + 54.0 * i as f32), vec2(area.width(), 54.0));
            let (x, c, w) = (row.left() + 20.0, row.center().y, row.width() - 78.0);
            text::elide(ui.painter(), pos2(x, c - 8.8), Align2::LEFT_CENTER, &word.text, text::font(14.0, SemiBold), t.text, w);
            text::elide(
                ui.painter(),
                pos2(x, c + 10.1),
                Align2::LEFT_CENTER,
                &names(&word.scenes),
                text::font(12.0, Regular),
                t.text_mute,
                w,
            );
            let b = Rect::from_center_size(pos2(row.right() - 31.0, c), vec2(34.0, 34.0));
            let trash = IconButton::new("trash").size(34.0).icon_size(16.0).color(t.text).fill(Color32::TRANSPARENT, t.surface_hover);
            if at(ui, b, |ui| ui.push_id(i, |ui| ui.add(trash)).inner).clicked() {
                cx.clients.api.remove_muted_word(&word.text);
            }
        }

        let lives = option(
            ui,
            tr!("Quitar los LIVE del feed"),
            tr!("En Para ti, Siguiendo y Amigos saldrán solo videos. Los LIVE siguen en su sección."),
            &mut cx.settings.playback.hide_lives,
        );
        let flashing = option(
            ui,
            tr!("Omitir videos con destellos de luz"),
            tr!("Los que TikTok marca con advertencia para personas fotosensibles no saldrán en tus feeds."),
            &mut cx.settings.playback.skip_flashing,
        );
        if lives || flashing {
            cx.settings.save();
        }
    }
}

fn option(ui: &mut Ui, title: &'static str, sub: &str, on: &mut bool) -> bool {
    let label = Label::bold(ui.painter(), title, sub, ui.available_width() - 100.0).gap(3.0);
    let area = card(ui, label.height() + 32.0);
    label.paint(ui.painter(), area.left() + 20.0, area.center().y);
    let r = Rect::from_center_size(pos2(area.right() - 42.0, area.center().y), vec2(44.0, 26.0));
    let clicked = at(ui, r, |ui| ui.push_id(title, |ui| ui.add(Toggle::new(*on))).inner).clicked();
    *on ^= clicked;
    clicked
}

fn feed_name(id: i32, name: &'static str) -> &'static str {
    if id == 3 { name } else { lk_lang::text(name) }
}

fn names(scenes: &[i32]) -> String {
    FEEDS.iter().filter(|f| scenes.contains(&f.0)).map(|f| feed_name(f.0, f.1)).collect::<Vec<_>>().join(", ")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn palabras_repetidas_y_feeds() {
        let mut cx = AppCtx::offline(&egui::Context::default());
        let mut c = Content::new(&cx);
        let words = vec![MutedWord { text: "Spoiler".into(), scenes: vec![3, 0] }];
        c.event(&lk_api::Event::MutedWordsReceived { words, error: String::new() }, &mut cx);
        assert_eq!(names(&c.words[0].scenes), "Para ti, LIVE");
        c.text = " spoiler ".into();
        assert_eq!(c.refuse(), Some("Esa palabra ya está en la lista"));
        c.text = "otra".into();
        assert_eq!(c.refuse(), None);
        c.scenes.clear();
        assert_eq!(c.refuse(), Some("Elige al menos un feed"));
        let saved = |ok| lk_api::Event::MutedWordSaved { text: "otra".into(), added: true, ok, error: "x".into() };
        c.event(&saved(false), &mut cx);
        assert_eq!(c.text, "otra");
        c.event(&saved(true), &mut cx);
        assert!(c.text.is_empty());
    }
}
