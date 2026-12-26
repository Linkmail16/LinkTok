use super::{DevTools, Link, State};
use futures_util::{SinkExt, StreamExt};
use lk_lang::tr;
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::time::Duration;
use tokio::process::{Child, Command};
use tokio::sync::mpsc;
use tokio::time::sleep;
use tokio_tungstenite::tungstenite::Message;

const START_PAGE: &str = "--app=data:text/html;charset=utf-8,<title>Verificaci%C3%B3n de TikTok</title>\
    <body style='background:%23161616;color:%23aaa;font-family:Segoe UI'>Cargando…</body>";

#[cfg(windows)]
pub fn find() -> Option<PathBuf> {
    let browsers = [
        r"Microsoft\Edge\Application\msedge.exe",
        r"Google\Chrome\Application\chrome.exe",
        r"BraveSoftware\Brave-Browser\Application\brave.exe",
    ];
    let places: Vec<PathBuf> =
        ["ProgramFiles(x86)", "ProgramFiles", "ProgramW6432", "LOCALAPPDATA"].iter().filter_map(std::env::var_os).map(Into::into).collect();
    browsers.iter().flat_map(|b| places.iter().map(move |p| p.join(b))).find(|p| p.is_file())
}

#[cfg(unix)]
pub fn find() -> Option<PathBuf> {
    let names = [
        "chromium",
        "chromium-browser",
        "google-chrome-stable",
        "google-chrome",
        "brave-browser",
        "brave",
        "microsoft-edge-stable",
        "microsoft-edge",
    ];
    let path = std::env::var_os("PATH")?;
    let places: Vec<PathBuf> = std::env::split_paths(&path).collect();
    names.iter().flat_map(|n| places.iter().map(move |p| p.join(n))).find(|p| p.exists() && usable(p))
}

#[cfg(unix)]
fn usable(program: &Path) -> bool {
    use std::io::Read;
    use std::os::unix::fs::PermissionsExt;
    let Ok(real) = program.canonicalize() else { return false };
    let runs = real.metadata().is_ok_and(|m| m.is_file() && m.permissions().mode() & 0o111 != 0);
    if !runs || real.starts_with("/snap") || real.file_name().is_some_and(|n| n == "snap") {
        return false;
    }
    let mut start = Vec::new();
    let _ = std::fs::File::open(&real).and_then(|f| f.take(4096).read_to_end(&mut start));
    !(start.starts_with(b"#!") && String::from_utf8_lossy(&start).contains("/snap/"))
}

pub struct Browser {
    pub process: Child,
    #[cfg(windows)]
    _job: Option<window::Job>,
}

pub fn start(exe: PathBuf, arguments: Vec<String>) -> std::io::Result<Browser> {
    let mut command = Command::new(exe);
    command.args(arguments).stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null()).kill_on_drop(true);
    let process = command.spawn()?;
    #[cfg(windows)]
    let _job = process.raw_handle().and_then(|h| window::die_together(windows::Win32::Foundation::HANDLE(h)));
    Ok(Browser {
        process,
        #[cfg(windows)]
        _job,
    })
}

pub fn arguments(profile: &Path, s: &State) -> Vec<String> {
    let (w, h) = s.size;
    let mut args = vec![
        format!("--user-data-dir={}", profile.display()),
        "--remote-debugging-address=127.0.0.1".into(),
        "--remote-debugging-port=0".into(),
        "--no-first-run".into(),
        "--no-default-browser-check".into(),
        "--disable-extensions".into(),
        "--disable-sync".into(),
        "--edge-skip-compat-layer-relaunch".into(),
        if s.embedded { format!("--window-size={},{}", w + 16, h + 80) } else { "--window-size=480,700".into() },
        format!("--user-agent={}", lk_net::USER_AGENT),
        START_PAGE.into(),
    ];
    #[cfg(unix)]
    args.push("--password-store=basic".into());
    if s.embedded {
        args.extend(
            [
                "--window-position=-4000,-4000",
                "--disable-backgrounding-occluded-windows",
                "--disable-renderer-backgrounding",
                "--disable-background-timer-throttling",
            ]
            .map(str::to_owned),
        );
    } else {
        #[cfg(windows)]
        if let Some((x, y)) = window::centered(480, 700) {
            args.push(format!("--window-position={x},{y}"));
        }
        if crate::env_set("LK_CAPTCHA_DRYRUN") && !crate::env_set("LK_CAPTCHA_DRYRUN_HOLD") {
            args.push("--headless=new".into());
        }
    }
    args
}

