use super::kit::{act, escaped, put_centered};
use super::model::{or, thumb};
use super::{block_question, when};
use crate::app::{AppCtx, Go};
use crate::clients::Event;
use crate::components::{Avatar, FollowButton, IconButton, List, LkButton, LkInput, Spinner, Toggle, at, touch_as};
use crate::icons::Icon;
use crate::images::Img;
use crate::paint;
use crate::state::format_time;
use crate::text::{self, Bold, Regular, SemiBold, Text};
use crate::theme::{argb, theme};
use egui::{Align, Align2, Color32, CursorIcon, Key, Modifiers, Rect, Sense, Stroke, Ui, Vec2, pos2, vec2};
use lk_dm::{Conversation, Event as E, JoinRequest, Kind, Member, Message, Role};
use lk_lang::tr;
use std::collections::HashSet;
use std::time::Duration;

#[derive(Clone, Debug)]
pub enum PanelAct {
    Add,
    Chat(String),
    Bubble,
    Photo,
    Group,
    Background,
    Found(String),
    Post(String),
    PhotoOpen(Box<Message>),
    ClipOpen(Box<Message>),
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
enum Page {
    #[default]
    Main,
    Edit,
    Manage,
    Search,
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
enum Tab {
    #[default]
    Members,
    Posts,
    Media,
}

#[derive(Clone, Debug, PartialEq)]
enum Sure {
    Owner(String),
    Remove(String),
    Block,
    Leave,
    Dissolve,
}

#[derive(Clone, Copy, PartialEq)]
enum MemberDo {
    Profile,
    Chat,
    Admin,
    Owner,
    Remove,
}

const SCAN_PAGES: u32 = 8;

#[derive(Default)]
pub struct Panel {
    open: bool,
    page: Page,
    conv: Conversation,
    members: Vec<Member>,
    requests: Vec<JoinRequest>,
    direct: bool,
    loading: bool,
    busy: &'static str,
    pending: Vec<&'static str>,
    confirm: Option<(String, &'static str, Sure)>,
    menu_for: String,
    tab: Tab,
    scanned: Vec<Message>,
    scanned_ids: HashSet<String>,
    cursor: String,
    more: bool,
    scanning: bool,
    pages: u32,
    goal: usize,
    query: String,
    search_at: Option<f64>,
    focus: bool,
    name: String,
    description: String,
    nick: String,
    top: bool,
    nudge: f32,
}

fn name_of(m: &Member) -> &str {
    or(or(&m.group_nick, &m.user.nickname), or(&m.user.username, tr!("esta persona")))
}

impl Panel {
    pub fn is_open(&self) -> bool {
        self.open
    }

    pub fn on_main(&self) -> bool {
        self.page == Page::Main
    }

    pub fn members(&self) -> &[Member] {
        &self.members
    }

    pub fn photo_busy(&mut self, conv_id: &str) {
        if self.conv.id == conv_id {
            self.busy = "photo";
        }
    }

    pub fn posts(&self) -> Vec<Message> {
        self.scanned.iter().filter(|m| is_post(m)).cloned().collect()
    }

    pub fn show(&mut self, conv: &Conversation, known: &[Member], place: &str, cx: &AppCtx) {
        let fresh = !self.open || conv.id != self.conv.id;
        if fresh {
            *self = Self {
                more: true,
                members: known.to_vec(),
                tab: if conv.is_group { Tab::Members } else { Tab::Posts },
                ..Default::default()
            };
        }
        self.conv = conv.clone();
        self.direct = !place.is_empty();
        (self.busy, self.confirm) = ("", None);
        self.menu_for.clear();
        if conv.is_group {
            self.loading = self.members.is_empty();
            let dm = &cx.clients.dm;
            dm.fetch_group_members(&conv.id);
            dm.refresh_group(&conv.id);
            if self.admin() {
                dm.fetch_join_requests(&conv.id);
            }
        }
        self.open = true;
        self.top = true;
        let page = match place {
            "search" => Page::Search,
            "edit" => Page::Edit,
            "manage" => Page::Manage,
            _ => Page::Main,
        };
        self.go(page, cx);
        cx.ctx.request_repaint();
    }

    pub fn hide(&mut self) {
        *self = Self::default();
    }

    pub fn back(&mut self, cx: &AppCtx) {
        if self.can_go_back() { self.go(Page::Main, cx) } else { self.hide() }
    }

    fn can_go_back(&self) -> bool {
        self.page != Page::Main && (self.conv.is_group || !self.direct)
    }

    fn owner(&self) -> bool {
        self.conv.my_role == Some(Role::Owner)
    }

    fn admin(&self) -> bool {
        self.owner() || self.conv.my_role == Some(Role::Admin)
    }

    fn my_nick(&self) -> &str {
        self.members.iter().find(|m| m.me).map_or("", |m| &m.group_nick)
    }

    fn go(&mut self, page: Page, cx: &AppCtx) {
        self.page = page;
        match page {
            Page::Edit => {
                self.name = self.conv.name.clone();
                self.description = self.conv.description.clone();
                self.nick = self.my_nick().to_owned();
                (self.focus, self.top) = (true, true);
            }
            Page::Search => {
                self.query.clear();
                self.focus = true;
            }
            Page::Manage => self.top = true,
            Page::Main => {
                if self.tab != Tab::Members && self.count() < 12 {
                    self.scan(12, cx);
                }
            }
        }
    }

    fn shared(&self) -> Vec<&Message> {
        match self.tab {
            Tab::Members => Vec::new(),
            Tab::Posts => self.scanned.iter().filter(|m| is_post(m)).collect(),
            Tab::Media => self.scanned.iter().filter(|m| is_media(m)).collect(),
        }
    }

    fn results(&self) -> Vec<&Message> {
        let q = self.query.trim().to_lowercase();
        if q.is_empty() {
            return Vec::new();
        }
        self.scanned.iter().filter(|m| m.kind != Kind::System && m.text.to_lowercase().contains(&q)).collect()
    }

    fn count(&self) -> usize {
        if self.page == Page::Search { self.results().len() } else { self.shared().len() }
    }

    fn scan(&mut self, more: usize, cx: &AppCtx) {
        if self.scanning || !self.more || self.conv.id.is_empty() {
            return;
        }
        (self.goal, self.pages, self.scanning) = (self.count() + more, SCAN_PAGES, true);
        cx.clients.dm.scan_history(&self.conv.id, &self.cursor);
    }

    fn changes(&self) -> Vec<&'static str> {
        let (n, d, k) = (self.name.trim(), self.description.trim(), self.nick.trim());
        let all = [
            ("name", !n.is_empty() && n != self.conv.name),
            ("description", d != self.conv.description),
            ("nickname", k != self.my_nick()),
        ];
        all.into_iter().filter(|c| c.1).map(|c| c.0).collect()
    }

