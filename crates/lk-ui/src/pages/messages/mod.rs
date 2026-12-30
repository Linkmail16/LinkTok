mod bubble;
mod bubbles;
mod card;
mod cards;
mod chat;
mod demo;
mod events;
mod input;
mod kit;
mod list;
mod many;
mod model;
mod panel;
mod peek;
mod people;
mod preview;
mod row;
pub(crate) mod stickers;
mod streak;
mod viewer;
mod when;

use crate::app::{AppCtx, Go, Page};
use crate::clients::Event;
use crate::components::{Avatar, LkButton, LkInput, Modal, Popup, at};
use crate::images::dm_photo;
use crate::shared::{Share, SharePopup, UserCard};
use crate::text::{self, Bold, Regular};
use crate::theme::{rgb, theme};
use bubbles::BubblePicker;
use cards::CardComposer;
use chat::Scroll;
use crossbeam_channel::{Receiver, Sender};
use egui::{Align2, Color32, Id, Key, Rect, Sense, Ui, pos2, vec2};
use input::Composer;
use kit::{Entry, MenuLook, act, menu_question, menu_rows};
use list::ChatList;
use lk_dm::{Conversation, Kind, Member, Message, TypingUser};
use lk_lang::tr;
use lk_model::User;
use model::{Status, Thread, can_forward, full, or, preview, toggle_reaction};
use panel::{Panel, PanelAct};
use peek::Peeks;
use people::{Asked, Choice, PeoplePicker, Person};
use row::Act;
use std::collections::VecDeque;
use std::path::PathBuf;
use std::time::Duration;
use viewer::{ClipViewer, Listener, PhotoViewer, SharedVideos};

pub(crate) fn new(cx: &mut AppCtx) -> Box<dyn Page> {
    let mut page = Messages::default();
    page.sync(cx);
    Box::new(page)
}

struct Reply {
    m: Message,
    preview: String,
    image: String,
    name: String,
}

#[derive(Clone, Debug, PartialEq)]
struct WhisperTo {
    uids: Vec<String>,
    except: bool,
    name: String,
}

enum Picked {
    Attach(String, Vec<PathBuf>),
    GroupPhoto(String, PathBuf),
    Background(String, PathBuf),
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum Link {
    Gif,
    Invite,
}

#[derive(Default)]
struct ChatMenu {
    popup: Popup,
    conv: Option<Conversation>,
    at: Option<Rect>,
    confirm: Option<ChatDo>,
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum ChatDo {
    Mark,
    Info,
    Read,
    Pin,
    Mute,
    Background,
    NoBackground,
    Block,
    Delete,
}

#[derive(Default)]
struct MsgMenu {
    popup: Popup,
    m: Option<Message>,
    local: Option<PathBuf>,
    confirm: Option<MsgDo>,
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum MsgDo {
    Copy,
    Forward,
    Translate,
    SavePhoto,
    SaveClip,
    Readers,
    Whisper,
    Sticker,
    Star,
    Pin,
    Recall,
    Delete,
}

const QUICK: [&str; 6] = ["❤️", "😂", "😮", "😢", "😡", "👍"];
const DAY_MS: i64 = 24 * 3_600_000;

struct Messages {
    active: bool,
    watching: bool,
    engaged: bool,
    had_focus: bool,
    conv_id: String,
    conv: Conversation,
    wanted: String,
    list: ChatList,
    thread: Thread,
    scroll: Scroll,
    has_more: bool,
    cursor: String,
    loading: bool,
    stalled: bool,
    opening: i32,
    error: String,
    relabeling: bool,
    jump: Option<(String, u32)>,
    flash: Option<(String, f64)>,
    peer_read: i64,
    typing: bool,
    typing_people: Vec<TypingUser>,
    members: Vec<Member>,
    pins: Vec<Message>,
    reply: Option<Reply>,
    whisper: Option<WhisperTo>,
    accept_confirm: bool,
    accepting: bool,
    accept_error: String,
    input: Composer,
    quick: input::Quick,
    peeks: Peeks,
    previews: preview::Previews,

