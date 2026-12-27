use crate::app::{AppCtx, Go, Section};
use crate::clients::Event;
use crate::desktop::Alert;
use crate::player::MediaEvent;
use crate::shell::Shell;
use crate::state::{BLOCKED, format_clock, format_left};
use lk_api::CaptchaEvent;
use lk_lang::tr;
use lk_model::{Notice, NoticeKind};
use lk_net::Account;
use std::collections::HashSet;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

const MINUTE: Duration = Duration::from_secs(60);
const STORIES: Duration = Duration::from_secs(15 * 60);
const HOUR_MS: i64 = 3_600_000;

#[derive(Default)]
pub(crate) struct Hub {
    minute: Option<Instant>,
    stories: Option<Instant>,
    baseline: bool,
    last_notice: i64,
    warned: HashSet<String>,
    replied: HashSet<String>,
    pub last_chat: String,
    live_user: String,
    page: &'static str,
    size: (i32, i32),
    window: Option<(bool, bool)>,
}

pub(crate) enum Order {
    LoggedOut,
    Expired(String, String),
}

impl Hub {
    fn arrive(&mut self) {
        let now = Instant::now();
        self.minute.get_or_insert(now);
        self.stories.get_or_insert(now);
    }

    pub fn event(&mut self, e: &Event, cx: &mut AppCtx) -> Option<Order> {
        match e {
            Event::Api(e) => return self.api(e, cx),
            Event::Dm(e) => self.dm(e, cx),
            Event::Live(e) => self.live(e, cx),
            Event::Captcha(CaptchaEvent::Solved) => cx.toast(tr!("Verificación lista, ya puedes seguir"), "check"),
            Event::Link(target) => crate::links::go(target.clone(), cx),
            Event::Recovered => {
                let now = Instant::now();
                self.minute = self.minute.map(|_| now);
                self.stories = self.stories.map(|_| now);
                cx.images.retry();
            }
            Event::Language => {
                cx.clients.dm.language_changed();
                cx.clients.live.language_changed();
            }
            Event::Media(MediaEvent::DownloadFinished { key, paths, error }) => {
                if let (Some(id), Some(known), "") = (key.strip_prefix("vid:"), &mut cx.state.downloads, error.as_str()) {
                    known.insert(id.into());
                }
                match (error.as_str(), paths.len()) {
                    ("", 0 | 1) => cx.toast(tr!("Guardado en Descargas › LinkTok Downloads"), "download"),
                    ("", n) => cx.toast(tr!("%n archivo(s) guardado(s) en LinkTok Downloads", n = n), "download"),
                    (e, _) => cx.toast(tr!("No se pudo descargar: %1", e), "alert"),
                }
            }
            _ => {}
        }
        None
    }

