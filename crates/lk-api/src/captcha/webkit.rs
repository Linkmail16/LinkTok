use super::{DevTools, Link, allowed};
use crate::json::{self, Json};
use lk_lang::tr;
use serde_json::{Value, json};
use std::ffi::{CStr, CString, c_char, c_int, c_uint, c_void};
use std::io::{BufRead, Write};
use std::path::Path;
use std::process::Stdio;
use std::ptr::{null, null_mut};
use std::sync::OnceLock;
use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};
use tokio::process::{Child, Command};

const ARG: &str = "--ventana-captcha";
const LIBRARIES: [&CStr; 2] = [c"libwebkit2gtk-4.1.so.0", c"libwebkitgtk-6.0.so.4"];
const SIZE: (c_int, c_int) = (480, 700);

pub fn start(profile: &Path) -> std::io::Result<(Child, Link)> {
    let mut command = Command::new("/proc/self/exe");
    command.arg(ARG).stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::null()).kill_on_drop(true);
    command.env("XDG_CACHE_HOME", profile).env("XDG_DATA_HOME", profile);
    if std::env::var_os("WEBKIT_DISABLE_DMABUF_RENDERER").is_none() {
        command.env("WEBKIT_DISABLE_DMABUF_RENDERER", "1");
    }
    let mut child = command.spawn()?;
    let (mut to, from) = (child.stdin.take().expect("con entrada"), child.stdout.take().expect("con salida"));
    let (tab, mut queue) = DevTools::new();
    let (tx, incoming) = tokio::sync::mpsc::unbounded_channel();
    let first = json!({ "title": tr!("Verificación de TikTok"), "agent": lk_net::USER_AGENT }).to_string();
    tokio::spawn(async move {
        let mut next = Some(first);
        while let Some(text) = next {
            if to.write_all(format!("{text}\n").as_bytes()).await.is_err() {
                break;
            }
            next = queue.recv().await;
        }
    });
    tokio::spawn(async move {
        let mut lines = BufReader::new(from).lines();
        while let Ok(Some(line)) = lines.next_line().await {
            if tx.send(line).is_err() {
                break;
            }
        }
    });
    Ok((child, Link { tab, incoming }))
}

pub fn captcha_window() {
    if std::env::args_os().nth(1).is_some_and(|a| a == ARG) {
        std::process::exit(run());
    }
}

type Ptr = *mut c_void;
type Text = *const c_char;
type Ready = unsafe extern "C" fn(Ptr, Ptr, Ptr);

