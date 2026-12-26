use std::fs::File;
use std::io::Read;
use std::os::fd::AsRawFd;
use std::os::unix::fs::OpenOptionsExt;
use std::os::unix::net::{UnixListener, UnixStream};
use std::path::PathBuf;

pub struct Instance {
    _lock: File,
    socket: PathBuf,
    listener: Option<UnixListener>,
}

pub fn claim() -> Option<Instance> {
    claim_as("linktok")
}

pub fn claim_as(name: &str) -> Option<Instance> {
    let dir =
        std::env::var_os("XDG_RUNTIME_DIR").map(PathBuf::from).filter(|d| d.is_dir()).unwrap_or_else(|| lk_data::data_dir().to_owned());
    let _ = lk_data::make_dir(&dir);
    let socket = dir.join(format!("{name}.sock"));
    let lock = File::options().write(true).create(true).truncate(false).mode(0o600).open(dir.join(format!("{name}.lock")));
    let lock = match lock {
        Ok(f) => f,
        Err(e) => {
            log::warn!("no se pudo comprobar si hay otra copia abierta: {e}");
            return Some(Instance { _lock: File::open("/dev/null").ok()?, socket: PathBuf::new(), listener: None });
        }
    };
    if unsafe { libc::flock(lock.as_raw_fd(), libc::LOCK_EX | libc::LOCK_NB) } != 0 {
        if let Err(e) = UnixStream::connect(&socket) {
            log::warn!("la otra copia no contesta: {e}");
        }
        return None;
    }
    let _ = std::fs::remove_file(&socket);
    let listener = UnixListener::bind(&socket).inspect_err(|e| log::warn!("instancia única: {e}")).ok();
    Some(Instance { _lock: lock, socket, listener })
}

impl Instance {
    pub fn listen(&self, show: impl Fn() + Send + 'static) {
        let Some(listener) = self.listener.as_ref().and_then(|l| l.try_clone().ok()) else { return };
        let _ = std::thread::Builder::new().name("instancia".into()).stack_size(128 << 10).spawn(move || {
            for mut other in listener.incoming().flatten() {
                let _ = other.set_read_timeout(Some(std::time::Duration::from_secs(1)));
                let _ = other.read(&mut [0; 1]);
                show();
            }
        });
    }
}

impl Drop for Instance {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(&self.socket);
    }
}

pub fn check_media_foundation() -> bool {
    true
}

pub use super::libraries::tell;

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn solo_una() {
        let name = format!("linktok-prueba-{}", std::process::id());
        let first = claim_as(&name).expect("la primera");
        let (tx, rx) = std::sync::mpsc::channel();
        first.listen(move || _ = tx.send(()));
        assert!(claim_as(&name).is_none());
        rx.recv_timeout(std::time::Duration::from_secs(2)).expect("que se muestre");
        drop(first);
    }
}
