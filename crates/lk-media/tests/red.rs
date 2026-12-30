use lk_media::{ErrorKind, Fetch, Input, Media, MediaEvent, MediaStatus, Options, PlaybackState, Player};
use lk_net::Download;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

const CLIP: &[u8] = include_bytes!("datos/clip.mp4");
const TAIL: &[u8] = include_bytes!("datos/clip_alfinal.mp4");
const FLV: &[u8] = include_bytes!("datos/clip.flv");

#[derive(Clone, Default)]
struct Server {
    body: Vec<u8>,
    part: usize,
    pause: Duration,
    status: u16,
    cut: usize,
    hang: usize,
    no_length: bool,
    asked: Arc<Mutex<Vec<String>>>,
    sent: Arc<AtomicUsize>,
}

fn media(server: &Server) -> Media {
    media_and_events(server).0
}

fn media_and_events(server: &Server) -> (Media, crossbeam_channel::Receiver<MediaEvent>) {
    static RT: std::sync::OnceLock<tokio::runtime::Runtime> = std::sync::OnceLock::new();
    let rt = RT.get_or_init(|| tokio::runtime::Builder::new_multi_thread().worker_threads(2).enable_all().build().unwrap());
    let server = server.clone();
    let fetch: Fetch = Arc::new(move |_url, headers, _cookie| {
        let s = server.clone();
        Box::pin(async move {
            let range = headers.iter().find(|(k, _)| k == "Range").map(|(_, v)| v.clone()).unwrap_or_default();
            let count = {
                let mut asked = s.asked.lock().unwrap();
                asked.push(range.clone());
                asked.len()
            };
            let total = s.body.len();
            let (from, to) = range
                .trim_start_matches("bytes=")
                .split_once('-')
                .map_or((0, total), |(a, b)| (a.parse().unwrap_or(0), b.parse::<usize>().map_or(total, |b| b + 1)));
            let mut reply = vec![("content-type".to_owned(), "video/mp4".to_owned())];
            if !s.no_length {
                reply.push(("content-length".into(), (to - from).to_string()));
            }
            if !range.is_empty() {
                reply.push(("content-range".into(), format!("bytes {from}-{}/{total}", to - 1)));
            }
            let status = if s.status > 0 {
                s.status
            } else if range.is_empty() {
                200
            } else {
                206
            };
            let (tx, chunks) = tokio::sync::mpsc::channel(4);
            tokio::spawn(async move {
                let mut at = from;
                while at < to && status < 400 {
                    if s.cut > 0 && count == 1 && at - from >= s.cut {
                        let _ = tx.send(Err("cortado".into())).await;
                        return;
                    }
                    if s.hang > 0 && at >= s.hang {
                        tokio::time::sleep(Duration::from_secs(60)).await;
                    }
                    let end = (at + s.part.max(1)).min(to);
                    s.sent.fetch_add(end - at, Ordering::Relaxed);
                    if tx.send(Ok(s.body[at..end].to_vec().into())).await.is_err() {
                        return;
                    }
                    at = end;
                    tokio::time::sleep(s.pause).await;
                }
            });
            Ok(Download { status, headers: reply, chunks })
        })
    });
    unsafe { std::env::set_var("LK_DEV_NOSAVE", "1") };
    let (tx, events) = crossbeam_channel::unbounded();
    (Media::with_fetch(tx, Arc::new(|| {}), fetch, Some(rt.handle().clone())), events)
}

fn wait(what: &str, limit: u64, mut f: impl FnMut() -> bool) -> Duration {
    let t = Instant::now();
    while !f() {
        assert!(t.elapsed() < Duration::from_millis(limit), "no llegó: {what}");
        std::thread::sleep(Duration::from_millis(2));
    }
    t.elapsed()
}

fn slow(m: &Media) {
    (0..12).for_each(|_| m.note_slow());
}

fn quiet() -> Options {
    Options { audio: false, ..Default::default() }
}

fn url() -> Input {
    Input::Url("https://prueba/v.mp4#1".into())
}

fn fine(p: &Player) {
    assert_eq!(p.error(), None);
}

