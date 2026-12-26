use egui::Color32;
use lk_lang::key;
use std::cell::Cell;

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Look {
    pub id: &'static str,
    pub name: &'static str,
    pub bg: Color32,
    pub ink: Color32,
    pub accent: Color32,
}

pub const fn rgb(hex: u32) -> Color32 {
    Color32::from_rgb((hex >> 16) as u8, (hex >> 8) as u8, hex as u8)
}

pub fn argb(hex: u32) -> Color32 {
    Color32::from_rgba_unmultiplied((hex >> 16) as u8, (hex >> 8) as u8, hex as u8, (hex >> 24) as u8)
}

pub fn alpha(c: Color32, k: f32) -> Color32 {
    let [r, g, b, _] = c.to_srgba_unmultiplied();
    Color32::from_rgba_unmultiplied(r, g, b, (k.clamp(0.0, 1.0) * 255.0).round() as u8)
}

pub fn parse_hex(s: &str) -> Option<Color32> {
    let h = s.strip_prefix('#')?;
    (h.len() == 6).then(|| u32::from_str_radix(h, 16).ok().map(rgb)).flatten()
}

const fn look(id: &'static str, name: &'static str, bg: u32, ink: u32, accent: u32) -> Look {
    Look { id, name, bg: rgb(bg), ink: rgb(ink), accent: rgb(accent) }
}

pub const THEMES: [Look; 11] = [
    look("linktok", "LinkTok", 0x09090b, 0xf4f4f5, 0xfe2c55),
    look("negro", key!("Negro puro⟦tema⟧"), 0x000000, 0xf5f5f5, 0xfe2c55),
    look("grafito", key!("Grafito⟦tema⟧"), 0x17181b, 0xeceef1, 0xe5484d),
    look("noche", key!("Medianoche⟦tema⟧"), 0x0a0f1e, 0xe8eefc, 0x4f7cff),
    look("bosque", key!("Bosque⟦tema⟧"), 0x0a120e, 0xe9f5ee, 0x0e9f6e),
    look("uva", key!("Uva⟦tema⟧"), 0x120c1d, 0xf2ecfc, 0x8b5cf6),
    look("vino", key!("Vino⟦tema⟧"), 0x160a10, 0xfbecf1, 0xe11d62),
    look("cafe", key!("Café⟦tema⟧"), 0x15110d, 0xf6eee4, 0xc2700f),
    look("claro", key!("Claro⟦tema⟧"), 0xffffff, 0x161618, 0xfe2c55),
    look("papel", key!("Papel⟦tema⟧"), 0xf8f3e9, 0x2c2419, 0xb9480e),
    look("cielo", key!("Cielo⟦tema⟧"), 0xf1f6fd, 0x13233a, 0x2563eb),
];
pub const ACCENTS: [&str; 8] = ["#fe2c55", "#e5484d", "#c2700f", "#0e9f6e", "#0891b2", "#2f6fed", "#8b5cf6", "#d6359a"];

pub fn find(id: &str) -> Look {
    THEMES.iter().copied().find(|t| t.id == id).unwrap_or(THEMES[0])
}

impl Look {
    pub fn title(&self) -> &'static str {
        lk_lang::text(self.name)
    }

    pub fn is_light(&self) -> bool {
        let [r, g, b, _] = self.bg.to_array();
        (r.max(g).max(b) as u32 + r.min(g).min(b) as u32) > 255
    }

    pub fn between(&self, k: f32) -> Color32 {
        let m = |a: u8, b: u8| (a as f32 + (b as f32 - a as f32) * k).round() as u8;
        Color32::from_rgb(m(self.bg.r(), self.ink.r()), m(self.bg.g(), self.ink.g()), m(self.bg.b(), self.ink.b()))
    }
}