    chat_menu: ChatMenu,
    marked: many::Marked,
    msg_menu: MsgMenu,
    picker: Popup,
    picker_for: String,
    picker_shut: (String, f64),
    panel: Panel,
    docked: bool,
    people: PeoplePicker,
    bubbles: BubblePicker,
    cards: CardComposer,
    forward: SharePopup,
    mention: UserCard,
    link: Option<Link>,
    link_text: String,
    invites: VecDeque<String>,
    readers: Option<Vec<User>>,
    drafts: std::collections::HashMap<String, input::Draft>,
    readers_wanted: Option<String>,
    seen: row::Seen,
    streak: streak::Restore,
    photo: PhotoViewer,
    clip: ClipViewer,
    videos: SharedVideos,
    listener: Listener,
    picked: (Sender<Picked>, Receiver<Picked>),
}

impl Default for Messages {
    fn default() -> Self {
        Self {
            active: false,
            watching: false,
            engaged: false,
            had_focus: false,
            conv_id: String::new(),
            conv: Conversation::default(),
            wanted: String::new(),
            list: ChatList::default(),
            thread: Thread::default(),
            scroll: Scroll::default(),
            has_more: false,
            cursor: String::new(),
            loading: false,
            stalled: false,
            opening: 0,
            error: String::new(),
            relabeling: false,
            jump: None,
            flash: None,
            peer_read: 0,
            typing: false,
            typing_people: Vec::new(),
            members: Vec::new(),
            pins: Vec::new(),
            reply: None,
            whisper: None,
            accept_confirm: false,
            accepting: false,
            accept_error: String::new(),
            input: Composer::default(),
            quick: Default::default(),
            peeks: Peeks::default(),
            previews: Default::default(),
            chat_menu: ChatMenu::default(),
            marked: Default::default(),
            msg_menu: MsgMenu::default(),
            picker: Popup::default(),
            picker_for: String::new(),
            picker_shut: Default::default(),
            panel: Panel::default(),
            docked: false,
            people: PeoplePicker::default(),
            bubbles: BubblePicker::default(),
            cards: CardComposer::default(),
            forward: SharePopup::default(),
            mention: UserCard::default(),
            link: None,
            link_text: String::new(),
            invites: VecDeque::new(),
            readers: None,
            drafts: Default::default(),
            readers_wanted: None,
            seen: Default::default(),
            streak: Default::default(),
            photo: PhotoViewer::default(),
            clip: ClipViewer::default(),
            videos: SharedVideos::default(),
            listener: Listener::default(),
            picked: crossbeam_channel::unbounded(),
        }
    }
}

impl Messages {
    fn open(&mut self, id: &str, cx: &mut AppCtx) {
        if id == self.conv_id || id.is_empty() {
            self.engaged |= !id.is_empty();
            return;
        }
        let dm = &cx.clients.dm;
        let Some(conv) = dm.conversation(id) else {
            self.wanted = id.into();
            return;
        };
        self.uncover(cx);
        let dm = &cx.clients.dm;
        self.wanted.clear();
        self.leave_draft();
        self.conv_id = id.into();
        self.start(conv);
        if let Some(d) = self.drafts.remove(id) {
            self.input.resume(d);
        }
        self.show_sending();
        if self.conv.is_group {
            dm.fetch_group_members(id);
        }
        dm.fetch_pins(id);
        self.typing = dm.is_typing(id);
        dm.fetch_read_index(id);
        self.loading = true;
        dm.fetch_messages(id, "", self.opening);
        self.watching = false;
        self.engaged = true;
        self.watch(cx);
        cx.ctx.request_repaint();
    }

    fn leave_draft(&mut self) {
        if let Some(d) = self.input.draft().filter(|_| !self.conv_id.is_empty()) {
            self.drafts.insert(self.conv_id.clone(), d);
        }
    }

    fn uncover(&mut self, cx: &mut AppCtx) {
        if self.videos.is_open() {
            self.videos.close(cx);
        }
        (self.photo, self.clip) = Default::default();
    }

    fn start(&mut self, conv: Conversation) {
        self.msg_menu.popup.close();
        (self.msg_menu.m, self.msg_menu.confirm) = (None, None);
        (self.link, self.readers) = (None, None);
        self.cards.close();
        self.people.forget_whisper();
        self.input.plus.close();
        self.input.stickers.close();
        self.peer_read = conv.peer_read;
        self.conv = conv;
        self.thread.clear();
        self.scroll = Scroll::default();
        (self.reply, self.whisper, self.jump, self.flash) = (None, None, None, None);
        self.input.reset();
        self.members.clear();
        self.panel.hide();
        self.pins.clear();
        self.seen = Default::default();
        self.readers_wanted = None;
        self.picker.close();
        self.picker_for.clear();
        (self.accept_confirm, self.accepting) = (false, false);
        self.accept_error.clear();
        self.typing_people.clear();
        (self.has_more, self.stalled, self.relabeling) = (false, false, false);
        self.cursor.clear();
        self.error.clear();
        self.opening += 1;
        self.input.focus = true;
    }

    fn close(&mut self, cx: &AppCtx) {
        self.conv_id.clear();
        self.conv = Conversation::default();
        self.thread.clear();
        self.panel.hide();
        self.watch(cx);
    }

    fn watch(&mut self, cx: &AppCtx) {
        if std::mem::replace(&mut self.had_focus, cx.focused) != cx.focused {
            self.engaged = cx.focused && (self.engaged || self.conv.unread == 0);
        }
        let now = self.active && !self.conv_id.is_empty() && cx.focused && self.engaged;
        if now != self.watching {
            self.watching = now;
            if !crate::dev::hooks().testing {
                cx.clients.dm.set_active_conversation(if now { &self.conv_id } else { "" });
            }
        }
    }

    fn sync(&mut self, cx: &mut AppCtx) {
        self.list.sync(&mut self.marked, cx);
        if !self.conv_id.is_empty()
            && let Some(c) = cx.clients.dm.conversation(&self.conv_id)
        {
            self.conv = c;
            self.seen.due = Some(cx.ctx.time() + 1.2);
        }
        if !self.wanted.is_empty() {
            let id = std::mem::take(&mut self.wanted);
            self.open(&id, cx);
        }
    }

    fn pick(&mut self, id: &str, cx: &mut AppCtx) {
        let h = crate::dev::hooks();
        if h.testing && h.me.is_empty() && !self.list.allowed.contains(id) {
            println!("dev: ese chat no se abre en las pruebas");
            return;
        }
        self.open(id, cx);
    }

    fn is_pinned(&self, id: &str) -> bool {
        self.pins.iter().any(|m| m.id == id)
    }

    fn load_more(&mut self, cx: &AppCtx) {
        if !self.loading && self.has_more && !self.conv_id.is_empty() {
            self.loading = true;
            cx.clients.dm.fetch_messages(&self.conv_id, &self.cursor, self.opening);
        }
    }

