use crate::Result;
use futures_util::FutureExt;
use parking_lot::Mutex;
use rand::Rng;
use std::collections::HashMap;
use std::net::SocketAddr;
use std::pin::Pin;
use std::sync::{Arc, LazyLock};
use std::time::{Duration, Instant};
use tokio::sync::{Semaphore, watch};
use tokio::time::{sleep, timeout};
use url::Url;
use wreq::dns::{Addrs, Name, Resolve, Resolving};

const FRESH: Duration = Duration::from_secs(60);
const KEEP: Duration = Duration::from_secs(3600);
const HURRY: Duration = Duration::from_millis(1500);
const DNS_TIMEOUT: Duration = Duration::from_secs(10);
const LOOKUPS: usize = 4;

type Found = std::result::Result<Vec<SocketAddr>, String>;
type Ask = Box<dyn Fn(String) -> Pin<Box<dyn Future<Output = Found> + Send>> + Send + Sync>;

struct Names {
    ask: Ask,
    known: Mutex<HashMap<String, (Vec<SocketAddr>, Instant)>>,
    asking: Mutex<HashMap<String, watch::Receiver<Option<Found>>>>,
    gate: Semaphore,
}

fn cut() -> bool {
    static FILE: LazyLock<Option<std::ffi::OsString>> = LazyLock::new(|| std::env::var_os("LK_DEV_SIN_DNS"));
    FILE.as_ref().is_some_and(|f| std::path::Path::new(f).exists())
}

static NAMES: LazyLock<Arc<Names>> = LazyLock::new(|| {
    Arc::new(Names::new(Box::new(|host| {
        Box::pin(async move {
            if cut() {
                return Err("sin DNS (prueba)".into());
            }
            tokio::net::lookup_host((host, 0)).await.map(Iterator::collect).map_err(|e| e.to_string())
        })
    })))
});

impl Names {
    fn new(ask: Ask) -> Self {
        Self { ask, known: Mutex::default(), asking: Mutex::default(), gate: Semaphore::new(LOOKUPS) }
    }

    async fn find(self: &Arc<Self>, host: &str) -> Found {
        let saved = self.known.lock().get(host).filter(|(_, at)| at.elapsed() < KEEP).cloned();
        if let Some((addrs, at)) = &saved
            && at.elapsed() < FRESH
        {
            return Ok(addrs.clone());
        }
        let limit = if saved.is_some() { HURRY } else { DNS_TIMEOUT };
        let new = timeout(limit, self.lookup(host)).await.unwrap_or_else(|_| Err("el DNS no respondió".into()));
        match (new, saved) {
            (Err(e), Some((addrs, _))) => {
                log::debug!("DNS: {e}; se usa la última respuesta");
                Ok(addrs)
            }
            (new, _) => new,
        }
    }

    async fn lookup(self: &Arc<Self>, host: &str) -> Found {
        let mut answer = self
            .asking
            .lock()
            .entry(host.into())
            .or_insert_with(|| {
                let (tx, rx) = watch::channel(None);
                let (me, host) = (self.clone(), host.to_owned());
                tokio::spawn(async move {
                    let found = {
                        let _turn = me.gate.acquire().await;
                        let ask = std::panic::AssertUnwindSafe((me.ask)(host.clone())).catch_unwind().await;
                        ask.unwrap_or_else(|_| Err("falló la consulta".into()))
                            .and_then(|a| if a.is_empty() { Err("sin direcciones".into()) } else { Ok(a) })
                    };
                    if let Ok(addrs) = &found {
                        let mut known = me.known.lock();
                        known.retain(|_, (_, at)| at.elapsed() < KEEP);
                        known.insert(host.clone(), (addrs.clone(), Instant::now()));
                    }
                    me.asking.lock().remove(&host);
                    let _ = tx.send(Some(found));
                });
                rx
            })
            .clone();
        let found = answer.wait_for(Option::is_some).await.map_err(|_| "se canceló la consulta".to_string())?;
        found.clone().unwrap_or_else(|| Err(String::new()))
    }

    fn doubt(&self, host: &str) {
        if let Some((_, at)) = self.known.lock().get_mut(host)
            && at.elapsed() < FRESH
            && let Some(old) = Instant::now().checked_sub(FRESH)
        {
            *at = old;
        }
    }
}

pub(crate) struct Dns;

