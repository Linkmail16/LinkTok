use crate::http::Client;
use crate::{Error, test_var};
use std::fs::{self, File};
use std::io::{Read, Write};
use std::os::windows::fs::OpenOptionsExt;
use std::os::windows::io::AsRawHandle;
use std::os::windows::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::{Duration, Instant};
use windows_sys::Win32::Foundation::HANDLE;
use windows_sys::Win32::Security::Cryptography::*;
use windows_sys::Win32::Security::WinTrust::*;
use windows_sys::Win32::Storage::FileSystem::FILE_SHARE_READ;
use windows_sys::Win32::System::Registry::*;
use windows_sys::Win32::System::Threading::CREATE_NO_WINDOW;

const URL: &str = "https://go.microsoft.com/fwlink/p/?LinkId=2124703";
const CLIENT: &str = r"SOFTWARE\Microsoft\EdgeUpdate\Clients\{F3017226-FE2A-4295-8BDF-00C3A9A7E4C5}";
const MAX: u64 = 32 << 20;
const PATIENCE: Duration = Duration::from_secs(15 * 60);

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Step {
    Downloading,
    Installing,
}

pub fn pretended() -> Option<bool> {
    test_var("WEBVIEW2").map(|mark| Path::new(&mark).exists())
}

pub fn installed() -> Option<String> {
    if let Some(there) = pretended() {
        return there.then(|| "0.0.0.1".into());
    }
    version(|all_users| pv(if all_users { HKEY_LOCAL_MACHINE } else { HKEY_CURRENT_USER }))
}

fn version(read: impl Fn(bool) -> Option<String>) -> Option<String> {
    [true, false].into_iter().filter_map(read).find(|v| !v.is_empty() && v != "0.0.0.0")
}

fn pv(hive: HKEY) -> Option<String> {
    let wide = |s: &str| s.encode_utf16().chain([0]).collect::<Vec<u16>>();
    let mut key = std::ptr::null_mut();
    unsafe {
        if RegOpenKeyExW(hive, wide(CLIENT).as_ptr(), 0, KEY_READ | KEY_WOW64_32KEY, &mut key) != 0 {
            return None;
        }
        let (mut text, mut size) = ([0u16; 64], 128);
        let r = RegGetValueW(
            key,
            std::ptr::null(),
            wide("pv").as_ptr(),
            RRF_RT_REG_SZ,
            std::ptr::null_mut(),
            text.as_mut_ptr().cast(),
            &mut size,
        );
        RegCloseKey(key);
        (r == 0).then(|| String::from_utf16_lossy(text.split(|c| *c == 0).next().unwrap_or_default()))
    }
}

pub fn install(each: &mut dyn FnMut(Step) -> bool) -> Result<(), Error> {
    let dir = Temp::new()?;
    let file = dir.0.join("MicrosoftEdgeWebview2Setup.exe");
    if !each(Step::Downloading) {
        return Err(Error::Cancelled);
    }
    let url = test_var("WEBVIEW2_URL").unwrap_or_else(|| URL.into());
    let data = download(&url, &mut || each(Step::Downloading))?;
    let mut out = File::options().write(true).create_new(true).open(&file)?;
    out.write_all(&data)?;
    drop(out);
    let hold = File::options().read(true).share_mode(FILE_SHARE_READ).open(&file)?;
    if test_var("WEBVIEW2_SIN_FIRMA").is_none() && !by_microsoft(&file, &hold) {
        return Err(Error::BadSignature);
    }
    if !each(Step::Installing) {
        return Err(Error::Cancelled);
    }
    let mut child = Command::new(&file).args(["/silent", "/install"]).current_dir(&dir.0).creation_flags(CREATE_NO_WINDOW).spawn()?;
    let limit = Instant::now() + PATIENCE;
    let code = loop {
        if let Some(s) = child.try_wait()? {
            break s.code().unwrap_or(-1);
        }
        if !each(Step::Installing) {
            return Err(Error::Cancelled);
        }
        if Instant::now() > limit {
            return Err(Error::Disk("el instalador de WebView2 no termina".into()));
        }
        std::thread::sleep(Duration::from_millis(250));
    };
    if installed().is_some() { Ok(()) } else { Err(Error::Disk(format!("el instalador de WebView2 terminó con {code:#x}"))) }
}