#[test]
fn se_baja_una_vez_y_se_repite_del_disco() {
    let server = Server { body: CLIP.to_vec(), part: 4096, ..Default::default() };
    let m = media(&server);
    let p = m.player(url(), quiet());
    wait("primer cuadro", 3000, || p.has_frame());
    assert_eq!((p.size(), p.duration()), ((160, 120), 6000));
    assert!(p.seekable() && p.has_video());
    wait("copia en el disco", 3000, || m.is_cached("https://prueba/v.mp4"));
    p.seek(5000);
    wait("final", 4000, || p.status() == MediaStatus::EndOfMedia);
    assert_eq!((p.state(), p.position(), p.laps()), (PlaybackState::Stopped, 6000, 1));
    p.play();
    wait("otra vez", 3000, || p.playing() && p.position() > 100 && p.position() < 2000);
    let again = m.player(url(), quiet());
    wait("desde la copia", 3000, || again.position() > 100);
    assert_eq!(server.asked.lock().unwrap().len(), 1);
    fine(&p);
    fine(&again);
}

#[test]
fn dos_a_la_vez_comparten_la_descarga() {
    let server = Server { body: CLIP.to_vec(), part: 2048, pause: Duration::from_millis(5), ..Default::default() };
    let m = media(&server);
    let (a, b) = (m.player(url(), quiet()), m.player(url(), quiet()));
    wait("los dos", 4000, || a.position() > 100 && b.position() > 100);
    assert_eq!(server.asked.lock().unwrap().len(), 1);
}

#[test]
fn la_cabecera_al_final() {
    let server = Server { body: TAIL.to_vec(), part: 1024, pause: Duration::from_millis(15), ..Default::default() };
    let m = media(&server);
    slow(&m);
    let p = m.player(url(), quiet());
    wait("primer cuadro", 3000, || p.has_frame());
    assert!(server.sent.load(Ordering::Relaxed) < TAIL.len() * 3 / 4);
    let asked = server.asked.lock().unwrap().clone();
    assert!(asked.len() >= 3, "{asked:?}");
    wait("entero", 9000, || m.is_cached("https://prueba/v.mp4"));
    assert!(server.sent.load(Ordering::Relaxed) < TAIL.len() * 12 / 10);
    fine(&p);
}

#[test]
fn saltar_adelante_mientras_baja() {
    let server = Server { body: CLIP.to_vec(), part: 512, pause: Duration::from_millis(15), ..Default::default() };
    let m = media(&server);
    slow(&m);
    let p = m.player(url(), quiet());
    wait("abierto", 3000, || p.duration() > 0);
    let before = p.stats().decoded;
    p.seek(5000);
    wait("sigue desde ahí", 3000, || p.position() > 5050 && p.stats().decoded > before);
    fine(&p);
}

#[test]
fn se_repone_de_un_corte() {
    let server = Server { body: CLIP.to_vec(), part: 1024, cut: 20_000, ..Default::default() };
    let m = media(&server);
    let p = m.player(url(), quiet());
    wait("entero", 4000, || m.is_cached("https://prueba/v.mp4"));
    fine(&p);
    assert_eq!(server.asked.lock().unwrap().len(), 2);
}

#[test]
fn enlace_vencido() {
    let server = Server { body: CLIP.to_vec(), part: 1024, status: 403, ..Default::default() };
    let m = media(&server);
    let p = m.player(url(), quiet());
    wait("error", 3000, || p.error().is_some());
    assert_eq!(p.error().map(|e| e.kind), Some(ErrorKind::AccessDenied));
    assert_eq!((p.status(), p.state()), (MediaStatus::Invalid, PlaybackState::Stopped));
    assert_eq!(server.asked.lock().unwrap().len(), 1);
}

#[test]
fn basura() {
    let server = Server { body: b"<html>no es un video</html>".to_vec(), part: 1024, ..Default::default() };
    let p = media(&server).player(url(), quiet());
    wait("error", 3000, || p.error().is_some());
    assert_eq!(p.error().map(|e| e.kind), Some(ErrorKind::Format));
}

#[test]
fn basura_por_dentro() {
    let mut body = CLIP.to_vec();
    let from = body.windows(4).position(|w| w == b"mdat").unwrap() + 4;
    let to = body.windows(4).skip(from).position(|w| w == b"moov").map_or(body.len(), |n| from + n - 4);
    for audio in [false, true] {
        for with in [0u8, 0xff, 0x5a] {
            body[from..to].fill(with);
            let server = Server { body: body.clone(), part: 65536, ..Default::default() };
            let p = media(&server).player(url(), Options { loops: true, audio, volume: 0.0, ..Default::default() });
            wait(&format!("error o sonido, {audio} {with}"), 5000, || p.error().is_some() || p.position() > 100);
        }
    }
}

