use crate::anim::{self, Ease};
use crate::app::{AppCtx, Go, Page, Section};
use crate::captcha_view::{self, CaptchaView};
use crate::clients::Clients;
use crate::components::{CoverGlow, at};
use crate::hub::{self, Hub};
use crate::images::Images;
use crate::quick_open::QuickOpen;
use crate::sidebar::{self, Marks, Sidebar};
use crate::tab_strip::{self, TabAction, TabInfo};
use crate::theme::{self, Theme, alpha, theme};
use crate::{dev, pages};
use egui::{Context, Event, Id, Key, Modifiers, Order, Rect, Ui, ViewportCommand, pos2, vec2};
use lk_lang::tr;
use std::collections::HashMap;
use std::time::{Duration, Instant};

const FORGET: Duration = Duration::from_secs(120);

struct Slot {
    page: Box<dyn Page>,
    hidden: Option<Instant>,
}

struct Tab {
    from: Go,
    title: String,
    avatar: String,
    icon: &'static str,
    page: Box<dyn Page>,
}

impl Tab {
    fn shown(&self) -> &str {
        match &self.from {
            _ if !self.title.is_empty() => &self.title,
            Go::Settings(_) => tr!("Configuración"),
            Go::Music(_) => tr!("Sonido"),
            Go::Video { .. } => tr!("Video"),
            _ => "",
        }
    }
}

#[derive(Clone, Copy, PartialEq)]
enum View {
    Section(Section),
    Tab(u64),
}

pub struct Shell {
    pub cx: AppCtx,
    hub: Hub,
    captcha: CaptchaView,
    expired: Option<(String, String)>,
    sidebar: Sidebar,
    quick: QuickOpen,
    accounts: crate::accounts::Accounts,
    language: crate::components::LanguagePicker,
    group: crate::shared::GroupJoin,
    glow: CoverGlow,
    section: Section,
    sections: HashMap<Section, Slot>,
    tabs: Vec<(u64, Tab)>,
    next_tab: u64,
    current: usize,
    overlay: Option<Box<dyn Page>>,
    floating: Option<Box<dyn Page>>,
    login: Option<Box<dyn Page>>,
    seen: Option<View>,
    since: f64,
    painted: Option<Theme>,
    runner: dev::Runner,
    title: String,
    tidy: Option<Instant>,
    next_trim: Instant,
    os: Os,
}

#[derive(Default)]
struct Os {
    window: isize,
    tray: Option<lk_desktop::tray::Tray>,
    events: Option<crossbeam_channel::Receiver<lk_desktop::tray::TrayEvent>>,
    show: Option<crossbeam_channel::Receiver<()>>,
    quitting: bool,
    tucked: bool,
    unread: i64,
}

impl Shell {
    pub fn new(cc: &eframe::CreationContext<'_>) -> Self {
        let ctx = &cc.egui_ctx;
        let images = Images::new(ctx, Images::default_dir());
        crate::install(ctx);
        let clients = if dev::hooks().me.is_empty() { Clients::new(ctx) } else { Clients::offline(ctx) };
        clients.start();
        let mut shell = Self::with(AppCtx::new(ctx, images, clients));
        shell.cx.updates = crate::updates::Updates::start(shell.cx.settings.app.check_updates, shell.cx.clients.wake.clone());
        #[cfg(windows)]
        {
            use raw_window_handle::{HasWindowHandle, RawWindowHandle};
            if let Ok(h) = cc.window_handle()
                && let RawWindowHandle::Win32(w) = h.as_raw()
            {
                shell.os.window = w.hwnd.get();
                lk_desktop::window::set_icons(lk_desktop::hwnd(shell.os.window));
                if dev::hooks().size.is_none() {
                    lk_desktop::window::fit_to_screen(lk_desktop::hwnd(shell.os.window));
                }
            }
            if !dev::hooks().testing {
                std::thread::spawn(lk_desktop::instance::check_media_foundation);
            }
        }
        if !dev::hooks().testing || dev::hooks().tray {
            let (tx, rx) = crossbeam_channel::unbounded();
            let wake = shell.cx.clients.wake.clone();
            shell.os.tray = lk_desktop::tray::Tray::new(move |e| {
                let _ = tx.send(e);
                wake();
            });
            shell.os.events = Some(rx);
        }
        shell
    }

    pub fn on_show_request(&mut self, rx: crossbeam_channel::Receiver<()>) {
        self.os.show = Some(rx);
    }

