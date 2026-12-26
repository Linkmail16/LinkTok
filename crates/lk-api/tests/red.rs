use lk_api::{Api, Captcha, CaptchaEvent, Config, Event, Prefs};
use lk_net::Request;
use parking_lot::Mutex;
use serde_json::{Map, Value, json};
use std::sync::Arc;
use std::time::{Duration, Instant};

type Replies = Arc<Mutex<Map<String, Value>>>;

struct Live {
    api: Api,
    events: crossbeam_channel::Receiver<Event>,
    replies: Replies,
    calls: Vec<Value>,
    failed: Vec<String>,
}

fn start() -> Live {
    unsafe { std::env::set_var("LK_TEA_OFF", "1") };
    let _ = env_logger::builder().filter_level(log::LevelFilter::Warn).is_test(false).try_init();
    let replies = Replies::default();
    let shared = replies.clone();
    let transport = Arc::new(move |r: Request| {
        let shared = shared.clone();
        Box::pin(async move {
            let base = r.url.split('?').next().unwrap_or("").to_owned();
            let path = base.strip_prefix("https://www.tiktok.com").unwrap_or(&base).to_owned();
            let result = lk_net::send(r).await;
            if let Ok(r) = &result {
                if std::env::var_os("LK_HTTP_DEBUG").is_some() {
                    println!("     {path} → {} con {} bytes", r.status, r.body.len());
                }
                let reply = json!({ "status": r.status, "body": String::from_utf8_lossy(&r.body) });
                shared.lock().entry(path).or_insert_with(|| json!([])).as_array_mut().unwrap().push(reply);
            }
            result
        }) as lk_net::BoxFuture<'static, _>
    });
    let (tx, events) = crossbeam_channel::unbounded();
    let api = Api::with(tx, Arc::new(|| ()), Config { prefs: Prefs::memory(), transport, ..Default::default() });
    let loaded =
        std::env::var_os("LK_SESION").map_or_else(|| api.load_saved_session(), |f| api.load_session(f.as_ref()) && api.has_session());
    assert!(loaded, "no hay sesión: entra en la app o usa LK_SESION=<archivo>");
    Live { api, events, replies, calls: Vec::new(), failed: Vec::new() }
}

impl Live {
    fn ask<T>(&mut self, call: Value, go: impl FnOnce(&Api), pick: impl Fn(&Event) -> Option<Result<T, String>>) -> Option<T> {
        let name = call[0].as_str().unwrap().to_owned();
        self.calls.push(call);
        while self.events.try_recv().is_ok() {}
        let t = Instant::now();
        go(&self.api);
        let result = loop {
            match self.events.recv_timeout(Duration::from_secs(40)) {
                Ok(e) => {
                    if let Some(r) = pick(&e) {
                        break r;
                    }
                }
                Err(_) => break Err("sin respuesta".into()),
            }
        };
        std::thread::sleep(Duration::from_millis(400));
        match result {
            Ok(v) => {
                println!("ok   {name} ({} ms)", t.elapsed().as_millis());
                Some(v)
            }
            Err(e) => {
                println!("MAL  {name}: {e}");
                self.failed.push(format!("{name}: {e}"));
                None
            }
        }
    }
}

macro_rules! ask {
    ($l:expr, $call:tt, $go:expr, $($p:pat $(if $c:expr)? => $v:expr),+ $(,)?) => {
        $l.ask(json!($call), $go, |e| match e { $($p $(if $c)? => Some($v),)+ _ => None })
    };
}

fn done<T>(v: T, error: &str) -> Result<T, String> {
    if error.is_empty() { Ok(v) } else { Err(error.into()) }
}