    fn api(&mut self, e: &lk_api::Event, cx: &mut AppCtx) -> Option<Order> {
        use lk_api::Event::*;
        match e {
            MeReceived(me) => {
                if !lk_net::guard::armed() {
                    cx.clients.watch_country();
                }
                cx.me = Some(me.clone());
                own(cx);
                cx.media.set_cookies(&cx.clients.api.cookie_header());
                self.arrive();
            }
            MeError(why) => log::warn!("cuenta no reconocida: {why}"),
            LoginSuccess { user, .. } => {
                own(cx);
                cx.clients.watch_country();
                if !user.username.is_empty() {
                    cx.me = Some(user.clone());
                    self.arrive();
                }
                cx.clients.api.fetch_me();
            }
            AccountRemoved(uid, others) => _ = cx.clients.forget_account(uid, *others, &cx.images),
            AccountForgotten(uid) => _ = cx.clients.storage.as_ref().map(|s| s.clear_of(uid)),
            AccountError(why) => cx.toast(why, "alert"),
            HasSessionChanged => cx.media.set_cookies(&cx.clients.api.cookie_header()),
            LoggedOut => {
                lk_net::guard::disarm();
                cx.replies.clear();
                *self = Self { size: self.size, window: self.window, ..Default::default() };
                (cx.me, cx.unread, cx.messages_unread) = (None, 0, 0);
                cx.unread_by_group.clear();
                cx.state.forget_account();
                own(cx);
                return Some(Order::LoggedOut);
            }
            SessionExpired { title, message } => {
                if !cx.focused {
                    cx.tray_notice = Some((title.clone(), message.clone()));
                    Shell::flash(cx);
                }
                return Some(Order::Expired(title.clone(), message.clone()));
            }
            StoryUsersReceived(users) => {
                users.iter().for_each(|u| cx.clients.api.ask_stories(&u.uid));
                cx.state.story_users.clone_from(users);
            }
            StoriesKnown(found) => cx.state.stories_known(found.clone()),
            SuggestionsReceived { keyword, suggestions } => cx.state.suggestions = (keyword.clone(), suggestions.clone()),
            SearchGuideReceived(words) => cx.state.guide = words.iter().map(|w| (w.word.clone(), w.hot)).collect(),
            UserBlockResult { ok: false, error, .. } => cx.toast(tr!("No se pudo cambiar: %1", error), "alert"),
            UserBlockResult { uid, blocked, .. } => {
                block(uid, *blocked, 0, cx);
                cx.toast(if *blocked { tr!("Cuenta bloqueada") } else { tr!("Cuenta desbloqueada") }, "check");
            }
            ProfileReceived { profile: p, .. } if !p.partial => block(&p.user.uid, p.user.relation == BLOCKED, p.user.relation, cx),
            FollowResult { user_id, ok, follow_status, error } => {
                if *ok {
                    cx.state.set_relation(user_id, *follow_status);
                } else {
                    cx.state.undo_relation(user_id);
                    cx.toast(if error.is_empty() { tr!("No se pudo completar") } else { error }, "alert");
                }
            }
            CaptchaRequired(data) => cx.clients.captcha.request(data),
            NoticeCountReceived(counts) => {
                let total = i64::from(counts.get(&500).copied().unwrap_or(0));
                let grew = total > cx.unread;
                cx.unread_by_group.clone_from(counts);
                cx.unread = total;
                if !self.baseline || grew {
                    cx.clients.api.fetch_notifications(500, 0, self.last_notice, false, "poll");
                }
            }
            NotificationsReceived { tag, items, .. } if tag == "poll" => self.notices(items, cx),
            _ => {}
        }
        None
    }

    fn notices(&mut self, items: &[Notice], cx: &mut AppCtx) {
        let fresh: Vec<&Notice> = items.iter().filter(|n| n.time > self.last_notice && !n.read).collect();
        self.last_notice = items.iter().map(|n| n.time).fold(self.last_notice, i64::max);
        if !std::mem::replace(&mut self.baseline, true) || fresh.is_empty() {
            return;
        }
        let prefs = &cx.settings.notify;
        if cx.looking_at(Section::Notifications) || cx.focused && !prefs.when_active {
            return;
        }
        let wanted: Vec<&Notice> = fresh
            .into_iter()
            .filter(|n| match n.kind {
                NoticeKind::Comment => prefs.comments,
                NoticeKind::Mention => prefs.mentions,
                NoticeKind::Like => prefs.likes,
                NoticeKind::Follow => prefs.follows,
                _ => prefs.system,
            })
            .collect();
        for n in wanted.iter().take(3) {
            cx.alerts.push(notice_alert(n));
        }
        match wanted.len() {
            0 => return,
            n if n > 3 => cx.alerts.push(Alert {
                key: "notices-more".into(),
                kind: "system".into(),
                title: tr!("Notificaciones").into(),
                text: tr!("Y %n notificación(es) más", n = n - 3),
                ..Default::default()
            }),
            _ => {}
        }
        Shell::alert_user(cx);
    }

    fn dm(&mut self, e: &lk_dm::Event, cx: &mut AppCtx) {
        use lk_dm::Event::*;
        match e {
            ChatActionResult { conv_id, action: "block", ok: true, .. } => {
                if let Some(c) = cx.clients.dm.conversation(conv_id) {
                    block(&c.peer_uid, c.blocked, 0, cx);
                }
            }
            ChatReady { conv_id, .. } => {
                if let Some(i) = cx.replies.iter().position(|r| conv_id.split(':').any(|p| p == r.0)) {
                    let (_, text, story) = cx.replies.remove(i);
                    cx.clients.dm.share_video(conv_id, &story);
                    self.replied.insert(cx.clients.dm.send_text(conv_id, &text, None, &Default::default()));
                }
            }
            ChatFailed { error } if !cx.replies.is_empty() => {
                cx.replies.clear();
                cx.toast(tr!("No se pudo enviar: %1", error), "alert");
            }
            SendResult { client_id, ok, error, .. } if self.replied.remove(client_id) => {
                let (text, icon) =
                    if *ok { (tr!("Mensaje enviado").to_owned(), "check") } else { (tr!("No se pudo enviar: %1", error), "alert") };
                cx.toast(text, icon);
            }
            UnreadTotalChanged => cx.messages_unread = i64::from(cx.clients.dm.unread_total()),
            FavoriteStickerResult { added, error } => match (error.as_str(), added) {
                ("", true) => cx.toast(tr!("Sticker agregado a favoritos"), "star"),
                ("", false) => cx.toast(tr!("Sticker quitado de favoritos"), "star"),
                (e, _) => cx.toast(e, "alert"),
            },
            IncomingMessage { message, conversation } => {
                let (m, c, prefs) = (message, conversation, &cx.settings.notify);
                if cx.looking_at(Section::Messages) || cx.focused && !prefs.when_active {
                    return;
                }
                if c.muted || m.kind == lk_dm::Kind::System || !(if c.request { prefs.requests } else { prefs.messages }) {
                    return;
                }
                self.last_chat.clone_from(&m.conv_id);
                cx.alerts.push(message_alert(m, c, prefs.preview));
                Shell::alert_user(cx);
            }
            _ => {}
        }
    }

