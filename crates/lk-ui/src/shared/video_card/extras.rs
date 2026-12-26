use super::stage::RADIUS;
use super::{CardAction, VideoCard};
use crate::app::{AppCtx, Go};
use crate::components::{LkButton, touch};
use crate::icons::Icon;
use crate::text::{self, Bold, SemiBold, Text};
use crate::theme::{argb, rgb, theme};
use egui::{Align, Align2, Color32, Galley, Id, Rect, Sense, Stroke, Ui, UiBuilder, Widget, pos2, vec2};
use lk_lang::tr;
use lk_model::{Item, Label, LabelKind, Mask};
use std::sync::Arc;

const WHITE: Color32 = Color32::WHITE;

fn notice_text(n: &Label) -> String {
    let own = |text: &'static str| if n.text.is_empty() { text.into() } else { n.text.clone() };
    match (n.kind, n.key.as_str()) {
        (LabelKind::AiCreator, _) => own(tr!("El creador lo etiquetó como «Generado por IA»")),
        (LabelKind::Ai, _) => own(tr!("Incluye contenido generado por IA")),
        (LabelKind::Paid, _) if n.user.is_empty() => tr!("Colaboración de pago").into(),
        (LabelKind::Paid, _) => tr!("Colaboración de pago @%1", n.user),
        (LabelKind::Promo, _) => tr!("Contenido promocional").into(),
        (_, "potentially_dangerous_action") => tr!("Participar en esta actividad puede causarte daños a ti o a otras personas.").into(),
        (_, "potentially_dangerous_action_professional") => {
            tr!("Profesionales realizaron o supervisaron lo que se ve en este video. No lo intentes.").into()
        }
        (_, "aweme_risk_info_x_sport") => tr!("Lo que se ve en este video lo hacen profesionales cualificados.").into(),
        _ => n.text.clone(),
    }
}

pub(super) struct Notice<'a> {
    label: &'a Label,
    galley: Arc<Galley>,
    width: f32,
}

impl<'a> Notice<'a> {
    pub fn new(p: &egui::Painter, label: &'a Label, width: f32) -> Self {
        let warns = label.kind == LabelKind::Warn;
        let sides = if warns { 30.0 } else { 10.0 } + if Self::opens(label) { 26.0 } else { 10.0 };
        let t = Text::new(notice_text(label)).size(12.0).weight(SemiBold).color(WHITE).lines(if warns { 3 } else { 1 });
        let galley = t.layout(p, width - sides);
        let width = if galley.rows.len() > 1 || galley.elided { width } else { galley.size().x + sides };
        Self { label, galley, width }
    }

    fn opens(l: &Label) -> bool {
        !l.user.is_empty() || !l.url.is_empty()
    }

    pub fn height(&self) -> f32 {
        self.galley.size().y + 10.0
    }

    pub fn show(self, ui: &Ui, min: egui::Pos2, id: Id, cx: &mut AppCtx) {
        let (warns, opens) = (self.label.kind == LabelKind::Warn, Self::opens(self.label));
        let left = if warns { 30.0 } else { 10.0 };
        let r = Rect::from_min_size(min, vec2(self.width, self.height()));
        let m = opens.then(|| touch(ui, r, id));
        let p = ui.painter();
        p.rect_filled(r, 6.0, argb(if m.as_ref().is_some_and(|m| m.hovered()) { 0xbf262626 } else { 0x8c262626 }));
        if warns {
            Icon::new("alert").size(14.0).stroke(2.2).color(WHITE).paint(p, r.min + vec2(16.0, 13.0));
        }
        text::put(p, r.min + vec2(left, 5.0), Align2::LEFT_TOP, self.galley);
        if opens {
            Icon::new("chevron-right").size(13.0).stroke(2.4).color(WHITE).paint(p, pos2(r.right() - 14.5, r.center().y));
        }
        if m.is_some_and(|m| m.clicked()) {
            if self.label.user.is_empty() {
                lk_desktop::shell::open_url(&self.label.url);
            } else {
                cx.go(Go::profile(&self.label.user, "", ""));
            }
        }
    }
}

pub(in crate::shared) fn search_hint(ui: &Ui, r: Rect, id: Id, word: &str, over_video: bool, cx: &mut AppCtx) {
    let t = theme();
    let m = touch(ui, r, id);
    let p = ui.painter();
    let fill = match (over_video, m.hovered()) {
        (true, hot) => argb(if hot { 0xa6262626 } else { 0x73262626 }),
        (_, true) => t.surface_hi,
        _ => Color32::TRANSPARENT,
    };
    p.rect_filled(r, if over_video { 8.0 } else { 0.0 }, fill);
    let [glass, arrow, color] = if over_video { [WHITE; 3] } else { [t.text_dim, t.text_mute, t.cyan_text] };
    let (a, b) = if over_video { (10.0, 8.0) } else { (16.0, 14.0) };
    let y = r.center().y;
    Icon::new("search").size(15.0).stroke(2.4).color(glass).paint(p, pos2(r.left() + a + 7.5, y));
    let label = if over_video { tr!("Búsqueda · %1", word) } else { tr!("Buscar: %1", word) };
    let x = r.left() + a + 23.0;
    text::elide(p, pos2(x, y), Align2::LEFT_CENTER, &label, text::font(13.0, SemiBold), color, r.right() - b - 21.0 - x);
    Icon::new("chevron-right").size(15.0).stroke(2.4).color(arrow).paint(p, pos2(r.right() - b - 7.5, y));
    if m.clicked() {
        cx.go(Go::Search(word.into()));
    }
}

