use egui::epaint::{Mesh, PathStroke, Vertex, WHITE_UV};
use egui::{Color32, CornerRadius, Painter, Pos2, Rect, Shape, Stroke, StrokeKind, TextureId, Vec2, pos2, vec2};
use std::f32::consts::{PI, TAU};

pub fn rounded_path(rect: Rect, r: [f32; 4]) -> Vec<Pos2> {
    let max = rect.width().min(rect.height()) / 2.0;
    let [nw, ne, se, sw] = r.map(|v| v.clamp(0.0, max));
    let mut out = Vec::with_capacity(40);
    let mut corner = |c: Pos2, r: f32, from: f32| {
        if r < 0.5 {
            out.push(c);
            return;
        }
        let n = (r.sqrt() * 2.5).ceil().max(3.0) as usize;
        out.extend((0..=n).map(|i| {
            let a = from + PI / 2.0 * i as f32 / n as f32;
            c + r * vec2(a.cos(), a.sin())
        }));
    };
    corner(rect.min + vec2(nw, nw), nw, PI);
    corner(pos2(rect.right() - ne, rect.top() + ne), ne, 1.5 * PI);
    corner(rect.max - vec2(se, se), se, 0.0);
    corner(pos2(rect.left() + sw, rect.bottom() - sw), sw, PI / 2.0);
    out
}

pub fn fill_with(p: &Painter, path: &[Pos2], color: impl Fn(Pos2) -> Color32) {
    if path.len() < 3 {
        return;
    }
    let f = 0.5 / p.pixels_per_point();
    let mut m = Mesh::default();
    let n = path.len();
    for i in 0..n {
        let (a, b) = (path[(i + n - 1) % n], path[(i + 1) % n]);
        let d = (b - a).normalized();
        let out = vec2(d.y, -d.x) * f;
        let c = color(path[i]);
        m.vertices.push(Vertex { pos: path[i] - out, uv: WHITE_UV, color: c });
        m.vertices.push(Vertex { pos: path[i] + out, uv: WHITE_UV, color: Color32::TRANSPARENT });
    }
    for i in 1..n as u32 - 1 {
        m.indices.extend([0, 2 * i, 2 * i + 2]);
    }
    for i in 0..n as u32 {
        let j = (i + 1) % n as u32;
        m.indices.extend([2 * i, 2 * i + 1, 2 * j, 2 * j, 2 * i + 1, 2 * j + 1]);
    }
    p.add(Shape::mesh(m));
}

pub fn gradient(p: &Painter, rect: Rect, radius: impl Into<Radii>, from: Color32, to: Color32, horizontal: bool) {
    let path = rounded_path(rect, radius.into().0);
    fill_with(p, &path, |q| {
        let k = if horizontal { (q.x - rect.left()) / rect.width() } else { (q.y - rect.top()) / rect.height() };
        crate::anim::mix(from, to, k.clamp(0.0, 1.0))
    });
}

#[derive(Clone, Copy)]
pub struct Radii(pub [f32; 4]);
impl From<f32> for Radii {
    fn from(r: f32) -> Self {
        Self([r; 4])
    }
}

impl From<[f32; 4]> for Radii {
    fn from(r: [f32; 4]) -> Self {
        Self(r)
    }
}

pub fn rect(p: &Painter, r: Rect, radius: f32, fill: Color32, border: impl Into<Stroke>) {
    let border = border.into();
    let radius = CornerRadius::from(radius.min(r.width().min(r.height()) / 2.0));
    p.rect(r, radius, fill, border, StrokeKind::Inside);
}

pub fn crop_uv(tex: Vec2, rect: Vec2) -> Rect {
    if tex.x <= 0.0 || tex.y <= 0.0 || rect.x <= 0.0 || rect.y <= 0.0 {
        return Rect::from_min_max(Pos2::ZERO, pos2(1.0, 1.0));
    }
    let k = (tex.x / tex.y) / (rect.x / rect.y);
    let half = if k > 1.0 { vec2(0.5 / k, 0.5) } else { vec2(0.5, 0.5 * k) };
    Rect::from_center_size(pos2(0.5, 0.5), half * 2.0)
}

pub fn image(p: &Painter, rect: Rect, radius: f32, tex: TextureId, tex_size: Vec2, tint: Color32) {
    image_uv(p, rect, radius, tex, crop_uv(tex_size, rect.size()), tint);
}

