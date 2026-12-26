use crate::app::AppCtx;
use crate::components::{Popup, Side, Toggle, at, touch_as};
use crate::icons::Icon;
use crate::text::{self, Bold, SemiBold};
use crate::theme::theme;
use egui::{Align2, Color32, Context, Pos2, Rect, Sense, Ui, pos2, vec2};
use lk_lang::tr;
use lk_model::{Item, Quality, VideoKind};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MenuAction {
    Float,
    Captions,
    Download,
    Share,
    CopyLink,
}

const SPEEDS: [(f32, &str); 5] = [(0.75, "0.75"), (1.0, "1.0"), (1.25, "1.25"), (1.5, "1.5"), (2.0, "2.0")];
const ROW: f32 = 46.0;

#[derive(Default)]
pub struct VideoMenu {
    popup: Popup,
    video: bool,
    captions: bool,
    sizes: Vec<u32>,
    now: u32,
}

pub(crate) struct Pills<'a> {
    pub items: Vec<(f32, &'a str, bool)>,
}

impl Pills<'_> {
    pub fn width(&self) -> f32 {
        self.items.iter().map(|i| i.0).sum::<f32>() + 6.0
    }

    pub fn show(&self, ui: &mut Ui, right: f32, y: f32, name: &str) -> Option<usize> {
        let t = theme();
        let back = Rect::from_min_size(pos2(right - self.width(), y - 16.0), vec2(self.width(), 32.0));
        ui.painter().rect_filled(back, 16.0, t.surface_hi);
        let (mut x, mut picked) = (back.left() + 3.0, None);
        for (i, (w, label, on)) in self.items.iter().enumerate() {
            let r = Rect::from_min_size(pos2(x, y - 13.0), vec2(*w, 26.0));
            x += w;
            let m = touch_as(ui, r, (name, i));
            let fill = if *on {
                Color32::WHITE
            } else if m.hovered() {
                t.surface_hover
            } else {
                Color32::TRANSPARENT
            };
            ui.painter().rect_filled(r, 13.0, fill);
            text::draw(
                ui.painter(),
                r.center(),
                Align2::CENTER_CENTER,
                label,
                text::font(12.0, Bold),
                if *on { Color32::BLACK } else { t.text_dim },
            );
            if m.clicked() {
                picked = Some(i);
            }
        }
        picked
    }
}

pub(crate) fn entry(ui: &mut Ui, icon: &str, label: &str, clickable: bool) -> (Rect, bool) {
    let t = theme();
    let (r, _) = ui.allocate_exact_size(vec2(ui.available_width(), ROW), Sense::hover());
    let mut clicked = false;
    if clickable {
        let m = touch_as(ui, r, label);
        if m.hovered() {
            ui.painter().rect_filled(r, 8.0, t.surface_hover);
        }
        clicked = m.clicked();
    }
    let (p, y) = (ui.painter(), r.center().y);
    if icon == "Aa" {
        text::draw(p, pos2(r.left() + 11.0, y), Align2::LEFT_CENTER, icon, text::font(16.0, Bold), t.text);
    } else {
        Icon::new(icon).size(19.0).paint(p, pos2(r.left() + 21.5, y));
    }
    text::draw(p, pos2(r.left() + 44.0, y), Align2::LEFT_CENTER, label, text::font(14.0, SemiBold), t.text);
    (r, clicked)
}

pub(crate) fn split(ui: &mut Ui) {
    let (r, _) = ui.allocate_exact_size(vec2(ui.available_width(), 13.0), Sense::hover());
    ui.painter().rect_filled(Rect::from_center_size(r.center(), vec2(r.width() - 20.0, 1.0)), 0.0, theme().border);
}

fn switch(ui: &mut Ui, row: Rect, on: bool) -> bool {
    let r = Rect::from_center_size(pos2(row.right() - 32.0, row.center().y), vec2(44.0, 26.0));
    at(ui, r, |ui| ui.add(Toggle::new(on))).clicked()
}

impl VideoMenu {
    pub fn open(&mut self, ctx: &Context, at: Pos2, item: &Item) {
        self.video = item.video.kind == VideoKind::Video;
        self.captions = !item.video.captions.is_empty();
        self.set_qualities(&item.video.qualities, None);
        self.popup.open_at(ctx, at);
    }

