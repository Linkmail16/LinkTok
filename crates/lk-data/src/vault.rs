use std::path::Path;

const MAGIC: &str = "LinkTok sesion 1 ";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Protection {
    Dpapi,
    Keyring,
    Permissions,
}

impl Protection {
    const ALL: [Self; 3] = [Self::Dpapi, Self::Keyring, Self::Permissions];

    fn id(self) -> &'static str {
        match self {
            Self::Dpapi => "dpapi",
            Self::Keyring => "llavero",
            Self::Permissions => "permisos",
        }
    }
}

pub fn protection(path: &Path) -> Option<Protection> {
    split(&std::fs::read(path).ok()?).map(|(p, _)| p)
}

pub fn save(path: &Path, data: &[u8]) -> Result<Protection, String> {
    let (how, body) = seal(path, data)?;
    let mut all = format!("{MAGIC}{}\n", how.id()).into_bytes();
    all.extend(body);
    crate::write(path, &all).map_err(|e| e.to_string())?;
    Ok(how)
}

pub fn load(path: &Path) -> Result<Vec<u8>, String> {
    let all = std::fs::read(path).map_err(|e| e.to_string())?;
    let (how, body) = split(&all).ok_or("el archivo de la sesión no se entiende")?;
    open(path, how, body)
}

pub fn remove(path: &Path) -> Result<(), String> {
    match std::fs::remove_file(path) {
        Err(e) if e.kind() != std::io::ErrorKind::NotFound => return Err(e.to_string()),
        _ => forget_key(path),
    }
    if path.exists() { Err("el archivo de la sesión sigue ahí".into()) } else { Ok(()) }
}

fn split(all: &[u8]) -> Option<(Protection, &[u8])> {
    let rest = all.strip_prefix(MAGIC.as_bytes())?;
    let end = rest.iter().position(|b| *b == b'\n')?;
    let how = Protection::ALL.into_iter().find(|p| p.id().as_bytes() == &rest[..end])?;
    Some((how, &rest[end + 1..]))
}

#[cfg(windows)]
mod system {
    use super::Protection;
    use std::path::Path;
    use windows::Win32::Foundation::{HLOCAL, LocalFree};
    use windows::Win32::Security::Cryptography::{CRYPT_INTEGER_BLOB, CRYPTPROTECT_UI_FORBIDDEN, CryptProtectData, CryptUnprotectData};
    use windows::core::w;

    const SALT: &[u8] = b"LinkTok sesion";

    fn blob(data: &[u8]) -> CRYPT_INTEGER_BLOB {
        CRYPT_INTEGER_BLOB { cbData: data.len() as u32, pbData: data.as_ptr().cast_mut() }
    }

    unsafe fn take(out: CRYPT_INTEGER_BLOB) -> Vec<u8> {
        unsafe {
            let data = std::slice::from_raw_parts_mut(out.pbData, out.cbData as usize);
            let copy = data.to_vec();
            data.iter_mut().for_each(|b| std::ptr::write_volatile(b, 0));
            LocalFree(Some(HLOCAL(out.pbData.cast())));
            copy
        }
    }

    pub fn seal(_: &Path, data: &[u8]) -> Result<(Protection, Vec<u8>), String> {
        let mut out = CRYPT_INTEGER_BLOB::default();
        unsafe {
            CryptProtectData(&blob(data), w!("LinkTok"), Some(&blob(SALT)), None, None, CRYPTPROTECT_UI_FORBIDDEN, &mut out)
                .map_err(|e| format!("DPAPI: {}", e.message()))?;
            Ok((Protection::Dpapi, take(out)))
        }
    }

    pub fn open(_: &Path, how: Protection, body: &[u8]) -> Result<Vec<u8>, String> {
        if how != Protection::Dpapi {
            return Err("la sesión se guardó en otro sistema".into());
        }
        let mut out = CRYPT_INTEGER_BLOB::default();
        unsafe {
            CryptUnprotectData(&blob(body), None, Some(&blob(SALT)), None, None, CRYPTPROTECT_UI_FORBIDDEN, &mut out)
                .map_err(|e| format!("DPAPI: {}", e.message()))?;
            Ok(take(out))
        }
    }

    pub fn forget_key(_: &Path) {}
}

#[cfg(unix)]
mod system {
    use super::Protection;
    use aes_gcm::aead::{Aead, KeyInit};
    use aes_gcm::{Aes256Gcm, Nonce};
    use secret_service::EncryptionType;
    use secret_service::blocking::SecretService;
    use std::path::Path;
    use std::time::Duration;

    const NONCE: usize = 12;
    const WAIT: Duration = Duration::from_secs(60);

    fn attributes(file: &str) -> [(&'static str, &str); 2] {
        [("application", "linktok"), ("file", file)]
    }

    fn name_of(file: &Path) -> String {
        std::path::absolute(file).unwrap_or_else(|_| file.into()).to_string_lossy().into_owned()
    }

    fn keyring<T: Send + 'static>(
        ask: impl FnOnce(&SecretService) -> Result<T, secret_service::Error> + Send + 'static,
    ) -> Result<T, String> {
        let (tx, rx) = std::sync::mpsc::channel();
        std::thread::spawn(move || {
            tx.send(SecretService::connect(EncryptionType::Dh).and_then(|s| ask(&s)).map_err(|e| format!("llavero: {e}")))
        });
        rx.recv_timeout(WAIT).unwrap_or_else(|_| Err("el llavero no contestó".into()))
    }

