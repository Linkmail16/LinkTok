use super::model::Status;
use super::row::{Act, Seen};
use super::{Messages, WhisperTo, when};
use crate::app::AppCtx;
use crate::clients::Event;
use egui::{Rect, pos2, vec2};
use lk_dm::{Call, Conversation, Extra, JoinRequest, Kind, Media, Member, Mention, Message, Quote, Reaction, Role, TypingUser, Whisper};
use lk_model::User;
use std::path::PathBuf;

impl Messages {
    pub(super) fn dev_step(&mut self, step: &str, cx: &mut AppCtx) -> Option<u32> {
        let (name, arg) = step.split_once(':').unwrap_or((step, ""));
        for p in [&mut self.input.plus, &mut self.list.new_menu, &mut self.chat_menu.popup, &mut self.msg_menu.popup, &mut self.picker] {
            p.close();
        }
        self.input.stickers.close();
        self.bubbles.close();
        self.cards.close();
        let find = |me: &Self, f: &dyn Fn(&Message) -> bool| me.thread.rows.iter().position(|r| f(&r.m));
        let button = Rect::from_center_size(pos2(700.0, 200.0), vec2(30.0, 30.0));
        match name {
            "demo" => return Some(self.demo(arg, cx)),
            "open" => {
                self.list.allowed.insert(arg.into());
                self.open(arg, cx);
                return Some(5000);
            }
            "race" => {
                let here = self.conv_id.clone();
                self.list.allowed.insert(arg.into());
                self.load_more(cx);
                self.open(arg, cx);
                self.open(&here, cx);
                return Some(4000);
            }
            "plus" => self.dev_plus(cx),
            "bubbles" => {
                self.bubbles.open();
                return Some(5000);
            }
            "say" => self.dev_say(arg, cx),
            "got" => {
                let (id, index) = (format!("dev{}", self.thread.rows.len()), self.thread.rows.front().map_or(1, |r| r.m.index + 1));
                let time = super::when::now_ms();
                self.thread.add_synced(&[Message { id, index, time, kind: Kind::Text, text: arg.into(), ..Default::default() }]);
            }
            "text" | "send" => {
                self.dev_say(arg, cx);
                self.send(cx);
                return Some(1500);
            }
            "attach" => {
                let files: Vec<PathBuf> = arg.split(',').map(PathBuf::from).collect();
                self.add_files(&files, cx);
                return Some(2500);
            }
            "paste" => {
                self.paste(cx);
                return Some(2000);
            }
            "panel" => {
                let conv = self.conv.clone();
                self.panel.show(&conv, &self.members, arg, cx);
                return Some(4000);
            }
            "ptab" => {
                self.panel.dev("tab", arg, cx);
                return Some(6000);
            }
            "pdown" => self.panel.dev("down", arg, cx),
            "pmember" => self.panel.dev("member", arg, cx),
            "pback" => self.panel.back(cx),
            "phide" => self.panel.hide(),
            "find" => {
                let conv = self.conv.clone();
                self.panel.show(&conv, &self.members, "search", cx);
                self.panel.dev("type", arg, cx);
                return Some(5000);
            }
            "more" => {
                self.load_more(cx);
                return Some(arg.parse().unwrap_or(2500));
            }
            "scroll" => {
                self.scroll.nudge = arg.parse().ok()?;
                return Some(1500);
            }
            "bottom" => self.scroll.rest(),
            "jump" => {
                let id = self.thread.rows.get(arg.parse::<usize>().ok()?)?.m.id.clone();
                self.jump_to(&id, cx);
                return Some(500);
            }
            "check" => self.check(),
            "people" => {
                self.new_group(None, cx);
                return Some(4000);
            }
            "newmenu" => self.list.new_menu.open(&cx.ctx),
            "mark" => {
                for id in arg.split(',') {
                    if self.marked.is_on() {
                        self.marked.tap(id, false, self.list.all());
                    } else {
                        self.marked.start(id, self.list.all());
                    }
                }
            }
            "chatmenu" => {
                let id = self.conv_id.clone();
                self.open_chat_menu(&id, Ok(Rect::from_min_size(pos2(400.0, 160.0), vec2(30.0, 30.0))), cx);
            }
            "stickers" => {
                self.input.stickers.open(cx);
                self.input.stickers.select(arg.parse().unwrap_or(1), cx);
                return Some(3000);
            }
            "stsearch" => {
                self.input.stickers.open(cx);
                self.input.stickers.look(arg, cx);
                return Some(6000);
            }
            "stsend" => {
                let s = self.input.stickers.nth(arg.parse().unwrap_or(0))?;
                self.input.stickers.close();
                let conv = self.conv_id.clone();
                self.send_extra("sticker", cx, |dm| dm.send_sticker_data(&conv, &s, None));
                return Some(7000);
            }
            "streak" => {
                let lost = self.thread.rows.iter().find_map(|r| {
                    if let Some(Extra::Streak { days, restore_before }) = r.m.extra { Some((days, restore_before)) } else { None }
                });
                let (days, before) = lost?;
                self.do_act(Act::Restore(days, before), cx);
            }
            "restored" => {
                let e = lk_dm::Event::StreakRestored { conv_id: self.conv_id.clone(), error: arg.into() };
                let _ = cx.clients.sender().send(Event::Dm(e));
            }
            "write" => self.cards.write(arg == "banner", cx),
            "read" => {
                let i = find(self, &|m| m.kind == Kind::Card)?;
                self.do_act(Act::Read(i), cx);
            }
            "menu" => {
                let i = find(self, &|m| m.kind.as_str() == arg && !m.id.is_empty())?;
                self.open_msg_menu(i, Ok(button), cx);
            }
            "picker" => {
                let i = find(self, &|m| m.kind == Kind::Text && !m.id.is_empty())?;
                self.do_act(Act::Picker(i, button), cx);
            }
            "react" => self.toggle_reaction(0, arg, cx),
            "reply" => {
                let i = find(self, &|m| m.kind.as_str() == arg && !m.id.is_empty())?;
                self.start_reply(i);
            }
            "whisper" => {
                let i = find(self, &|m| !m.mine && m.kind != Kind::System && !m.id.is_empty())?;
                let m = self.thread.rows[i].m.clone();
                self.start_reply(i);
                self.whisper = Some(WhisperTo { uids: vec![m.sender], except: arg == "except", name: m.sender_name });
            }
            "forward" => {
                let i = find(self, &|m| m.kind.as_str() == arg && !m.id.is_empty())?;
                let m = self.thread.rows[i].m.clone();
                self.msg_do(super::MsgDo::Forward, &m, cx);
                return Some(3000);
            }
            "clip" => {
                let i = find(self, &|m| m.kind == Kind::Clip)?;
                self.do_act(Act::Clip(i), cx);
                return Some(6000);
            }
            "seefile" => {
                self.see_file(arg.parse().unwrap_or(0), cx);
                return Some(1500);
            }
            "savemenu" => {
                let i = find(self, &|m| m.kind == Kind::Image)?;
                self.do_act(Act::MenuAt(i, pos2(800.0, 300.0)), cx);
            }
            "seephoto" => {
                let i = find(self, &|m| m.kind == Kind::Image)?;
                self.do_act(Act::Photo(i), cx);
                return Some(4000);
            }
            "video" => {
                let i = find(self, &|m| matches!(m.kind, Kind::Video | Kind::Photo))?;
                let id = self.thread.rows[i].m.video_id.clone();
                self.open_video(&id, None, cx);
                return Some(7000);
            }
            "sound" => {
                let i = find(self, &|m| m.kind == Kind::Audio && !m.music_id.is_empty())?;
                let id = self.thread.rows[i].m.music_id.clone();
                self.do_act(Act::Sound(id), cx);
                return Some(4000);
            }
            "tag" => {
                let i = find(self, &|m| !m.mentions.is_empty())?;
                let m = self.thread.rows[i].m.mentions[0].clone();
                self.do_act(Act::Mention(m.uid, "etiqueta".into()), cx);
                return Some(4000);
            }
            "closeall" => {
                self.photo = Default::default();
                self.clip = Default::default();
                self.link = None;
                self.people.close();
                if self.videos.is_open() {
                    self.videos.close(cx);
                }
            }
            _ => return None,
        }
        Some(1500)
    }

