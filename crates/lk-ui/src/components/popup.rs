use super::{LkButton, at, touch_as};
use crate::app::AppCtx;
use crate::icons::Icon;
use crate::text::{self, Regular};
use crate::theme::{argb, rgb, theme};
use egui::{Align, Align2, Area, Color32, Context, Id, Key, Modifiers, Order, Pos2, Rect, Sense, Stroke, Ui, Vec2, pos2, vec2};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Side {
    Below,
    BelowRight,
    Above,
    AboveRight,
    Point,
}

#[derive(Clone, Debug)]
pub struct Popup {
    id: Id,
    open: bool,
    since: u64,
    pos: Option<Pos2>,
    width: f32,
    padding: f32,
    radius: f32,
    height: f32,
    sticky: bool,
}

impl Default for Popup {
    fn default() -> Self {
        static NEXT: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
        let id = Id::unique(("popup", NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed)));
        Self { id, open: false, since: 0, pos: None, width: 236.0, padding: 6.0, radius: 12.0, height: 0.0, sticky: false }
    }
}

impl Popup {
    pub fn is_open(&self) -> bool {
        self.open
    }

    pub fn open(&mut self, ctx: &Context) {
        if !self.open {
            (self.open, self.since, self.height, self.pos) = (true, ctx.cumulative_pass_nr(), 0.0, None);
            ctx.request_repaint();
        }
    }

    pub fn open_at(&mut self, ctx: &Context, pos: Pos2) {
        self.open = false;
        self.open(ctx);
        self.pos = Some(pos);
    }

    pub fn close(&mut self) {
        self.open = false;
    }

    pub fn toggle(&mut self, ctx: &Context) {
        if self.open { self.close() } else { self.open(ctx) }
    }

    pub fn width(&mut self, w: f32) -> &mut Self {
        self.width = w;
        self
    }

    pub fn style(&mut self, padding: f32, radius: f32) -> &mut Self {
        (self.padding, self.radius) = (padding, radius);
        self
    }

    pub fn sticky(&mut self) -> &mut Self {
        self.sticky = true;
        self
    }

    pub fn show<R>(&mut self, ctx: &Context, anchor: Rect, side: Side, add: impl FnOnce(&mut Ui) -> R) -> Option<R> {
        let t = theme();
        self.show_filled(ctx, anchor, side, t.surface, add)
    }

    pub fn show_filled<R>(&mut self, ctx: &Context, anchor: Rect, side: Side, fill: Color32, add: impl FnOnce(&mut Ui) -> R) -> Option<R> {
        if !self.open {
            return None;
        }
        let t = theme();
        let screen = ctx.content_rect().shrink(8.0);
        let anchor = self.pos.map_or(anchor, |p| Rect::from_min_size(p, Vec2::ZERO));
        let side = if self.pos.is_some() { Side::Point } else { side };
        let h = self.height;
        let gap = 8.0;
        let above = anchor.top() - h - gap;
        let mut pos = match side {
            Side::Below => pos2(anchor.left(), anchor.bottom() + gap),
            Side::BelowRight => pos2(anchor.right() - self.width, anchor.bottom() + gap),
            Side::Above | Side::AboveRight => {
                let x = if side == Side::Above { anchor.left() } else { anchor.right() - self.width };
                pos2(x, if above >= screen.top() { above } else { anchor.bottom() + gap })
            }
            Side::Point => anchor.min,
        };
        pos.x = pos.x.min(screen.right() - self.width).max(screen.left());
        pos.y = pos.y.min(screen.bottom() - h).max(screen.top());
        let r = Area::new(self.id).order(Order::Foreground).fixed_pos(pos).constrain(false).fade_in(false).sense(Sense::click()).show(
            ctx,
            |ui| {
                if h == 0.0 {
                    ui.set_opacity(0.0);
                    ctx.request_discard("medir el menú");
                }
                let bg = ui.painter().add(egui::Shape::Noop);
                let inner = Rect::from_min_size(pos + Vec2::splat(self.padding), vec2(self.width - 2.0 * self.padding, f32::INFINITY));
                let mut child = ui.new_child(egui::UiBuilder::new().max_rect(inner));
                child.set_width(inner.width());
                let out = add(&mut child);
                let size = vec2(self.width, child.min_rect().height() + 2.0 * self.padding);
                let rect = Rect::from_min_size(pos, size);
                ui.allocate_rect(rect, Sense::hover());
                let shape = egui::epaint::RectShape::new(rect, self.radius, fill, Stroke::new(1.0, t.border), egui::StrokeKind::Inside);
                ui.painter().set(bg, shape);
                (out, size.y)
            },
        );
        let (out, height) = r.inner;
        if (self.height - height).abs() > 0.5 {
            self.height = height;
            ctx.request_repaint();
        }
        let fresh = ctx.cumulative_pass_nr() <= self.since + 1;
        if !self.sticky && !fresh {
            let outside = ctx.input(|i| {
                i.pointer.any_pressed()
                    && i.pointer
                        .interact_pos()
                        .is_some_and(|p| !Rect::from_min_size(pos, vec2(self.width, height)).contains(p) && !anchor.contains(p))
            });
            if outside || ctx.input_mut(|i| i.consume_key(Modifiers::NONE, Key::Escape)) {
                self.close();
                ctx.request_repaint();
            }
        }
        Some(out)
    }
}