impl VideoCard {
    pub(super) fn covered(&self, item: &Item, cx: &AppCtx) -> bool {
        let own = || !item.author.uid.is_empty() && cx.me.as_ref().is_some_and(|m| m.uid == item.author.uid);
        match item.video.mask {
            None => false,
            Some(m) => !cx.state.uncovered.contains(&self.id) && !(m == Mask::Flashing && own()),
        }
    }

    pub(super) fn cover(&mut self, ui: &mut Ui, stage: Rect, id: Id, item: &Item, cx: &mut AppCtx) -> Option<CardAction> {
        let flashing = item.video.mask == Some(Mask::Flashing);
        let p = ui.painter().clone();
        p.rect_filled(stage, RADIUS, rgb(0x161616));
        self.backdrop.paint_cover(&p, stage, RADIUS, &cx.images, &item.video.cover);
        p.rect_filled(stage, RADIUS, argb(0xa6000000));
        ui.interact(stage, id.with("tapa"), Sense::click_and_drag());

        let w = (stage.width() - 48.0).min(320.0);
        let (title, why) = if flashing {
            (
                tr!("Advertencia para personas fotosensibles"),
                tr!(
                    "Este video tiene destellos de luz que pueden provocar convulsiones en personas con sensibilidad visual. Si los omites, tampoco te saldrán los demás."
                ),
            )
        } else {
            (tr!("Contenido sensible"), tr!("Este video podría ser molesto para algunas personas."))
        };
        let (yes, no) = if flashing { (tr!("Ver video"), tr!("Omitir todos")) } else { (tr!("Ver de todos modos"), tr!("Omitir video")) };
        let title = Text::new(title).size(17.0).weight(Bold).color(WHITE).align(Align::Center).layout(&p, w);
        let why = Text::new(why).size(13.0).line_height(1.15).color(argb(0xd9ffffff)).align(Align::Center).layout(&p, w);
        let no = text::galley(&p, no, text::font(13.0, SemiBold), Color32::PLACEHOLDER, w, 1);
        let button = (text::width(&p, yes, text::font(14.0, SemiBold)) + 40.0).max(140.0);
        let (title_h, why_h) = (title.size().y, why.size().y);
        let x = stage.center().x;
        let mut y = stage.center().y - (40.0 + 12.0 + title_h + 12.0 + why_h + 12.0 + 4.0 + 12.0 + 44.0 + 12.0 + no.size().y) / 2.0;
        Icon::new(if flashing { "alert" } else { "eye-off" }).size(40.0).stroke(1.6).color(WHITE).paint(&p, pos2(x, y + 20.0));
        y += 52.0;
        p.galley(pos2(x, y), title, WHITE);
        y += title_h + 12.0;
        p.galley(pos2(x, y), why, WHITE);
        y += why_h + 28.0;
        let r = Rect::from_center_size(pos2(x, y + 22.0), vec2(button, 44.0));
        let mut child = ui.new_child(UiBuilder::new().scope_id(id.with("aceptar")).max_rect(r));
        if LkButton::new(yes).width(button).ui(&mut child).clicked() {
            cx.state.uncovered.insert(self.id.clone());
            ui.ctx().request_repaint();
        }
        y += 56.0;
        let r = Align2::CENTER_TOP.anchor_size(pos2(x, y), no.size());
        let m = touch(ui, r.expand(8.0), id.with("omitir"));
        p.galley(r.min, no, if m.hovered() { WHITE } else { argb(0xd9ffffff) });
        if m.hovered() {
            p.hline(r.x_range(), r.bottom() - 2.0, Stroke::new(1.0, WHITE));
        }
        if !m.clicked() {
            return None;
        }
        if flashing {
            cx.settings.playback.skip_flashing = true;
            cx.settings.save();
        }
        Some(CardAction::Skipped)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use lk_model::{User, Video};

    #[test]
    fn el_texto_de_cada_aviso() {
        let n = |kind, user: &str, text: &str, key: &str| {
            notice_text(&Label { kind, user: user.into(), text: text.into(), key: key.into(), ..Default::default() })
        };
        assert_eq!(n(LabelKind::Paid, "marca", "", ""), "Colaboración de pago @marca");
        assert_eq!(n(LabelKind::Ai, "", "", ""), "Incluye contenido generado por IA");
        assert_eq!(n(LabelKind::AiCreator, "", "Hecho con X", ""), "Hecho con X");
        assert!(
            n(LabelKind::Warn, "", "performed by professionals", "potentially_dangerous_action_professional").starts_with("Profesionales")
        );
        assert_eq!(n(LabelKind::Warn, "", "Algo nuevo", "otra"), "Algo nuevo");
    }

    #[test]
    fn que_se_tapa() {
        let mut cx = AppCtx::offline(&egui::Context::default());
        let of = |mask| Item {
            id: "1".into(),
            author: User { uid: "7".into(), ..Default::default() },
            video: Video { mask, ..Default::default() },
            ..Default::default()
        };
        let covered = |mask, cx: &AppCtx| VideoCard::new(&of(mask)).covered(&of(mask), cx);
        assert!(!covered(None, &cx) && covered(Some(Mask::Sensitive), &cx) && covered(Some(Mask::Flashing), &cx));
        cx.me = Some(User { uid: "7".into(), ..Default::default() });
        assert!(covered(Some(Mask::Sensitive), &cx) && !covered(Some(Mask::Flashing), &cx));
        cx.state.uncovered.insert("1".into());
        assert!(!covered(Some(Mask::Sensitive), &cx));
    }
}
