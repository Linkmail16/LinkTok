use crate::dev;
use crate::images::{self, Images};
use crossbeam_channel::{Receiver, Sender, unbounded};
use lk_api::{Api, Captcha, CaptchaEvent, Prefs, Storage, cleanup, legacy};
use lk_dm::Dm;
use lk_live::Live;
use lk_net::Account;
use std::path::PathBuf;
use std::sync::Arc;

#[derive(Clone, Debug)]
#[allow(clippy::large_enum_variant)]
pub enum Event {
    Api(lk_api::Event),
    Dm(lk_dm::Event),
    Live(lk_live::Event),
    Captcha(CaptchaEvent),
    Media(crate::player::MediaEvent),
    Shown(bool),
    Language,
    Link(crate::links::Target),
    Recovered,
    Tick,
    Test(String, serde_json::Value),
}

pub type Wake = Arc<dyn Fn() + Send + Sync>;

pub struct Clients {
    pub api: Api,
    pub captcha: Captcha,
    pub dm: Dm,
    pub live: Live,
    pub storage: Option<Storage>,
    pub services: Services,
    pub wake: Wake,
    online: bool,
    tx: Sender<Event>,
    rx: Receiver<Event>,
    api_rx: Receiver<lk_api::Event>,
    captcha_rx: Receiver<CaptchaEvent>,
    dm_rx: Receiver<lk_dm::Event>,
    live_rx: Receiver<lk_live::Event>,
}

struct Places {
    prefs: Prefs,
    data: PathBuf,
    dm: lk_dm::Dirs,
    online: bool,
}

pub(crate) fn prepare() {
    let (data, settings) = (lk_data::data_dir(), lk_data::settings());
    if let Err(e) = lk_data::make_dir(data) {
        log::warn!("no se pudo crear la carpeta de datos: {e}");
    }
    cleanup::finish(data, lk_data::cache_dir(), settings);
    if let Err(e) = lk_data::make_dir(lk_data::cache_dir()) {
        log::warn!("no se pudo crear la caché: {e}");
    }
    legacy::import_once(legacy::Source::find, data, settings);
}

fn borrowed() -> Option<legacy::Source> {
    let used = lk_data::settings().get("app/imported").is_some() || lk_data::data_dir().join(lk_data::SESSION_FILE).exists();
    legacy::Source::find().filter(|_| !used)
}

impl Clients {
    pub fn new(ctx: &egui::Context) -> Self {
        if !dev::hooks().testing {
            let prefs = Prefs::new();
            lk_lang::start(&prefs.text(crate::settings::LANGUAGE, "auto"));
            return Self::with(ctx, Places { prefs, data: lk_data::data_dir().into(), dm: Default::default(), online: true });
        }
        let temp = std::env::temp_dir().join("LinkTok-pruebas");
        let dirs = lk_dm::Dirs { data: temp.clone(), cache: temp.join("cache"), settings: false };
        let prefs = borrowed().map_or_else(Prefs::frozen, |s| Prefs::over(lk_data::Settings::memory(s.settings)));
        lk_lang::start(&prefs.text(crate::settings::LANGUAGE, "auto"));
        Self::with(ctx, Places { prefs, data: temp, dm: dirs, online: true })
    }

    pub fn offline(ctx: &egui::Context) -> Self {
        #[cfg(not(test))]
        lk_lang::start("auto");
        let temp = std::env::temp_dir().join("LinkTok-sin-red");
        let dirs = lk_dm::Dirs { data: temp.clone(), cache: temp.join("cache"), settings: false };
        Self::with(ctx, Places { prefs: Prefs::memory(), data: temp, dm: dirs, online: false })
    }

