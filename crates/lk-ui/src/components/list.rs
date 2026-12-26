use egui::{Id, Rect, ScrollArea, Sense, Ui, UiBuilder, Vec2, pos2, vec2};

pub fn turn() -> u64 {
    static LAST: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
    LAST.fetch_add(1, std::sync::atomic::Ordering::Relaxed) + 1
}

fn mark(of: impl std::hash::Hash) -> u64 {
    std::hash::BuildHasher::hash_one(&std::hash::BuildHasherDefault::<std::hash::DefaultHasher>::default(), of)
}

pub fn is_new(ui: &Ui, name: &str, of: impl std::hash::Hash) -> bool {
    let (id, now) = (ui.scope_id().with(("contenido", name)), mark(of));
    ui.data_mut(|d| {
        let was = d.get_temp::<u64>(id);
        d.insert_temp(id, now);
        was != Some(now)
    })
}

pub fn scroll<R>(ui: &mut Ui, name: &str, add: impl FnOnce(&mut Ui) -> R) -> R {
    ScrollArea::vertical().id_salt(name).auto_shrink(false).show(ui, add).inner
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ListOut {
    pub near_end: bool,
    pub first: usize,
    pub last: usize,
    pub offset: f32,
}

#[derive(Clone, Default)]
struct Heights {
    of: std::sync::Arc<Vec<f32>>,
    width: f32,
    goto: Option<usize>,
    offset: Option<f32>,
}

#[must_use]
pub struct List<'a> {
    name: &'a str,
    count: usize,
    estimate: f32,
    spacing: f32,
    margin: Vec2,
    bottom: bool,
    footer: f32,
    of: Option<u64>,
}

impl<'a> List<'a> {
    pub fn new(name: &'a str, count: usize) -> Self {
        Self { name, count, estimate: 64.0, spacing: 0.0, margin: Vec2::ZERO, bottom: false, footer: 0.0, of: None }
    }

    pub fn estimate(mut self, h: f32) -> Self {
        self.estimate = h;
        self
    }

    pub fn spacing(mut self, v: f32) -> Self {
        self.spacing = v;
        self
    }

    pub fn of(mut self, what: impl std::hash::Hash) -> Self {
        self.of = Some(mark(what));
        self
    }

    pub fn margin(mut self, x: f32, y: f32) -> Self {
        self.margin = vec2(x, y);
        self
    }

    pub fn footer(mut self, h: f32) -> Self {
        self.footer = h;
        self
    }

    pub fn from_bottom(mut self) -> Self {
        self.bottom = true;
        self
    }

    pub fn go_to(ui: &Ui, name: &str, index: usize) {
        let id = Self::id(ui, name);
        ui.data_mut(|d| d.get_temp_mut_or_default::<Heights>(id).goto = Some(index));
        ui.ctx().request_repaint();
    }

    pub fn reset(ui: &Ui, name: &str) {
        let id = Self::id(ui, name);
        ui.data_mut(|d| d.remove_temp::<Heights>(id));
    }

    fn id(ui: &Ui, name: &str) -> Id {
        ui.scope_id().with(("lista", name))
    }