    fn save(&mut self, cx: &AppCtx) {
        self.pending = self.changes();
        if self.pending.is_empty() {
            return self.go(Page::Main, cx);
        }
        self.busy = "edit";
        let (id, todo) = (&self.conv.id, &self.pending);
        act(cx, "datos del grupo", |dm| {
            for what in todo {
                match *what {
                    "name" => dm.set_group_name(id, self.name.trim()),
                    "description" => dm.set_group_description(id, self.description.trim()),
                    _ => dm.set_group_nickname(id, self.nick.trim()),
                }
            }
        });
    }

    fn member_items(&self, m: &Member, cx: &AppCtx) -> Vec<(MemberDo, &'static str, &'static str, bool)> {
        let mut out = Vec::new();
        if !m.user.username.is_empty() {
            out.push((MemberDo::Profile, "user", tr!("Ver perfil"), false));
        }
        if cx.state.relation_of(&m.user.uid, m.user.relation) != 2 {
            out.push((MemberDo::Chat, "message", tr!("Enviar mensaje"), false));
        }
        if self.owner() && m.role != Role::Owner {
            out.push((
                MemberDo::Admin,
                "shield",
                if m.role == Role::Admin { tr!("Quitar administrador") } else { tr!("Hacer administrador") },
                false,
            ));
            out.push((MemberDo::Owner, "star", tr!("Pasarle el grupo"), false));
        }
        if m.role != Role::Owner && (self.owner() || (self.admin() && m.role == Role::Member)) {
            out.push((MemberDo::Remove, "x", tr!("Sacar del grupo"), true));
        }
        out
    }

    fn member_do(&mut self, what: MemberDo, m: &Member, cx: &mut AppCtx, acts: &mut Vec<PanelAct>) {
        self.menu_for.clear();
        let uid = m.user.uid.clone();
        match what {
            MemberDo::Profile => cx.go(Go::user(&m.user)),
            MemberDo::Chat => {
                self.hide();
                acts.push(PanelAct::Chat(uid));
            }
            MemberDo::Admin => {
                self.busy = "role";
                let role = if m.role == Role::Admin { Role::Member } else { Role::Admin };
                act(cx, "rol de un miembro", |dm| dm.set_member_role(&self.conv.id, &uid, role));
            }
            MemberDo::Owner => {
                let s = tr!("¿Pasarle el grupo a %1? Dejarás de ser el dueño y no podrás recuperarlo por tu cuenta.", name_of(m));
                self.confirm = Some((s, tr!("Pasar el grupo"), Sure::Owner(uid)));
            }
            MemberDo::Remove => self.confirm = Some((tr!("¿Sacar a %1 del grupo?", name_of(m)), tr!("Sacar"), Sure::Remove(uid))),
        }
    }

    fn sure(&mut self, what: Sure, cx: &AppCtx) {
        let id = self.conv.id.clone();
        match what {
            Sure::Owner(uid) => {
                self.busy = "role";
                act(cx, "pasar el grupo", |dm| dm.set_member_role(&id, &uid, Role::Owner));
            }
            Sure::Remove(uid) => {
                self.busy = "remove";
                act(cx, "sacar a alguien", |dm| dm.remove_member(&id, &uid));
            }
            Sure::Block => act(cx, "bloquear", |dm| dm.set_blocked(&id, true)),
            Sure::Leave => {
                self.busy = "leave";
                act(cx, "salir del grupo", |dm| dm.leave_group(&id));
            }
            Sure::Dissolve => {
                self.busy = "dissolve";
                act(cx, "cerrar el grupo", |dm| dm.dissolve_group(&id));
            }
        }
    }

    pub fn event(&mut self, e: &Event, cx: &mut AppCtx) {
        if !self.open {
            return;
        }
        if matches!(e, Event::Language) {
            self.confirm = None;
            if let Some(c) = cx.clients.dm.conversation(&self.conv.id) {
                self.conv = c;
            }
        }
        let Event::Dm(e) = e else { return };
        let id = self.conv.id.clone();
        match e {
            E::ConversationsChanged => {
                if let Some(c) = cx.clients.dm.conversation(&id) {
                    let was = self.admin();
                    self.conv = c;
                    if !was && self.admin() {
                        cx.clients.dm.fetch_join_requests(&id);
                    }
                }
            }
            E::GroupMembersReady { conv_id, members } if *conv_id == id => {
                self.members.clone_from(members);
                self.loading = false;
            }
            E::JoinRequestsReady { conv_id, requests } if *conv_id == id => self.requests.clone_from(requests),
            E::JoinRequestsChanged { conv_id } if *conv_id == id && self.admin() => cx.clients.dm.fetch_join_requests(&id),
            E::GroupActionResult { conv_id, action, ok, .. } if *conv_id == id => {
                if self.busy == "edit" && self.pending.contains(action) {
                    if !ok {
                        self.pending.clear();
                        self.busy = "";
                        return;
                    }
                    self.pending.retain(|a| a != action);
                    if self.pending.is_empty() {
                        self.busy = "";
                        self.go(Page::Main, cx);
                    }
                    return;
                }
                self.busy = "";
            }
            E::HistoryScanned { conv_id, messages, next, more, error } if *conv_id == id && self.scanning => {
                if !error.is_empty() {
                    self.scanning = false;
                    cx.toast(tr!("No se pudo leer el historial: %1", error), "alert");
                    return;
                }
                for m in messages {
                    if self.scanned_ids.insert(m.id.clone()) {
                        self.scanned.push(m.clone());
                    }
                }
                self.cursor.clone_from(next);
                self.more = *more;
                self.pages = self.pages.saturating_sub(1);
                if *more && self.pages > 0 && self.count() < self.goal {
                    cx.clients.dm.scan_history(&id, next);
                } else {
                    self.scanning = false;
                }
            }
            _ => {}
        }
    }

