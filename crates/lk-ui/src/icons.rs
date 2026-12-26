use crate::icons_data::ICONS;
use egui::epaint::text::{GlyphBitmap, GlyphRasterizer, RasterizedGlyph, TextWrapping};
use egui::text::{LayoutJob, TextFormat};
use egui::{Align2, Color32, ColorImage, FontFamily, FontId, Painter, Pos2, Rect, Sense, Shape, Ui, Vec2, vec2};
use vello_cpu::kurbo::{Affine, BezPath, Cap, Join, Stroke};
use vello_cpu::{Pixmap, RenderContext, Resources};

const BASE: u32 = 0xF_0000;
const VARIANT: u32 = 0xE_0100;
const FILLED: u32 = 120;
const TURNED: u32 = 0x800;
const TURNS: &[&str] = &[
    "arrow-left",
    "chevron-left",
    "chevron-right",
    "external",
    "forward",
    "list",
    "log-in",
    "log-out",
    "reply",
    "send",
    "send-solid",
    "share",
    "trending",
];
const MARK: char = '\u{FF000}';
const MARK_LIGHT: char = '\u{FF001}';
const MARK_SVG: &str = include_str!("../../../assets/app/marca_sola.svg");
const MARK_LIGHT_SVG: &str = include_str!("../../../assets/app/marca_sola_claro.svg");

pub fn exists(name: &str) -> bool {
    index(name).is_some()
}

fn index(name: &str) -> Option<usize> {
    ICONS.binary_search_by(|(n, ..)| (*n).cmp(name)).ok()
}

fn cluster(name: &str, stroke: f32, filled: bool, turned: bool) -> Option<String> {
    let v = ((stroke * 10.0).round() as u32).clamp(1, FILLED - 1) + if filled { FILLED } else { 0 };
    Some([char::from_u32(BASE + index(name)? as u32 + if turned { TURNED } else { 0 })?, char::from_u32(VARIANT + v)?].iter().collect())
}

pub(crate) fn rasterizer() -> GlyphRasterizer {
    GlyphRasterizer::new("lk-iconos", |r| {
        let mut chars = r.cluster.chars();
        let first = chars.next()?;
        if first == MARK || first == MARK_LIGHT {
            let svg = if first == MARK { MARK_SVG } else { MARK_LIGHT_SVG };
            let bitmap = GlyphBitmap { image: draw_mark(svg, r.font_size_px)?, offset_px: Vec2::ZERO, is_color: true };
            return Some(RasterizedGlyph { bitmap, advance_px: r.font_size_px });
        }
        let n = (first as u32).checked_sub(BASE)?;
        let (_, d, solid) = *ICONS.get((n % TURNED) as usize)?;
        let v = chars.next().map_or(20, |c| (c as u32).saturating_sub(VARIANT));
        let (stroke, filled) = ((v % FILLED) as f64 / 10.0, v >= FILLED);
        let mut image = draw(d, r.font_size_px, stroke, filled, solid)?;
        if n >= TURNED {
            image.pixels.chunks_mut(image.size[0]).for_each(<[_]>::reverse);
        }
        Some(RasterizedGlyph { bitmap: GlyphBitmap { image, offset_px: Vec2::ZERO, is_color: false }, advance_px: r.font_size_px })
    })
    .with_priority(egui::epaint::text::FontPriority::Highest)
}

fn draw(d: &str, px: f32, stroke: f64, filled: bool, solid: bool) -> Option<ColorImage> {
    let path = BezPath::from_svg(d).ok()?;
    let side = px.ceil().clamp(1.0, 1000.0) as u16;
    let mut g = RenderContext::new(side, side);
    g.set_transform(Affine::scale(px as f64 / 24.0));
    g.set_paint(vello_cpu::color::OpaqueColor::<vello_cpu::color::Srgb>::WHITE);
    if filled || solid {
        g.fill_path(&path);
    }
    if !solid {
        g.set_stroke(Stroke::new(stroke).with_caps(Cap::Round).with_join(Join::Round));
        g.stroke_path(&path);
    }
    let mut out = Pixmap::new(side, side);
    g.render(&mut out, &mut Resources::new());
    let pixels =
        out.data_as_u8_slice().as_chunks::<4>().0.iter().map(|p| Color32::from_rgba_premultiplied(p[0], p[1], p[2], p[3])).collect();
    Some(ColorImage::new([side as usize; 2], pixels))
}