    fn jump_to(&mut self, id: &str, cx: &mut AppCtx) {
        if id.is_empty() {
            return;
        }
        if let Some(i) = self.thread.find(id) {
            self.jump = None;
            self.scroll.go_to(self.thread.rows[i].n);
            self.flash = Some((id.into(), cx.ctx.time()));
            cx.ctx.request_repaint();
            return;
        }
        if !self.has_more {
            self.jump = None;
            cx.toast(tr!("No se encontró el mensaje original"), "");
            return;
        }
        self.jump = Some((id.into(), 0));
        self.load_more(cx);
    }

    fn continue_jump(&mut self, cx: &mut AppCtx) {
        let Some((id, pages)) = self.jump.clone() else { return };
        if self.thread.find(&id).is_some() || !self.has_more {
            return self.jump_to(&id, cx);
        }
        if pages >= 25 {
            self.jump = None;
            cx.toast(tr!("No se encontró el mensaje original"), "");
            return;
        }
        self.jump = Some((id, pages + 1));
        self.load_more(cx);
    }

    fn start_reply(&mut self, i: usize) {
        let Some(r) = self.thread.rows.get(i).filter(|r| r.can_act()) else { return };
        let (preview, image) = preview(&r.m);
        let name = or(r.sender(), &self.conv.name).to_owned();
        self.reply = Some(Reply { m: r.m.clone(), preview, image, name });
        self.input.focus = true;
    }

    fn toggle_reaction(&mut self, i: usize, emoji: &str, cx: &mut AppCtx) {
        let Some(r) = self.thread.rows.get(i).filter(|r| r.can_act()) else { return };
        if !input::connected(cx) {
            return cx.toast(tr!("Sin conexión con el servidor de mensajes"), "alert");
        }
        let (now, send) = toggle_reaction(&r.m.reactions, emoji);
        let (id, client) = (r.m.id.clone(), r.m.client_id.clone());
        act(cx, "reacción", |dm| {
            for (key, remove) in &send {
                dm.react(&self.conv_id, &id, &client, key, *remove);
            }
        });
        self.thread.set_reactions(&id, now, true);
    }

    fn do_act(&mut self, a: Act, cx: &mut AppCtx) {
        match a {
            Act::Reply(i) => self.start_reply(i),
            Act::React(i, emoji) => self.toggle_reaction(i, &emoji, cx),
            Act::Picker(i, r) => {
                let Some(id) = self.thread.rows.get(i).map(|r| r.m.id.clone()) else { return };
                if self.picker_shut.0 == id && cx.ctx.time() - self.picker_shut.1 < 0.4 {
                    return;
                }
                self.picker_for = id;
                self.picker.open_at(&cx.ctx, pos2(r.center().x - 127.0, r.top() - 54.0));
            }
            Act::Menu(i, r) => self.open_msg_menu(i, Ok(r), cx),
            Act::MenuAt(i, at) => self.open_msg_menu(i, Err(at), cx),
            Act::Jump(id) => self.jump_to(&id, cx),
            Act::Video(id) => self.open_video(&id, None, cx),
            Act::Photo(i) => {
                let Some(r) = self.thread.rows.get(i) else { return };
                if r.m.no_address() && r.local.is_none() {
                    cx.clients.dm.refresh_message(&self.conv_id, &r.m.id);
                } else {
                    self.photo.open(&r.m.media, r.local.as_deref(), &cx.ctx);
                }
            }
            Act::Clip(i) => {
                if let Some(r) = self.thread.rows.get(i) {
                    let (m, local) = (r.m.clone(), r.local.clone());
                    self.clip.open(&self.conv_id, &m, local, cx);
                }
            }
            Act::Read(i) => {
                if let Some(r) = self.thread.rows.get(i) {
                    self.cards.read(&r.m, !r.m.mine && !self.conv.request);
                }
            }
            Act::Mention(uid, name) => {
                let u = self.members.iter().find(|m| m.user.uid == uid).map(|m| m.user.clone()).unwrap_or_default();
                self.mention.open(&uid, &u.username, or(&u.nickname, &name), &u.avatar, cx);
            }
            Act::Restore(days, before) => self.streak.ask(&self.conv, days, before),
            Act::Seen => self.readers = Some(self.seen.by.clone()),
            Act::Link(url) => cx.go(Go::Link(url)),
            Act::Preview(url) => self.previews.ask(&url),
            Act::Sound(id) => self.listener.toggle(&id, cx),
            Act::Go(to) => cx.go(to),
        }
    }

    fn open_video(&mut self, id: &str, shared: Option<&[Message]>, cx: &mut AppCtx) {
        let list: Vec<&Message> = match shared {
            Some(l) => l.iter().collect(),
            None => self.thread.rows.iter().map(|r| &r.m).collect(),
        };
        self.videos.open(id, &list, shared.is_some(), &self.conv, cx);
        self.input.stickers.close();
        self.quick = Default::default();
        self.listener.pause();
        if self.videos.wants_older() {
            self.seek_older(cx);
        }
    }

    fn seek_older(&mut self, cx: &AppCtx) {
        if self.videos.seek(self.has_more, cx) {
            self.load_more(cx);
        }
    }

    fn new_group(&mut self, first: Option<Person>, cx: &AppCtx) {
        let c = Choice {
            title: tr!("Nuevo grupo").into(),
            action: tr!("Crear grupo"),
            ask_name: true,
            picked: first.into_iter().collect(),
            ..Choice::new(Asked::Group)
        };
        self.people.choose(c, cx);
    }

    fn whisper_pick(&mut self, except: bool, cx: &AppCtx) {
        let people = self.members.iter().map(Person::from).collect();
        let title = if except { tr!("Ocultar el mensaje a…") } else { tr!("Susurrar a…") };
        self.people.choose(Choice { title: title.into(), people: Some(people), ..Choice::new(Asked::Whisper { except }) }, cx);
    }

