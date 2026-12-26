use crate::app::AppCtx;
use crate::components::{Avatar, Spinner, touch_as};
use crate::icons::Icon;
use crate::images::Img;
use crate::paint;
use crate::player::{Input, Options, Player};
use crate::state::format_count;
use crate::text::{self, Bold, Regular, SemiBold};
use crate::theme::{argb, theme};
use egui::{Align2, Color32, Rect, Response, Sense, Stroke, Ui, pos2, vec2};
use lk_model::LiveRoom;
use std::time::Duration;

#[derive(Default)]
pub(crate) struct Peek {
    room: String,
    since: f64,
    frame: u64,
    player: Option<Player>,
}

const DELAY: f64 = 0.45;

pub(crate) fn live_card_height(width: f32) -> f32 {
    (width * 9.0 / 16.0).round() + 56.0
}

pub(crate) fn live_card(ui: &mut Ui, room: &LiveRoom, preview: bool, peek: &mut Peek, cx: &AppCtx) -> Response {
    let t = theme();
    let width = ui.available_width();
    let (area, _) = ui.allocate_exact_size(vec2(width, live_card_height(width)), Sense::hover());
    let r = touch_as(ui, area, "live");
    r.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, &room.title));
    if !ui.is_rect_visible(area) {
        return r;
    }
    let thumb = Rect::from_min_size(area.min, vec2(width, area.height() - 56.0));
    let p = ui.painter().clone();
    let cover = cx.images.cover(&room.cover, thumb.size());
    match &cover {
        Img::Ready(i) => paint::image(&p, thumb, 10.0, i.texture.id(), i.texture.size_vec2(), Color32::WHITE),
        _ => _ = p.rect_filled(thumb, 10.0, t.surface_hi),
    }
    if matches!(cover, Img::Loading) && !room.cover.is_empty() {
        Spinner::new().size(24.0).paint(&p, thumb.center());
    }

    let (now, frame) = (ui.ctx().time(), ui.ctx().cumulative_frame_nr());
    if r.hovered() && preview {
        if peek.room != room.id {
            *peek = Peek { room: room.id.clone(), since: now, frame, player: None };
        }
        peek.frame = frame;
        let left = DELAY - (now - peek.since);
        let stream = room.streams.get(room.preview_stream).or(room.streams.last());
        if left > 0.0 {
            ui.ctx().request_repaint_after(Duration::from_secs_f64(left));
        } else if let Some(s) = stream.filter(|s| s.key != "ao" && !s.url.is_empty()) {
            let player = peek.player.get_or_insert_with(|| {
                cx.media.player(Input::Live(s.url.clone()), Options { audio: false, volume: 0.0, ..Default::default() })
            });
            if let Some(f) = player.frame(ui.ctx()) {
                paint::image(&p, thumb, 10.0, f.texture, f.size, Color32::WHITE);
            }
        }
    } else if peek.room == room.id || frame > peek.frame + 1 && !peek.room.is_empty() {
        *peek = Peek::default();
    }
    let shade = Rect::from_min_size(thumb.min, vec2(width, 48.0));
    paint::gradient(&p, shade, [10.0, 10.0, 0.0, 0.0], argb(0x80000000), Color32::TRANSPARENT, false);
    if r.hovered() {
        paint::rect(&p, thumb, 10.0, Color32::TRANSPARENT, Stroke::new(1.0, argb(0x40ffffff)));
    }

    let live = text::galley(&p, "LIVE", text::font(11.0, Bold), Color32::WHITE, f32::INFINITY, 1);
    let tag = Rect::from_min_size(thumb.min + vec2(10.0, 10.0), vec2(live.size().x + 10.0, 20.0));
    p.rect_filled(tag, 3.0, t.like);
    text::put(&p, tag.center(), Align2::CENTER_CENTER, live);
    let count = format_count(room.viewers).replace('K', "k");
    let count = text::galley(&p, &count, text::font(11.0, SemiBold), Color32::WHITE, f32::INFINITY, 1);
    let views = Rect::from_min_size(tag.right_top(), vec2(count.size().x + 26.0, 20.0));
    p.rect_filled(views, 3.0, argb(0x99000000));
    Icon::new("user").size(11.0).stroke(2.6).color(Color32::WHITE).paint(&p, pos2(views.left() + 11.5, views.center().y));
    text::put(&p, pos2(views.left() + 20.0, views.center().y), Align2::LEFT_CENTER, count);

    let (y, o) = (thumb.bottom() + 10.0, &room.owner);
    Avatar::new(&o.avatar).size(32.0).paint(&p, pos2(area.left() + 16.0, y + 16.0), cx);
    let title = if room.title.is_empty() { &o.nickname } else { &room.title };
    text::elide(&p, pos2(area.left() + 42.0, y), Align2::LEFT_TOP, title, text::font(14.0, SemiBold), t.text, width - 42.0);
    text::elide(&p, pos2(area.left() + 42.0, y + 20.2), Align2::LEFT_TOP, &o.nickname, text::font(12.0, Regular), t.text_dim, width - 42.0);
    r
}
