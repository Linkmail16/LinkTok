use super::Messages;
use super::kit::{self, act};
use crate::app::AppCtx;
use crate::components::{IconButton, at, touch_as};
use crate::icons::Icon;
use crate::text::{self, Bold};
use crate::theme::theme;
use egui::{Align2, Color32, Painter, Pos2, Rect, Stroke, Ui, pos2, vec2};
use lk_dm::{Conversation, Dm, Role};
use lk_lang::tr;
use std::collections::{HashMap, HashSet};
use std::time::Duration;

const PAUSE: Duration = Duration::from_millis(300);
pub const BAR: f32 = 60.0;
const ASK_LEAVE: &str = "salir de varios grupos";
const ASK_DELETE: &str = "eliminar varios chats";

#[derive(Clone, Copy, Debug, PartialEq)]
enum Do {
    Read,
    Mute(bool),
    Pin(bool),
    Leave,
    Delete,
}

#[derive(Debug)]
struct Batch {
    action: &'static str,
    waiting: HashSet<String>,
    total: usize,
    failed: usize,
    why: String,
}

#[derive(Default)]
pub struct Marked {
    on: bool,
    ids: HashSet<String>,
    anchor: String,
    order: HashMap<String, usize>,
    asked: Vec<String>,
    batches: Vec<Batch>,
}

impl Marked {
    pub fn is_on(&self) -> bool {
        self.on
    }

    pub fn has(&self, id: &str) -> bool {
        self.ids.contains(id)
    }

    pub fn start(&mut self, id: &str, shown: &[Conversation]) {
        self.on = true;
        self.order = shown.iter().enumerate().map(|(i, c)| (c.id.clone(), i)).collect();
        self.ids = HashSet::from([id.to_owned()]);
        self.anchor = id.into();
    }

    pub fn stop(&mut self) {
        self.on = false;
        self.ids.clear();
        self.order.clear();
        self.anchor.clear();
    }

    pub fn tap(&mut self, id: &str, range: bool, shown: &[Conversation]) {
        let place = |id: &str| shown.iter().position(|c| c.id == id);
        if range && let (Some(a), Some(b)) = (place(&self.anchor), place(id)) {
            self.ids.extend(shown[a.min(b)..=a.max(b)].iter().map(|c| c.id.clone()));
        } else if !self.ids.remove(id) {
            self.ids.insert(id.into());
        }
        self.anchor = id.into();
    }

    fn all(&mut self, shown: &[Conversation]) {
        if self.whole(shown) {
            shown.iter().for_each(|c| _ = self.ids.remove(&c.id));
        } else {
            self.ids.extend(shown.iter().map(|c| c.id.clone()));
        }
    }

    fn whole(&self, shown: &[Conversation]) -> bool {
        !shown.is_empty() && shown.iter().all(|c| self.has(&c.id))
    }

    pub fn settle(&mut self, now: &mut [Conversation]) {
        if self.on {
            self.ids.retain(|id| now.iter().any(|c| c.id == *id));
            now.sort_by_key(|c| self.order.get(&c.id).copied().unwrap_or(usize::MAX));
        }
    }

    pub fn result(&mut self, conv: &str, action: &str, ok: bool, error: &str) -> Option<Option<(String, &'static str)>> {
        let i = self.batches.iter().position(|b| b.action == action && b.waiting.contains(conv))?;
        let b = &mut self.batches[i];
        b.waiting.remove(conv);
        if !ok {
            b.failed += 1;
            b.why = error.into();
        }
        if !b.waiting.is_empty() {
            return Some(None);
        }
        let b = self.batches.remove(i);
        Some(Some(if b.failed == 0 {
            (tr!("Listo").into(), "check")
        } else {
            let s = tr!("No se pudo con %1 de %2", b.failed, b.total);
            (if b.why.is_empty() { s } else { format!("{s}: {}", b.why) }, "alert")
        }))
    }
}

pub fn mark(p: &Painter, at: Pos2, on: bool, back: Color32) {
    let t = theme();
    p.circle_filled(at, 12.0, back);
    if on {
        p.circle_filled(at, 10.0, t.accent);
        Icon::new("check").size(13.0).color(Color32::WHITE).paint(p, at);
    } else {
        p.circle_stroke(at, 9.25, Stroke::new(1.5, t.text_mute));
    }
}

fn options(chats: &[Conversation]) -> Vec<(Do, &'static str, &'static str, bool)> {
    let any = !chats.is_empty();
    let (muted, pinned) = (any && chats.iter().all(|c| c.muted), any && chats.iter().all(|c| c.pinned));
    let mut out = vec![
        (Do::Read, "check", tr!("Marcar como leído"), chats.iter().any(|c| c.unread > 0)),
        if muted {
            (Do::Mute(false), "bell", tr!("Activar notificaciones"), true)
        } else {
            (Do::Mute(true), "bell-off", tr!("Silenciar⟦avisos de un chat⟧"), any)
        },
        (Do::Pin(!pinned), "pin", if pinned { tr!("Desfijar") } else { tr!("Fijar arriba") }, any),
    ];
    if chats.iter().any(|c| c.is_group) {
        out.push((Do::Leave, "log-out", tr!("Salir de los grupos"), true));
    }
    out.push((Do::Delete, "trash", tr!("Eliminar"), any));
    out
}

