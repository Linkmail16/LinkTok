use super::kit::{Canvas, italic, selectable};
use crate::app::AppCtx;
use crate::decode::Fit;
use crate::images::{Img, dm_bubble};
use crate::links::Found;
use crate::paint;
use crate::text::{Bold, Regular, Text};
use crate::theme::{argb, parse_hex, theme};
use egui::epaint::{Mesh, Vertex};
use egui::{Color32, Pos2, Rect, Shape, Stroke, TextureId, UiBuilder, Vec2, pos2, vec2};
use lk_dm::{BubbleStyle, Mention};

pub struct Bubble<'a> {
    pub text: &'a str,
    pub mine: bool,
    pub style: Option<&'static BubbleStyle>,
    pub max: f32,
    pub italic: bool,
    pub ghost: bool,
    pub mentions: &'a [Mention],
    pub links: &'a [Found],
}

#[derive(Default)]
pub struct BubbleOut {
    pub size: Vec2,
    pub double_clicked: bool,
    pub mention: Option<(String, String)>,
    pub link: Option<String>,
}

pub fn style_of(id: &str) -> Option<&'static BubbleStyle> {
    if id.is_empty() { None } else { lk_dm::bubble_styles().iter().find(|b| b.id == id) }
}

fn clean(s: &str) -> String {
    s.replace(['\u{2068}', '\u{2069}'], "")
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum Mark {
    Mention(usize),
    Link(usize),
}

fn pieces<'a>(text: &'a str, mentions: &[Mention], links: &[Found]) -> Vec<(&'a str, Option<Mark>)> {
    let mut marks: Vec<(usize, usize, Mark)> = mentions.iter().enumerate().map(|(i, m)| (m.start, m.end, Mark::Mention(i))).collect();
    let free = |l: &Found| !mentions.iter().any(|m| l.range.start < m.end && m.start < l.range.end);
    marks.extend(links.iter().enumerate().filter(|(_, l)| free(l)).map(|(i, l)| (l.range.start, l.range.end, Mark::Link(i))));
    marks.sort_by_key(|m| m.0);
    let (mut out, mut at) = (Vec::new(), 0);
    for (start, end, mark) in marks {
        let (a, b) = (start.max(at), end.min(text.len()));
        if let (true, Some(before), Some(tag)) = (a < b, text.get(at..a), text.get(a..b)) {
            out.extend([(before, None), (tag, Some(mark))]);
            at = b;
        }
    }
    out.push((text.get(at..).unwrap_or_default(), None));
    out.retain(|(s, _)| !s.is_empty());
    out
}

impl Bubble<'_> {
    pub fn show(&self, c: &mut Canvas, min: Pos2, cx: &AppCtx) -> BubbleOut {
        let t = theme();
        let ppp = c.p.pixels_per_point();
        let style = self.style.filter(|s| !self.ghost && s.flex.len() == 4 && s.pad.len() == 4);
        let skin = style.map(|s| cx.images.get(&dm_bubble(&s.image), Fit::Width((s.w * ppp).round() as u16)));
        let style = style.filter(|_| !matches!(skin, Some(Img::Failed)));
        let mirrored = crate::mirror::on();
        let flip = style.is_some_and(|s| self.mine == mirrored && !s.no_flip);
        let sides = |v: &[f32], turn: bool| if turn { [v[2], v[1], v[0], v[3]] } else { [v[0], v[1], v[2], v[3]] };
        let (flex, pad) = style.map_or(([0.0; 4], [14.0, 9.0, 14.0, 9.0]), |s| (sides(&s.flex, flip), sides(&s.pad, flip != mirrored)));
        let ready = match (&skin, style) {
            (Some(Img::Ready(r)), Some(s)) => Some((r.texture.id(), s)),
            _ => None,
        };
        let color = match ready {
            _ if self.ghost => t.text_mute,
            Some((_, s)) => parse_hex(&s.color).unwrap_or(Color32::BLACK),
            None if self.mine => Color32::WHITE,
            None => t.text,
        };
        let room = self.max - pad[0] - pad[2] + 0.5;
        let rich = (!self.mentions.is_empty() || !self.links.is_empty()).then(|| {
            let tag = if self.mine || ready.is_some() { color } else { t.cyan_text };
            let mut text = Text::new("").size(14.0).color(color).selectable().natural();
            for (s, mark) in pieces(self.text, self.mentions, self.links) {
                text = match mark {
                    None => text.push(clean(s)),
                    Some(Mark::Link(i)) => text.link_underlined(clean(s), format!("enlace:{i}"), tag),
                    Some(Mark::Mention(i)) if self.mentions[i].uid == "0" => text.push_styled(clean(s), color, Bold),
                    Some(Mark::Mention(i)) => text.link_styled(clean(s), i.to_string(), tag, Bold),
                };
            }
            text
        });
        let g = match &rich {
            Some(text) => text.layout(&c.p, room),
            None if self.italic => italic(&c.p, self.text, 14.0, Regular, color, room, usize::MAX),
            None => Text::new(clean(self.text)).size(14.0).color(color).natural().layout(&c.p, room),
        };
        let label = vec2(g.size().x.ceil().min(room), g.size().y.ceil());
        let size = vec2((label.x + pad[0] + pad[2]).max(flex[0] + flex[2] + 1.0), (label.y + pad[1] + pad[3]).max(flex[1] + flex[3] + 1.0));
        let mut out = BubbleOut { size, ..Default::default() };
        if !c.live {
            return out;
        }
        let rect = Rect::from_min_size(min, size);
        match ready {
            Some((texture, s)) => nine_slice(c, rect, texture, flex, vec2(s.w, s.h), flip),
            None => {
                let (fill, border) = match (self.ghost, self.mine) {
                    (true, _) => (Color32::TRANSPARENT, Stroke::new(1.0, t.border)),
                    (_, true) => (t.accent, Stroke::NONE),
                    _ => (t.surface_hi, Stroke::NONE),
                };
                paint::rect(&c.p, rect, 18.0, fill, border);
            }
        }
        let free = size - label - vec2(pad[0] + pad[2], pad[1] + pad[3]);
        let pos = min + vec2(pad[0], pad[1]) + free.max(Vec2::ZERO) / 2.0;
        let highlight = if self.mine || ready.is_some() { argb(0x66000000) } else { t.accent_at(0.5) };
        let id = c.id.with("texto");
        let Some(text) = rich else {
            out.double_clicked = selectable(c.ui, id, pos, g, color, highlight).double_clicked();
            return out;
        };
        let mut child = c.ui.new_child(UiBuilder::new().id_salt(id).max_rect(Rect::from_min_size(pos, label)));
        child.visuals_mut().selection.bg_fill = highlight;
        let r = text.show_in(&mut child, id, pos, room);
        out.double_clicked = r.response.double_clicked();
        let Some(key) = r.link else { return out };
        if let Some(i) = key.strip_prefix("enlace:") {
            out.link = i.parse().ok().and_then(|i: usize| self.links.get(i)).map(|l| l.url.clone());
        } else if let Some(m) = key.parse().ok().and_then(|i: usize| self.mentions.get(i)) {
            out.mention = Some((m.uid.clone(), clean(self.text.get(m.start..m.end).unwrap_or_default()).replace('@', "")));
        }
        out
    }
}

