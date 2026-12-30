use crate::cleanup::{self, Pending};
use crate::http::{FORM, HOME, query};
use crate::json::{self, Json, enc};
use crate::{Api, Event, State, env_set, now_ms};
use lk_data::vault::Protection;
use lk_lang::tr;
use lk_model::User;
use lk_net::{AccountEvent, Servers, WebSession};
use rand::Rng;
use serde_json::Value;
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

const ACCOUNT_INFO: &str = "https://www.tiktok.com/passport/web/account/info/?aid=1459&app_name=tiktok_web";
static TTWID_CHECKED: AtomicBool = AtomicBool::new(false);
const SERVERS: &str = "account/servers";
const BEAT: Duration = Duration::from_secs(10 * 60);

pub(crate) type CookieMap = BTreeMap<String, String>;

async fn who(web: &WebSession) -> Value {
    web.get(ACCOUNT_INFO, HOME).await.map(|b| json::object(&b)).unwrap_or_default()
}

pub(crate) const LOGOUT: &str = "https://www.tiktok.com/logout?redirect_url=https%3A%2F%2Fwww.tiktok.com%2F";
pub(crate) fn logout_headers() -> [(&'static str, &'static str); 7] {
    [
        ("User-Agent", lk_net::USER_AGENT),
        ("Accept", "text/html,application/xhtml+xml,application/xml;q=0.9,*/*;q=0.8"),
        ("Accept-Language", lk_lang::accept_language()),
        ("Referer", HOME),
        ("Sec-Fetch-Dest", "empty"),
        ("Sec-Fetch-Mode", "cors"),
        ("Sec-Fetch-Site", "same-origin"),
    ]
}

pub(crate) fn empty_web() -> WebSession {
    WebSession::new(&CookieMap::new(), "", "", "")
}

impl State {
    pub(crate) fn forget_session(&mut self) {
        self.session_name.clear();
        self.me = User::default();
        self.me_turn += 1;
        self.has_session = false;
        self.list_cursors.clear();
        self.stories = Default::default();
        self.video_search.clear();
        self.posts_blocked = 0;
    }
}

impl Api {
    pub fn has_session(&self) -> bool {
        self.state().has_session
    }

    pub fn session_name(&self) -> String {
        self.state().session_name.clone()
    }

    pub fn me(&self) -> User {
        self.state().me.clone()
    }

    pub fn cookies(&self) -> Vec<(String, String)> {
        self.web().cookies()
    }

    pub(crate) fn use_web(&self, web: WebSession) {
        web.set_transport(self.inner().transport.clone());
        let weak = self.weak();
        web.on_response(move |r| {
            let Some(api) = Api::upgrade(&weak) else { return };
            let captcha = lk_net::web::captcha(r);
            if !captcha.is_empty() {
                api.emit(Event::CaptchaRequired(captcha.into()));
            }
            let expired =
                [r#""status_code":8,"#, r#""statusCode":8,"#].iter().any(|n| memchr::memmem::find(&r.body, n.as_bytes()).is_some());
            if r.status == 200 && r.body.starts_with(b"{") && expired {
                api.check_session_alive();
            }
        });
        *self.inner().web.write() = Arc::new(web);
    }

    pub(crate) fn remember_servers(&self, web: &WebSession) {
        let saved = json::object(self.prefs().text(SERVERS, "").as_bytes());
        if saved.text("uid") == web.uid()
            && let Some(servers) = Servers::from_json(&saved, &web.guessed_servers())
        {
            web.set_servers(servers, saved.num("at"));
        }
    }

    pub(crate) async fn servers_ready(&self) {
        let weak = self.weak();
        let save = move |session: &Arc<WebSession>| {
            let Some(api) = Api::upgrade(&weak).filter(|a| a.has_session() && a.is_current(session)) else { return };
            let mut all = session.servers().to_json();
            all["uid"] = session.uid().into();
            all["at"] = session.servers_at().unwrap_or(0).into();
            api.prefs().set(SERVERS, json::compact(&all));
        };
        self.web().servers_ready(save).await;
    }

    pub(crate) fn set_me(&self, me: &User) {
        self.web().set_uid(&me.uid);
        self.state().me = me.clone();
    }

    pub fn load_session(&self, path: &Path) -> bool {
        let Ok(web) = WebSession::load(path) else { return false };
        let has_session = web.has_session();
        let stem = || path.file_stem().unwrap_or_default().to_string_lossy().into_owned();
        let name = Some(web.name()).filter(|n| !n.is_empty()).map_or_else(stem, Into::into);
        self.remember_servers(&web);
        self.use_web(web);
        {
            let mut s = self.state();
            s.session_name = name;
            s.has_session = has_session;
        }
        self.session_changed();
        true
    }

    fn is_current(&self, web: &Arc<WebSession>) -> bool {
        Arc::ptr_eq(&self.web(), web)
    }

    pub(crate) fn session_file(&self) -> PathBuf {
        self.inner().session_dir.join(lk_data::SESSION_FILE)
    }

    pub fn load_saved_session(&self) -> bool {
        if self.load_session(&self.session_file()) && self.has_session() {
            self.settle(&self.uid());
            self.run(|api| async move { api.keep_page_cookie(api.web()).await });
            return true;
        }
        self.state().has_session = false;
        self.session_changed();
        false
    }

    pub fn session_protection(&self) -> Option<&'static str> {
        Some(match lk_data::vault::protection(&self.session_file())? {
            Protection::Dpapi => tr!("La sesión se guarda cifrada: solo la puede abrir tu usuario de Windows en este equipo"),
            Protection::Keyring => tr!("La sesión se guarda cifrada, con la clave en el llavero del sistema"),
            Protection::Permissions => {
                tr!(
                    "La sesión se guarda sin cifrar, en un archivo que solo tu usuario puede leer: este sistema no tiene un llavero disponible"
                )
            }
        })
    }