    fn with(mut cx: AppCtx) -> Self {
        let h = dev::hooks();
        if !h.me.is_empty() {
            let mut p = h.me.split('|').map(str::to_owned);
            let mut next = || p.next().unwrap_or_default();
            cx.me = Some(lk_model::User { uid: "1".into(), username: next(), nickname: next(), avatar: next(), ..Default::default() });
        }
        for (key, go) in [
            (&h.profile, Go::profile(&h.profile, "", "")),
            (&h.chat, Go::Chat(h.chat.clone())),
            (&h.music, Go::Music(lk_model::Music { id: h.music.clone(), ..Default::default() })),
        ] {
            if !key.is_empty() {
                cx.go(go);
            }
        }
        Self {
            cx,
            hub: Hub::default(),
            captcha: CaptchaView::default(),
            expired: None,
            sidebar: Sidebar::default(),
            quick: QuickOpen::default(),
            accounts: Default::default(),
            language: Default::default(),
            group: Default::default(),
            glow: CoverGlow::new("app"),
            section: h.tab.unwrap_or(Section::ForYou),
            sections: HashMap::new(),
            tabs: Vec::new(),
            next_tab: 0,
            current: 0,
            overlay: None,
            floating: None,
            login: None,
            seen: None,
            since: 0.0,
            painted: None,
            runner: dev::Runner::default(),
            title: String::new(),
            tidy: Some(Instant::now() + Duration::from_secs(12)),
            next_trim: Instant::now() + Duration::from_secs(45),
            os: Os::default(),
        }
    }

    fn view(&self) -> View {
        match self.current.checked_sub(1).and_then(|i| self.tabs.get(i)) {
            Some((id, _)) => View::Tab(*id),
            None => View::Section(self.section),
        }
    }

    fn page(&mut self, v: View) -> Option<&mut Box<dyn Page>> {
        match v {
            View::Section(s) => self.sections.get_mut(&s).map(|s| &mut s.page),
            View::Tab(id) => self.tabs.iter_mut().find(|t| t.0 == id).map(|t| &mut t.1.page),
        }
    }

    fn go(&mut self, to: Go) {
        match to {
            Go::Section(s) => {
                self.close_overlay();
                (self.section, self.current) = (s, 0);
            }
            Go::Chat(_) => {
                self.close_overlay();
                (self.section, self.current) = (Section::Messages, 0);
                self.open_section(Section::Messages);
                if let Some(p) = self.sections.get_mut(&Section::Messages) {
                    p.page.goto(&to, &mut self.cx);
                }
            }
            Go::Group(g) if !g.conv_id.is_empty() && self.cx.clients.dm.conversation(&g.conv_id).is_some() => self.go(Go::Chat(g.conv_id)),
            Go::Group(g) => self.group.ask(g),
            Go::Profile { ref username, .. } if username.is_empty() => {}
            Go::Search(ref q) if q.trim().is_empty() => {}
            Go::Search(ref q) => {
                self.cx.settings.add_search(q);
                self.open_tab(to, true);
            }
            Go::Video { ref id, .. } if id.is_empty() => {}
            Go::Link(link) => crate::links::open(&link, &mut self.cx),
            Go::Profile { .. } | Go::Settings(_) | Go::Music(_) | Go::Video { .. } => {
                self.close_overlay();
                self.open_tab(to, true);
            }
            Go::LiveTab { focus, .. } => self.open_tab(to, focus),
            Go::Floating(_) => self.floating = Some(pages::overlay(&to, &mut self.cx)),
            Go::Live { .. } | Go::Stories { .. } | Go::Image { .. } => {
                self.close_overlay();
                self.cx.under_image = matches!(to, Go::Image { .. });
                let mut page = pages::overlay(&to, &mut self.cx);
                page.active(true, &mut self.cx);
                self.overlay = Some(page);
            }
            Go::LiveUser(name) => self.hub.find_live(name, &self.cx),
            Go::CloseOverlay => self.close_overlay(),
            Go::CloseTab => self.close_tab(self.current),
            Go::Language => self.language.open(),
            Go::Accounts => self.accounts.open(&self.cx),
            Go::Quick(text) => self.quick.open_with(&self.cx, &text),
        }
    }

    fn close_overlay(&mut self) {
        if let Some(mut p) = self.overlay.take() {
            p.active(false, &mut self.cx);
            self.cx.state.story_loading.clear();
            (self.cx.under_image, self.cx.waiting) = (false, false);
        }
    }

