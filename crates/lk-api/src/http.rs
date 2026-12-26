use crate::Api;
use crate::json::{self, Json};
use lk_net::{Response, Result};
use serde_json::Value;
use std::time::Duration;

pub(crate) const CLIENT_AB: &str = "77713254%2C70508271%2C72437276%2C73720540%2C75360573%2C75878361%2C76403724%2C76791307%2C77078063%2C77124832%2C77199800%2C77303361%2C77318904%2C77323780%2C77330052%2C77392823%2C77410701%2C77481512%2C77494093%2C77514875%2C77544855%2C77587131%2C77588971%2C77616945%2C77626767%2C77629762%2C77633031%2C77643189%2C77648629%2C77649868%2C77650215%2C77658682%2C77674413%2C77680401%2C77683058%2C77700716%2C77706382%2C77706754%2C77706812%2C77726719%2C77746134%2C77749939%2C77760340%2C77761440%2C77778838%2C77779605%2C77789264%2C77811921%2C77828921%2C70138197%2C70156809%2C70405643%2C71057832%2C71200802%2C71381811%2C71803300%2C72360691%2C72408100%2C72854054%2C72892778%2C73171280%2C73208420%2C73989921%2C74276218%2C74844724%2C75330961%2C77777816%2C77784175%2C77801825%2C77803160%2C77803245%2C77824188%2C77824926";
pub(crate) const HOME: &str = "https://www.tiktok.com/";
pub(crate) const SETTING: &str = "https://www.tiktok.com/setting";
pub(crate) const FORM: &str = "application/x-www-form-urlencoded";
pub(crate) const NO_SESSION: &str = lk_lang::key!("No hay sesión cargada");
pub(crate) const TIMEOUT: Duration = Duration::from_secs(30);

pub(crate) type Query<'a> = Vec<(&'a str, String)>;

macro_rules! query {
    ($($k:expr => $v:expr),* $(,)?) => { Vec::from([$(($k, $v.to_string())),*]) };
}
pub(crate) use query;

pub(crate) fn status_of(o: &Value, or: i32) -> i32 {
    o.int_or("statusCode", o.int_or("status_code", or))
}

pub(crate) fn message_or(o: &Value, or: impl FnOnce() -> String) -> String {
    let msg = o.text("status_msg");
    if msg.is_empty() { or() } else { msg }
}

pub(crate) fn split(r: Result<Value>) -> (Value, String) {
    r.map_or_else(|e| (Value::Null, e), |v| (v, String::new()))
}

pub(crate) fn split_list(r: Result<Value>) -> (Value, String) {
    let (o, error) = split(r);
    let status = status_of(&o, 0);
    if error.is_empty() && status != 0 {
        let error = message_or(&o, || format!("status_code={status}"));
        return (o, error);
    }
    (o, error)
}

pub(crate) fn error_of<T>(r: Result<T>) -> String {
    r.err().unwrap_or_default()
}

pub(crate) fn owned(headers: &[(&str, &str)]) -> Vec<(String, String)> {
    headers.iter().map(|(k, v)| (k.to_string(), v.to_string())).collect()
}

impl Api {
    pub(crate) async fn get_json(&self, path: &str, extra: &[(&str, String)], referer: &str) -> Result<Value> {
        let o = self.get_object(path, extra, referer).await?;
        if o.as_object().is_none_or(|m| m.is_empty()) { Err(lk_lang::tr!("Respuesta inválida de TikTok").into()) } else { Ok(o) }
    }

    pub(crate) async fn get_object(&self, path: &str, extra: &[(&str, String)], referer: &str) -> Result<Value> {
        Ok(json::object(&self.web().signed_get(path, extra, referer).await?))
    }

    pub(crate) async fn signed(&self, method: &'static str, path: &str, extra: &[(&str, String)], referer: &str) -> Result<Value> {
        self.web().signed_json(method, path, extra, referer).await
    }

    pub(crate) async fn sec_post(&self, path: &str, params: &[(&str, String)], referer: &str) -> std::result::Result<Value, (i32, String)> {
        self.web().sec_post(path, params, referer).await.map_err(|(o, e)| (o.int_or("status_code", -1), e))
    }

    pub(crate) async fn post_body(&self, path: &str, body: String, json: bool, headers: &[(&str, &str)]) -> Result<()> {
        let web = self.web();
        let kind = if json { "application/json; charset=UTF-8" } else { "application/x-www-form-urlencoded; charset=UTF-8" };
        let mut all: Query = headers.iter().map(|(k, v)| (*k, v.to_string())).collect();
        all.extend(query!["Content-Type" => kind, "tt-csrf-token" => web.cookie("tt_csrf_token")]);
        let r = web.request("POST", &web.signed_url(path, &[]), SETTING, &all, body.into()).await?;
        let o = json::object(&r.body);
        let status = o.int_or("status_code", o.int_or("statusCode", -1));
        if r.status == 200 && status == 0 {
            return Ok(());
        }
        Err(message_or(&o, || lk_lang::tr!("HTTP %1, código %2", r.status, status)))
    }

    pub(crate) async fn send(
        &self,
        method: &'static str,
        url: &str,
        headers: Vec<(String, String)>,
        cookie: String,
        body: String,
    ) -> Result<Response> {
        (self.inner().transport)(lk_net::Request {
            method,
            url: url.into(),
            headers,
            cookie,
            body: body.into(),
            timeout: TIMEOUT,
            progress: None,
        })
        .await
    }

    pub(crate) async fn send_page(&self, url: &str, headers: &[(&str, &str)]) -> Result<Response> {
        let web = self.web();
        let r = self.send("GET", url, owned(headers), web.cookie_header(), String::new()).await?;
        web.absorb_set_cookies(&r.set_cookies);
        Ok(r)
    }
}