    fn chosen(&mut self, asked: Asked, who: Vec<Person>, name: &str, cx: &mut AppCtx) {
        let uids: Vec<String> = who.iter().map(|p| p.uid.clone()).collect();
        match asked {
            Asked::Chat => act(cx, "abrir un chat", |dm| dm.open_chat_with(&uids[0])),
            Asked::Group => {
                cx.toast(tr!("Creando el grupo…"), "users");
                act(cx, "crear un grupo", |dm| dm.create_group(&uids, name));
            }
            Asked::Add { conv_id } => act(cx, "añadir personas", |dm| dm.add_members(&conv_id, &uids)),
            Asked::Whisper { except } => {
                let name = who.iter().map(|p| p.name().to_owned()).collect::<Vec<_>>().join(", ");
                self.whisper = Some(WhisperTo { uids, except, name });
                self.input.focus = true;
            }
        }
    }

    fn ask_file(&self, title: &str, cx: &AppCtx, wrap: impl FnOnce(PathBuf) -> Picked + Send + 'static) {
        let (tx, wake) = (self.picked.0.clone(), cx.clients.wake.clone());
        lk_desktop::dialogs::pick_file(kit::window(), title, lk_desktop::dialogs::IMAGES, move |f| {
            let _ = tx.send(wrap(f));
            wake();
        });
    }

    fn ask_media(&self, cx: &AppCtx) {
        let (tx, wake, conv) = (self.picked.0.clone(), cx.clients.wake.clone(), self.conv_id.clone());
        lk_desktop::dialogs::pick_files(kit::window(), tr!("Adjuntar fotos y videos"), lk_desktop::dialogs::MEDIA, move |f| {
            let _ = tx.send(Picked::Attach(conv, f));
            wake();
        });
    }

    fn ask_background(&self, conv_id: &str, cx: &AppCtx) {
        let id = conv_id.to_owned();
        self.ask_file(tr!("Fondo del chat"), cx, move |f| Picked::Background(id, f));
    }

    fn take_picked(&mut self, cx: &mut AppCtx) {
        while let Ok(p) = self.picked.1.try_recv() {
            match p {
                Picked::Attach(conv, _) if conv != self.conv_id => {}
                Picked::Attach(_, files) => {
                    if self.add_files(&files, cx) == 0 {
                        cx.toast(tr!("Solo se pueden adjuntar fotos y videos"), "alert");
                    }
                }
                Picked::GroupPhoto(id, file) => {
                    cx.toast(tr!("Subiendo la foto…"), "camera");
                    self.panel.photo_busy(&id);
                    act(cx, "foto del grupo", |dm| dm.set_group_photo(&id, &file));
                }
                Picked::Background(id, file) => {
                    cx.toast(tr!("Subiendo el fondo…"), "camera");
                    act(cx, "fondo del chat", |dm| dm.set_background(&id, Some(&file)));
                }
            }
        }
    }

    fn open_chat_menu(&mut self, id: &str, at: Result<Rect, egui::Pos2>, cx: &AppCtx) {
        let Some(c) = cx.clients.dm.conversation(id).or_else(|| self.list.find(id)) else { return };
        let menu = &mut self.chat_menu;
        let same = menu.popup.is_open() && menu.conv.as_ref().is_some_and(|m| m.id == c.id);
        (menu.conv, menu.confirm) = (Some(c), None);
        match at {
            Ok(_) if same => menu.popup.close(),
            Ok(r) => {
                menu.popup.close();
                menu.popup.open(&cx.ctx);
                menu.at = Some(r.with_max_y(r.bottom() - 4.0));
            }
            Err(p) => {
                menu.popup.open_at(&cx.ctx, p);
                menu.at = Some(Rect::from_min_size(p, egui::Vec2::ZERO));
            }
        }
    }

    fn chat_menu_ui(&mut self, cx: &mut AppCtx) {
        let ctx = cx.ctx.clone();
        let menu = &mut self.chat_menu;
        let (Some(c), Some(at)) = (menu.conv.clone(), menu.at) else { return };
        let confirm = menu.confirm;
        let t = theme();
        let items = chat_items(&c);
        menu.popup.width(kit::menu_width(&ctx, &items, 236.0));
        let picked = menu.popup.show(&ctx, at, crate::components::Side::BelowRight, |ui| match confirm {
            Some(what) => {
                let delete = what == ChatDo::Delete;
                let question = if !delete {
                    block_question(&c)
                } else if c.is_group {
                    tr!("¿Eliminar este chat? Se borra solo para ti; seguirás en el grupo.").into()
                } else {
                    tr!("¿Eliminar este chat? Se borra solo para ti; la otra persona lo conserva.").into()
                };
                let label = if delete { tr!("Eliminar") } else { tr!("Bloquear") };
                menu_question(ui, &question, label, (rgb(0xe5394a), rgb(0xff4d5e)), (Color32::TRANSPARENT, t.surface_hi))
                    .map(|yes| (what, Some(yes)))
            }
            None => menu_rows(ui, MenuLook::chat(), &items).map(|d| (d, None)),
        });
        if !menu.popup.is_open() {
            (menu.conv, menu.confirm) = (None, None);
        }
        match picked.flatten() {
            Some((_, Some(false))) => self.chat_menu.confirm = None,
            Some((what, None)) if what == ChatDo::Delete || (what == ChatDo::Block && !c.blocked) => self.chat_menu.confirm = Some(what),
            Some((what, _)) => {
                self.chat_menu.popup.close();
                self.chat_do(what, &c, cx);
            }
            None => {}
        }
    }

