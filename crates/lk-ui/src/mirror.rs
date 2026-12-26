use egui::epaint::{Brush, ClippedShape, Galley, WHITE_UV};
use egui::{Context, CornerRadius, CursorIcon, Event, FullOutput, LayerId, Pos2, RawInput, Rect, Shape, TextureId, Ui, ViewportId};
use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::sync::Arc;

#[derive(Default)]
struct View {
    screen: Option<Rect>,
    islands: Vec<(LayerId, Rect)>,
    drawn: Vec<(LayerId, Rect)>,
    held: Option<Option<Rect>>,
}

#[derive(Default)]
struct State {
    views: HashMap<ViewportId, View>,
    running: Vec<ViewportId>,
}
thread_local! {
    static STATE: RefCell<State> = RefCell::default();
    static INSIDE: Cell<u32> = const { Cell::new(0) };
}

pub fn on() -> bool {
    lk_lang::rtl() && INSIDE.get() == 0
}

pub fn island<R>(ui: &mut Ui, rect: Rect, add: impl FnOnce(&mut Ui) -> R) -> R {
    let (ctx, layer) = (ui.ctx().clone(), ui.layer_id());
    island_in(&ctx, layer, rect, || add(ui))
}

pub fn island_on<R>(p: &egui::Painter, rect: Rect, add: impl FnOnce() -> R) -> R {
    island_in(p.ctx(), p.layer_id(), rect, add)
}

fn island_in<R>(ctx: &Context, layer: LayerId, rect: Rect, add: impl FnOnce() -> R) -> R {
    if !on() {
        return add();
    }
    let start = ctx.graphics_mut(|g| g.entry(layer).next_idx());
    INSIDE.set(INSIDE.get() + 1);
    let r = add();
    INSIDE.set(INSIDE.get() - 1);
    let sum = rect.left() + rect.right();
    ctx.graphics_mut(|g| {
        let list = g.entry(layer);
        for i in start.0..list.next_idx().0 {
            list.mutate_shape(egui::layers::ShapeIdx(i), |s| {
                s.clip_rect = s.clip_rect.intersect(rect.expand(8.0));
                flip(s, sum);
            });
        }
    });
    let view = ctx.viewport_id();
    STATE.with_borrow_mut(|s| s.views.entry(view).or_default().drawn.push((layer, rect)));
    r
}

struct Mirror;
pub(crate) fn install(ctx: &Context) {
    ctx.add_plugin(Mirror);
}

impl egui::Plugin for Mirror {
    fn debug_name(&self) -> &'static str {
        "espejo"
    }

    fn input_hook(&mut self, ctx: &Context, input: &mut RawInput) {
        let id = input.viewport_id;
        STATE.with_borrow_mut(|s| {
            s.running.push(id);
            let view = s.views.entry(id).or_default();
            view.screen = input.screen_rect.or(view.screen);
            view.drawn.clear();
            let Some(screen) = view.screen.filter(|_| lk_lang::rtl()) else { return };
            let sum = screen.left() + screen.right();
            let same = ctx.viewport_id() == id;
            for e in &mut input.events {
                match e {
                    Event::PointerMoved(pos) => *pos = view.place(ctx, *pos, sum, same),
                    Event::Touch { pos, .. } => *pos = view.place(ctx, *pos, sum, same),
                    Event::PointerButton { pos, pressed, .. } => {
                        let flipped = Pos2::new(sum - pos.x, pos.y);
                        if *pressed {
                            view.held = Some(view.island_at(ctx, flipped, same));
                        }
                        *pos = view.place(ctx, *pos, sum, same);
                        if !*pressed {
                            view.held = None;
                        }
                    }
                    Event::MouseMoved(d) => d.x = -d.x,
                    Event::MouseWheel { delta, .. } => delta.x = -delta.x,
                    _ => {}
                }
            }
        });
    }

    fn output_hook(&mut self, _: &Context, output: &mut FullOutput) {
        STATE.with_borrow_mut(|s| {
            let Some(view) = s.running.pop().and_then(|id| s.views.get_mut(&id)) else { return };
            view.islands = std::mem::take(&mut view.drawn);
            let Some(screen) = view.screen.filter(|_| lk_lang::rtl()) else { return };
            let sum = screen.left() + screen.right();
            for shape in &mut output.shapes {
                flip(shape, sum);
            }
            let out = &mut output.platform_output;
            if let Some(ime) = &mut out.ime {
                let dx = sum - ime.rect.left() - ime.rect.right();
                ime.rect = ime.rect.translate(egui::vec2(dx, 0.0));
                ime.cursor_rect = ime.cursor_rect.translate(egui::vec2(dx, 0.0));
            }
            out.cursor_icon = match out.cursor_icon {
                CursorIcon::ResizeEast => CursorIcon::ResizeWest,
                CursorIcon::ResizeWest => CursorIcon::ResizeEast,
                CursorIcon::ResizeNeSw => CursorIcon::ResizeNwSe,
                CursorIcon::ResizeNwSe => CursorIcon::ResizeNeSw,
                c => c,
            };
        });
    }
}