fn download(url: &str, go: &mut dyn FnMut() -> bool) -> Result<Vec<u8>, Error> {
    let mut r = Client::new().get(url, &[])?;
    if r.status != 200 {
        return Err(Error::Server(r.status));
    }
    let (mut data, mut buf) = (Vec::new(), vec![0; 64 << 10]);
    loop {
        match r.read(&mut buf).map_err(|e| Error::Offline(e.to_string()))? {
            0 => return Ok(data),
            n => data.extend_from_slice(&buf[..n]),
        }
        if data.len() as u64 > MAX {
            return Err(Error::Corrupt("demasiado grande".into()));
        }
        if !go() {
            return Err(Error::Cancelled);
        }
    }
}

struct Temp(PathBuf);
impl Temp {
    fn new() -> Result<Self, Error> {
        let base = std::env::temp_dir();
        for n in 0..100 {
            let dir = base.join(format!("LinkTok-WebView2-{}-{n}", std::process::id()));
            match fs::create_dir(&dir) {
                Ok(()) => return Ok(Self(dir)),
                Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => {}
                Err(e) => return Err(e.into()),
            }
        }
        Err(Error::Disk("no se pudo crear la carpeta temporal".into()))
    }
}

impl Drop for Temp {
    fn drop(&mut self) {
        for _ in 0..12 {
            if fs::remove_dir_all(&self.0).is_ok() || !self.0.exists() {
                return;
            }
            std::thread::sleep(Duration::from_millis(250));
        }
    }
}

fn by_microsoft(path: &Path, file: &File) -> bool {
    [WTD_REVOKE_WHOLECHAIN, WTD_REVOKE_NONE].into_iter().find_map(|revocation| signed(path, file, revocation)).unwrap_or(false)
}

fn signed(path: &Path, file: &File, revocation: u32) -> Option<bool> {
    use std::os::windows::ffi::OsStrExt;
    let name: Vec<u16> = path.as_os_str().encode_wide().chain([0]).collect();
    let mut info = WINTRUST_FILE_INFO {
        cbStruct: size_of::<WINTRUST_FILE_INFO>() as u32,
        pcwszFilePath: name.as_ptr(),
        hFile: file.as_raw_handle() as HANDLE,
        pgKnownSubject: std::ptr::null_mut(),
    };
    let mut data: WINTRUST_DATA = unsafe { std::mem::zeroed() };
    data.cbStruct = size_of::<WINTRUST_DATA>() as u32;
    data.dwUIChoice = WTD_UI_NONE;
    data.fdwRevocationChecks = revocation;
    data.dwUnionChoice = WTD_CHOICE_FILE;
    data.Anonymous.pFile = &mut info;
    data.dwStateAction = WTD_STATEACTION_VERIFY;
    let mut action = WINTRUST_ACTION_GENERIC_VERIFY_V2;
    unsafe {
        let r = WinVerifyTrust(std::ptr::null_mut(), &mut action, (&raw mut data).cast());
        let good = r == 0 && microsoft(data.hWVTStateData);
        data.dwStateAction = WTD_STATEACTION_CLOSE;
        WinVerifyTrust(std::ptr::null_mut(), &mut action, (&raw mut data).cast());
        let unknown = matches!(r as u32, 0x8009_2012 | 0x8009_2013 | 0x800B_010E);
        (!unknown).then_some(good)
    }
}

