use super::{Modal, at, field, touch_as, type_in};
use crate::app::AppCtx;
use crate::icons::Icon;
use crate::text::{self, Bold, Regular, SemiBold};
use crate::theme::theme;
use egui::{Align2, Id, Rect, ScrollArea, Sense, Ui, pos2, vec2};
use lk_lang::tr;

#[derive(Default)]
pub struct LanguagePicker {
    open: bool,
    find: String,
    focus: bool,
    turn: u64,
}

type Line = (&'static str, &'static str, &'static str);

fn plain(s: &str) -> String {
    let fold = |c: char| match c {
        'á' | 'à' | 'â' | 'ã' | 'ä' | 'å' | 'ă' | 'ą' => 'a',
        'ç' | 'č' | 'ć' => 'c',
        'é' | 'è' | 'ê' | 'ë' | 'ě' | 'ę' | 'ế' | 'ệ' => 'e',
        'í' | 'ì' | 'î' | 'ï' => 'i',
        'ñ' | 'ń' => 'n',
        'ó' | 'ò' | 'ô' | 'õ' | 'ö' => 'o',
        'š' | 'ş' | 'ș' => 's',
        'ú' | 'ù' | 'û' | 'ü' => 'u',
        'ά' => 'α',
        'έ' => 'ε',
        'ή' => 'η',
        c => c,
    };
    s.to_lowercase().chars().filter(|c| !('\u{300}'..='\u{36f}').contains(c)).map(fold).collect()
}

fn shown(query: &str) -> Vec<Line> {
    let q = plain(query.trim());
    let all = lk_lang::ALL.iter().map(|i| (i.code, i.name, i.english));
    if q.is_empty() {
        return std::iter::once(("auto", tr!("Automático"), lk_lang::system_name())).chain(all).collect();
    }
    all.filter(|l| plain(l.1).contains(&q) || plain(l.2).contains(&q) || l.0.to_lowercase() == q).collect()
}

impl LanguagePicker {
    pub fn open(&mut self) {
        *self = Self { open: true, find: String::new(), focus: true, turn: super::turn() };
    }

    pub fn is_open(&self) -> bool {
        self.open
    }

    pub fn show(&mut self, ctx: &egui::Context, cx: &mut AppCtx) {
        if !self.open {
            return;
        }
        let mut open = true;
        let mut picked = None;
        let height = (ctx.content_rect().height() - 60.0).min(620.0) - 32.0;
        Modal::new("idioma").width(400.0).style(16.0, 16.0).show(ctx, &mut open, |ui| picked = self.body(ui, height));
        if let Some(code) = picked {
            cx.set_language(code);
            open = false;
        }
        self.open = open;
    }

    fn body(&mut self, ui: &mut Ui, height: f32) -> Option<&'static str> {
        let t = theme();
        let (full, _) = ui.allocate_exact_size(vec2(ui.available_width(), height), Sense::hover());
        let p = ui.painter().clone();
        let title = text::draw(&p, full.min, Align2::LEFT_TOP, tr!("Idioma"), text::font(18.0, Bold), t.text);
        let bx = Rect::from_min_size(pos2(full.left(), title.bottom() + 12.0), vec2(full.width(), 40.0));
        p.rect_filled(bx, 20.0, t.surface_hi);
        Icon::new("search").size(16.0).color(t.text_mute).paint(&p, pos2(bx.left() + 22.0, bx.center().y));
        let inner = Rect::from_min_max(pos2(bx.left() + 40.0, bx.center().y - 9.0), pos2(bx.right() - 14.0, bx.center().y + 9.0));
        let r = type_in(ui, inner, field(&mut self.find, Id::unique("buscar idioma"), tr!("Buscar idioma"), 14.0));
        if std::mem::take(&mut self.focus) {
            r.request_focus();
        }
        let chosen = lk_lang::chosen();
        let mut picked = None;
        let area = Rect::from_min_max(pos2(full.left(), bx.bottom() + 10.0), full.max);
        at(ui, area, |ui| {
            ui.spacing_mut().item_spacing.y = 0.0;
            let lines = shown(&self.find);
            let mut area = ScrollArea::vertical().id_salt("idiomas").auto_shrink(false);
            if super::is_new(ui, "idiomas", (self.turn, &self.find)) {
                area = area.vertical_scroll_offset(0.0);
            }
            area.show_rows(ui, 50.0, lines.len(), |ui, range| {
                for (code, name, english) in &lines[range] {
                    let (row, _) = ui.allocate_exact_size(vec2(ui.available_width(), 50.0), Sense::hover());
                    let hit = touch_as(ui, row, code);
                    let on = chosen == *code;
                    if hit.hovered() {
                        ui.painter().rect_filled(row, 10.0, t.surface_hover);
                    }
                    let (x, w) = (row.left() + 12.0, row.width() - if on { 49.0 } else { 24.0 });
                    let (weight, color) = if on { (Bold, t.accent) } else { (SemiBold, t.text) };
                    text::elide(ui.painter(), pos2(x, row.center().y - 8.0), Align2::LEFT_CENTER, name, text::font(15.0, weight), color, w);
                    text::elide(
                        ui.painter(),
                        pos2(x, row.center().y + 10.0),
                        Align2::LEFT_CENTER,
                        english,
                        text::font(12.0, Regular),
                        t.text_mute,
                        w,
                    );
                    if on {
                        Icon::new("check").size(17.0).color(t.accent).paint(ui.painter(), pos2(row.right() - 20.5, row.center().y));
                    }
                    if hit.clicked() {
                        picked = Some(*code);
                    }
                }
            });
        });
        picked
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn se_busca_por_su_nombre_en_ingles_o_por_codigo() {
        let codes = |q: &str| shown(q).iter().map(|l| l.0).collect::<Vec<_>>();
        assert_eq!((codes("").len(), codes("")[0]), (38, "auto"));
        assert_eq!(codes("portugu"), ["pt-BR", "pt-PT"]);
        assert_eq!(codes("cestina"), ["cs"]);
        assert_eq!(codes("ESPANOL"), ["es"]);
        assert_eq!(codes("japan"), ["ja"]);
        assert_eq!(codes("日本"), ["ja"]);
        assert_eq!(codes("uk"), ["uk"]);
        assert!(codes("xyz").is_empty());
    }
}
