use super::{Avatar, EmojiPicker, IconButton, Popup, Side, Spinner, at, touch_as};
use crate::anim;
use crate::app::AppCtx;
use crate::icons::Icon;
use crate::images::Img;
use crate::text::{self, Regular, SemiBold};
use crate::theme::theme;
use egui::text::{CCursor, CCursorRange, CharIndex};
use egui::text_edit::TextEditState;
use egui::{Align2, Color32, Event, Frame, Id, Key, Margin, Modifiers, Rect, Response, Sense, Stroke, TextEdit, Ui, pos2, vec2};
use lk_lang::tr;

pub fn field<'a>(text: &'a mut String, id: Id, hint: &str, size: f32) -> TextEdit<'a> {
    let t = theme();
    let align = text::typing_align(text);
    TextEdit::singleline(text)
        .id(id)
        .align(egui::Align2([align, egui::Align::TOP]))
        .font(text::font(size, Regular))
        .text_color(t.text)
        .frame(Frame::NONE)
        .margin(Margin::ZERO)
        .hint_text(egui::RichText::new(hint).font(text::font(size, Regular)).color(t.text_mute))
}

pub fn type_in(ui: &mut Ui, rect: Rect, edit: TextEdit<'_>) -> Response {
    crate::mirror::island(ui, rect, |ui| at(ui, rect, |ui| ui.add(edit.desired_width(rect.width()))))
}

pub(super) fn set_cursor(ctx: &egui::Context, id: Id, at: usize) {
    let mut s = TextEditState::load(ctx, id).unwrap_or_default();
    s.cursor.set_char_range(Some(CCursorRange::one(CCursor::new(CharIndex(at)))));
    s.store(ctx, id);
}

pub(super) fn cursor(ctx: &egui::Context, id: Id) -> Option<usize> {
    Some(TextEditState::load(ctx, id)?.cursor.char_range()?.primary.index.0)
}

pub fn escaped(ui: &Ui, id: Id) -> bool {
    let key = id.with("tenía el foco");
    let now = ui.memory(|m| m.has_focus(id));
    let had = ui.data_mut(|d| std::mem::replace(d.get_temp_mut_or_default::<bool>(key), now));
    had && ui.input_mut(|i| i.consume_key(Modifiers::NONE, Key::Escape))
}

pub fn pastes_media(ui: &Ui, v_down: &mut bool) -> bool {
    let mut paste = false;
    ui.input_mut(|i| {
        let mut told = false;
        i.events.retain(|e| match e {
            Event::Paste(_) => {
                told = true;
                let media = lk_desktop::clipboard::has_media();
                paste |= media;
                !media
            }
            Event::PasteImage(_) => {
                (told, paste) = (true, true);
                false
            }
            _ => true,
        });
        *v_down |= told;
        for e in &i.events {
            if let Event::Key { key: Key::V, pressed, .. } = e {
                paste |= !*pressed && !*v_down;
                *v_down = *pressed;
            }
        }
    });
    paste
}

fn byte_at(text: &str, chars: usize) -> usize {
    text.char_indices().nth(chars).map_or(text.len(), |(b, _)| b)
}

#[must_use]
pub struct LkInput<'a> {
    text: &'a mut String,
    hint: &'a str,
    password: bool,
    width: Option<f32>,
    limit: usize,
    rows: usize,
    height: f32,
    enabled: bool,
}

impl<'a> LkInput<'a> {
    pub fn new(text: &'a mut String) -> Self {
        Self { text, hint: "", password: false, width: None, limit: usize::MAX, rows: 1, height: 46.0, enabled: true }
    }

    pub fn hint(mut self, hint: &'a str) -> Self {
        self.hint = hint;
        self
    }

    pub fn password(mut self) -> Self {
        self.password = true;
        self
    }

    pub fn width(mut self, w: f32) -> Self {
        self.width = Some(w);
        self
    }

    pub fn limit(mut self, n: usize) -> Self {
        self.limit = n;
        self
    }

    pub fn rows(mut self, n: usize) -> Self {
        self.rows = n;
        self
    }