impl Resolve for Dns {
    fn resolve(&self, name: Name) -> Resolving {
        Box::pin(async move {
            let found = NAMES.find(name.as_str()).await?;
            Ok(Box::new(found.into_iter()) as Addrs)
        })
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum Kind {
    Offline,
    Slow,
    Cut,
    Final,
}

pub(crate) struct Failure {
    pub message: String,
    pub kind: Kind,
}

impl From<String> for Failure {
    fn from(message: String) -> Self {
        Self { message, kind: Kind::Final }
    }
}

pub(crate) const RETRIES: usize = 2;
pub(crate) const WAIT: Duration = Duration::from_secs(1);

pub(crate) fn vary(d: Duration) -> Duration {
    d.mul_f64(rand::rng().random_range(0.75..1.25))
}

pub(crate) async fn patient<T, F>(url: &str, limit: Duration, tries: &mut usize, slow: &str, once: impl Fn() -> F) -> Result<T>
where
    F: Future<Output = std::result::Result<T, Failure>>,
{
    let mut start = Instant::now();
    loop {
        let asked = Instant::now();
        if !crate::guard::pass().await {
            return Err(lk_lang::tr!("Sin conexión a internet").into());
        }
        start += asked.elapsed();
        let left = limit.min((limit * 2).saturating_sub(start.elapsed()));
        let failure = match timeout(left, once()).await {
            Ok(Ok(value)) => return Ok(value),
            Ok(Err(f)) => f,
            Err(_) => Failure { message: slow.into(), kind: Kind::Slow },
        };
        if failure.kind == Kind::Offline {
            lost(url);
        }
        let wait = vary(WAIT);
        if *tries == 0 || failure.kind == Kind::Final || start.elapsed() + wait >= limit * 2 {
            return Err(failure.message);
        }
        *tries -= 1;
        log::debug!("{:?}: otro intento en {wait:?}", failure.kind);
        sleep(wait).await;
    }
}

static BACK: LazyLock<watch::Sender<u64>> = LazyLock::new(|| watch::Sender::new(0));
static OFFLINE: LazyLock<watch::Sender<bool>> = LazyLock::new(|| watch::Sender::new(false));
const MAIN: (&str, u16) = ("www.tiktok.com", 443);

pub(crate) fn lost(url: &str) {
    let Ok(url) = Url::parse(url) else { return };
    let (Some(host), Some(port)) = (url.host_str(), url.port_or_known_default()) else { return };
    NAMES.doubt(host);
    if !crate::http::may_see_cookies(&url) || !OFFLINE.send_if_modified(|off| !std::mem::replace(off, true)) {
        return;
    }
    let main = if crate::http::is_tiktok(&url) { MAIN } else { (host, port) };
    tokio::spawn(watch_over((host.to_owned(), port), (main.0.to_owned(), main.1)));
}

async fn watch_over(failed: (String, u16), (host, port): (String, u16)) {
    if failed != (host.clone(), port) && reachable(&host, port).await {
        log::warn!("no se llega a {}, pero hay conexión", failed.0);
        OFFLINE.send_replace(false);
        return;
    }
    log::warn!("sin conexión con TikTok");
    static LAST: Mutex<Option<(Instant, Duration)>> = Mutex::new(None);
    let first = LAST
        .lock()
        .filter(|(at, _)| at.elapsed() < Duration::from_secs(60))
        .map_or(Duration::from_secs(1), |(_, d)| (d * 2).min(Duration::from_secs(60)));
    let mut wait = first;
    loop {
        sleep(vary(wait)).await;
        if reachable(&host, port).await {
            break;
        }
        wait = (wait * 3 / 2).clamp(first, Duration::from_secs(10).max(first));
    }
    *LAST.lock() = Some((Instant::now(), first));
    OFFLINE.send_replace(false);
    log::warn!("volvió la conexión con TikTok");
    BACK.send_modify(|n| *n += 1);
}

async fn reachable(host: &str, port: u16) -> bool {
    if crate::proxy::current().to.is_some() {
        let head = crate::chrome::h2().request(wreq::Method::HEAD, format!("https://{host}:{port}/robots.txt")).send();
        return matches!(timeout(DNS_TIMEOUT, head).await, Ok(Ok(_)));
    }
    let host = host.trim_matches(['[', ']']);
    let addrs = match host.parse() {
        Ok(ip) => vec![SocketAddr::new(ip, port)],
        Err(_) => timeout(DNS_TIMEOUT, NAMES.lookup(host)).await.ok().and_then(std::result::Result::ok).unwrap_or_default(),
    };
    for mut addr in addrs.into_iter().take(4) {
        addr.set_port(port);
        if matches!(timeout(Duration::from_secs(4), tokio::net::TcpStream::connect(addr)).await, Ok(Ok(_))) {
            return true;
        }
    }
    false
}

pub async fn pause(d: Duration) {
    let mut back = BACK.subscribe();
    tokio::select! {
        () = sleep(vary(d)) => {}
        _ = back.changed() => sleep(vary(Duration::from_millis(200))).await,
    }
}

pub async fn online() {
    let _ = OFFLINE.subscribe().wait_for(|off| !off).await;
}

pub fn on_recovery(f: impl Fn() -> bool + Send + 'static) {
    let mut back = BACK.subscribe();
    crate::rt().spawn(async move { while back.changed().await.is_ok() && f() {} });
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicUsize, Ordering::SeqCst};

    fn names(ask: impl Fn(usize) -> Found + Send + Sync + 'static) -> (Arc<Names>, Arc<AtomicUsize>) {
        let count = Arc::new(AtomicUsize::new(0));
        let (seen, ask) = (count.clone(), Arc::new(ask));
        let names = Names::new(Box::new(move |_| {
            let (n, ask) = (seen.fetch_add(1, SeqCst), ask.clone());
            Box::pin(async move {
                sleep(Duration::from_millis(30)).await;
                ask(n)
            })
        }));
        (Arc::new(names), count)
    }

    fn addr(last: u8) -> Vec<SocketAddr> {
        vec![SocketAddr::from(([10, 0, 0, last], 0))]
    }

    fn age(n: &Names, by: Duration) {
        n.known.lock().values_mut().for_each(|(_, at)| *at = at.checked_sub(by).unwrap());
    }

    #[test]
    fn el_dns_recuerda() {
        let (n, asked) = names(|i| match i {
            0 => Ok(addr(1)),
            1 | 3 => Err("caído".into()),
            _ => Ok(addr(2)),
        });
        crate::rt().block_on(async {
            let all = futures_util::future::join_all((0..10).map(|_| n.find("a"))).await;
            assert!(all.iter().all(|r| *r == Ok(addr(1))));
            assert_eq!((n.find("a").await, asked.load(SeqCst)), (Ok(addr(1)), 1));
            age(&n, FRESH);
            assert_eq!(n.find("a").await, Ok(addr(1)));
            assert_eq!((n.find("a").await, asked.load(SeqCst)), (Ok(addr(2)), 3));
            n.doubt("a");
            assert_eq!((n.find("a").await, asked.load(SeqCst)), (Ok(addr(2)), 4));
        });
    }

    #[test]
    fn un_servidor_bloqueado_no_es_estar_sin_red() {
        crate::rt().block_on(async {
            let main = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
            let blocked = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
            let at = |l: &tokio::net::TcpListener| ("127.0.0.1".to_owned(), l.local_addr().unwrap().port());
            let (up, down) = (at(&main), at(&blocked));
            drop(blocked);
            let back = *BACK.borrow();
            OFFLINE.send_replace(true);
            let waiting = tokio::spawn(online());
            timeout(Duration::from_secs(8), watch_over(down, up)).await.expect("se quedó vigilando el bloqueado");
            timeout(Duration::from_secs(1), waiting).await.expect("se siguió esperando").unwrap();
            assert_eq!(*BACK.borrow(), back);
        });
    }

    #[test]
    #[ignore = "usa la red y cambia el proxy de todo el proceso: va sola"]
    fn se_vigila_por_el_proxy() {
        use tokio::io::{AsyncReadExt, AsyncWriteExt};
        crate::rt().block_on(async {
            let l = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
            unsafe { std::env::set_var("HTTPS_PROXY", format!("http://{}", l.local_addr().unwrap())) };
            let served = tokio::spawn(async move {
                let (mut s, _) = l.accept().await.unwrap();
                let mut buf = [0; 4096];
                let n = s.read(&mut buf).await.unwrap();
                let asked = String::from_utf8_lossy(&buf[..n]).into_owned();
                let mut out = tokio::net::TcpStream::connect(MAIN).await.unwrap();
                s.write_all(b"HTTP/1.1 200 OK\r\n\r\n").await.unwrap();
                tokio::spawn(async move { tokio::io::copy_bidirectional(&mut s, &mut out).await });
                asked
            });
            assert!(reachable(MAIN.0, MAIN.1).await);
            assert!(served.await.unwrap().starts_with("CONNECT www.tiktok.com:443"));
        });
    }

    #[test]
    fn el_dns_olvida_lo_muy_viejo_y_no_se_amontona() {
        let (n, _) = names(|i| if i == 0 { Ok(addr(1)) } else { Err("caído".into()) });
        crate::rt().block_on(async {
            n.find("a").await.unwrap();
            if let Some(old) = Instant::now().checked_sub(KEEP) {
                n.known.lock().get_mut("a").unwrap().1 = old;
                assert!(n.find("a").await.is_err());
            }
            let busy = Arc::new((AtomicUsize::new(0), AtomicUsize::new(0)));
            let b = busy.clone();
            let n = Arc::new(Names::new(Box::new(move |_| {
                let b = b.clone();
                Box::pin(async move {
                    b.1.fetch_max(b.0.fetch_add(1, SeqCst) + 1, SeqCst);
                    sleep(Duration::from_millis(20)).await;
                    b.0.fetch_sub(1, SeqCst);
                    Ok(addr(1))
                })
            })));
            let hosts: Vec<String> = (0..20).map(|i| i.to_string()).collect();
            futures_util::future::join_all(hosts.iter().map(|h| n.find(h))).await;
            assert_eq!(busy.1.load(SeqCst), LOOKUPS);
        });
    }
}