    fn stored_key(file: &Path) -> Result<Option<Vec<u8>>, String> {
        let name = name_of(file);
        keyring(move |s| {
            let found = s.search_items(attributes(&name).into())?;
            let Some(item) = found.unlocked.first().or(found.locked.first()) else { return Ok(None) };
            item.unlock()?;
            item.get_secret().map(Some)
        })
    }

    fn new_key(file: &Path) -> Result<Vec<u8>, String> {
        let (key, name): ([u8; 32], _) = (rand::random(), name_of(file));
        keyring(move |s| {
            let all = s.get_default_collection()?;
            all.unlock()?;
            all.create_item("LinkTok", attributes(&name).into(), &key, true, "application/octet-stream")?;
            Ok(key.to_vec())
        })
    }

    pub fn seal(file: &Path, data: &[u8]) -> Result<(Protection, Vec<u8>), String> {
        let key = stored_key(file).and_then(|k| k.filter(|k| k.len() == 32).map_or_else(|| new_key(file), Ok));
        let sealed = key.and_then(|key| encrypt(&key, data));
        Ok(sealed.map(|body| (Protection::Keyring, body)).unwrap_or_else(|e| {
            log::warn!("la sesión queda sin cifrar: {e}");
            (Protection::Permissions, data.to_vec())
        }))
    }

    pub fn open(file: &Path, how: Protection, body: &[u8]) -> Result<Vec<u8>, String> {
        match how {
            Protection::Keyring => decrypt(&stored_key(file)?.ok_or("el llavero ya no tiene la clave de la sesión")?, body),
            Protection::Permissions => Ok(body.to_vec()),
            Protection::Dpapi => Err("la sesión se guardó en otro sistema".into()),
        }
    }

    pub(super) fn encrypt(key: &[u8], data: &[u8]) -> Result<Vec<u8>, String> {
        let nonce: [u8; NONCE] = rand::random();
        let cipher = Aes256Gcm::new_from_slice(key).map_err(|e| e.to_string())?;
        let body = cipher.encrypt(Nonce::from_slice(&nonce), data).map_err(|e| e.to_string())?;
        Ok([&nonce[..], &body].concat())
    }

    pub(super) fn decrypt(key: &[u8], body: &[u8]) -> Result<Vec<u8>, String> {
        let wrong = || "la clave del llavero no abre la sesión".to_string();
        let (nonce, body) = body.split_at_checked(NONCE).ok_or_else(wrong)?;
        Aes256Gcm::new_from_slice(key).map_err(|_| wrong())?.decrypt(Nonce::from_slice(nonce), body).map_err(|_| wrong())
    }

    pub fn forget_key(file: &Path) {
        let name = name_of(file);
        let gone = keyring(move |s| s.search_items(attributes(&name).into())?.unlocked.iter().try_for_each(|i| i.delete()));
        if let Err(e) = gone {
            log::info!("{e}");
        }
    }
}

use system::{forget_key, open, seal};

#[cfg(test)]
mod tests {
    use super::*;

    const SECRET: &[u8] = br#"{"sessionid":"galleta-inventada"}"#;

    #[test]
    fn guarda_sin_que_se_lea() {
        let t = crate::Temp::new("cofre");
        let file = t.0.join("cuenta.sesion");
        assert!(protection(&file).is_none() && load(&file).is_err());
        let how = save(&file, SECRET).unwrap();
        assert_eq!((protection(&file), load(&file).unwrap()), (Some(how), SECRET.to_vec()));
        let raw = std::fs::read(&file).unwrap();
        let seen = raw.windows(9).any(|w| w == b"sessionid" || w == b"inventada");
        assert_eq!(seen, how == Protection::Permissions);
        if cfg!(windows) {
            assert_eq!(how, Protection::Dpapi);
        }
        if std::env::var_os("LK_LLAVERO").is_some() {
            assert_eq!(how, Protection::Keyring);
        }
        remove(&file).unwrap();
        remove(&file).unwrap();
        assert!(!file.exists());
        if how == Protection::Keyring {
            std::fs::write(&file, &raw).unwrap();
            assert!(load(&file).unwrap_err().contains("ya no tiene la clave"));
        }
    }

    #[test]
    fn un_archivo_tocado_no_se_abre() {
        let t = crate::Temp::new("tocado");
        let file = t.0.join("cuenta.sesion");
        if save(&file, SECRET).unwrap() != Protection::Permissions {
            let mut raw = std::fs::read(&file).unwrap();
            let last = raw.len() - 1;
            raw[last] ^= 1;
            std::fs::write(&file, raw).unwrap();
            let e = load(&file).unwrap_err();
            assert!(!e.contains("galleta"), "{e}");
        }
        for bad in [&b""[..], b"{}", b"LinkTok sesion 1 ", b"LinkTok sesion 1 otro\nx"] {
            std::fs::write(&file, bad).unwrap();
            assert!(load(&file).is_err() && protection(&file).is_none());
        }
    }

    #[cfg(unix)]
    #[test]
    fn aes() {
        let key = [7; 32];
        let body = system::encrypt(&key, SECRET).unwrap();
        assert_eq!(system::decrypt(&key, &body).unwrap(), SECRET);
        assert_ne!(system::encrypt(&key, SECRET).unwrap(), body);
        assert!(system::decrypt(&[8; 32], &body).is_err() && system::decrypt(&key, b"x").is_err());
    }
}