    pub fn show(self, ui: &mut Ui, mut row: impl FnMut(&mut Ui, usize)) -> ListOut {
        let id = Self::id(ui, self.name);
        let width = ui.available_width() - 2.0 * self.margin.x;
        let mut state: Heights = ui.data(|d| d.get_temp(id)).unwrap_or_default();
        if self.of.is_some_and(|of| is_new(ui, self.name, of)) {
            state = Heights { goto: state.goto.or(Some(0)), ..Default::default() };
        }
        if (state.width - width).abs() > 0.5 {
            state.width = width;
        }
        let goto = state.goto.take();
        let heights = std::sync::Arc::make_mut(&mut state.of);
        heights.resize(self.count, self.estimate);
        let total = heights.iter().sum::<f32>() + self.spacing * self.count.saturating_sub(1) as f32 + 2.0 * self.margin.y + self.footer;
        let mut area = ScrollArea::vertical().id_salt(self.name).auto_shrink(false).stick_to_bottom(self.bottom);
        if let Some(n) = goto {
            let above: f32 = heights[..n.min(self.count)].iter().map(|h| h + self.spacing).sum();
            area = area.vertical_scroll_offset(if n == 0 { 0.0 } else { self.margin.y + above });
        }
        if let Some(y) = state.offset.take() {
            area = area.vertical_scroll_offset(y);
        }
        let mut shift = 0.0;
        let out = area.show_viewport(ui, |ui, view| {
            let origin = ui.max_rect().min;
            ui.allocate_rect(Rect::from_min_size(origin, vec2(ui.available_width(), total)), Sense::hover());
            let mut y = self.margin.y;
            let (mut first, mut last) = (None, 0);
            for (i, height) in heights.iter_mut().enumerate() {
                let h = *height;
                if y + h >= view.top() && y <= view.bottom() {
                    first.get_or_insert(i);
                    last = i;
                    let rect = Rect::from_min_size(origin + vec2(self.margin.x, y), vec2(width, h));
                    let mut child =
                        ui.new_child(UiBuilder::new().id_salt(i).max_rect(Rect::from_min_size(rect.min, vec2(width, f32::INFINITY))));
                    child.set_width(width);
                    row(&mut child, i);
                    let real = child.min_rect().height();
                    if (real - h).abs() > 0.25 {
                        *height = real;
                        if y < view.top() && !self.bottom {
                            shift += real - h;
                        }
                        ui.ctx().request_repaint();
                    }
                }
                y += h + self.spacing;
            }
            let near_end = view.bottom() > total - view.height().max(600.0);
            ListOut { near_end, first: first.unwrap_or(0), last, offset: view.top() }
        });
        if shift != 0.0 {
            state.offset = Some(out.inner.offset + shift);
            ui.ctx().request_discard("la fila de arriba cambió de alto");
        }
        ui.data_mut(|d| d.insert_temp(id, state));
        out.inner
    }
}

#[must_use]
pub struct Grid<'a> {
    name: &'a str,
    count: usize,
    min_width: f32,
    columns: Option<usize>,
    margin: Vec2,
    footer: f32,
}

impl<'a> Grid<'a> {
    pub fn new(name: &'a str, count: usize) -> Self {
        Self { name, count, min_width: 180.0, columns: None, margin: Vec2::ZERO, footer: 0.0 }
    }

    pub fn min_width(mut self, w: f32) -> Self {
        self.min_width = w;
        self
    }

    pub fn columns(mut self, n: usize) -> Self {
        self.columns = Some(n.max(1));
        self
    }

    pub fn margin(mut self, x: f32, y: f32) -> Self {
        self.margin = vec2(x, y);
        self
    }

    pub fn footer(mut self, h: f32) -> Self {
        self.footer = h;
        self
    }