    fn same(a: &Go, b: &Go) -> bool {
        match (a, b) {
            (Go::Profile { username: a, .. }, Go::Profile { username: b, .. }) => a == b,
            (Go::Search(a), Go::Search(b)) => a.trim().to_lowercase() == b.trim().to_lowercase(),
            (Go::Settings(_), Go::Settings(_)) => true,
            (Go::Music(a), Go::Music(b)) => a.id == b.id,
            (Go::Video { id: a, .. }, Go::Video { id: b, .. }) => a == b,
            (Go::LiveTab { room: a, .. }, Go::LiveTab { room: b, .. }) => a.id == b.id,
            _ => false,
        }
    }

    fn open_tab(&mut self, to: Go, focus: bool) {
        if let Some(i) = self.tabs.iter().position(|(_, t)| Self::same(&t.from, &to)) {
            self.tabs[i].1.page.goto(&to, &mut self.cx);
            if focus {
                self.current = i + 1;
            }
            return;
        }
        let (title, avatar, icon) = match &to {
            Go::Profile { username, nickname, avatar } => {
                (if nickname.is_empty() { format!("@{username}") } else { nickname.clone() }, avatar.clone(), "")
            }
            Go::Search(q) => (q.trim().to_owned(), String::new(), "search"),
            Go::Settings(_) => (String::new(), String::new(), "settings"),
            Go::Music(m) => (m.title.clone(), String::new(), "music"),
            Go::Video { username, .. } => (if username.is_empty() { String::new() } else { format!("@{username}") }, String::new(), "play"),
            Go::LiveTab { room, .. } => {
                let o = &room.owner;
                (format!("LIVE · {}", if o.nickname.is_empty() { &o.username } else { &o.nickname }), String::new(), "tv")
            }
            _ => return,
        };
        let page = pages::tab(&to, &mut self.cx);
        self.next_tab += 1;
        self.tabs.push((self.next_tab, Tab { from: to, title, avatar, icon, page }));
        if focus {
            self.current = self.tabs.len();
        }
    }

    fn close_tab(&mut self, i: usize) {
        if i == 0 || i > self.tabs.len() {
            return;
        }
        let (_, mut t) = self.tabs.remove(i - 1);
        t.page.active(false, &mut self.cx);
        if self.current == i {
            self.current = i.min(self.tabs.len());
        } else if self.current > i {
            self.current -= 1;
        }
    }

    fn open_section(&mut self, s: Section) {
        let cx = &mut self.cx;
        self.sections.entry(s).or_insert_with(|| Slot { page: pages::section(s, cx), hidden: None });
    }

    fn follow_view(&mut self, ctx: &Context) {
        let now = self.view();
        if let View::Section(s) = now {
            self.open_section(s);
        }
        if self.seen != Some(now) {
            if let Some(old) = self.seen.take() {
                self.close_overlay();
                self.set_active(old, false);
            }
            self.seen = Some(now);
            self.since = ctx.time();
            self.set_active(now, true);
            self.tidy = Some(Instant::now() + Duration::from_millis(2500));
        }
        let mut soon = None;
        self.sections.retain(|_, s| match s.hidden {
            Some(at) if !s.page.keep() => {
                let left = FORGET.saturating_sub(at.elapsed());
                soon = Some(soon.unwrap_or(left).min(left));
                !left.is_zero()
            }
            _ => true,
        });
        if let Some(left) = soon {
            ctx.request_repaint_after(left + Duration::from_millis(20));
        }
    }

    fn set_active(&mut self, v: View, on: bool) {
        match v {
            View::Section(s) => {
                if let Some(slot) = self.sections.get_mut(&s) {
                    slot.hidden = (!on).then(Instant::now);
                    slot.page.active(on, &mut self.cx);
                }
            }
            View::Tab(id) => {
                if let Some((_, t)) = self.tabs.iter_mut().find(|t| t.0 == id) {
                    t.page.active(on, &mut self.cx);
                }
            }
        }
    }

