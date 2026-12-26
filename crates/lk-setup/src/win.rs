use std::ffi::{OsString, c_void};
use std::io;
use std::os::windows::ffi::{OsStrExt, OsStringExt};
use std::path::{Path, PathBuf};
use std::ptr::{null, null_mut};
use windows_sys::Win32::Foundation::*;
use windows_sys::Win32::System::Com::{CLSCTX_INPROC_SERVER, COINIT_APARTMENTTHREADED, CoCreateInstance, CoInitializeEx};
use windows_sys::Win32::System::Diagnostics::ToolHelp::*;
use windows_sys::Win32::System::Threading::*;
use windows_sys::Win32::UI::Shell::*;
use windows_sys::Win32::UI::WindowsAndMessaging::*;
use windows_sys::core::{BOOL, GUID, HRESULT};

pub fn wide(s: impl AsRef<std::ffi::OsStr>) -> Vec<u16> {
    s.as_ref().encode_wide().chain([0]).collect()
}

#[link(name = "ole32")]
unsafe extern "system" {
    fn CoTaskMemFree(p: *const c_void);
}

pub fn folder(id: &GUID) -> Option<PathBuf> {
    ask_folder(id, KF_FLAG_CREATE as u32).or_else(|| ask_folder(id, KF_FLAG_DONT_VERIFY as u32))
}

fn ask_folder(id: &GUID, flags: u32) -> Option<PathBuf> {
    unsafe {
        let mut p = null_mut();
        let ok = SHGetKnownFolderPath(id, flags, null_mut(), &mut p) == S_OK;
        let path = ok.then(|| {
            let n = (0..).take_while(|&i| *p.add(i) != 0).count();
            PathBuf::from(OsString::from_wide(std::slice::from_raw_parts(p, n)))
        });
        CoTaskMemFree(p.cast());
        path
    }
}

type Set = unsafe extern "system" fn(*mut c_void, *const u16) -> HRESULT;
#[repr(C)]
struct Unknown {
    query: unsafe extern "system" fn(*mut c_void, *const GUID, *mut *mut c_void) -> HRESULT,
    add: usize,
    release: unsafe extern "system" fn(*mut c_void) -> u32,
}

#[repr(C)]
struct ShellLink {
    base: Unknown,
    get_path: usize,
    id_list: [usize; 2],
    get_description: usize,
    set_description: Set,
    get_working_directory: usize,
    set_working_directory: Set,
    get_arguments: usize,
    set_arguments: Set,
    hotkey: [usize; 2],
    show_cmd: [usize; 2],
    get_icon: usize,
    set_icon: unsafe extern "system" fn(*mut c_void, *const u16, i32) -> HRESULT,
    set_relative_path: usize,
    resolve: usize,
    set_path: Set,
}

#[repr(C)]
struct PersistFile {
    base: Unknown,
    class_id: usize,
    is_dirty: usize,
    load: usize,
    save: unsafe extern "system" fn(*mut c_void, *const u16, BOOL) -> HRESULT,
}

const LINK_CLASS: GUID = GUID::from_u128(0x00021401_0000_0000_c000_000000000046);
const LINK: GUID = GUID::from_u128(0x000214f9_0000_0000_c000_000000000046);
const PERSIST: GUID = GUID::from_u128(0x0000010b_0000_0000_c000_000000000046);

pub fn shortcut(lnk: &Path, exe: &Path) -> io::Result<()> {
    let check = |r: HRESULT| if r >= 0 { Ok(()) } else { Err(io::Error::from_raw_os_error(r)) };
    std::fs::create_dir_all(lnk.parent().ok_or(io::ErrorKind::InvalidInput)?)?;
    unsafe {
        CoInitializeEx(null(), COINIT_APARTMENTTHREADED as u32);
        let mut link: *mut *mut ShellLink = null_mut();
        check(CoCreateInstance(&LINK_CLASS, null_mut(), CLSCTX_INPROC_SERVER, &LINK, (&raw mut link).cast()))?;
        let (l, v) = (link.cast::<c_void>(), &**link);
        let set = || {
            check((v.set_path)(l, wide(exe).as_ptr()))?;
            check((v.set_working_directory)(l, wide(exe.parent().unwrap_or(exe)).as_ptr()))?;
            check((v.set_icon)(l, wide(exe).as_ptr(), 0))?;
            let mut file: *mut *mut PersistFile = null_mut();
            check((v.base.query)(l, &PERSIST, (&raw mut file).cast()))?;
            let r = ((**file).save)(file.cast(), wide(lnk).as_ptr(), 1);
            ((**file).base.release)(file.cast());
            check(r)
        };
        let r = set();
        (v.base.release)(l);
        r
    }
}