#[test]
#[ignore = "usa la red y la cuenta"]
fn lecturas() {
    let mut l = start();
    let me = ask!(l, ["fetchMe"], |a| a.fetch_me(), Event::MeReceived(u) => Ok(u.clone()), Event::MeError(e) => Err(e.clone()))
        .expect("sin cuenta");
    std::thread::sleep(Duration::from_secs(3));

    let feed = ask!(l, ["fetchFeed", 0, 10], |a| a.fetch_feed(0), Event::FeedReceived { items, has_more, .. } => Ok((items.clone(), *has_more)), Event::FeedError(e) => Err(e.clone()));
    let (feed, more) = feed.unwrap_or_default();
    println!("     {} videos, más: {more}, con calidades: {}", feed.len(), feed.iter().filter(|i| !i.video.qualities.is_empty()).count());
    ask!(l, ["fetchFeed", 1, 10], |a| a.fetch_feed(1), Event::FeedReceived { items, .. } => { println!("     {} videos", items.len()); Ok(()) }, Event::FeedError(e) => Err(e.clone()));
    for kind in ["following", "friends"] {
        ask!(l, ["fetchListFeed", kind, true], |a| a.fetch_list_feed(kind, true), Event::ListFeedReceived { items, .. } => { println!("     {kind}: {}", items.len()); Ok(()) }, Event::ListFeedError { message, .. } => Err(message.clone()));
    }
    ask!(l, ["fetchExploreTabs"], |a| a.fetch_explore_tabs(), Event::ExploreTabs(t) if t.iter().any(|t| t.kind == 124) => { println!("     {} pestañas", t.len()); Ok(()) });
    for (category, hero) in [(120, false), (125, true), (125, false), (124, false)] {
        ask!(l, ["fetchExplore", category, true, hero], |a| a.fetch_explore(category, true, hero),
            Event::ExploreReceived { items, topics, .. } => { println!("     {category}: {} videos, {} temas", items.len(), topics.len()); Ok(()) },
            Event::ExploreError { message, .. } => Err(message.clone()));
    }
    ask!(l, ["fetchStoryUsers"], |a| a.fetch_story_users(), Event::StoryUsersReceived(u) => { println!("     {} con historia", u.len()); Ok(()) });

    if let Some(v) = feed.iter().filter(|i| i.video.kind != lk_model::VideoKind::Live).max_by_key(|i| i.stats.comments).cloned() {
        ask!(l, ["fetchItemDetail", v.id], |a| a.fetch_item_detail(&v.id), Event::ItemDetailReceived { .. } => Ok(()), Event::ItemDetailError { message, .. } => Err(message.clone()));
        let comments = ask!(l, ["fetchComments", v.id, 0, ""], |a| a.fetch_comments(&v.id, 0, ""), Event::CommentsReceived { comments, .. } => Ok(comments.clone()), Event::CommentsError { message, .. } => Err(message.clone())).unwrap_or_default();
        println!("     {} comentarios", comments.len());
        if let Some(c) = comments.iter().find(|c| c.replies > 0) {
            ask!(l, ["fetchReplies", v.id, c.id, 0, 3], |a| a.fetch_replies(&v.id, &c.id, 0, 3), Event::RepliesReceived { replies, .. } => { println!("     {} respuestas", replies.len()); Ok(()) }, Event::RepliesError { message, .. } => Err(message.clone()));
        }
        ask!(l, ["fetchMusic", v.music.id], |a| a.fetch_music(&v.music.id), Event::MusicReceived { .. } => Ok(()), Event::MusicError { message, .. } => Err(message.clone()));
        ask!(l, ["fetchMusicVideos", v.music.id, "0"], |a| a.fetch_music_videos(&v.music.id, "0"), Event::MusicVideosReceived { items, .. } => { println!("     {} videos", items.len()); Ok(()) }, Event::MusicError { message, .. } => Err(message.clone()));
    }
    if let Some(url) = feed.iter().flat_map(|i| &i.video.captions).map(|c| c.url.clone()).next() {
        ask!(l, ["fetchCaptions", url], |a| a.fetch_captions(&url), Event::CaptionsReceived { cues, error, .. } => { println!("     {} líneas", cues.len()); done((), error) });
    }

    for name in [me.username.as_str(), "tiktok"] {
        ask!(l, ["fetchProfile", name], |a| a.fetch_profile(name),
            Event::ProfileReceived { profile, .. } => if profile.partial { Err("parcial".into()) } else { Ok(()) },
            Event::ProfileError { message, .. } => Err(message.clone()));
    }
    for kind in ["posts", "reposts", "saved", "liked"] {
        ask!(l, ["fetchUserVideos", me.sec_uid, "0", kind], |a| a.fetch_user_videos(&me.sec_uid, "0", kind),
            Event::UserVideosReceived { items, .. } => { println!("     {kind}: {}", items.len()); Ok(()) }, Event::UserVideosError { message, .. } => Err(message.clone()));
    }
    for kind in ["following", "followers"] {
        ask!(l, ["fetchUserList", me.sec_uid, kind, "0"], |a| a.fetch_user_list(&me.sec_uid, kind, "0"),
            Event::UserListReceived { users, .. } => { println!("     {kind}: {}", users.len()); Ok(()) }, Event::UserListError { message, .. } => Err(message.clone()));
    }
    for kind in ["videos", "users", "item", "photo", "live"] {
        ask!(l, ["fetchSearch", "gatos", kind, 0, ""], |a| a.fetch_search("gatos", kind, 0, ""),
            Event::SearchReceived { results, .. } => { println!("     {kind}: {}", results.len()); Ok(()) }, Event::SearchError { message, .. } => Err(message.clone()));
        std::thread::sleep(Duration::from_secs(1));
    }
    ask!(l, ["fetchSuggestions", "gat"], |a| a.fetch_suggestions("gat"), Event::SuggestionsReceived { suggestions, .. } => { println!("     {}", suggestions.len()); Ok(()) });
    ask!(l, ["fetchSearchGuide", []], |a| a.fetch_search_guide(&[]), Event::SearchGuideReceived(w) => { println!("     {}", w.len()); Ok(()) });

    ask!(l, ["fetchWatchHistory", 1, "", ""], |a| a.fetch_watch_history(1, "", ""), Event::WatchHistoryReceived { items, error, .. } => { println!("     {} vistos", items.len()); done((), error) });
    ask!(l, ["fetchWatchHistory", 3, "", "de la"], |a| a.fetch_watch_history(3, "", "de la"), Event::WatchHistoryReceived { items, error, .. } => { println!("     {} con filtro", items.len()); done((), error) });
    ask!(l, ["fetchCommentHistory", 2, 0, false], |a| a.fetch_comment_history(2, 0, false), Event::CommentHistoryReceived { items, error, .. } => { println!("     {} míos", items.len()); done((), error) });
    ask!(l, ["fetchNoticeCount"], |a| a.fetch_notice_count(), Event::NoticeCountReceived(m) => { println!("     {} grupos", m.len()); Ok(()) });
    for group in [500, 661] {
        ask!(l, ["fetchNotifications", group, 0, 0, false, "prueba"], |a| a.fetch_notifications(group, 0, 0, false, "prueba"),
            Event::NotificationsReceived { items, .. } => { println!("     grupo {group}: {}", items.len()); Ok(()) }, Event::NotificationsError { message, .. } => Err(message.clone()));
    }
    ask!(l, ["fetchAccountSettings"], |a| a.fetch_account_settings(), Event::AccountSettingsReceived(s) => { println!("     {} de avisos, {} de privacidad", s.push.len(), s.privacy.len()); Ok(()) }, Event::AccountSettingsError(e) => Err(e.clone()));
    ask!(l, ["fetchScreenTime"], |a| a.fetch_screen_time(), Event::ScreenTimeReceived { days, error } => { println!("     {} días", days.len()); done((), error) });
    ask!(l, ["fetchWellbeing"], |a| a.fetch_wellbeing(), Event::WellbeingReceived(_) => Ok(()));
    ask!(l, ["fetchMutedWords"], |a| a.fetch_muted_words(), Event::MutedWordsReceived { error, .. } => done((), error));
    ask!(l, ["fetchBlocked", 0], |a| a.fetch_blocked(0), Event::BlockedReceived { error, .. } => done((), error));
    ask!(l, ["fetchMentionCandidates"], |a| a.fetch_mention_candidates(), Event::MentionCandidatesReceived(u) => { println!("     {}", u.len()); Ok(()) });

    if let Ok(file) = std::env::var("LK_VOLCADO") {
        let fake = json!({ "sessionid": "x", "msToken": "x", "tt_csrf_token": "x" });
        let case = json!([{ "name": "real", "calls": l.calls, "replies": *l.replies.lock(), "session": fake, "requests": false }]);
        std::fs::write(file, case.to_string()).unwrap();
    }
    assert!(l.failed.is_empty(), "{:#?}", l.failed);
}