fn draw_mark(svg: &str, px: f32) -> Option<ColorImage> {
    let side = px.ceil().clamp(1.0, 1000.0) as u16;
    let mut view = svg.split_once("viewBox=\"")?.1.split(['"', ' ']).map_while(|n| n.parse::<f64>().ok());
    let (x, y, width) = (view.next()?, view.next()?, view.next()?);
    let mut g = RenderContext::new(side, side);
    g.set_transform(Affine::scale(f64::from(px) / width) * Affine::translate((-x, -y)));
    for piece in svg.split("<path d=\"").skip(1) {
        let (d, rest) = piece.split_once('"')?;
        let color = u32::from_str_radix(rest.split_once("fill=\"#")?.1.get(..6)?, 16).ok()?;
        g.set_paint(vello_cpu::color::AlphaColor::from_rgb8((color >> 16) as u8, (color >> 8) as u8, color as u8));
        g.fill_path(&BezPath::from_svg(d).ok()?);
    }
    let mut out = Pixmap::new(side, side);
    g.render(&mut out, &mut Resources::new());
    let pixels =
        out.data_as_u8_slice().as_chunks::<4>().0.iter().map(|p| Color32::from_rgba_premultiplied(p[0], p[1], p[2], p[3])).collect();
    Some(ColorImage::new([side as usize; 2], pixels))
}

pub(crate) fn paint_mark(p: &Painter, rect: Rect, light: bool) {
    let mark = if light { MARK_LIGHT } else { MARK };
    let g = p.layout_no_wrap(mark.into(), FontId::new(rect.height(), FontFamily::Proportional), Color32::WHITE);
    if g.mesh_bounds.is_positive() {
        let ppp = p.pixels_per_point();
        let min = (rect.min.to_vec2() * ppp).round() / ppp;
        p.galley((min - g.mesh_bounds.min.to_vec2()).to_pos2(), g, Color32::WHITE);
    }
}

#[derive(Clone, Copy, Debug)]
#[must_use]
pub struct Icon<'a> {
    name: &'a str,
    size: f32,
    color: Option<Color32>,
    filled: bool,
    stroke: f32,
    scale: f32,
    angle: f32,
}

impl<'a> Icon<'a> {
    pub fn new(name: &'a str) -> Self {
        Self { name, size: 24.0, color: None, filled: false, stroke: 2.0, scale: 1.0, angle: 0.0 }
    }

    pub fn size(mut self, size: f32) -> Self {
        self.size = size;
        self
    }

    pub fn color(mut self, color: Color32) -> Self {
        self.color = Some(color);
        self
    }

    pub fn filled(mut self, filled: bool) -> Self {
        self.filled = filled;
        self
    }

    pub fn stroke(mut self, width: f32) -> Self {
        self.stroke = width;
        self
    }

    pub fn scale(mut self, scale: f32) -> Self {
        self.scale = scale;
        self
    }

    pub fn angle(mut self, angle: f32) -> Self {
        self.angle = angle;
        self
    }

