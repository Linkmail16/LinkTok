use super::VideoCard;
use super::extras::{Notice, search_hint};
use super::translate::LINK;
use crate::app::{AppCtx, Go};
use crate::components::{Avatar, touch, verified};
use crate::icons::Icon;
use crate::images::Img;
use crate::text::{self, Bold, Regular, Text};
use crate::theme::argb;
use egui::{Align2, Color32, Id, Rect, Stroke, Ui, pos2, vec2};
use lk_model::Item;

const GAP: f32 = 6.0;

impl VideoCard {
    pub(super) fn info(&mut self, ui: &Ui, stage: Rect, id: Id, item: &Item, cx: &mut AppCtx) -> f32 {
        let p = ui.painter();
        let (left, width) = (stage.left() + 16.0, stage.width() - 32.0);
        let white = Color32::WHITE;
        let a = &item.author;

        let who = if a.username.is_empty() { a.nickname.clone() } else { format!("@{}", a.username) };
        let name = text::galley(p, &who, text::font(15.0, Bold), white, width - 24.0, 1);
        let nick = !a.nickname.is_empty() && !a.username.is_empty() && a.nickname != a.username;
        let nick = nick.then(|| text::galley(p, &a.nickname, text::font(12.0, Regular), argb(0xd9ffffff), width, 1));
        let desc = (!item.desc.is_empty())
            .then(|| Text::new(self.description(item, cx)).size(13.0).line_height(1.15).lines(3).color(white).layout(p, width));
        let notices: Vec<Notice> = item.video.notices.iter().map(|n| Notice::new(p, n, width)).collect();
        let search = self.bar_word(item).to_owned();
        let translate = self.translation_label(item, cx);

        let m = &item.music;
        let own = m.original && [&a.nickname, &a.username].contains(&&m.author);
        let cover =
            !own && !m.cover.is_empty() && !m.title.is_empty() && matches!(cx.images.cover(&m.cover, vec2(24.0, 24.0)), Img::Ready(_));
        let music = (!m.title.is_empty()).then(|| {
            let line = if m.author.is_empty() { m.title.clone() } else { format!("{} · {}", m.title, m.author) };
            text::galley(p, &line, text::font(12.0, Regular), Color32::PLACEHOLDER, width - 20.0 - if cover { 30.0 } else { 0.0 }, 1)
        });
        let music_h = music.as_ref().map_or(0.0, |g| if cover { 24.0 } else { g.size().y });

        let heights = [
            Some(name.size().y),
            nick.as_ref().map(|g| g.size().y),
            desc.as_ref().map(|g| g.size().y),
            translate.map(|_| LINK),
            (!notices.is_empty()).then(|| notices.iter().map(|n| n.height() + GAP).sum::<f32>() - GAP),
            music.as_ref().map(|_| music_h),
            (!search.is_empty()).then_some(34.0),
        ];
        let total = heights.iter().flatten().map(|h| h + GAP).sum::<f32>() - GAP;
        let top = stage.bottom() - 32.0 - total;
        let mut y = top;

        let r = text::put(p, pos2(left, y), Align2::LEFT_TOP, name);
        if a.verified {
            verified(p, pos2(r.right() + GAP + 7.5, r.center().y), 15.0);
        }
        if touch(ui, r, id.with("autor")).clicked() {
            cx.go(Go::user(a));
        }
        y = r.bottom() + GAP;
        if let Some(g) = nick {
            y = text::put(p, pos2(left, y), Align2::LEFT_TOP, g).bottom() + GAP;
        }
        if let Some(g) = desc {
            let h = g.size().y;
            text::put(p, pos2(left, y - 1.0), Align2::LEFT_TOP, g);
            y += h + GAP;
        }
        if let Some(label) = translate {
            self.translation_link(ui, pos2(left, y), id, label, item, cx);
            y += LINK + GAP;
        }
        for (i, n) in notices.into_iter().enumerate() {
            let h = n.height();
            n.show(ui, pos2(left, y), id.with(("aviso", i)), cx);
            y += h + GAP;
        }
        if let Some(g) = music {
            let cy = y + music_h / 2.0;
            Icon::new("music").size(14.0).stroke(2.2).color(white).paint(p, pos2(left + 7.0, cy));
            let at = Align2::LEFT_CENTER.anchor_size(pos2(left + 20.0, cy), g.size());
            let mut open = false;
            let mut hot = false;
            if !m.id.is_empty() {
                let r = touch(ui, at, id.with("sonido"));
                (open, hot) = (r.clicked(), r.hovered());
            }
            let color = if hot { white } else { argb(0xe6ffffff) };
            p.galley(at.min - vec2(0.0, 0.01), g, color);
            if hot {
                p.hline(at.x_range(), at.bottom() - 2.0, Stroke::new(1.0, white));
            }
            if cover {
                let c = pos2(at.right() + GAP + 12.0, cy);
                Avatar::new(&m.cover).size(24.0).border(1.0, argb(0x66ffffff)).paint(p, c, cx);
                open |= !m.id.is_empty() && touch(ui, Rect::from_center_size(c, vec2(24.0, 24.0)), id.with("sonido-foto")).clicked();
            }
            if open {
                cx.go(Go::Music(m.clone()));
            }
            y += music_h + GAP;
        }
        if !search.is_empty() {
            search_hint(ui, Rect::from_min_size(pos2(left, y), vec2(width, 34.0)), id.with("busqueda"), &search, true, cx);
        }
        top
    }
}