    fn update(&mut self, ctx: &Context) {
        self.cx.keep_volume();
        for e in self.cx.clients.poll() {
            if matches!(e, crate::clients::Event::Language) {
                crate::text::reload(ctx);
            }
            let order = self.hub.event(&e, &mut self.cx);
            self.group.event(&e, &mut self.cx);
            self.runner.event(&e, &mut self.cx);
            for s in self.sections.values_mut() {
                s.page.event(&e, &mut self.cx);
            }
            for (_, t) in &mut self.tabs {
                t.page.event(&e, &mut self.cx);
            }
            for p in [&mut self.overlay, &mut self.floating, &mut self.login].into_iter().flatten() {
                p.event(&e, &mut self.cx);
            }
            match order {
                Some(hub::Order::LoggedOut) => {
                    self.close_overlay();
                    self.floating = None;
                    (self.section, self.current) = (Section::ForYou, 0);
                    self.tabs.clear();
                    self.sections.clear();
                    self.seen = None;
                }
                Some(hub::Order::Expired(title, message)) => self.expired = Some((title, message)),
                None => {}
            }
        }
        self.cx.section = (self.current == 0).then_some(self.section);
        self.hub.tick(&mut self.cx);
        for a in self.cx.alerts.take_clicked() {
            self.show_window(ctx);
            self.go(if a.conv_id.is_empty() { Go::Section(Section::Notifications) } else { Go::Chat(a.conv_id) });
        }
        for to in std::mem::take(&mut self.cx.going) {
            self.go(to);
        }
        self.cx.updates.tick(self.cx.settings.app.check_updates);
        if self.cx.updates.quit && !self.os.quitting {
            self.os.quitting = true;
            ctx.send_viewport_cmd(ViewportCommand::Close);
        }
        self.system(ctx);

        let total = self.cx.unread + self.cx.messages_unread;
        let title = if total > 0 { format!("({total}) LinkTok") } else { "LinkTok".into() };
        if title != self.title {
            ctx.send_viewport_cmd(ViewportCommand::Title(title.clone()));
            self.title = title;
        }
        let light = ctx.system_theme() == Some(egui::Theme::Light);
        let t = self.cx.settings.current_theme(light);
        if self.painted != Some(t) {
            self.painted = Some(t);
            theme::apply(ctx, t);
            if self.os.window != 0 {
                let rgb = |c: egui::Color32| [c.r(), c.g(), c.b()];
                lk_desktop::window::set_title_bar(lk_desktop::hwnd(self.os.window), rgb(t.surface), rgb(t.text), !t.light);
            }
        }
    }

    fn system(&mut self, ctx: &Context) {
        use lk_desktop::tray::TrayEvent;
        let events: Vec<_> = self.os.events.iter().flat_map(|r| r.try_iter()).collect();
        for e in events {
            match e {
                TrayEvent::OpenRequested => self.show_window(ctx),
                TrayEvent::Activated => {
                    self.show_window(ctx);
                    let chat = self.hub.last_chat.clone();
                    self.go(if chat.is_empty() { Go::Section(Section::Notifications) } else { Go::Chat(chat) });
                }
                TrayEvent::QuitRequested => {
                    self.os.quitting = true;
                    ctx.send_viewport_cmd(ViewportCommand::Close);
                }
            }
        }
        if self.os.show.as_ref().is_some_and(|r| r.try_iter().count() > 0) {
            self.show_window(ctx);
        }
        if let (Some((title, text)), Some(t)) = (self.cx.tray_notice.take(), &self.os.tray) {
            t.notify(&title, &text);
        }
        let total = self.cx.unread + self.cx.messages_unread;
        if total != self.os.unread {
            self.os.unread = total;
            if let Some(t) = &self.os.tray {
                t.set_unread(total.max(0) as usize);
            }
        }
        let close = ctx.input_for(egui::ViewportId::ROOT, |i| i.viewport().close_requested());
        if close
            && !self.os.quitting
            && self.cx.settings.app.close_to_tray
            && let Some(tray) = self.os.tray.as_ref().filter(|t| t.visible())
        {
            ctx.send_viewport_cmd(ViewportCommand::CancelClose);
            ctx.send_viewport_cmd(ViewportCommand::Visible(false));
            self.os.tucked = true;
            if !self.cx.settings.app.tray_told {
                self.cx.settings.app.tray_told = true;
                self.cx.settings.save();
                tray.notify(
                    tr!("LinkTok sigue abierto"),
                    tr!("Está junto al reloj. Para cerrarlo del todo: clic derecho en su ícono › Salir."),
                );
            }
        }
    }