    pub fn ui(&mut self, ui: &mut Ui, r: Rect, cx: &mut AppCtx, acts: &mut Vec<PanelAct>) {
        let t = theme();
        ui.set_clip_rect(r.intersect(ui.clip_rect()));
        ui.painter().rect_filled(r, 0.0, t.bg);
        let bar = Rect::from_min_size(r.min, vec2(r.width(), 60.0));
        let back = Rect::from_center_size(pos2(r.left() + 30.0, bar.center().y), Vec2::splat(36.0));
        let icon = if self.can_go_back() { "arrow-left" } else { "x" };
        if at(ui, back, |ui| ui.add(IconButton::new(icon).size(36.0).icon_size(17.0).color(t.text).plain())).clicked() {
            self.back(cx);
            if !self.open {
                return;
            }
        }
        let title = match self.page {
            Page::Edit => tr!("Editar información del grupo"),
            Page::Manage => tr!("Gestionar grupo"),
            Page::Search => tr!("Buscar en el chat"),
            Page::Main if self.conv.is_group => tr!("Información del grupo"),
            Page::Main => tr!("Información del chat"),
        };
        text::elide(
            ui.painter(),
            pos2(r.left() + 58.0, bar.center().y),
            Align2::LEFT_CENTER,
            title,
            text::font(17.0, Bold),
            t.text,
            r.width() - 72.0,
        );

        let body = Rect::from_min_max(bar.left_bottom(), r.max);
        if self.confirm.is_some() {
            ui.input_mut(|i| i.smooth_scroll_delta = Vec2::ZERO);
        }
        at(ui, body, |ui| {
            ui.set_clip_rect(body.intersect(ui.clip_rect()));
            if self.page == Page::Search {
                self.search_ui(ui, body, cx, acts);
                return;
            }
            let id = match self.page {
                Page::Edit => "editar",
                Page::Manage => "gestionar",
                _ => "información",
            };
            let mut area = egui::ScrollArea::vertical().id_salt(id).auto_shrink(false);
            if std::mem::take(&mut self.top) {
                area = area.vertical_scroll_offset(0.0);
            }
            area.show(ui, |ui| {
                if self.nudge != 0.0 {
                    ui.scroll_with_delta(vec2(0.0, -std::mem::take(&mut self.nudge)));
                }
                let col = Rect::from_min_size(ui.max_rect().min + vec2(10.0, 0.0), vec2(body.width() - 20.0, f32::INFINITY));
                let mut child = ui.new_child(egui::UiBuilder::new().max_rect(col));
                child.set_width(col.width());
                match self.page {
                    Page::Edit => self.edit_ui(&mut child, cx),
                    Page::Manage => self.manage_ui(&mut child, cx),
                    _ => self.main_ui(&mut child, cx, acts),
                }
                let height = child.min_rect().height() + 28.0;
                ui.allocate_exact_size(vec2(body.width(), height), Sense::hover());
            });
        });
        self.confirm_ui(ui, r, cx);
        ui.painter().vline(r.left() + 0.5, r.y_range(), Stroke::new(1.0, t.border_soft));
    }

    fn main_ui(&mut self, ui: &mut Ui, cx: &mut AppCtx, acts: &mut Vec<PanelAct>) {
        let t = theme();
        let c = self.conv.clone();
        let w = ui.available_width();
        let (r, _) = ui.allocate_exact_size(vec2(w, 112.0), Sense::hover());
        let photo = Rect::from_center_size(r.center(), Vec2::splat(112.0));
        Avatar::new(&c.avatar).size(112.0).paint(ui.painter(), photo.center(), cx);
        if !c.avatar.is_empty() && touch_as(ui, photo, "foto").clicked() {
            cx.go(Go::Image { url: c.avatar.clone(), name: if c.is_group { "grupo".into() } else { c.username.clone() } });
        }
        if c.is_group {
            let at = photo.max - vec2(17.0, 17.0);
            let hit = touch_as(ui, Rect::from_center_size(at, Vec2::splat(34.0)), "cambiar foto");
            ui.painter().circle_filled(at, 17.0, t.bg);
            ui.painter().circle_filled(at, 14.0, if hit.hovered() { t.accent_hover } else { t.accent });
            if self.busy == "photo" {
                Spinner::new().size(15.0).color(Color32::WHITE).paint(ui.painter(), at);
            } else {
                Icon::new("camera").size(15.0).color(Color32::WHITE).paint(ui.painter(), at);
            }
            if hit.clicked() && self.busy.is_empty() {
                acts.push(PanelAct::Photo);
            }
        }
        ui.add_space(16.0);
        let name = or(&c.name, if c.is_group { tr!("Grupo") } else { "" });
        Text::new(name).size(21.0).weight(Bold).lines(2).align(Align::Center).width(w).show(ui);
        if !c.description.is_empty() {
            ui.add_space(6.0);
            Text::new(c.description.as_str()).size(14.0).color(t.text_mute).align(Align::Center).width(w).selectable().show(ui);
        }
        if c.is_group {
            ui.add_space(10.0);
            let (r, _) = ui.allocate_exact_size(vec2(w, 18.0), Sense::hover());
            let s = tr!("Editar información del grupo");
            let half = text::width(ui.painter(), s, text::font(14.0, SemiBold)) / 2.0;
            let hit = touch_as(ui, Rect::from_center_size(r.center(), vec2(half * 2.0, 30.0)), "editar");
            text::draw(
                ui.painter(),
                r.center(),
                Align2::CENTER_CENTER,
                s,
                text::font(14.0, SemiBold),
                if hit.hovered() { t.link_hover } else { t.link },
            );
            if hit.clicked() {
                self.go(Page::Edit, cx);
            }
        } else {
            ui.add_space(4.0);
            let s = if c.username.is_empty() { String::new() } else { format!("@{}", c.username) };
            Text::new(s).size(14.0).color(t.text_mute).lines(1).align(Align::Center).width(w).show(ui);
        }
        ui.add_space(20.0);

        let mut round = Vec::new();
        if c.is_group {
            round.push(("user-plus", tr!("Añadir personas")));
        } else {
            round.push(("users", tr!("Crear grupo")));
            if !c.username.is_empty() {
                round.push(("user", tr!("Ver perfil")));
            }
        }
        round.push(("search", tr!("Buscar")));
        let (r, _) = ui.allocate_exact_size(vec2(w, 86.0), Sense::hover());
        let left = r.center().x - round.len() as f32 * 48.0;
        for (i, (icon, label)) in round.into_iter().enumerate() {
            let b = Rect::from_min_size(pos2(left + i as f32 * 96.0, r.top()), vec2(96.0, 86.0));
            let hit = touch_as(ui, b, icon);
            let at = pos2(b.center().x, b.top() + 24.0);
            ui.painter().circle_filled(at, 24.0, if hit.hovered() { t.surface_hover } else { t.surface_hi });
            Icon::new(icon).size(20.0).color(t.text_dim).paint(ui.painter(), at);
            put_centered(ui.painter(), pos2(at.x, b.top() + 54.0), label, text::font(12.0, SemiBold), t.text, 96.0, 2, 1.0);
            if hit.clicked() {
                match icon {
                    "user-plus" => acts.push(PanelAct::Add),
                    "users" => acts.push(PanelAct::Group),
                    "user" => cx.go(Go::profile(&c.username, &c.name, &c.avatar)),
                    _ => self.go(Page::Search, cx),
                }
            }
        }
        ui.add_space(2.0);

        let id = c.id.as_str();
        if line(ui, Line::new("palette", tr!("Burbuja del chat")).arrow()) {
            acts.push(PanelAct::Bubble);
        }
        if line(ui, Line::new("paint-roller", if c.has_background { tr!("Cambiar el fondo") } else { tr!("Fondo del chat") }).arrow()) {
            acts.push(PanelAct::Background);
        }
        if c.has_background && line(ui, Line::new("x", tr!("Quitar el fondo"))) {
            act(cx, "quitar el fondo", |dm| dm.set_background(id, None));
        }
        if !c.is_group && line(ui, Line::new("bell-off", tr!("Silenciar mensajes")).toggle(c.muted)) {
            act(cx, "silenciar el chat", |dm| dm.set_muted(id, !c.muted));
        }
        if line(ui, Line::new("arrow-up-line", tr!("Anclar arriba")).toggle(c.pinned)) {
            act(cx, "fijar el chat", |dm| dm.set_pinned(id, !c.pinned));
        }
        if !c.is_group {
            let star = if c.starred { ("star-off", tr!("No destacar")) } else { ("star-line", tr!("Destacar")) };
            if line(ui, Line::new(star.0, star.1)) {
                act(cx, "destacar el chat", |dm| dm.set_starred(id, !c.starred));
            }
            if !c.username.is_empty() && line(ui, Line::new("flag", tr!("Denunciar")).value(tr!("en el navegador")).arrow()) {
                lk_desktop::shell::open_url(&format!("https://www.tiktok.com/@{}", c.username));
            }
            let block = Line::new("ban", if c.blocked { tr!("Desbloquear") } else { tr!("Bloquear") }).danger(!c.blocked);
            if line(ui, block) {
                if c.blocked {
                    act(cx, "desbloquear", |dm| dm.set_blocked(id, false));
                } else {
                    self.confirm = Some((block_question(&c), tr!("Bloquear"), Sure::Block));
                }
            }
        } else {
            let bell = Line::new(if c.muted { "bell-off" } else { "bell" }, tr!("Notificaciones"))
                .value(if c.muted { tr!("Silenciadas") } else { tr!("Todas⟦notificaciones⟧") })
                .arrow();
            if line(ui, bell) {
                act(cx, "silenciar el grupo", |dm| dm.set_muted(id, !c.muted));
            }
            if self.admin() {
                let n = self.requests.len();
                let s = if n > 0 { tr!("%n solicitud(es)", n = n) } else { String::new() };
                if line(ui, Line::new("settings", tr!("Gestionar grupo")).value(&s).arrow()) {
                    self.go(Page::Manage, cx);
                }
            }
            if line(ui, Line::new("log-out", tr!("Abandonar grupo"))) {
                let ask = if self.owner() {
                    tr!("¿Salir de «%1»? Eres el dueño: si quieres elegir quién se queda con el grupo, pásaselo antes.", c.name)
                } else {
                    tr!("¿Salir de «%1»? Para volver tendrán que añadirte.", c.name)
                };
                self.confirm = Some((ask, tr!("Salir⟦del grupo⟧"), Sure::Leave));
            }
        }
        self.tabs_ui(ui, w, cx);
        if self.tab == Tab::Members {
            self.members_ui(ui, cx, acts);
        } else {
            self.shared_ui(ui, w, cx, acts);
        }
    }