macro_rules! functions {
    ($($f:ident: fn($($a:ty),* $(; $more:tt)?) $(-> $r:ty)?,)* ? $($o:ident: fn($($b:ty),*) $(-> $q:ty)?,)*) => {
        struct Gtk {
            four: bool,
            $($f: unsafe extern "C" fn($($a),* $(, $more)?) $(-> $r)?,)*
            $($o: Option<unsafe extern "C" fn($($b),*) $(-> $q)?>,)*
        }

        impl Gtk {
            fn load(lib: Ptr, four: bool) -> Option<Self> {
                let find = |name: &'static str| {
                    let at = unsafe { libc::dlsym(lib, name.as_ptr().cast()) };
                    (!at.is_null()).then_some(at)
                };
                Some(unsafe { Self {
                    four,
                    $($f: std::mem::transmute::<Ptr, unsafe extern "C" fn($($a),* $(, $more)?) $(-> $r)?>(find(concat!(stringify!($f), "\0"))?),)*
                    $($o: find(concat!(stringify!($o), "\0")).map(|p| std::mem::transmute::<Ptr, unsafe extern "C" fn($($b),*) $(-> $q)?>(p)),)*
                } })
            }
        }
    };
}
functions! {
    g_free: fn(Ptr),
    g_idle_add: fn(unsafe extern "C" fn(Ptr) -> c_int, Ptr) -> c_uint,
    g_main_loop_new: fn(Ptr, c_int) -> Ptr,
    g_main_loop_run: fn(Ptr),
    g_date_time_to_unix: fn(Ptr) -> i64,
    g_signal_connect_data: fn(Ptr, Text, Ptr, Ptr, Ptr, c_int) -> u64,
    gtk_init_check: fn(Ptr, Ptr) -> c_int,
    gtk_window_new: fn(c_int) -> Ptr,
    gtk_window_set_title: fn(Ptr, Text),
    gtk_window_set_default_size: fn(Ptr, c_int, c_int),
    gtk_window_present: fn(Ptr),
    webkit_web_view_get_settings: fn(Ptr) -> Ptr,
    webkit_web_view_load_uri: fn(Ptr, Text),
    webkit_web_view_evaluate_javascript: fn(Ptr, Text, isize, Text, Text, Ptr, Ready, Ptr),
    webkit_web_view_evaluate_javascript_finish: fn(Ptr, Ptr, *mut Ptr) -> Ptr,
    webkit_settings_set_user_agent: fn(Ptr, Text),
    webkit_settings_set_javascript_can_open_windows_automatically: fn(Ptr, c_int),
    webkit_cookie_manager_add_cookie: fn(Ptr, Ptr, Ptr, Ready, Ptr),
    webkit_cookie_manager_get_cookies: fn(Ptr, Text, Ptr, Ready, Ptr),
    webkit_cookie_manager_get_cookies_finish: fn(Ptr, Ptr, *mut Ptr) -> *mut List,
    webkit_navigation_policy_decision_get_navigation_action: fn(Ptr) -> Ptr,
    webkit_navigation_action_get_request: fn(Ptr) -> Ptr,
    webkit_uri_request_get_uri: fn(Ptr) -> Text,
    webkit_response_policy_decision_is_mime_type_supported: fn(Ptr) -> c_int,
    webkit_policy_decision_use: fn(Ptr),
    webkit_policy_decision_ignore: fn(Ptr),
    webkit_permission_request_deny: fn(Ptr),
    webkit_download_cancel: fn(Ptr),
    jsc_value_to_string: fn(Ptr) -> *mut c_char,
    soup_cookie_new: fn(Text, Text, Text, Text, c_int) -> Ptr,
    soup_cookie_set_secure: fn(Ptr, c_int),
    soup_cookie_set_same_site_policy: fn(Ptr, c_int),
    soup_cookie_get_name: fn(Ptr) -> Text,
    soup_cookie_get_value: fn(Ptr) -> Text,
    soup_cookie_get_domain: fn(Ptr) -> Text,
    soup_cookie_get_path: fn(Ptr) -> Text,
    soup_cookie_get_expires: fn(Ptr) -> Ptr,
    ?
    gtk_container_add: fn(Ptr, Ptr),
    gtk_widget_show_all: fn(Ptr),
    gtk_window_set_position: fn(Ptr, c_int),
    webkit_web_context_new_ephemeral: fn() -> Ptr,
    webkit_web_context_get_cookie_manager: fn(Ptr) -> Ptr,
    webkit_web_view_new_with_context: fn(Ptr) -> Ptr,
    gtk_window_set_child: fn(Ptr, Ptr),
    webkit_network_session_new_ephemeral: fn() -> Ptr,
    webkit_network_session_get_cookie_manager: fn(Ptr) -> Ptr,
    webkit_web_view_get_type: fn() -> usize,
    webkit_cookie_manager_get_all_cookies: fn(Ptr, Ptr, Ready, Ptr),
    webkit_cookie_manager_get_all_cookies_finish: fn(Ptr, Ptr, *mut Ptr) -> *mut List,
}

#[repr(C)]
struct List {
    data: Ptr,
    next: *mut List,
}

struct App {
    g: Gtk,
    window: Ptr,
    view: Ptr,
    cookies: Ptr,
}

unsafe impl Send for App {}
unsafe impl Sync for App {}
static APP: OnceLock<App> = OnceLock::new();
fn app() -> &'static App {
    APP.get().expect("la ventana ya está")
}

fn say(message: &Value) {
    let mut out = std::io::stdout().lock();
    if writeln!(out, "{message}").and_then(|()| out.flush()).is_err() {
        std::process::exit(0);
    }
}

fn text(s: &str) -> CString {
    CString::new(s.replace('\0', "")).unwrap_or_default()
}

unsafe fn read(s: Text) -> String {
    if s.is_null() { String::new() } else { unsafe { CStr::from_ptr(s) }.to_string_lossy().into_owned() }
}

