use crate::app::{AppCtx, Go, Section};
use crate::desktop::{Alert, Alerts};
use egui::{Event, Key, Modifiers, PointerButton, Pos2, pos2, vec2};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, OnceLock};

#[derive(Debug, Default)]
pub struct Hooks {
    pub testing: bool,
    pub tab: Option<Section>,
    pub look: String,
    pub me: String,
    pub profile: String,
    pub music: String,
    pub chat: String,
    pub send_to: String,
    pub comment: String,
    pub repost: String,
    pub grab: String,
    pub feed: String,
    pub acts: Vec<String>,
    pub size: Option<(f32, f32)>,
    pub hide: bool,
    pub tray: bool,
    pub keep: bool,
    pub spin: bool,
    pub silent: bool,
}

pub fn hooks() -> &'static Hooks {
    static H: OnceLock<Hooks> = OnceLock::new();
    H.get_or_init(|| {
        let v = |k: &str| std::env::var(format!("LK_DEV_{k}")).unwrap_or_default();
        Hooks {
            testing: std::env::vars_os().any(|(k, v)| k.to_string_lossy().starts_with("LK_DEV_") && !v.is_empty()),
            tab: v("TAB").parse().ok().and_then(Section::from_number),
            look: v("LOOK"),
            me: v("ME"),
            profile: v("PROFILE"),
            music: v("MUSIC"),
            chat: v("CHAT"),
            send_to: v("SEND_TO"),
            comment: v("COMMENT"),
            repost: v("REPOST"),
            grab: v("GRAB"),
            feed: v("FEED"),
            acts: v("ACTS").split('|').filter(|a| !a.is_empty()).map(Into::into).collect(),
            size: v("SIZE").split_once('x').and_then(|(w, h)| Some((w.parse().ok()?, h.parse().ok()?))),
            hide: v("HIDE") == "1",
            tray: v("TRAY") == "1",
            keep: v("KEEP") == "1",
            spin: v("SPIN") == "1",
            silent: !v("GRAB").is_empty() && v("SOUND").is_empty(),
        }
    })
}

static SAVING: AtomicUsize = AtomicUsize::new(0);

struct Console;
impl log::Log for Console {
    fn enabled(&self, m: &log::Metadata<'_>) -> bool {
        m.level() <= log::Level::Warn || m.target().starts_with("lk_")
    }

    fn log(&self, r: &log::Record<'_>) {
        if self.enabled(r.metadata()) {
            eprintln!("{} {}: {}", r.level(), r.target(), r.args());
        }
    }

    fn flush(&self) {}
}

pub(crate) fn init_log() {
    if let Some(level) = std::env::var("LK_LOG").ok().and_then(|v| v.parse().ok())
        && log::set_logger(&Console).is_ok()
    {
        log::set_max_level(level);
    }
}

#[derive(Default)]
pub(crate) struct Runner {
    next: usize,
    at: f64,
    shot: usize,
    pending: bool,
    taking: Option<Arc<AtomicBool>>,
    photo: bool,
    pub events: Vec<Event>,
}

impl Runner {
    pub fn tick(&mut self, cx: &mut AppCtx, page: impl FnOnce(&mut AppCtx, &str) -> Option<u32>) {
        let h = hooks();
        if h.grab.is_empty() && h.acts.is_empty() || self.pending {
            return;
        }
        let now = cx.ctx.time();
        if self.at == 0.0 {
            self.at = now + if h.feed == "watch" { 4.0 } else { 1.5 };
        }
        cx.ctx.request_repaint_after(std::time::Duration::from_secs_f64((self.at - now).max(0.02)));
        if now < self.at {
            return;
        }
        if self.next > h.acts.len() {
            if h.keep {
                self.pending = true;
                return;
            }
            if SAVING.load(Ordering::Relaxed) > 0 {
                return;
            }
            std::process::exit(0);
        }
        match self.taking.take() {
            None => {
                self.shot += 1;
                let small = cx.ctx.input(|i| i.viewport().minimized) == Some(true);
                if !h.grab.is_empty() && !small {
                    let done = grab(cx, &h.grab.replace(".png", &format!("_{}.png", self.shot)));
                    self.taking = Some(done);
                    return;
                }
            }
            Some(done) if !done.load(Ordering::Relaxed) => {
                self.taking = Some(done);
                return;
            }
            Some(_) => {}
        }
        let Some(act) = h.acts.get(self.next) else {
            self.next += (h.feed != "watch") as usize;
            self.at = now + if h.feed == "watch" { 4.0 } else { 0.8 };
            return;
        };
        self.next += 1;
        println!("dev: paso {} {act}", self.next);
        let wait = self.step(cx, act).or_else(|| page(cx, act)).unwrap_or(700);
        self.at = now + wait as f64 / 1000.0;
    }