    fn tabs_ui(&mut self, ui: &mut Ui, w: f32, cx: &AppCtx) {
        let t = theme();
        let (r, _) = ui.allocate_exact_size(vec2(w, 62.0), Sense::hover());
        ui.painter().hline(r.x_range(), r.bottom() - 0.5, Stroke::new(1.0, t.border));
        let all = [(Tab::Members, "users"), (Tab::Posts, "forward"), (Tab::Media, "images")];
        let tabs = &all[usize::from(!self.conv.is_group)..];
        let each = w / tabs.len() as f32;
        for (i, (tab, icon)) in tabs.iter().enumerate() {
            let b = Rect::from_min_size(pos2(r.left() + i as f32 * each, r.bottom() - 48.0), vec2(each, 48.0));
            let hit = touch_as(ui, b, icon);
            let on = self.tab == *tab;
            Icon::new(icon).size(22.0).color(if on || hit.hovered() { t.text } else { t.text_mute }).paint(ui.painter(), b.center());
            if on {
                let under = Rect::from_min_size(pos2(b.center().x - 27.0, b.bottom() - 2.0), vec2(54.0, 2.0));
                ui.painter().rect_filled(under, 0.0, t.text);
            }
            if hit.clicked() {
                self.tab = *tab;
                if self.tab != Tab::Members && self.count() < 12 {
                    self.scan(12, cx);
                }
            }
        }
        ui.add_space(2.0);
        let label = match self.tab {
            Tab::Members => {
                let n = if self.conv.members > 0 { self.conv.members as usize } else { self.members.len() };
                tr!("%n miembro(s)", n = n)
            }
            Tab::Posts => tr!("Publicaciones compartidas").into(),
            Tab::Media => tr!("Fotos y videos").into(),
        };
        heading(ui, &label, t.text_mute);
        ui.add_space(2.0);
    }