    async fn save_session(&self, name: &str) {
        self.state().session_name = name.into();
        let (file, data) = (self.session_file(), self.web().to_json(name));
        let saved = tokio::task::spawn_blocking(move || lk_data::vault::save(&file, &data)).await;
        if !matches!(saved, Ok(Ok(_))) {
            log::warn!("no se pudo guardar la sesión: habrá que iniciarla otra vez");
        }
    }

    async fn keep_page_cookie(&self, web: Arc<WebSession>) {
        if web.has_page_cookie() {
            return;
        }
        web.page_cookie().await;
        if web.has_page_cookie() && self.has_session() && self.is_current(&web) {
            let name = self.state().session_name.clone();
            self.save_session(&name).await;
        }
    }

    pub(crate) fn session_changed(&self) {
        let (alive, turn) = {
            let mut s = self.state();
            s.session_expired = false;
            s.beat_turn += 1;
            (s.has_session, s.beat_turn)
        };
        if alive {
            self.run(|api| async move { api.servers_ready().await });
            let weak = self.weak();
            lk_net::rt().spawn(async move {
                let mut wait = Duration::from_secs(4);
                loop {
                    tokio::time::sleep(wait).await;
                    let Some(api) = Api::upgrade(&weak).filter(|a| a.state().beat_turn == turn) else { return };
                    api.check_session_alive();
                    wait = BEAT;
                }
            });
        }
        self.emit(Event::HasSessionChanged);
    }

    pub(crate) async fn finish_login(&self, cookies: CookieMap, device_id: String, verify_fp: String, pasted: bool) {
        let web = WebSession::new(&cookies, &device_id, &verify_fp, "");
        if let Some(token) = cookies.get("msToken") {
            web.set_cookie("msToken", token);
        }
        let mut known = None;
        if pasted {
            web.set_transport(self.inner().transport.clone());
            let info = who(&web).await;
            if info.str_or("message", "") == "error" && info.at("data").str_or("name", "") == "session_expired" {
                return self.emit(Event::LoginError(tr!("Tu sesión caducó. Vuelve a iniciar sesión.").into()));
            }
            known = Some(info);
        }
        self.use_web(web);
        self.state().has_session = true;
        self.session_changed();
        let web = self.web();
        let info = match known {
            Some(info) => info,
            None => who(&web).await,
        };
        if !self.is_current(&web) {
            return;
        }
        let data = info.at("data");
        let mut user = User::default();
        self.settle(&Some(data.text("user_id_str")).filter(|u| !u.is_empty()).unwrap_or_else(|| web.uid()));
        let name = if data.str_or("username", "").is_empty() {
            String::new()
        } else {
            user = self.account_from_passport(data);
            self.set_me(&user);
            self.remember_account(&user);
            user.username.clone()
        };
        cleanup::relogged(self.prefs());
        self.save_session(&name).await;
        self.emit(Event::LoginSuccess { user });
        self.keep_page_cookie(web).await;
    }

