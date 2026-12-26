use crate::icon;
use ksni::blocking::{Handle, TrayMethods};
use lk_lang::tr;
use std::collections::HashMap;
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::{Arc, Mutex, mpsc};
use zbus::blocking::{MessageIterator, Proxy};
use zbus::zvariant::Value;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TrayEvent {
    OpenRequested,
    Activated,
    QuitRequested,
}

type Events = Arc<Mutex<Box<dyn Fn(TrayEvent) + Send>>>;
fn tell(events: &Events, e: TrayEvent) {
    if let Ok(f) = events.lock() {
        f(e);
    }
}

struct Item {
    events: Events,
    unread: usize,
}

impl ksni::Tray for Item {
    fn id(&self) -> String {
        "linktok".into()
    }

    fn title(&self) -> String {
        tooltip(self.unread)
    }

    fn category(&self) -> ksni::Category {
        ksni::Category::Communications
    }

    fn icon_pixmap(&self) -> Vec<ksni::Icon> {
        let one = |size: u32| {
            let mut data = icon::app_icon(size);
            data.as_chunks_mut::<4>().0.iter_mut().for_each(|p| p.rotate_right(1));
            ksni::Icon { width: size as i32, height: size as i32, data }
        };
        [22, 24, 32, 48, 64].into_iter().map(one).collect()
    }

    fn tool_tip(&self) -> ksni::ToolTip {
        ksni::ToolTip { title: tooltip(self.unread), ..Default::default() }
    }

    fn activate(&mut self, _x: i32, _y: i32) {
        tell(&self.events, TrayEvent::OpenRequested);
    }

    fn menu(&self) -> Vec<ksni::MenuItem<Self>> {
        let item = |label: String, e: TrayEvent| {
            ksni::menu::StandardItem { label, activate: Box::new(move |me: &mut Self| tell(&me.events, e)), ..Default::default() }.into()
        };
        vec![
            item(tr!("Abrir LinkTok").into(), TrayEvent::OpenRequested),
            ksni::MenuItem::Separator,
            item(tr!("Salir").into(), TrayEvent::QuitRequested),
        ]
    }
}

fn tooltip(unread: usize) -> String {
    if unread > 0 { tr!("LinkTok — %n notificación(es) nueva(s)", n = unread) } else { "LinkTok".into() }
}

enum Command {
    Notify(String, String),
    Unread(usize),
}

pub struct Tray {
    commands: mpsc::Sender<Command>,
    icon: Arc<Mutex<Option<Handle<Item>>>>,
}

pub fn possible() -> bool {
    !super::window::on_wayland() && has_host()
}

impl Tray {
    pub fn new(events: impl Fn(TrayEvent) + Send + 'static) -> Option<Self> {
        let events: Events = Arc::new(Mutex::new(Box::new(events)));
        let (commands, queue) = mpsc::channel();
        let icon = Arc::new(Mutex::new(None));
        let slot = icon.clone();
        let run = move || {
            match (Item { events: events.clone(), unread: 0 }).assume_sni_available(true).spawn() {
                Ok(h) => *slot.lock().unwrap_or_else(|e| e.into_inner()) = Some(h),
                Err(e) => log::info!("sin bandeja: {e}"),
            }
            let shown = Arc::new(AtomicU32::new(0));
            listen(events, shown.clone());
            for c in queue {
                match c {
                    Command::Notify(title, text) => show(&title, &text, &shown),
                    Command::Unread(n) => {
                        if let Some(h) = &*slot.lock().unwrap_or_else(|e| e.into_inner()) {
                            h.update(|t| t.unread = n);
                        }
                    }
                }
            }
        };
        std::thread::Builder::new().name("bandeja".into()).spawn(run).ok()?;
        Some(Self { commands, icon })
    }

    pub fn visible(&self) -> bool {
        !super::window::on_wayland() && self.icon.lock().is_ok_and(|h| h.as_ref().is_some_and(|h| !h.is_closed())) && has_host()
    }

    pub fn notify(&self, title: &str, message: &str) {
        let _ = self.commands.send(Command::Notify(title.into(), message.into()));
    }

    pub fn set_unread(&self, count: usize) {
        let _ = self.commands.send(Command::Unread(count));
    }
}

impl Drop for Tray {
    fn drop(&mut self) {
        if let Some(h) = self.icon.lock().ok().and_then(|mut h| h.take()) {
            h.shutdown();
        }
    }
}

fn has_host() -> bool {
    let name = "org.kde.StatusNotifierWatcher";
    let Some(bus) = super::bus() else { return false };
    Proxy::new(bus, name, "/StatusNotifierWatcher", name).is_ok_and(|p| p.get_property("IsStatusNotifierHostRegistered").unwrap_or(false))
}

const NOTIFICATIONS: &str = "org.freedesktop.Notifications";
const NOTIFICATIONS_PATH: &str = "/org/freedesktop/Notifications";

pub(super) fn notify(title: &str, text: &str) {
    show(title, text, &AtomicU32::new(0));
}

fn show(title: &str, text: &str, shown: &AtomicU32) {
    let Some(bus) = super::bus() else { return };
    let px = icon::app_icon(64);
    let image = Value::from((64i32, 64i32, 256i32, true, 8i32, 4i32, px));
    let hints: HashMap<&str, Value> =
        HashMap::from([("image-data", image), ("desktop-entry", "linktok".into()), ("category", "im.received".into())]);
    let body = text.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;");
    let what = ("LinkTok", shown.load(Ordering::Relaxed), "", title, body.as_str(), vec!["default", tr!("Abrir LinkTok")], hints, -1i32);
    match bus.call_method(Some(NOTIFICATIONS), NOTIFICATIONS_PATH, Some(NOTIFICATIONS), "Notify", &what) {
        Ok(m) => shown.store(m.body().deserialize().unwrap_or(0), Ordering::Relaxed),
        Err(e) => log::info!("sin avisos del escritorio: {e}"),
    }
}

fn listen(events: Events, shown: Arc<AtomicU32>) {
    let run = move || {
        let Some(bus) = super::bus() else { return };
        let rule = zbus::MatchRule::builder()
            .msg_type(zbus::message::Type::Signal)
            .interface(NOTIFICATIONS)
            .and_then(|r| r.member("ActionInvoked"));
        let Ok(rule) = rule.map(|r| r.build()) else { return };
        let Ok(list) = MessageIterator::for_match_rule(rule, bus, None) else { return };
        for m in list.flatten() {
            if let Ok((id, _)) = m.body().deserialize::<(u32, String)>()
                && id != 0
                && id == shown.load(Ordering::Relaxed)
            {
                tell(&events, TrayEvent::Activated);
            }
        }
    };
    let _ = std::thread::Builder::new().name("avisos".into()).stack_size(256 << 10).spawn(run);
}
