mod comun;

use lk_live::{ChatKind, Event, Live};
use std::collections::BTreeMap;
use std::sync::Arc;
use std::time::{Duration, Instant};

#[test]
#[ignore = "usa la red"]
fn visitor_reads_a_live() {
    let (tx, rx) = crossbeam_channel::unbounded();
    let live = Live::new(comun::visitor(), tx, Arc::new(|| {}));
    live.set_anonymous(true);
    let cache = std::env::temp_dir().join(format!("lk-live-{}", std::process::id()));
    std::fs::create_dir_all(&cache).unwrap();
    live.set_cache(cache.clone());
    let wait = |secs| rx.recv_timeout(Duration::from_secs(secs)).expect("no llegó nada");

    live.fetch_categories(1);
    let Event::CategoriesReceived { groups, .. } = wait(30) else { panic!() };
    println!("categorías: {:?}", groups.iter().map(|g| (&g.kind, g.items.len())).collect::<Vec<_>>());
    assert!(groups.iter().any(|g| !g.items.is_empty()));

    live.fetch_feed("rec", 87, "live_mt_pc_web_rec_tab_refresh", "", "0");
    let rooms = match wait(30) {
        Event::FeedReceived { rooms, has_more, .. } => {
            println!("lista: {} salas, hay más: {has_more}", rooms.len());
            rooms
        }
        other => panic!("{other:?}"),
    };
    let room = rooms.iter().max_by_key(|r| r.viewers).unwrap();
    println!(
        "sala de {} espectadores, calidades {:?}",
        room.viewers,
        room.streams.iter().map(|s| (&s.label, &s.codec)).collect::<Vec<_>>()
    );

    live.fetch_user_room(&room.owner.username);
    let Event::UserRoomReceived { result, .. } = wait(30) else { panic!() };
    assert_eq!(result.unwrap().id, room.id);

    live.enter_room(&room.id, Some(room), Duration::ZERO);
    assert_eq!(live.room_id(), room.id);
    let (mut kinds, mut history, mut viewers, start) = (BTreeMap::new(), None, 0, Instant::now());
    while start.elapsed() < Duration::from_secs(25) {
        let Ok(event) = rx.recv_timeout(Duration::from_secs(1)) else { continue };
        match event {
            Event::ChatReadyChanged => {
                println!("chat listo a los {:?}: {}", start.elapsed(), live.chat_ready());
                live.fetch_history();
            }
            Event::ChatEvents { events, history, .. } => {
                for e in events {
                    assert!(e.kind == ChatKind::System || e.user.user.uid != "0");
                    *kinds.entry(format!("{}{:?}", if history { "historial " } else { "" }, e.kind)).or_insert(0) += 1;
                }
            }
            Event::ViewersReceived { users, .. } => viewers = viewers.max(users.len()),
            Event::HistoryDone { has_more, .. } => history = Some(has_more),
            Event::RoomError { message, .. } => panic!("{message}"),
            _ => {}
        }
    }
    let gift = live.gift_info("5655").expect("sin lista de regalos");
    assert!(gift.diamonds == 1 && gift.image.starts_with("https://") && !gift.gift.is_empty(), "{gift:?}");
    let saved: Vec<_> = std::fs::read_dir(&cache).unwrap().flatten().map(|f| (f.file_name(), f.metadata().unwrap().len())).collect();
    println!("en la caché: {saved:?}");
    std::fs::remove_dir_all(&cache).unwrap();
    assert_eq!(saved.len(), 1);
    println!(
        "recibido: {kinds:?}; historial: {history:?}; primeros espectadores: {viewers}; ahora {} viendo y {} me gusta",
        live.viewers(),
        live.likes()
    );
    assert!(live.chat_ready() && kinds.contains_key("Chat"));

    live.leave_room();
    assert!(live.room_id().is_empty() && !live.chat_ready());
    std::thread::sleep(Duration::from_millis(300));
    rx.try_iter().for_each(drop);
    assert!(rx.recv_timeout(Duration::from_secs(4)).is_err(), "sigue llegando algo de la sala cerrada");
}