impl Messages {
    pub(super) fn many_head(&mut self, ui: &mut Ui, r: Rect, shown: &[Conversation]) {
        let t = theme();
        let cy = r.center().y;
        let x = Rect::from_center_size(pos2(r.left() + 30.0, cy), vec2(36.0, 36.0));
        let close = at(ui, x, |ui| {
            ui.push_id("dejar de marcar", |ui| ui.add(IconButton::new("x").size(36.0).icon_size(18.0).color(t.text).plain()))
        })
        .inner
        .on_hover_text(tr!("Cancelar"));
        let title = tr!("%n seleccionado(s)", n = self.marked.ids.len());
        let left = r.left() + 54.0;
        let room = r.right() - 62.0 - left;
        let font = kit::fitted(ui.painter(), &title, 18.0, 13.0, Bold, room);
        text::elide(ui.painter(), pos2(left, cy), Align2::LEFT_CENTER, &title, font, t.text, room);
        let all = Rect::from_center_size(pos2(r.right() - 34.0, cy), vec2(36.0, 36.0));
        let hit = touch_as(ui, all, "marcar todos");
        if hit.hovered() {
            ui.painter().circle_filled(all.center(), 18.0, t.tint);
        }
        mark(ui.painter(), all.center(), self.marked.whole(shown), Color32::TRANSPARENT);
        if hit.on_hover_text(tr!("Seleccionar todos")).clicked() {
            self.marked.all(shown);
        }
        if close.clicked() {
            self.marked.stop();
        }
    }

    pub(super) fn many_bar(&mut self, ui: &mut Ui, r: Rect, cx: &mut AppCtx) {
        let t = theme();
        ui.painter().rect_filled(r, 0.0, t.surface);
        ui.painter().hline(r.x_range(), r.top() + 0.5, Stroke::new(1.0, t.border_soft));
        let chats = self.many(cx);
        let all = options(&chats);
        let each = r.width() / all.len() as f32;
        let mut picked = None;
        for (i, (what, icon, name, on)) in all.into_iter().enumerate() {
            let c = pos2(r.left() + each * (i as f32 + 0.5), r.center().y);
            let color = if what == Do::Delete { t.accent } else { t.text };
            let b = IconButton::new(icon).size(42.0).icon_size(20.0).color(color).plain().enabled(on);
            let hit = at(ui, Rect::from_center_size(c, vec2(42.0, 42.0)), |ui| ui.push_id(("con varios", i), |ui| ui.add(b)).inner);
            if hit.on_hover_text(name).clicked() {
                picked = Some(what);
            }
        }
        if let Some(what) = picked {
            self.many_ask(what, &chats, cx);
        }
        let free = cx.confirm.is_none() && ui.memory(|m| m.focused().is_none());
        if free && ui.input(|i| i.key_pressed(egui::Key::Escape)) {
            self.marked.stop();
            self.sync(cx);
        }
    }

    fn many(&self, cx: &AppCtx) -> Vec<Conversation> {
        let mut all = cx.clients.dm.conversations();
        if all.is_empty() {
            all = self.list.all().to_vec();
        }
        all.retain(|c| self.marked.has(&c.id));
        all
    }

    fn many_ask(&mut self, what: Do, chats: &[Conversation], cx: &mut AppCtx) {
        let ids = |f: &dyn Fn(&Conversation) -> bool| chats.iter().filter(|c| f(c)).map(|c| c.id.clone()).collect::<Vec<_>>();
        match what {
            Do::Leave => {
                self.marked.asked = ids(&|c| c.is_group);
                let mut s = tr!("¿Salir de %n grupo(s)? Para volver tendrán que añadirte.", n = self.marked.asked.len());
                if chats.iter().any(|c| c.is_group && c.my_role == Some(Role::Owner)) {
                    s += "\n\n";
                    s += tr!("En alguno eres el dueño: si quieres elegir quién se queda con el grupo, pásaselo antes.");
                }
                cx.confirm(ASK_LEAVE, s, tr!("Salir⟦del grupo⟧"));
            }
            Do::Delete => {
                self.marked.asked = ids(&|_| true);
                let s = tr!("¿Eliminar %n chat(s)? Se borran solo para ti.", n = self.marked.asked.len());
                cx.confirm(ASK_DELETE, s, tr!("Eliminar"));
            }
            Do::Read => self.many_do(what, ids(&|c| c.unread > 0), cx),
            Do::Mute(on) => self.many_do(what, ids(&|c| c.muted != on), cx),
            Do::Pin(on) => self.many_do(what, ids(&|c| c.pinned != on), cx),
        }
    }