    fn chat_do(&mut self, what: ChatDo, c: &Conversation, cx: &mut AppCtx) {
        let id = c.id.as_str();
        match what {
            ChatDo::Info => {
                self.pick(id, cx);
                if self.conv_id == id {
                    self.panel.show(&self.conv, &self.members, "", cx);
                }
            }
            ChatDo::Mark => self.marked.start(id, self.list.all()),
            ChatDo::Read => act(cx, "marcar como leído", |dm| dm.mark_read(id)),
            ChatDo::Pin => act(cx, "fijar el chat", |dm| dm.set_pinned(id, !c.pinned)),
            ChatDo::Mute => act(cx, "silenciar el chat", |dm| dm.set_muted(id, !c.muted)),
            ChatDo::Background => self.ask_background(id, cx),
            ChatDo::NoBackground => act(cx, "quitar el fondo", |dm| dm.set_background(id, None)),
            ChatDo::Block => act(cx, "bloquear", |dm| dm.set_blocked(id, !c.blocked)),
            ChatDo::Delete => act(cx, "eliminar el chat", |dm| dm.delete_chat(id)),
        }
    }

    fn open_msg_menu(&mut self, i: usize, at: Result<Rect, egui::Pos2>, cx: &AppCtx) {
        let Some(r) = self.thread.rows.get(i) else { return };
        let width = kit::menu_width(&cx.ctx, &self.msg_items(&r.m, cx), 236.0);
        let menu = &mut self.msg_menu;
        menu.popup.width(width);
        (menu.m, menu.local, menu.confirm) = (Some(r.m.clone()), r.local.clone(), None);
        menu.popup.open_at(&cx.ctx, at.map_or_else(|p| p, |button| pos2(button.left() - width / 2.0, button.bottom() + 4.0)));
    }

    fn msg_items(&self, m: &Message, cx: &AppCtx) -> Vec<Entry<MsgDo>> {
        let group = self.conv.is_group;
        let pinned = self.is_pinned(&m.id);
        let sticker = lk_dm::sticker_from_card(&m.sticker_card);
        let favorite = sticker.as_ref().is_some_and(|s| cx.clients.dm.is_favorite_sticker(&s.id));
        let whisper = m.whisper.as_ref().is_some_and(|w| !w.text.is_empty());
        let recall = m.mine && when::now_ms() - m.time < DAY_MS;
        let all = [
            (m.kind == Kind::Text, (MsgDo::Copy, "link", tr!("Copiar texto"), false)),
            (can_forward(m) && !whisper, (MsgDo::Forward, "forward", tr!("Reenviar"), false)),
            (m.kind == Kind::Text, (MsgDo::Translate, "translate", tr!("Traducir"), false)),
            (m.kind == Kind::Image, (MsgDo::SavePhoto, "download", tr!("Guardar foto"), false)),
            (m.kind == Kind::Clip, (MsgDo::SaveClip, "download", tr!("Guardar video"), false)),
            (group && m.mine, (MsgDo::Readers, "users", tr!("Quién lo vio"), false)),
            (group && !m.mine, (MsgDo::Whisper, "eye", tr!("Responder en susurro"), false)),
            (!m.sticker_card.is_empty(), (MsgDo::Sticker, "smile", tr!("Enviar este sticker"), false)),
            (
                sticker.is_some(),
                (MsgDo::Star, "star", if favorite { tr!("Quitar de favoritos") } else { tr!("Agregar a favoritos") }, false),
            ),
            (!whisper || pinned, (MsgDo::Pin, "pin", if pinned { tr!("Desfijar") } else { tr!("Fijar en el chat") }, false)),
            (recall, (MsgDo::Recall, "repeat", tr!("Anular envío"), true)),
            (true, (MsgDo::Delete, "trash", tr!("Eliminar para mí"), true)),
        ];
        all.into_iter().filter(|(on, _)| *on).map(|(_, i)| i).collect()
    }

    fn msg_menu_ui(&mut self, cx: &mut AppCtx) {
        let Some(m) = self.msg_menu.m.clone() else { return };
        let t = theme();
        let items = self.msg_items(&m, cx);
        let confirm = self.msg_menu.confirm;
        let ctx = cx.ctx.clone();
        let picked = self.msg_menu.popup.show(&ctx, Rect::NOTHING, crate::components::Side::Point, |ui| match confirm {
            Some(what) => {
                let (question, label) = if what == MsgDo::Recall {
                    (tr!("¿Anular el envío? El mensaje desaparecerá para todos en el chat."), tr!("Anular⟦el envío de un mensaje⟧"))
                } else {
                    (tr!("¿Eliminar este mensaje para ti? Los demás lo seguirán viendo."), tr!("Eliminar"))
                };
                menu_question(ui, question, label, (t.accent, t.accent_hover), (t.surface_hi, t.surface_hover)).map(|yes| (what, Some(yes)))
            }
            None => menu_rows(ui, MenuLook::message(), &items).map(|d| (d, None)),
        });
        match picked.flatten() {
            Some((what @ (MsgDo::Recall | MsgDo::Delete), None)) => self.msg_menu.confirm = Some(what),
            Some((what, yes)) => {
                self.msg_menu.popup.close();
                if yes != Some(false) {
                    self.msg_do(what, &m, cx);
                }
            }
            None => {}
        }
        if !self.msg_menu.popup.is_open() {
            (self.msg_menu.m, self.msg_menu.confirm) = (None, None);
        }
    }