    fn show_window(&mut self, ctx: &Context) {
        ctx.send_viewport_cmd_to(egui::ViewportId::ROOT, ViewportCommand::Visible(true));
        ctx.send_viewport_cmd_to(egui::ViewportId::ROOT, ViewportCommand::Minimized(false));
        ctx.send_viewport_cmd_to(egui::ViewportId::ROOT, ViewportCommand::Focus);
        self.os.tucked = false;
        if self.os.window != 0 {
            lk_desktop::window::bring_to_front(lk_desktop::hwnd(self.os.window));
        }
    }

    pub fn alert_user(cx: &AppCtx) {
        if cx.settings.notify.sound {
            lk_desktop::window::play_sound();
        }
        if !cx.focused {
            Self::flash(cx);
        }
    }

    pub fn flash(cx: &AppCtx) {
        cx.ctx.send_viewport_cmd_to(egui::ViewportId::ROOT, ViewportCommand::RequestUserAttention(egui::UserAttentionType::Informational));
    }

    fn trim(&mut self, ctx: &Context) {
        let now = Instant::now();
        if self.tidy.is_some_and(|t| now >= t) {
            self.tidy = None;
            std::thread::spawn(|| lk_desktop::memory::trim(true));
        } else if now >= self.next_trim {
            self.next_trim = now + Duration::from_secs(45);
            std::thread::spawn(|| lk_desktop::memory::trim(false));
        }
        if let Some(t) = self.tidy {
            ctx.request_repaint_after(t.saturating_duration_since(now) + Duration::from_millis(10));
        }
    }

    fn shortcuts(&mut self, ctx: &Context) {
        let hit = |m, k| ctx.input_mut(|i| i.consume_key(m, k));
        if self.login.is_none() && (hit(Modifiers::COMMAND, Key::K) || hit(Modifiers::COMMAND, Key::P)) {
            self.quick.toggle(&self.cx);
        }
        if hit(Modifiers::COMMAND | Modifiers::SHIFT, Key::L) {
            self.cx.credits.show_now(ctx);
        }
        if hit(Modifiers::COMMAND, Key::W) {
            self.close_tab(self.current);
        }
        let n = self.tabs.len() + 1;
        if hit(Modifiers::COMMAND | Modifiers::SHIFT, Key::Tab) {
            self.current = (self.current + n - 1) % n;
        } else if hit(Modifiers::COMMAND, Key::Tab) {
            self.current = (self.current + 1) % n;
        }
    }