    pub(super) fn many_tick(&mut self, cx: &mut AppCtx) {
        for (key, what) in [(ASK_LEAVE, Do::Leave), (ASK_DELETE, Do::Delete)] {
            if let Some(yes) = cx.confirmed(key) {
                let ids = std::mem::take(&mut self.marked.asked);
                if yes {
                    self.many_do(what, ids, cx);
                }
            }
        }
    }

    fn many_do(&mut self, what: Do, ids: Vec<String>, cx: &mut AppCtx) {
        self.marked.stop();
        self.sync(cx);
        let action = match what {
            Do::Read => "",
            Do::Mute(_) => "mute",
            Do::Pin(_) => "pin",
            Do::Leave => "leave",
            Do::Delete => "delete",
        };
        if ids.is_empty() {
            return;
        }
        if !action.is_empty() && !crate::dev::hooks().testing {
            let waiting: HashSet<String> = ids.iter().cloned().collect();
            self.marked.batches.push(Batch { action, total: waiting.len(), waiting, failed: 0, why: String::new() });
        }
        act(cx, &format!("{what:?} con {} chats", ids.len()), |dm| {
            let dm = dm.clone();
            std::thread::spawn(move || {
                for (i, id) in ids.iter().enumerate() {
                    if i > 0 {
                        std::thread::sleep(PAUSE);
                    }
                    one(&dm, what, id);
                }
            });
        });
    }
}

fn one(dm: &Dm, what: Do, id: &str) {
    match what {
        Do::Read => dm.mark_read(id),
        Do::Mute(on) => dm.set_muted(id, on),
        Do::Pin(on) => dm.set_pinned(id, on),
        Do::Leave => dm.leave_group(id),
        Do::Delete => dm.delete_chat(id),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn chats(ids: &str) -> Vec<Conversation> {
        ids.chars().map(|c| Conversation { id: c.into(), ..Default::default() }).collect()
    }

    fn marked(m: &Marked) -> String {
        let mut v: Vec<&str> = m.ids.iter().map(String::as_str).collect();
        v.sort_unstable();
        v.concat()
    }

    #[test]
    fn se_marcan_y_se_desmarcan() {
        let shown = chats("abcdef");
        let mut m = Marked::default();
        m.start("b", &shown);
        m.tap("e", true, &shown);
        assert_eq!(marked(&m), "bcde");
        m.tap("c", false, &shown);
        assert_eq!(marked(&m), "bde");
        m.all(&shown);
        assert!(m.whole(&shown));
        m.all(&shown[..2]);
        assert_eq!(marked(&m), "cdef");
        m.stop();
        assert!(!m.is_on() && m.ids.is_empty());
    }

    #[test]
    fn un_mensaje_no_mueve_los_chats_mientras_se_marcan() {
        let ids = |v: &[Conversation]| v.iter().map(|c| c.id.as_str()).collect::<String>();
        let mut m = Marked::default();
        let mut now = chats("cab");
        m.settle(&mut now);
        assert_eq!(ids(&now), "cab");
        m.start("a", &chats("abc"));
        m.tap("b", false, &now);
        let mut now = chats("cna");
        m.settle(&mut now);
        assert_eq!((ids(&now), marked(&m)), ("acn".into(), "a".into()));
    }

    #[test]
    fn salir_basta_con_un_grupo() {
        let has = |c: &[Conversation], what| options(c).iter().any(|o| o.0 == what);
        let mut c = chats("ab");
        assert!(!has(&c, Do::Leave) && has(&c, Do::Mute(true)) && has(&c, Do::Pin(true)));
        c[1].is_group = true;
        assert!(has(&c, Do::Leave));
        c.iter_mut().for_each(|c| (c.muted, c.pinned) = (true, true));
        assert!(has(&c, Do::Mute(false)) && has(&c, Do::Pin(false)));
        assert!(options(&[]).iter().all(|o| !o.3));
    }

    #[test]
    fn un_solo_aviso_por_lote() {
        let mut m = Marked::default();
        let batch = |ids: &str| Batch {
            action: "leave",
            waiting: ids.chars().map(String::from).collect(),
            total: ids.len(),
            failed: 0,
            why: String::new(),
        };
        m.batches.push(batch("ab"));
        assert!(m.result("a", "mute", true, "").is_none() && m.result("z", "leave", true, "").is_none());
        assert_eq!(m.result("a", "leave", true, ""), Some(None));
        assert_eq!(m.result("b", "leave", true, ""), Some(Some(("Listo".into(), "check"))));
        m.batches.push(batch("ab"));
        m.result("a", "leave", false, "sin red");
        assert_eq!(m.result("b", "leave", true, ""), Some(Some(("No se pudo con 1 de 2: sin red".into(), "alert"))));
        assert!(m.batches.is_empty());
    }
}