unsafe fn microsoft(state: HANDLE) -> bool {
    unsafe {
        let data = WTHelperProvDataFromStateData(state);
        if data.is_null() {
            return false;
        }
        let signer = WTHelperGetProvSignerFromChain(data, 0, 0, 0);
        if signer.is_null() || (*signer).csCertChain == 0 || (*signer).pChainContext.is_null() {
            return false;
        }
        let mut who = [0u16; 128];
        let n = CertGetNameStringW(
            (*(*signer).pasCertChain).pCert,
            CERT_NAME_ATTR_TYPE,
            0,
            szOID_ORGANIZATION_NAME.cast(),
            who.as_mut_ptr(),
            who.len() as u32,
        );
        if String::from_utf16_lossy(&who[..(n as usize).saturating_sub(1)]) != "Microsoft Corporation" {
            return false;
        }
        [0, MICROSOFT_ROOT_CERT_CHAIN_POLICY_CHECK_APPLICATION_ROOT_FLAG].into_iter().any(|flags| {
            let ask = CERT_CHAIN_POLICY_PARA {
                cbSize: size_of::<CERT_CHAIN_POLICY_PARA>() as u32,
                dwFlags: flags,
                pvExtraPolicyPara: std::ptr::null_mut(),
            };
            let mut answer: CERT_CHAIN_POLICY_STATUS = std::mem::zeroed();
            answer.cbSize = size_of::<CERT_CHAIN_POLICY_STATUS>() as u32;
            CertVerifyCertificateChainPolicy(CERT_CHAIN_POLICY_MICROSOFT_ROOT, (*signer).pChainContext, &ask, &mut answer) != 0
                && answer.dwError == 0
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn where_the_version_is_looked_up() {
        let v = |all: Option<&str>, mine: Option<&str>| version(|a| if a { all } else { mine }.map(String::from));
        assert_eq!(v(None, None), None);
        assert_eq!(v(Some("159.0.1.2"), None).as_deref(), Some("159.0.1.2"));
        assert_eq!(v(None, Some("158.0.1.2")).as_deref(), Some("158.0.1.2"));
        assert_eq!(v(Some("0.0.0.0"), Some("158.0.1.2")).as_deref(), Some("158.0.1.2"));
        assert_eq!(v(Some(""), Some("0.0.0.0")), None);
    }

    #[test]
    fn this_machine() {
        let ask = |path: &str| {
            let o = Command::new("reg.exe").args(["query", path, "/v", "pv"]).creation_flags(CREATE_NO_WINDOW).output().unwrap();
            String::from_utf8_lossy(&o.stdout).split_whitespace().last().filter(|v| v.contains('.')).map(String::from)
        };
        let all = CLIENT.replace("SOFTWARE", r"HKLM\SOFTWARE\WOW6432Node");
        let old = CLIENT.replace("SOFTWARE", r"HKLM\SOFTWARE");
        assert_eq!(pv(HKEY_LOCAL_MACHINE), ask(&all).or_else(|| ask(&old)));
        assert_eq!(pv(HKEY_CURRENT_USER), ask(&CLIENT.replace("SOFTWARE", r"HKCU\Software")));
        println!("WebView2: {:?}", installed());
    }

    fn looks_good(path: &Path) -> bool {
        by_microsoft(path, &File::options().read(true).share_mode(FILE_SHARE_READ).open(path).unwrap())
    }

    #[test]
    fn only_microsoft_is_accepted() {
        assert!(!looks_good(&std::env::current_exe().unwrap()));
        let dir = Temp::new().unwrap();
        let explorer = Path::new(&std::env::var("SystemRoot").unwrap()).join("explorer.exe");
        assert!(looks_good(&explorer), "explorer.exe");
        let mut b = fs::read(&explorer).unwrap();
        let i = b.len() / 2;
        b[i] ^= 1;
        let bad = dir.0.join("tocado.exe");
        fs::write(&bad, &b).unwrap();
        assert!(!looks_good(&bad), "un byte cambiado");
        for other in [r"Google\Chrome\Application\chrome.exe", r"Git\cmd\git.exe", r"Mozilla Firefox\firefox.exe"] {
            let p = Path::new(&std::env::var("ProgramFiles").unwrap()).join(other);
            if p.exists() {
                println!("{}", p.display());
                assert!(!looks_good(&p), "{other}");
            }
        }
    }

    #[test]
    #[ignore = "usa la red"]
    fn the_real_one_is_from_microsoft() {
        let dir = Temp::new().unwrap();
        let p = dir.0.join("w.exe");
        let data = download(URL, &mut || true).unwrap();
        let pe = u32::from_le_bytes(data[0x3c..0x40].try_into().unwrap()) as usize;
        assert_eq!(u16::from_le_bytes(data[pe + 4..pe + 6].try_into().unwrap()), 0x14c);
        fs::write(&p, &data).unwrap();
        println!("{} KB", data.len() / 1024);
        assert!(looks_good(&p));
    }

    #[cfg(feature = "pruebas")]
    #[test]
    fn a_bad_one_never_runs() {
        let l = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let url = format!("http://{}/w.exe", l.local_addr().unwrap());
        let body = fs::read(std::env::current_exe().unwrap()).unwrap();
        std::thread::spawn(move || {
            let (mut c, _) = l.accept().unwrap();
            let _ = c.read(&mut [0; 4096]);
            write!(c, "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n", body.len()).unwrap();
            c.write_all(&body).unwrap();
        });
        unsafe { std::env::set_var("LK_PRUEBAS_WEBVIEW2_URL", url) };
        let mut ran = false;
        let r = install(&mut |s| {
            ran |= s == Step::Installing;
            true
        });
        assert_eq!((r, ran), (Err(Error::BadSignature), false));
    }
}
