use super::bubble::{Bubble, style_of};
use super::kit::{self, Canvas, act};
use crate::app::AppCtx;
use crate::components::{Modal, at, scroll, touch_as};
use crate::images::{Img, dm_bubble};
use crate::paint;
use crate::text::{self, Bold, Regular, SemiBold};
use crate::theme::theme;
use egui::{Align2, Color32, Rect, Sense, Stroke, Ui, pos2, vec2};
use lk_dm::{BubbleStyle, bubble_styles};
use lk_lang::{key, tr};

const GROUPS: [(&str, &str); 4] = [
    ("new", key!("De temporada")),
    ("main", key!("Todas⟦burbujas⟧")),
    ("other", key!("No salen en el menú de TikTok")),
    ("past", key!("De eventos pasados")),
];

#[derive(Default)]
pub struct BubblePicker {
    open: bool,
    filter: String,
    focus: bool,
}

impl BubblePicker {
    pub fn open(&mut self) {
        *self = Self { open: true, focus: true, filter: String::new() };
    }

    pub fn close(&mut self) {
        self.open = false;
    }

    pub fn show(&mut self, cx: &AppCtx) {
        if !self.open {
            return;
        }
        let screen = cx.ctx.content_rect().size();
        let (w, h) = ((screen.x - 40.0).min(620.0), (screen.y - 40.0).min(680.0));
        let mut open = true;
        let mut shut = false;
        Modal::new("burbujas").width(w).style(20.0, 18.0).show(&cx.ctx, &mut open, |ui| {
            let (r, _) = ui.allocate_exact_size(vec2(ui.available_width(), h - 40.0), Sense::hover());
            shut = self.content(ui, r, cx);
        });
        self.open = open && !shut;
    }

