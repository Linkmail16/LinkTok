use lk_net::{Request, rt};
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering::SeqCst};
use std::time::{Duration, Instant};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpListener;

fn request(method: &'static str, port: u16) -> Request {
    lk_net::allow_any_host();
    let url = format!("http://127.0.0.1:{port}/");
    Request { method, url, headers: vec![], cookie: String::new(), body: vec![], timeout: Duration::from_secs(5), progress: None }
}

async fn server(listener: TcpListener, bad: usize, mute: bool) -> Arc<AtomicUsize> {
    let seen = Arc::new(AtomicUsize::new(0));
    let count = seen.clone();
    tokio::spawn(async move {
        loop {
            let (mut s, _) = listener.accept().await.unwrap();
            let count = count.clone();
            tokio::spawn(async move {
                let mut buf = [0; 4096];
                if s.read(&mut buf).await.unwrap_or(0) == 0 {
                    return;
                }
                if count.fetch_add(1, SeqCst) < bad {
                    if mute {
                        tokio::time::sleep(Duration::from_secs(20)).await;
                    }
                    return;
                }
                let _ = s.write_all(b"HTTP/1.1 200 OK\r\nContent-Length: 2\r\nConnection: close\r\n\r\nok").await;
            });
        }
    });
    seen
}

async fn local() -> (TcpListener, u16) {
    let l = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let port = l.local_addr().unwrap().port();
    (l, port)
}

#[test]
fn se_repite_lo_que_lee_y_no_lo_que_escribe() {
    rt().block_on(async {
        let (l, port) = local().await;
        let seen = server(l, 2, false).await;
        let r = lk_net::send(request("GET", port)).await.unwrap();
        assert_eq!((&r.body[..], seen.load(SeqCst)), (&b"ok"[..], 3));

        let (l, port) = local().await;
        let seen = server(l, 2, false).await;
        assert!(lk_net::send(request("POST", port)).await.is_err());
        tokio::time::sleep(Duration::from_secs(3)).await;
        assert_eq!(seen.load(SeqCst), 1, "un POST salió más de una vez");

        assert_eq!((lk_net::send_read(request("POST", port)).await.unwrap().status, seen.load(SeqCst)), (200, 3));

        let (l, port) = local().await;
        let seen = server(l, 99, false).await;
        assert!(lk_net::send(request("GET", port)).await.is_err());
        assert_eq!(seen.load(SeqCst), 3);

        let (l, port) = local().await;
        let seen = server(l, 2, false).await;
        let mut d = lk_net::download(&format!("http://127.0.0.1:{port}/"), &[], "").await.unwrap();
        assert_eq!((d.chunks.recv().await.unwrap().unwrap(), seen.load(SeqCst)), ("ok".into(), 3));
    });
}

#[test]
fn tiempo_agotado() {
    rt().block_on(async {
        let (l, port) = local().await;
        let seen = server(l, 1, true).await;
        let mut r = request("GET", port);
        r.timeout = Duration::from_secs(2);
        assert_eq!(lk_net::send(r.clone()).await.unwrap().status, 200);
        assert_eq!(seen.load(SeqCst), 2);

        let (l, port) = local().await;
        let _seen = server(l, 99, true).await;
        (r.url, r.method) = (format!("http://127.0.0.1:{port}/"), "GET");
        let start = Instant::now();
        assert_eq!(lk_net::send(r).await.unwrap_err(), "TikTok no respondió");
        assert!((Duration::from_millis(3000)..Duration::from_millis(4300)).contains(&start.elapsed()), "{:?}", start.elapsed());
    });
}