fn nine_slice(c: &Canvas, r: Rect, texture: TextureId, border: [f32; 4], image: Vec2, flip: bool) {
    let [left, top, right, bottom] = border;
    let right = right.min(image.x - left - 1.0).max(0.0);
    let bottom = bottom.min(image.y - top - 1.0).max(0.0);
    let ppp = c.p.pixels_per_point();
    let snap = |v: f32| (v * ppp).round() / ppp;
    let xs = [snap(r.left()), snap(r.left() + left), snap(r.right() - right), snap(r.right())];
    let ys = [snap(r.top()), snap(r.top() + top), snap(r.bottom() - bottom), snap(r.bottom())];
    let us = [0.0, left / image.x, 1.0 - right / image.x, 1.0].map(|u| if flip { 1.0 - u } else { u });
    let vs = [0.0, top / image.y, 1.0 - bottom / image.y, 1.0];
    let mut m = Mesh::with_texture(texture);
    for (y, v) in ys.iter().zip(vs) {
        for (x, u) in xs.iter().zip(us) {
            m.vertices.push(Vertex { pos: pos2(*x, *y), uv: pos2(u, v), color: Color32::WHITE });
        }
    }
    for row in 0..3u32 {
        for col in 0..3u32 {
            let i = row * 4 + col;
            m.indices.extend([i, i + 1, i + 4, i + 4, i + 1, i + 5]);
        }
    }
    c.p.add(Shape::mesh(m));
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn texto_partido_por_sus_etiquetas() {
        let m = |start, end, uid: &str| Mention { start, end, uid: uid.into() };
        let text = "😀 @Ana y @Luis";
        let all = [m(12, 17, "2"), m(5, 9, "1")];
        assert_eq!(
            pieces(text, &all, &[]),
            [("😀 ", None), ("@Ana", Some(Mark::Mention(1))), (" y ", None), ("@Luis", Some(Mark::Mention(0)))]
        );
        assert_eq!(pieces("hola", &[m(9, 20, "1"), m(3, 1, "1")], &[]), [("hola", None)]);
        assert_eq!(pieces("😀a", &[m(1, 4, "1")], &[]), [("😀a", None)]);
    }

    #[test]
    fn enlaces_y_etiquetas_sin_pisarse() {
        let link = |start, end| Found { range: start..end, url: "https://x".into() };
        let text = "@tiktok.com/a mira vm.tiktok.com/b";
        let m = [Mention { start: 0, end: 13, uid: "1".into() }];
        assert_eq!(
            pieces(text, &m, &[link(1, 13), link(19, 34)]),
            [("@tiktok.com/a", Some(Mark::Mention(0))), (" mira ", None), ("vm.tiktok.com/b", Some(Mark::Link(1))),]
        );
    }
}