    pub fn draw(&mut self, ui: &mut Ui) {
        let ctx = ui.ctx().clone();
        anim::frame();
        self.update(&ctx);
        self.shortcuts(&ctx);
        self.follow_view(&ctx);
        let over = self.overlay.is_some() && !self.cx.waiting;
        self.cx.covered = over && !self.cx.under_image;

        let t = theme();
        let full = ui.max_rect();
        ui.painter().rect_filled(full, 0.0, t.bg);
        if self.cx.settings.look.ambient && !self.cx.state.ambient_cover.is_empty() {
            self.glow.paint(ui.painter(), full, &self.cx.images, &self.cx.state.ambient_cover, false);
            ui.painter().rect_filled(full, 0.0, alpha(t.bg, if t.light { 0.88 } else { 0.87 }));
        }

        let compact = full.width() < 1100.0;
        let width = if compact { sidebar::NARROW } else { sidebar::WIDE };
        let width = anim::value(&ctx, Id::unique("ancho del menú"), width, 200, Ease::OutCubic).round();
        let side = Rect::from_min_max(full.min, pos2(full.left() + width, full.bottom()));
        let content = Rect::from_min_max(pos2(side.right(), full.top()), full.max);
        let settings = self.current.checked_sub(1).is_some_and(|i| matches!(self.tabs[i].1.from, Go::Settings(_)));
        let marks = Marks { section: (self.current == 0).then_some(self.section), settings };

        let strip = anim::value(
            &ctx,
            Id::unique("alto de las pestañas"),
            if self.tabs.is_empty() { 0.0 } else { tab_strip::HEIGHT },
            160,
            Ease::OutCubic,
        );
        let pages = Rect::from_min_max(pos2(content.left(), content.top() + strip.round()), content.max);

        let show = Ease::OutCubic.at(((ctx.time() - self.since) / 0.18) as f32);
        if show < 1.0 {
            ctx.request_repaint();
        }
        let view = self.view();
        let section = self.section;
        let page = match view {
            View::Section(_) => self.sections.get_mut(&section).map(|s| &mut s.page),
            View::Tab(id) => self.tabs.iter_mut().find(|t| t.0 == id).map(|t| &mut t.1.page),
        };
        let mut done = false;
        if let Some(page) = page {
            let id = match view {
                View::Section(s) => Id::unique(("sección", s)),
                View::Tab(id) => Id::unique(("pestaña", id)),
            };
            let mut child = ui.new_child(egui::UiBuilder::new().id_salt(id).max_rect(pages));
            child.set_clip_rect(pages);
            child.set_opacity(show);
            page.ui(&mut child, &mut self.cx);
            done = page.done();
        }
        for (_, t) in &mut self.tabs {
            if let Some((title, avatar)) = t.page.title() {
                t.title = title;
                if !avatar.is_empty() {
                    t.avatar = avatar;
                }
            }
        }
        if done && self.current > 0 {
            self.close_tab(self.current);
        }
        if strip > 0.0 {
            let rect = Rect::from_min_size(content.min, vec2(content.width(), strip.round()));
            let infos: Vec<TabInfo> =
                self.tabs.iter().map(|(_, t)| TabInfo { title: t.shown(), avatar: &t.avatar, icon: t.icon }).collect();
            let action = at(ui, rect, |ui| {
                ui.set_clip_rect(rect);
                tab_strip::show(
                    ui,
                    &self.cx,
                    Rect::from_min_size(rect.min, vec2(rect.width(), tab_strip::HEIGHT)),
                    section,
                    &infos,
                    self.current,
                )
            });
            match action {
                Some(TabAction::Select(i)) => self.current = i,
                Some(TabAction::Close(i)) => self.close_tab(i),
                None => {}
            }
        }
        at(ui, side, |ui| self.sidebar.show(ui, &mut self.cx, side, compact, &marks));

        if let Some(page) = &mut self.overlay {
            if over {
                crate::components::overlay(&ctx, "encima", Order::Middle, content, |ui| page.ui(ui, &mut self.cx));
            }
            if page.done() {
                self.close_overlay();
                ctx.request_repaint();
            }
        }
        if let Some(page) = &mut self.floating {
            page.ui(ui, &mut self.cx);
            if page.done() {
                self.floating = None;
            }
        }
        if !self.cx.clients.services.has_session() && dev::hooks().me.is_empty() {
            let page = self.login.get_or_insert_with(|| pages::login(&mut self.cx));
            crate::components::overlay(&ctx, "entrada", Order::Middle, full, |ui| page.ui(ui, &mut self.cx));
        } else {
            self.login = None;
        }
        self.captcha.window = self.os.window;
        self.captcha.show(&ctx, &self.cx, content);
        if let Some((title, message)) = &self.expired
            && captcha_view::expired(&ctx, title, message)
        {
            self.expired = None;
            self.cx.clients.api.drop_expired_session();
        }
        let mut quick = std::mem::take(&mut self.quick);
        quick.show(&ctx, &mut self.cx);
        self.quick = quick;
        self.accounts.show(&ctx, &mut self.cx);
        let mut language = std::mem::take(&mut self.language);
        language.show(&ctx, &mut self.cx);
        self.language = language;
        self.group.show(&ctx, &self.cx);
        self.cx.credits.show(&ctx);
        crate::moved::show(&ctx, &mut self.cx);
        crate::components::confirm_sheet(&ctx, &mut self.cx);
        crate::components::toast(&ctx, &mut self.cx, content);
        let updating = self.login.is_none() && crate::updates::popup(&ctx, &mut self.cx);
        if !settings && !over && !updating && self.login.is_none() {
            crate::updates::offer_shortcuts(&mut self.cx);
        }

        self.cx.alerts.show(&ctx, &self.cx.images, self.work_area());
        let mut runner = std::mem::take(&mut self.runner);
        runner.tick(&mut self.cx, |cx, act| match view {
            View::Section(s) => self.sections.get_mut(&s).and_then(|s| s.page.dev(act, cx)),
            View::Tab(id) => self.tabs.iter_mut().find(|t| t.0 == id).and_then(|(_, t)| t.page.dev(act, cx)),
        });
        self.runner = runner;
        if !self.cx.going.is_empty() {
            ctx.request_repaint();
        }
        self.cx.images.end_frame();
        self.cx.typing = ctx.text_edit_focused();
        self.trim(&ctx);
    }

