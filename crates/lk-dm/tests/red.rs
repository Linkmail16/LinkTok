use lk_dm::{Dirs, Dm, Event, Kind, Net};
use lk_net::{BoxFuture, FileAccount, Request, Response, Result, WsMessage, WsReceiver, WsSender};
use std::path::PathBuf;
use std::sync::atomic::{AtomicUsize, Ordering::SeqCst};
use std::sync::{Arc, LazyLock};
use std::time::{Duration, Instant};

fn chat(var: &str) -> String {
    std::env::var(var).unwrap_or_else(|_| panic!("{var}=<id de un chat de pruebas>"))
}

static GROUP: LazyLock<String> = LazyLock::new(|| chat("LK_GRUPO"));
static PRIVATE: LazyLock<String> = LazyLock::new(|| chat("LK_PRIVADO"));

#[derive(Default)]
struct Guard {
    blocked: AtomicUsize,
    beats: Arc<AtomicUsize>,
    texts: Arc<AtomicUsize>,
}

impl Net for Guard {
    fn send(&self, r: Request) -> BoxFuture<'static, Result<Response>> {
        let path = r.url.split('?').next().unwrap_or_default();
        let ours = || [&*GROUP, &*PRIVATE].iter().any(|c| r.body.windows(c.len()).any(|w| w == c.as_bytes()));
        let ok = match path.strip_prefix("https://im-api-sg.tiktok.com") {
            Some("/v2/message/get_by_user_init" | "/v1/message/get_by_user_combo") => true,
            Some("/v1/message/get_by_conversation" | "/v3/conversation/get_read_index") => ours(),
            Some(_) => false,
            None => r.method == "GET",
        };
        if ok {
            return Box::pin(lk_net::send(r));
        }
        self.blocked.fetch_add(1, SeqCst);
        Box::pin(async { Err("bloqueado en la prueba".into()) })
    }

    fn ws(&self, url: String, headers: Vec<(String, String)>, cookie: String) -> BoxFuture<'static, Result<(WsSender, WsReceiver)>> {
        let (tx, mut rx) = tokio::sync::mpsc::unbounded_channel();
        let (beats, texts) = (self.beats.clone(), self.texts.clone());
        Box::pin(async move {
            let (out, mut from) = lk_net::ws_connect(&url, &headers, &cookie).await?;
            let (in_tx, in_rx) = tokio::sync::mpsc::channel(64);
            tokio::spawn(async move {
                loop {
                    tokio::select! {
                        m = rx.recv() => match m {
                            Some(WsMessage::Text(t)) if t == "hi" => {
                                beats.fetch_add(1, SeqCst);
                                let _ = out.0.send(WsMessage::Text(t));
                            }
                            Some(_) => panic!("la prueba no manda nada"),
                            None => return,
                        },
                        m = from.0.recv() => match m {
                            Some(m) => {
                                texts.fetch_add(usize::from(matches!(m, Ok(WsMessage::Text(_)))), SeqCst);
                                if in_tx.send(m).await.is_err() { return }
                            }
                            None => return,
                        },
                    }
                }
            });
            Ok((WsSender(tx), WsReceiver(in_rx)))
        })
    }
}