pub fn image_uv(p: &Painter, rect: Rect, radius: f32, tex: TextureId, uv: Rect, tint: Color32) {
    let radius = CornerRadius::from(radius.min(rect.width().min(rect.height()) / 2.0));
    p.add(egui::epaint::RectShape::filled(rect, radius, tint).with_texture(tex, uv));
}

pub fn ring(p: &Painter, center: Pos2, radius: f32, thick: f32, from: Color32, to: Color32) {
    let f = 0.5 / p.pixels_per_point();
    let n = (radius * 2.0).clamp(24.0, 96.0) as u32;
    let mut m = Mesh::default();
    for i in 0..n {
        let a = TAU * i as f32 / n as f32;
        let d = vec2(a.cos(), a.sin());
        let c = crate::anim::mix(from, to, ((d.x - d.y) / std::f32::consts::SQRT_2 + 1.0) / 2.0);
        for (r, c) in
            [(radius + f, Color32::TRANSPARENT), (radius - f, c), (radius - thick + f, c), (radius - thick - f, Color32::TRANSPARENT)]
        {
            m.vertices.push(Vertex { pos: center + d * r, uv: WHITE_UV, color: c });
        }
    }
    for i in 0..n {
        let j = (i + 1) % n;
        for s in 0..3 {
            let (a, b, c, d) = (4 * i + s, 4 * i + s + 1, 4 * j + s, 4 * j + s + 1);
            m.indices.extend([a, b, c, c, b, d]);
        }
    }
    p.add(Shape::mesh(m));
}

pub fn arc(p: &Painter, center: Pos2, radius: f32, thick: f32, from: f32, to: f32, color: Color32) {
    let n = ((to - from).abs() * radius.max(4.0) / 2.0).ceil().clamp(6.0, 96.0) as usize;
    let at = |k: usize| {
        let a = from + (to - from) * k as f32 / n as f32;
        center + radius * vec2(a.cos(), a.sin())
    };
    p.line((0..=n).map(at).collect(), PathStroke::new(thick, color));
    for (k, dir) in [(0, from - PI / 2.0), (n, to + PI / 2.0)] {
        let c = at(k);
        let half: Vec<Pos2> = (0..=8)
            .map(|i| {
                let a = dir - PI / 2.0 + PI * i as f32 / 8.0;
                c + thick / 2.0 * vec2(a.cos(), a.sin())
            })
            .collect();
        fill_with(p, &half, |_| color);
    }
}

pub fn square_progress(p: &Painter, rect: Rect, value: f32, radius: f32, thick: f32, color: Color32, track: Color32) {
    let inner = rect.shrink(thick / 2.0);
    p.rect_stroke(rect, radius, Stroke::new(thick, track), StrokeKind::Inside);
    if value <= 0.0 {
        return;
    }
    let path = rounded_path(inner, [radius; 4]);
    let first = path.iter().position(|q| q.x > inner.center().x).unwrap_or(0);
    let start = pos2(inner.center().x, inner.top());
    let mut points = vec![start];
    points.extend(path[first..].iter().chain(&path[..first]));
    points.push(start);
    let total: f32 = points.windows(2).map(|w| w[0].distance(w[1])).sum();
    let mut left = total * value.min(1.0);
    let mut out = vec![start];
    for w in points.windows(2) {
        let d = w[0].distance(w[1]);
        if d >= left {
            out.push(w[0] + (w[1] - w[0]) * (left / d.max(0.001)));
            break;
        }
        left -= d;
        out.push(w[1]);
    }
    let end = *out.last().unwrap_or(&start);
    p.line(out, PathStroke::new(thick, color));
    p.circle_filled(start, thick / 2.0, color);
    p.circle_filled(end, thick / 2.0, color);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn recorte_centrado() {
        let uv = crop_uv(vec2(90.0, 160.0), vec2(40.0, 40.0));
        assert!((uv.width() - 1.0).abs() < 1e-5 && (uv.height() - 0.5625).abs() < 1e-5);
        let uv = crop_uv(vec2(160.0, 90.0), vec2(40.0, 40.0));
        assert!((uv.width() - 0.5625).abs() < 1e-5 && (uv.height() - 1.0).abs() < 1e-5);
    }

    #[test]
    fn contorno_dentro_del_cuadro() {
        let r = Rect::from_min_size(pos2(3.0, 4.0), vec2(50.0, 20.0));
        assert!(rounded_path(r, [30.0, 0.0, 5.0, 5.0]).iter().all(|p| r.expand(0.01).contains(*p)));
    }
}
