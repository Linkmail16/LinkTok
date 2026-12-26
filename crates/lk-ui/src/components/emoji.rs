use super::{Popup, Side, touch_as};
use crate::text::{self, Regular};
use crate::theme::theme;
use egui::{Align2, Color32, Rect, ScrollArea, Sense, pos2, vec2};

pub const GROUPS: [&str; 5] = [
    "😀 😃 😄 😁 😆 😅 😂 🤣 🥲 😊 😇 🙂 😉 😌 😍 🥰 😘 😋 😛 😜 🤪 😝 🤑 🤗 🤭 🤫 🤔 🫡 🤐 🤨 😐 😑 😶 😏 😒 🙄 😬 🤥 😔 😪 😴 😷 🤒 🤕 🤢 🤮 🥵 🥶 🥴 😵 🤯 🤠 🥳 😎 🤓 🧐 😕 😟 🙁 😮 😯 😲 😳 🥺 🥹 😨 😰 😥 😢 😭 😱 😖 😣 😞 😓 😩 😫 🥱 😤 😡 😠 🤬 😈 👿 💀 💩 🤡 👻 👽 🤖",
    "👍 👎 👊 ✊ 🤞 ✌️ 🤟 🤘 👌 🤌 🤏 👈 👉 👆 👇 ☝️ ✋ 👋 🤙 💪 🙏 👏 🙌 🫶 🤝 ✍️ 💅 👀 👁️ 👄 🧠 🫂 🙋 🤦 🤷 🙆 🙅 💃 🕺 🏃",
    "❤️ 🧡 💛 💚 💙 💜 🖤 🤍 🤎 💔 ❤️‍🔥 ❤️‍🩹 💕 💞 💓 💗 💖 💘 💝 💋 💯 💢 💥 💫 💦 💤 🔥 ✨ ⭐ 🌟 ⚡ 🎉 🎊 🎁 🎶 🎵 ✅ ❌ ❓ ❗ ⚠️ 🚩",
    "🐶 🐱 🐭 🐹 🐰 🦊 🐻 🐼 🐨 🐯 🦁 🐮 🐷 🐸 🐵 🙈 🙉 🙊 🐔 🐧 🐦 🦆 🦉 🐺 🐴 🦄 🐝 🦋 🐢 🐍 🐙 🐬 🐳 🦈 🌸 🌹 🌻 🌷 🍀 🍁 🌵 🌴 🌈 ☀️ 🌙 ☁️ ❄️ 🌊",
    "🍎 🍌 🍉 🍇 🍓 🍒 🍑 🥑 🌽 🍞 🧀 🍔 🍟 🍕 🌭 🌮 🌯 🍣 🍜 🍩 🍪 🎂 🍫 🍿 🍺 🍻 🥂 🍷 ☕ 🧃 ⚽ 🏀 🏈 🎮 🎧 🎤 🎬 📸 📱 💻 🚗 ✈️ 🚀 🏆 🥇 👑 💎 💰 💸 🎄 🎅 🎃",
];
const TABS: [&str; 5] = ["😀", "👍", "❤️", "🐶", "🍔"];

#[derive(Default)]
pub struct EmojiPicker {
    popup: Popup,
    current: usize,
}

impl EmojiPicker {
    pub fn is_open(&self) -> bool {
        self.popup.is_open()
    }

    pub fn toggle(&mut self, ctx: &egui::Context) {
        self.popup.toggle(ctx);
    }

    pub fn close(&mut self) {
        self.popup.close();
    }

    pub fn show(&mut self, ctx: &egui::Context, anchor: Rect, side: Side) -> Option<&'static str> {
        let t = theme();
        let mut picked = None;
        let current = &mut self.current;
        self.popup.width(300.0).style(0.0, 14.0);
        self.popup.show(ctx, anchor, side, |ui| {
            let (rect, _) = ui.allocate_exact_size(vec2(300.0, 270.0), Sense::hover());
            let grid = Rect::from_min_max(rect.min + vec2(10.0, 8.0), pos2(rect.right() - 6.0, rect.bottom() - 45.0));
            super::at(ui, grid, |ui| {
                ScrollArea::vertical().id_salt(("emojis", *current)).auto_shrink(false).show_viewport(ui, |ui, view| {
                    let origin = ui.max_rect().min;
                    let count = GROUPS[*current].split(' ').count();
                    ui.allocate_rect(Rect::from_min_size(origin, vec2(280.0, count.div_ceil(7) as f32 * 40.0)), Sense::hover());
                    for (i, e) in GROUPS[*current].split(' ').enumerate() {
                        let at = vec2((i % 7) as f32 * 40.0, (i / 7) as f32 * 40.0);
                        if at.y + 40.0 < view.top() || at.y > view.bottom() {
                            continue;
                        }
                        let cell = Rect::from_min_size(origin + at, vec2(38.0, 38.0));
                        let r = touch_as(ui, cell, i);
                        if r.hovered() {
                            ui.painter().rect_filled(cell, 8.0, t.surface_hover);
                        }
                        text::draw(ui.painter(), cell.center(), Align2::CENTER_CENTER, e, text::font(22.0, Regular), t.text);
                        if r.clicked() {
                            picked = Some(e);
                        }
                    }
                })
            });
            let line = rect.bottom() - 45.0;
            ui.painter().hline(rect.x_range(), line + 0.5, egui::Stroke::new(1.0, t.border));
            let left = rect.center().x - (5.0 * 40.0 + 4.0 * 8.0) / 2.0;
            for (i, tab) in TABS.iter().enumerate() {
                let cell = Rect::from_min_size(pos2(left + i as f32 * 48.0, line + 5.0), vec2(40.0, 36.0));
                let r = touch_as(ui, cell, ("tema", i));
                let fill = if i == *current {
                    t.surface_hi
                } else if r.hovered() {
                    t.surface_hover
                } else {
                    Color32::TRANSPARENT
                };
                ui.painter().rect_filled(cell, 8.0, fill);
                let mut p = ui.painter().clone();
                p.multiply_opacity(if i == *current { 1.0 } else { 0.6 });
                text::draw(&p, cell.center(), Align2::CENTER_CENTER, tab, text::font(18.0, Regular), t.text);
                if r.clicked() {
                    *current = i;
                }
            }
        });
        picked
    }
}