    fn work_area(&self) -> Rect {
        let a = lk_desktop::window::work_area((self.os.window != 0).then(|| lk_desktop::hwnd(self.os.window)));
        let k = 1.0 / a.scale;
        Rect::from_min_size(pos2(a.x as f32 * k, a.y as f32 * k), vec2(a.width as f32 * k, a.height as f32 * k))
    }

    pub fn current_page(&mut self) -> Option<&mut Box<dyn Page>> {
        let v = self.view();
        self.page(v)
    }
}

pub fn extras(cx: &mut AppCtx, area: Rect) {
    let ctx = cx.ctx.clone();
    anim::frame();
    crate::components::confirm_sheet(&ctx, cx);
    crate::components::toast(&ctx, cx, area);
    cx.images.end_frame();
}

pub fn fast_wheel(events: &mut Vec<Event>) {
    let old = std::mem::take(events);
    for e in old {
        match e {
            Event::MouseWheel { unit: egui::MouseWheelUnit::Line, delta, phase: egui::TouchPhase::Move, source, modifiers }
                if !modifiers.command =>
            {
                let total = delta * 144.0;
                let n = (total.length() / 7.5).ceil().max(1.0);
                for _ in 0..n as usize {
                    events.push(Event::MouseWheel {
                        unit: egui::MouseWheelUnit::Point,
                        delta: total / n,
                        phase: egui::TouchPhase::Move,
                        source,
                        modifiers,
                    });
                }
            }
            e => events.push(e),
        }
    }
}

impl eframe::App for Shell {
    fn logic(&mut self, ctx: &Context, _: &mut eframe::Frame) {
        let (shown, focused) = ctx.input(|i| (i.viewport().visible() != Some(false), i.viewport().focused != Some(false)));
        let shown = shown && !self.os.tucked;
        let hidden_now = self.cx.shown && !shown;
        if self.cx.shown != shown {
            let _ = self.cx.clients.sender().send(crate::clients::Event::Shown(shown));
        }
        (self.cx.shown, self.cx.focused) = (shown, focused);
        if hidden_now {
            self.tidy = Some(Instant::now() + Duration::from_secs(15));
        }
        if !shown {
            self.update(ctx);
            lk_update::started_ok();
            if !self.cx.alerts.is_empty() || self.floating.is_some() || dev::hooks().hide {
                ctx.send_viewport_cmd(ViewportCommand::RequestPaintWhileHidden);
            }
            self.trim(ctx);
        }
    }

    fn ui(&mut self, ui: &mut Ui, frame: &mut eframe::Frame) {
        dev::meter(frame);
        self.cx.media.attach(frame);
        self.draw(ui);
        lk_update::started_ok();
    }

    fn on_exit(&mut self, _: Option<&eframe::glow::Context>) {
        self.cx.keep_volume();
        self.cx.media.save_speed();
        self.cx.clients.captcha.dismiss();
    }

    fn clear_color(&self, _: &egui::Visuals) -> [f32; 4] {
        [0.0; 4]
    }

    fn persist_egui_memory(&self) -> bool {
        false
    }

    fn raw_input_hook(&mut self, _: &Context, raw: &mut egui::RawInput) {
        if raw.viewport_id == egui::ViewportId::ROOT {
            raw.events.append(&mut self.runner.events);
            raw.focused |= !dev::hooks().acts.is_empty();
        }
        fast_wheel(&mut raw.events);
    }
}

pub(crate) fn overlay_style(title: &str) -> bool {
    bare_viewport(title) && lk_desktop::window::find_own(title).map(lk_desktop::window::make_overlay).is_some()
}

pub fn bare_viewport(title: &str) -> bool {
    lk_desktop::window::find_own(title).map(lk_desktop::window::bare_window).is_some()
}