    fn members_ui(&mut self, ui: &mut Ui, cx: &mut AppCtx, acts: &mut Vec<PanelAct>) {
        let t = theme();
        let w = ui.available_width();
        if self.loading && self.members.is_empty() {
            let (r, _) = ui.allocate_exact_size(vec2(w, 50.0), Sense::hover());
            Spinner::new().size(24.0).paint(ui.painter(), r.center());
        }
        let mut todo = None;
        let members = std::mem::take(&mut self.members);
        for m in &members {
            let (r, _) = ui.allocate_exact_size(vec2(w, 64.0), Sense::hover());
            let open = self.menu_for == m.user.uid;
            if ui.is_rect_visible(r) {
                ui.push_id(&m.user.uid, |ui| {
                    let cy = r.center().y;
                    let photo = Rect::from_center_size(pos2(r.left() + 29.0, cy), Vec2::splat(46.0));
                    Avatar::new(&m.user.avatar).size(46.0).paint(ui.painter(), photo.center(), cx);
                    if !m.user.username.is_empty() && touch_as(ui, photo, "foto").clicked() {
                        todo = Some((MemberDo::Profile, m.clone()));
                    }
                    let mut right = r.right();
                    if !m.me {
                        let b = Rect::from_center_size(pos2(right - 16.0, cy), Vec2::splat(32.0));
                        let base = if open { t.surface_hover } else { Color32::TRANSPARENT };
                        let dots = IconButton::new("dots").size(32.0).icon_size(17.0).color(t.text_dim).fill(base, t.surface_hover);
                        if at(ui, b, |ui| ui.add(dots)).clicked() {
                            self.menu_for = if open { String::new() } else { m.user.uid.clone() };
                        }
                        right = b.left() - 2.0;
                        if cx.state.relation_of(&m.user.uid, m.user.relation) == 2 {
                            let wide = (text::width(ui.painter(), tr!("Mensaje"), text::font(13.0, SemiBold)) + 24.0).max(88.0);
                            let b = Rect::from_min_size(pos2(right - wide, cy - 16.0), vec2(wide, 32.0));
                            let hit = touch_as(ui, b, "mensaje");
                            ui.painter().rect_filled(b, 16.0, if hit.hovered() { t.surface_hover } else { t.surface_hi });
                            text::draw(ui.painter(), b.center(), Align2::CENTER_CENTER, tr!("Mensaje"), text::font(13.0, SemiBold), t.text);
                            if hit.clicked() {
                                todo = Some((MemberDo::Chat, m.clone()));
                            }
                            right = b.left();
                        } else if FollowButton::visible(&m.user, cx) {
                            let width = FollowButton::new(&m.user).small().width(ui, cx);
                            let b = Rect::from_min_size(pos2(right - width, cy - 15.0), vec2(width, 30.0));
                            at(ui, b, |ui| FollowButton::new(&m.user).small().show(ui, cx));
                            right = b.left();
                        }
                    }
                    let (x, p) = (photo.right() + 12.0, ui.painter());
                    let room = right - 8.0 - x;
                    let name = if m.me { tr!("%1 (tú)", name_of(m)) } else { name_of(m).to_owned() };
                    let staff = m.role != Role::Member;
                    let second = if staff {
                        19.0
                    } else if m.user.username.is_empty() {
                        0.0
                    } else {
                        15.6
                    };
                    let total = 18.2 + if second > 0.0 { 4.0 + second } else { 0.0 };
                    let top = cy - total / 2.0;
                    text::elide(p, pos2(x, top), Align2::LEFT_TOP, &name, text::font(14.0, SemiBold), t.text, room);
                    let y = top + 22.2;
                    if staff {
                        let g = text::galley(
                            p,
                            if m.role == Role::Owner { tr!("Titular⟦dueño del grupo⟧") } else { tr!("Administrador") },
                            text::font(11.0, Regular),
                            t.text_dim,
                            room,
                            1,
                        );
                        let b = Rect::from_min_size(pos2(x, y), vec2(g.size().x + 12.0, 19.0));
                        p.rect_filled(b, 5.0, t.surface_hi);
                        text::put(p, b.center(), Align2::CENTER_CENTER, g);
                    } else if second > 0.0 {
                        text::elide(
                            p,
                            pos2(x, y),
                            Align2::LEFT_TOP,
                            &format!("@{}", m.user.username),
                            text::font(12.0, Regular),
                            t.text_mute,
                            room,
                        );
                    }
                });
            }
            if open {
                for (what, icon, label, danger) in self.member_items(m, cx) {
                    if line(ui, Line { height: 42.0, indent: 44.0, ..Line::new(icon, label).danger(danger) }) {
                        todo = Some((what, m.clone()));
                    }
                }
            }
        }
        self.members = members;
        if let Some((what, m)) = todo {
            self.member_do(what, &m, cx, acts);
        }
    }

    fn shared_ui(&mut self, ui: &mut Ui, w: f32, cx: &AppCtx, acts: &mut Vec<PanelAct>) {
        let t = theme();
        let posts = self.tab == Tab::Posts;
        let items = self.shared();
        let cell = ((w - 6.0) / 3.0).floor();
        let h = if posts { (cell * 1.33).round() } else { cell };
        let rows = items.len().div_ceil(3) as f32;
        let (r, _) = ui.allocate_exact_size(vec2(w, (rows * (h + 3.0) - 3.0).max(0.0)), Sense::hover());
        for (i, m) in items.iter().enumerate() {
            let b = Rect::from_min_size(r.min + vec2((i % 3) as f32 * (cell + 3.0), (i / 3) as f32 * (h + 3.0)), vec2(cell, h));
            if !ui.is_rect_visible(b) {
                continue;
            }
            let hit = touch_as(ui, b, ("compartido", i));
            let p = ui.painter();
            p.rect_filled(b, 0.0, t.surface_hi);
            let url = if is_media(m) { thumb(&m.media) } else { m.cover.clone() };
            match cx.images.cover(&url, b.size()) {
                Img::Ready(i) => {
                    let tint = Color32::from_white_alpha(255).gamma_multiply(if hit.hovered() { 0.8 } else { 1.0 });
                    paint::image(p, b, 0.0, i.texture.id(), i.texture.size_vec2(), tint);
                }
                Img::Loading => Spinner::new().size(18.0).paint(p, b.center()),
                Img::Failed => {}
            }
            if m.kind != Kind::Image {
                let at = pos2(b.left() + 12.0, b.bottom() - 13.0);
                Icon::new(if m.kind == Kind::Photo { "images" } else { "play" }).size(12.0).color(Color32::WHITE).paint(p, at);
                if m.kind == Kind::Clip {
                    let s = format_time(f64::from(m.voice_secs));
                    text::draw(p, pos2(at.x + 10.0, at.y), Align2::LEFT_CENTER, &s, text::font(11.0, SemiBold), Color32::WHITE);
                }
            }
            if hit.clicked() {
                acts.push(match m.kind {
                    Kind::Image => PanelAct::PhotoOpen(Box::new((*m).clone())),
                    Kind::Clip => PanelAct::ClipOpen(Box::new((*m).clone())),
                    _ => PanelAct::Post(m.video_id.clone()),
                });
            }
        }
        let empty = items.is_empty();
        let (r, _) = ui.allocate_exact_size(vec2(w, 60.0), Sense::hover());
        let s = if self.more {
            tr!("Ver más antiguos")
        } else if !empty {
            ""
        } else if posts {
            tr!("Nadie ha compartido publicaciones")
        } else {
            tr!("No hay fotos ni videos")
        };
        if self.more_ui(ui, r.center(), s) {
            self.scan(12, cx);
        }
    }

    fn more_ui(&self, ui: &Ui, at: egui::Pos2, s: &str) -> bool {
        let t = theme();
        if self.scanning {
            Spinner::new().size(22.0).paint(ui.painter(), at);
            return false;
        }
        let (weight, color) = if self.more { (SemiBold, t.link) } else { (Regular, t.text_mute) };
        let r = text::draw(ui.painter(), at, Align2::CENTER_CENTER, s, text::font(13.0, weight), color);
        self.more && touch_as(ui, r.expand(8.0), "más antiguos").clicked()
    }