    fn check(&self) {
        let rows = &self.thread.rows;
        let bad = rows.iter().zip(rows.iter().skip(1)).filter(|(a, b)| a.m.index > 0 && b.m.index > a.m.index).count();
        let mut kinds = std::collections::BTreeMap::new();
        for r in rows {
            *kinds.entry(r.m.kind.as_str()).or_insert(0) += 1;
        }
        println!(
            "dev: {} mensajes, {bad} desordenados, el último es el del chat: {}, más viejos: {}, abajo: {}, sin leer: {}, {kinds:?}",
            rows.len(),
            rows.front().is_some_and(|r| r.m.time >= self.conv.last_time),
            self.has_more,
            self.scroll.at_bottom(),
            self.conv.unread,
        );
    }

    pub(super) fn staged(&mut self, chats: &serde_json::Value) {
        let now = when::now_ms();
        let one = |c: &serde_json::Value| {
            let (s, n) = (|k: &str| c[k].as_str().unwrap_or_default().to_owned(), |k: &str| c[k].as_i64().unwrap_or(0));
            let on = |k: &str| c[k].as_bool().unwrap_or(false);
            Conversation {
                id: s("id"),
                name: s("name"),
                username: s("username"),
                avatar: s("avatar"),
                last_text: s("text"),
                is_group: n("members") > 0,
                members: n("members") as i32,
                unread: n("unread") as i32,
                last_time: now - n("ago"),
                pinned: on("pinned"),
                muted: on("muted"),
                typing: on("typing"),
                streak: n("streak") as i32,
                streak_level: n("streak") as i32,
                last_mine: on("mine"),
                last_seen: on("seen"),
                read_known: on("mine"),
                ..Default::default()
            }
        };
        let list: Vec<Conversation> = chats.as_array().into_iter().flatten().map(one).collect();
        let Some(first) = list.first().cloned() else { return };
        self.list.fake(list);
        self.conv_id = first.id.clone();
        self.start(first);
    }