    fn msg_do(&mut self, what: MsgDo, m: &Message, cx: &mut AppCtx) {
        let conv = self.conv_id.clone();
        match what {
            MsgDo::Copy => cx.copy_text(&m.text.replace(['\u{2068}', '\u{2069}'], ""), tr!("Mensaje copiado")),
            MsgDo::Forward => self.forward.open(tr!("Reenviar a"), "", Share::Message(Box::new(m.clone())), cx),
            MsgDo::Translate => cx.clients.dm.translate_message(&m.id, &m.text),
            MsgDo::SavePhoto => {
                let (url, key) = full(&m.media);
                cx.clients.dm.save_photo(url, key, &cx.media.downloads_dir());
            }
            MsgDo::SaveClip => {
                let local = self.msg_menu.local.clone();
                viewer::save_clip(&conv, m, local.as_deref(), cx);
            }
            MsgDo::Readers => {
                self.readers_wanted = Some(m.id.clone());
                cx.clients.dm.fetch_readers(&conv, &m.id, m.index);
            }
            MsgDo::Whisper => {
                if let Some(i) = self.thread.find(&m.id) {
                    self.start_reply(i);
                }
                self.whisper =
                    Some(WhisperTo { uids: vec![m.sender.clone()], except: false, name: or(&m.sender_name, &m.sender_username).into() });
            }
            MsgDo::Sticker if self.whisper.is_some() => cx.toast(tr!("Los stickers no se pueden mandar en susurro"), "alert"),
            MsgDo::Sticker => self.send_extra("sticker", cx, |dm| dm.send_sticker(&conv, &m.sticker_card)),
            MsgDo::Star => {
                if let Some(s) = lk_dm::sticker_from_card(&m.sticker_card) {
                    act(cx, "sticker favorito", |dm| dm.toggle_favorite_sticker(&s));
                }
            }
            MsgDo::Pin => {
                let on = !self.is_pinned(&m.id);
                act(cx, "fijar un mensaje", |dm| dm.set_message_pinned(&conv, &m.id, on));
            }
            MsgDo::Recall => act(cx, "anular un envío", |dm| dm.recall_message(&conv, &m.id)),
            MsgDo::Delete => act(cx, "eliminar un mensaje", |dm| dm.delete_message(&conv, &m.id)),
        }
    }

    fn picker_ui(&mut self, page: Rect, cx: &mut AppCtx) {
        if !self.picker.is_open() {
            return;
        }
        let ctx = cx.ctx.clone();
        let mut chosen = None;
        let wheel = ctx.input(|i| i.smooth_scroll_delta().y != 0.0);
        self.picker.width(254.0).style(5.0, 24.0);
        self.picker.show_filled(&ctx, page, crate::components::Side::Point, theme().surface_hi, |ui| {
            let (r, _) = ui.allocate_exact_size(vec2(ui.available_width(), 38.0), Sense::hover());
            for (i, emoji) in QUICK.into_iter().enumerate() {
                let b = Rect::from_min_size(pos2(r.left() + 3.0 + i as f32 * 40.0, r.top()), vec2(38.0, 38.0));
                let hit = crate::components::touch_as(ui, b, i);
                let k = crate::anim::value(ui.ctx(), hit.id, if hit.hovered() { 1.15 } else { 1.0 }, 90, crate::anim::Ease::Linear);
                if hit.hovered() {
                    ui.painter().circle_filled(b.center(), 19.0 * k, theme().tint);
                }
                text::draw(ui.painter(), b.center(), Align2::CENTER_CENTER, emoji, text::font(22.0 * k, Regular), theme().text);
                if hit.clicked() {
                    chosen = Some(emoji);
                }
            }
        });
        if let Some(emoji) = chosen {
            if let Some(i) = self.thread.find(&self.picker_for) {
                self.toggle_reaction(i, emoji, cx);
            }
            self.picker.close();
        } else if wheel {
            self.picker.close();
        }
        if !self.picker.is_open() {
            self.picker_shut = (std::mem::take(&mut self.picker_for), ctx.time());
        }
    }

    fn link_ui(&mut self, cx: &mut AppCtx) {
        let Some(kind) = self.link else { return };
        let mut open = true;
        let mut send = false;
        Modal::new("enlace").width(400.0).show(&cx.ctx.clone(), &mut open, |ui| {
            let gif = kind == Link::Gif;
            let w = ui.available_width();
            text::Text::new(if gif { tr!("Enviar un GIF") } else { tr!("Compartir la invitación de un grupo") })
                .size(17.0)
                .weight(Bold)
                .show(ui);
            ui.add_space(14.0);
            let first = self.link_text.is_empty() && !ui.memory(|m| m.focused().is_some());
            let r = LkInput::new(&mut self.link_text)
                .hint(if gif { tr!("https://…  (enlace del GIF)") } else { tr!("Enlace del grupo") })
                .width(w)
                .show(ui);
            if first {
                r.request_focus();
            }
            send = r.lost_focus() && ui.input(|i| i.key_pressed(Key::Enter));
            ui.add_space(14.0);
            send |= ui.add(LkButton::new(tr!("Enviar")).width(w)).clicked();
        });
        let link = self.link_text.trim().to_owned();
        if send && !link.is_empty() {
            open = false;
            let conv = self.conv_id.clone();
            match kind {
                Link::Gif => self.send_extra("gif", cx, |dm| dm.send_gif(&conv, &link, 200, 200)),
                Link::Invite => {
                    self.invites.push_back(conv);
                    cx.clients.dm.read_group_link(&link);
                }
            }
        }
        if !open {
            self.link = None;
        }
    }

