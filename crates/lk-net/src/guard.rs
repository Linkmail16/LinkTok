use parking_lot::Mutex;
use std::net::{IpAddr, SocketAddr, UdpSocket};
use std::sync::LazyLock;
use std::time::{Duration, Instant};
use tokio::sync::watch;

const WHERE: &str = "https://www.tiktok.com/node/common/web-privacy-config";
const LOOK: Duration = Duration::from_secs(2);
const FRESH: Duration = Duration::from_millis(250);
const SETTLE: Duration = Duration::from_millis(600);

#[derive(Clone, Debug, Default, PartialEq)]
pub enum State {
    #[default]
    Open,
    Checking,
    Moved {
        from: String,
        to: String,
    },
}

#[derive(Clone, Debug, Default, PartialEq)]
struct Path {
    local: [Option<IpAddr>; 2],
    route: crate::proxy::Route,
    pretended: Option<String>,
}

#[derive(Default)]
struct Guard {
    on: bool,
    turn: u64,
    last: Option<String>,
    home: Option<String>,
    checked: Option<(Path, Instant)>,
    running: bool,
    no_net: Option<Instant>,
}

static GUARD: LazyLock<Mutex<Guard>> = LazyLock::new(Mutex::default);
static STATE: LazyLock<watch::Sender<State>> = LazyLock::new(|| watch::Sender::new(State::Open));

pub fn arm(last: Option<String>, home: Option<String>) {
    let turn = {
        let mut g = GUARD.lock();
        *g = Guard { on: true, turn: g.turn + 1, last, home, ..Default::default() };
        g.turn
    };
    STATE.send_replace(State::Checking);
    check(turn);
    crate::rt().spawn(async move {
        loop {
            tokio::time::sleep(LOOK).await;
            {
                let g = GUARD.lock();
                if !g.on || g.turn != turn {
                    return;
                }
            }
            if !same_path() {
                check(turn);
            }
        }
    });
}

pub fn armed() -> bool {
    GUARD.lock().on
}

pub fn disarm() {
    let mut g = GUARD.lock();
    *g = Guard { turn: g.turn + 1, ..Default::default() };
    drop(g);
    STATE.send_replace(State::Open);
}

pub fn state() -> State {
    STATE.borrow().clone()
}

pub fn countries() -> (Option<String>, Option<String>) {
    let g = GUARD.lock();
    (g.last.clone(), g.home.clone())
}

pub fn accept() {
    if let State::Moved { to, .. } = state() {
        GUARD.lock().last = Some(to);
        STATE.send_replace(State::Open);
    }
}

pub fn check_again() {
    let mut g = GUARD.lock();
    g.checked = None;
    let (on, turn) = (g.on, g.turn);
    drop(g);
    if on {
        check(turn);
    }
}

pub fn on_change(f: impl Fn(State) -> bool + Send + 'static) {
    let mut state = STATE.subscribe();
    crate::rt().spawn(async move {
        while state.changed().await.is_ok() {
            let now = state.borrow_and_update().clone();
            if !f(now) {
                return;
            }
        }
    });
}

pub(crate) async fn pass() -> bool {
    loop {
        let turn = {
            let g = GUARD.lock();
            if !g.on {
                return true;
            }
            if g.no_net.is_some_and(|at| at.elapsed() < LOOK) {
                return false;
            }
            g.turn
        };
        let mut state = STATE.subscribe();
        let now = state.borrow_and_update().clone();
        if now == State::Open && same_path() {
            return true;
        }
        if !matches!(now, State::Moved { .. }) {
            check(turn);
        }
        tokio::select! {
            r = state.changed() => if r.is_err() { return true },
            () = tokio::time::sleep(Duration::from_secs(12)), if !matches!(now, State::Moved { .. }) => return false,
        }
    }
}

pub(crate) fn doubt() {
    let mut g = GUARD.lock();
    if g.checked.as_ref().is_some_and(|(_, at)| at.elapsed() > Duration::from_secs(60)) && *STATE.borrow() == State::Open {
        g.checked = None;
    }
}

fn same_path() -> bool {
    let now = path();
    GUARD.lock().checked.as_ref().is_some_and(|(p, _)| *p == now)
}

fn path() -> Path {
    static LAST: Mutex<Option<(Instant, Path)>> = Mutex::new(None);
    let mut last = LAST.lock();
    if let Some((_, p)) = last.as_ref().filter(|(at, _)| at.elapsed() < FRESH) {
        return p.clone();
    }
    let p = look();
    *last = Some((Instant::now(), p.clone()));
    p
}

fn look() -> Path {
    let local = |from: &str, to: &str| -> Option<IpAddr> {
        let s = UdpSocket::bind(from).ok()?;
        s.connect(to.parse::<SocketAddr>().ok()?).ok()?;
        Some(s.local_addr().ok()?.ip())
    };
    Path {
        local: [local("0.0.0.0:0", "1.1.1.1:443"), local("[::]:0", "[2606:4700:4700::1111]:443")],
        route: crate::proxy::current(),
        pretended: pretended(),
    }
}