    fn live(&mut self, e: &lk_live::Event, cx: &mut AppCtx) {
        match e {
            lk_live::Event::CaptchaRequired(data) => cx.clients.captcha.request(data),
            lk_live::Event::UserRoomReceived { username, result } if *username == self.live_user => {
                self.live_user.clear();
                match result {
                    Ok(room) if !room.id.is_empty() => cx.go(Go::LiveTab { room: room.clone(), focus: true }),
                    Err(e) if !e.is_empty() => cx.toast(e, "tv"),
                    _ => cx.toast(tr!("No está en vivo"), "tv"),
                }
            }
            _ => {}
        }
    }

    pub fn find_live(&mut self, username: String, cx: &AppCtx) {
        cx.clients.live.fetch_user_room(&username);
        self.live_user = username;
    }

    pub fn tick(&mut self, cx: &mut AppCtx) {
        let now = Instant::now();
        if self.stories.is_some_and(|t| now >= t) {
            self.stories = Some(now + STORIES);
            cx.clients.api.fetch_story_users();
        }
        if self.minute.is_some_and(|t| now >= t) {
            self.minute = Some(now + MINUTE);
            cx.clients.api.fetch_notice_count();
            self.streaks(cx);
        }
        if let Some(next) = [self.stories, self.minute].into_iter().flatten().min() {
            cx.ctx.request_repaint_after(next.saturating_duration_since(now));
        }

        let page = match cx.section {
            Some(Section::ForYou) => "hot",
            Some(Section::Explore) => "explore",
            Some(Section::Following) => "following",
            Some(Section::Friends) => "friends",
            _ => self.page,
        };
        if page != self.page {
            self.page = page;
            cx.clients.api.set_page(page);
        }
        let area = cx.ctx.content_rect().size();
        let size = (area.x as i32, area.y as i32);
        if cx.shown && size != self.size {
            self.size = size;
            cx.clients.api.set_window_size(size.0, size.1);
        }
        if self.window != Some((cx.shown, cx.focused)) {
            self.window = Some((cx.shown, cx.focused));
            cx.clients.api.set_window_state(cx.shown, cx.focused);
        }
    }

    fn streaks(&mut self, cx: &mut AppCtx) {
        if !cx.settings.notify.streaks || cx.focused && !cx.settings.notify.when_active {
            return;
        }
        let now = SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_millis() as i64);
        let mut any = false;
        for c in cx.clients.dm.conversations() {
            let Some(mark) = streak_mark(&c, now) else { continue };
            if !self.warned.insert(format!("{}|{}|{mark}", c.id, c.streak_deadline)) {
                continue;
            }
            any = true;
            self.last_chat.clone_from(&c.id);
            let (left, until) = (format_left(c.streak_deadline - now), format_clock(c.streak_deadline));
            cx.alerts.push(Alert {
                key: format!("streak:{}", c.id),
                kind: "streak".into(),
                title: tr!("Tu racha con %1 se vence pronto", c.name),
                text: tr!("Racha de %n día(s) · quedan %1. Escríbanse antes de las %2.", n = c.streak, left, until),
                avatar: c.avatar,
                conv_id: c.id,
                ..Default::default()
            });
        }
        if any {
            Shell::alert_user(cx);
        }
    }
}

fn streak_mark(c: &lk_dm::Conversation, now: i64) -> Option<&'static str> {
    let left = c.streak_deadline - now;
    if c.streak <= 0 || c.streak_lit_until <= 0 || left <= 0 || now < c.streak_lit_until {
        return None;
    }
    match left {
        ..=HOUR_MS => Some("1h"),
        l if l <= 3 * HOUR_MS => Some("3h"),
        _ => None,
    }
}