    pub fn height(mut self, h: f32) -> Self {
        self.height = h;
        self
    }

    pub fn enabled(mut self, on: bool) -> Self {
        self.enabled = on;
        self
    }

    pub fn show(self, ui: &mut Ui) -> Response {
        let t = theme();
        let height = if self.rows > 1 { 28.0 + self.rows as f32 * 18.0 } else { self.height };
        let (rect, back) = ui.allocate_exact_size(vec2(self.width.unwrap_or(280.0), height), Sense::click());
        let id = back.id.with("texto");
        let focus = ui.memory(|m| m.has_focus(id));
        let border = if focus {
            t.accent
        } else if back.hovered() || back.contains_pointer() {
            t.line
        } else {
            t.border
        };
        let border = anim::color(ui.ctx(), id.with("b"), border, 150);
        let fill = anim::color(ui.ctx(), id.with("f"), if focus { t.surface_hi } else { t.surface }, 150);
        crate::paint::rect(ui.painter(), rect, 12.0, fill, Stroke::new(1.0, border));
        if back.clicked() {
            ui.memory_mut(|m| m.request_focus(id));
        }
        let inner = if self.rows > 1 {
            rect.shrink2(vec2(16.0, 13.0))
        } else {
            Rect::from_center_size(rect.center(), vec2(rect.width() - 32.0, 18.0))
        };
        crate::mirror::island(ui, inner, |ui| {
            at(ui, inner, |ui| {
                let mut e =
                    field(self.text, id, self.hint, 14.0).password(self.password).desired_width(inner.width()).interactive(self.enabled);
                if self.limit < usize::MAX {
                    e = e.char_limit(self.limit);
                }
                if self.rows > 1 {
                    egui::ScrollArea::vertical().id_salt(id).auto_shrink(false).show(ui, |ui| ui.add(e.desired_rows(self.rows))).inner
                } else {
                    ui.add(e)
                }
            })
        })
    }
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Candidate {
    pub id: String,
    pub nickname: String,
    pub username: String,
    pub avatar: String,
}

#[derive(Clone, Debug, PartialEq)]
pub struct MentionRange {
    pub id: String,
    pub start: usize,
    pub end: usize,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Attached {
    pub image: String,
    pub what: Media,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Media {
    Photo(std::path::PathBuf),
    Sticker(Box<lk_dm::Sticker>),
}

#[derive(Clone, Debug, PartialEq)]
pub enum Submitted {
    Text(String, Vec<MentionRange>),
    AskPhoto,
    AskSticker(Rect),
    Pasted,
    Cancelled,
}

#[derive(Default)]
pub struct CommentInput {
    pub text: String,
    pub attached: Option<Attached>,
    pub candidates: Vec<Candidate>,
    pub wants_candidates: bool,
    picked: Vec<(String, String)>,
    place: (Option<usize>, usize, bool),
    query: Option<(String, usize)>,
    emojis: EmojiPicker,
    pop: Popup,
    more: Popup,
    focus: bool,
    v_down: bool,
    id: Option<Id>,
}

const PREVIEW: f32 = 80.0;

impl CommentInput {
    pub fn with_text(text: &str) -> Self {
        Self { text: text.into(), ..Default::default() }
    }

    pub fn focus(&mut self) {
        self.focus = true;
    }

    pub fn clear(&mut self) {
        self.text.clear();
        self.attached = None;
        self.picked.clear();
        self.query = None;
    }

    pub fn height(&self) -> f32 {
        if self.attached.is_some() { 42.0 + PREVIEW } else { 42.0 }
    }

    pub fn menu_open(&self) -> bool {
        self.more.is_open()
    }

    pub fn close_menu(&mut self) {
        self.more.close();
    }

    fn update_query(&mut self, at: Option<usize>, focused: bool) {
        self.query = None;
        let Some(at) = at.filter(|_| focused) else { return };
        let before = &self.text[..byte_at(&self.text, at)];
        let word = before.rsplit(char::is_whitespace).next().unwrap_or("");
        if let Some(q) = word.strip_prefix('@').filter(|q| !q.contains('@')) {
            self.query = Some((q.to_owned(), at - q.chars().count() - 1));
            self.wants_candidates |= self.candidates.is_empty();
        }
    }

    fn matches(&self) -> Vec<Candidate> {
        let Some((q, _)) = &self.query else { return Vec::new() };
        let q = q.to_lowercase();
        let hit = |c: &&Candidate| q.is_empty() || c.nickname.to_lowercase().contains(&q) || c.username.to_lowercase().contains(&q);
        self.candidates.iter().filter(hit).take(6).cloned().collect()
    }

    fn pick(&mut self, c: &Candidate, cursor: usize) -> usize {
        let Some((_, start)) = self.query.take() else { return cursor };
        let name = if c.nickname.is_empty() { &c.username } else { &c.nickname };
        let put = format!("@{name} ");
        let (a, b) = (byte_at(&self.text, start), byte_at(&self.text, cursor));
        self.text.replace_range(a..b, &put);
        self.picked.push((c.id.clone(), name.clone()));
        start + put.chars().count()
    }

    fn ranges(&self, text: &str) -> Vec<MentionRange> {
        let (mut out, mut from) = (Vec::new(), 0);
        for (id, name) in &self.picked {
            let tag = format!("@{name}");
            let Some(at) = text[from..].find(&tag).map(|i| i + from).or_else(|| text.find(&tag)) else { continue };
            let start = text[..at].encode_utf16().count();
            out.push(MentionRange { id: id.clone(), start, end: start + tag.encode_utf16().count() });
            from = at + tag.len();
        }
        out
    }

    fn insert(&mut self, ctx: &egui::Context, id: Id, piece: &str) {
        let at = cursor(ctx, id).unwrap_or(usize::MAX).min(self.text.chars().count());
        self.text.insert_str(byte_at(&self.text, at), piece);
        set_cursor(ctx, id, at + piece.chars().count());
        self.focus = true;
    }

    fn preview(&mut self, ui: &mut Ui, at: egui::Pos2, busy: bool, cx: &AppCtx) {
        let Some(a) = &self.attached else { return };
        let t = theme();
        let r = Rect::from_min_size(at + vec2(4.0, 2.0), vec2(PREVIEW - 10.0, PREVIEW - 10.0));
        let p = ui.painter();
        p.rect_filled(r, 10.0, t.surface_hi);
        match cx.images.cover(&a.image, r.size()) {
            Img::Ready(i) => {
                let k = (r.width() / i.natural.x).min(r.height() / i.natural.y);
                let fit = Rect::from_center_size(r.center(), i.natural * k);
                crate::paint::image(p, fit, 8.0, i.texture.id(), i.texture.size_vec2(), Color32::WHITE);
            }
            Img::Loading => Spinner::new().size(18.0).paint(p, r.center()),
            Img::Failed => Icon::new("alert").size(18.0).color(t.text_mute).paint(p, r.center()),
        }
        if busy {
            return;
        }
        let c = r.right_top() + vec2(-2.0, 4.0);
        let x = touch_as(ui, Rect::from_center_size(c, vec2(24.0, 24.0)), "quitar lo puesto");
        ui.painter().circle_filled(c, 10.0, if x.hovered() { t.text } else { t.text_dim });
        Icon::new("x").size(11.0).stroke(2.6).color(t.surface).paint(ui.painter(), c);
        if x.clicked() {
            self.attached = None;
            self.focus = true;
        }
    }

    fn more_menu(&mut self, ui: &Ui, anchor: Rect) -> Option<Submitted> {
        let t = theme();
        let items = [("images", tr!("Foto")), ("sticker", tr!("Stickers"))];
        let font = text::font(14.0, Regular);
        let wide = items.iter().map(|i| text::width(ui.painter(), i.1, font.clone())).fold(0.0, f32::max).ceil();
        self.more.width((wide + 64.0).clamp(150.0, 260.0)).style(6.0, 14.0);
        let picked = self.more.show(ui.ctx(), anchor, Side::AboveRight, |ui| {
            let mut picked = None;
            for (i, (icon, label)) in items.iter().enumerate() {
                let (r, _) = ui.allocate_exact_size(vec2(ui.available_width(), 40.0), Sense::hover());
                let m = touch_as(ui, r, i);
                if m.hovered() {
                    ui.painter().rect_filled(r, 8.0, t.surface_hover);
                }
                Icon::new(icon).size(18.0).color(t.text).paint(ui.painter(), pos2(r.left() + 20.0, r.center().y));
                let at = pos2(r.left() + 40.0, r.center().y);
                text::elide(ui.painter(), at, Align2::LEFT_CENTER, label, font.clone(), t.text, r.width() - 48.0);
                if m.clicked() {
                    picked = Some(i);
                }
            }
            picked
        });
        let i = picked.flatten()?;
        self.more.close();
        Some(if i == 0 { Submitted::AskPhoto } else { Submitted::AskSticker(anchor) })
    }

    pub fn show(&mut self, ui: &mut Ui, cx: &AppCtx, hint: &str, reply: bool, busy: bool) -> Option<Submitted> {
        let t = theme();
        let (all, _) = ui.allocate_exact_size(vec2(ui.available_width(), self.height()), Sense::hover());
        let row = all.with_min_y(all.bottom() - 42.0);
        self.preview(ui, all.min, busy, cx);
        let id = *self.id.get_or_insert_with(|| ui.unique_id().with("comentario"));
        let mut out = None;
        let cy = row.center().y;
        let send_right = row.right() - if reply { 30.0 } else { 0.0 };
        let send = Rect::from_center_size(pos2(send_right - 16.0, cy), vec2(32.0, 32.0));
        let h = if reply { 38.0 } else { 42.0 };
        let bx = Rect::from_min_max(pos2(row.left(), cy - h / 2.0), pos2(send.left() - if reply { 6.0 } else { 8.0 }, cy + h / 2.0));
        let focused = ui.memory(|m| m.has_focus(id));
        let border = if reply && focused { t.text_mute } else { Color32::TRANSPARENT };
        crate::paint::rect(ui.painter(), bx, h / 2.0, t.surface_hi, Stroke::new(1.0, border));

        let matches = self.matches();
        let mut go = false;
        if focused && ui.input_mut(|i| i.consume_key(Modifiers::NONE, Key::Enter)) {
            match matches.first() {
                Some(c) => {
                    let to = self.pick(c, cursor(ui.ctx(), id).unwrap_or(0));
                    set_cursor(ui.ctx(), id, to);
                }
                None => go = true,
            }
        }
        if focused && pastes_media(ui, &mut self.v_down) && !busy {
            out = Some(Submitted::Pasted);
        }
        if escaped(ui, id) {
            if self.emojis.is_open() {
                self.emojis.close();
            } else if self.more.is_open() {
                self.more.close();
            } else if self.query.take().is_none() {
                out = Some(Submitted::Cancelled);
            }
            self.focus = true;
        }
        let at_button = bx.width() >= 200.0;
        let slots = if at_button { 3.0 } else { 2.0 };
        let inner = Rect::from_min_max(pos2(bx.left() + 16.0, cy - 9.0), pos2(bx.right() - 10.0 - 30.0 * slots, cy + 9.0));
        let r = type_in(ui, inner, field(&mut self.text, id, hint, 14.0).char_limit(150));
        if std::mem::take(&mut self.focus) {
            r.request_focus();
        }
        let place = (cursor(ui.ctx(), id), self.text.len(), r.has_focus());
        if place != self.place {
            self.place = place;
            self.update_query(place.0, place.2);
        }

        let slot = |n: f32| Rect::from_center_size(pos2(bx.right() - 6.0 - 30.0 * n + 15.0, cy), vec2(30.0, 32.0));
        if at_button {
            let a = touch_as(ui, slot(3.0), "arroba");
            text::draw(
                ui.painter(),
                slot(3.0).center() - vec2(0.0, 1.0),
                Align2::CENTER_CENTER,
                "@",
                text::font(20.0, SemiBold),
                if a.hovered() { t.text } else { t.text_dim },
            );
            if a.clicked() {
                let c = cursor(ui.ctx(), id).unwrap_or(self.text.chars().count());
                let spaced = c > 0 && self.text.chars().nth(c - 1) != Some(' ');
                self.insert(ui.ctx(), id, if spaced { " @" } else { "@" });
            }
        }
        let m = touch_as(ui, slot(2.0), "añadir");
        let color = if busy {
            t.text_mute
        } else if m.hovered() || self.more.is_open() {
            t.text
        } else {
            t.text_dim
        };
        Icon::new("plus").size(19.0).color(color).paint(ui.painter(), slot(2.0).center());
        if m.clicked() && !busy {
            self.more.toggle(ui.ctx());
        }
        out = self.more_menu(ui, slot(2.0)).or(out);
        let e = touch_as(ui, slot(1.0), "emojis");
        Icon::new("smile")
            .size(19.0)
            .color(if e.hovered() || self.emojis.is_open() { t.text } else { t.text_dim })
            .paint(ui.painter(), slot(1.0).center());
        if e.clicked() {
            self.emojis.toggle(ui.ctx());
        }
        if let Some(emoji) = self.emojis.show(ui.ctx(), slot(1.0), Side::AboveRight) {
            self.insert(ui.ctx(), id, emoji);
        }

        if self.query.is_some() && (!matches.is_empty() || self.candidates.is_empty()) {
            self.pop.open(ui.ctx());
        } else {
            self.pop.close();
        }
        let mut chosen = None;
        self.pop.sticky().width(bx.width().max(230.0));
        self.pop.show(ui.ctx(), bx, Side::Above, |ui| {
            let w = ui.available_width();
            if matches.is_empty() {
                let (r, _) = ui.allocate_exact_size(vec2(w, 40.0), Sense::hover());
                Spinner::new().size(18.0).paint(ui.painter(), r.center());
            }
            for (i, c) in matches.iter().enumerate() {
                let (r, _) = ui.allocate_exact_size(vec2(w, 44.0), Sense::hover());
                let m = touch_as(ui, r, i);
                if i == 0 || m.hovered() {
                    ui.painter().rect_filled(r, 8.0, t.surface_hi);
                }
                Avatar::new(&c.avatar).size(30.0).paint(ui.painter(), pos2(r.left() + 23.0, r.center().y), cx);
                let name = if c.nickname.is_empty() { &c.username } else { &c.nickname };
                let (x, w) = (r.left() + 48.0, r.width() - 56.0);
                let up = if c.username.is_empty() { 0.0 } else { 7.0 };
                text::elide(ui.painter(), pos2(x, r.center().y - up), Align2::LEFT_CENTER, name, text::font(13.0, SemiBold), t.text, w);
                if up > 0.0 {
                    text::elide(
                        ui.painter(),
                        pos2(x, r.center().y + 8.5),
                        Align2::LEFT_CENTER,
                        &format!("@{}", c.username),
                        text::font(11.0, Regular),
                        t.text_mute,
                        w,
                    );
                }
                if m.clicked() {
                    chosen = Some(c.clone());
                }
            }
        });
        if let Some(c) = chosen {
            let to = self.pick(&c, cursor(ui.ctx(), id).unwrap_or(0));
            set_cursor(ui.ctx(), id, to);
            self.focus = true;
        }

        let ready = (!self.text.trim().is_empty() || self.attached.is_some()) && !busy;
        let b = IconButton::new("arrow-up")
            .size(32.0)
            .icon_size(18.0)
            .color(Color32::WHITE)
            .fill(t.accent, t.accent_hover)
            .enabled(ready)
            .busy(busy);
        go |= at(ui, send, |ui| ui.add(b)).clicked();
        if go && ready {
            self.emojis.close();
            self.query = None;
            let text = self.text.trim().to_owned();
            let ranges = self.ranges(&text);
            out = Some(Submitted::Text(text, ranges));
        }
        if reply {
            let x = Rect::from_center_size(pos2(row.right() - 14.0, cy), vec2(28.0, 32.0));
            let r = touch_as(ui, x, "cancelar");
            Icon::new("x").size(16.0).color(if r.hovered() { t.text } else { t.text_dim }).paint(ui.painter(), x.center());
            if r.clicked() {
                out = Some(Submitted::Cancelled);
            }
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn menciones() {
        let ana = Candidate { id: "7".into(), nickname: "Ana 😀".into(), username: "ana".into(), ..Default::default() };
        let mut c = CommentInput { text: "hola @an".into(), candidates: vec![ana.clone()], ..Default::default() };
        c.update_query(Some(8), true);
        assert_eq!(c.query, Some(("an".into(), 5)));
        assert_eq!(c.matches(), std::slice::from_ref(&ana));
        assert_eq!(c.pick(&ana, 8), 12);
        assert_eq!(c.text, "hola @Ana 😀 ");
        assert_eq!(c.ranges(c.text.trim()), [MentionRange { id: "7".into(), start: 5, end: 12 }]);
        c.text = "correo@an".into();
        c.update_query(Some(9), true);
        assert_eq!(c.query, None);
    }

    fn frame(ctx: &egui::Context, key: Option<Key>, add: impl FnMut(&mut Ui)) {
        let press = |key| egui::Event::Key { key, physical_key: None, pressed: true, repeat: false, modifiers: Modifiers::NONE };
        ctx.run_ui(egui::RawInput { events: key.map(press).into_iter().collect(), ..Default::default() }, add)
            .drop_without_applying_deltas();
    }

    #[test]
    fn esc_cierra_la_lista_de_menciones_y_luego_cancela() {
        let ctx = egui::Context::default();
        crate::install(&ctx);
        let cx = AppCtx::offline(&ctx);
        let mut c = CommentInput { text: "hola @".into(), ..Default::default() };
        c.focus();
        let mut show = |key| {
            let mut out = None;
            frame(&ctx, key, |ui| out = out.take().or(c.show(ui, &cx, "", false, false)));
            (c.query.is_some(), out)
        };
        show(None);
        ctx.memory(|m| m.focused()).map(|id| set_cursor(&ctx, id, 6)).unwrap();
        show(None);
        assert_eq!(show(None), (true, None));
        assert_eq!(show(Some(Key::Escape)), (false, None));
        assert_eq!(show(None), (false, None), "no vuelve sola");
        assert!(ctx.text_edit_focused());
        assert_eq!(show(Some(Key::Escape)), (false, Some(Submitted::Cancelled)));
    }

    #[test]
    fn pegar_una_imagen_la_pide() {
        let ctx = egui::Context::default();
        crate::install(&ctx);
        let cx = AppCtx::offline(&ctx);
        let mut c = CommentInput::default();
        c.focus();
        let mut show = |events: Vec<Event>, busy| {
            let mut out = None;
            ctx.run_ui(egui::RawInput { events, ..Default::default() }, |ui| out = out.take().or(c.show(ui, &cx, "", false, busy)))
                .drop_without_applying_deltas();
            out
        };
        let v = |pressed| Event::Key { key: Key::V, physical_key: None, pressed, repeat: false, modifiers: Modifiers::NONE };
        show(vec![], false);
        show(vec![], false);
        assert_eq!(show(vec![v(true)], false), None);
        assert_eq!(show(vec![v(false)], false), None);
        assert_eq!(show(vec![v(false)], false), Some(Submitted::Pasted));
        assert_eq!(show(vec![v(false)], true), None, "publicando no se cambia lo puesto");
    }

    #[test]
    fn esc_en_el_buscador_cierra_la_lista_y_luego_deja_la_caja() {
        let ctx = egui::Context::default();
        crate::install(&ctx);
        let mut cx = AppCtx::offline(&ctx);
        cx.settings.add_search("gatos");
        let mut s = crate::components::SearchBox::default();
        s.focus();
        let mut show = |key| {
            frame(&ctx, key, |ui| _ = s.show(ui, &mut cx, "Buscar", true));
            (s.is_open(), ctx.text_edit_focused())
        };
        show(None);
        show(None);
        assert_eq!(show(None), (true, true));
        show(Some(Key::Escape));
        assert_eq!(show(None), (false, true));
        show(Some(Key::Escape));
        assert_eq!(show(None), (false, false));
    }
}
