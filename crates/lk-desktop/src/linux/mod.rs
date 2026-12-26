pub mod clipboard;
pub mod instance;
pub mod libraries;
pub mod shell;
pub mod shortcut;
pub mod tray;
pub mod window;

pub mod memory {
    pub fn trim(_cold: bool) {
        #[cfg(target_env = "gnu")]
        unsafe {
            libc::malloc_trim(0);
        }
    }
}

use std::sync::OnceLock;
use zbus::blocking::Connection;

fn bus() -> Option<&'static Connection> {
    static BUS: OnceLock<Option<Connection>> = OnceLock::new();
    BUS.get_or_init(|| Connection::session().inspect_err(|e| log::info!("sin D-Bus: {e}")).ok()).as_ref()
}