    fn content(&mut self, ui: &mut Ui, r: Rect, cx: &AppCtx) -> bool {
        let t = theme();
        let p = ui.painter().clone();
        let head =
            text::elide(&p, r.min, Align2::LEFT_TOP, tr!("Burbuja de tus mensajes"), text::font(18.0, Bold), t.text, r.width() - 30.0);
        let shut = kit::close_x(ui, pos2(r.right() - 9.0, head.center().y));
        let sub = tr!("Se aplica a los textos que envíes desde esta PC. Si en el teléfono tienes una elegida, TikTok usa esa.");
        let sub =
            text::paragraph(&p, pos2(r.left(), head.bottom() + 3.0), sub, text::font(12.0, Regular), t.text_mute, r.width() + 14.0, 4);

        let now = cx.clients.dm.bubble();
        let chosen = style_of(&now);
        let preview = Rect::from_min_size(pos2(r.left(), sub.bottom() + 14.0), vec2(r.width(), 112.0));
        paint::rect(&p, preview, 14.0, t.bg, Stroke::new(1.0, t.border_soft));
        let said = if chosen.is_some() { tr!("Así se verán tus mensajes") } else { tr!("Burbuja normal") };
        let b = Bubble { text: said, mine: true, style: chosen, max: 340.0, italic: false, ghost: false, mentions: &[], links: &[] };
        let id = ui.unique_id().with("vista previa");
        let mut c = Canvas::new(ui, id);
        let size = c.dry(|c| b.show(c, preview.min, cx)).size;
        b.show(&mut c, pos2(preview.right() - 18.0 - size.x, preview.center().y - size.y / 2.0), cx);
        let past = chosen.is_some_and(|c| c.group == "past");
        let up = if past { 9.0 } else { 0.0 };
        text::draw(
            &p,
            pos2(preview.left() + 18.0, preview.center().y - up),
            Align2::LEFT_CENTER,
            chosen.map_or(tr!("Normal"), |c| &c.name),
            text::font(15.0, Bold),
            t.text,
        );
        if past {
            text::draw(
                &p,
                pos2(preview.left() + 18.0, preview.center().y + 11.0),
                Align2::LEFT_CENTER,
                tr!("De un evento que ya pasó"),
                text::font(11.0, Regular),
                t.text_mute,
            );
        }

        let search = Rect::from_min_size(pos2(r.left(), preview.bottom() + 12.0), vec2(r.width(), 38.0));
        let id = ui.unique_id().with("buscar burbuja");
        let e = kit::search_box(ui, search, id, &mut self.filter, tr!("Buscar: rana, México, Navidad…"));
        if std::mem::take(&mut self.focus) {
            e.request_focus();
        }

        let q = self.filter.trim().to_lowercase();
        let area = Rect::from_min_max(pos2(r.left(), search.bottom() + 10.0), r.max);
        let mut pick: Option<&str> = None;
        at(ui, area, |ui| {
            ui.set_clip_rect(area);
            scroll(ui, "burbujas", |ui| {
                let width = area.width() - 12.0;
                let cell = (width - 24.0) / 4.0;
                for (key, label) in GROUPS {
                    let mut items: Vec<Option<&'static BubbleStyle>> = bubble_styles()
                        .iter()
                        .filter(|b| b.group == key && (q.is_empty() || b.name.to_lowercase().contains(&q)))
                        .map(Some)
                        .collect();
                    if items.is_empty() {
                        continue;
                    }
                    if key == "new" && q.is_empty() {
                        items.insert(0, None);
                    }
                    let rows = items.len().div_ceil(4) as f32;
                    let height = 17.0 + 8.0 + rows * 100.0 - 8.0 + 8.0 + 6.0;
                    let (r, _) = ui.allocate_exact_size(vec2(width, height), Sense::hover());
                    text::draw(ui.painter(), r.min, Align2::LEFT_TOP, lk_lang::text(label), text::font(13.0, SemiBold), t.text_dim);
                    for (i, b) in items.into_iter().enumerate() {
                        let min = r.min + vec2((i % 4) as f32 * (cell + 8.0), 25.0 + (i / 4) as f32 * 100.0);
                        let at = Rect::from_min_size(min, vec2(cell, 92.0));
                        if ui.is_rect_visible(at) && style_cell(ui, at, b, now == b.map_or("", |b| &b.id), cx) {
                            pick = Some(b.map_or("", |b| &b.id));
                        }
                    }
                }
            });
        });
        if let Some(id) = pick {
            act(cx, "burbuja de mis mensajes", |dm| dm.set_bubble(id));
        }
        shut
    }
}

fn style_cell(ui: &Ui, r: Rect, b: Option<&BubbleStyle>, on: bool, cx: &AppCtx) -> bool {
    let t = theme();
    let hit = touch_as(ui, r, b.map_or("normal", |b| &b.id));
    let p = ui.painter();
    paint::rect(
        p,
        r,
        12.0,
        if hit.hovered() { t.surface_hover } else { t.surface_hi },
        Stroke::new(2.0, if on { t.accent } else { Color32::TRANSPARENT }),
    );
    match b {
        Some(b) => {
            let area = Rect::from_min_size(r.min + vec2(10.0, 10.0), vec2(r.width() - 20.0, 50.0));
            if let Img::Ready(i) = cx.images.get(&dm_bubble(&b.thumb), crate::decode::Fit::Width(220)) {
                let k = (area.width() / i.natural.x).min(area.height() / i.natural.y);
                paint::image(
                    p,
                    Rect::from_center_size(area.center(), i.natural * k),
                    0.0,
                    i.texture.id(),
                    i.texture.size_vec2(),
                    Color32::WHITE,
                );
            }
        }
        None => _ = p.rect_filled(Rect::from_min_size(pos2(r.center().x - 37.0, r.top() + 20.0), vec2(74.0, 30.0)), 15.0, t.accent),
    }
    let (weight, color) = if on { (Bold, t.text) } else { (Regular, t.text_dim) };
    let name = b.map_or(tr!("Normal"), |b| &b.name);
    text::elide(p, pos2(r.center().x, r.bottom() - 8.0), Align2::CENTER_BOTTOM, name, text::font(12.0, weight), color, r.width() - 16.0);
    hit.clicked()
}