    pub fn import_browser_session(&self, text: &str) -> Result<(), String> {
        let Some(mut ck) = crate::pasted::read(text) else {
            return Err(tr!(
                "No encontré la cookie sessionid: inicia sesión en tiktok.com en el navegador y vuelve a exportar las cookies"
            )
            .into());
        };
        let cached = json::object(json::dec(ck.get("__tea_cache_tokens_1988").map_or("", String::as_str)).as_bytes());
        let mut device = cached.text("user_unique_id");
        if device.is_empty() {
            device = rand::rng().random_range(7_000_000_000_000_000_000u64..7_999_999_999_999_999_999).to_string();
        }
        let fp = ck.get("s_v_web_id").filter(|v| !v.is_empty()).cloned().unwrap_or_else(|| self.web().verify_fp().into());
        for skip in [
            "_ga",
            "_ga_GR6VLNH8D4",
            "__tea_cache_tokens_1988",
            "perf_feed_cache",
            "last_visited_page",
            "g_state",
            "tiktok_webapp_theme",
            "tiktok_webapp_theme_source",
            "delay_guest_mode_vid",
        ] {
            ck.remove(skip);
        }
        self.cancel_qr_login();
        self.run(|api| async move { api.finish_login(ck, device, fp, true).await });
        Ok(())
    }

    pub fn check_session_alive(&self) {
        {
            let mut s = self.state();
            if !s.has_session || s.session_expired || s.beat_pending || env_set("LK_DEV_GUEST") {
                return;
            }
            if (0..20_000).contains(&(now_ms() - s.last_beat)) {
                return;
            }
            s.last_beat = now_ms();
            s.beat_pending = true;
        }
        self.run(|api| async move {
            let extra = query!["aid" => "1459", "from_page" => "fyp", "referer" => enc(HOME)];
            let web = api.web();
            let url = format!("https://www.tiktok.com/passport/token/beat/web?{}", web.web_query(&extra));
            let r = web.request("GET", &url, HOME, &[], Vec::new()).await.unwrap_or_default();
            let o = json::object(&r.body);
            let d = o.at("data");
            let name = d.str_or("name", d.str_or("error_name", ""));
            {
                let mut s = api.state();
                s.beat_pending = false;
                let dead = api.is_current(&web) && o.str_or("message", "") == "error" && (name == "session_expired" || d.int("error_code") == 401);
                if !s.has_session || s.session_expired || r.status != 200 || !dead {
                    return;
                }
                s.session_expired = true;
                s.beat_turn += 1;
            }
            let risk = d.str_or("session_expired_description", "");
            log::warn!("sesión cerrada por TikTok: {name} | {risk}");
            let (title, message) = if risk.to_lowercase().contains("at risk") {
                (
                    tr!("Estado de la cuenta"),
                    tr!(
                        "Es posible que tu cuenta esté en peligro. Ponte en contacto con el servicio de asistencia o inicia sesión y cambia tu contraseña para proteger tu cuenta."
                    ),
                )
            } else {
                (tr!("Sesión caducada"), if risk.is_empty() { tr!("Tu sesión caducó. Vuelve a iniciar sesión.") } else { risk })
            };
            api.emit(Event::SessionExpired { title: title.into(), message: message.into() });
        });
    }

    pub fn drop_expired_session(&self) {
        self.state().forget_session();
        self.use_web(empty_web());
        self.session_changed();
        self.emit(Event::LoggedOut);
    }

    pub fn logout(&self) {
        if !self.has_session() {
            return self.finish_logout();
        }
        self.run(|api| async move {
            let web = api.web();
            if let Err(e) = api.send_page(LOGOUT, &logout_headers()).await {
                log::warn!("logout: {e}");
            }
            if api.is_current(&web) {
                api.finish_logout();
            }
        });
    }

