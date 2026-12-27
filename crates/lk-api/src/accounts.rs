use crate::cleanup;
use crate::http::owned;
use crate::json::Json;
use crate::session::{LOGOUT, empty_web, logout_headers};
use crate::{Api, Event};
use lk_lang::tr;
use lk_model::User;
use lk_net::WebSession;
use serde_json::{Value, json};
use std::path::PathBuf;
use std::sync::atomic::Ordering;

const LIST: &str = "accounts/list";
const FOLDER: &str = "cuentas";

#[derive(Clone, Debug, PartialEq)]
pub struct Saved {
    pub user: User,
    pub current: bool,
}

async fn blocking<T: Send + 'static>(f: impl FnOnce() -> T + Send + 'static) -> Option<T> {
    tokio::task::spawn_blocking(f).await.ok()
}

impl Api {
    pub(crate) fn parked_file(&self, uid: &str) -> Option<PathBuf> {
        let good = !uid.is_empty() && uid.len() < 32 && uid.bytes().all(|b| b.is_ascii_digit());
        good.then(|| self.inner().session_dir.join(FOLDER).join(format!("{uid}.sesion")))
    }

    pub fn uid(&self) -> String {
        if !self.has_session() {
            return String::new();
        }
        let me = self.state().me.uid.clone();
        [me, self.web().uid()].into_iter().find(|u| !u.is_empty()).unwrap_or_else(|| self.prefs().active())
    }

    fn known(&self) -> Vec<User> {
        let list = self.prefs().get(LIST).unwrap_or_default();
        let one = |v: &Value| User {
            uid: v.text("uid"),
            sec_uid: v.text("secUid"),
            username: v.text("username"),
            nickname: v.text("nickname"),
            avatar: v.text("avatar"),
            ..Default::default()
        };
        list.as_array().into_iter().flatten().map(one).collect()
    }

    fn keep_known(&self, list: &[User]) {
        let one =
            |u: &User| json!({ "uid": u.uid, "secUid": u.sec_uid, "username": u.username, "nickname": u.nickname, "avatar": u.avatar });
        self.prefs().put(LIST, list.iter().map(one).collect::<Vec<_>>().into());
    }

    pub(crate) fn remember_account(&self, me: &User) {
        if me.uid.is_empty() || me.username.is_empty() {
            return;
        }
        let mut list = self.known();
        match list.iter_mut().find(|u| u.uid == me.uid) {
            Some(u) => *u = User { avatar: if me.avatar.is_empty() { u.avatar.clone() } else { me.avatar.clone() }, ..me.clone() },
            None => list.push(me.clone()),
        }
        self.keep_known(&list);
    }

    pub(crate) fn drop_known(&self, uid: &str) {
        let list: Vec<User> = self.known().into_iter().filter(|u| u.uid != uid).collect();
        self.keep_known(&list);
        self.prefs().drop_parked(uid);
    }

    pub fn accounts(&self) -> Vec<Saved> {
        let now = self.uid();
        let ready = |u: &User| u.uid == now || self.parked_file(&u.uid).is_some_and(|f| f.exists());
        self.known().into_iter().filter(ready).map(|user| Saved { current: user.uid == now, user }).collect()
    }

    pub(crate) fn has_others(&self, uid: &str) -> bool {
        self.accounts().iter().any(|a| a.user.uid != uid)
    }

    pub fn switch_account(&self, uid: &str) {
        let (uid, api) = (uid.to_owned(), self.untied());
        lk_net::rt().spawn(async move {
            let _alone = api.inner().swapping.lock().await;
            let Some(file) = api.parked_file(&uid).filter(|_| api.uid() != uid) else { return };
            let from = file.clone();
            let web = blocking(move || WebSession::load(&from)).await.and_then(Result::ok).filter(|w| !w.cookie("sessionid").is_empty());
            let Some(web) = web else {
                return api.emit(Event::AccountError(tr!("No se pudo abrir esa cuenta. Inicia sesión en ella otra vez.").into()));
            };
            api.cancel_qr_login();
            if api.has_session() && !api.park().await {
                return api.emit(Event::AccountError(tr!("No se pudo guardar la cuenta abierta").into()));
            }
            let (main, data) = (api.session_file(), web.to_json(web.name()));
            if !blocking(move || lk_data::vault::save(&main, &data).is_ok()).await.unwrap_or(false) {
                return api.emit(Event::AccountError(tr!("No se pudo abrir esa cuenta. Inicia sesión en ella otra vez.").into()));
            }
            blocking(move || lk_data::vault::remove(&file)).await;
            if api.has_session() {
                api.leave();
            }
            let user = api.known().into_iter().find(|u| u.uid == uid).unwrap_or_else(|| User { uid, ..Default::default() });
            api.enter(web, user);
        });
    }

    pub fn add_account(&self) {
        let api = self.untied();
        lk_net::rt().spawn(async move {
            let _alone = api.inner().swapping.lock().await;
            if !api.has_session() {
                return;
            }
            if !api.park().await {
                return api.emit(Event::AccountError(tr!("No se pudo guardar la cuenta abierta").into()));
            }
            let main = api.session_file();
            blocking(move || lk_data::vault::remove(&main)).await;
            api.leave();
        });
    }

    pub fn remove_account(&self, uid: &str) {
        let (uid, api) = (uid.to_owned(), self.untied());
        lk_net::rt().spawn(async move {
            let _alone = api.inner().swapping.lock().await;
            let Some(file) = api.parked_file(&uid).filter(|_| api.uid() != uid) else { return };
            let from = file.clone();
            if let Some(Ok(web)) = blocking(move || WebSession::load(&from)).await
                && let Err(e) = api.send("GET", LOGOUT, owned(&logout_headers()), web.cookie_header(), String::new()).await
            {
                log::warn!("logout: {e}");
            }
            blocking(move || lk_data::vault::remove(&file)).await;
            api.drop_known(&uid);
            api.emit(Event::AccountForgotten(uid));
        });
    }

    async fn park(&self) -> bool {
        let Some(file) = self.parked_file(&self.uid()) else { return false };
        let data = self.web().to_json(&self.session_name());
        blocking(move || {
            let made = file.parent().is_some_and(|d| lk_data::make_dir(d).is_ok());
            made && lk_data::vault::save(&file, &data).is_ok()
        })
        .await
        .unwrap_or(false)
    }

    fn leave(&self) {
        self.inner().turn.fetch_add(1, Ordering::Relaxed);
        self.state().forget_session();
        *self.inner().tea.lock() = Default::default();
        self.use_web(empty_web());
        self.session_changed();
        self.emit(Event::LoggedOut);
    }

    fn enter(&self, web: WebSession, user: User) {
        self.take_prefs(&user.uid);
        cleanup::relogged(self.prefs());
        self.remember_servers(&web);
        let name = web.name().to_owned();
        self.use_web(web);
        self.set_me(&user);
        {
            let mut s = self.state();
            (s.session_name, s.has_session) = (name, true);
        }
        self.session_changed();
        self.emit(Event::LoginSuccess { user });
    }

    pub(crate) fn take_prefs(&self, uid: &str) {
        if self.prefs().adopt(uid) {
            self.state().read_counts(self.prefs());
        }
    }

    pub(crate) fn settle(&self, uid: &str) {
        self.take_prefs(uid);
        if let Some(file) = self.parked_file(uid).filter(|f| f.exists()) {
            _ = lk_data::vault::remove(&file);
        }
    }
}
