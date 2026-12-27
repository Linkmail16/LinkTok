use super::super::explore::kit::place;
use crate::app::{AppCtx, Go};
use crate::clients::Event;
use crate::components::{Popup, Side, Spinner, touch_as};
use crate::icons::Icon;
use crate::images::Img;
use crate::paint;
use crate::shared::{Share, SharePopup, entry};
use crate::theme::theme;
use egui::{Color32, Context, Pos2, Rect, Ui, Vec2, pos2, vec2};
use lk_dm::Sticker;
use lk_lang::tr;
use lk_model::ProfileSticker;

const GAP: f32 = 10.0;

#[derive(Default)]
pub(super) struct Stickers {
    sec_uid: String,
    pub list: Vec<ProfileSticker>,
    pub loading: bool,
    pub started: bool,
    pub error: String,
    cursor: String,
    menu: Popup,
    picked: Option<usize>,
    share: SharePopup,
}

fn to_send(s: &ProfileSticker) -> Sticker {
    let set = "0".into();
    Sticker {
        id: s.id.clone(),
        kind: s.kind,
        creator: s.creator.clone(),
        set,
        uri: s.uri.clone(),
        w: s.w,
        h: s.h,
        url: s.url.clone(),
        ..Default::default()
    }
}

impl Stickers {
    pub fn load(&mut self, sec_uid: &str, cx: &AppCtx) {
        if sec_uid.is_empty() || self.started && self.error.is_empty() {
            return;
        }
        self.started = true;
        self.sec_uid = sec_uid.into();
        self.error.clear();
        self.cursor = "0".into();
        self.list.clear();
        self.picked = None;
        self.next(cx);
    }

    fn next(&mut self, cx: &AppCtx) {
        if !self.loading {
            self.loading = true;
            cx.clients.api.fetch_profile_stickers(&self.sec_uid, &self.cursor);
        }
    }

    pub fn event(&mut self, e: &Event, cx: &mut AppCtx) {
        self.share.event(e, cx);
        let Event::Api(lk_api::Event::ProfileStickersReceived { sec_uid, stickers, cursor, more, error }) = e else { return };
        if *sec_uid != self.sec_uid || !self.loading {
            return;
        }
        self.loading = false;
        self.error.clone_from(error);
        self.list.extend(stickers.iter().cloned());
        self.cursor.clone_from(cursor);
        if *more && !stickers.is_empty() && self.list.len() < 60 {
            self.next(cx);
        }
    }

    pub fn show(&mut self, ui: &mut Ui, corner: Pos2, width: f32, cx: &mut AppCtx) -> f32 {
        let columns = ((width / 170.0).floor() as usize).max(3);
        let cell = ((width - (columns - 1) as f32 * GAP) / columns as f32).floor();
        for i in 0..self.list.len() {
            let at = corner + vec2((i % columns) as f32, (i / columns) as f32) * (cell + GAP);
            let rect = Rect::from_min_size(at, Vec2::splat(cell));
            if ui.is_rect_visible(rect) {
                place(ui, ("sticker", i), rect, |ui| self.one(ui, i, rect, cx));
            }
        }
        let rows = self.list.len().div_ceil(columns) as f32;
        let mut height = (rows * (cell + GAP) - GAP).max(0.0);
        if self.loading && !self.list.is_empty() {
            Spinner::new().size(24.0).paint(ui.painter(), corner + vec2(width / 2.0, height + 60.0 - 28.0));
            height += 60.0;
        }
        height
    }

    fn one(&mut self, ui: &mut Ui, i: usize, rect: Rect, cx: &mut AppCtx) {
        let t = theme();
        let s = &self.list[i];
        let p = ui.painter().clone();
        let r = touch_as(ui, rect, "sticker");
        r.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, tr!("Stickers")));
        p.rect_filled(rect, 12.0, if r.hovered() { t.surface_hover } else { t.surface });
        let room = rect.shrink(6.0);
        match cx.images.cover(&s.url, room.size()) {
            Img::Ready(img) => {
                let k = (room.width() / img.natural.x).min(room.height() / img.natural.y);
                let at = Rect::from_center_size(room.center(), img.natural * k);
                paint::image(&p, at, 0.0, img.texture.id(), img.texture.size_vec2(), Color32::WHITE);
            }
            Img::Loading => Spinner::new().size(22.0).paint(&p, rect.center()),
            Img::Failed => {}
        }

        let c = pos2(rect.right() - 21.0, rect.top() + 21.0);
        let star = touch_as(ui, Rect::from_center_size(c, Vec2::splat(26.0)), "estrella");
        p.circle_filled(c, 13.0, if star.hovered() { t.surface_hover } else { t.surface_hi });
        let favorite = cx.clients.dm.is_favorite_sticker(&s.id);
        Icon::new("star").size(14.0).color(if favorite { t.gold } else { t.text_dim }).paint(&p, c);
        if star.clicked() {
            cx.clients.dm.toggle_favorite_sticker(&to_send(s));
        } else if r.clicked() {
            self.pick(i, r.interact_pointer_pos().unwrap_or(rect.center()), ui.ctx());
        }
    }

    pub fn pick(&mut self, i: usize, at: Pos2, ctx: &Context) {
        if i < self.list.len() {
            self.picked = Some(i);
            self.menu.open_at(ctx, at);
        }
    }

    pub fn popups(&mut self, ctx: &Context, cx: &mut AppCtx) {
        if let Some(s) = self.picked.and_then(|i| self.list.get(i)) {
            self.menu.width(260.0).style(8.0, 14.0);
            let video = !s.video_id.is_empty();
            let picked = self.menu.show(ctx, Rect::NOTHING, Side::Point, |ui| {
                let send = entry(ui, "send", tr!("Enviar a amigos"), true).1;
                (send, video && entry(ui, "play", tr!("Ver el video original"), true).1)
            });
            match picked {
                Some((true, _)) => {
                    self.menu.close();
                    self.share.open(tr!("Enviar sticker"), "", Share::Sticker(Box::new(to_send(s))), cx);
                }
                Some((_, true)) => {
                    self.menu.close();
                    cx.go(Go::Video { id: s.video_id.clone(), username: String::new(), comment: String::new() });
                }
                _ => {}
            }
        }
        self.share.show(ctx, cx);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn paginas_hasta_sesenta() {
        let ctx = egui::Context::default();
        let mut cx = AppCtx::offline(&ctx);
        let mut s = Stickers::default();
        s.load("a", &cx);
        let mut arrive = |s: &mut Stickers, sec_uid: &str, n: usize| {
            let stickers = vec![ProfileSticker::default(); n];
            s.event(
                &Event::Api(lk_api::Event::ProfileStickersReceived {
                    sec_uid: sec_uid.into(),
                    stickers,
                    cursor: "20".into(),
                    more: true,
                    error: String::new(),
                }),
                &mut cx,
            );
        };
        arrive(&mut s, "b", 5);
        assert!(s.list.is_empty() && s.loading);
        arrive(&mut s, "a", 40);
        assert!(s.loading && s.cursor == "20");
        arrive(&mut s, "a", 20);
        assert!(!s.loading && s.list.len() == 60);
    }
}