    fn edit_ui(&mut self, ui: &mut Ui, cx: &AppCtx) {
        let t = theme();
        let w = ui.available_width() - 12.0;
        let mut save = false;
        let fields = [
            (tr!("Nombre"), tr!("Nombre del grupo"), 50, &mut self.name),
            (tr!("Descripción"), tr!("De qué va el grupo"), 200, &mut self.description),
            (tr!("Mi apodo en este grupo"), tr!("Como te verán aquí"), 30, &mut self.nick),
        ];
        let focus = std::mem::take(&mut self.focus);
        for (i, (label, hint, limit, text)) in fields.into_iter().enumerate() {
            ui.add_space(if i > 0 { 6.0 } else { 0.0 });
            heading(ui, label, t.text_dim);
            ui.add_space(6.0);
            let (r, _) = ui.allocate_exact_size(vec2(w, 46.0), Sense::hover());
            let r = r.translate(vec2(6.0, 0.0));
            let e = ui.push_id(label, |ui| at(ui, r, |ui| LkInput::new(text).hint(hint).limit(limit).width(w).show(ui))).inner;
            if focus && i == 0 {
                e.request_focus();
            }
            save |= e.lost_focus() && ui.input(|i| i.key_pressed(Key::Enter));
        }
        ui.add_space(22.0);
        let (r, _) = ui.allocate_exact_size(vec2(w, 44.0), Sense::hover());
        let editing = self.busy == "edit";
        let b = LkButton::new(if editing { tr!("Guardando…") } else { tr!("Guardar") }).width(w).enabled(self.busy.is_empty()).faded(0.6);
        save |= at(ui, r.translate(vec2(6.0, 0.0)), |ui| ui.add(b)).clicked();
        if save && self.busy.is_empty() {
            self.save(cx);
        }
    }

    fn manage_ui(&mut self, ui: &mut Ui, cx: &AppCtx) {
        let t = theme();
        let w = ui.available_width();
        let id = self.conv.id.clone();
        let (r, _) = ui.allocate_exact_size(vec2(w, 62.0), Sense::hover());
        let cy = r.center().y;
        Icon::new("shield").size(19.0).color(t.text).paint(ui.painter(), pos2(r.left() + 21.5, cy));
        let room = w - 46.0 - 64.0;
        text::elide(
            ui.painter(),
            pos2(r.left() + 46.0, cy - 8.5),
            Align2::LEFT_CENTER,
            tr!("Aprobar quién entra"),
            text::font(15.0, SemiBold),
            t.text,
            room,
        );
        let s = tr!("Un administrador acepta cada solicitud");
        text::elide(ui.painter(), pos2(r.left() + 46.0, cy + 9.5), Align2::LEFT_CENTER, s, text::font(12.0, Regular), t.text_mute, room);
        let b = Rect::from_center_size(pos2(r.right() - 32.0, cy), vec2(44.0, 26.0));
        let on = self.conv.join_approval;
        if at(ui, b, |ui| ui.add(Toggle::new(on).busy(self.busy == "approval"))).clicked() {
            self.busy = "approval";
            act(cx, "aprobar quién entra", |dm| dm.set_join_approval(&id, !on));
        }
        ui.add_space(2.0);
        let n = self.requests.len();
        heading(ui, &if n > 0 { tr!("Quieren entrar (%n)", n = n) } else { tr!("Nadie está esperando para entrar").into() }, t.text_dim);
        for q in &self.requests {
            ui.add_space(2.0);
            let (r, _) = ui.allocate_exact_size(vec2(w, 56.0), Sense::hover());
            let cy = r.center().y;
            Avatar::new(&q.user.avatar).size(40.0).paint(ui.painter(), pos2(r.left() + 30.0, cy), cx);
            let room = w - 60.0 - 90.0;
            let name = or(or(&q.user.nickname, &q.user.username), tr!("…"));
            text::elide(ui.painter(), pos2(r.left() + 60.0, cy - 8.0), Align2::LEFT_CENTER, name, text::font(14.0, SemiBold), t.text, room);
            let s = if q.invited_by_name.is_empty() { format!("@{}", q.user.username) } else { tr!("Invitado por %1", q.invited_by_name) };
            text::elide(
                ui.painter(),
                pos2(r.left() + 60.0, cy + 9.0),
                Align2::LEFT_CENTER,
                &s,
                text::font(12.0, Regular),
                t.text_mute,
                room,
            );
            let no = IconButton::new("x").size(34.0).icon_size(14.0).color(t.text).fill(t.surface_hi, t.surface_hover);
            let yes = IconButton::new("check").size(34.0).icon_size(16.0).color(Color32::WHITE).fill(t.accent, t.accent_hover);
            for (b, x, yes) in [(no, 65.0, false), (yes, 25.0, true)] {
                let at_ = Rect::from_center_size(pos2(r.right() - x, cy), Vec2::splat(34.0));
                if ui.push_id((&q.id, yes), |ui| at(ui, at_, |ui| ui.add(b))).inner.clicked() {
                    act(cx, "responder a una solicitud", |dm| dm.answer_join_request(&id, &q.id, yes));
                }
            }
        }
        ui.add_space(12.0);
        let s = tr!("Para cambiar roles o sacar a alguien, tócalo en la lista de miembros.");
        let g = text::galley(ui.painter(), s, text::font(12.0, Regular), t.text_mute, w - 20.0, 4);
        let (r, _) = ui.allocate_exact_size(vec2(w, g.size().y + 10.0), Sense::hover());
        text::put(ui.painter(), r.min + vec2(10.0, 0.0), Align2::LEFT_TOP, g);
        if self.owner() && line(ui, Line::new("ban", tr!("Cerrar el grupo para todos")).danger(true)) {
            self.confirm =
                Some((tr!("¿Cerrar «%1» para todos? No se puede deshacer.", self.conv.name), tr!("Cerrar el grupo"), Sure::Dissolve));
        }
    }