#[test]
fn vueltas_sin_corte() {
    let server = Server { body: CLIP.to_vec(), part: 65536, ..Default::default() };
    let p = media(&server).player(url(), Options { loops: true, speed: 4.0, ..quiet() });
    wait("dos vueltas", 9000, || p.laps() == 2);
    let s = p.stats();
    assert_eq!(s.stalls, 0);
    assert!(s.decoded >= 360 && s.decoded < 380, "{s:?}");
}

#[test]
fn sigue_donde_iba_y_parar() {
    let server = Server { body: CLIP.to_vec(), part: 65536, ..Default::default() };
    let p = media(&server).player(url(), Options { play: false, start_at: 3000, ..quiet() });
    wait("primer cuadro", 3000, || p.has_frame());
    assert_eq!((p.position(), p.state(), p.status()), (3000, PlaybackState::Paused, MediaStatus::Loaded));
    std::thread::sleep(Duration::from_millis(100));
    assert_eq!(p.position(), 3000);
    p.play();
    wait("avanza", 2000, || p.position() > 3100);
    p.stop();
    assert_eq!((p.position(), p.state(), p.has_frame()), (0, PlaybackState::Stopped, false));
    p.play();
    wait("de nuevo", 3000, || p.position() > 50 && p.position() < 1000);
}

#[test]
fn directo() {
    let server = Server { body: FLV.to_vec(), part: 2048, pause: Duration::from_millis(5), no_length: true, ..Default::default() };
    let m = media(&server);
    let p = m.player(Input::Live("https://prueba/live.flv".into()), quiet());
    wait("primer cuadro", 3000, || p.has_frame());
    assert_eq!((p.duration(), p.seekable(), p.size()), (0, false, (160, 120)));
    wait("avanza", 3000, || p.position() > 500);
    wait("se acabó", 9000, || p.status() == MediaStatus::EndOfMedia);
    assert!(p.position() > 5500, "{}", p.position());
    fine(&p);
}

#[test]
#[ignore = "tarda 10 s"]
fn directo_colgado() {
    let server = Server { body: FLV.to_vec(), part: 2048, hang: 40_000, no_length: true, ..Default::default() };
    let p = media(&server).player(Input::Live("https://prueba/live.flv".into()), quiet());
    wait("se queda sin datos", 9000, || p.status() == MediaStatus::Stalled);
    assert!(p.buffering());
    wait("error", 12_000, || p.error().is_some());
    assert_eq!(p.error().map(|e| e.kind), Some(ErrorKind::Network));
}

#[test]
fn cerrar_no_espera_a_la_red() {
    let server = Server { body: CLIP.to_vec(), part: 1024, hang: 1, ..Default::default() };
    let m = media(&server);
    let p = m.player(url(), quiet());
    std::thread::sleep(Duration::from_millis(100));
    assert_eq!(p.status(), MediaStatus::Loading);
    let t = Instant::now();
    drop(p);
    assert!(t.elapsed() < Duration::from_millis(5));
}

#[test]
fn portada() {
    let server = Server { body: CLIP.to_vec(), part: 65536, ..Default::default() };
    let still = media(&server).first_frame(&url(), 80).unwrap();
    assert_eq!((still.width, still.height, still.video_size, still.duration), (80, 60, (160, 120), 6000));
    assert_eq!(still.rgba.len(), 80 * 60 * 4);
    assert!(still.rgba.iter().any(|v| *v > 128));
}