struct Temp(PathBuf);
impl Drop for Temp {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn open(copy: bool) -> (Dm, Arc<Guard>, crossbeam_channel::Receiver<Event>, Temp) {
    let temp = Temp(std::env::temp_dir().join(format!("lkdm-red-{:016x}", rand::random::<u64>())));
    std::fs::create_dir_all(&temp.0).unwrap();
    for f in ["mensajes.db", "mensajes.db-wal"].iter().filter(|_| copy) {
        let _ = std::fs::copy(lk_data::data_dir().join(f), temp.0.join(f));
    }
    let (tx, events) = crossbeam_channel::unbounded();
    let dirs = Dirs { data: temp.0.join("datos"), cache: temp.0.join("cache"), settings: false };
    let net = Arc::new(Guard::default());
    let dm = Dm::with(FileAccount::of_this_pc().expect("no hay sesión"), tx, Arc::new(|| {}), dirs, net.clone());
    assert!(dm.open_store(&temp.0.join("mensajes.db")));
    (dm, net, events, temp)
}

fn wait<T>(events: &crossbeam_channel::Receiver<Event>, secs: u64, mut f: impl FnMut(Event) -> Option<T>) -> Option<T> {
    let end = Instant::now() + Duration::from_secs(secs);
    loop {
        if let Some(t) = f(events.recv_deadline(end).ok()?) {
            return Some(t);
        }
    }
}

fn inbox(dm: &Dm, events: &crossbeam_channel::Receiver<Event>) {
    dm.start();
    let done = wait(events, 40, |e| match e {
        Event::InboxError { message } => panic!("bandeja: {message}"),
        Event::ConversationsChanged => {
            (!dm.loading() && dm.connected() && dm.conversation(&GROUP).is_some() && dm.conversation(&PRIVATE).is_some()).then_some(())
        }
        _ => None,
    });
    assert!(done.is_some(), "sin bandeja o sin WebSocket (conectado: {}, chats: {})", dm.connected(), dm.conversations().len());
}

#[test]
#[ignore = "usa la red y la cuenta"]
fn stickers() {
    let (dm, _net, events, _temp) = open(false);
    dm.start();
    let before = dm.sticker_sets().len();
    wait(&events, 40, |e| matches!(e, Event::StickersChanged).then_some(())).expect("sin stickers");
    let sets = dm.sticker_sets();
    for s in &sets {
        println!(
            "{:14} {:28} {:3} icono: {}",
            s.id,
            if s.id == "favorites" { "" } else { &s.name },
            s.stickers.len(),
            !s.icon_url.is_empty() || !s.icon.is_empty()
        );
        assert!(s.stickers.iter().all(|i| i.image.starts_with("https://")));
    }
    let packs = sets.iter().filter(|s| s.icon.is_empty());
    assert_eq!((before, packs.clone().count(), packs.map(|s| s.stickers.len()).sum::<usize>()), (0, 16, 256));
    let one = &sets.last().unwrap().stickers[0].image;
    let r = lk_net::rt().block_on(lk_net::download(one, &[], "")).unwrap();
    assert_eq!(r.status, 200);
}

#[test]
#[ignore = "usa la red y la cuenta"]
fn bandeja_e_historial() {
    let (dm, net, events, _temp) = open(false);
    inbox(&dm, &events);
    wait(&events, 6, |_| None::<()>);
    let list = dm.conversations();
    let named = list.iter().filter(|c| !c.name.is_empty() && c.name != "…").count();
    println!(
        "bandeja: {} chats ({} grupos, {named} con nombre, {} con racha), {} solicitudes",
        list.len(),
        list.iter().filter(|c| c.is_group).count(),
        list.iter().filter(|c| c.streak > 0).count(),
        dm.request_count()
    );
    for conv in [GROUP.as_str(), PRIVATE.as_str()] {
        let (mut cursor, mut pages, mut total, mut last) = (String::new(), 0, 0, i64::MAX);
        let mut nameless = std::collections::BTreeSet::new();
        let mut kinds = std::collections::BTreeMap::<&str, usize>::new();
        loop {
            dm.fetch_messages(conv, &cursor, 7);
            let (list, next, more) = wait(&events, 30, |e| match e {
                Event::MessagesReceived { conv_id, messages, next_cursor, has_more, request: 7, .. } if conv_id == conv => {
                    Some((messages, next_cursor, has_more))
                }
                Event::MessagesError { message, .. } => panic!("historial: {message}"),
                _ => None,
            })
            .expect("sin respuesta");
            for m in &list {
                assert!(m.conv_id == conv && m.index < last && m.time > 0 && m.kind != Kind::Hidden, "fuera de orden");
                if m.sender_username.is_empty() {
                    nameless.insert((m.sender == "0", m.sender.clone(), m.kind.as_str()));
                }
                last = m.index;
                *kinds.entry(m.kind.as_str()).or_default() += 1;
            }
            total += list.len();
            pages += 1;
            cursor = next;
            if !more || pages == 4 {
                break;
            }
        }
        println!("autores sin perfil: {:?}", nameless.iter().map(|n| (n.0, n.2)).collect::<Vec<_>>());
        assert!(nameless.len() * 5 < total, "faltan perfiles");
        println!("historial de {}: {total} mensajes en {pages} páginas {kinds:?}", if conv == *GROUP { "grupo" } else { "privado" });
        assert!(total > 0);
    }
    println!("pedidos frenados por el guardia: {}", net.blocked.load(SeqCst));
}

#[test]
#[ignore = "usa la red y la cuenta"]
fn puesta_al_dia() {
    let (dm, _net, events, temp) = open(true);
    let db = rusqlite::Connection::open(temp.0.join("mensajes.db")).unwrap();
    let count = || db.query_row("SELECT count(*) FROM messages WHERE conv = ?", [GROUP.as_str()], |r| r.get::<_, i64>(0)).unwrap();
    let before = count();
    let cut: i64 =
        db.query_row("SELECT idx FROM messages WHERE conv = ? ORDER BY idx DESC LIMIT 1 OFFSET 5", [GROUP.as_str()], |r| r.get(0)).unwrap();
    db.execute("DELETE FROM messages WHERE conv = ? AND idx > ?", (GROUP.as_str(), cut)).unwrap();
    db.execute("UPDATE chats SET top = ? WHERE conv = ?", (cut, GROUP.as_str())).unwrap();
    assert_eq!(count(), before - 5);
    inbox(&dm, &events);
    dm.fetch_messages(&GROUP, "", 1);
    let mut stored = 0;
    let fresh = wait(&events, 30, |e| match e {
        Event::MessagesReceived { messages, .. } => {
            stored = messages.len();
            None
        }
        Event::MessagesSynced { messages, reset, .. } => Some((messages.len(), reset)),
        _ => None,
    })
    .expect("no se puso al día");
    println!("de lo guardado {stored}, nuevos {}, en la base {} (antes {before})", fresh.0, count());
    assert!(stored > 0 && fresh.0 >= 5 && !fresh.1 && count() >= before);
}

#[test]
#[ignore = "usa la red y la cuenta"]
fn websocket_sigue_vivo() {
    let (dm, net, events, _temp) = open(false);
    inbox(&dm, &events);
    let (start, mut frames) = (Instant::now(), 0);
    let dropped = wait(&events, 75, |e| {
        frames += usize::from(matches!(e, Event::MessageReceived { .. }));
        (matches!(e, Event::ConnectedChanged) && !dm.connected()).then(|| start.elapsed().as_secs())
    });
    println!(
        "75 s conectado, {} latidos, {} respuestas de texto, {frames} mensajes en vivo",
        net.beats.load(SeqCst),
        net.texts.load(SeqCst)
    );
    assert!(dropped.is_none() && dm.connected(), "se cerró a los {dropped:?} s");
}

#[test]
#[ignore = "usa la red y la cuenta"]
fn permiso_para_la_foto_de_grupo() {
    let (dm, ..) = open(false);
    lk_net::rt().block_on(dm.can_upload_group_photo()).unwrap();
}

#[test]
#[ignore = "usa la red y la cuenta"]
fn foto_descifrada() {
    let (dm, _net, events, _temp) = open(false);
    inbox(&dm, &events);
    dm.fetch_messages(&GROUP, "", 1);
    let list = wait(&events, 30, |e| if let Event::MessagesReceived { messages, .. } = e { Some(messages) } else { None }).unwrap();
    let m = list.iter().find(|m| m.kind == Kind::Image && !m.media.thumb_url.is_empty()).expect("no hay fotos en la última página");
    let bytes = lk_net::rt().block_on(dm.photo(&m.media.thumb_url, &m.media.thumb_key)).unwrap();
    println!("foto de {} bytes: {:?}", bytes.len(), image::guess_format(&bytes).unwrap());
    let again = lk_net::rt().block_on(dm.photo(&m.media.thumb_url, "")).unwrap();
    assert_eq!(bytes, again, "la segunda vez sale de la caché");
}
