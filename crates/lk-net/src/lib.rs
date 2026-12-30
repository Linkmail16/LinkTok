use bytes::Bytes;
use lk_model::User;
use std::collections::HashMap;
use std::future::Future;
use std::pin::Pin;
use std::sync::Arc;
use std::time::Duration;

pub type BoxFuture<'a, T> = Pin<Box<dyn Future<Output = T> + Send + 'a>>;
pub type Result<T> = std::result::Result<T, String>;
pub type Progress = Arc<dyn Fn(u64, u64) + Send + Sync>;

pub const USER_AGENT: &str =
    "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/150.0.0.0 Safari/537.36";

mod chrome;
pub mod guard;
mod http;
mod link;
pub mod outside;
mod proxy;
pub mod servers;
pub mod sign;
pub mod spare;
pub mod web;
#[cfg(debug_assertions)]
#[doc(hidden)]
pub use http::allow_any_host;
pub use http::{download, redirect_of, rt, send, send_read, ws_connect};
pub use link::{on_recovery, online, pause};
pub use servers::Servers;
pub use web::{FileAccount, WebSession};

#[derive(Clone)]
pub struct Request {
    pub method: &'static str,
    pub url: String,
    pub headers: Vec<(String, String)>,
    pub cookie: String,
    pub body: Vec<u8>,
    pub timeout: Duration,
    pub progress: Option<Progress>,
}

#[derive(Clone, Default)]
pub struct Response {
    pub status: u16,
    pub body: Bytes,
    pub headers: Vec<(String, String)>,
    pub set_cookies: Vec<String>,
}

impl std::fmt::Debug for Response {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "Response(HTTP {}, {} bytes)", self.status, self.body.len())
    }
}

impl Response {
    pub fn header(&self, name: &str) -> &str {
        self.headers.iter().find(|(k, _)| k == name).map_or("", |(_, v)| v)
    }
}

pub struct Download {
    pub status: u16,
    pub headers: Vec<(String, String)>,
    pub chunks: tokio::sync::mpsc::Receiver<Result<Bytes>>,
}

pub enum WsMessage {
    Text(String),
    Binary(Bytes),
}

#[derive(Clone)]
pub struct WsSender(pub tokio::sync::mpsc::UnboundedSender<WsMessage>);
pub struct WsReceiver(pub tokio::sync::mpsc::Receiver<Result<WsMessage>>);

#[derive(Clone, Debug)]
pub enum AccountEvent {
    Me(User),
    Removed(String, bool),
    Forgotten(String),
    LoggedOut,
}

pub trait Account: Send + Sync {
    fn has_session(&self) -> bool;
    fn me(&self) -> User;
    fn cookie_header(&self) -> String;
    fn cookie(&self, name: &str) -> String;
    fn device_id(&self) -> String;
    fn verify_fp(&self) -> String;
    fn user_agent(&self) -> String;
    fn web_query(&self, extra: &[(&str, String)]) -> String;
    fn ms_token(&self) -> String;
    fn region(&self) -> String {
        lk_lang::place::region(&self.cookie(web::COUNTRY))
    }

    fn servers(&self) -> Servers {
        Servers::guess(&self.region(), &self.cookie(web::DATA_CENTER))
    }

    fn servers_ready(&self) -> BoxFuture<'_, ()> {
        Box::pin(async {})
    }

    fn absorb_set_cookies(&self, lines: &[String]);
    fn subscribe(&self, listener: Box<dyn Fn(AccountEvent) + Send + Sync>);

    fn signed_json<'a>(
        &'a self,
        method: &'static str,
        url: &'a str,
        extra: &'a [(&'a str, String)],
        referer: &'a str,
    ) -> BoxFuture<'a, Result<serde_json::Value>>;
    fn check_items<'a>(&'a self, ids: &'a [String]) -> BoxFuture<'a, Result<HashMap<String, bool>>>;
    fn accept_message_request<'a>(&'a self, conv: &'a str, to_uid: &'a str) -> BoxFuture<'a, Result<()>>;
    fn block_user<'a>(&'a self, uid: &'a str, block: bool) -> BoxFuture<'a, Result<()>>;
    fn group_post<'a>(
        &'a self,
        _path: &'a str,
        _form: &'a [(&'a str, String)],
    ) -> BoxFuture<'a, std::result::Result<serde_json::Value, (serde_json::Value, String)>> {
        Box::pin(async { Err((serde_json::Value::Null, lk_lang::tr!("No hay sesión cargada").into())) })
    }

    fn translate<'a>(&'a self, text: &'a str, to: &'a str) -> BoxFuture<'a, Result<String>>;
    fn upload_image<'a>(&'a self, file: &'a std::path::Path, referer: &'a str) -> BoxFuture<'a, Result<String>>;
}
