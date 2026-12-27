use crate::app::{AppCtx, Go, Page};
use crate::clients::Event;
use crate::components::{LkButton, Spinner, at, touch_as};
use crate::icons::Icon;
use crate::shared::VideoFeed;
use crate::text::{self, Bold, SemiBold, Text};
use crate::theme::theme;
use egui::{Align, Align2, Rect, Stroke, Ui, pos2, vec2};
use lk_api::Event as Api;
use lk_lang::tr;

struct Video {
    id: String,
    view: VideoFeed,
    loading: bool,
    error: String,
    author: Option<(String, String)>,
    comment: String,
}

pub(crate) fn new(id: &str, comment: &str, cx: &mut AppCtx) -> Box<dyn Page> {
    let mut v =
        Video { id: id.into(), view: VideoFeed::default(), loading: false, error: String::new(), author: None, comment: comment.into() };
    v.load(cx);
    Box::new(v)
}

impl Video {
    fn load(&mut self, cx: &AppCtx) {
        self.loading = true;
        self.error.clear();
        self.view.clear(cx);
        cx.clients.api.fetch_item_detail(&self.id);
    }

    fn show_comment(&mut self, cx: &AppCtx) {
        let id = std::mem::take(&mut self.comment);
        if !id.is_empty() {
            self.view.open_comments(&id, cx);
        }
    }

    fn failed(&mut self, ui: &mut Ui, cx: &AppCtx) {
        let (t, c, p) = (theme(), ui.max_rect().center(), ui.painter().clone());
        let w = (ui.max_rect().width() - 48.0).min(360.0);
        let why = Text::new(&self.error).size(15.0).weight(Bold).align(Align::Center).layout(&p, w);
        let high = why.size().y;
        let mut y = c.y - (36.0 + 14.0 + high + 14.0 + 44.0 + 14.0 + 17.0) / 2.0;
        Icon::new("alert").size(36.0).color(t.accent).paint(&p, pos2(c.x, y + 18.0));
        y += 50.0;
        p.galley(pos2(c.x, y), why, t.text);
        y += high + 14.0;
        let label = tr!("Reintentar");
        let width = (text::width(&p, label, text::font(14.0, SemiBold)) + 65.0).max(140.0);
        let r = Rect::from_center_size(pos2(c.x, y + 22.0), vec2(width, 44.0));
        if at(ui, r, |ui| ui.add(LkButton::new(label).icon("refresh").width(width))).clicked() {
            self.load(cx);
        }
        y += 58.0;
        let r = text::draw(&p, pos2(c.x, y), Align2::CENTER_TOP, tr!("Abrir en el navegador"), text::font(13.0, SemiBold), t.cyan_text);
        let web = touch_as(ui, r.expand(6.0), "navegador");
        if web.hovered() {
            p.hline(r.x_range(), r.bottom() - 1.0, Stroke::new(1.0, t.cyan_text));
        }
        if web.clicked() {
            crate::links::browse(&format!("https://www.tiktok.com/@_/video/{}", self.id));
        }
    }
}

impl Page for Video {
    fn event(&mut self, e: &Event, cx: &mut AppCtx) {
        if matches!(e, Event::Recovered) && !self.error.is_empty() {
            self.load(cx);
        }
        let waiting = self.view.model.videos.is_empty();
        match e {
            Event::Api(Api::ItemDetailReceived { item_id, item }) if waiting && *item_id == self.id => {
                self.loading = false;
                self.error.clear();
                let a = &item.author;
                self.author = Some((if a.nickname.is_empty() { a.username.clone() } else { a.nickname.clone() }, a.avatar.clone()));
                self.view.model.append_videos(vec![(**item).clone()], "0", false);
                self.view.jump_to(0);
                self.show_comment(cx);
            }
            Event::Api(Api::ItemDetailError { item_id, message }) if waiting && *item_id == self.id => {
                self.loading = false;
                self.error.clone_from(message);
            }
            _ => {}
        }
        self.view.event(e, cx);
    }

    fn active(&mut self, on: bool, cx: &mut AppCtx) {
        self.view.active(on, cx);
    }

    fn goto(&mut self, to: &Go, cx: &mut AppCtx) {
        if let Go::Video { comment, .. } = to {
            self.comment.clone_from(comment);
        }
        if !self.error.is_empty() {
            self.load(cx);
        } else if !self.view.model.videos.is_empty() {
            self.show_comment(cx);
        }
    }

    fn title(&self) -> Option<(String, String)> {
        self.author.clone().filter(|a| !a.0.is_empty())
    }

    fn ui(&mut self, ui: &mut Ui, cx: &mut AppCtx) {
        let _ = self.view.show(ui, cx);
        if self.loading {
            Spinner::new().size(40.0).paint(ui.painter(), ui.max_rect().center());
        } else if !self.error.is_empty() {
            self.failed(ui, cx);
        }
    }

    fn dev(&mut self, act: &str, cx: &mut AppCtx) -> Option<u32> {
        self.view.dev(act, cx)
    }
}
