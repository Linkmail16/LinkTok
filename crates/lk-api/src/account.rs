use crate::Api;
use lk_model::User;
use lk_net::{Account, AccountEvent, BoxFuture, Result, Servers};
use serde_json::Value;
use std::collections::HashMap;
use std::path::Path;

impl Account for Api {
    fn has_session(&self) -> bool {
        Api::has_session(self)
    }

    fn me(&self) -> User {
        Api::me(self)
    }

    fn cookie_header(&self) -> String {
        self.web().cookie_header()
    }

    fn cookie(&self, name: &str) -> String {
        self.web().cookie(name)
    }

    fn device_id(&self) -> String {
        self.web().device_id().into()
    }

    fn verify_fp(&self) -> String {
        self.web().verify_fp().into()
    }

    fn user_agent(&self) -> String {
        lk_net::USER_AGENT.into()
    }

    fn web_query(&self, extra: &[(&str, String)]) -> String {
        self.web().web_query(extra)
    }

    fn ms_token(&self) -> String {
        self.web().ms_token()
    }

    fn region(&self) -> String {
        self.web().region()
    }

    fn servers(&self) -> Servers {
        self.web().servers()
    }

    fn servers_ready(&self) -> BoxFuture<'_, ()> {
        Box::pin(Api::servers_ready(self))
    }

    fn absorb_set_cookies(&self, lines: &[String]) {
        self.web().absorb_set_cookies(lines);
    }

    fn subscribe(&self, listener: Box<dyn Fn(AccountEvent) + Send + Sync>) {
        self.inner().listeners.lock().push(listener.into());
    }

    fn signed_json<'a>(
        &'a self,
        method: &'static str,
        url: &'a str,
        extra: &'a [(&'a str, String)],
        referer: &'a str,
    ) -> BoxFuture<'a, Result<Value>> {
        Box::pin(self.signed(method, url, extra, referer))
    }

    fn check_items<'a>(&'a self, ids: &'a [String]) -> BoxFuture<'a, Result<HashMap<String, bool>>> {
        Box::pin(async move { self.web().check_items(ids).await })
    }

    fn accept_message_request<'a>(&'a self, conv: &'a str, to_uid: &'a str) -> BoxFuture<'a, Result<()>> {
        Box::pin(async move { self.web().accept_message_request(conv, to_uid).await })
    }

    fn block_user<'a>(&'a self, uid: &'a str, block: bool) -> BoxFuture<'a, Result<()>> {
        Box::pin(async move { self.web().block_user(uid, block).await })
    }

    fn group_post<'a>(
        &'a self,
        path: &'a str,
        form: &'a [(&'a str, String)],
    ) -> BoxFuture<'a, std::result::Result<Value, (Value, String)>> {
        Box::pin(async move { self.web().group_post(path, form).await })
    }

    fn translate<'a>(&'a self, text: &'a str, to: &'a str) -> BoxFuture<'a, Result<String>> {
        Box::pin(async move { self.web().translate(text, to).await })
    }

    fn upload_image<'a>(&'a self, file: &'a Path, referer: &'a str) -> BoxFuture<'a, Result<String>> {
        Box::pin(async move { self.web().upload_image(file, referer).await })
    }
}