#[derive(Clone, Debug)]
pub struct MenuItem<'a, T> {
    pub value: T,
    pub icon: &'a str,
    pub label: &'a str,
    pub danger: bool,
}

impl<'a, T> MenuItem<'a, T> {
    pub fn new(value: T, icon: &'a str, label: &'a str) -> Self {
        Self { value, icon, label, danger: false }
    }

    pub fn danger(mut self) -> Self {
        self.danger = true;
        self
    }
}

pub fn menu<T: Clone>(ui: &mut Ui, items: &[MenuItem<T>]) -> Option<T> {
    let t = theme();
    let mut picked = None;
    for (i, item) in items.iter().enumerate() {
        ui.add_space(if i > 0 { 2.0 } else { 0.0 });
        let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), 38.0), Sense::hover());
        let r = touch_as(ui, rect, i);
        r.widget_info(|| egui::WidgetInfo::labeled(egui::Role::MenuItem, true, item.label));
        let color = if item.danger { rgb(0xff4d5e) } else { t.text };
        let p = ui.painter();
        if r.hovered() {
            p.rect_filled(rect, 8.0, t.surface_hi);
        }
        Icon::new(item.icon).size(17.0).color(color).paint_at(p, pos2(rect.left() + 10.0, rect.center().y), Align2::LEFT_CENTER);
        text::elide(
            p,
            pos2(rect.left() + 38.0, rect.center().y),
            Align2::LEFT_CENTER,
            item.label,
            text::font(14.0, Regular),
            color,
            rect.width() - 46.0,
        );
        if r.clicked() {
            picked = Some(item.value.clone());
        }
    }
    picked
}

#[must_use]
pub struct Modal {
    id: Id,
    width: f32,
    padding: f32,
    radius: f32,
    dim: Color32,
    top: Option<f32>,
    dismiss: bool,
}

impl Modal {
    pub fn new(name: &str) -> Self {
        Self { id: Id::unique(("modal", name)), width: 400.0, padding: 20.0, radius: 16.0, dim: argb(0x88000000), top: None, dismiss: true }
    }

    pub fn width(mut self, w: f32) -> Self {
        self.width = w;
        self
    }

    pub fn style(mut self, padding: f32, radius: f32) -> Self {
        (self.padding, self.radius) = (padding, radius);
        self
    }

    pub fn dim(mut self, c: Color32) -> Self {
        self.dim = c;
        self
    }

    pub fn top(mut self, y: f32) -> Self {
        self.top = Some(y);
        self
    }

    pub fn stay(mut self) -> Self {
        self.dismiss = false;
        self
    }