pub fn run() -> eframe::Result {
    lk_data::no_dumps();
    dev::init_log();
    let h = dev::hooks();
    #[cfg(not(windows))]
    if !lk_desktop::libraries::check() {
        std::process::exit(1);
    }
    let instance = if h.testing {
        None
    } else {
        match lk_desktop::instance::claim() {
            Some(i) => Some(i),
            None => return Ok(()),
        }
    };
    if !h.testing {
        crate::clients::prepare();
    }
    {
        use egui::epaint::text::lcd::{Order, want};
        let on = lk_desktop::window::clear_type().filter(|_| std::env::var_os("LK_DEV_NOCLEARTYPE").is_none());
        want(on.map(|rgb| if rgb { Order::Rgb } else { Order::Bgr }));
    }
    let (w, height) = h.size.unwrap_or((1280.0, 800.0));
    let mut viewport = egui::ViewportBuilder::default()
        .with_title("LinkTok")
        .with_inner_size([w, height])
        .with_min_inner_size([900.0, 600.0])
        .with_visible(!h.hide)
        .with_active(!h.testing);
    #[cfg(windows)]
    {
        viewport = viewport.with_icon(egui::IconData::default());
    }

    #[cfg(not(windows))]
    {
        let icon = egui::IconData { rgba: lk_desktop::icon::app_icon(128), width: 128, height: 128 };
        viewport = viewport.with_icon(icon).with_app_id("linktok");
    }
    let options = eframe::NativeOptions {
        viewport,
        renderer: eframe::Renderer::Glow,
        persist_window: false,
        glow_options: eframe::egui_glow::GlowConfiguration { vsync: std::env::var_os("LK_DEV_NOVSYNC").is_none(), ..Default::default() },
        dithering: false,
        ..Default::default()
    };
    let done = eframe::run_native(
        "LinkTok",
        options,
        Box::new(move |cc| {
            let mut shell = Shell::new(cc);
            if let Some(i) = instance {
                let (tx, rx) = crossbeam_channel::unbounded();
                let wake = shell.cx.clients.wake.clone();
                i.listen(move || {
                    let _ = tx.send(());
                    wake();
                });
                shell.on_show_request(rx);
                Box::leak(Box::new(i));
            }
            Ok(Box::new(shell))
        }),
    );
    lk_api::captcha_closed(Duration::from_secs(5));
    if let Err(e) = &done {
        log::error!("{e}");
        if !h.testing || cfg!(not(windows)) {
            lk_desktop::instance::tell(&format!("LinkTok no puede abrirse / LinkTok can't start:\n{e}"));
        }
    }
    done
}

#[cfg(test)]
mod tests {
    use super::*;

    fn shell() -> Shell {
        let ctx = Context::default();
        crate::install(&ctx);
        let mut s = Shell::with(AppCtx::offline(&ctx));
        s.cx.going.clear();
        s
    }

    fn frame(s: &mut Shell, time: f64) {
        let ctx = s.cx.ctx.clone();
        let input = egui::RawInput {
            time: Some(time),
            screen_rect: Some(Rect::from_min_size(egui::Pos2::ZERO, vec2(1280.0, 800.0))),
            ..Default::default()
        };
        ctx.run_ui(input, |ui| s.draw(ui)).drop_without_applying_deltas();
    }

    #[test]
    fn pestanas_como_chrome() {
        let mut s = shell();
        for u in ["a", "b", "c", "b"] {
            s.go(Go::profile(u, "", ""));
        }
        assert_eq!((s.tabs.len(), s.current), (3, 2));
        s.close_tab(2);
        assert_eq!((s.tabs.len(), s.current), (2, 2));
        s.close_tab(2);
        s.close_tab(1);
        assert_eq!((s.tabs.len(), s.current), (0, 0));
        s.go(Go::Search("  ".into()));
        assert!(s.tabs.is_empty());
    }

    #[test]
    fn las_secciones_se_sueltan_a_los_dos_minutos() {
        let mut s = shell();
        frame(&mut s, 1.0);
        s.cx.go(Go::Section(Section::Saved));
        frame(&mut s, 2.0);
        s.cx.go(Go::Section(Section::Explore));
        frame(&mut s, 3.0);
        assert!(s.sections.contains_key(&Section::Saved));
        s.sections.get_mut(&Section::Saved).unwrap().hidden = Some(Instant::now() - FORGET);
        frame(&mut s, 4.0);
        assert!(!s.sections.contains_key(&Section::Saved) && s.sections.contains_key(&Section::Explore));
    }

    #[test]
    fn rueda_de_golpe() {
        let mut e = vec![Event::MouseWheel {
            unit: egui::MouseWheelUnit::Line,
            delta: vec2(0.0, -2.0),
            phase: egui::TouchPhase::Move,
            source: egui::MouseWheelSource::Wheel,
            modifiers: Modifiers::NONE,
        }];
        fast_wheel(&mut e);
        let sum: f32 = e.iter().map(|e| if let Event::MouseWheel { delta, .. } = e { delta.y } else { 0.0 }).sum();
        assert!((sum + 288.0).abs() < 0.01 && e.len() > 30);
    }
}
