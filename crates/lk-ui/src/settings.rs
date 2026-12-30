use crate::theme;
use egui::Color32;
use lk_api::Prefs;
use lk_api::prefs::{AppPrefs, Look, Notify, Playback};

pub const LANGUAGE: &str = "app/language";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Mode {
    Dark,
    Light,
    System,
}

#[derive(Clone, Debug, PartialEq)]
pub struct LookSettings {
    pub dark: String,
    pub light: String,
    pub mode: Mode,
    pub accent: String,
    pub ambient: bool,
}

#[derive(Clone)]
pub struct Settings {
    pub look: LookSettings,
    pub playback: Playback,
    pub notify: Notify,
    pub app: AppPrefs,
    pub searches: Vec<String>,
    prefs: Prefs,
}

impl Settings {
    pub fn new(prefs: Prefs) -> Self {
        let l = prefs.look();
        Self {
            look: LookSettings {
                dark: l.dark,
                light: l.light,
                mode: match l.mode.as_str() {
                    "light" => Mode::Light,
                    "system" => Mode::System,
                    _ => Mode::Dark,
                },
                accent: l.accent,
                ambient: l.ambient,
            },
            playback: prefs.playback(),
            notify: prefs.notify(),
            app: prefs.app(),
            searches: prefs.search_history(),
            prefs,
        }
    }

    pub(crate) fn save_language(&self, code: &str) {
        if lk_lang::forced().is_none() {
            self.prefs.set(LANGUAGE, code.to_owned());
        }
    }

    pub fn save(&mut self) {
        let l = &self.look;
        let mode = match l.mode {
            Mode::Dark => "dark",
            Mode::Light => "light",
            Mode::System => "system",
        };
        let (dark, light, accent) = (l.dark.clone(), l.light.clone(), l.accent.clone());
        self.prefs.set_look(&Look { dark, light, mode: mode.into(), accent, ambient: l.ambient });
        self.prefs.set_playback(&self.playback);
        self.prefs.set_notify(&self.notify);
        self.prefs.set_app(&self.app);
    }

    pub fn choose_theme(&mut self, id: &str) {
        let bright = theme::find(id).is_light();
        if bright {
            self.look.light = id.into();
        } else {
            self.look.dark = id.into();
        }
        if self.look.mode != Mode::System {
            self.look.mode = if bright { Mode::Light } else { Mode::Dark };
        }
        self.save();
    }

    pub fn current_theme(&self, system_light: bool) -> theme::Theme {
        let dev = &crate::dev::hooks().look;
        let light = match self.look.mode {
            Mode::System => system_light,
            m => m == Mode::Light,
        };
        let id = if !dev.is_empty() {
            dev
        } else if light {
            &self.look.light
        } else {
            &self.look.dark
        };
        let accent: Option<Color32> = theme::parse_hex(&self.look.accent);
        theme::Theme::new(theme::find(id), accent)
    }

    pub fn add_search(&mut self, q: &str) {
        self.prefs.add_search(q);
        self.searches = self.prefs.search_history();
    }

    pub fn remove_search(&mut self, q: &str) {
        self.prefs.remove_search(q);
        self.searches = self.prefs.search_history();
    }

    pub fn clear_searches(&mut self) {
        self.prefs.clear_searches();
        self.searches.clear();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn el_volumen_se_recuerda() {
        let ctx = egui::Context::default();
        let mut cx = crate::app::AppCtx::offline(&ctx);
        let saved = |cx: &crate::app::AppCtx| {
            let p = Settings::new(cx.clients.api.prefs().clone()).playback;
            (p.volume, p.muted)
        };
        assert_eq!((saved(&cx), cx.state.volume, cx.state.muted), ((80, false), 0.8, false));
        cx.state.nudge_volume(-0.55);
        cx.keep_volume();
        assert_eq!(saved(&cx), (25, false));
        cx.state.toggle_mute();
        cx.keep_volume();
        assert_eq!(saved(&cx), (25, true));
    }

    #[test]
    fn elegir_tema_y_busquedas() {
        let prefs = Prefs::memory();
        let mut s = Settings::new(prefs.clone());
        assert_eq!((s.look.dark.as_str(), s.look.mode, s.look.ambient), ("linktok", Mode::Dark, true));
        s.choose_theme("papel");
        assert_eq!((s.look.light.as_str(), s.look.mode), ("papel", Mode::Light));
        s.look.mode = Mode::System;
        s.choose_theme("uva");
        s.add_search("Hola");
        s.add_search(" hola ");
        s.notify.sound = false;
        s.save();
        let s = Settings::new(prefs);
        assert_eq!((s.look.dark.as_str(), s.look.mode, s.notify.sound), ("uva", Mode::System, false));
        assert_eq!(s.searches, ["hola"]);
    }
}
