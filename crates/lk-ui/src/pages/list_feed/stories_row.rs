use crate::anim::{self, Ease};
use crate::app::{AppCtx, Go};
use crate::components::{Avatar, Spinner, touch_as};
use crate::state::Story;
use crate::text::{self, Regular};
use crate::theme::theme;
use egui::{Align2, Color32, Rect, Sense, Ui, UiBuilder, pos2, vec2};
use lk_model::User;

const HEIGHT: f32 = 108.0;
const STEP: f32 = 86.0;

#[derive(Default)]
pub(super) struct StoriesRow {
    offset: f32,
}

fn people(cx: &AppCtx) -> Vec<User> {
    let of = |s: Story| cx.state.story_users.iter().filter(move |u| cx.state.story_of(&u.uid) == s).cloned();
    of(Story::New).chain(of(Story::Seen)).collect()
}

impl StoriesRow {
    pub fn show(&mut self, ui: &mut Ui, cx: &mut AppCtx) -> f32 {
        let list = people(cx);
        if list.is_empty() {
            return 0.0;
        }
        let t = theme();
        let full = ui.max_rect();
        let row = Rect::from_min_max(full.min + vec2(24.0, 14.0), pos2(full.right() - 70.0, full.top() + HEIGHT));
        let most = (list.len() as f32 * STEP - 14.0 - row.width()).max(0.0);
        ui.interact(row, ui.unique_id().with("historias"), Sense::hover());
        if ui.rect_contains_pointer(row) {
            let d = ui.input(|i| i.smooth_scroll_delta());
            self.offset -= if d.y != 0.0 { d.y } else { d.x };
        }
        self.offset = self.offset.clamp(0.0, most);
        let mut ui = ui.new_child(UiBuilder::new().id_salt("historias").max_rect(row));
        ui.set_clip_rect(row.intersect(ui.clip_rect()));
        let mut open = None;
        for (i, u) in list.iter().enumerate() {
            let cell = Rect::from_min_size(pos2(row.left() + i as f32 * STEP - self.offset, row.top()), vec2(72.0, 92.0));
            if !cell.intersects(row) {
                continue;
            }
            let r = touch_as(&ui, cell, i);
            let k = anim::value(ui.ctx(), r.id.with("k"), if r.hovered() { 1.05 } else { 1.0 }, 110, Ease::Linear);
            let c = pos2(cell.center().x, cell.top() + 34.0);
            Avatar::new(&u.avatar).size(56.0 * k).story(&u.uid).ring(2.5 * k, 2.5 * k).paint(ui.painter(), c, cx);
            if cx.state.story_loading == u.uid {
                Spinner::new().size(26.0).color(Color32::WHITE).paint(ui.painter(), c);
            }
            let name = if u.nickname.is_empty() { &u.username } else { &u.nickname };
            text::elide(
                ui.painter(),
                pos2(cell.center().x, cell.top() + 71.0),
                Align2::CENTER_TOP,
                name,
                text::font(12.0, Regular),
                t.text_dim,
                72.0,
            );
            if r.clicked() {
                open = Some(i);
            }
        }
        if let Some(i) = open {
            Self::open(list, i, cx);
        }
        HEIGHT
    }

    fn open(list: Vec<User>, i: usize, cx: &mut AppCtx) {
        if cx.state.story_loading.is_empty() {
            cx.go(Go::Stories { uid: list[i].uid.clone(), username: list[i].username.clone(), from: list });
        }
    }

    pub fn open_first(cx: &mut AppCtx) -> Option<()> {
        let list = people(cx);
        (!list.is_empty()).then(|| Self::open(list, 0, cx))
    }
}