    fn with(ctx: &egui::Context, places: Places) -> Self {
        let ctx = ctx.clone();
        let wake: Wake = Arc::new(move || ctx.request_repaint_of(egui::ViewportId::ROOT));
        let (tx, rx) = unbounded();
        let (api_tx, api_rx) = unbounded();
        let (captcha_tx, captcha_rx) = unbounded();
        let (dm_tx, dm_rx) = unbounded();
        let (live_tx, live_rx) = unbounded();
        let mut config = lk_api::Config { session_dir: places.data.clone(), prefs: places.prefs, ..Default::default() };
        if !places.online {
            config.transport = Arc::new(|_| Box::pin(async { Err("sin red".into()) }));
        }
        let api = Api::with(api_tx, wake.clone(), config);
        let account: Arc<dyn Account> = Arc::new(api.clone());
        let _ = std::fs::create_dir_all(&places.data);
        let cache = places.dm.cache.clone();
        let dm = Dm::with_dirs(account.clone(), dm_tx, wake.clone(), places.dm);
        if places.online && !dm.open_store(&places.data.join("mensajes.db")) {
            log::warn!("no se pudo abrir mensajes.db: los mensajes se piden siempre a TikTok");
        }
        let live = Live::new(account, live_tx, wake.clone());
        live.set_cache(cache);
        live.set_anonymous(std::env::var_os("LK_LIVE_QUIET").is_some());
        let storage =
            places.online.then(|| Storage::open(&places.data.join("videos.db")).map_err(|e| log::warn!("videos.db: {e}")).ok()).flatten();
        if places.online {
            let (tx, wake) = (tx.clone(), wake.clone());
            let (prefs, wake_too) = (api.prefs().clone(), wake.clone());
            lk_net::guard::on_change(move |state| {
                if let (lk_net::guard::State::Open, (Some(last), Some(home))) = (state, lk_net::guard::countries()) {
                    prefs.set_countries(&last, &home);
                }
                wake_too();
                true
            });
            lk_net::on_recovery(move || {
                let sent = tx.send(Event::Recovered).is_ok();
                wake();
                sent
            });
        }
        Self {
            captcha: Captcha::new(api.clone(), captcha_tx, wake.clone()),
            services: Services { api: api.clone(), dm: dm.clone() },
            api,
            dm,
            live,
            storage,
            wake,
            online: places.online,
            tx,
            rx,
            api_rx,
            captcha_rx,
            dm_rx,
            live_rx,
        }
    }

    pub fn start(&self) {
        if !self.online {
            return;
        }
        self.watch_country();
        match std::env::var_os("LK_DEV_GUEST") {
            Some(file) => _ = self.api.load_session(&PathBuf::from(file)),
            None if dev::hooks().testing => {
                let real = borrowed().map_or_else(|| Some(lk_data::data_dir().join(lk_data::SESSION_FILE)), |s| s.session());
                _ = real.is_some_and(|f| self.api.load_session(&f));
            }
            None => _ = self.api.load_saved_session(),
        }
        log::info!("cuenta: {}", self.api.has_session());
        if let Some(s) = &self.storage {
            s.set_owner(&self.api.uid());
        }
        if self.api.has_session() {
            self.api.fetch_me();
        } else {
            lk_net::guard::disarm();
        }
    }

    pub(crate) fn watch_country(&self) {
        let prefs = self.api.prefs();
        if !self.online || !prefs.app().guard_country {
            return lk_net::guard::disarm();
        }
        let (last, home) = prefs.countries();
        lk_net::guard::arm(last, home);
    }

    pub(crate) fn forget_account(&self, uid: &str, others: bool, images: &Images) -> bool {
        let videos = self.storage.as_ref().is_none_or(|s| if others { s.clear_of(uid) } else { s.clear() });
        let images = images.forget();
        let messages = if others { self.dm.nothing_of(uid) } else { self.dm.nothing_stored() };
        self.api.confirm_wipe(videos && images && messages)
    }

    pub fn serve(&self, images: &Images) {
        let api = self.api.clone();
        images.set_cookies(Arc::new(move || api.cookie_header()));
        let dm = self.dm.clone();
        images.register(
            images::DM_PHOTO,
            Arc::new(move |name| {
                let dm = dm.clone();
                Box::pin(async move {
                    let (key, url) = name[images::DM_PHOTO.len()..].split_once('|').ok_or("dirección incompleta")?;
                    dm.photo(url, key).await
                })
            }),
        );
        let dm = self.dm.clone();
        images.register(
            images::DM_BUBBLE,
            Arc::new(move |name| {
                let dm = dm.clone();
                Box::pin(async move { dm.bubble_image(&name[images::DM_BUBBLE.len()..]).await })
            }),
        );
        images.register(
            images::WEB_IMAGE,
            Arc::new(|name| {
                Box::pin(async move { Ok(lk_net::outside::outside(&name[images::WEB_IMAGE.len()..], true, |_| true).await?.body.into()) })
            }),
        );
    }

    pub(crate) fn online(&self) -> bool {
        self.online
    }

    pub fn sender(&self) -> Sender<Event> {
        self.tx.clone()
    }

    pub(crate) fn poll(&self) -> Vec<Event> {
        let api = self.api_rx.try_iter().map(Event::Api);
        let others = self.captcha_rx.try_iter().map(Event::Captcha).chain(self.live_rx.try_iter().map(Event::Live));
        api.chain(self.dm_rx.try_iter().map(Event::Dm)).chain(others).chain(self.rx.try_iter()).collect()
    }
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Chat {
    pub id: String,
    pub name: String,
    pub username: String,
    pub avatar: String,
    pub group: bool,
    pub blocked: bool,
}

#[derive(Clone)]
pub struct Services {
    api: Api,
    dm: Dm,
}

impl Services {
    pub fn has_session(&self) -> bool {
        self.api.has_session()
    }