fn notice_alert(n: &Notice) -> Alert {
    let user = n.user.as_ref().map(|u| &u.user);
    let mut who = user.map(|u| if u.nickname.is_empty() { u.username.clone() } else { u.nickname.clone() }).unwrap_or_default();
    if n.users_count > 1 {
        if who.is_empty() {
            who = tr!("Alguien").into();
        }
        who = tr!("%1 y %n más⟦personas⟧", n = n.users_count - 1, who);
    }
    let system = n.kind == NoticeKind::System;
    let title = if system { n.title.clone() } else { who };
    Alert {
        kind: match n.kind {
            NoticeKind::Comment => "comment",
            NoticeKind::Mention => "mention",
            NoticeKind::Like => "like",
            NoticeKind::Follow => "follow",
            _ => "system",
        }
        .into(),
        title: if title.is_empty() { "TikTok".into() } else { title },
        text: if system || n.comment.is_empty() { n.text.clone() } else { tr!("%1: “%2”⟦aviso: comentario⟧", n.text, n.comment) },
        avatar: user.map(|u| u.avatar.clone()).unwrap_or_default(),
        thumb: n.video.as_ref().map(|v| v.cover.clone()).unwrap_or_default(),
        ..Default::default()
    }
}

fn message_alert(m: &lk_dm::Message, c: &lk_dm::Conversation, preview: bool) -> Alert {
    let or = |list: &[&str]| list.iter().find(|s| !s.is_empty()).map_or(String::new(), |s| s.to_string());
    let title = if c.is_group {
        tr!("%1 en %2⟦persona en un grupo⟧", or(&[&m.sender_name, tr!("Alguien")]), c.name)
    } else {
        or(&[&c.name, &m.sender_name, tr!("Mensaje nuevo")])
    };
    let mut text = or(&[&c.last_text, tr!("Nuevo mensaje")]);
    if c.is_group
        && let Some((_, rest)) = text.split_once(": ").filter(|(name, _)| !name.is_empty())
    {
        text = rest.to_owned();
    }
    if !preview {
        text = tr!("Te envió un mensaje").into();
    }
    if c.request {
        text = tr!("Solicitud de mensaje · %1", text);
    }
    Alert {
        key: format!("dm:{}", m.conv_id),
        kind: if c.request { "request" } else { "message" }.into(),
        title,
        text,
        avatar: if c.is_group { or(&[&m.sender_avatar, &c.avatar]) } else { or(&[&c.avatar, &m.sender_avatar]) },
        conv_id: m.conv_id.clone(),
        ..Default::default()
    }
}

fn own(cx: &mut AppCtx) {
    if let Some(s) = &cx.clients.storage {
        s.set_owner(&cx.clients.api.uid());
    }
    cx.settings.searches = cx.clients.api.prefs().search_history();
}

fn block(uid: &str, blocked: bool, free: i32, cx: &mut AppCtx) {
    if (cx.state.relation_of(uid, 0) == BLOCKED) != blocked {
        cx.state.set_relation(uid, if blocked { BLOCKED } else { free });
    }
    cx.clients.dm.mark_blocked(uid, blocked);
}

#[cfg(test)]
mod tests {
    use super::*;
    use lk_dm::{Conversation, Kind, Message};
    use lk_model::{NoticeUser, User};

    fn cx() -> AppCtx {
        let ctx = egui::Context::default();
        AppCtx::offline(&ctx)
    }

    fn incoming(c: Conversation, kind: Kind) -> Event {
        let message = Message { conv_id: "9".into(), kind, sender_name: "Ana".into(), ..Default::default() };
        Event::Dm(lk_dm::Event::IncomingMessage { message: Box::new(message), conversation: Box::new(c) })
    }

