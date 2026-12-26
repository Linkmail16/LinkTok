use crate::api::{enc, headers, signed_url};
use crate::{Core, Event, State};
use lk_lang::tr;
use lk_net::servers::is_ours;
use lk_net::{Request, Response, Servers, WsMessage};
use std::sync::Arc;
use std::time::Duration;
use tokio::time::{Instant, MissedTickBehavior, interval_at, sleep};

const HEARTBEAT: Duration = Duration::from_secs(10);
const VIEWERS_EVERY: Duration = Duration::from_secs(120);

type Params = Vec<(&'static str, String)>;

fn join(params: &[(&str, String)]) -> String {
    params.iter().map(|(k, v)| format!("{k}={v}")).collect::<Vec<_>>().join("&")
}

fn owned(list: &[(&'static str, &str)]) -> Params {
    list.iter().map(|&(k, v)| (k, v.to_owned())).collect()
}

fn browser_version(user_agent: &str) -> String {
    enc(user_agent.get(8..).unwrap_or_default())
}

pub fn im_query(user_agent: &str, room_id: &str, cursor: &str, internal_ext: &str, extra: Params) -> String {
    let mut p = owned(&[
        ("version_code", "180800"),
        ("device_platform", "web"),
        ("cookie_enabled", "true"),
        ("screen_width", "1920"),
        ("screen_height", "1080"),
        ("browser_language", lk_lang::browser()),
        ("browser_platform", "Win32"),
        ("browser_name", "Mozilla"),
        ("browser_version", &browser_version(user_agent)),
        ("browser_online", "true"),
        ("tz_name", &lk_lang::place::time_zone_in_url()),
        ("ws_direct", "1"),
        ("aid", "1988"),
        ("app_name", "tiktok_web"),
        ("live_id", "12"),
        ("version_code", "270000"),
        ("app_language", lk_lang::server()),
        ("client_enter", "1"),
        ("room_id", room_id),
        ("identity", "audience"),
        ("history_comment_count", "6"),
        ("fetch_rule", "1"),
        ("last_rtt", "-1"),
        ("cursor", &enc(cursor)),
        ("internal_ext", &enc(internal_ext)),
        ("sup_ws_ds_opt", "1"),
        ("resp_content_type", "protobuf"),
        ("did_rule", "3"),
        ("webcast_language", lk_lang::server()),
    ]);
    for (key, value) in extra {
        match p.iter_mut().find(|x| x.0 == key) {
            Some(x) => x.1 = value,
            None => p.insert(p.len() - 4, (key, value)),
        }
    }
    join(&p)
}

pub fn ws_query(user_agent: &str, room_id: &str) -> String {
    join(&owned(&[
        ("version_code", "180800"),
        ("device_platform", "web"),
        ("cookie_enabled", "true"),
        ("screen_width", "1920"),
        ("screen_height", "1080"),
        ("browser_language", lk_lang::browser()),
        ("browser_platform", "Win32"),
        ("browser_name", "Mozilla"),
        ("browser_version", &browser_version(user_agent)),
        ("browser_online", "true"),
        ("tz_name", &lk_lang::place::time_zone_in_url()),
        ("app_name", "tiktok_web"),
        ("sup_ws_ds_opt", "1"),
        ("update_version_code", "2.0.0"),
        ("compress", "gzip"),
        ("webcast_language", lk_lang::server()),
        ("ws_direct", "1"),
        ("aid", "1988"),
        ("live_id", "12"),
        ("version_code", "270000"),
        ("app_language", lk_lang::server()),
        ("client_enter", "1"),
        ("room_id", room_id),
        ("identity", "audience"),
        ("history_comment_count", "6"),
        ("last_rtt", "0"),
        ("heartbeat_duration", "10000"),
        ("resp_content_type", "protobuf"),
        ("did_rule", "3"),
    ]))
}

impl Core {
    pub(crate) async fn enter(self: Arc<Self>, generation: u64) {
        let Some(room_id) = self.with_room(generation, |s, _| s.room.id.clone()) else { return };
        let result = self.enter_info(&room_id).await;
        let core = self.clone();
        self.with_room(generation, move |s, out| match result {
            Err(message) => out.push(Event::RoomError { room_id, message }),
            Ok(info) => {
                if s.anchor_id.is_empty() {
                    s.anchor_id.clone_from(&info.owner.uid);
                }
                s.room.set_stats(info.viewers, info.likes, out);
                let ended = info.status == 4;
                out.push(Event::RoomInfo { room_id: room_id.clone(), room: Box::new(info) });
                if ended {
                    out.push(Event::RoomEnded { room_id });
                }
                core.start_viewers(s);
            }
        });
    }

    pub(crate) fn start_viewers(self: Arc<Self>, state: &mut State) {
        if std::mem::replace(&mut state.viewers_running, true) {
            return;
        }
        let generation = state.generation;
        state.tasks.push(lk_net::rt().spawn(async move {
            loop {
                self.viewers(generation).await;
                sleep(VIEWERS_EVERY).await;
            }
        }));
    }

    pub(crate) async fn run_ws(self: Arc<Self>, generation: u64) {
        loop {
            let reason = self.ws_session(generation).await.err().unwrap_or_default();
            log::debug!("chat del LIVE cerrado: {reason}");
            let core = self.clone();
            let failures = self.with_room(generation, move |s, out| {
                s.ws_ok = false;
                s.ws_failures += 1;
                if s.ws_failures == 3 && !s.room.chat_ready {
                    out.push(Event::RoomError { room_id: s.room.id.clone(), message: tr!("No se pudo conectar al chat").into() });
                }
                if s.ws_failures == 3 && !std::mem::replace(&mut s.polling, true) {
                    s.tasks.push(lk_net::rt().spawn(core.poll(generation)));
                }
                s.ws_failures
            });
            let Some(failures) = failures else { return };
            lk_net::pause(Duration::from_millis((1500 * u64::from(failures)).min(30_000))).await;
        }
    }

    async fn ws_session(&self, generation: u64) -> Result<(), String> {
        let gone = || String::from("ya es otra sala");
        let user_agent = self.account.user_agent();
        self.account.servers_ready().await;
        let servers = self.account.servers();
        let room = |s: &mut State, _: &mut Vec<Event>| (s.room.push_server.clone(), s.room.id.clone());
        let (mut server, room_id) = self.with_room(generation, room).ok_or_else(gone)?;
        if server.is_empty() && servers.webcast != Servers::guess("", "").webcast {
            if let Some(Ok(r)) = self.im_get("/webcast/im/fetch/", generation, vec![("last_rtt", "-1".into())]).await
                && r.status == 200
            {
                self.with_room(generation, |s, out| s.room.handle_im(&r.body, false, out));
            }
            server = self.with_room(generation, room).ok_or_else(gone)?.0;
        }
        let server = Some(server).filter(|s| is_ours(s, "wss")).unwrap_or_else(|| servers.webcast_ws());
        log::debug!("WebSocket del chat");
        let query = ws_query(&user_agent, &room_id);
        let gnarly = lk_net::sign::gnarly(&query, b"", &user_agent, &Default::default());
        let url = format!("{server}?{query}&X-Gnarly={}", enc(&gnarly));
        let list = headers(&[
            ("User-Agent", &user_agent),
            ("Origin", "https://www.tiktok.com"),
            ("Accept-Language", lk_lang::accept_language()),
            ("Cache-Control", "no-cache"),
            ("Pragma", "no-cache"),
        ]);
        let (tx, mut rx) = lk_net::ws_connect(&url, &list, &self.cookies()).await?;
        let send = |data: Vec<u8>| tx.0.send(WsMessage::Binary(data.into())).map_err(|_| String::from("cerrado"));
        let (enter, heartbeat) = self.with_room(generation, |s, _| (s.room.enter_frame(), s.room.heartbeat_frame())).ok_or_else(gone)?;
        send(enter)?;
        send(heartbeat.clone())?;
        let mut beat = interval_at(Instant::now() + HEARTBEAT, HEARTBEAT);
        beat.set_missed_tick_behavior(MissedTickBehavior::Delay);
        loop {
            tokio::select! {
                _ = beat.tick() => send(heartbeat.clone())?,
                message = rx.0.recv() => {
                    let Some(message) = message else { return Ok(()) };
                    let WsMessage::Binary(data) = message? else { continue };
                    let ack = self.with_room(generation, |s, out| {
                        let (useful, ack) = s.room.on_frame(&data, out);
                        if useful && !s.ws_ok {
                            s.ws_ok = true;
                            s.ws_failures = 0;
                        }
                        ack
                    }).ok_or_else(gone)?;
                    if let Some(ack) = ack {
                        send(ack)?;
                    }
                }
            }
        }
    }

    async fn im_get(&self, path: &str, generation: u64, extra: Params) -> Option<Result<Response, String>> {
        let user_agent = self.account.user_agent();
        let query = self.with_room(generation, |s, _| im_query(&user_agent, &s.room.id, &s.room.cursor, &s.room.internal_ext, extra))?;
        let base = format!("{}{path}?{query}&msToken={}", self.server(None), self.account.ms_token());
        let request = Request {
            method: "GET",
            url: signed_url(&base, &user_agent, b""),
            headers: headers(&[
                ("User-Agent", &user_agent),
                ("Accept", "*/*"),
                ("Origin", "https://www.tiktok.com"),
                ("Referer", "https://www.tiktok.com/"),
                ("Sec-Fetch-Site", "same-site"),
                ("Sec-Fetch-Mode", "cors"),
                ("Sec-Fetch-Dest", "empty"),
                ("Content-Type", "application/protobuffer"),
            ]),
            cookie: self.cookies(),
            body: Vec::new(),
            timeout: Duration::from_secs(30),
            progress: None,
        };
        let r = lk_net::send(request).await;
        if let (Ok(r), false) = (&r, self.is_anonymous()) {
            self.absorb(r);
        }
        Some(r)
    }

    async fn poll(self: Arc<Self>, generation: u64) {
        let mut rtt = "-1";
        loop {
            let stop = self.with_room(generation, |s, _| {
                s.polling = !s.ws_ok;
                s.ws_ok
            });
            if stop != Some(false) {
                return;
            }
            let Some(r) = self.im_get("/webcast/im/fetch/", generation, vec![("last_rtt", rtt.into())]).await else { return };
            rtt = "0";
            let wait = self.with_room(generation, |s, out| {
                if s.ws_ok {
                    s.polling = false;
                    return None;
                }
                match r {
                    Ok(r) if r.status == 200 && !r.body.is_empty() => {
                        s.room.handle_im(&r.body, false, out);
                        s.room.set_chat_ready(true, out);
                        Some(s.room.fetch_interval.clamp(1000, 10_000))
                    }
                    _ => Some(5000),
                }
            });
            let Some(Some(wait)) = wait else { return };
            sleep(Duration::from_millis(wait)).await;
        }
    }

    pub(crate) async fn history(&self, generation: u64) {
        let Some(cursor) = self.with_room(generation, |s, _| s.room.history_cursor.clone()) else { return };
        let extra = vec![("history_comment_count", "20".into()), ("history_comment_cursor", enc(&cursor)), ("last_rtt", "0".into())];
        let Some(r) = self.im_get("/webcast/im/fetch/history/", generation, extra).await else { return };
        self.with_room(generation, |s, out| match r {
            Ok(r) if r.status == 200 => s.room.handle_im(&r.body, true, out),
            _ => out.push(Event::HistoryDone { room_id: s.room.id.clone(), has_more: true }),
        });
    }
}