    pub fn event(&mut self, e: &crate::clients::Event, cx: &mut AppCtx) {
        let crate::clients::Event::Dm(lk_dm::Event::MessagesReceived { messages, .. }) = e else { return };
        if !std::mem::take(&mut self.photo) {
            return;
        }
        match messages.iter().find(|m| !m.media.url.is_empty() && !m.media.key.is_empty()) {
            Some(m) => cx.go(Go::Image { url: crate::images::dm_photo(&m.media.url, &m.media.key), name: String::new() }),
            None => println!("dev: ninguna foto entre {} mensajes", messages.len()),
        }
    }

    fn step(&mut self, cx: &mut AppCtx, act: &str) -> Option<u32> {
        let (name, arg) = act.split_once(':').unwrap_or((act, ""));
        let at = |s: &str| {
            let mut n = s.split(',').filter_map(|v| v.trim().parse::<f32>().ok());
            Some((pos2(n.next()?, n.next()?), n.next()))
        };
        let button = |pos: Pos2, pressed| Event::PointerButton { pos, button: PointerButton::Primary, pressed, modifiers: Modifiers::NONE };
        match name {
            "tab" => cx.go(Go::Section(Section::from_number(arg.parse().ok()?)?)),
            "settings" => cx.go(Go::Settings(arg.into())),
            "profile" => cx.go(Go::profile(arg, "", "")),
            "search" => cx.go(Go::Search(arg.into())),
            "chat" => cx.go(Go::Chat(arg.into())),
            "link" => {
                cx.go(Go::Link(arg.into()));
                return Some(6000);
            }
            "quick" => cx.go(Go::Quick(arg.into())),
            "accounts" => cx.go(Go::Accounts),
            "update" => {
                let news = lk_update::News { version: "9.9.9".into(), notes: arg.replace("\\n", "\n"), ..Default::default() };
                cx.updates.sample = Some(lk_update::State::Ready(news));
            }
            "close" => cx.go(Go::CloseTab),
            "look" => {
                crate::theme::apply(&cx.ctx, crate::theme::Theme::new(crate::theme::find(arg), None));
            }
            "wait" => return arg.parse().ok(),
            "hover" => self.events.push(Event::PointerMoved(at(arg)?.0)),
            "click" => {
                let p = at(arg)?.0;
                self.events.extend([Event::PointerMoved(p), button(p, true), button(p, false)]);
            }
            "down" | "up" => self.events.push(button(at(arg)?.0, name == "down")),
            "rightclick" => {
                let pos = at(arg)?.0;
                let b = |pressed| Event::PointerButton { pos, button: PointerButton::Secondary, pressed, modifiers: Modifiers::NONE };
                self.events.extend([Event::PointerMoved(pos), b(true), b(false)]);
            }
            "wheel" => {
                let (p, n) = at(arg)?;
                self.events.extend([
                    Event::PointerMoved(p),
                    Event::MouseWheel {
                        unit: egui::MouseWheelUnit::Line,
                        delta: vec2(0.0, n.unwrap_or(-1.0)),
                        phase: egui::TouchPhase::Move,
                        source: egui::MouseWheelSource::Wheel,
                        modifiers: Modifiers::NONE,
                    },
                ]);
            }
            "type" => self.events.push(Event::Text(arg.into())),
            "key" => {
                let mut modifiers = Modifiers::NONE;
                let mut key = None;
                for part in arg.split('+') {
                    match part {
                        "ctrl" => modifiers |= Modifiers::CTRL | Modifiers::COMMAND,
                        "shift" => modifiers |= Modifiers::SHIFT,
                        k => key = Key::from_name(k),
                    }
                }
                let key = key?;
                for pressed in [true, false] {
                    self.events.push(Event::Key { key, physical_key: None, pressed, repeat: false, modifiers });
                }
            }
            "size" => {
                let (w, h) = arg.split_once('x')?;
                cx.ctx.send_viewport_cmd(egui::ViewportCommand::InnerSize(vec2(w.parse().ok()?, h.parse().ok()?)));
            }
            "toast" => cx.toast(arg, "check"),
            "alerts" => {
                for (key, kind, title, text) in [
                    ("dm:test", "message", "marta", "mira este video jajaja"),
                    ("dm:test", "message", "marta", "¿ya lo viste? 😂"),
                    ("", "comment", "Rita", "comentó tu video: “qué buena edición”"),
                    ("", "follow", "ana.ejemplo", "empezó a seguirte"),
                    (
                        "",
                        "streak",
                        "Tu racha con marta se vence pronto",
                        "Racha de 514 días · quedan 2 h 58 min. Escríbanse antes de las 03:00.",
                    ),
                ] {
                    cx.alerts.push(Alert {
                        key: key.into(),
                        kind: kind.into(),
                        title: title.into(),
                        text: text.into(),
                        ..Default::default()
                    });
                }
            }

            #[cfg(windows)]
            "frame" => match lk_desktop::window::find_own(arg) {
                Some(w) => println!("dev: {}", lk_desktop::window::force_frame(w)),
                None => println!("dev: no hay ninguna ventana «{arg}»"),
            },
            "alertsgrab" => {
                let path = hooks().grab.replace(".png", "_avisos.png");
                let save = egui::ScreenshotCallback::new(move |image: Arc<egui::ColorImage>| save_png(&image, &path));
                cx.ctx.send_viewport_cmd_to(Alerts::viewport(), egui::ViewportCommand::Screenshot(save));
            }
            "confirm" => cx.confirm("dev", arg, "Aceptar"),
            "language" => cx.go(Go::Language),
            "lang" => {
                lk_lang::set(arg);
                let _ = cx.clients.sender().send(crate::clients::Event::Language);
            }
            "image" => cx.go(Go::Image { url: arg.into(), name: "prueba".into() }),
            "ambient" => cx.state.ambient_cover = arg.into(),
            "photo" => {
                self.photo = true;
                cx.clients.dm.fetch_messages(arg, "", 0);
                return Some(5000);
            }
            "bubble" => {
                let style = lk_dm::bubble_styles().get(arg.parse().unwrap_or(0))?;
                cx.go(Go::Image { url: crate::images::dm_bubble(&style.image), name: String::new() });
                return Some(2500);
            }
            "stats" => {
                let c = &cx.clients;
                let live = (c.api.has_session(), c.dm.connected(), c.dm.conversations().len());
                println!(
                    "dev: sesión {}, mensajes conectados {}, {} chats, sin leer {} y {}",
                    live.0, live.1, live.2, cx.messages_unread, cx.unread
                );
                let nameless = c.dm.conversations().iter().filter(|c| c.name.is_empty() || c.name == "…").count();
                println!(
                    "dev: cuenta {}, con foto {}, {nameless} chats sin nombre",
                    cx.me.is_some(),
                    cx.me.as_ref().is_some_and(|m| !m.avatar.is_empty())
                );
                let (n, bytes) = cx.images.usage();
                println!("dev: {n} imágenes, {:.1} MB", bytes as f64 / 1048576.0);
            }
            "captcha" => {
                let c = &cx.clients.captcha;
                match arg {
                    "cierra" => c.dismiss(),
                    "estado" => println!(
                        "dev: captcha pendiente {}, abierto {}, dentro {}, motor propio {}, {:?}, «{}» {:?}",
                        c.pending(),
                        c.busy(),
                        c.embedded(),
                        c.native(),
                        c.component(),
                        c.status(),
                        c.command()
                    ),
                    _ if std::env::var_os("LK_CAPTCHA_DRYRUN").is_some() => c.request("{\"code\":\"10000\",\"detail\":\"prueba\"}"),
                    _ => println!("dev: falta LK_CAPTCHA_DRYRUN"),
                }
            }
            "media" => cx.media.report().iter().for_each(|r| println!("dev: video {r}")),
            "minimize" => cx.ctx.send_viewport_cmd(egui::ViewportCommand::Minimized(true)),
            "restore" => cx.ctx.send_viewport_cmd(egui::ViewportCommand::Minimized(false)),
            _ => return None,
        }
        Some(700)
    }
}