    #[test]
    fn cuando_se_avisa_de_un_mensaje() {
        let group = Conversation { is_group: true, name: "Amigos".into(), last_text: "Ana: hola: qué tal".into(), ..Default::default() };
        let mut cx = cx();
        cx.settings.notify.sound = false;
        let mut hub = Hub::default();
        let mut try_one = |cx: &mut AppCtx, c: Conversation, kind| {
            cx.alerts.clear();
            hub.event(&incoming(c, kind), cx);
            cx.alerts.first()
        };
        let a = try_one(&mut cx, group.clone(), Kind::Text).unwrap();
        assert_eq!((a.title.as_str(), a.text.as_str(), a.conv_id.as_str()), ("Ana en Amigos", "hola: qué tal", "9"));
        assert!(try_one(&mut cx, Conversation { muted: true, ..group.clone() }, Kind::Text).is_none());
        assert!(try_one(&mut cx, group.clone(), Kind::System).is_none());
        cx.settings.notify.preview = false;
        assert_eq!(try_one(&mut cx, group.clone(), Kind::Text).unwrap().text, "Te envió un mensaje");
        cx.settings.notify.requests = false;
        assert!(try_one(&mut cx, Conversation { request: true, ..group.clone() }, Kind::Text).is_none());
        cx.section = Some(Section::Messages);
        assert!(try_one(&mut cx, group.clone(), Kind::Text).is_none());
        cx.focused = false;
        assert!(try_one(&mut cx, group.clone(), Kind::Text).is_some());
        (cx.focused, cx.section, cx.settings.notify.when_active) = (true, None, false);
        assert!(try_one(&mut cx, group, Kind::Text).is_none());
    }

    #[test]
    fn notificaciones_nuevas() {
        let mut cx = cx();
        cx.settings.notify.sound = false;
        let mut hub = Hub::default();
        let notice = |time, kind| Notice {
            time,
            kind,
            text: "comentó tu video".into(),
            comment: "qué buen edit".into(),
            users_count: 3,
            user: Some(NoticeUser { user: User { nickname: "FG".into(), ..Default::default() }, ..Default::default() }),
            ..Default::default()
        };
        let mut arrive = |cx: &mut AppCtx, items| {
            let e = lk_api::Event::NotificationsReceived { group: 500, tag: "poll".into(), items, has_more: false, max_time: 0 };
            hub.event(&Event::Api(e), cx);
        };
        arrive(&mut cx, vec![notice(10, NoticeKind::Comment)]);
        assert!(cx.alerts.is_empty());
        arrive(&mut cx, vec![notice(12, NoticeKind::Like), notice(10, NoticeKind::Comment)]);
        assert!(cx.alerts.is_empty());
        arrive(&mut cx, vec![notice(13, NoticeKind::Comment)]);
        let a = cx.alerts.first().unwrap();
        assert_eq!((a.title.as_str(), a.text.as_str()), ("FG y 2 más", "comentó tu video: “qué buen edit”"));
        cx.alerts.clear();
        arrive(&mut cx, (14..20).map(|t| notice(t, NoticeKind::Follow)).collect());
        assert_eq!(cx.alerts.len(), 4);
    }

    #[test]
    fn rachas() {
        let c = |lit, deadline| Conversation { streak: 5, streak_lit_until: lit, streak_deadline: deadline, ..Default::default() };
        let now = 100 * HOUR_MS;
        assert_eq!(streak_mark(&c(now - 1, now + HOUR_MS), now), Some("1h"));
        assert_eq!(streak_mark(&c(now - 1, now + 2 * HOUR_MS), now), Some("3h"));
        assert_eq!(streak_mark(&c(now - 1, now + 5 * HOUR_MS), now), None);
        assert_eq!(streak_mark(&c(now + 1, now + HOUR_MS), now), None);
        assert_eq!(streak_mark(&c(now - 1, now - 1), now), None);
    }

    #[test]
    fn contadores_seguir_y_cerrar_sesion() {
        let mut cx = cx();
        let mut hub = Hub::default();
        let mut api = |cx: &mut AppCtx, e| hub.event(&Event::Api(e), cx);
        api(&mut cx, lk_api::Event::MeReceived(User { uid: "1".into(), username: "yo".into(), ..Default::default() }));
        api(&mut cx, lk_api::Event::NoticeCountReceived([(500, 7), (2, 3)].into()));
        assert_eq!((cx.me.as_ref().unwrap().username.as_str(), cx.unread, cx.unread_by_group[&2]), ("yo", 7, 3));
        let result = |ok, follow_status| lk_api::Event::FollowResult { user_id: "5".into(), ok, follow_status, error: String::new() };
        api(&mut cx, result(true, 2));
        assert_eq!(cx.state.relation_of("5", 0), 2);
        cx.state.try_relation("5", 0);
        api(&mut cx, result(false, -1));
        assert_eq!(cx.state.relation_of("5", 0), 2);
        assert!(matches!(api(&mut cx, lk_api::Event::LoggedOut), Some(Order::LoggedOut)));
        assert!(cx.me.is_none() && cx.unread == 0 && cx.unread_by_group.is_empty());
    }
}
