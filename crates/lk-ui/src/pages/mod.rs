use crate::app::{AppCtx, Go, Page, Section};
use crate::components::{LkButton, Spinner, at};
use crate::icons::Icon;
use crate::text::{self, Bold, Regular};
use crate::theme::theme;
use egui::{Align2, Rect, Ui, pos2, vec2};

mod explore;
mod feed;
mod floating;
mod image_viewer;
mod list_feed;
mod live;
mod live_room;
mod login;
pub(crate) mod messages;
mod music;
mod notifications;
mod profile;
mod saved;
mod search;
pub(crate) mod settings;
mod settings_look;
mod stories;
mod video;

pub(crate) fn section(s: Section, cx: &mut AppCtx) -> Box<dyn Page> {
    match s {
        Section::ForYou => feed::new(cx),
        Section::Saved => saved::new(cx),
        Section::Notifications => notifications::new(cx),
        Section::Messages => messages::new(cx),
        Section::Live => live::new(cx),
        Section::Explore => explore::new(cx),
        Section::Following => list_feed::new("following", cx),
        Section::Friends => list_feed::new("friends", cx),
    }
}

pub(crate) fn tab(to: &Go, cx: &mut AppCtx) -> Box<dyn Page> {
    match to {
        Go::Profile { username, nickname, avatar } => profile::new(username, nickname, avatar, cx),
        Go::Search(q) => search::new(q, cx),
        Go::Settings(section) => settings::new(section, cx),
        Go::Music(m) => music::new(m, cx),
        Go::Video { id, comment, .. } => video::new(id, comment, cx),
        Go::LiveTab { room, .. } => live_room::new(vec![(**room).clone()], 0, true, cx),
        _ => Box::new(Hueco::new("Pestaña", "alert")),
    }
}

pub(crate) fn overlay(to: &Go, cx: &mut AppCtx) -> Box<dyn Page> {
    match to {
        Go::Live { list, index } => live_room::new(list.clone(), *index, false, cx),
        Go::Stories { uid, username, from } => stories::new(uid, username, from, cx),
        Go::Image { url, name } => image_viewer::new(url, name, cx),
        Go::Floating(video) => floating::new(video, cx),
        _ => Box::new(Hueco::new("Encima", "alert")),
    }
}

pub(crate) fn login(cx: &mut AppCtx) -> Box<dyn Page> {
    login::new(cx)
}

pub struct Hueco {
    title: String,
    icon: &'static str,
}

impl Hueco {
    pub fn new(title: &str, icon: &'static str) -> Self {
        Self { title: title.into(), icon }
    }
}

impl Page for Hueco {
    fn ui(&mut self, ui: &mut Ui, _: &mut AppCtx) {
        let t = theme();
        let c = ui.max_rect().center();
        let p = ui.painter();
        Icon::new(self.icon).size(34.0).color(t.text_mute).paint(p, c - vec2(0.0, 34.0));
        text::draw(p, c, Align2::CENTER_CENTER, &self.title, text::font(17.0, Bold), t.text);
        text::draw(p, c + vec2(0.0, 24.0), Align2::CENTER_CENTER, "Pantalla por hacer", text::font(13.0, Regular), t.text_mute);
    }
}

pub fn loading(ui: &Ui) {
    Spinner::new().size(34.0).paint(ui.painter(), ui.max_rect().center());
}

pub fn failed(ui: &mut Ui, title: &str, message: &str) -> bool {
    let t = theme();
    let c = ui.max_rect().center();
    let p = ui.painter().clone();
    p.circle_filled(c - vec2(0.0, 80.0), 32.0, t.surface_hi);
    Icon::new("alert").size(30.0).color(t.accent).paint(&p, c - vec2(0.0, 80.0));
    text::draw(&p, c - vec2(0.0, 24.0), Align2::CENTER_CENTER, title, text::font(17.0, Bold), t.text);
    let w = (ui.max_rect().width() - 48.0).min(360.0);
    let g = text::galley(&p, message, text::font(12.0, Regular), t.text_mute, w, 3);
    let bottom = text::put(&p, c, Align2::CENTER_TOP, g).bottom();
    let b = Rect::from_center_size(pos2(c.x, bottom + 36.0), vec2(150.0, 44.0));
    at(ui, b, |ui| ui.add(LkButton::new("Reintentar").icon("refresh").width(150.0))).clicked()
}