    pub fn show<R>(self, ctx: &Context, open: &mut bool, add: impl FnOnce(&mut Ui) -> R) -> Option<R> {
        if !*open {
            return None;
        }
        let t = theme();
        let screen = ctx.content_rect();
        let area = Area::new(self.id).order(Order::Foreground).fixed_pos(screen.min).constrain(false).fade_in(false).sense(Sense::hover());
        let r = area.show(ctx, |ui| {
            let back = ui.allocate_rect(screen, Sense::click_and_drag());
            ui.painter().rect_filled(screen, 0.0, self.dim);
            let height: f32 = ctx.data(|d| d.get_temp(self.id)).unwrap_or(0.0);
            let w = self.width.min(screen.width() - 32.0);
            let y = self.top.unwrap_or((screen.height() - height) / 2.0).round();
            let min = pos2(((screen.width() - w) / 2.0).round(), y);
            let rect = Rect::from_min_size(min, vec2(w, height));
            let card = ui.interact(rect, self.id.with("card"), Sense::click_and_drag());
            if height == 0.0 {
                ui.set_opacity(0.0);
                ctx.request_discard("medir la ventana");
            }
            crate::paint::rect(ui.painter(), rect, self.radius, t.surface, Stroke::new(1.0, t.border));
            let inner = Rect::from_min_size(min + Vec2::splat(self.padding), vec2(w - 2.0 * self.padding, f32::INFINITY));
            let mut child = ui.new_child(egui::UiBuilder::new().max_rect(inner).layout(egui::Layout::top_down(Align::Min)));
            child.set_width(inner.width());
            let out = add(&mut child);
            let now = child.min_rect().height() + 2.0 * self.padding;
            if (now - height).abs() > 0.5 {
                ctx.data_mut(|d| d.insert_temp(self.id, now));
                ctx.request_repaint();
            }
            if !card.contains_pointer() {
                ctx.input_mut(|i| i.smooth_scroll_delta = Vec2::ZERO);
            }
            (out, back.clicked())
        });
        ctx.move_to_top(r.response.layer_id);
        let (out, outside) = r.inner;
        if self.dismiss && (outside || ctx.input_mut(|i| i.consume_key(Modifiers::NONE, Key::Escape))) {
            *open = false;
            ctx.data_mut(|d| d.remove_temp::<f32>(self.id));
            ctx.request_repaint();
        }
        Some(out)
    }
}

pub(crate) fn confirm_sheet(ctx: &Context, cx: &mut AppCtx) {
    let Some(c) = cx.confirm.take() else { return };
    let (mut open, mut answer) = (true, None);
    Modal::new("confirmar").width(340.0).style(20.0, 14.0).dim(argb(0xd9000000)).show(ctx, &mut open, |ui| {
        let w = ui.available_width();
        text::Text::new(c.text.as_str()).size(14.0).line_height(1.2).align(Align::Center).width(w).show(ui);
        ui.add_space(18.0);
        if ui.add(LkButton::new(&c.label).width(w).min_size(w, 40.0)).clicked()
            || ctx.input_mut(|i| i.consume_key(Modifiers::NONE, Key::Enter))
        {
            answer = Some(true);
        }
        ui.add_space(18.0);
        if ui.add(LkButton::new(lk_lang::tr!("Cancelar")).secondary().width(w).min_size(w, 40.0)).clicked() {
            answer = Some(false);
        }
    });
    match answer.or((!open).then_some(false)) {
        Some(yes) => {
            cx.answers.insert(c.key, yes);
            ctx.request_repaint();
        }
        None => cx.confirm = Some(c),
    }
}

pub(crate) fn toast(ctx: &Context, cx: &mut AppCtx, content: Rect) {
    let Some(toast) = &cx.toast else { return };
    let ms = (ctx.time() - toast.start) * 1000.0;
    let (show, offset) = match ms as f32 {
        ms if ms < 260.0 => (ms / 200.0, -12.0 * (1.0 - crate::anim::Ease::OutCubic.at(ms / 260.0))),
        ms if ms < 2660.0 => (1.0, 0.0),
        ms if ms < 2910.0 => (1.0 - (ms - 2660.0) / 250.0, -8.0 * (ms - 2660.0) / 250.0),
        _ => {
            cx.toast = None;
            return;
        }
    };
    if (260.0..2660.0).contains(&ms) {
        ctx.request_repaint_after(std::time::Duration::from_millis((2661.0 - ms) as u64));
    } else {
        ctx.request_repaint();
    }
    let t = theme();
    let mut p = ctx.layer_painter(egui::LayerId::new(Order::Tooltip, Id::unique("toast")));
    p.set_opacity(show.min(1.0));
    let lead = if toast.icon.is_empty() { 0.0 } else { 27.0 };
    let g = text::galley(&p, &toast.text, text::font(13.0, text::SemiBold), t.text, content.width() - 80.0 - lead, 1);
    let w = g.size().x + lead + 36.0;
    let bottom = content.bottom() - 36.0 - offset;
    let rect = Rect::from_min_max(pos2(content.center().x - w / 2.0, bottom - 44.0), pos2(content.center().x + w / 2.0, bottom));
    crate::paint::rect(&p, rect, 22.0, t.surface_hi, Stroke::new(1.0, t.border));
    if lead > 0.0 {
        Icon::new(&toast.icon).size(17.0).color(t.text).paint(&p, pos2(rect.left() + 26.5, rect.center().y));
    }
    text::put(&p, pos2(rect.left() + 18.0 + lead, rect.center().y), Align2::LEFT_CENTER, g);
}