impl View {
    fn island_at(&self, ctx: &Context, pos: Pos2, same: bool) -> Option<Rect> {
        let layer = if same { ctx.layer_id_at(pos) } else { None };
        self.islands.iter().rev().find(|(l, r)| r.contains(pos) && layer.is_none_or(|at| at == *l)).map(|i| i.1)
    }

    fn place(&self, ctx: &Context, pos: Pos2, sum: f32, same: bool) -> Pos2 {
        let flipped = Pos2::new(sum - pos.x, pos.y);
        let island = self.held.unwrap_or_else(|| self.island_at(ctx, flipped, same));
        island.map_or(flipped, |r| Pos2::new(r.left() + r.right() - flipped.x, pos.y))
    }
}

fn flip(s: &mut ClippedShape, sum: f32) {
    s.clip_rect = flip_rect(s.clip_rect, sum);
    flip_shape(&mut s.shape, sum);
}

fn flip_rect(r: Rect, sum: f32) -> Rect {
    Rect::from_min_max(Pos2::new(sum - r.max.x, r.min.y), Pos2::new(sum - r.min.x, r.max.y))
}

fn flip_shape(shape: &mut Shape, sum: f32) {
    let point = |p: &mut Pos2| p.x = sum - p.x;
    match shape {
        Shape::Noop => {}
        Shape::Vec(all) => all.iter_mut().for_each(|s| flip_shape(s, sum)),
        Shape::Circle(c) => point(&mut c.center),
        Shape::Ellipse(e) => {
            point(&mut e.center);
            e.angle = -e.angle;
        }
        Shape::LineSegment { points, .. } => points.iter_mut().for_each(point),
        Shape::Path(p) => p.points.iter_mut().for_each(point),
        Shape::QuadraticBezier(b) => b.points.iter_mut().for_each(point),
        Shape::CubicBezier(b) => b.points.iter_mut().for_each(point),
        Shape::Band(b) => {
            b.points.iter_mut().for_each(|p| p.x = sum - p.x);
            b.points.reverse();
        }
        Shape::Rect(r) => {
            r.rect = flip_rect(r.rect, sum);
            let CornerRadius { nw, ne, sw, se } = r.corner_radius;
            r.corner_radius = CornerRadius { nw: ne, ne: nw, sw: se, se: sw };
            if r.brush.as_deref().is_none_or(|Brush { fill_texture_id, .. }| *fill_texture_id == TextureId::default()) {
                r.angle = -r.angle;
            }
        }
        Shape::Mesh(mesh) => {
            let plain = mesh.texture_id == TextureId::default() && mesh.vertices.iter().all(|v| v.uv == WHITE_UV);
            let bounds = mesh.calc_bounds();
            if !bounds.is_finite() {
                return;
            }
            let mesh = Arc::make_mut(mesh);
            if plain {
                mesh.vertices.iter_mut().for_each(|v| point(&mut v.pos));
            } else {
                mesh.translate(egui::vec2(sum - bounds.left() - bounds.right(), 0.0));
            }
        }
        Shape::Text(t) => {
            if t.angle != 0.0 {
                let b = Shape::Text(t.clone()).visual_bounding_rect();
                if b.is_finite() {
                    t.pos.x += sum - b.left() - b.right();
                }
                return;
            }
            let r = t.galley.rect;
            t.pos.x = sum - t.pos.x - r.left() - r.right();
            t.galley = flip_rows(t.galley.clone());
        }
        Shape::Callback(c) => c.rect = flip_rect(c.rect, sum),
    }
}

