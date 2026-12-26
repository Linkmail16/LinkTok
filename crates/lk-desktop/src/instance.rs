use crate::wide;
use lk_lang::tr;
use std::fs::OpenOptions;
use std::io::{Read, Write};
use std::os::windows::io::{FromRawHandle, OwnedHandle};
use std::time::{Duration, Instant};
use windows::Win32::Foundation::{ERROR_ALREADY_EXISTS, ERROR_PIPE_CONNECTED, GetLastError};
use windows::Win32::Storage::FileSystem::PIPE_ACCESS_DUPLEX;
use windows::Win32::System::LibraryLoader::{LOAD_LIBRARY_SEARCH_SYSTEM32, LoadLibraryExW};
use windows::Win32::System::Pipes::*;
use windows::Win32::System::RemoteDesktop::ProcessIdToSessionId;
use windows::Win32::System::Threading::{CreateMutexW, GetCurrentProcessId};
use windows::Win32::UI::WindowsAndMessaging::{
    ASFW_ANY, AllowSetForegroundWindow, MB_ICONERROR, MB_ICONWARNING, MB_OK, MB_SETFOREGROUND, MESSAGEBOX_STYLE, MessageBoxW,
};
use windows::core::{PCWSTR, w};

const NAME: &str = "LinkTok.SingleInstance";

pub struct Instance {
    name: String,
    _mutex: OwnedHandle,
}

pub fn claim() -> Option<Instance> {
    claim_as(NAME)
}

pub fn claim_as(name: &str) -> Option<Instance> {
    let mutex = wide(&format!("Local\\{name}"));
    let (handle, exists) = unsafe {
        let handle = CreateMutexW(None, false, PCWSTR(mutex.as_ptr()));
        (handle, GetLastError() == ERROR_ALREADY_EXISTS)
    };
    match handle {
        Ok(handle) if !exists => Some(Instance { name: name.into(), _mutex: unsafe { OwnedHandle::from_raw_handle(handle.0) } }),
        Ok(handle) => {
            drop(unsafe { OwnedHandle::from_raw_handle(handle.0) });
            ask_to_show(name);
            None
        }
        Err(e) => {
            log::warn!("instancia única: {e}");
            ask_to_show(name);
            None
        }
    }
}

fn pipe_path(name: &str) -> String {
    let mut session = 0;
    let _ = unsafe { ProcessIdToSessionId(GetCurrentProcessId(), &mut session) };
    format!(r"\\.\pipe\{name}.{session}")
}

fn ask_to_show(name: &str) {
    let _ = unsafe { AllowSetForegroundWindow(ASFW_ANY) };
    let limit = Instant::now() + Duration::from_millis(1500);
    loop {
        match OpenOptions::new().read(true).write(true).open(pipe_path(name)) {
            Ok(mut pipe) => {
                let _ = pipe.write_all(b"show");
                let (tx, rx) = std::sync::mpsc::channel();
                std::thread::spawn(move || tx.send(pipe.read(&mut [0; 1]).is_ok()));
                let _ = rx.recv_timeout(Duration::from_millis(1000));
                return;
            }
            Err(_) if Instant::now() < limit => std::thread::sleep(Duration::from_millis(50)),
            Err(e) => return log::warn!("no se pudo avisar a la otra ventana: {e}"),
        }
    }
}

impl Instance {
    pub fn listen(&self, show: impl Fn() + Send + 'static) {
        let path = wide(&pipe_path(&self.name));
        std::thread::spawn(move || {
            loop {
                let mode = PIPE_TYPE_BYTE | PIPE_READMODE_BYTE | PIPE_WAIT | PIPE_REJECT_REMOTE_CLIENTS;
                let handle =
                    unsafe { CreateNamedPipeW(PCWSTR(path.as_ptr()), PIPE_ACCESS_DUPLEX, mode, PIPE_UNLIMITED_INSTANCES, 64, 64, 0, None) };
                if handle.is_invalid() {
                    return log::warn!("instancia única: {}", windows::core::Error::from_thread());
                }
                let mut pipe = unsafe { std::fs::File::from_raw_handle(handle.0) };
                let connected = match unsafe { ConnectNamedPipe(handle, None) } {
                    Ok(()) => true,
                    Err(e) => e.code() == ERROR_PIPE_CONNECTED.to_hresult(),
                };
                if connected {
                    let _ = pipe.read(&mut [0; 16]);
                    show();
                }
            }
        });
    }
}

pub fn check_media_foundation() -> bool {
    if unsafe { LoadLibraryExW(w!("mfplat.dll"), None, LOAD_LIBRARY_SEARCH_SYSTEM32) }.is_ok() {
        return true;
    }
    message(
        MB_ICONWARNING,
        tr!(
            "Esta edición de Windows (N o KN) no incluye los componentes multimedia, así que los videos y los LIVE no se van a reproducir.\n\nPara \
         arreglarlo, instala el \"Paquete de características multimedia\" (Media Feature Pack):\nConfiguración > Aplicaciones > Características \
         opcionales > Agregar una característica.\n\nDespués reinicia la PC y vuelve a abrir LinkTok."
        ),
    );
    false
}

fn message(icon: MESSAGEBOX_STYLE, text: &str) {
    let text = wide(text);
    unsafe { MessageBoxW(None, PCWSTR(text.as_ptr()), w!("LinkTok"), icon | MB_OK | MB_SETFOREGROUND) };
}

pub fn tell(text: &str) {
    message(MB_ICONERROR, text);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn second_copy_asks_the_first_to_show() {
        let name = format!("LK.Prueba.{}", std::process::id());
        let first = claim_as(&name).unwrap();
        let (tx, rx) = std::sync::mpsc::channel();
        first.listen(move || tx.send(()).unwrap());
        for _ in 0..3 {
            assert!(claim_as(&name).is_none());
            rx.recv_timeout(Duration::from_secs(2)).unwrap();
        }
        drop(first);
        assert!(claim_as(&name).is_some());
    }
}