    pub fn paint(self, p: &Painter, center: Pos2) {
        let color = self.color.unwrap_or(crate::theme::theme().text);
        if color.a() == 0 || self.size <= 0.0 {
            return;
        }
        let turned = crate::mirror::on() && TURNS.binary_search(&self.name).is_ok();
        let angle = if turned { -self.angle } else { self.angle };
        let Some(text) = cluster(self.name, self.stroke, self.filled, turned) else {
            debug_assert!(self.name.is_empty(), "no hay ícono {:?}", self.name);
            return;
        };
        let font = FontId::new(self.size, FontFamily::Proportional);
        let format = TextFormat { font_id: font, color: Color32::PLACEHOLDER, ..Default::default() };
        let mut job = LayoutJob::single_section(text, format);
        job.wrap = TextWrapping::no_max_width();
        let galley = p.layout_job(job);
        let bounds = galley.mesh_bounds;
        if !bounds.is_positive() {
            return;
        }
        let ppp = p.pixels_per_point();
        let half = Vec2::splat(self.size / 2.0);
        if self.scale == 1.0 && angle == 0.0 {
            let min = ((center - half).to_vec2() * ppp - Vec2::splat(0.01)).round() / ppp;
            p.add(egui::epaint::TextShape::new((min - bounds.min.to_vec2()).to_pos2(), galley, color));
            return;
        }
        let local = bounds.min.to_vec2() + half;
        let mut shape = egui::epaint::TextShape::new(Pos2::ZERO, galley, color);
        shape.angle = angle;
        let rot = egui::emath::Rot2::from_angle(angle);
        shape.transform(egui::emath::TSTransform::from_scaling(self.scale));
        shape.pos = center - rot * (local * self.scale);
        p.add(Shape::Text(shape));
    }

    pub fn paint_at(self, p: &Painter, pos: Pos2, align: Align2) -> Rect {
        let rect = align.anchor_size(pos, Vec2::splat(self.size));
        self.paint(p, rect.center());
        rect
    }
}

impl egui::Widget for Icon<'_> {
    fn ui(self, ui: &mut Ui) -> egui::Response {
        let (rect, r) = ui.allocate_exact_size(Vec2::splat(self.size), Sense::hover());
        self.paint(ui.painter(), rect.center());
        r
    }
}

pub fn paint_photos(p: &Painter, center: Pos2, size: f32, color: Color32) {
    let rect = Rect::from_center_size(center, Vec2::splat(size));
    let (side, r) = (vec2(size * 0.72, size * 0.72), size * 0.2);
    let back = Rect::from_min_size(rect.right_top() - vec2(side.x, 0.0), side);
    let front = Rect::from_min_size(rect.left_bottom() - vec2(0.0, side.y), side);
    p.rect_stroke(back, r, egui::Stroke::new((size * 0.1).max(1.2), color), egui::StrokeKind::Inside);
    p.rect_filled(front, r, color);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn todos_los_trazos_se_dibujan() {
        assert!(ICONS.windows(2).all(|w| w[0].0 < w[1].0), "van ordenados");
        for (name, d, solid) in ICONS {
            let img = draw(d, 24.0, 2.0, false, *solid).unwrap_or_else(|| panic!("{name}"));
            let ink = img.pixels.iter().filter(|p| p.a() > 100).count();
            assert!(ink > 8, "{name}: {ink}");
        }
    }

    #[test]
    fn la_marca_a_color() {
        let m = draw_mark(MARK_SVG, 64.0).unwrap();
        let at = |x: usize, y: usize| m.pixels[y * 64 + x];
        assert_eq!((at(0, 0).a(), at(60, 4).a()), (0, 0), "sin baldosa");
        assert_eq!((at(12, 32), at(52, 32)), (Color32::from_rgb(0x25, 0xf4, 0xee), Color32::from_rgb(0xfe, 0x2c, 0x55)));
        assert!(draw_mark(MARK_LIGHT_SVG, 64.0).unwrap().pixels != m.pixels);
    }

    #[test]
    fn grosor_y_relleno_van_en_la_letra() {
        assert!(TURNS.is_sorted() && TURNS.iter().all(|n| exists(n)));
        let c = cluster("heart", 2.3, true, false).unwrap();
        let v = c.chars().nth(1).unwrap() as u32 - VARIANT;
        assert_eq!((v % FILLED, v >= FILLED), (23, true));
        assert!(cluster("nada", 2.0, false, false).is_none());
    }
}
