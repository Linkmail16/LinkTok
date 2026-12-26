use crate::app::{AppCtx, Go, Section};
use crate::components::{Modal, touch_as};
use crate::icons::Icon;
use crate::text::{self, Regular};
use crate::theme::{THEMES, argb, theme};
use egui::{Align2, Id, Key, Modifiers, Rect, ScrollArea, Sense, pos2, vec2};
use lk_lang::{key, tr};

#[derive(Clone)]
enum Act {
    Go(Box<Go>),
    Theme(&'static str),
    Mute,
    Captions,
    AutoNext,
    Credits,
}

#[derive(Clone)]
struct Entry {
    kind: &'static str,
    icon: &'static str,
    label: String,
    act: Act,
    words: String,
}

#[derive(Default)]
pub(crate) struct QuickOpen {
    open: bool,
    turn: u64,
    text: String,
    base: Vec<Entry>,
    current: usize,
    reveal: bool,
    pick_first: bool,
}

fn plain(s: &str) -> String {
    s.to_lowercase()
        .chars()
        .map(|c| match c {
            'á' | 'à' | 'ä' | 'â' | 'ã' => 'a',
            'é' | 'è' | 'ë' | 'ê' => 'e',
            'í' | 'ì' | 'ï' | 'î' => 'i',
            'ó' | 'ò' | 'ö' | 'ô' | 'õ' => 'o',
            'ú' | 'ù' | 'ü' | 'û' => 'u',
            'ñ' => 'n',
            'ç' => 'c',
            c => c,
        })
        .collect()
}

fn go(to: Go) -> Act {
    Act::Go(Box::new(to))
}

fn build(cx: &AppCtx) -> Vec<Entry> {
    let mut out = Vec::new();
    let mut add = |kind, icon, label: &str, act, words: &str| {
        out.push(Entry { kind, icon, label: label.into(), act, words: plain(&format!("{label} {words}")) });
    };
    for (s, words) in [
        (Section::ForYou, "inicio feed para ti for you home"),
        (Section::Explore, "explorar explore discover"),
        (Section::Following, "siguiendo following"),
        (Section::Friends, "amigos friends"),
        (Section::Saved, "guardados favoritos saved favorites"),
        (Section::Notifications, "notificaciones avisos notifications"),
        (Section::Live, "en vivo directo live"),
        (Section::Messages, "mensajes chats dm messages"),
    ] {
        add(key!("Ir a"), s.icon(), s.title(), go(Go::Section(s)), words);
    }
    if let Some(me) = &cx.me {
        add(key!("Ir a"), "user", tr!("Mi perfil"), go(Go::user(me)), &me.username);
    }
    for (label, icon, section, words) in [
        (tr!("Editar perfil"), "pencil", "profile", "editar perfil edit profile"),
        (tr!("Privacidad"), "shield", "privacy", "privacidad privacy"),
        (tr!("Avisos"), "bell", "notifications", "avisos notificaciones notifications"),
        (tr!("Historial"), "history", "history", "historial vistos history watched"),
        (tr!("Mis comentarios"), "message", "comments", "mis comentarios my comments"),
        (tr!("Tiempo en pantalla"), "clock", "screentime", "tiempo en pantalla screen time"),
        (tr!("Contenido"), "filter", "content", "contenido palabras filtrar content filter words"),
        (tr!("Cuentas bloqueadas"), "ban", "blocked", "cuentas bloqueadas blocked accounts"),
        (tr!("Apariencia"), "palette", "look", "apariencia temas color acento appearance theme"),
        (tr!("Aplicación"), "settings", "app", "aplicacion cerrar bandeja reloj app tray language idioma"),
    ] {
        add(key!("Configuración"), icon, label, go(Go::Settings(section.into())), &format!("ajustes configuracion settings {words}"));
    }
    for t in THEMES {
        add(
            key!("Tema"),
            "palette",
            t.title(),
            Act::Theme(t.id),
            if t.is_light() { "tema claro light theme" } else { "tema oscuro dark theme" },
        );
    }
    let (icon, label) = if cx.state.muted { ("volume-2", tr!("Activar el sonido")) } else { ("volume-x", tr!("Silenciar")) };
    add(key!("Acción"), icon, label, Act::Mute, "volumen mute sound silenciar");
    add(
        key!("Acción"),
        "check",
        if cx.state.captions { tr!("Quitar subtítulos") } else { tr!("Poner subtítulos") },
        Act::Captions,
        "cc subtitulos captions subtitles",
    );
    let label = if cx.settings.playback.auto_next { tr!("Dejar de pasar videos solo") } else { tr!("Pasar videos solo") };
    add(key!("Acción"), "arrow-up-line", label, Act::AutoNext, "automatico auto next");
    for c in cx.clients.services.chats() {
        add(key!("Chat"), if c.group { "users" } else { "message" }, &c.name, go(Go::Chat(c.id)), &c.username);
    }
    out
}

fn find(base: &[Entry], text: &str) -> Vec<Entry> {
    let (raw, q) = (text.trim(), plain(text.trim()));
    if q.is_empty() {
        return base.iter().filter(|e| e.kind == key!("Ir a")).cloned().collect();
    }
    let start = base.iter().filter(|e| e.words.starts_with(&q));
    let inside = |e: &&Entry| {
        !e.words.starts_with(&q)
            && (e.words.contains(&format!(" {q}"))
                || (q.chars().count() > 2 || q.chars().any(|c| c as u32 >= 0x2e80)) && e.words.contains(&q))
    };
    let mut out: Vec<Entry> = start.chain(base.iter().filter(inside)).take(12).cloned().collect();
    let extra = |kind, icon, label, go| Entry { kind, icon, label, act: self::go(go), words: String::new() };
    if crate::credits::asked(&q) {
        let (kind, label) = (key!("Acción"), "By Linkmail".into());
        out.insert(0, Entry { kind, icon: "star", label, act: Act::Credits, words: String::new() });
    }
    match raw.strip_prefix('@') {
        Some(user) if !user.is_empty() => out.insert(0, extra(key!("Perfil"), "user", raw.into(), Go::profile(user, "", ""))),
        _ => out.push(extra("TikTok", "search", tr!("Buscar “%1”", raw), Go::Search(raw.into()))),
    }
    out
}

impl QuickOpen {
    pub fn toggle(&mut self, cx: &AppCtx) {
        if self.open { self.open = false } else { self.open_with(cx, "") }
    }