    fn demo(&mut self, what: &str, cx: &mut AppCtx) -> u32 {
        let now = when::now_ms();
        let send = |e: lk_dm::Event| {
            let _ = cx.clients.sender().send(Event::Dm(e));
        };
        match what {
            "typing" => {
                self.typing = true;
                let who = |uid: &str, name: &str| TypingUser { uid: uid.into(), name: name.into(), avatar: String::new() };
                self.typing_people = vec![who("2", "Ana"), who("3", "Luis")];
                return 800;
            }
            "blocked" => {
                self.conv.blocked = true;
                return 800;
            }
            "accept" => {
                send(lk_dm::Event::AcceptResult { conv_id: self.conv_id.clone(), ok: false, error: "Inténtalo más tarde".into() })
            }
            "readers" => {
                let users = people().into_iter().map(|m| m.user).collect();
                self.readers_wanted = Some(String::new());
                send(lk_dm::Event::ReadersReady { conv_id: self.conv_id.clone(), msg_id: String::new(), users, error: String::new() });
            }
            "live" => {
                let index = self.thread.rows.iter().map(|r| r.m.index).max().unwrap_or(0) + 1;
                let m = Message {
                    conv_id: self.conv_id.clone(),
                    id: format!("vivo{index}"),
                    index,
                    time: now,
                    sender: "2".into(),
                    sender_name: "Ana".into(),
                    text: "Recién llegado".into(),
                    ..Default::default()
                };
                send(lk_dm::Event::MessageReceived { message: Box::new(m) });
            }
            "requests" => {
                let requests = people()
                    .into_iter()
                    .skip(1)
                    .map(|m| JoinRequest { id: m.user.uid.clone(), user: m.user, invited_by_name: "Ana".into(), ..Default::default() })
                    .collect();
                send(lk_dm::Event::JoinRequestsReady { conv_id: self.conv_id.clone(), requests });
            }
            _ => {
                let chats = chats(now);
                let conv = chats[match what {
                    "private" => 1,
                    "request" => 3,
                    _ => 0,
                }]
                .clone();
                self.list.fake(chats);
                self.conv_id = conv.id.clone();
                self.start(conv);
                self.members = people();
                if self.conv.is_group {
                    let pin = Message {
                        id: "1".into(),
                        sender_name: "Ana".into(),
                        preview: "El partido es el sábado a las 5".into(),
                        ..Default::default()
                    };
                    self.pins = vec![pin.clone(), pin];
                }
                let private = !self.conv.is_group;
                let mut all = messages(now);
                if private {
                    all.retain(|m| m.whisper.is_none() && m.kind != Kind::System);
                }
                self.thread.add_page(&all);
                self.peer_read = 200;
                if !private && let Some(r) = self.thread.rows.iter().find(|r| r.m.mine && r.m.kind != Kind::System) {
                    self.seen = Seen {
                        id: r.m.id.clone(),
                        by: people().into_iter().chain(people()).map(|m| m.user).collect(),
                        due: None,
                        count: all.len() + 1,
                    };
                }
                if !private {
                    self.thread.push_sending(
                        Message { client_id: "c1".into(), mine: true, time: now, text: "Enviando esto…".into(), ..Default::default() },
                        None,
                    );
                    self.thread.rows[0].status = Status::Sending;
                    if let Some(i) = self.thread.find("3") {
                        self.thread.rows[i].translation = "Traducción de lo que dice".into();
                    }
                    self.thread.recall("2");
                }
            }
        }
        cx.ctx.request_repaint();
        1500
    }
}