    fn ask_seen(&mut self, cx: &AppCtx) {
        let now = cx.ctx.time();
        if self.thread.len() != self.seen.count {
            self.seen.count = self.thread.len();
            self.seen.due = Some(now + 1.2);
        }
        let Some(due) = self.seen.due else { return };
        if now < due {
            return cx.ctx.request_repaint_after(Duration::from_secs_f64(due - now));
        }
        self.seen.due = None;
        let mine = |r: &&model::Row| {
            r.m.mine && !r.is_system() && r.m.kind != Kind::Recalled && r.status == Status::Sent && !r.m.id.is_empty() && r.m.index > 0
        };
        let last = if self.conv.is_group && !self.conv.request { self.thread.rows.iter().take(60).find(mine) } else { None };
        let Some(m) = last.map(|r| &r.m) else {
            self.seen.id.clear();
            return self.seen.by.clear();
        };
        if m.id != self.seen.id {
            self.seen.id.clone_from(&m.id);
            self.seen.by.clear();
        }
        cx.clients.dm.fetch_readers(&self.conv_id, &m.id, m.index);
        self.seen.due = Some(now + 15.0);
        cx.ctx.request_repaint_after(Duration::from_secs(15));
    }

    fn readers_ui(&mut self, cx: &mut AppCtx) {
        let Some(people) = &self.readers else { return };
        let mut open = true;
        Modal::new("lectores").width(320.0).style(18.0, 16.0).show(&cx.ctx.clone(), &mut open, |ui| {
            let t = theme();
            let title = if people.is_empty() { tr!("Nadie lo ha visto todavía").into() } else { tr!("Visto por %n", n = people.len()) };
            text::Text::new(title).size(16.0).weight(Bold).show(ui);
            ui.add_space(12.0);
            let (r, _) = ui.allocate_exact_size(vec2(ui.available_width(), (people.len() as f32 * 48.0).min(360.0)), Sense::hover());
            at(ui, r, |ui| {
                ui.set_clip_rect(r);
                crate::components::List::new("lectores", people.len()).of(&self.seen.id).estimate(48.0).show(ui, |ui, i| {
                    let u = &people[i];
                    let (r, _) = ui.allocate_exact_size(vec2(ui.available_width(), 48.0), Sense::hover());
                    Avatar::new(&u.avatar).size(36.0).paint(ui.painter(), pos2(r.left() + 18.0, r.center().y), cx);
                    let name = or(or(&u.nickname, &u.username), tr!("…"));
                    text::elide(
                        ui.painter(),
                        pos2(r.left() + 46.0, r.center().y),
                        Align2::LEFT_CENTER,
                        name,
                        text::font(14.0, Regular),
                        t.text,
                        r.width() - 46.0,
                    );
                });
            });
        });
        if !open {
            self.readers = None;
        }
    }

    fn panel_act(&mut self, a: PanelAct, cx: &mut AppCtx) {
        match a {
            PanelAct::Add => {
                let exclude = self.panel.members().iter().map(|m| m.user.uid.clone()).collect();
                let asked = Asked::Add { conv_id: self.conv_id.clone() };
                self.people
                    .choose(Choice { title: tr!("Añadir personas").into(), action: tr!("Añadir"), exclude, ..Choice::new(asked) }, cx);
            }
            PanelAct::Chat(uid) => act(cx, "abrir un chat", |dm| dm.open_chat_with(&uid)),
            PanelAct::Bubble => self.bubbles.open(),
            PanelAct::Photo => {
                let id = self.conv_id.clone();
                self.ask_file(tr!("Foto del grupo"), cx, move |f| Picked::GroupPhoto(id, f));
            }
            PanelAct::Group => {
                let c = &self.conv;
                let who = Person {
                    uid: c.peer_uid.clone(),
                    username: c.username.clone(),
                    nickname: c.name.clone(),
                    avatar: c.avatar.clone(),
                    ..Default::default()
                };
                self.new_group(Some(who), cx);
            }
            PanelAct::Background => self.ask_background(&self.conv_id, cx),
            PanelAct::Found(id) => {
                if !self.docked {
                    self.panel.hide();
                }
                self.jump_to(&id, cx);
            }
            PanelAct::Post(id) => {
                let posts = self.panel.posts();
                self.open_video(&id, Some(&posts), cx);
            }
            PanelAct::PhotoOpen(m) => self.photo.open(&m.media, None, &cx.ctx),
            PanelAct::ClipOpen(m) => self.clip.open(&self.conv_id, &m, None, cx),
        }
    }
}

fn chat_items(c: &Conversation) -> Vec<Entry<ChatDo>> {
    let mut items = Vec::with_capacity(8);
    if c.is_group {
        items.push((ChatDo::Info, "users", tr!("Información del grupo"), false));
    }
    items.push((ChatDo::Mark, "list", tr!("Seleccionar"), false));
    if c.unread > 0 {
        items.push((ChatDo::Read, "check", tr!("Marcar como leído"), false));
    }
    items.push((ChatDo::Pin, "pin", if c.pinned { tr!("Desfijar") } else { tr!("Fijar arriba") }, false));
    items.push(if c.muted {
        (ChatDo::Mute, "bell", tr!("Activar notificaciones"), false)
    } else {
        (ChatDo::Mute, "bell-off", tr!("Silenciar⟦avisos de un chat⟧"), false)
    });
    items.push((ChatDo::Background, "camera", if c.has_background { tr!("Cambiar el fondo") } else { tr!("Poner un fondo") }, false));
    if c.has_background {
        items.push((ChatDo::NoBackground, "x", tr!("Quitar el fondo"), false));
    }
    if !c.is_group {
        items.push((ChatDo::Block, "ban", if c.blocked { tr!("Desbloquear") } else { tr!("Bloquear") }, !c.blocked));
    }
    items.push((ChatDo::Delete, "trash", tr!("Eliminar chat"), true));
    items
}

fn block_question(c: &Conversation) -> String {
    let who = if c.username.is_empty() { c.name.clone() } else { format!("@{}", c.username) };
    tr!("¿Bloquear a %1? No podrá enviarte mensajes ni ver tu contenido.", who)
}

impl Page for Messages {
    fn keep(&self) -> bool {
        true
    }