#[test]
#[ignore = "escribe en Descargas"]
fn descargas() {
    let mut body = include_bytes!("datos/60fps.moov").to_vec();
    body.extend_from_slice(&[9; 5000]);
    let server = Server { body, part: 3000, ..Default::default() };
    let (m, events) = media_and_events(&server);
    let finished = |key: &str| {
        let mut last = 0.0;
        loop {
            match events.recv_timeout(Duration::from_secs(5)).unwrap() {
                MediaEvent::DownloadProgress { fraction, .. } => {
                    assert!(fraction >= last && fraction <= 1.0);
                    last = fraction;
                }
                MediaEvent::DownloadFinished { key: k, paths, error } => {
                    assert_eq!(k, key);
                    return (paths, error);
                }
            }
        }
    };
    m.download("vid:1", vec!["https://prueba/a".into()], "prueba_lk:1");
    let (paths, error) = finished("vid:1");
    assert_eq!(error, "");
    assert_eq!(paths, [m.downloads_dir().join("prueba_lk_1.mp4")]);
    let saved = std::fs::read(&paths[0]).unwrap();
    assert!(saved.starts_with(include_bytes!("datos/60fps_corregido.moov")) && saved.len() == server.body.len());
    m.download("img:1", vec!["https://prueba/a".into(), "https://prueba/b".into()], "prueba_lk");
    let (more, _) = finished("img:1");
    assert_eq!(more, [m.downloads_dir().join("prueba_lk_1.mp4"), m.downloads_dir().join("prueba_lk_2.mp4")]);
    m.download("x", Vec::new(), "nada");
    assert_eq!(finished("x"), (Vec::new(), "No hay nada para descargar".to_owned()));
    for p in more {
        std::fs::remove_file(p).unwrap();
    }
    let bad = media_and_events(&Server { status: 404, ..server.clone() });
    bad.0.download("y", vec!["https://prueba/a".into()], "prueba_lk");
    let MediaEvent::DownloadFinished { error, .. } = bad.1.recv_timeout(Duration::from_secs(5)).unwrap() else { panic!() };
    assert_eq!(error, "El servidor respondió 404");
    assert!(!m.downloads_dir().join("prueba_lk.part").exists());
}

fn flv_with_sei() -> Vec<u8> {
    let mut out = FLV[..13].to_vec();
    let mut at = 13;
    while at + 11 <= FLV.len() {
        let size = u32::from_be_bytes([0, FLV[at + 1], FLV[at + 2], FLV[at + 3]]) as usize;
        let mut head = FLV[at..at + 11].to_vec();
        let mut body = FLV[at + 11..at + 11 + size].to_vec();
        if head[0] == 9 && body[0] & 15 == 7 && body[1] == 1 {
            let time = u32::from_be_bytes([0, head[4], head[5], head[6]]) + u32::from_be_bytes([0, body[2], body[3], body[4]]);
            let text = format!("{{\"ms\":{time}}}");
            let mut nal = vec![6, 100, text.len() as u8];
            nal.extend_from_slice(text.as_bytes());
            nal.push(0x80);
            let mut with = (nal.len() as u32).to_be_bytes().to_vec();
            with.extend(nal);
            body.splice(5..5, with);
        }
        head[1..4].copy_from_slice(&(body.len() as u32).to_be_bytes()[1..]);
        out.extend(head);
        out.extend_from_slice(&body);
        out.extend((body.len() as u32 + 11).to_be_bytes());
        at += 11 + size + 4;
    }
    out
}

#[test]
fn datos_sei_a_su_hora() {
    let server = Server { body: flv_with_sei(), part: 4096, no_length: true, ..Default::default() };
    let p = media(&server).player(Input::Live("https://prueba/live.flv".into()), quiet());
    let (tx, notes) = crossbeam_channel::unbounded();
    p.on_sei(Some(tx));
    let (mut last, mut n) = (-1, 0);
    while n < 90 {
        let (ms, data) = notes.recv_timeout(Duration::from_secs(5)).expect("faltan datos");
        let now = p.position();
        let text = String::from_utf8(data).unwrap();
        let said: i64 = text.trim_start_matches("{\"ms\":").trim_end_matches('}').parse().expect(&text);
        assert!((said - ms).abs() <= 80, "{said} {ms}");
        assert!(ms > last, "{ms} {last}");
        assert!(n == 0 || (now - ms).abs() < 60, "a los {now} ms llegó el de {ms}");
        (last, n) = (ms, n + 1);
    }
    p.on_sei(None);
    assert!(notes.recv_timeout(Duration::from_millis(200)).is_err());
}

