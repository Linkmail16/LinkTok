use crate::app::AppCtx;
use crate::clients::{Chat, Event};
use crate::components::{Avatar, List, LkButton, Modal, Spinner, at, field, touch_as, turn, type_in};
use crate::icons::Icon;
use crate::text::{self, Bold, Regular, SemiBold};
use crate::theme::{argb, theme};
use crossbeam_channel::Sender;
use egui::{Align2, Color32, Context, Painter, Rect, Sense, Ui, pos2, vec2};
use lk_dm::{Dm, Event as DmEvent};
use lk_lang::tr;
use std::collections::HashMap;
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

const PAUSE: Duration = Duration::from_millis(500);

#[derive(Clone, Debug)]
pub enum Share {
    Video(Box<lk_model::Item>),
    Comment { video_id: String, comment_id: String },
    Music(Box<lk_model::Music>),
    Live(Box<lk_model::LiveRoom>),
    Profile(Box<lk_model::User>),
    Sticker(Box<lk_dm::Sticker>),
    Message(Box<lk_dm::Message>),
}

impl Share {
    fn send(&self, dm: &Dm, chat: &str) -> String {
        match self {
            Share::Video(v) => dm.share_video(chat, v),
            Share::Comment { video_id, comment_id } => dm.share_comment(chat, video_id, comment_id),
            Share::Music(m) => dm.share_music(chat, m),
            Share::Live(r) => dm.share_live(chat, r),
            Share::Profile(u) => dm.share_profile(chat, u),
            Share::Sticker(s) => dm.send_sticker_data(chat, s, None),
            Share::Message(m) => dm.forward(chat, m),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum Sent {
    Waiting,
    Done,
    Failed,
}

#[derive(Default)]
pub struct SharePopup {
    open: bool,
    title: String,
    link: String,
    what: Option<Share>,
    filter: String,
    turn: u64,
    repost: Option<bool>,
    busy: bool,
    tapped: Option<bool>,
    chats: Vec<Chat>,
    picked: Vec<String>,
    states: HashMap<String, Sent>,
    sent: Arc<Mutex<HashMap<String, String>>>,
}

fn chats(cx: &AppCtx) -> Vec<Chat> {
    cx.clients.services.chats().into_iter().filter(|c| !c.blocked).collect()
}

fn refreshed(shown: &[Chat], mut now: Vec<Chat>) -> Vec<Chat> {
    let place: HashMap<&str, usize> = shown.iter().enumerate().map(|(i, c)| (c.id.as_str(), i)).collect();
    now.sort_by_key(|c| place.get(c.id.as_str()).copied().unwrap_or(usize::MAX));
    now
}

impl SharePopup {
    pub fn open(&mut self, title: &str, link: &str, what: Share, cx: &AppCtx) {
        *self = Self {
            open: true,
            title: title.into(),
            link: link.into(),
            what: Some(what),
            turn: turn(),
            chats: chats(cx),
            ..Default::default()
        };
        cx.ctx.request_repaint();
    }

    pub fn is_open(&self) -> bool {
        self.open
    }

    pub fn offer_repost(&mut self, on: bool, busy: bool) {
        (self.repost, self.busy) = (Some(on), busy);
    }

    pub fn take_repost(&mut self) -> Option<bool> {
        self.tapped.take()
    }

    pub fn event(&mut self, e: &Event, cx: &mut AppCtx) {
        if self.open && matches!(e, Event::Dm(DmEvent::UsersReady | DmEvent::ConversationsChanged)) {
            self.chats = refreshed(&self.chats, chats(cx));
            self.picked.retain(|id| self.chats.iter().any(|c| c.id == *id));
        }
        let Event::Dm(DmEvent::SendResult { conv_id, client_id, ok, error }) = e else { return };
        if self.sent.lock().unwrap().remove(client_id).is_none() {
            return;
        }
        self.states.insert(conv_id.clone(), if *ok { Sent::Done } else { Sent::Failed });
        if !ok {
            cx.toast(if error.is_empty() { tr!("No se pudo compartir") } else { error }, "alert");
        }
    }

    pub(crate) fn deliver(cx: &AppCtx, chat: &str, send: impl FnOnce(&Dm) -> String) -> String {
        Self::deliver_with(&cx.clients.dm, &cx.clients.sender(), &cx.ctx, chat, send)
    }

    fn deliver_with(dm: &Dm, events: &Sender<Event>, ctx: &Context, chat: &str, send: impl FnOnce(&Dm) -> String) -> String {
        let h = crate::dev::hooks();
        if !cfg!(test) && (!h.testing || (!h.send_to.is_empty() && h.send_to == chat)) {
            return send(dm);
        }

        static NEXT: AtomicU32 = AtomicU32::new(1);
        let client_id = format!("prueba-{}", NEXT.fetch_add(1, Ordering::Relaxed));
        let done = DmEvent::SendResult { conv_id: chat.into(), client_id: client_id.clone(), ok: true, error: String::new() };
        let _ = events.send(Event::Dm(done));
        ctx.request_repaint();
        client_id
    }

    fn send(&mut self, to: Vec<String>, cx: &AppCtx) {
        let Some(what) = self.what.clone() else { return };
        self.picked.retain(|id| !to.contains(id));
        self.states.extend(to.iter().map(|id| (id.clone(), Sent::Waiting)));
        let (dm, events, ctx, sent) = (cx.clients.dm.clone(), cx.clients.sender(), cx.ctx.clone(), self.sent.clone());
        let one = move |chat: String| {
            let mut sent = sent.lock().unwrap();
            let id = Self::deliver_with(&dm, &events, &ctx, &chat, |dm| what.send(dm, &chat));
            sent.insert(id, chat);
        };
        let mut to = to.into_iter();
        if let Some(first) = to.next() {
            one(first);
        }
        if to.len() > 0 {
            std::thread::spawn(move || {
                for chat in to {
                    std::thread::sleep(PAUSE);
                    one(chat);
                }
            });
        }
    }

    fn send_picked(&mut self, cx: &AppCtx) {
        let to = self.chats.iter().map(|c| &c.id).filter(|id| self.picked.contains(id)).cloned().collect();
        self.send(to, cx);
    }

    pub fn show(&mut self, ctx: &Context, cx: &mut AppCtx) {
        if !self.open {
            return;
        }
        let mut open = true;
        let height = (ctx.content_rect().height() - 80.0).min(560.0);
        Modal::new("compartir").width(380.0).style(18.0, 16.0).dim(argb(0x66000000)).show(ctx, &mut open, |ui| {
            let (body, _) = ui.allocate_exact_size(vec2(ui.available_width(), height - 36.0), Sense::hover());
            if self.content(ui, body, cx) {
                self.open = false;
            }
        });
        self.open &= open;
        if !self.open {
            (self.what, self.chats, self.picked) = (None, Vec::new(), Vec::new());
        }
    }

    fn content(&mut self, ui: &mut Ui, body: Rect, cx: &mut AppCtx) -> bool {
        let t = theme();
        let p = ui.painter().clone();
        let head = text::elide(&p, body.min, Align2::LEFT_TOP, &self.title, text::font(17.0, Bold), t.text, body.width() - 30.0);
        let x = Rect::from_center_size(pos2(body.right() - 9.0, head.center().y), vec2(18.0, 18.0));
        Icon::new("x").size(18.0).color(t.text_dim).paint(&p, x.center());
        let closed = touch_as(ui, x.expand(6.0), "cerrar").clicked();

        let mut y = head.bottom();
        if !self.link.is_empty() {
            let row = Rect::from_min_size(pos2(body.left(), y + 16.0), vec2(body.width(), 48.0));
            let r = touch_as(ui, row, "copiar");
            p.rect_filled(row, 10.0, if r.hovered() { t.surface_hover } else { t.surface_hi });
            let c = pos2(row.left() + 25.0, row.center().y);
            p.circle_filled(c, 15.0, t.border);
            Icon::new("link").size(15.0).color(t.text).paint(&p, c);
            let (x, w) = (row.left() + 50.0, row.width() - 60.0);
            text::draw(&p, pos2(x, row.center().y - 7.0), Align2::LEFT_CENTER, tr!("Copiar enlace"), text::font(14.0, SemiBold), t.text);
            elide_middle(&p, pos2(x, row.center().y + 9.0), &self.link, 11.0, t.text_mute, w);
            if r.clicked() {
                cx.copy_text(&self.link, tr!("Enlace copiado"));
            }
            y = row.bottom();
        }
        if let Some(on) = self.repost {
            let row = Rect::from_min_size(pos2(body.left(), y + if self.link.is_empty() { 16.0 } else { 8.0 }), vec2(body.width(), 48.0));
            let r = touch_as(ui, row, "repostear");
            p.rect_filled(row, 10.0, if r.hovered() && !self.busy { t.surface_hover } else { t.surface_hi });
            let c = pos2(row.left() + 25.0, row.center().y);
            p.circle_filled(c, 15.0, if on { t.accent } else { t.border });
            Icon::new("repeat").size(15.0).color(if on { Color32::WHITE } else { t.text }).paint(&p, c);
            let label = if on { tr!("Quitar repost") } else { tr!("Repostear") };
            text::elide(
                &p,
                pos2(row.left() + 50.0, c.y),
                Align2::LEFT_CENTER,
                label,
                text::font(14.0, SemiBold),
                t.text,
                row.width() - 60.0,
            );
            if r.clicked() && !self.busy {
                (self.repost, self.busy, self.tapped) = (Some(!on), true, Some(!on));
                ui.ctx().request_repaint();
            }
            y = row.bottom();
        }
        let title =
            text::draw(&p, pos2(body.left(), y + 18.0), Align2::LEFT_TOP, tr!("Enviar a amigos"), text::font(13.0, SemiBold), t.text_dim);
        let search = Rect::from_min_size(pos2(body.left(), title.bottom() + 8.0), vec2(body.width(), 38.0));
        search_field(ui, search, &mut self.filter, tr!("Buscar"));

        let q = self.filter.trim().to_lowercase();
        let found: Vec<&Chat> =
            self.chats.iter().filter(|c| q.is_empty() || format!("{} {}", c.name, c.username).to_lowercase().contains(&q)).collect();
        let list = Rect::from_min_max(pos2(body.left(), search.bottom() + 8.0), body.max);
        let many = !self.picked.is_empty();
        let foot = Rect::from_min_max(pos2(list.left(), list.bottom() - 42.0), list.max);
        let list = if many { list.with_max_y(foot.top() - 10.0) } else { list };
        let (mut to, mut pick) = (None, None);
        at(ui, list, |ui| {
            ui.set_clip_rect(list);
            List::new("chats", found.len()).of((self.turn, &q)).estimate(54.0).show(ui, |ui, i| {
                let c = found[i];
                let (r, _) = ui.allocate_exact_size(vec2(ui.available_width(), 54.0), Sense::hover());
                let (p, y) = (ui.painter().clone(), r.center().y);
                let state = self.states.get(&c.id).copied();
                let free = matches!(state, None | Some(Sent::Failed)) && self.what.is_some();
                let picked = self.picked.contains(&c.id);
                if free {
                    let row = touch_as(ui, r, "marcar");
                    if row.hovered() || picked {
                        p.rect_filled(r, 10.0, t.surface_hi);
                    }
                    if row.clicked() {
                        pick = Some(c.id.clone());
                    }
                    let mark = pos2(r.left() + 17.0, y);
                    if picked {
                        p.circle_filled(mark, 10.0, t.accent);
                        Icon::new("check").size(13.0).color(Color32::WHITE).paint(&p, mark);
                    } else {
                        p.circle_stroke(mark, 9.25, egui::Stroke::new(1.5, t.text_mute));
                    }
                }
                Avatar::new(&c.avatar).size(40.0).paint(&p, pos2(r.left() + 56.0, y), cx);
                let label = match state {
                    Some(Sent::Done) => tr!("Enviado"),
                    Some(Sent::Failed) => tr!("Reintentar"),
                    _ => tr!("Enviar"),
                };
                let wide = (text::width(&p, label, text::font(13.0, SemiBold)) + 24.0).max(84.0);
                let b = Rect::from_min_size(pos2(r.right() - 4.0 - wide, y - 16.0), vec2(wide, 32.0));
                let button = !(many && state.is_none());
                let x = r.left() + 86.0;
                let w = if button { b.left() } else { r.right() } - 10.0 - x;
                let up = if c.username.is_empty() { 0.0 } else { 8.0 };
                text::elide(&p, pos2(x, y - up), Align2::LEFT_CENTER, &c.name, text::font(14.0, SemiBold), t.text, w);
                if up > 0.0 {
                    text::elide(
                        &p,
                        pos2(x, y + 9.0),
                        Align2::LEFT_CENTER,
                        &format!("@{}", c.username),
                        text::font(12.0, Regular),
                        t.text_mute,
                        w,
                    );
                }
                if !button {
                    return;
                }
                let hit = free.then(|| touch_as(ui, b, "enviar"));
                let hot = hit.as_ref().is_some_and(|h| h.hovered());
                let done = state == Some(Sent::Done);
                p.rect_filled(
                    b,
                    8.0,
                    if done {
                        t.surface_hi
                    } else if hot {
                        t.accent_hover
                    } else {
                        t.accent
                    },
                );
                if state == Some(Sent::Waiting) {
                    Spinner::new().size(16.0).color(Color32::WHITE).paint(&p, b.center());
                } else {
                    text::draw(
                        &p,
                        b.center(),
                        Align2::CENTER_CENTER,
                        label,
                        text::font(13.0, SemiBold),
                        if done { t.text_dim } else { Color32::WHITE },
                    );
                }
                if hit.is_some_and(|h| h.clicked()) {
                    to = Some(c.id.clone());
                }
            });
        });
        if many {
            let name = format!("{} ({})", tr!("Enviar"), self.picked.len());
            let look = LkButton::new(&name).width(foot.width()).min_size(foot.width(), foot.height());
            if at(ui, foot, |ui| ui.push_id("enviar a todos", |ui| ui.add(look)).inner).clicked() {
                self.send_picked(cx);
            }
        }
        if let Some(chat) = to {
            self.send(vec![chat], cx);
        } else if let Some(chat) = pick {
            match self.picked.iter().position(|id| *id == chat) {
                Some(i) => drop(self.picked.remove(i)),
                None => self.picked.push(chat),
            }
            ui.ctx().request_repaint();
        }
        closed
    }
}

fn search_field(ui: &mut Ui, rect: Rect, text: &mut String, hint: &str) {
    let t = theme();
    let id = ui.unique_id().with("buscar");
    let back = ui.interact(rect, id.with("fondo"), Sense::click());
    ui.painter().rect_filled(rect, rect.height() / 2.0, t.surface_hi);
    Icon::new("search").size(15.0).color(t.text_mute).paint(ui.painter(), pos2(rect.left() + 19.5, rect.center().y));
    let inner = Rect::from_min_max(pos2(rect.left() + 35.0, rect.center().y - 9.0), pos2(rect.right() - 12.0, rect.center().y + 9.0));
    let r = type_in(ui, inner, field(text, id, hint, 13.0));
    if back.clicked() {
        r.request_focus();
    }
}

fn elide_middle(p: &Painter, pos: egui::Pos2, s: &str, size: f32, color: Color32, width: f32) {
    let font = text::font(size, Regular);
    let fits = |s: &str| text::width(p, s, font.clone()) <= width;
    if fits(s) {
        text::draw(p, pos, Align2::LEFT_CENTER, s, font, color);
        return;
    }
    let c: Vec<char> = s.chars().collect();
    let cut = |n: usize| c[..n.div_ceil(2)].iter().chain(&['…']).chain(&c[c.len() - n / 2..]).collect::<String>();
    let (mut low, mut high) = (0, c.len());
    while low + 1 < high {
        let mid = (low + high) / 2;
        if fits(&cut(mid)) { low = mid } else { high = mid }
    }
    text::draw(p, pos, Align2::LEFT_CENTER, &cut(low), font, color);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reenviado_y_fallo() {
        let ctx = Context::default();
        crate::install(&ctx);
        let mut cx = AppCtx::offline(&ctx);
        let mut s = SharePopup::default();
        s.open("Compartir", "", Share::Comment { video_id: "1".into(), comment_id: "2".into() }, &cx);
        s.sent.lock().unwrap().insert("a".into(), "chat".into());
        let result =
            |id: &str, ok| Event::Dm(DmEvent::SendResult { conv_id: "chat".into(), client_id: id.into(), ok, error: String::new() });
        s.event(&result("otro", true), &mut cx);
        assert!(s.states.is_empty());
        s.event(&result("a", false), &mut cx);
        assert_eq!(s.states["chat"], Sent::Failed);
        assert_eq!(cx.toast.as_ref().map(|t| t.text.as_str()), Some("No se pudo compartir"));
    }

    fn chat(id: &str) -> Chat {
        Chat { id: id.into(), name: id.into(), username: String::new(), avatar: String::new(), group: false, blocked: false }
    }

    fn ids(c: &[Chat]) -> String {
        c.iter().map(|c| c.id.as_str()).collect()
    }

    #[test]
    fn un_mensaje_no_mueve_la_lista() {
        let shown = ["a", "b", "c"].map(chat);
        assert_eq!(ids(&refreshed(&shown, ["c", "n", "a", "b", "m"].map(chat).into())), "abcnm");
        assert_eq!(ids(&refreshed(&shown, ["c", "a"].map(chat).into())), "ac");
        assert_eq!(ids(&refreshed(&[], ["c", "a"].map(chat).into())), "ca");
    }

    #[test]
    fn a_varios_de_una_vez() {
        let ctx = Context::default();
        crate::install(&ctx);
        let mut cx = AppCtx::offline(&ctx);
        let mut s = SharePopup::default();
        s.open("Compartir", "", Share::Comment { video_id: "1".into(), comment_id: "2".into() }, &cx);
        s.chats = ["a", "b", "c", "d"].map(chat).into();
        s.picked = ["d", "a", "b"].map(String::from).into();
        s.send_picked(&cx);
        assert!(s.picked.is_empty() && !s.states.contains_key("c"));
        assert!(["a", "b", "d"].iter().all(|id| s.states[*id] == Sent::Waiting));
        (s.what, s.open) = (None, false);
        let limit = std::time::Instant::now() + Duration::from_secs(10);
        while s.sent.lock().unwrap().len() < 3 && std::time::Instant::now() < limit {
            std::thread::sleep(Duration::from_millis(20));
        }
        let sent = s.sent.lock().unwrap().clone();
        assert_eq!(sent.len(), 3);
        for (id, chat) in sent {
            s.event(&Event::Dm(DmEvent::SendResult { conv_id: chat, client_id: id, ok: true, error: String::new() }), &mut cx);
        }
        assert!(["a", "b", "d"].iter().all(|id| s.states[*id] == Sent::Done));
    }
}