    fn finish_logout(&self) {
        let uid = self.uid();
        let others = self.has_others(&uid);
        if others {
            cleanup::mark_one(self.prefs(), &uid)
        } else {
            cleanup::mark(self.prefs(), Pending::All)
        }
        if let Err(e) = lk_data::vault::remove(&self.session_file()) {
            log::warn!("no se pudo borrar la sesión: {e}");
        }
        {
            let mut s = self.state();
            s.forget_session();
            (s.vv_count, s.vv_count_fyp, s.last_live_watch) = (0, 0, 0);
        }
        self.use_web(empty_web());
        self.prefs().forget_account();
        if others {
            self.drop_known(&uid)
        } else {
            self.prefs().forget_all_accounts()
        }
        self.emit(Event::AccountRemoved(uid, others));
        self.session_changed();
        self.emit(Event::LoggedOut);
    }

    pub fn confirm_wipe(&self, others_clean: bool) -> bool {
        let clean = others_clean && !self.session_file().exists();
        if clean {
            cleanup::mark(self.prefs(), Pending::Nothing);
        } else {
            log::warn!("quedaron datos de la cuenta: se borran al volver a abrir la app");
        }
        clean
    }

    fn account_from_passport(&self, data: &Value) -> User {
        let uid = data.text("user_id_str");
        let key = format!("account/{uid}");
        let nick = self.prefs().map_field(&key, "nickname");
        User {
            sec_uid: data.text("sec_user_id"),
            username: data.text("username"),
            nickname: if nick.is_empty() { data.text("screen_name") } else { nick },
            avatar: self.prefs().map_field(&key, "avatar"),
            uid,
            ..Default::default()
        }
    }

    pub fn fetch_me(&self) {
        let turn = {
            let mut s = self.state();
            s.me_turn += 1;
            s.me_turn
        };
        let weak = self.weak();
        lk_net::rt().spawn(async move {
            let mut wait = Duration::from_secs(3);
            loop {
                let Some(api) = Api::upgrade(&weak) else { return };
                let got = api.web().get(ACCOUNT_INFO, HOME).await;
                if api.state().me_turn != turn {
                    return;
                }
                match got {
                    Ok(body) => return api.me_received(&json::object(&body)).await,
                    Err(e) => {
                        if wait == Duration::from_secs(3) {
                            api.emit(Event::MeError(e));
                        }
                    }
                }
                drop(api);
                lk_net::pause(wait).await;
                wait = (wait * 2).min(Duration::from_secs(60));
            }
        });
    }

    async fn me_received(self, obj: &Value) {
        let (data, message) = (obj.at("data"), obj.str_or("message", ""));
        if message != "success" || data.str_or("username", "").is_empty() {
            if !env_set("LK_DEV_GUEST") && message == "error" && data.str_or("name", "") == "session_expired" {
                self.state().has_session = false;
                self.session_changed();
                self.tell(&AccountEvent::LoggedOut);
                return self.emit(Event::MeError(tr!("Tu sesión de TikTok se cerró; vuelve a iniciar sesión").into()));
            }
            return self.emit(Event::MeError(tr!("No hay una sesión iniciada").into()));
        }
        let me = self.account_from_passport(data);
        self.settle(&me.uid);
        self.set_me(&me);
        self.remember_account(&me);
        let first = !TTWID_CHECKED.swap(true, Ordering::Relaxed);
        self.emit(Event::MeReceived(me.clone()));
        let old_avatar = data.text("avatar_url");
        self.run(|api| async move { api.refresh_me(&me, &old_avatar).await });
        if first {
            self.check_ttwid().await;
        }
    }

    async fn check_ttwid(&self) {
        let body = r#"{"aid":1988,"service":"www.tiktok.com","union":false,"unionHost":"","needFid":false,"fid":"","migrate_priority":0}"#;
        let headers = query!["Content-Type" => FORM, "Accept" => "application/json, text/plain, */*"];
        if let Err(e) = self.web().request("POST", "https://www.tiktok.com/ttwid/check/", HOME, &headers, body.into()).await {
            log::warn!("ttwid/check: {e}");
        }
    }
}