#[test]
fn golpes() {
    let server = Server { body: CLIP.to_vec(), part: 2048, pause: Duration::from_millis(1), ..Default::default() };
    let m = media(&server);
    let mut seed = 11u64;
    let mut roll = |n: u64| {
        seed = seed.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
        (seed >> 33) % n
    };
    let open = |i: u64| {
        m.player(
            Input::Url(format!("https://prueba/{i}.mp4")),
            Options { loops: i % 2 == 0, audio: i % 3 != 0, volume: 0.0, ..Default::default() },
        )
    };
    let mut players: Vec<Player> = (0..3).map(&open).collect();
    let mut spent = Vec::new();
    for i in 0..1500 {
        let k = roll(3) as usize;
        let t = Instant::now();
        let p = &players[k];
        let what = roll(12);
        match what {
            0..=2 => p.seek(roll(7000) as i64),
            3 | 4 => p.pause(),
            5..=7 => p.play(),
            8 => p.set_speed(0.5 + roll(8) as f32 / 4.0),
            9 => p.stop(),
            10 => p.set_loops(roll(2) == 0),
            _ => players[k] = open(3 + i % 5),
        }
        let p = &players[k];
        let _ = (p.position(), p.status(), p.state(), p.laps(), p.stats());
        spent.push((t.elapsed(), what));
        std::thread::sleep(Duration::from_millis(roll(6)));
    }
    spent.sort();
    let (most, worst) = (spent[spent.len() * 98 / 100], &spent[spent.len() - 5..]);
    assert!(most.0 < Duration::from_millis(15), "{most:?}, las peores: {worst:?}");
    println!("el 98 % en menos de {:?}; las peores: {worst:?}", most.0);
    for p in &players {
        p.set_loops(true);
        p.set_speed(1.0);
        p.play();
        p.seek(1000);
        wait("sigue vivo", 5000, || p.position() > 1100 && p.has_frame());
        assert_eq!(p.error(), None);
    }
}

#[test]
fn si_da_una_pagina_se_usan_las_otras() {
    static RT: std::sync::OnceLock<tokio::runtime::Runtime> = std::sync::OnceLock::new();
    let rt = RT.get_or_init(|| tokio::runtime::Builder::new_multi_thread().worker_threads(2).enable_all().build().unwrap());
    let asked: Arc<Mutex<Vec<String>>> = Arc::default();
    let log = asked.clone();
    let fetch: Fetch = Arc::new(move |url, _, cookie| {
        log.lock().unwrap().push(url.split('?').next().unwrap().to_owned());
        Box::pin(async move {
            let (status, kind, body) = if url.contains("/aweme/v1/play/") {
                (200, "text/html; charset=utf-8", b"<!doctype html>".to_vec())
            } else if cookie == "tt_chain_token=ahora" {
                (200, "video/mp4", CLIP.to_vec())
            } else {
                (403, "text/html", Vec::new())
            };
            let (tx, chunks) = tokio::sync::mpsc::channel(4);
            let headers = vec![("content-type".to_owned(), kind.to_owned()), ("content-length".to_owned(), body.len().to_string())];
            tokio::spawn(async move { tx.send(Ok(body.into())).await });
            Ok(Download { status, headers, chunks })
        })
    });
    unsafe { std::env::set_var("LK_DEV_NOSAVE", "1") };
    let (tx, _events) = crossbeam_channel::unbounded();
    let m = Media::with_fetch(tx, Arc::new(|| {}), fetch, Some(rt.handle().clone()));
    let cookie = Arc::new(Mutex::new("tt_chain_token=antes".to_owned()));
    let now = cookie.clone();
    m.set_cookies(Arc::new(move || now.lock().unwrap().clone()));

    let link = |n: u32| (format!("https://www.tiktok.com/aweme/v1/play/?v={n}"), format!("https://v16-webapp-prime.tiktok.com/{n}"));
    let open = |n: u32| {
        let (play, direct) = link(n);
        lk_net::spare::remember(&play, [direct.as_str(), play.as_str()].into_iter());
        m.player(Input::Url(play), quiet())
    };
    let p = open(1);
    wait("error", 3000, || p.error().is_some());
    assert_eq!(p.error().map(|e| e.kind), Some(ErrorKind::AccessDenied));

    *cookie.lock().unwrap() = "tt_chain_token=ahora".into();
    asked.lock().unwrap().clear();
    let p = open(2);
    wait("primer cuadro", 3000, || p.has_frame());
    fine(&p);
    assert_eq!(asked.lock().unwrap().first(), Some(&link(2).1));
}
