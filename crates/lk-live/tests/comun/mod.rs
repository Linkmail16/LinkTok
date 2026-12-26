use lk_net::{Account, FileAccount, Request, USER_AGENT};
use std::sync::Arc;
use std::time::Duration;

pub fn visitor() -> Arc<dyn Account> {
    let file = std::env::temp_dir().join(format!("lk-visitante-{}.json", std::process::id()));
    std::fs::write(&file, r#"{"cookies":{}}"#).unwrap();
    let account = FileAccount::load(&file).unwrap();
    std::fs::remove_file(file).unwrap();
    let page = Request {
        method: "GET",
        url: "https://www.tiktok.com/live".into(),
        headers: vec![("User-Agent".into(), USER_AGENT.into()), ("Accept".into(), "text/html".into())],
        cookie: String::new(),
        body: Vec::new(),
        timeout: Duration::from_secs(30),
        progress: None,
    };
    let r = lk_net::rt().block_on(lk_net::send(page)).unwrap();
    account.absorb_set_cookies(&r.set_cookies);
    assert!(!account.has_session() && account.cookie("sessionid").is_empty());
    account
}