#[test]
#[ignore = "usa la red y la cuenta"]
fn perfil() {
    let mut l = start();
    ask!(l, ["fetchNoticeCount"], |a| a.fetch_notice_count(), Event::NoticeCountReceived(_) => Ok(()));
    ask!(l, ["fetchProfile", "tiktok"], |a| a.fetch_profile("tiktok"),
        Event::ProfileReceived { profile, .. } => if profile.followers > 1_000_000 { Ok(()) } else { Err("sin cifras".into()) },
        Event::ProfileError { message, .. } => Err(message.clone()));
    assert!(l.failed.is_empty(), "{:?}", l.failed);
}

#[test]
#[ignore = "usa la red"]
fn codigo_qr() {
    let (tx, rx) = crossbeam_channel::unbounded();
    let dir = std::env::temp_dir().join("lk-api-qr");
    let api = Api::with(tx, Arc::new(|| ()), Config { session_dir: dir, prefs: Prefs::memory(), ..Default::default() });
    api.start_qr_login();
    let mut image = false;
    loop {
        match rx.recv_timeout(Duration::from_secs(40)).expect("sin respuesta") {
            Event::QrLoginQr { png, url } => {
                println!("{} bytes, enlace corto: {}", png.len(), url.starts_with("https://www.tiktok.com/t/"));
                image = image::load_from_memory(&png).is_ok();
            }
            Event::QrLoginStatus(s) => {
                assert_eq!((s.as_str(), image), ("new", true));
                break;
            }
            Event::LoginError(e) => panic!("{e}"),
            _ => {}
        }
    }
    api.cancel_qr_login();
}

