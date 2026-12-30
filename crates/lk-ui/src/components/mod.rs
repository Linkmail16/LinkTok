mod avatar;
mod buttons;
mod cover_glow;
mod emoji;
mod input;
mod language;
mod list;
mod popup;
mod search_box;
mod spinner;
mod user_row;
mod video_thumb;

pub use avatar::{Avatar, story_ring};
pub use buttons::{ActionButton, FollowButton, IconButton, LkButton, Toggle, pop};
pub use cover_glow::CoverGlow;
pub use emoji::{EmojiPicker, GROUPS as EMOJI_GROUPS};
pub use input::{Attached, Candidate, CommentInput, LkInput, Media, MentionRange, Submitted, escaped, field, pastes_media, type_in};
pub use language::LanguagePicker;
pub use list::{Grid, List, is_new, scroll, turn};
pub use popup::{MenuItem, Modal, Popup, Side, menu};
pub(crate) use popup::{confirm_sheet, overlay, toast};
pub use search_box::SearchBox;
pub use spinner::{ProgressSpinner, Spinner};
pub use user_row::{UserRow, verified};
pub use video_thumb::VideoThumb;

use egui::{CursorIcon, Id, Rect, Response, Sense, Ui, UiBuilder};

pub fn at<R>(ui: &mut Ui, rect: Rect, add: impl FnOnce(&mut Ui) -> R) -> R {
    let mut child = ui.new_child(UiBuilder::new().max_rect(rect));
    add(&mut child)
}

pub fn touch(ui: &Ui, rect: Rect, id: Id) -> Response {
    ui.interact(rect, id, Sense::click()).on_hover_cursor(CursorIcon::PointingHand)
}

pub fn touch_as(ui: &Ui, rect: Rect, name: impl std::hash::Hash + std::fmt::Debug) -> Response {
    touch(ui, rect, ui.unique_id().with(name))
}
