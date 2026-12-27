mod accounts;
pub mod anim;
pub mod app;
mod captcha_view;
pub mod clients;
pub mod components;
mod credits;
pub mod decode;
pub mod desktop;
pub mod dev;
mod hub;
pub mod icons;
mod icons_data;
pub mod images;
pub mod links;
mod logo;
pub mod mirror;
mod moved;
pub mod pages;
pub mod paint;
pub mod player;
mod quick_open;
pub mod settings;
pub mod shared;
pub mod shell;
mod sidebar;
pub mod state;
mod tab_strip;
pub mod text;
pub mod theme;
pub mod updates;

pub fn install(ctx: &egui::Context) {
    text::install(ctx);
    theme::apply(ctx, theme::theme());
    mirror::install(ctx);
    ctx.options_mut(|o| {
        o.zoom_with_keyboard = false;
        o.max_passes = std::num::NonZeroUsize::new(2).unwrap();
    });
}