fn people() -> Vec<Member> {
    let who = |uid: &str, name: &str, role, relation| {
        let user = User { uid: uid.into(), username: name.to_lowercase(), nickname: name.into(), relation, ..Default::default() };
        Member { user, role, me: uid == "1", ..Default::default() }
    };
    vec![
        who("1", "Yo", Role::Owner, 0),
        who("2", "Ana", Role::Admin, 2),
        who("3", "Luis", Role::Member, 0),
        who("4", "Eva", Role::Member, 1),
    ]
}

fn chats(now: i64) -> Vec<Conversation> {
    let hour = 3_600_000;
    let base = |id: &str, name: &str, ago: i64, last: &str| Conversation {
        id: id.into(),
        name: name.into(),
        last_time: now - ago,
        last_text: last.into(),
        ..Default::default()
    };
    vec![
        Conversation {
            is_group: true,
            members: 4,
            pinned: true,
            starred: true,
            unread: 3,
            my_role: Some(Role::Owner),
            join_approval: true,
            description: "Partidos de los sábados".into(),
            ..base("g", "Fútbol de los sábados", 60_000, "Ana: ¿quién lleva el balón?")
        },
        Conversation {
            username: "ana".into(),
            peer_uid: "2".into(),
            streak: 120,
            streak_level: 100,
            streak_lit_until: now + hour,
            streak_deadline: now + 24 * hour,
            peer_seen: now - 300_000,
            last_mine: true,
            last_seen: true,
            read_known: true,
            ..base("p", "Ana", 2 * hour, "Tú: 😂😂")
        },
        Conversation {
            username: "luis".into(),
            muted: true,
            streak: 5,
            streak_warn: true,
            streak_lit_until: now - hour,
            streak_deadline: now + 3 * hour,
            unread: 120,
            ..base("q", "Luis con un nombre larguísimo que no cabe", 30 * hour, "Compartió un video")
        },
        Conversation { request: true, username: "desconocido".into(), ..base("r", "Desconocido", 400 * hour, "hola") },
        Conversation { typing: true, username: "eva".into(), ..base("e", "Eva", 9000 * hour, "") },
    ]
}

