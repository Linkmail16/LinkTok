pub mod archive;
pub mod download;
mod error;
pub mod http;
pub mod install;
pub mod manifest;
pub mod release;
pub mod system;
mod updater;
mod version;
#[cfg(windows)]
pub mod webview2;

pub use error::Error;
pub use install::{Boot, boot, started_ok};
pub use updater::{News, Options, State, Updater, Why};
pub use version::Version;

pub const REPO: &str = "Linkmail16/LinkTok";
pub const VERSION: &str = env!("CARGO_PKG_VERSION");

#[cfg(not(feature = "pruebas"))]
pub const KEYS: &[&str] = &[include_str!("../clave_publica.txt")];
#[cfg(feature = "pruebas")]
pub const KEYS: &[&str] = &["ea4a6c63e29c520abef5507b132ec5f9954776aebebe7b92421eea691446d22c"];

#[cfg(feature = "pruebas")]
pub fn test_var(name: &str) -> Option<String> {
    std::env::var(format!("LK_PRUEBAS_{name}")).ok().filter(|v| !v.is_empty())
}

#[cfg(not(feature = "pruebas"))]
#[inline(always)]
pub fn test_var(_: &str) -> Option<String> {
    None
}