pub fn running(dir: &Path) -> Vec<u32> {
    let mut out = Vec::new();
    unsafe {
        let snap = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0);
        if snap == INVALID_HANDLE_VALUE {
            return out;
        }
        let mut e = PROCESSENTRY32W { dwSize: size_of::<PROCESSENTRY32W>() as u32, ..Default::default() };
        let mut more = Process32FirstW(snap, &mut e);
        while more != 0 {
            let id = e.th32ProcessID;
            if id != GetCurrentProcessId() && image(id).is_some_and(|p| inside(&p, dir)) {
                out.push(id);
            }
            more = Process32NextW(snap, &mut e);
        }
        CloseHandle(snap);
    }
    out
}

fn image(id: u32) -> Option<PathBuf> {
    unsafe {
        let p = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, id);
        if p.is_null() {
            return None;
        }
        let (mut buf, mut n) = ([0u16; 1024], 1024);
        let ok = QueryFullProcessImageNameW(p, PROCESS_NAME_WIN32, buf.as_mut_ptr(), &mut n) != 0;
        CloseHandle(p);
        ok.then(|| OsString::from_wide(&buf[..n as usize]).into())
    }
}

fn inside(p: &Path, dir: &Path) -> bool {
    let low = |p: &Path| p.to_string_lossy().to_lowercase();
    p.parent().is_some_and(|d| low(d) == low(dir))
}

pub fn close(ids: &[u32]) -> bool {
    unsafe extern "system" fn ask(h: HWND, ids: LPARAM) -> BOOL {
        let mut id = 0;
        unsafe {
            GetWindowThreadProcessId(h, &mut id);
            if (*(ids as *const &[u32])).contains(&id) && IsWindowVisible(h) != 0 {
                PostMessageW(h, WM_CLOSE, 0, 0);
            }
        }
        1
    }
    let mut all = true;
    unsafe {
        EnumWindows(Some(ask), &raw const ids as LPARAM);
        for (i, id) in ids.iter().enumerate() {
            let p = OpenProcess(PROCESS_TERMINATE | PROCESS_SYNCHRONIZE, 0, *id);
            if p.is_null() {
                all &= GetLastError() == ERROR_INVALID_PARAMETER;
                continue;
            }
            if WaitForSingleObject(p, if i == 0 { 2500 } else { 200 }) != WAIT_OBJECT_0 {
                TerminateProcess(p, 0);
                all &= WaitForSingleObject(p, 5000) == WAIT_OBJECT_0;
            }
            CloseHandle(p);
        }
    }
    all
}

pub fn launch(exe: &Path) -> io::Result<()> {
    let mut c = if unsafe { IsUserAnAdmin() } != 0 {
        let mut c = std::process::Command::new("explorer.exe");
        c.arg(exe);
        c
    } else {
        std::process::Command::new(exe)
    };
    c.current_dir(exe.parent().unwrap_or(exe)).spawn().map(drop)
}

pub fn remove_self(exe: &Path) -> io::Result<()> {
    use std::os::windows::process::CommandExt;
    let dir = exe.parent().unwrap_or(exe);
    let order = r#"/d /v:on /c "for /l %i in (1,1,30) do @(del /f /q "!LK_EXE!" & if not exist "!LK_EXE!" (rd "!LK_DIR!" & exit) else ping -n 2 127.0.0.1)" >nul 2>nul"#;
    let mut c = std::process::Command::new(std::env::var_os("ComSpec").unwrap_or_else(|| "cmd.exe".into()));
    c.raw_arg(order).env("LK_EXE", exe).env("LK_DIR", dir).current_dir(std::env::temp_dir()).creation_flags(CREATE_NO_WINDOW);
    c.spawn().map(drop)
}