    pub fn is_open(&self) -> bool {
        self.popup.is_open()
    }

    pub fn close(&mut self) {
        self.popup.close();
    }

    pub fn set_qualities(&mut self, list: &[Quality], chosen: Option<&Quality>) {
        self.sizes.clear();
        for q in list {
            if !self.sizes.contains(&q.p) {
                self.sizes.push(q.p);
            }
        }
        self.now = chosen.map_or(0, |q| q.p);
    }

    pub fn show(&mut self, ctx: &Context, cx: &mut AppCtx) -> Option<MenuAction> {
        if !self.is_open() {
            return None;
        }
        let wanted = cx.settings.playback.quality;
        let auto = if wanted == 0 && self.now > 0 { tr!("Auto (%1p)", self.now) } else { tr!("Auto").into() };
        let names: Vec<String> = std::iter::once(auto).chain(self.sizes.iter().map(|p| format!("{p}p"))).collect();
        let p = ctx.debug_painter();
        let on = |i: usize| if i == 0 { wanted == 0 } else { wanted != 0 && self.sizes[i - 1] == self.now };
        let sizes = Pills {
            items: names.iter().enumerate().map(|(i, n)| (text::width(&p, n, text::font(12.0, Bold)) + 18.0, n.as_str(), on(i))).collect(),
        };
        let speeds = Pills { items: SPEEDS.iter().map(|(v, n)| (38.0, *n, cx.state.speed == *v)).collect() };
        let need = |on: bool, label: &str, extra: f32| {
            if on { 85.0 + text::width(&p, label, text::font(14.0, SemiBold)).ceil() + extra } else { 0.0 }
        };
        let width = [
            340.0,
            need(self.video, tr!("Velocidad"), speeds.width() - 6.0),
            need(self.video && !self.sizes.is_empty(), tr!("Calidad"), sizes.width() - 6.0),
            need(true, tr!("Pasar automáticamente"), 44.0),
            need(self.video, tr!("Reproductor flotante"), 0.0),
            need(self.captions, tr!("Subtítulos"), 44.0),
        ];
        let width = width.into_iter().fold(0.0, f32::max);
        let (mut picked, mut save) = (None, false);
        self.popup.width(width).style(8.0, 14.0).show(ctx, Rect::NOTHING, Side::Point, |ui| {
            if self.video {
                let (r, _) = entry(ui, "gauge", tr!("Velocidad"), false);
                if let Some(i) = speeds.show(ui, r.right() - 10.0, r.center().y, "velocidad") {
                    cx.state.speed = SPEEDS[i].0;
                }
            }
            if self.video && !self.sizes.is_empty() {
                let (r, _) = entry(ui, "settings", tr!("Calidad"), false);
                if let Some(i) = sizes.show(ui, r.right() - 10.0, r.center().y, "calidad") {
                    cx.settings.playback.quality = if i == 0 { 0 } else { self.sizes[i - 1] as i32 };
                    save = true;
                }
            }
            let (r, tapped) = entry(ui, "arrow-up-line", tr!("Pasar automáticamente"), true);
            if switch(ui, r, cx.settings.playback.auto_next) || tapped {
                cx.settings.playback.auto_next = !cx.settings.playback.auto_next;
                save = true;
            }
            if self.video && entry(ui, "pip", tr!("Reproductor flotante"), true).1 {
                picked = Some(MenuAction::Float);
            }
            if self.captions {
                let (r, tapped) = entry(ui, "Aa", tr!("Subtítulos"), true);
                if switch(ui, r, cx.state.captions) || tapped {
                    picked = Some(MenuAction::Captions);
                }
            }
            split(ui);
            for (action, icon, label) in [
                (MenuAction::Download, "download", if self.video { tr!("Descargar video") } else { tr!("Descargar fotos") }),
                (MenuAction::Share, "share", tr!("Compartir")),
                (MenuAction::CopyLink, "link", tr!("Copiar enlace")),
            ] {
                if entry(ui, icon, label, true).1 {
                    picked = Some(action);
                }
            }
        });
        if save {
            cx.settings.save();
        }
        if picked.is_some_and(|p| p != MenuAction::Captions) {
            self.popup.close();
        }
        picked
    }
}