fn pretended() -> Option<String> {
    static FILE: LazyLock<Option<std::ffi::OsString>> = LazyLock::new(|| std::env::var_os("LK_DEV_COUNTRY"));
    Some(std::fs::read_to_string(FILE.as_ref()?).ok()?.trim().to_owned())
}

fn check(turn: u64) {
    {
        let mut g = GUARD.lock();
        if !g.on || g.turn != turn || std::mem::replace(&mut g.running, true) {
            return;
        }
    }
    if !matches!(state(), State::Moved { .. }) {
        STATE.send_replace(State::Checking);
    }
    crate::rt().spawn(async move {
        let mut first = GUARD.lock().checked.is_none();
        let result = loop {
            if !std::mem::take(&mut first) {
                tokio::time::sleep(SETTLE).await;
            }
            let before = look();
            let country = match &before.pretended {
                Some(c) => Ok(lk_lang::place::country(c)),
                None => ask(&before.route).await,
            };
            if look() == before {
                break country.map(|c| (c, before));
            }
        };
        let mut g = GUARD.lock();
        if g.turn != turn {
            return;
        }
        g.running = false;
        let Ok((country, path)) = result else {
            g.no_net = Some(Instant::now());
            drop(g);
            log::warn!("no se pudo saber por qué país se sale");
            STATE.send_modify(|_| {});
            return;
        };
        (g.checked, g.no_net) = (Some((path, Instant::now())), None);
        let next = decide(&mut g, country);
        drop(g);
        STATE.send_if_modified(|s| {
            let new = *s != next;
            *s = next;
            new
        });
    });
}

fn decide(g: &mut Guard, country: Option<String>) -> State {
    let Some(to) = country else { return State::Open };
    match &g.last {
        Some(from) if *from != to && g.home.as_ref() != Some(&to) => {
            log::warn!("la conexión pasó de {from} a {to}: todo espera");
            State::Moved { from: from.clone(), to }
        }
        _ => {
            g.home.get_or_insert_with(|| to.clone());
            g.last = Some(to);
            State::Open
        }
    }
}

async fn ask(route: &crate::proxy::Route) -> Result<Option<String>, ()> {
    let client = crate::chrome::build(true, route);
    let get = crate::chrome::apply(client.get(WHERE), &crate::chrome::page_headers(), "").map_err(|_| ())?;
    let answer = async { get.send().await.ok()?.bytes().await.ok() };
    let body = tokio::time::timeout(Duration::from_secs(6), answer).await.ok().flatten().ok_or(())?;
    Ok(region(&body))
}

fn region(body: &[u8]) -> Option<String> {
    let text = String::from_utf8_lossy(body);
    let after = text.split_once("\"region\"")?.1.trim_start().strip_prefix(':')?.trim_start().strip_prefix('"')?;
    lk_lang::place::country(after.split('"').next()?)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn que_pais_dice() {
        assert_eq!(region(br#"{"statusCode":0,"body":{"region":"CO","x":1}}"#).as_deref(), Some("CO"));
        assert_eq!(region(br#"{ "region" : "us" }"#).as_deref(), Some("US"));
        for none in [&b"{}"[..], b"<html>", b"", br#"{"region":["US"]}"#, br#"{"region":"ALISG"}"#, b"\"region\""] {
            assert_eq!(region(none), None);
        }
    }

    #[test]
    fn cuando_se_para() {
        let mut g = Guard::default();
        let see = |g: &mut Guard, c: &str| decide(g, Some(c.into()));
        assert_eq!(see(&mut g, "CO"), State::Open);
        assert_eq!(see(&mut g, "CO"), State::Open);
        assert_eq!(see(&mut g, "US"), State::Moved { from: "CO".into(), to: "US".into() });
        assert_eq!((g.last.as_deref(), g.home.as_deref()), (Some("CO"), Some("CO")));
        assert_eq!(see(&mut g, "CO"), State::Open);
        g.last = Some("US".into());
        assert_eq!(see(&mut g, "US"), State::Open);
        assert_eq!(see(&mut g, "MX"), State::Moved { from: "US".into(), to: "MX".into() });
        assert_eq!(see(&mut g, "CO"), State::Open);
        assert_eq!(decide(&mut g, None), State::Open);
    }

    #[test]
    fn mirar_es_gratis() {
        let start = Instant::now();
        (0..200).for_each(|_| _ = std::hint::black_box(look()));
        let real = start.elapsed() / 200;
        let start = Instant::now();
        (0..10_000).for_each(|_| _ = std::hint::black_box(path()));
        let kept = start.elapsed() / 10_000;
        println!("mirar de verdad {real:?}, antes de cada pedido {kept:?}");
        assert!(real < Duration::from_millis(5) && kept < Duration::from_micros(200), "{real:?} {kept:?}");
    }

    #[test]
    #[ignore = "usa la red"]
    fn tiktok_lo_dice() {
        let said = crate::rt().block_on(ask(&crate::proxy::current()));
        assert!(matches!(said, Ok(Some(_))), "{said:?}");
    }
}