#[cfg(windows)]
#[test]
#[ignore = "abre WebView2 y Edge, y usa la red"]
fn captcha_en_seco() {
    unsafe { std::env::set_var("LK_CAPTCHA_DRYRUN", "1") };
    let nowhere = std::env::temp_dir().join("lk-captcha-en-seco");
    let config = Config { session_dir: nowhere, prefs: Prefs::memory(), ..Default::default() };
    let api = Api::with(crossbeam_channel::unbounded().0, Arc::new(|| ()), config);
    let (tx, rx) = crossbeam_channel::unbounded();
    let captcha = Captcha::new(api, tx, Arc::new(|| ()));
    let wait = |want: fn(&CaptchaEvent) -> bool| loop {
        let e = rx.recv_timeout(Duration::from_secs(45)).expect("sin respuesta");
        if let CaptchaEvent::Failed(m) = &e {
            panic!("{m}");
        }
        if want(&e) {
            return;
        }
    };
    let closed = || assert!(lk_api::captcha_closed(Duration::from_secs(12)), "no se cerró del todo");
    captcha.request(r#"{"code":"10000","from":"","type":"verify","version":"","region":"sg","subtype":"slide","detail":"prueba"}"#);
    captcha.solve();
    wait(|e| *e == CaptchaEvent::Solved);
    assert!(!captcha.pending() && !captcha.busy());
    closed();

    unsafe { std::env::set_var("LK_CAPTCHA_DRYRUN_HOLD", "1") };
    captcha.request("{}");
    captcha.solve_embedded(400, 520, 1.25);
    wait(|e| *e == CaptchaEvent::FrameChanged);
    std::thread::sleep(Duration::from_secs(2));
    use lk_api::MouseAction::{Move, Press, Release};
    captcha.mouse(Move, 180.0, 250.0, false);
    captcha.mouse(Press, 200.0, 260.0, true);
    captcha.mouse(Release, 200.0, 260.0, false);
    std::thread::sleep(Duration::from_secs(2));
    let frame = captcha.frame().expect("sin imagen");
    let p = frame.get_pixel(frame.width() / 2, frame.height() / 2).0;
    println!("{}x{} {p:?}", frame.width(), frame.height());
    assert!(p[1] > 120 && p[0] < 60, "el clic no llegó: {p:?}");
    captcha.dismiss();
    assert!(!captcha.busy() && captcha.frame().is_none());
    closed();
}

#[test]
#[ignore = "usa la red y la cuenta"]
fn filtro_del_historial() {
    let mut l = start();
    let mut count = |word: &str| ask!(l, ["fetchWatchHistory", 1, "", word], |a| a.fetch_watch_history(1, "", word), Event::WatchHistoryReceived { items, error, .. } => done(items.len(), error));
    let (all, none) = (count(""), count("ñzxqv jkwq"));
    println!("     {all:?} sin filtro, {none:?} con él");
    assert!(all > Some(0) && none == Some(0));
}