    fn search_ui(&mut self, ui: &mut Ui, body: Rect, cx: &AppCtx, acts: &mut Vec<PanelAct>) {
        let t = theme();
        let area = body.shrink2(vec2(14.0, 0.0));
        let field = Rect::from_min_size(area.min, vec2(area.width(), 46.0));
        let e = at(ui, field, |ui| LkInput::new(&mut self.query).hint(tr!("Buscar mensajes")).width(area.width()).show(ui));
        if std::mem::take(&mut self.focus) {
            e.request_focus();
        }
        if escaped(ui, e.id) {
            return self.back(cx);
        }
        if e.changed() {
            self.search_at = Some(ui.ctx().time() + 0.35);
        }
        if let Some(when) = self.search_at {
            let left = when - ui.ctx().time();
            if left > 0.0 {
                ui.ctx().request_repaint_after(Duration::from_secs_f64(left));
            } else {
                self.search_at = None;
                if !self.query.trim().is_empty() && self.results().len() < 8 {
                    self.scan(8, cx);
                }
            }
        }
        let list = Rect::from_min_max(pos2(area.left(), field.bottom() + 6.0), area.max);
        let blank = self.query.trim().is_empty();
        let q = self.query.trim().to_lowercase();
        let found = self.results();
        let n = found.len();
        let mut again = false;
        at(ui, list, |ui| {
            ui.set_clip_rect(list.intersect(ui.clip_rect()));
            List::new("resultados", if blank { 0 } else { n + 1 }).of(&q).estimate(70.0).show(ui, |ui, i| {
                let w = ui.available_width();
                let Some(m) = found.get(i) else {
                    let (r, _) = ui.allocate_exact_size(vec2(w, 64.0), Sense::hover());
                    let s = if self.more {
                        tr!("Buscar en mensajes más antiguos")
                    } else if n == 0 {
                        tr!("Sin resultados")
                    } else {
                        tr!("No hay más mensajes")
                    };
                    again = self.more_ui(ui, r.center(), s);
                    return;
                };
                let text = snippet(&m.text, &q).into_iter().fold(Text::new("").size(13.0).lines(2).width(w - 20.0), |x, (s, hot)| {
                    if hot { x.push_styled(s, t.accent, Bold) } else { x.push(s) }
                });
                let g = text.layout(ui.painter(), w - 20.0);
                let (r, _) = ui.allocate_exact_size(vec2(w, 16.0 + 2.0 + g.size().y + 18.0), Sense::hover());
                let hit = touch_as(ui, r, "resultado");
                let p = ui.painter();
                if hit.hovered() {
                    p.rect_filled(r, 10.0, t.surface_hover);
                }
                let at = r.min + vec2(10.0, 9.0);
                let time = text::draw(
                    p,
                    pos2(r.right() - 10.0, at.y),
                    Align2::RIGHT_TOP,
                    &when::short(m.time),
                    text::font(11.0, Regular),
                    t.text_mute,
                );
                let who = if m.mine { tr!("Tú") } else { or(or(&m.sender_name, &m.sender_username), &self.conv.name) };
                text::elide(p, at, Align2::LEFT_TOP, who, text::font(12.0, SemiBold), t.text_dim, time.left() - 8.0 - at.x);
                text::put(p, at + vec2(0.0, 18.0), Align2::LEFT_TOP, g);
                if hit.clicked() {
                    acts.push(PanelAct::Found(m.id.clone()));
                }
            });
        });
        if again {
            self.scan(8, cx);
        }
    }

    fn confirm_ui(&mut self, ui: &mut Ui, r: Rect, cx: &AppCtx) {
        let Some((question, label, what)) = self.confirm.clone() else { return };
        let t = theme();
        let back = ui.interact(r, ui.unique_id().with("tapa"), Sense::click_and_drag());
        ui.painter().rect_filled(r, 0.0, argb(0xd9000000));
        let w = (r.width() - 32.0).min(340.0);
        let mut quiet = ui.painter().clone();
        quiet.set_invisible();
        let font = text::font(14.0, Regular);
        let ask = |p: &egui::Painter, at| put_centered(p, at, &question, font.clone(), t.text, w - 40.0, 12, 1.2);
        let text_h = ask(&quiet, r.min).height();
        let card = Rect::from_center_size(r.center(), vec2(w, text_h + 18.0 * 2.0 + 80.0 + 40.0));
        ui.interact(card, ui.unique_id().with("tarjeta"), Sense::click_and_drag());
        paint::rect(ui.painter(), card, 14.0, t.surface, Stroke::new(1.0, t.border));
        ask(ui.painter(), pos2(card.center().x, card.top() + 20.0));
        let b = Rect::from_min_size(card.min + vec2(20.0, 20.0 + text_h + 18.0), vec2(w - 40.0, 40.0));
        let yes = at(ui, b, |ui| ui.add(LkButton::new(label).width(b.width()).min_size(b.width(), 40.0))).clicked();
        let b = b.translate(vec2(0.0, 58.0));
        let no = ui
            .push_id("no", |ui| {
                at(ui, b, |ui| ui.add(LkButton::new(tr!("Cancelar")).secondary().width(b.width()).min_size(b.width(), 40.0)))
            })
            .inner
            .clicked();
        if yes || no || back.clicked() || ui.input_mut(|i| i.consume_key(Modifiers::NONE, Key::Escape)) {
            self.confirm = None;
        }
        if yes {
            self.sure(what, cx);
        }
    }

    pub fn dev(&mut self, name: &str, arg: &str, cx: &AppCtx) {
        match name {
            "tab" => {
                self.tab = match arg {
                    "posts" => Tab::Posts,
                    "media" => Tab::Media,
                    _ => Tab::Members,
                };
                self.scan(12, cx);
            }
            "down" => self.nudge = arg.parse().unwrap_or(0.0),
            "type" => {
                self.query = arg.into();
                self.search_at = Some(cx.ctx.time());
            }
            "member" => self.menu_for = self.members.get(arg.parse().unwrap_or(1)).map(|m| m.user.uid.clone()).unwrap_or_default(),
            _ => {}
        }
    }
}

fn is_post(m: &Message) -> bool {
    matches!(m.kind, Kind::Video | Kind::Photo) && !m.video_id.is_empty()
}

fn is_media(m: &Message) -> bool {
    matches!(m.kind, Kind::Image | Kind::Clip) && (!m.media.thumb_url.is_empty() || !m.media.url.is_empty())
}

fn snippet(text: &str, query: &str) -> Vec<(String, bool)> {
    let all: Vec<char> = text.chars().collect();
    let q: Vec<char> = query.chars().collect();
    let low = |c: char| c.to_lowercase().next().unwrap_or(c);
    let hit = |i: usize| i + q.len() <= all.len() && all[i..i + q.len()].iter().zip(&q).all(|(a, b)| low(*a) == *b);
    let at = (0..all.len()).find(|i| hit(*i)).unwrap_or(0);
    let from = at.saturating_sub(40);
    let end = (at + q.len()).min(all.len());
    let cut = |a: usize, b: usize| all[a..b.min(all.len())].iter().collect::<String>().replace('\n', " ");
    vec![
        (format!("{}{}", if from > 0 { tr!("…") } else { "" }, cut(from, at)), false),
        (cut(at, end), true),
        (cut(end, end.max(at + 160)), false),
    ]
}

fn heading(ui: &mut Ui, s: &str, color: Color32) {
    let g = text::galley(ui.painter(), s, text::font(13.0, SemiBold), color, ui.available_width() - 20.0, 4);
    let (r, _) = ui.allocate_exact_size(vec2(ui.available_width(), g.size().y.ceil() + 10.0), Sense::hover());
    text::put(ui.painter(), r.min + vec2(10.0, 8.0), Align2::LEFT_TOP, g);
}

struct Line<'a> {
    icon: &'a str,
    label: &'a str,
    value: &'a str,
    arrow: bool,
    danger: bool,
    toggle: Option<bool>,
    height: f32,
    indent: f32,
}

impl<'a> Line<'a> {
    fn new(icon: &'a str, label: &'a str) -> Self {
        Self { icon, label, value: "", arrow: false, danger: false, toggle: None, height: 50.0, indent: 0.0 }
    }