    fn active(&mut self, on: bool, cx: &mut AppCtx) {
        self.active = on;
        if on && self.list.is_empty() {
            cx.clients.dm.refresh_inbox();
        }
        if !on {
            self.marked.stop();
            self.listener.pause();
            self.engaged = false;
        } else if !self.engaged && self.conv.unread > 0 {
            self.uncover(cx);
            self.leave_draft();
            self.input.reset();
            self.close(cx);
        } else {
            self.engaged = true;
        }
        self.videos.active(on, cx);
        self.watch(cx);
    }

    fn goto(&mut self, to: &Go, cx: &mut AppCtx) {
        if let Go::Chat(id) = to {
            self.list.allowed.insert(id.clone());
            self.uncover(cx);
            self.open(id, cx);
        }
    }

    fn event(&mut self, e: &Event, cx: &mut AppCtx) {
        self.on_event(e, cx);
    }

    fn dev(&mut self, act: &str, cx: &mut AppCtx) -> Option<u32> {
        self.dev_step(act, cx)
    }

    fn ui(&mut self, ui: &mut Ui, cx: &mut AppCtx) {
        self.watch(cx);
        self.take_picked(cx);
        self.listener.tick(cx);
        let page = ui.max_rect();
        if self.videos.is_open() {
            self.quick_keys(ui);
            let high = self.quick_height();
            let above = page.with_max_y(page.bottom() - high);
            let seek = at(ui, above, |ui| self.videos.show(ui, &self.conv, cx));
            if high > 0.0 && self.videos.is_open() {
                self.quick_ui(ui, page.with_min_y(above.bottom()), cx);
            }
            if seek {
                self.seek_older(cx);
            }
            if !self.videos.is_open() {
                self.input.stickers.close();
                self.input.focus = true;
            }
            return;
        }
        self.ask_seen(cx);
        let narrow = page.width() < 760.0;
        self.docked = self.panel.is_open() && page.width() >= 960.0;
        let panel_w = if narrow { page.width() } else { 330.0 };
        let list_w = if narrow {
            page.width()
        } else if self.docked {
            300.0
        } else {
            (page.width() * 0.34).clamp(300.0, 360.0)
        };
        if !narrow || self.conv_id.is_empty() {
            let r = Rect::from_min_size(page.min, vec2(list_w, page.height()));
            at(ui, r, |ui| self.list_ui(ui, r, !narrow, cx));
        }
        if !narrow || !self.conv_id.is_empty() {
            let left = if narrow { page.left() } else { page.left() + list_w };
            let right = if self.docked { page.right() - panel_w } else { page.right() };
            let r = Rect::from_min_max(pos2(left, page.top()), pos2(right, page.bottom()));
            at(ui, r, |ui| {
                ui.set_clip_rect(r);
                self.chat_ui(ui, r, narrow, cx);
            });
        }
        if self.panel.is_open() {
            let r = Rect::from_min_max(pos2(page.right() - panel_w, page.top()), page.max);
            let mut acts = Vec::new();
            if self.docked {
                at(ui, r, |ui| self.panel.ui(ui, r, cx, &mut acts));
            } else {
                crate::components::overlay(&cx.ctx.clone(), "información del chat", egui::Order::Middle, r, |ui| {
                    ui.interact(r, Id::unique("tapa del panel"), Sense::click_and_drag());
                    self.panel.ui(ui, r, cx, &mut acts);
                });
            }
            for a in acts {
                self.panel_act(a, cx);
            }
        }

        let ctx = cx.ctx.clone();
        self.many_tick(cx);
        self.chat_menu_ui(cx);
        self.msg_menu_ui(cx);
        self.picker_ui(page, cx);
        if self.photo.is_open() {
            crate::components::overlay(&ctx, "foto del chat", egui::Order::Middle, page, |ui| self.photo.ui(ui, page, cx));
        }
        if self.clip.is_open() {
            crate::components::overlay(&ctx, "video del chat", egui::Order::Middle, page, |ui| self.clip.ui(ui, page, cx));
        }
        self.link_ui(cx);
        self.readers_ui(cx);
        self.streak.show(cx);
        self.bubbles.show(cx);
        if let Some(what) = self.cards.show(cx) {
            let conv = self.conv_id.clone();
            match what {
                cards::Made::Card { text, title, signature, design } => {
                    self.send_extra("card", cx, |dm| dm.send_card(&conv, &text, &title, &signature, design));
                }
                cards::Made::Banner { title, subtitle } => self.send_extra("card", cx, |dm| dm.send_banner(&conv, &title, &subtitle)),
            }
        }
        if let Some((asked, who, name)) = self.people.show(cx) {
            self.chosen(asked, who, &name, cx);
        }
        self.forward.show(&ctx, cx);
        self.mention.show(&ctx, cx);
        self.peeks.tidy(ctx.time());
    }
}

fn photo_urls(m: &lk_dm::Media) -> (String, String) {
    let (url, key) = full(m);
    (if url.is_empty() { String::new() } else { dm_photo(url, key) }, model::thumb(m))
}