    pub fn open_with(&mut self, cx: &AppCtx, text: &str) {
        *self = Self {
            open: true,
            turn: crate::components::turn(),
            text: text.replace('!', ""),
            base: build(cx),
            pick_first: text.ends_with('!'),
            ..Default::default()
        };
        cx.ctx.request_repaint();
    }

    pub fn show(&mut self, ctx: &egui::Context, cx: &mut AppCtx) {
        if !self.open {
            return;
        }
        let t = theme();
        let id = Id::unique("ir a");
        let found = find(&self.base, &self.text);
        let mut pick = self.pick_first.then_some(0);
        let key = |k| ctx.input_mut(|i| i.consume_key(Modifiers::NONE, k));
        if key(Key::ArrowDown) {
            (self.current, self.reveal) = ((self.current + 1).min(found.len().saturating_sub(1)), true);
        }
        if key(Key::ArrowUp) {
            (self.current, self.reveal) = (self.current.saturating_sub(1), true);
        }
        if key(Key::Enter) {
            pick = Some(self.current);
        }
        let mut open = self.open;
        let top = (ctx.content_rect().height() * 0.14).round();
        Modal::new("ir a").width(560.0).style(8.0, 16.0).dim(argb(0x73000000)).top(top).show(ctx, &mut open, |ui| {
            let w = ui.available_width();
            let (head, _) = ui.allocate_exact_size(vec2(w, 44.0), Sense::hover());
            Icon::new("search").size(18.0).color(t.text_mute).paint(ui.painter(), pos2(head.left() + 21.0, head.center().y));
            let inner =
                Rect::from_min_max(pos2(head.left() + 42.0, head.center().y - 11.0), pos2(head.right() - 12.0, head.center().y + 11.0));
            let align = egui::Align2([text::typing_align(&self.text), egui::Align::TOP]);
            let edit = egui::TextEdit::singleline(&mut self.text)
                .id(id)
                .align(align)
                .font(text::font(16.0, Regular))
                .frame(egui::Frame::NONE)
                .margin(egui::Margin::ZERO)
                .desired_width(inner.width())
                .hint_text(
                    egui::RichText::new(tr!("Ir a una sección, ajuste, tema, chat o @usuario"))
                        .font(text::font(16.0, Regular))
                        .color(t.text_mute),
                );
            let r = crate::components::type_in(ui, inner, edit);
            r.request_focus();
            if r.changed() {
                self.current = 0;
            }
            ui.add_space(6.0);
            let (line, _) = ui.allocate_exact_size(vec2(w, 1.0), Sense::hover());
            ui.painter().rect_filled(line, 0.0, t.border_soft);
            ui.add_space(6.0);
            let height = (found.len() as f32 * 42.0).min(416.0);
            let mut area = ScrollArea::vertical().id_salt("lista").max_height(height).min_scrolled_height(height).auto_shrink(false);
            if crate::components::is_new(ui, "lista", (self.turn, &self.text)) {
                area = area.vertical_scroll_offset(0.0);
            }
            area.show(ui, |ui| {
                let moved = ui.input(|i| i.pointer.delta() != egui::Vec2::ZERO);
                for (i, e) in found.iter().enumerate() {
                    let (row, _) = ui.allocate_exact_size(vec2(w, 42.0), Sense::hover());
                    let m = touch_as(ui, row, i);
                    if m.hovered() && moved {
                        self.current = i;
                    }
                    let on = i == self.current;
                    if on && self.reveal {
                        ui.scroll_to_rect_animation(row, None, egui::style::ScrollAnimation::none());
                    }
                    let p = ui.painter();
                    if on {
                        p.rect_filled(row, 10.0, t.surface_hover);
                    }
                    Icon::new(e.icon)
                        .size(17.0)
                        .color(if on { t.text } else { t.text_dim })
                        .paint(p, pos2(row.left() + 20.5, row.center().y));
                    let kind = text::draw(
                        p,
                        pos2(row.right() - 12.0, row.center().y),
                        Align2::RIGHT_CENTER,
                        lk_lang::text(e.kind),
                        text::font(12.0, Regular),
                        t.text_mute,
                    );
                    text::elide(
                        p,
                        pos2(row.left() + 41.0, row.center().y),
                        Align2::LEFT_CENTER,
                        &e.label,
                        text::font(14.0, Regular),
                        t.text,
                        kind.left() - 12.0 - row.left() - 41.0,
                    );
                    if m.clicked() {
                        pick = Some(i);
                    }
                }
            });
        });
        self.reveal = false;
        self.open = open;
        let Some(e) = pick.and_then(|i| found.get(i)) else { return };
        *self = Self::default();
        match &e.act {
            Act::Go(go) => cx.go((**go).clone()),
            Act::Theme(id) => cx.settings.choose_theme(id),
            Act::Mute => cx.state.toggle_mute(),
            Act::Captions => cx.state.captions = !cx.state.captions,
            Act::Credits => cx.credits.show_now(ctx),
            Act::AutoNext => {
                cx.settings.playback.auto_next = !cx.settings.playback.auto_next;
                cx.settings.save();
            }
        }
        ctx.request_repaint();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn busca_como_la_original() {
        let ctx = egui::Context::default();
        let cx = AppCtx::offline(&ctx);
        let base = build(&cx);
        let names = |q: &str| find(&base, q).into_iter().map(|e| e.label).collect::<Vec<_>>();
        assert_eq!(names("").len(), 8);
        assert_eq!(names("aplicacion")[0], "Aplicación");
        assert_eq!(names("café")[0], "Café");
        assert_eq!(names("@ana")[0], "@ana");
        assert_eq!(names("zzz"), ["Buscar “zzz”"]);
        assert!(names("claro").contains(&"Papel".to_owned()));
    }
}