#[test]
fn se_avisa_al_volver() {
    rt().block_on(async {
        let (l, port) = local().await;
        drop(l);
        let told = Arc::new(AtomicUsize::new(0));
        let t = told.clone();
        lk_net::on_recovery(move || t.fetch_add(1, SeqCst) < 9);
        let start = Instant::now();
        assert!(lk_net::send(request("GET", port)).await.is_err());
        let waiting = tokio::spawn(async move {
            lk_net::pause(Duration::from_secs(600)).await;
            start.elapsed()
        });
        let held = tokio::spawn(lk_net::online());
        tokio::time::sleep(Duration::from_millis(500)).await;
        assert!(!waiting.is_finished() && !held.is_finished());
        let _seen = server(TcpListener::bind(("127.0.0.1", port)).await.unwrap(), 0, false).await;
        let took = tokio::time::timeout(Duration::from_secs(30), waiting).await.expect("nadie avisó").unwrap();
        held.await.unwrap();
        println!("volvió a los {took:?}");
        assert_eq!(told.load(SeqCst), 1);
        assert_eq!(lk_net::send(request("GET", port)).await.unwrap().status, 200);
        tokio::time::timeout(Duration::from_millis(50), lk_net::online()).await.unwrap();
    });
}

async fn busy_server(listener: TcpListener, bad: usize, status: &'static str) -> Arc<AtomicUsize> {
    let seen = Arc::new(AtomicUsize::new(0));
    let count = seen.clone();
    tokio::spawn(async move {
        loop {
            let (mut s, _) = listener.accept().await.unwrap();
            let _ = s.read(&mut [0; 4096]).await;
            let status = if count.fetch_add(1, SeqCst) < bad { status } else { "200 OK" };
            let _ = s.write_all(format!("HTTP/1.1 {status}\r\nContent-Length: 2\r\nConnection: close\r\n\r\nok").as_bytes()).await;
        }
    });
    seen
}

#[test]
fn los_intentos_se_cuentan_juntos() {
    rt().block_on(async {
        let (l, port) = local().await;
        let seen = Arc::new(AtomicUsize::new(0));
        let count = seen.clone();
        tokio::spawn(async move {
            loop {
                let (mut s, _) = l.accept().await.unwrap();
                let _ = s.read(&mut [0; 4096]).await;
                if count.fetch_add(1, SeqCst) % 2 == 1 {
                    let _ = s.write_all(b"HTTP/1.1 503 Busy\r\nContent-Length: 0\r\nConnection: close\r\n\r\n").await;
                }
            }
        });
        assert!(lk_net::send(request("GET", port)).await.is_err());
        assert_eq!(seen.load(SeqCst), 3);
    });
}

#[test]
#[ignore = "usa la red"]
fn certificado_vencido() {
    let r = Request { url: "https://expired.badssl.com/".into(), ..request("GET", 0) };
    let e = rt().block_on(lk_net::send(r)).unwrap_err();
    assert_eq!(e, "No se pudo crear una conexión segura: revisa la fecha y la hora del equipo y el antivirus");
}

#[test]
fn se_repite_si_tiktok_no_da_abasto() {
    rt().block_on(async {
        for (method, status, bad, end, asked) in [
            ("GET", "429 Too Many Requests", 2, 200, 3),
            ("POST", "429 Too Many Requests", 1, 200, 2),
            ("GET", "429 Too Many Requests", 9, 429, 3),
            ("GET", "503 Service Unavailable", 1, 200, 2),
            ("POST", "503 Service Unavailable", 1, 503, 1),
            ("GET", "404 Not Found", 1, 404, 1),
            ("GET", "429 Slow Down\r\nbdturing-verify: {}", 1, 429, 1),
        ] {
            let (l, port) = local().await;
            let seen = busy_server(l, bad, status).await;
            let start = Instant::now();
            let r = lk_net::send(request(method, port)).await.unwrap();
            assert_eq!((r.status, seen.load(SeqCst)), (end, asked), "{method} {status}");
            assert!(start.elapsed() >= Duration::from_millis(700) * (asked as u32 - 1), "se insistió demasiado pronto");
        }
        let (l, port) = local().await;
        let seen = busy_server(l, 1, "429 Too Many Requests").await;
        let d = lk_net::download(&format!("http://127.0.0.1:{port}/"), &[], "").await.unwrap();
        assert_eq!((d.status, seen.load(SeqCst)), (200, 2));
    });
}