fn library() -> Option<Gtk> {
    LIBRARIES.iter().enumerate().find_map(|(i, name)| {
        let lib = unsafe { libc::dlopen(name.as_ptr(), libc::RTLD_NOW | libc::RTLD_LOCAL) };
        if lib.is_null() { None } else { Gtk::load(lib, i == 1) }
    })
}

fn run() -> i32 {
    let mut first = String::new();
    let _ = std::io::stdin().read_line(&mut first);
    let first = json::object(first.as_bytes());
    let Some(g) = library() else { return 3 };
    unsafe {
        if (g.gtk_init_check)(null_mut(), null_mut()) == 0 {
            return 3;
        }
        let Some((source, cookies, view)) = create(&g) else { return 3 };
        let settings = (g.webkit_web_view_get_settings)(view);
        (g.webkit_settings_set_user_agent)(settings, text(&first.text("agent")).as_ptr());
        (g.webkit_settings_set_javascript_can_open_windows_automatically)(settings, 0);
        let window = (g.gtk_window_new)(0);
        (g.gtk_window_set_title)(window, text(&first.text("title")).as_ptr());
        (g.gtk_window_set_default_size)(window, SIZE.0, SIZE.1);
        if let Some(center) = g.gtk_window_set_position {
            center(window, 1);
        }
        match (g.gtk_container_add, g.gtk_window_set_child) {
            (Some(add), _) if !g.four => add(window, view),
            (_, Some(set)) => set(window, view),
            _ => return 3,
        }
        let on = |who: Ptr, name: &CStr, f: Ptr| _ = (g.g_signal_connect_data)(who, name.as_ptr(), f, null_mut(), null_mut(), 0);
        on(window, c"destroy", closed as *const () as Ptr);
        on(view, c"decide-policy", decide as *const () as Ptr);
        on(view, c"context-menu", no_menu as *const () as Ptr);
        on(view, c"permission-request", no_permission as *const () as Ptr);
        on(view, c"web-process-terminated", crashed as *const () as Ptr);
        on(source, c"download-started", no_download as *const () as Ptr);
        let forever = (g.g_main_loop_new)(null_mut(), 0);
        let (add, start) = (g.g_idle_add, g.g_main_loop_run);
        let _ = APP.set(App { g, window, view, cookies });
        std::thread::spawn(move || {
            for line in std::io::stdin().lock().lines() {
                let Ok(line) = line else { break };
                add(order, Box::into_raw(Box::new(line)).cast());
            }
            std::process::exit(0);
        });
        say(&json!({ "method": "LinkTok.ready" }));
        start(forever);
    }
    0
}

unsafe fn create(g: &Gtk) -> Option<(Ptr, Ptr, Ptr)> {
    unsafe {
        if !g.four {
            let context = g.webkit_web_context_new_ephemeral?();
            return Some((context, g.webkit_web_context_get_cookie_manager?(context), g.webkit_web_view_new_with_context?(context)));
        }

        type New = unsafe extern "C" fn(usize, Text, ...) -> Ptr;
        let new = libc::dlsym(libc::RTLD_DEFAULT, c"g_object_new".as_ptr());
        let new = if new.is_null() {
            libc::dlsym(libc::dlopen(c"libgobject-2.0.so.0".as_ptr(), libc::RTLD_NOW), c"g_object_new".as_ptr())
        } else {
            new
        };
        if new.is_null() {
            return None;
        }
        let new = std::mem::transmute::<Ptr, New>(new);
        let session = g.webkit_network_session_new_ephemeral?();
        let view = new(g.webkit_web_view_get_type?(), c"network-session".as_ptr(), session, null::<c_char>());
        Some((session, g.webkit_network_session_get_cookie_manager?(session), view))
    }
}

