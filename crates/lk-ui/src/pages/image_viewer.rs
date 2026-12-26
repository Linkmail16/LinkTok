use crate::app::{AppCtx, Page};
use crate::clients::Event;
use crate::components::{IconButton, Spinner, at, overlay, touch_as};
use crate::decode::Fit;
use crate::icons::Icon;
use crate::images::Img;
use crate::paint;
use crate::player::MediaEvent;
use crate::text::{self, Regular, SemiBold};
use crate::theme::{argb, rgb};
use egui::{Align2, Color32, Key, Modifiers, Order, Rect, Sense, Ui, pos2, vec2};
use lk_lang::tr;

struct ImageViewer {
    url: String,
    name: String,
    downloading: bool,
    done: bool,
}

pub(crate) fn new(url: &str, name: &str, _cx: &mut AppCtx) -> Box<dyn Page> {
    let name = if name.is_empty() { "imagen" } else { name };
    Box::new(ImageViewer { url: url.into(), name: name.into(), downloading: false, done: false })
}

impl ImageViewer {
    fn key(&self) -> String {
        format!("img:{}", self.url)
    }
}

impl Page for ImageViewer {
    fn event(&mut self, e: &Event, _: &mut AppCtx) {
        if let Event::Media(MediaEvent::DownloadFinished { key, .. }) = e
            && *key == self.key()
        {
            self.downloading = false;
        }
    }

    fn ui(&mut self, ui: &mut Ui, cx: &mut AppCtx) {
        let ctx = ui.ctx().clone();
        overlay(&ctx, "imagen", Order::Foreground, ctx.content_rect(), |ui| self.view(ui, cx));
    }

    fn done(&self) -> bool {
        self.done
    }
}

impl ImageViewer {
    fn view(&mut self, ui: &mut Ui, cx: &AppCtx) {
        let full = ui.max_rect();
        ui.painter().rect_filled(full, 0.0, argb(0xf0000000));
        let back = ui.interact(full, ui.unique_id().with("fondo"), Sense::click_and_drag());
        let mut inside = false;
        match cx.images.get(&self.url, Fit::Full) {
            Img::Ready(r) => {
                let room = full.shrink(60.0);
                let k = (room.width() / r.natural.x).min(room.height() / r.natural.y);
                let rect = Rect::from_center_size(room.center(), r.natural * k);
                paint::image(ui.painter(), rect, 0.0, r.texture.id(), r.texture.size_vec2(), Color32::WHITE);
                inside = ui.interact(rect, ui.unique_id().with("imagen"), Sense::click()).clicked();
            }
            Img::Loading => Spinner::new().size(30.0).color(Color32::WHITE).paint(ui.painter(), full.center()),
            Img::Failed => {
                text::draw(
                    ui.painter(),
                    full.center(),
                    Align2::CENTER_CENTER,
                    tr!("No se pudo cargar la imagen"),
                    text::font(14.0, Regular),
                    rgb(0xc7c7cc),
                );
            }
        }
        let b = IconButton::new("x").size(38.0).icon_size(16.0).color(Color32::WHITE).fill(argb(0x33ffffff), argb(0x4dffffff));
        let x = Rect::from_min_size(pos2(full.right() - 54.0, full.top() + 16.0), vec2(38.0, 38.0));
        let close = at(ui, x, |ui| ui.add(b)).clicked();
        self.download(ui, pos2(x.left() - 10.0, x.top()), cx);
        self.done = close || back.clicked() && !inside || ui.input_mut(|i| i.consume_key(Modifiers::NONE, Key::Escape));
    }

    fn download(&mut self, ui: &mut Ui, at: egui::Pos2, cx: &AppCtx) {
        let mut p = ui.painter().clone();
        p.multiply_opacity(if self.downloading { 0.6 } else { 1.0 });
        let g = text::galley(&p, tr!("Descargar"), text::font(13.0, SemiBold), Color32::WHITE, f32::INFINITY, 1);
        let side = if self.downloading { 14.0 } else { 16.0 };
        let r = Rect::from_min_max(pos2(at.x - g.size().x - side - 36.0, at.y), pos2(at.x, at.y + 38.0));
        let m = touch_as(ui, r, "descargar");
        p.rect_filled(r, 19.0, argb(if m.hovered() { 0x4dffffff } else { 0x33ffffff }));
        let c = pos2(r.left() + 14.0 + side / 2.0, r.center().y);
        if self.downloading {
            Spinner::new().size(14.0).color(Color32::WHITE).paint(&p, c);
        } else {
            Icon::new("download").size(16.0).color(Color32::WHITE).paint(&p, c);
        }
        text::put(&p, pos2(r.right() - 14.0, r.center().y), Align2::RIGHT_CENTER, g);
        if m.clicked() && !self.downloading && !self.url.is_empty() {
            self.downloading = true;
            cx.media.download(&self.key(), vec![self.url.clone()], &self.name);
        }
    }
}