fn messages(now: i64) -> Vec<Message> {
    let s = |s: &str| s.to_owned();
    let ana = Message { sender: s("2"), sender_name: s("Ana"), ..Default::default() };
    let luis = Message { sender: s("3"), sender_name: s("Luis"), ..Default::default() };
    let me = Message { sender: s("1"), mine: true, ..Default::default() };
    let card = |design: &str| Some(Extra::Card { signature: s("Ana"), design: s(design) });
    let text = "Hola @Luis, mira esto";
    let quote = |kind, t: &str| Some(Quote { id: s("4"), kind, text: s(t), name: s("ti"), ..Default::default() });
    let mut all = vec![
        Message { kind: Kind::System, text: s("Ana creó el grupo"), ..ana.clone() },
        Message { text: s("Esto lo borraron"), ..ana.clone() },
        Message { text: s("See you tomorrow at the park"), ..luis.clone() },
        Message {
            text: s(
                "Una respuesta larga que ocupa más de un renglón para ver cómo se parte la burbuja cuando el texto no cabe en el ancho que le toca 😀",
            ),
            ..me.clone()
        },
        Message {
            text: s(text),
            mentions: vec![Mention { start: 5, end: 10, uid: s("3") }],
            reactions: vec![
                Reaction { count: 2, emoji: s("❤️"), mine: true, keys: vec![s("❤️")] },
                Reaction { count: 1, emoji: s("😂"), ..Default::default() },
            ],
            ..ana.clone()
        },
        Message {
            text: s("Y esto responde a lo tuyo"),
            quote: quote(Kind::Text, "Una respuesta larga que ocupa más de un renglón"),
            ..ana.clone()
        },
        Message { kind: Kind::Voice, voice_secs: 17, voice_wave: (0..24).map(|i| ((i * 37) % 10) as f32 / 10.0).collect(), ..ana.clone() },
        Message { kind: Kind::Voice, voice_secs: 5, voice_wave: vec![0.2, 0.9, 0.4, 0.7, 0.1], ..me.clone() },
        Message { kind: Kind::Call, text: s("Llamada perdida"), call: Some(Call { missed: true, ..Default::default() }), ..ana.clone() },
        Message {
            kind: Kind::Call,
            text: s("Videollamada"),
            call: Some(Call { duration: 754_000, video: true, ..Default::default() }),
            ..me.clone()
        },
        Message {
            kind: Kind::Card,
            title: s("Hola"),
            text: s("Feliz Navidad a todos, que lo pasen muy bien"),
            extra: card("christmas"),
            ..ana.clone()
        },
        Message { kind: Kind::Card, title: s("Hola"), text: s("Para ti"), extra: card("normal"), ..me.clone() },
        Message {
            kind: Kind::Poll,
            text: s("¿A qué hora jugamos?"),
            extra: Some(Extra::Poll {
                options: vec![s("A las 5"), s("A las 6"), s("No puedo")],
                ends_at: now + 3_600_000,
                multiple: false,
            }),
            ..luis.clone()
        },
        Message {
            kind: Kind::Banner,
            title: s("Mi colección"),
            text: s("12 videos"),
            extra: Some(Extra::Banner { covers: vec![], scene: String::new() }),
            ..ana.clone()
        },
        Message { kind: Kind::Pet, extra: Some(Extra::App { state: s("PENDING"), scene: String::new() }), ..ana.clone() },
        Message {
            kind: Kind::Invite,
            title: s("Otro grupo"),
            extra: Some(Extra::Invite { members: 12, inviter: s("Ana"), invite_id: s("1"), conv_id: s("9") }),
            ..ana.clone()
        },
        Message {
            kind: Kind::Comment,
            title: s("Eva"),
            text: s("Qué buen video"),
            video_id: s("1"),
            extra: Some(Extra::Comment { likes: 1234, picture: String::new() }),
            ..luis.clone()
        },
        Message { kind: Kind::AppCard, text: s("Una tarjeta de la app que aquí solo dice esto"), ..luis.clone() },
        Message { kind: Kind::Profile, title: s("Eva"), profile_username: s("eva"), ..me.clone() },
        Message { kind: Kind::Audio, title: s("sonido original - Eva"), music_id: s("1"), music_count: 15_300, ..luis.clone() },
        Message { kind: Kind::Live, title: s("Eva"), live_username: s("eva"), ..luis.clone() },
        Message { kind: Kind::Video, title: s("Un video que ya no está"), video_id: s("2"), gone: true, ..luis.clone() },
        Message {
            kind: Kind::Photo,
            title: s("Una publicación de fotos con un título que no cabe en dos renglones de esta portada tan angosta"),
            video_id: s("3"),
            ..me.clone()
        },
        Message { kind: Kind::Image, media: Media { w: 400, h: 300, ..Default::default() }, ..ana.clone() },
        Message { kind: Kind::Clip, voice_secs: 42, media: Media { w: 9, h: 16, ..Default::default() }, ..luis.clone() },
        Message { kind: Kind::Unsupported, ..luis.clone() },
        Message {
            text: s("Esto es un secreto"),
            whisper: Some(Whisper { text: s("Solo lo ven Ana y Luis"), ..Default::default() }),
            ..me.clone()
        },
        Message { text: s("Mira https://www.tiktok.com/@ana y también discord.gg/abc, que está bueno."), ..luis.clone() },
        Message {
            kind: Kind::System,
            text: s("Perdieron su racha de 🔥 12 días."),
            extra: Some(Extra::Streak { days: 12, restore_before: now / 1000 + 30 * 3600 }),
            ..ana.clone()
        },
        Message { text: s("👍"), ..me },
    ];
    let n = all.len() as i64;
    for (i, m) in all.iter_mut().enumerate() {
        let i = i as i64 + 1;
        (m.id, m.index, m.time) = (i.to_string(), i, now - (n - i) * 100_000 - if i < 4 { 86_400_000 } else { 0 });
    }
    all.reverse();
    all
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::app::Page;
    use egui::{Context, Event as Input, Modifiers, PointerButton, Pos2, RawInput};

    struct Bench {
        ctx: Context,
        cx: AppCtx,
        page: Messages,
        time: f64,
        size: egui::Vec2,
    }

    impl Bench {
        fn new(what: &str, size: egui::Vec2) -> Self {
            let ctx = Context::default();
            crate::install(&ctx);
            let mut cx = AppCtx::offline(&ctx);
            let mut page = Messages { active: true, ..Default::default() };
            page.demo(what, &mut cx);
            let mut b = Self { ctx, cx, page, time: 1.0, size };
            b.frames(3);
            b
        }

        fn frame(&mut self, events: Vec<Input>) -> Vec<String> {
            self.time += 0.05;
            for e in self.cx.clients.poll() {
                self.page.on_event(&e, &mut self.cx);
            }
            let input = RawInput {
                time: Some(self.time),
                events,
                screen_rect: Some(Rect::from_min_size(Pos2::ZERO, self.size)),
                ..Default::default()
            };
            let (page, cx) = (&mut self.page, &mut self.cx);
            let out = self.ctx.run_ui(input, |ui| page.ui(ui, cx));
            let words = out.shapes.iter().filter_map(|s| match &s.shape {
                egui::Shape::Text(t) if t.opacity_factor > 0.0 && s.clip_rect.intersects(t.visual_bounding_rect()) => {
                    Some(t.galley.job.text.clone())
                }
                _ => None,
            });
            let words = words.collect();
            out.drop_without_applying_deltas();
            words
        }

        fn frames(&mut self, n: usize) -> Vec<String> {
            (0..n).map(|_| self.frame(vec![])).last().unwrap_or_default()
        }

        fn wheel(&mut self, pos: Pos2, notches: f32) -> Vec<String> {
            let mut e = vec![
                Input::PointerMoved(pos),
                Input::MouseWheel {
                    unit: egui::MouseWheelUnit::Line,
                    delta: vec2(0.0, notches),
                    phase: egui::TouchPhase::Move,
                    source: egui::MouseWheelSource::Wheel,
                    modifiers: Modifiers::NONE,
                },
            ];
            crate::shell::fast_wheel(&mut e);
            self.frame(e)
        }

        fn click(&mut self, pos: Pos2) {
            self.frame(vec![Input::PointerMoved(pos)]);
            for pressed in [true, false] {
                self.frame(vec![Input::PointerButton { pos, button: PointerButton::Primary, pressed, modifiers: Modifiers::NONE }]);
            }
        }
    }

    fn has(words: &[String], s: &str) -> bool {
        words.iter().any(|w| w.contains(s))
    }

    #[test]
    fn todos_los_mensajes_se_dibujan_y_se_recorren() {
        let mut b = Bench::new("", vec2(1100.0, 700.0));
        assert!(has(&b.frames(1), "Enviando esto…"));
        assert!(b.page.scroll.at_bottom());
        let mut seen = b.frames(1);
        for _ in 0..60 {
            seen.extend(b.wheel(pos2(700.0, 400.0), 1.0));
        }
        for s in [
            "Eliminó: ",
            "Ana creó el grupo",
            "Llamada perdida",
            "¿A qué hora jugamos?",
            "Mi colección",
            "Mascota de racha",
            "te invitó a unirte",
            "Comentario de Eva",
            "Ver sonido",
            "LIVE",
            "Ya no está",
            "Solo lo ven Ana y Luis",
            "Respondiendo a ti",
            "Traducción",
            "Escúchala en el teléfono",
            "12:34",
        ] {
            assert!(has(&seen, s), "falta {s}");
        }
        assert!(has(&b.wheel(pos2(700.0, 400.0), 1.0), "Ana creó el grupo") && !b.page.scroll.at_bottom());
        for _ in 0..60 {
            b.wheel(pos2(700.0, 400.0), -1.0);
        }
        assert!(b.page.scroll.at_bottom());
    }

    #[test]
    fn nada_salta_al_llegar_mensajes() {
        let mut b = Bench::new("", vec2(1100.0, 700.0));
        for _ in 0..4 {
            b.wheel(pos2(700.0, 400.0), 1.0);
        }
        let place = |b: &Bench| b.page.scroll.anchor();
        let before = place(&b);
        assert!(before.is_some());
        b.page.demo("live", &mut b.cx);
        let old: Vec<Message> = (0..30)
            .map(|i| Message { id: format!("v{i}"), index: -i, time: 1000 + i, text: "viejo".into(), ..Default::default() })
            .collect();
        b.page.thread.add_page(&old);
        b.frames(3);
        assert_eq!(place(&b), before);
        let mut b = Bench::new("", vec2(1100.0, 700.0));
        b.page.demo("live", &mut b.cx);
        assert!(has(&b.frames(3), "Recién llegado"));
        b.page.jump_to("4", &mut b.cx);
        assert!(has(&b.frames(3), "Una respuesta larga que ocupa"));
    }

    #[test]
    fn doble_clic_responde_y_esc_lo_quita() {
        let mut b = Bench::new("", vec2(1100.0, 700.0));
        let pos = pos2(600.0, 700.0 - 76.0 - 12.0 - 36.0 - 10.0 - 18.0);
        let press = |pressed| Input::PointerButton { pos, button: PointerButton::Primary, pressed, modifiers: Modifiers::NONE };
        b.frame(vec![Input::PointerMoved(pos)]);
        for _ in 0..2 {
            b.frame(vec![press(true), press(false)]);
        }
        assert_eq!(b.page.reply.as_ref().map(|r| r.preview.as_str()), Some("👍"));
        assert!(has(&b.frames(2), "Respondiendo a ti"));
        let esc = Input::Key { key: egui::Key::Escape, physical_key: None, pressed: true, repeat: false, modifiers: Modifiers::NONE };
        b.frame(vec![esc]);
        assert!(b.page.reply.is_none());
    }

    #[test]
    fn solicitud_en_dos_pasos_y_sin_caja() {
        let mut b = Bench::new("request", vec2(1100.0, 700.0));
        let words = b.frames(1);
        assert!(has(&words, "quiere enviarte mensajes") && !has(&words, "Enviar un mensaje"));
        let c = pos2(360.0 + 370.0, 700.0 - 35.0);
        b.click(c);
        assert!(b.page.accept_confirm && !b.page.accepting);
        assert!(has(&b.frames(1), "Sí, aceptar solicitud"));
    }

    #[test]
    fn un_enlace_se_toca() {
        let mut b = Bench::new("", vec2(1100.0, 700.0));
        let mut to = None;
        for y in (380..620).step_by(6) {
            b.click(pos2(520.0, y as f32));
            to = to.or(b.cx.going.drain(..).find_map(|g| if let crate::app::Go::Link(u) = g { Some(u) } else { None }));
        }
        assert_eq!(to.as_deref(), Some("https://www.tiktok.com/@ana"));
    }

    #[test]
    fn quien_lo_vio_y_la_racha() {
        let mut b = Bench::new("", vec2(1100.0, 700.0));
        assert!(has(&b.frames(1), "+3"));
        b.page.do_act(Act::Seen, &mut b.cx);
        assert!(has(&b.frames(3), "Visto por 8"));
        b.page.readers = None;
        assert!(has(&b.frames(2), "Recuperar racha"));
        b.page.dev_step("streak", &mut b.cx);
        assert!(has(&b.frames(3), "Recupera tu racha de 12 días"));
        b.page.dev_step("restored", &mut b.cx);
        let words = b.frames(3);
        assert!(has(&words, "¡Racha recuperada!") && !has(&words, "Recuperar racha"));
    }

    #[test]
    fn en_otros_idiomas_cabe_todo() {
        for code in ["de", "ar", "ja", "th"] {
            lk_lang::only_here(Some(code));
            let mut b = Bench::new("", vec2(1100.0, 700.0));
            let title = lk_lang::tr!("Mensajes");
            assert!(has(&b.frames(1), title.trim_start_matches('\u{200F}')), "{code}");
            for _ in 0..40 {
                b.wheel(pos2(700.0, 400.0), 1.0);
                b.wheel(pos2(300.0, 400.0), 1.0);
            }
            b.wheel(pos2(500.0, 400.0), 40.0);
            for step in [
                "plus",
                "newmenu",
                "chatmenu",
                "menu:text",
                "bubbles",
                "write:card",
                "write:banner",
                "read",
                "people",
                "closeall",
                "panel",
                "panel:manage",
                "panel:edit",
                "phide",
            ] {
                b.page.dev_step(step, &mut b.cx);
                b.frames(3);
            }
            let mut b = Bench::new("request", vec2(700.0, 600.0));
            b.frames(2);
            b.page.close(&b.cx);
            b.frames(2);
        }
        lk_lang::only_here(None);
    }

    #[test]
    fn se_responde_viendo_el_video() {
        let mut b = Bench::new("", vec2(1100.0, 800.0));
        let id = b.page.thread.rows.iter().find(|r| r.m.kind == Kind::Video).unwrap().m.video_id.clone();
        b.page.open_video(&id, None, &mut b.cx);
        b.frames(2);
        assert!(b.page.videos.current().is_some_and(|(m, _)| m.video_id == id) && b.page.quick.id.is_some());
        b.page.quick = Default::default();
        b.page.conv.blocked = true;
        b.frames(2);
        assert!(b.page.videos.is_open() && b.page.quick.id.is_none());
    }

    #[test]
    fn pasar_por_la_lista_no_marca_leido() {
        let mut b = Bench::new("", vec2(1100.0, 800.0));
        b.cx.focused = true;
        b.page.conv_id = "x".into();
        let back = |b: &mut Bench, unread: i32, wanted: bool| {
            b.page.active(false, &mut b.cx);
            (b.page.conv_id, b.page.conv.unread) = ("x".into(), unread);
            if wanted {
                b.page.goto(&crate::app::Go::Chat("x".into()), &mut b.cx);
            }
            b.page.active(true, &mut b.cx);
            (b.page.conv_id.clone(), b.page.watching)
        };
        assert_eq!(back(&mut b, 3, false), (String::new(), false));
        assert_eq!(back(&mut b, 3, true), ("x".into(), true));
        assert_eq!(back(&mut b, 0, false), ("x".into(), true));
        for (unread, reads) in [(2, false), (0, true)] {
            b.cx.focused = false;
            b.page.watch(&b.cx);
            b.page.conv.unread = unread;
            b.cx.focused = true;
            b.page.watch(&b.cx);
            assert_eq!(b.page.watching, reads);
        }
    }

    #[test]
    fn ventana_angosta_y_panel_encima() {
        let mut b = Bench::new("", vec2(700.0, 900.0));
        assert!(!has(&b.frames(1), "Buscar un chat"));
        let conv = b.page.conv.clone();
        let members = b.page.members.clone();
        b.page.panel.show(&conv, &members, "", &b.cx);
        let words = b.frames(3);
        for s in ["Información del grupo", "Partidos de los sábados", "Gestionar grupo", "Abandonar grupo"] {
            assert!(has(&words, s), "falta {s}");
        }
        for page in ["edit", "manage", "search"] {
            b.page.panel.show(&conv, &members, page, &b.cx);
            b.frames(2);
        }
        b.page.panel.hide();
        b.page.close(&b.cx);
        assert!(has(&b.frames(2), "Buscar un chat"));
        for step in ["plus", "bubbles", "write:card", "write:banner", "people", "newmenu", "stickers", "closeall"] {
            b.page.dev_step(step, &mut b.cx);
            b.frames(3);
        }
    }
}