unsafe extern "C" fn order(line: Ptr) -> c_int {
    let line = unsafe { Box::from_raw(line.cast::<String>()) };
    let m = json::object(line.as_bytes());
    let (id, p, a) = (m.big("id"), m.at("params"), app());
    let g = &a.g;
    unsafe {
        match m.str_or("method", "") {
            "Storage.setCookies" => {
                let cookies = p.list("cookies");
                if cookies.is_empty() {
                    say(&json!({ "id": id, "result": {} }));
                }
                for (i, c) in cookies.iter().enumerate() {
                    let [name, value, domain, path] = ["name", "value", "domain", "path"].map(|k| text(&c.text(k)));
                    let cookie = (g.soup_cookie_new)(name.as_ptr(), value.as_ptr(), domain.as_ptr(), path.as_ptr(), -1);
                    (g.soup_cookie_set_secure)(cookie, 1);
                    (g.soup_cookie_set_same_site_policy)(cookie, 0);
                    let last = i + 1 == cookies.len();
                    (g.webkit_cookie_manager_add_cookie)(a.cookies, cookie, null_mut(), added, (if last { id } else { 0 }) as Ptr);
                }
            }
            "Storage.getCookies" => match (g.webkit_cookie_manager_get_all_cookies, g.webkit_cookie_manager_get_all_cookies_finish) {
                (Some(all), Some(_)) => all(a.cookies, null_mut(), listed, id as Ptr),
                _ => (g.webkit_cookie_manager_get_cookies)(a.cookies, c"https://www.tiktok.com/".as_ptr(), null_mut(), listed, id as Ptr),
            },
            "Page.navigate" => {
                (g.webkit_web_view_load_uri)(a.view, text(&p.text("url")).as_ptr());
                say(&json!({ "id": id, "result": {} }));
            }
            "Runtime.evaluate" => {
                let code = text(&p.text("expression"));
                (g.webkit_web_view_evaluate_javascript)(a.view, code.as_ptr(), -1, null(), null(), null_mut(), evaluated, id as Ptr);
            }
            "LinkTok.show" => {
                if let Some(all) = g.gtk_widget_show_all.filter(|_| !g.four) {
                    all(a.window);
                }
                (g.gtk_window_present)(a.window);
            }
            "Browser.close" => std::process::exit(0),
            _ => {}
        }
    }
    0
}

unsafe extern "C" fn added(_: Ptr, _: Ptr, id: Ptr) {
    if !id.is_null() {
        say(&json!({ "id": id as i64, "result": {} }));
    }
}

unsafe extern "C" fn listed(manager: Ptr, result: Ptr, id: Ptr) {
    let (g, mut error, mut all) = (&app().g, null_mut(), Vec::new());
    unsafe {
        let finish = g.webkit_cookie_manager_get_all_cookies.and(g.webkit_cookie_manager_get_all_cookies_finish);
        let mut at = finish.unwrap_or(g.webkit_cookie_manager_get_cookies_finish)(manager, result, &mut error);
        while !at.is_null() {
            let c = (*at).data;
            let expires = (g.soup_cookie_get_expires)(c);
            all.push(json!({
                "name": read((g.soup_cookie_get_name)(c)),
                "value": read((g.soup_cookie_get_value)(c)),
                "domain": read((g.soup_cookie_get_domain)(c)),
                "path": read((g.soup_cookie_get_path)(c)),
                "session": expires.is_null(),
                "expires": if expires.is_null() { 0 } else { (g.g_date_time_to_unix)(expires) },
            }));
            at = (*at).next;
        }
    }
    say(&json!({ "id": id as i64, "result": { "cookies": all } }));
}

unsafe extern "C" fn evaluated(view: Ptr, result: Ptr, id: Ptr) {
    let (g, mut error) = (&app().g, null_mut());
    let value = unsafe {
        let v = (g.webkit_web_view_evaluate_javascript_finish)(view, result, &mut error);
        if v.is_null() {
            String::new()
        } else {
            let s = (g.jsc_value_to_string)(v);
            let value = read(s);
            (g.g_free)(s.cast());
            value
        }
    };
    say(&json!({ "id": id as i64, "result": { "result": { "value": value } } }));
}

unsafe extern "C" fn decide(_: Ptr, decision: Ptr, kind: c_int, _: Ptr) -> c_int {
    let g = &app().g;
    unsafe {
        let ok = match kind {
            0 => {
                let action = (g.webkit_navigation_policy_decision_get_navigation_action)(decision);
                allowed(&read((g.webkit_uri_request_get_uri)((g.webkit_navigation_action_get_request)(action))), false)
            }
            2 => (g.webkit_response_policy_decision_is_mime_type_supported)(decision) != 0,
            _ => false,
        };
        if ok { (g.webkit_policy_decision_use)(decision) } else { (g.webkit_policy_decision_ignore)(decision) }
    }
    1
}

unsafe extern "C" fn no_menu() -> c_int {
    1
}

unsafe extern "C" fn no_permission(_: Ptr, request: Ptr, _: Ptr) -> c_int {
    unsafe { (app().g.webkit_permission_request_deny)(request) };
    1
}