pub(crate) fn overlay<R>(ctx: &Context, name: &str, order: Order, rect: Rect, add: impl FnOnce(&mut Ui) -> R) -> R {
    Area::new(Id::unique(("capa", name)))
        .order(order)
        .fixed_pos(rect.min)
        .constrain(false)
        .fade_in(false)
        .sense(Sense::hover())
        .show(ctx, |ui| {
            ui.set_clip_rect(rect);
            ui.allocate_rect(rect, Sense::hover());
            at(ui, rect, add)
        })
        .inner
}

#[cfg(test)]
mod tests {
    use super::*;
    use egui::{Event, PointerButton, RawInput};

    fn frame(ctx: &Context, time: f64, events: Vec<Event>, mut ui: impl FnMut(&mut Ui)) -> Vec<String> {
        let input = RawInput {
            time: Some(time),
            events,
            screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(800.0, 600.0))),
            ..Default::default()
        };
        let out = ctx.run_ui(input, &mut ui);
        let words = out.shapes.iter().filter_map(|s| match &s.shape {
            egui::Shape::Text(t) if t.opacity_factor > 0.0 => Some(t.galley.job.text.clone()),
            _ => None,
        });
        let words = words.collect();
        out.drop_without_applying_deltas();
        words
    }

    fn click(pos: Pos2) -> Vec<Event> {
        let b = |pressed| Event::PointerButton { pos, button: PointerButton::Primary, pressed, modifiers: Modifiers::NONE };
        vec![Event::PointerMoved(pos), b(true), b(false)]
    }

    #[test]
    fn se_abre_se_elige_y_se_cierra_al_tocar_fuera() {
        let ctx = Context::default();
        crate::install(&ctx);
        let mut p = Popup::default();
        let anchor = Rect::from_min_size(pos2(100.0, 100.0), vec2(40.0, 40.0));
        let items = [MenuItem::new(1, "pin", "Fijar"), MenuItem::new(2, "trash", "Borrar")];
        let mut picked = None;
        let mut run = |p: &mut Popup, t: f64, e: Vec<Event>| {
            frame(&ctx, t, e, |ui| {
                if let Some(Some(n)) = p.show(ui.ctx(), anchor, Side::Below, |ui| menu(ui, &items)) {
                    picked = Some(n);
                }
            })
        };
        assert!(run(&mut p, 1.0, vec![]).is_empty());
        p.open(&ctx);
        run(&mut p, 1.1, vec![]);
        assert!(run(&mut p, 1.2, vec![]).contains(&"Borrar".to_owned()));
        run(&mut p, 1.3, vec![Event::PointerMoved(pos2(150.0, 170.0))]);
        run(&mut p, 1.4, click(pos2(150.0, 170.0)));
        run(&mut p, 1.5, click(pos2(600.0, 500.0)));
        assert!(!p.is_open());
        assert!(run(&mut p, 1.6, vec![]).is_empty());
        assert_eq!(picked, Some(1));
    }

    #[test]
    fn el_buscador_muestra_las_recientes() {
        let ctx = Context::default();
        crate::install(&ctx);
        let mut cx = AppCtx::offline(&ctx);
        cx.settings.searches = vec!["edit 4k".into()];
        let mut s = crate::components::SearchBox::default();
        let mut run = |t: f64, e: Vec<Event>| {
            frame(&ctx, t, e, |ui| {
                at(ui, Rect::from_min_size(pos2(20.0, 20.0), vec2(200.0, 42.0)), |ui| s.show(ui, &mut cx, "Buscar", true));
            })
        };
        run(1.0, vec![]);
        run(1.1, click(pos2(100.0, 41.0)));
        run(1.2, vec![]);
        let words = run(1.3, vec![]);
        assert!(words.contains(&"edit 4k".to_owned()) && words.contains(&"Borrar todo".to_owned()), "{words:?}");
    }
}