pub async fn connect(profile: &Path) -> Result<Link, String> {
    let url = wait_for_port(&profile.join("DevToolsActivePort")).await?;
    let (socket, _) = tokio_tungstenite::connect_async(url).await.map_err(|_| super::lost())?;
    let (mut sink, mut stream) = socket.split();
    let (tab, mut queue) = DevTools::new();
    let (tx, incoming) = mpsc::unbounded_channel();
    tokio::spawn(async move {
        while let Some(text) = queue.recv().await {
            if sink.send(Message::text(text)).await.is_err() {
                break;
            }
        }
    });
    tokio::spawn(async move {
        while let Some(Ok(message)) = stream.next().await {
            if let Message::Text(text) = message
                && tx.send(text.to_string()).is_err()
            {
                break;
            }
        }
    });
    Ok(Link { tab, incoming })
}

async fn wait_for_port(file: &Path) -> Result<String, String> {
    for _ in 0..75 {
        sleep(Duration::from_millis(200)).await;
        let text = std::fs::read_to_string(file).unwrap_or_default();
        let mut lines = text.lines();
        let port: u16 = lines.next().and_then(|l| l.trim().parse().ok()).unwrap_or(0);
        if let (1.., Some(path)) = (port, lines.next()) {
            return Ok(format!("ws://127.0.0.1:{port}{}", path.trim()));
        }
    }
    Err(tr!("El navegador no respondió").into())
}

#[cfg(windows)]
pub mod window {
    use windows::Win32::Foundation::{CloseHandle, HANDLE, HWND, LPARAM, RECT};
    use windows::Win32::System::JobObjects::*;
    use windows::Win32::UI::HiDpi::GetDpiForSystem;
    use windows::Win32::UI::WindowsAndMessaging::*;
    use windows::core::BOOL;

    pub(super) struct Job(HANDLE);
    unsafe impl Send for Job {}
    impl Drop for Job {
        fn drop(&mut self) {
            let _ = unsafe { CloseHandle(self.0) };
        }
    }

    pub(super) fn die_together(process: HANDLE) -> Option<Job> {
        let mut info = JOBOBJECT_EXTENDED_LIMIT_INFORMATION::default();
        info.BasicLimitInformation.LimitFlags = JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE;
        unsafe {
            let job = Job(CreateJobObjectW(None, None).ok()?);
            SetInformationJobObject(job.0, JobObjectExtendedLimitInformation, (&raw const info).cast(), size_of_val(&info) as u32).ok()?;
            AssignProcessToJobObject(job.0, process).ok()?;
            Some(job)
        }
    }

    pub fn centered(w: i32, h: i32) -> Option<(i32, i32)> {
        let mut r = RECT::default();
        let scale = unsafe {
            SystemParametersInfoW(SPI_GETWORKAREA, 0, Some((&raw mut r).cast()), Default::default()).ok()?;
            f64::from(GetDpiForSystem()) / 96.0
        };
        let logical = |px: i32| (f64::from(px) / scale) as i32;
        Some((logical(r.left) + (logical(r.right - r.left) - w) / 2, logical(r.top) + ((logical(r.bottom - r.top) - h) / 2).max(0)))
    }

    pub fn hide_from_taskbar(pid: u32) {
        struct Search {
            pid: u32,
            found: Vec<HWND>,
        }

        unsafe extern "system" fn visit(h: HWND, data: LPARAM) -> BOOL {
            unsafe {
                let search = &mut *(data.0 as *mut Search);
                let mut pid = 0;
                GetWindowThreadProcessId(h, Some(&mut pid));
                if pid != search.pid
                    || !IsWindowVisible(h).as_bool()
                    || IsIconic(h).as_bool()
                    || GetWindow(h, GW_OWNER).is_ok_and(|o| !o.is_invalid())
                {
                    return true.into();
                }
                let mut class = [0u16; 64];
                let n = GetClassNameW(h, &mut class) as usize;
                let mut r = RECT::default();
                let _ = GetWindowRect(h, &mut r);
                let placed = |v: i32| (-12500..=-3000).contains(&v);
                if String::from_utf16_lossy(&class[..n]) == "Chrome_WidgetWin_1" && placed(r.left) && placed(r.top) {
                    search.found.push(h);
                }
            }
            true.into()
        }

        #[cfg(target_pointer_width = "32")]
        type Long = i32;
        #[cfg(target_pointer_width = "64")]
        type Long = isize;
        if pid == 0 {
            return;
        }
        let mut search = Search { pid, found: Vec::new() };
        unsafe {
            let _ = EnumWindows(Some(visit), LPARAM(&raw mut search as isize));
            for h in search.found {
                let _ = ShowWindow(h, SW_HIDE);
                let style = GetWindowLongPtrW(h, GWL_EXSTYLE);
                SetWindowLongPtrW(h, GWL_EXSTYLE, (style | WS_EX_TOOLWINDOW.0 as Long) & !(WS_EX_APPWINDOW.0 as Long));
                let _ = SetWindowPos(h, Some(HWND_BOTTOM), -4000, -4000, 0, 0, SWP_NOSIZE | SWP_NOACTIVATE | SWP_FRAMECHANGED);
                let _ = ShowWindow(h, SW_SHOWNOACTIVATE);
            }
        }
    }
}