    fn value(self, value: &'a str) -> Self {
        Self { value, ..self }
    }

    fn arrow(self) -> Self {
        Self { arrow: true, ..self }
    }

    fn danger(self, danger: bool) -> Self {
        Self { danger, ..self }
    }

    fn toggle(self, on: bool) -> Self {
        Self { toggle: Some(on), ..self }
    }
}

fn line(ui: &mut Ui, l: Line) -> bool {
    let t = theme();
    let gap = if l.indent > 0.0 { 0.0 } else { 2.0 };
    let (r, _) = ui.allocate_exact_size(vec2(ui.available_width(), l.height + gap), Sense::hover());
    let r = Rect::from_min_max(r.min + vec2(l.indent, 0.0), pos2(r.right(), r.bottom() - gap));
    if !ui.is_rect_visible(r) {
        return false;
    }
    let hit = touch_as(ui, r, l.label).on_hover_cursor(CursorIcon::PointingHand);
    let p = ui.painter();
    if hit.hovered() || hit.contains_pointer() {
        p.rect_filled(r, 10.0, t.surface_hover);
    }
    let (cy, color) = (r.center().y, if l.danger { t.accent } else { t.text });
    Icon::new(l.icon).size(19.0).color(color).paint(p, pos2(r.left() + 21.5, cy));
    let mut right = r.right() - 10.0;
    if l.arrow {
        Icon::new("chevron-right").size(16.0).color(t.text_mute).paint(p, pos2(right - 8.0, cy));
        right -= 20.0;
    }
    if !l.value.is_empty() {
        right = text::elide(p, pos2(right, cy), Align2::RIGHT_CENTER, l.value, text::font(14.0, Regular), t.text_mute, r.width() * 0.42)
            .left()
            - 4.0;
    }
    let mut clicked = hit.clicked();
    if let Some(on) = l.toggle {
        let b = Rect::from_center_size(pos2(right - 22.0, cy), vec2(44.0, 26.0));
        clicked |= ui.push_id(l.label, |ui| at(ui, b, |ui| ui.add(Toggle::new(on)))).inner.clicked();
        right = b.left();
    }
    text::elide(
        ui.painter(),
        pos2(r.left() + 46.0, cy),
        Align2::LEFT_CENTER,
        l.label,
        text::font(15.0, SemiBold),
        color,
        right - 10.0 - r.left() - 46.0,
    );
    clicked
}

#[cfg(test)]
mod tests {
    use super::*;

    fn panel(role: Role) -> Panel {
        let conv = Conversation { id: "g".into(), is_group: true, name: "Grupo".into(), my_role: Some(role), ..Default::default() };
        Panel { open: true, more: true, conv, ..Default::default() }
    }

    fn member(uid: &str, role: Role) -> Member {
        let user = lk_model::User { uid: uid.into(), username: uid.into(), ..Default::default() };
        Member { user, role, ..Default::default() }
    }

    #[test]
    fn cada_quien_puede_lo_suyo() {
        let ctx = egui::Context::default();
        let cx = AppCtx::offline(&ctx);
        let what = |me: Role, m: Role| panel(me).member_items(&member("1", m), &cx).iter().map(|i| i.2).collect::<Vec<_>>();
        assert_eq!(what(Role::Member, Role::Member), ["Ver perfil", "Enviar mensaje"]);
        assert_eq!(what(Role::Admin, Role::Member), ["Ver perfil", "Enviar mensaje", "Sacar del grupo"]);
        assert_eq!(what(Role::Admin, Role::Admin), ["Ver perfil", "Enviar mensaje"]);
        assert_eq!(
            what(Role::Owner, Role::Admin),
            ["Ver perfil", "Enviar mensaje", "Quitar administrador", "Pasarle el grupo", "Sacar del grupo"]
        );
    }

    #[test]
    fn solo_se_guarda_lo_que_cambio() {
        let mut p = panel(Role::Owner);
        p.members = vec![Member { me: true, group_nick: "yo".into(), ..member("1", Role::Owner) }];
        (p.name, p.nick) = ("Grupo ".into(), "yo".into());
        assert!(p.changes().is_empty());
        (p.name, p.description, p.nick) = (String::new(), "hola".into(), String::new());
        assert_eq!(p.changes(), ["description", "nickname"]);
    }

    #[test]
    fn al_guardar_se_espera_a_todo() {
        let ctx = egui::Context::default();
        let mut cx = AppCtx::offline(&ctx);
        let mut p = panel(Role::Owner);
        (p.page, p.busy, p.pending) = (Page::Edit, "edit", vec!["name", "nickname"]);
        let done = |action, ok| Event::Dm(E::GroupActionResult { conv_id: "g".into(), action, ok, error: String::new() });
        p.event(&done("name", true), &mut cx);
        assert_eq!((p.page, p.busy), (Page::Edit, "edit"));
        p.event(&done("nickname", true), &mut cx);
        assert_eq!((p.page, p.busy), (Page::Main, ""));
    }

    #[test]
    fn lee_hasta_juntar_lo_que_hace_falta() {
        let ctx = egui::Context::default();
        let mut cx = AppCtx::offline(&ctx);
        let mut p = panel(Role::Member);
        (p.page, p.query) = (Page::Search, "HOLA".into());
        p.scan(1, &cx);
        assert!(p.scanning);
        let page = |id: &str, text: &str, more| {
            let m = Message { id: id.into(), text: text.into(), ..Default::default() };
            Event::Dm(E::HistoryScanned { conv_id: "g".into(), messages: vec![m], next: id.into(), more, error: String::new() })
        };
        p.event(&page("1", "nada", true), &mut cx);
        assert!(p.scanning && p.results().is_empty());
        p.event(&page("2", "¡Hola!", true), &mut cx);
        assert_eq!((p.scanning, p.results().len(), p.cursor.as_str()), (false, 1, "2"));
    }

    #[test]
    fn trozo_resaltado() {
        let long = format!("{} ¡HOLA a todos!\nadiós", "x".repeat(60));
        let s = snippet(&long, "hola");
        assert_eq!(
            (s[0].0.starts_with('…'), s[0].0.chars().count(), s[1].0.as_str(), s[2].0.as_str()),
            (true, 41, "HOLA", " a todos! adiós")
        );
        assert_eq!(snippet("a", "zzz").len(), 3);
    }
}