pub(crate) fn flip_rows(galley: Arc<Galley>) -> Arc<Galley> {
    let r = galley.rect;
    let to = |row: &egui::epaint::text::PlacedRow| r.left() + r.right() - row.pos.x - row.size.x;
    if galley.rows.iter().all(|row| (to(row) - row.pos.x).abs() < 0.5) {
        return galley;
    }
    let mut g = Galley::clone(&galley);
    for row in &mut g.rows {
        row.pos.x = to(row);
    }
    let edges = [
        g.mesh_bounds.left(),
        g.mesh_bounds.right(),
        r.left() + r.right() - g.mesh_bounds.left(),
        r.left() + r.right() - g.mesh_bounds.right(),
    ];
    g.mesh_bounds.min.x = edges.iter().copied().fold(f32::INFINITY, f32::min);
    g.mesh_bounds.max.x = edges.iter().copied().fold(f32::NEG_INFINITY, f32::max);
    Arc::new(g)
}

#[cfg(test)]
mod tests {
    use super::*;
    use egui::{Color32, PointerButton, Sense, pos2, vec2};

    fn frame(ctx: &Context, events: Vec<Event>, mut add: impl FnMut(&mut Ui)) -> Vec<ClippedShape> {
        let input = RawInput { screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(400.0, 300.0))), events, ..Default::default() };
        let mut out = ctx.run_ui(input, |ui| add(ui));
        out.textures_delta.clear();
        std::mem::take(&mut out.shapes)
    }

    fn rects(shapes: &[ClippedShape]) -> Vec<Rect> {
        shapes.iter().filter_map(|s| if let Shape::Rect(r) = &s.shape { Some(r.rect) } else { None }).collect()
    }

    #[test]
    fn todo_al_otro_lado_y_las_islas_solo_se_corren() {
        let ctx = Context::default();
        crate::install(&ctx);
        lk_lang::only_here(Some("ar"));
        let (button, field) =
            (Rect::from_min_size(pos2(10.0, 10.0), vec2(50.0, 20.0)), Rect::from_min_size(pos2(100.0, 50.0), vec2(200.0, 20.0)));
        let mut clicked = false;
        let mut seen = None;
        let mut draw = |ui: &mut Ui| {
            clicked |= ui.interact(button, ui.unique_id().with("b"), Sense::click()).clicked();
            ui.painter().rect_filled(button, 0.0, Color32::RED);
            island(ui, field, |ui| {
                assert!(!on());
                ui.painter().rect_filled(Rect::from_min_size(field.min, vec2(30.0, 20.0)), 0.0, Color32::RED);
                seen = ui.interact(field, ui.unique_id().with("c"), Sense::click()).hover_pos();
            });
        };
        frame(&ctx, vec![], &mut draw);
        let out = rects(&frame(&ctx, vec![], &mut draw));
        assert_eq!(out[out.len() - 2], Rect::from_min_size(pos2(340.0, 10.0), vec2(50.0, 20.0)));
        assert_eq!(out[out.len() - 1], Rect::from_min_size(pos2(100.0, 50.0), vec2(30.0, 20.0)));
        let press = |pressed| Event::PointerButton {
            pos: pos2(360.0, 20.0),
            button: PointerButton::Primary,
            pressed,
            modifiers: Default::default(),
        };
        frame(&ctx, vec![Event::PointerMoved(pos2(360.0, 20.0))], &mut draw);
        frame(&ctx, vec![press(true)], &mut draw);
        frame(&ctx, vec![press(false)], &mut draw);
        for _ in 0..2 {
            frame(&ctx, vec![Event::PointerMoved(pos2(110.0, 60.0))], &mut draw);
        }
        assert!(clicked);
        assert_eq!(seen, Some(pos2(110.0, 60.0)));
    }
}