    pub fn show(self, ui: &mut Ui, height: impl Fn(f32) -> f32, mut cell: impl FnMut(&mut Ui, usize)) -> ListOut {
        let width = ui.available_width() - 2.0 * self.margin.x;
        let columns = self.columns.unwrap_or((width / self.min_width) as usize).max(1);
        let w = (width / columns as f32).floor();
        let h = height(w).round();
        let rows = self.count.div_ceil(columns);
        let total = rows as f32 * h + 2.0 * self.margin.y + self.footer;
        ScrollArea::vertical()
            .id_salt(self.name)
            .auto_shrink(false)
            .show_viewport(ui, |ui, view| {
                let origin = ui.max_rect().min;
                ui.allocate_rect(Rect::from_min_size(origin, vec2(ui.available_width(), total)), Sense::hover());
                let from = ((view.top() - self.margin.y) / h.max(1.0)).floor().max(0.0) as usize;
                let to = (((view.bottom() - self.margin.y) / h.max(1.0)).ceil().max(0.0) as usize).min(rows);
                for i in from * columns..(to * columns).min(self.count) {
                    let at = origin + self.margin + vec2((i % columns) as f32 * w, (i / columns) as f32 * h);
                    let mut child = ui.new_child(UiBuilder::new().id_salt(i).max_rect(Rect::from_min_size(pos2(at.x, at.y), vec2(w, h))));
                    cell(&mut child, i);
                }
                ListOut {
                    near_end: view.bottom() > total - view.height().max(600.0),
                    first: from * columns,
                    last: (to * columns).min(self.count).saturating_sub(1),
                    offset: view.top(),
                }
            })
            .inner
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use egui::{Context, Event, Modifiers, RawInput};

    fn frame(ctx: &Context, time: f64, events: Vec<Event>, ui: impl FnMut(&mut Ui)) {
        let input = RawInput {
            time: Some(time),
            events,
            screen_rect: Some(Rect::from_min_size(pos2(0.0, 0.0), vec2(300.0, 400.0))),
            ..Default::default()
        };
        ctx.run_ui(input, ui).drop_without_applying_deltas();
    }

    #[test]
    fn lo_nuevo_empieza_arriba() {
        let ctx = Context::default();
        let at = |time: f64, of: Option<&str>, events: Vec<Event>| {
            let mut y = f32::NAN;
            frame(&ctx, time, events, |ui| {
                if let Some(of) = of {
                    y = List::new("x", 200).of(of).estimate(50.0).margin(0.0, 8.0).show(ui, |ui, _| ui.set_height(50.0)).offset;
                }
            });
            y
        };
        at(0.0, Some("a"), vec![]);
        at(0.1, Some("a"), wheel(-20.0));
        let down = (2..20).fold(0.0, |_, i| at(i as f64 / 10.0, Some("a"), vec![]));
        assert!(down > 200.0, "{down}");
        assert_eq!(at(3.0, Some("a"), vec![]), down);
        assert!(at(3.1, None, vec![]).is_nan());
        assert_eq!(at(3.2, Some("b"), vec![]), 0.0);
        assert_eq!(at(3.3, Some("b"), vec![]), 0.0);
        assert!(turn() < turn());
    }

    fn wheel(notches: f32) -> Vec<Event> {
        let mut e = vec![
            Event::PointerMoved(pos2(100.0, 100.0)),
            Event::MouseWheel {
                unit: egui::MouseWheelUnit::Line,
                delta: vec2(0.0, notches),
                phase: egui::TouchPhase::Move,
                source: egui::MouseWheelSource::Wheel,
                modifiers: Modifiers::NONE,
            },
        ];
        crate::shell::fast_wheel(&mut e);
        e
    }

    #[test]
    fn solo_se_dibuja_lo_que_se_ve() {
        let ctx = Context::default();
        crate::install(&ctx);
        let (mut drawn, mut out) = (0, None);
        for i in 0..5 {
            drawn = 0;
            frame(&ctx, i as f64, if i == 3 { wheel(-1.0) } else { vec![] }, |ui| {
                drawn = 0;
                out = Some(List::new("x", 10_000).estimate(50.0).show(ui, |ui, i| {
                    drawn += 1;
                    ui.allocate_exact_size(vec2(100.0, 40.0 + (i % 3) as f32 * 10.0), Sense::hover());
                }));
            });
        }
        let out = out.unwrap();
        assert!(drawn < 14, "{drawn}");
        assert_eq!((out.offset.round(), out.first), (144.0, 2));
        assert!(!out.near_end);
    }

    #[test]
    fn un_chat_se_queda_abajo() {
        let ctx = Context::default();
        crate::install(&ctx);
        let mut last = 0;
        for i in 0..8 {
            let count = if i < 5 { 100 } else { 101 };
            frame(&ctx, i as f64, vec![], |ui| {
                last = List::new("x", count)
                    .estimate(30.0)
                    .from_bottom()
                    .show(ui, |ui, _| {
                        ui.allocate_exact_size(vec2(100.0, 55.0), Sense::hover());
                    })
                    .last;
            });
        }
        assert_eq!(last, 100);
    }

    #[test]
    fn cuadricula() {
        let ctx = Context::default();
        crate::install(&ctx);
        let mut cells = Vec::new();
        for i in 0..2 {
            frame(&ctx, i as f64, vec![], |ui| {
                cells.clear();
                Grid::new("g", 5000).min_width(100.0).show(ui, |w| w * 2.0, |ui, i| cells.push((i, ui.max_rect().size())));
            });
        }
        assert_eq!((cells.len(), cells[0].1), (6, vec2(100.0, 200.0)));
    }
}