fn lighter(c: Color32, k: f32) -> Color32 {
    let (r, g, b) = (c.r() as f32, c.g() as f32, c.b() as f32);
    let (max, min) = (r.max(g).max(b), r.min(g).min(b));
    if max == 0.0 {
        return c;
    }
    let (mut s, mut v) = ((max - min) / max, max / 255.0 * k);
    let old_s = s;
    if v > 1.0 {
        s = (s - (v - 1.0)).max(0.0);
        v = 1.0;
    }
    let f = |x: f32| {
        let rel = if old_s > 0.0 { (1.0 - x / max) / old_s } else { 0.0 };
        (v * (1.0 - s * rel) * 255.0).round() as u8
    };
    Color32::from_rgb(f(r), f(g), f(b))
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Theme {
    pub look: Look,
    pub light: bool,
    pub bg: Color32,
    pub surface: Color32,
    pub surface_hi: Color32,
    pub surface_hover: Color32,
    pub border: Color32,
    pub border_soft: Color32,
    pub line: Color32,
    pub text: Color32,
    pub text_dim: Color32,
    pub text_mute: Color32,
    pub accent: Color32,
    pub accent_hover: Color32,
    pub selection: Color32,
    pub tint: Color32,
    pub tint_hi: Color32,
    pub link: Color32,
    pub link_hover: Color32,
    pub like: Color32,
    pub cyan: Color32,
    pub cyan_text: Color32,
    pub gold: Color32,
    pub on_media: Color32,
    pub on_media_dim: Color32,
    pub media_bg: Color32,
    pub glass: Color32,
    pub glass_hover: Color32,
    pub glass_dark: Color32,
}

impl Theme {
    pub fn new(look: Look, accent: Option<Color32>) -> Self {
        let light = look.is_light();
        let pick = |l: u32, d: u32| if light { l } else { d };
        let mix = |l: f32, d: f32| look.between(if light { l } else { d });
        let accent = accent.unwrap_or(look.accent);
        Self {
            look,
            light,
            bg: look.bg,
            surface: look.between(0.038),
            surface_hi: look.between(0.078),
            surface_hover: look.between(0.115),
            border: look.between(0.125),
            border_soft: look.between(0.08),
            line: mix(0.24, 0.21),
            text: look.ink,
            text_dim: mix(0.70, 0.65),
            text_mute: mix(0.62, 0.46),
            accent,
            accent_hover: lighter(accent, 1.1),
            selection: alpha(accent, 0.4),
            tint: argb(pick(0x0f000000, 0x14ffffff)),
            tint_hi: argb(pick(0x1a000000, 0x1fffffff)),
            link: rgb(pick(0x1767c9, 0x5aa9f5)),
            link_hover: rgb(pick(0x0d4f9e, 0x8cc4ff)),
            like: rgb(0xfe2c55),
            cyan: rgb(0x25f4ee),
            cyan_text: rgb(pick(0x0b7f94, 0x22e0ea)),
            gold: rgb(pick(0xd18f00, 0xfacc15)),
            on_media: rgb(0xf4f4f5),
            on_media_dim: rgb(0xb4b4bc),
            media_bg: if light { rgb(0x0b0b0e) } else { look.bg },
            glass: argb(0x24ffffff),
            glass_hover: argb(0x38ffffff),
            glass_dark: argb(0x73000000),
        }
    }

    pub fn between(&self, k: f32) -> Color32 {
        self.look.between(k)
    }

    pub fn accent_at(&self, k: f32) -> Color32 {
        alpha(self.accent, k)
    }
}

thread_local! {
    static CURRENT: Cell<Theme> = Cell::new(Theme::new(THEMES[0], None));
}

pub fn theme() -> Theme {
    CURRENT.with(Cell::get)
}

pub fn apply(ctx: &egui::Context, t: Theme) {
    CURRENT.with(|c| c.set(t));
    ctx.set_theme(if t.light { egui::Theme::Light } else { egui::Theme::Dark });
    ctx.all_styles_mut(|s| {
        style(s, &t);
    });
}

fn style(s: &mut egui::Style, t: &Theme) {
    use egui::Stroke;
    let v = &mut s.visuals;
    *v = if t.light { egui::Visuals::light() } else { egui::Visuals::dark() };
    v.override_text_color = Some(t.text);
    v.weak_text_color = Some(t.text_mute);
    v.hyperlink_color = t.link;
    v.panel_fill = t.bg;
    v.window_fill = t.surface;
    v.window_stroke = Stroke::new(1.0, t.border);
    v.window_shadow = egui::Shadow::NONE;
    v.popup_shadow = egui::Shadow::NONE;
    v.extreme_bg_color = t.surface;
    v.faint_bg_color = t.surface;
    v.selection.bg_fill = t.selection;
    v.selection.stroke = Stroke::new(1.0, t.text);
    v.text_cursor.stroke = Stroke::new(1.0, t.text);
    v.interact_cursor = None;
    v.text_options.color_transfer_function = egui::epaint::FontColorTransferFunction::Gamma(0.9);
    v.text_options.font_hinting = false;
    v.text_options.subpixel_binning = true;
    for (w, bg) in [
        (&mut v.widgets.noninteractive, t.surface),
        (&mut v.widgets.inactive, t.surface_hi),
        (&mut v.widgets.hovered, t.surface_hover),
        (&mut v.widgets.active, t.surface_hover),
        (&mut v.widgets.open, t.surface_hover),
    ] {
        w.bg_fill = bg;
        w.weak_bg_fill = bg;
        w.fg_stroke = Stroke::new(1.0, t.text);
        w.bg_stroke = Stroke::NONE;
    }
    let sc = &mut s.spacing.scroll;
    *sc = egui::style::ScrollStyle::floating();
    sc.bar_width = 6.0;
    sc.floating_width = 6.0;
    sc.handle_min_length = 24.0;
    sc.bar_inner_margin = 2.0;
    sc.bar_outer_margin = 2.0;
    sc.foreground_color = true;
    sc.dormant_background_opacity = 0.0;
    sc.active_background_opacity = 0.0;
    sc.interact_background_opacity = 0.0;
    sc.dormant_handle_opacity = 0.0;
    sc.active_handle_opacity = 0.3;
    sc.interact_handle_opacity = 0.5;
    sc.fade.strength = 0.0;
    sc.kinetic.rubber_band = false;
    s.spacing.item_spacing = egui::Vec2::ZERO;
    s.interaction.selectable_labels = false;
    s.interaction.tooltip_delay = 0.5;
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn mezclas_como_en_qml() {
        let t = Theme::new(find("linktok"), None);
        assert_eq!(t.surface, rgb(0x121214));
        assert!(!t.light && find("papel").is_light() && find("claro").is_light());
        assert_eq!(t.media_bg, t.bg);
        assert_eq!(Theme::new(find("cielo"), None).media_bg, rgb(0x0b0b0e));
        assert_eq!(find("no existe").id, "linktok");
        assert_eq!(parse_hex("#fe2c55"), Some(rgb(0xfe2c55)));
        assert_eq!(parse_hex(""), None);
    }

    #[test]
    fn aclarar_como_qt() {
        assert_eq!(lighter(rgb(0x808080), 1.1), rgb(0x8d8d8d));
        assert_eq!(lighter(rgb(0xff0000), 1.1).r(), 255);
        assert!(lighter(rgb(0xff0000), 1.1).g() > 20);
    }
}