pub fn meter(frame: &eframe::Frame) {
    use std::cell::Cell;
    use std::time::Instant;
    thread_local!(static M: Cell<Option<(Instant, u32, f32)>> = const { Cell::new(None) });
    static ON: OnceLock<bool> = OnceLock::new();
    if !*ON.get_or_init(|| std::env::var_os("LK_DEV_FPS").is_some()) {
        return;
    }
    let (start, n, total) = M.get().unwrap_or((Instant::now(), 0, 0.0));
    let (n, total) = (n + 1, total + frame.info().cpu_usage.unwrap_or(0.0));
    let secs = start.elapsed().as_secs_f32();
    if secs >= 2.0 {
        println!("dev: {:.0} cuadros/s, {:.2} ms cada uno", n as f32 / secs, total * 1000.0 / n as f32);
        M.set(None);
    } else {
        M.set(Some((start, n, total)));
    }
}

fn grab(cx: &AppCtx, path: &str) -> Arc<AtomicBool> {
    let path = path.to_owned();
    let done = Arc::new(AtomicBool::new(false));
    let (told, ctx) = (done.clone(), cx.ctx.clone());
    cx.ctx.request_screenshot(move |image| {
        SAVING.fetch_add(1, Ordering::Relaxed);
        std::thread::spawn(move || {
            save_png(&image, &path);
            SAVING.fetch_sub(1, Ordering::Relaxed);
        });
        told.store(true, Ordering::Relaxed);
        ctx.request_repaint();
    });
    done
}

pub fn save_png(image: &egui::ColorImage, path: &str) {
    let [w, h] = image.size;
    let raw: Vec<u8> = image.pixels.iter().flat_map(|p| [p.r(), p.g(), p.b()]).collect();
    if let Some(dir) = std::path::Path::new(path).parent() {
        let _ = std::fs::create_dir_all(dir);
    }
    match image::save_buffer(path, &raw, w as u32, h as u32, image::ColorType::Rgb8) {
        Ok(()) => println!("dev: captura {path}"),
        Err(e) => eprintln!("dev: no se pudo guardar {path}: {e}"),
    }
}
