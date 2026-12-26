use crate::player::{Player, VideoFrame};
use egui::epaint::{Mesh, Vertex};
use egui::{Color32, Painter, Pos2, Rect, Shape, Vec2, pos2, vec2};

pub(crate) fn turned_size(size: Vec2, turn: u32) -> Vec2 {
    if turn % 180 == 0 { size } else { vec2(size.y, size.x) }
}

pub(crate) fn turned_rect(r: Rect, turn: u32) -> Rect {
    let (x, y, w, h) = (r.left(), r.top(), r.width(), r.height());
    let (at, size) = match turn {
        90 => (pos2(1.0 - y - h, x), vec2(h, w)),
        180 => (pos2(1.0 - x - w, 1.0 - y - h), vec2(w, h)),
        270 => (pos2(y, 1.0 - x - w), vec2(h, w)),
        _ => return r,
    };
    Rect::from_min_size(at, size)
}

fn corners(turn: u32) -> [Pos2; 4] {
    const ALL: [Pos2; 4] = [pos2(0.0, 0.0), pos2(1.0, 0.0), pos2(1.0, 1.0), pos2(0.0, 1.0)];
    let k = (turn / 90) as usize;
    std::array::from_fn(|i| ALL[(i + 4 - k % 4) % 4])
}

pub(crate) fn paint_turned(player: &Player, p: &Painter, rect: Rect, turn: u32) -> Option<(Rect, VideoFrame)> {
    let f = player.frame(p.ctx())?;
    let size = turned_size(f.size, turn);
    let r = Rect::from_center_size(rect.center(), size * (rect.width() / size.x).min(rect.height() / size.y));
    let mut m = Mesh::with_texture(f.texture);
    for (pos, uv) in [r.left_top(), r.right_top(), r.right_bottom(), r.left_bottom()].into_iter().zip(corners(turn)) {
        m.vertices.push(Vertex { pos, uv, color: Color32::WHITE });
    }
    m.indices.extend([0, 1, 2, 0, 2, 3]);
    p.add(Shape::mesh(m));
    Some((r, f))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn las_esquinas_y_los_sitios_giran_igual() {
        let near = |a: Pos2, b: Pos2| a.distance(b) < 1e-5;
        for turn in [0, 90, 180, 270] {
            let screen = [pos2(0.0, 0.0), pos2(1.0, 0.0), pos2(1.0, 1.0), pos2(0.0, 1.0)];
            for (at, uv) in screen.into_iter().zip(corners(turn)) {
                let small = Rect::from_two_pos(uv, uv + (pos2(0.5, 0.5) - uv) * 0.2);
                let r = turned_rect(small, turn);
                assert!(
                    [r.left_top(), r.right_top(), r.right_bottom(), r.left_bottom()].iter().any(|c| near(*c, at)),
                    "{turn}: {uv:?} → {r:?}"
                );
            }
        }
        assert!(near(turned_rect(Rect::from_min_size(pos2(0.0, 0.0), vec2(0.2, 0.1)), 90).right_top(), pos2(1.0, 0.0)));
        assert_eq!((turned_size(vec2(9.0, 16.0), 270), turned_size(vec2(9.0, 16.0), 180)), (vec2(16.0, 9.0), vec2(9.0, 16.0)));
    }
}