unsafe extern "C" fn no_download(_: Ptr, download: Ptr, _: Ptr) {
    unsafe { (app().g.webkit_download_cancel)(download) };
}

unsafe extern "C" fn crashed() {
    say(&json!({ "method": "Inspector.targetCrashed" }));
}

unsafe extern "C" fn closed() {
    std::process::exit(0);
}

pub fn install_command() -> Option<String> {
    let known = |program: &str, args: &[&str]| {
        let mut c = std::process::Command::new(program);
        c.args(args).stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null()).status().is_ok_and(|s| s.success())
    };
    let there = |package: &str| match package {
        p if p.starts_with("lib") => known("apt-cache", &["show", p]),
        p => known("pacman", &["-Si", p]),
    };
    command_for(&std::fs::read_to_string("/etc/os-release").unwrap_or_default(), there)
}

fn command_for(release: &str, there: impl Fn(&str) -> bool) -> Option<String> {
    let value = |key: &str| {
        let line = release.lines().find_map(|l| l.strip_prefix(key)?.strip_prefix('='));
        line.unwrap_or_default().trim_matches('"').to_owned()
    };
    let id = value("ID");
    let like = format!("{id} {}", value("ID_LIKE"));
    let is = |names: &[&str]| like.split_whitespace().any(|s| names.contains(&s));
    let version = value("VERSION_ID").parse::<f32>().unwrap_or(f32::MAX);
    let pick = |order: &str, packages: [&str; 2], asks: bool| {
        let name = packages.into_iter().find(|p| !asks || there(p)).unwrap_or(packages[0]);
        Some(format!("sudo {order} {name}"))
    };
    if is(&["debian", "ubuntu"]) {
        let old = (id == "debian" && version < 12.0) || (id == "ubuntu" && version < 22.0);
        return if old { None } else { pick("apt install", ["libwebkit2gtk-4.1-0", "libwebkitgtk-6.0-4"], true) };
    }
    if id == "fedora" {
        return if version < 37.0 { None } else { pick("dnf install", ["webkit2gtk4.1", "webkitgtk6.0"], false) };
    }
    if is(&["arch"]) {
        return pick("pacman -S", ["webkit2gtk-4.1", "webkitgtk-6.0"], true);
    }
    if is(&["suse", "opensuse"]) {
        return pick("zypper install", ["libwebkit2gtk-4_1-0", "libwebkitgtk-6_0-4"], false);
    }
    None
}

#[cfg(test)]
mod tests {
    use super::command_for;

    #[test]
    fn la_orden_de_cada_distribucion() {
        let ask = |release: &str| command_for(release, |_| true).unwrap_or_default();
        assert_eq!(ask("NAME=\"Ubuntu\"\nID=ubuntu\nID_LIKE=debian\nVERSION_ID=\"24.04\""), "sudo apt install libwebkit2gtk-4.1-0");
        assert_eq!(ask("ID=linuxmint\nID_LIKE=\"ubuntu debian\"\nVERSION_ID=\"22\""), "sudo apt install libwebkit2gtk-4.1-0");
        assert_eq!(ask("ID=ubuntu\nID_LIKE=debian\nVERSION_ID=\"20.04\""), "");
        assert_eq!(ask("ID=debian\nVERSION_ID=\"11\""), "");
        assert_eq!(ask("ID=debian"), "sudo apt install libwebkit2gtk-4.1-0");
        assert_eq!(ask("ID=fedora\nVERSION_ID=43"), "sudo dnf install webkit2gtk4.1");
        assert_eq!(ask("ID=manjaro\nID_LIKE=arch"), "sudo pacman -S webkit2gtk-4.1");
        assert_eq!(ask("ID=\"opensuse-tumbleweed\"\nID_LIKE=\"opensuse suse\""), "sudo zypper install libwebkit2gtk-4_1-0");
        assert_eq!(ask("ID=nixos"), "");
        let new = |p: &str| p.contains("6.0");
        assert_eq!(command_for("ID=debian\nVERSION_ID=15", new).unwrap(), "sudo apt install libwebkitgtk-6.0-4");
        assert_eq!(command_for("ID=arch", |_| false).unwrap(), "sudo pacman -S webkit2gtk-4.1");
    }
}