    pub fn set_follow(&self, uid: &str, sec_uid: &str, follow: bool) {
        self.api.set_follow(uid, sec_uid, follow);
    }

    pub fn ask_stories(&self, uid: &str) {
        self.api.ask_stories(uid);
    }

    pub fn fetch_suggestions(&self, text: &str) {
        self.api.fetch_suggestions(text);
    }

    pub fn fetch_search_guide(&self, history: &[String]) {
        self.api.fetch_search_guide(history);
    }

    pub fn chats(&self) -> Vec<Chat> {
        let list = self.dm.conversations().into_iter().filter(|c| c.is_group || c.name != "…");
        list.map(|c| Chat { id: c.id, name: c.name, username: c.username, avatar: c.avatar, group: c.is_group, blocked: c.blocked })
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::Path;
    use std::time::{Duration, Instant};

    const SECRETS: [&str; 3] = ["galleta-inventada", "mensaje-inventado", "busqueda-inventada"];

    fn files(dir: &Path) -> Vec<PathBuf> {
        let list = std::fs::read_dir(dir).into_iter().flatten().flatten().map(|e| e.path());
        list.flat_map(|p| if p.is_dir() { files(&p) } else { vec![p] }).collect()
    }

    fn readable(root: &Path) -> Vec<&'static str> {
        let all: Vec<u8> = files(root).iter().flat_map(|f| std::fs::read(f).unwrap_or_default()).collect();
        SECRETS.into_iter().filter(|s| all.windows(s.len()).any(|w| w == s.as_bytes())).collect()
    }

    #[test]
    fn al_cerrar_sesion_no_queda_nada() {
        let root = std::env::temp_dir().join(format!("lk-ui-salir-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let (data, cache) = (root.join("datos"), root.join("cache"));
        let settings = lk_data::Settings::open(&data.join("ajustes.json"));
        let prefs = Prefs::over(settings.clone());
        let session = lk_net::WebSession::from_json(format!(r#"{{"sessionid":"{}","multi_sids":"1001%3Ax"}}"#, SECRETS[0]).as_bytes());
        let how = lk_data::vault::save(&data.join(lk_data::SESSION_FILE), &session.to_json("ana")).unwrap();
        for f in [
            "datos/backgrounds/a.img",
            "datos/stickers/1.webp",
            "cache/dmmedia/a.img",
            "cache/clips/1.mp4",
            "cache/pasted/a.png",
            "cache/imagenes/a",
        ] {
            lk_data::write(&root.join(f), SECRETS[1].as_bytes()).unwrap();
        }
        prefs.add_search(SECRETS[2]);
        prefs.set("look/mode", "light");
        settings.set("accounts/list", serde_json::json!([{ "uid": "9", "username": "vieja" }]));

        let ctx = egui::Context::default();
        let dm = lk_dm::Dirs { data: data.clone(), cache: cache.clone(), settings: false };
        let mut c = Clients::with(&ctx, Places { prefs: prefs.clone(), data: data.clone(), dm, online: false });
        assert!(c.dm.open_store(&data.join("mensajes.db")));
        let mut store = lk_dm::store::MessageStore::default();
        assert!(store.open(&data.join("mensajes.db")));
        store.set_owner("1001");
        store.put("0:1:1001:2001", &[lk_dm::store::Row::new("1", 1, SECRETS[1].as_bytes())]);
        c.storage = Storage::open(&data.join("videos.db")).ok();
        c.storage.as_ref().unwrap().set_owner("1001");
        c.storage.as_ref().unwrap().dislike_video(SECRETS[1]);
        let images = Images::new(&ctx, Some(cache.join("imagenes")));
        assert!(c.api.load_saved_session() && c.api.session_protection().is_some() && !c.dm.nothing_stored());
        assert_eq!(readable(&root).contains(&SECRETS[0]), how == lk_data::vault::Protection::Permissions);

        c.api.logout();
        let end = Instant::now() + Duration::from_secs(20);
        while !c.poll().iter().any(|e| matches!(e, Event::Api(lk_api::Event::AccountRemoved(..)))) {
            assert!(Instant::now() < end, "no llegó el aviso");
            std::thread::sleep(Duration::from_millis(20));
        }
        assert!(c.forget_account("1001", false, &images));
        assert!(!c.api.has_session() && c.api.session_protection().is_none() && c.dm.nothing_stored());
        std::fs::remove_file(data.join("stickers/1.webp")).unwrap();
        assert_eq!(readable(&root), [""; 0], "{:?}", files(&root));
        assert_eq!(settings.all().keys().collect::<Vec<_>>(), ["app/logoutPending", "look/mode"]);
        assert_eq!(settings.get("app/logoutPending"), Some(0.into()));
        drop((c, store));
        std::fs::remove_dir_all(&root).unwrap();
    }
}
