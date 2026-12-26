use crate::draw::{self, BG, Canvas, DIM, HOVER, LINE, MUTE, RED, RED_HOVER, Rect, SURFACE, TEXT, Weight};
use crate::text::{T, decimal, error, fill, tr};
use crate::win::{self, wide};
use crate::work::{self, Place, Plan, Step};
use lk_update::Error;
use std::cell::RefCell;
use std::ptr::{null, null_mut};
use std::sync::atomic::{AtomicBool, Ordering::Relaxed};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use windows_sys::Win32::Foundation::*;
use windows_sys::Win32::Graphics::Dwm::*;
use windows_sys::Win32::Graphics::Gdi::*;
use windows_sys::Win32::System::LibraryLoader::{GetModuleHandleW, GetProcAddress};
use windows_sys::Win32::UI::Controls::{MARGINS, WM_MOUSELEAVE};
use windows_sys::Win32::UI::Input::KeyboardAndMouse::*;
use windows_sys::Win32::UI::WindowsAndMessaging::*;

const W: f32 = 520.0;
const H: f32 = 430.0;
const CLASS: &str = "LinkTokInstalador";
const WAKE: u32 = WM_APP + 1;

#[derive(Clone, Copy, PartialEq)]
pub enum Job {
    Install,
    Uninstall,
}

enum Outcome {
    Done,
    Busy,
}

#[derive(Default)]
struct Report {
    plan: Option<Result<Arc<Plan>, Error>>,
    step: Option<Step>,
    end: Option<Result<Outcome, Error>>,
    no_component: bool,
}

#[derive(Clone, PartialEq)]
enum Screen {
    Home,
    Working,
    Running,
    Done,
    Error(Error),
    AskUninstall,
    Gone,
}

#[derive(Clone, Copy, PartialEq, Debug)]
enum Id {
    Main,
    Link,
    Check,
    Minimize,
    Close,
}

enum Then {
    Nothing,
    Quit,
    Minimize,
    Hide,
}

struct App {
    hwnd: HWND,
    place: Place,
    job: Job,
    screen: Screen,
    canvas: Canvas,
    widgets: Vec<(Id, Rect)>,
    hover: Option<Id>,
    pressed: Option<Id>,
    focus: Option<Id>,
    desktop: bool,
    wipe: bool,
    report: Arc<Mutex<Report>>,
    plan: Option<Arc<Plan>>,
    component: bool,
    no_component: bool,
    cancel: Arc<AtomicBool>,
    leaving: bool,
    bar: f32,
    sample: (Instant, u64),
    speed: f64,
    moved: (Instant, u64),
    #[cfg(feature = "pruebas")]
    acts: (Vec<String>, Instant),
}

thread_local!(static APP: RefCell<Option<App>> = const { RefCell::new(None) });

pub fn run(job: Job, place: Place) {
    unsafe {
        let class = wide(CLASS);
        let title = wide(if job == Job::Install { "LinkTok" } else { tr(T::AskUninstall) });
        let other = FindWindowW(class.as_ptr(), null());
        if !other.is_null() && !cfg!(feature = "pruebas") {
            ShowWindow(other, SW_RESTORE);
            SetForegroundWindow(other);
            return;
        }
        draw::load_fonts();
        let me = GetModuleHandleW(null());
        let icon = |size| LoadImageW(me, 1 as _, IMAGE_ICON, size, size, 0);
        RegisterClassExW(&WNDCLASSEXW {
            cbSize: size_of::<WNDCLASSEXW>() as u32,
            style: CS_DROPSHADOW,
            lpfnWndProc: Some(proc),
            hInstance: me,
            hIcon: icon(GetSystemMetrics(SM_CXICON)),
            hIconSm: icon(GetSystemMetrics(SM_CXSMICON)),
            hCursor: LoadCursorW(null_mut(), IDC_ARROW),
            lpszClassName: class.as_ptr(),
            ..Default::default()
        });
        let style = WS_POPUP | WS_CAPTION | WS_SYSMENU | WS_MINIMIZEBOX;
        let mut at = POINT::default();
        GetCursorPos(&mut at);
        let hwnd = CreateWindowExW(0, class.as_ptr(), title.as_ptr(), style, at.x, at.y, 100, 100, null_mut(), null_mut(), me, null());
        if hwnd.is_null() {
            return;
        }
        let scale = scale_of(hwnd);
        let (w, h) = ((W * scale).round() as i32, (H * scale).round() as i32);
        let installed = place.installed();
        let app = App {
            hwnd,
            desktop: installed.is_none() || place.on_desktop(),
            place,
            job,
            screen: if job == Job::Install { Screen::Home } else { Screen::AskUninstall },
            canvas: Canvas::new(w, h, scale),
            widgets: Vec::new(),
            hover: None,
            pressed: None,
            focus: None,
            wipe: false,
            report: Arc::default(),
            plan: None,
            component: job == Job::Install && work::needs_component(),
            no_component: false,
            cancel: Arc::default(),
            leaving: false,
            bar: 0.0,
            sample: (Instant::now(), 0),
            speed: 0.0,
            moved: (Instant::now(), 0),
            #[cfg(feature = "pruebas")]
            acts: (lk_update::test_var("ACTOS").map(|s| s.split('|').map(String::from).collect()).unwrap_or_default(), Instant::now()),
        };
        if job == Job::Install {
            app.look();
        }
        APP.set(Some(app));
        let mut m = MONITORINFO { cbSize: size_of::<MONITORINFO>() as u32, ..Default::default() };
        GetMonitorInfoW(MonitorFromWindow(hwnd, MONITOR_DEFAULTTONEAREST), &mut m);
        let area = m.rcWork;
        let (x, y) = ((area.left + area.right - w) / 2, (area.top + area.bottom - h) / 2);
        for (what, value) in [(DWMWA_WINDOW_CORNER_PREFERENCE, DWMWCP_ROUND as u32), (DWMWA_BORDER_COLOR, HOVER)] {
            DwmSetWindowAttribute(hwnd, what as u32, (&raw const value).cast(), 4);
        }
        DwmExtendFrameIntoClientArea(hwnd, &MARGINS { cyBottomHeight: 1, ..Default::default() });
        SetWindowPos(hwnd, null_mut(), x, y.max(area.top), w, h, SWP_FRAMECHANGED | SWP_NOZORDER);
        ShowWindow(hwnd, SW_SHOW);
        SetForegroundWindow(hwnd);
        SetTimer(hwnd, 1, 16, None);
        let mut msg = MSG::default();
        while GetMessageW(&mut msg, null_mut(), 0, 0) > 0 {
            TranslateMessage(&msg);
            DispatchMessageW(&msg);
        }
    }
}

fn scale_of(h: HWND) -> f32 {
    if let Some(s) = lk_update::test_var("ESCALA").and_then(|s| s.parse().ok()) {
        return s;
    }
    unsafe {
        let dpi = match GetProcAddress(GetModuleHandleW(wide("user32.dll").as_ptr()), c"GetDpiForWindow".as_ptr().cast()) {
            Some(f) => std::mem::transmute::<unsafe extern "system" fn() -> isize, unsafe extern "system" fn(HWND) -> u32>(f)(h),
            None => {
                let dc = GetDC(h);
                let d = GetDeviceCaps(dc, LOGPIXELSX as i32) as u32;
                ReleaseDC(h, dc);
                d
            }
        };
        dpi.clamp(96, 480) as f32 / 96.0
    }
}

unsafe extern "system" fn proc(h: HWND, msg: u32, w: WPARAM, l: LPARAM) -> LRESULT {
    let with = |f: &mut dyn FnMut(&mut App) -> Then| {
        let then = APP.with(|a| a.try_borrow_mut().ok().and_then(|mut a| a.as_mut().map(f)));
        unsafe {
            match then {
                Some(Then::Quit) => drop(DestroyWindow(h)),
                Some(Then::Minimize) => drop(ShowWindow(h, SW_MINIMIZE)),
                Some(Then::Hide) => drop(ShowWindow(h, SW_HIDE)),
                _ => {}
            }
        }
    };
    let at = |a: &App| ((l & 0xffff) as i16 as f32 / a.canvas.scale, (l >> 16 & 0xffff) as i16 as f32 / a.canvas.scale);
    unsafe {
        match msg {
            WM_NCCALCSIZE if w != 0 => return 0,
            WM_NCACTIVATE => return DefWindowProcW(h, msg, w, -1),
            WM_NCHITTEST => {
                let mut p = POINT { x: (l & 0xffff) as i16 as i32, y: (l >> 16 & 0xffff) as i16 as i32 };
                ScreenToClient(h, &mut p);
                let mut over = false;
                with(&mut |a| {
                    let k = a.canvas.scale;
                    over = a.find(p.x as f32 / k, p.y as f32 / k).is_some();
                    Then::Nothing
                });
                return if over { HTCLIENT } else { HTCAPTION } as LRESULT;
            }
            WM_ERASEBKGND => return 1,
            WM_PAINT => {
                let mut ps = PAINTSTRUCT::default();
                let dc = BeginPaint(h, &mut ps);
                with(&mut |a| {
                    a.paint();
                    BitBlt(dc, 0, 0, a.canvas.w, a.canvas.h, a.canvas.dc, 0, 0, SRCCOPY);
                    Then::Nothing
                });
                EndPaint(h, &ps);
                return 0;
            }
            WM_TIMER | WAKE => {
                with(&mut |a| a.tick());
                return 0;
            }
            WM_DPICHANGED => {
                let r = &*(l as *const RECT);
                let (w, h2) = (r.right - r.left, r.bottom - r.top);
                with(&mut |a| {
                    a.canvas = Canvas::new(w, h2, w as f32 / W);
                    a.redraw();
                    Then::Nothing
                });
                SetWindowPos(h, null_mut(), r.left, r.top, w, h2, SWP_NOZORDER | SWP_NOACTIVATE);
                return 0;
            }
            WM_MOUSEMOVE => {
                let mut t =
                    TRACKMOUSEEVENT { cbSize: size_of::<TRACKMOUSEEVENT>() as u32, dwFlags: TME_LEAVE, hwndTrack: h, dwHoverTime: 0 };
                TrackMouseEvent(&mut t);
                with(&mut |a| {
                    let (x, y) = at(a);
                    a.point(a.find(x, y))
                });
                return 0;
            }
            WM_MOUSELEAVE => {
                with(&mut |a| a.point(None));
                return 0;
            }
            WM_SETCURSOR if l & 0xffff == HTCLIENT as isize => {
                let mut hand = false;
                with(&mut |a| {
                    hand = matches!(a.hover, Some(Id::Main | Id::Link | Id::Check));
                    Then::Nothing
                });
                SetCursor(LoadCursorW(null_mut(), if hand { IDC_HAND } else { IDC_ARROW }));
                return 1;
            }
            WM_LBUTTONDOWN => {
                SetCapture(h);
                with(&mut |a| {
                    let (x, y) = at(a);
                    (a.pressed, a.focus) = (a.find(x, y), None);
                    a.redraw();
                    Then::Nothing
                });
                return 0;
            }
            WM_LBUTTONUP => {
                ReleaseCapture();
                with(&mut |a| {
                    let (x, y) = at(a);
                    let on = a.pressed.take().filter(|p| a.find(x, y) == Some(*p));
                    a.redraw();
                    on.map_or(Then::Nothing, |i| a.press(i))
                });
                return 0;
            }
            WM_KEYDOWN => {
                let shift = GetKeyState(VK_SHIFT as i32) < 0;
                with(&mut |a| a.key(w as u16, shift));
                return 0;
            }
            WM_CLOSE => {
                with(&mut |a| a.press(Id::Close));
                return 0;
            }
            WM_DESTROY => {
                PostQuitMessage(0);
                return 0;
            }
            _ => {}
        }
        DefWindowProcW(h, msg, w, l)
    }
}

impl App {
    fn redraw(&self) {
        unsafe { InvalidateRect(self.hwnd, null(), 0) };
    }

    fn show(&mut self, s: Screen) {
        self.screen = s;
        (self.hover, self.focus) = (None, None);
        self.redraw();
    }

    fn find(&self, x: f32, y: f32) -> Option<Id> {
        self.widgets.iter().find(|w| w.1.has(x, y)).map(|w| w.0)
    }

    fn point(&mut self, on: Option<Id>) -> Then {
        if self.hover != on {
            self.hover = on;
            self.redraw();
        }
        Then::Nothing
    }

    fn key(&mut self, key: u16, shift: bool) -> Then {
        match key {
            VK_TAB => {
                let all: Vec<Id> = self.widgets.iter().map(|w| w.0).filter(|i| !matches!(i, Id::Minimize | Id::Close)).collect();
                if !all.is_empty() {
                    let n = all.len();
                    self.focus = Some(match self.focus.and_then(|f| all.iter().position(|i| *i == f)) {
                        Some(i) => all[(i + if shift { n - 1 } else { 1 }) % n],
                        None => all[0],
                    });
                    self.redraw();
                }
                Then::Nothing
            }
            VK_RETURN | VK_SPACE => {
                let id = self.focus.or((key == VK_RETURN).then_some(Id::Main));
                id.filter(|i| self.widgets.iter().any(|w| w.0 == *i)).map_or(Then::Nothing, |i| self.press(i))
            }
            VK_ESCAPE => self.press(Id::Close),
            _ => Then::Nothing,
        }
    }

    fn press(&mut self, id: Id) -> Then {
        match (id, &self.screen) {
            (Id::Minimize, _) => return Then::Minimize,
            (Id::Close, Screen::Working) => {
                self.cancel.store(true, Relaxed);
                self.leaving = true;
                return Then::Hide;
            }
            (Id::Close, _) => return Then::Quit,
            (Id::Check, Screen::AskUninstall) => self.wipe = !self.wipe,
            (Id::Check, _) => self.desktop = !self.desktop,
            (Id::Main, Screen::Home | Screen::AskUninstall) => self.work(false),
            (Id::Main, Screen::Running) => self.work(true),
            (Id::Main, Screen::Error(Error::TooOld(_) | Error::NoPackage)) => return Then::Quit,
            (Id::Main, Screen::Error(_)) => self.work(false),
            (Id::Main, Screen::Done) => {
                let exe = self.place.exe();
                if win::launch(&exe).is_ok() {
                    return Then::Quit;
                }
                self.show(Screen::Error(Error::Disk(format!("{} no abre", exe.display()))));
            }
            (Id::Main, Screen::Gone) => return Then::Quit,
            (Id::Main, Screen::Working) => {}
            (Id::Link, Screen::Home) => {
                self.job = Job::Uninstall;
                self.show(Screen::AskUninstall);
            }
            (Id::Link, Screen::Working) => self.cancel.store(true, Relaxed),
            (Id::Link, _) => return Then::Quit,
        }
        self.redraw();
        Then::Nothing
    }

    fn look(&self) {
        let (report, hwnd) = (self.report.clone(), self.hwnd as isize);
        std::thread::spawn(move || {
            let p = work::look().map(Arc::new);
            report.lock().unwrap().plan = Some(p);
            unsafe { PostMessageW(hwnd as HWND, WAKE, 0, 0) };
        });
    }

    fn work(&mut self, close: bool) {
        self.cancel = Arc::default();
        self.report = Arc::default();
        (self.bar, self.speed) = (0.0, 0.0);
        self.sample = (Instant::now(), 0);
        self.moved = (Instant::now(), 0);
        self.show(Screen::Working);
        let (report, cancel, hwnd) = (self.report.clone(), self.cancel.clone(), self.hwnd as isize);
        let (place, job, plan, desktop, wipe) = (self.place.clone(), self.job, self.plan.clone(), self.desktop, self.wipe);
        std::thread::spawn(move || {
            let go = || -> Result<Outcome, Error> {
                let busy = win::running(&place.dir);
                if !busy.is_empty() {
                    if !close {
                        return Ok(Outcome::Busy);
                    }
                    if !win::close(&busy) {
                        return Err(Error::Disk("LinkTok sigue abierto".into()));
                    }
                }
                if job == Job::Uninstall {
                    return work::uninstall(&place, wipe).map(|()| Outcome::Done);
                }
                let plan = match plan {
                    Some(p) => p,
                    None => {
                        let p = Arc::new(work::look()?);
                        report.lock().unwrap().plan = Some(Ok(p.clone()));
                        p
                    }
                };
                work::install(&plan, &place, desktop, &mut |s| {
                    report.lock().unwrap().step = Some(s);
                    !cancel.load(Relaxed)
                })?;
                if work::needs_component() {
                    report.lock().unwrap().step = Some(Step::Component);
                    let r = work::component(&mut |_| true);
                    report.lock().unwrap().no_component = r.is_err();
                }
                Ok(Outcome::Done)
            };
            let r = go();
            report.lock().unwrap().end = Some(r);
            unsafe { PostMessageW(hwnd as HWND, WAKE, 0, 0) };
        });
    }

    fn tick(&mut self) -> Then {
        let (plan, end, step) = {
            let mut r = self.report.lock().unwrap();
            self.no_component = r.no_component;
            (r.plan.take(), r.end.take(), r.step)
        };
        match plan {
            Some(Ok(p)) => {
                self.plan = Some(p);
                self.redraw();
            }
            Some(Err(e @ (Error::TooOld(_) | Error::NoPackage))) if self.screen == Screen::Home && self.place.installed().is_none() => {
                self.show(Screen::Error(e))
            }
            _ => {}
        }
        if let Some(end) = end {
            if self.leaving {
                return Then::Quit;
            }
            let next = match end {
                Ok(Outcome::Busy) => Screen::Running,
                Ok(Outcome::Done) if self.job == Job::Install => Screen::Done,
                Ok(Outcome::Done) => Screen::Gone,
                Err(Error::Cancelled) => Screen::Home,
                Err(e) => {
                    if !matches!(e, Error::Offline(_) | Error::NoSpace(_)) {
                        self.plan = None;
                    }
                    Screen::Error(e)
                }
            };
            self.show(next);
        }
        if self.screen == Screen::Working {
            let (goal, done) = match step {
                Some(Step::Downloading { done, total }) => (0.9 * done as f32 / total.max(1) as f32, done),
                Some(Step::Unpacking { done, total }) => (0.9 + 0.08 * done as f32 / total.max(1) as f32, 0),
                Some(Step::Placing | Step::Component) => (1.0, 0),
                None => (0.0, 0),
            };
            self.bar += (goal - self.bar) * 0.18;
            let now = Instant::now();
            if self.moved.1 != done {
                self.moved = (now, done);
            }
            let past = now - self.sample.0;
            if past > Duration::from_millis(400) && done >= self.sample.1 {
                let v = (done - self.sample.1) as f64 / past.as_secs_f64();
                self.speed = if self.speed == 0.0 { v } else { self.speed * 0.7 + v * 0.3 };
                self.sample = (now, done);
            }
            self.redraw();
        }

        #[cfg(feature = "pruebas")]
        return self.act();
        #[cfg(not(feature = "pruebas"))]
        Then::Nothing
    }

    #[cfg(feature = "pruebas")]
    fn act(&mut self) -> Then {
        if Instant::now() < self.acts.1 || self.acts.0.is_empty() {
            return Then::Nothing;
        }
        let a = self.acts.0[0].clone();
        let (what, with) = a.split_once(':').unwrap_or((&a, ""));
        let id = match what {
            "main" => Some(Id::Main),
            "link" => Some(Id::Link),
            "check" => Some(Id::Check),
            "close" => Some(Id::Close),
            _ => None,
        };
        let name = match self.screen {
            Screen::Home => "home",
            Screen::Working => "working",
            Screen::Running => "running",
            Screen::Done => "done",
            Screen::Error(_) => "error",
            Screen::AskUninstall => "ask",
            Screen::Gone => "gone",
        };
        if what == "hasta" && with != name {
            return Then::Nothing;
        }
        self.acts.0.remove(0);
        self.acts.1 = Instant::now() + Duration::from_millis(if what == "espera" { with.parse().unwrap_or(500) } else { 120 });
        match what {
            "captura" => {
                self.paint();
                self.canvas.save(with);
            }
            "tab" => return self.key(VK_TAB, false),
            _ => {}
        }
        id.map_or(Then::Nothing, |i| self.press(i))
    }

    fn paint(&mut self) {
        self.widgets.clear();
        self.canvas.clear(BG);
        let screen = self.screen.clone();
        match &screen {
            Screen::Home => self.home(),
            Screen::Working => self.working(),
            Screen::Running => {
                self.head(tr(T::Running), tr(T::RunningDetail));
                self.button(270.0, tr(T::CloseIt));
                self.link(332.0, tr(T::Cancel));
            }
            Screen::Done => {
                self.head(tr(T::Done), tr(if self.no_component { T::NoWebView } else { T::DoneDetail }));
                self.button(270.0, tr(T::Open));
                self.link(332.0, tr(T::Close));
            }
            Screen::Gone => {
                self.head(tr(T::Gone), tr(T::GoneDetail));
                self.button(270.0, tr(T::Close));
            }
            Screen::AskUninstall => {
                self.head(tr(T::AskUninstall), "");
                self.check(208.0, tr(T::WipeData), self.wipe);
                self.canvas.text(tr(T::KeepData), Rect::new(70.0, 256.0, W - 140.0, 40.0), 12.5, Weight::Regular, MUTE, true);
                self.button(306.0, tr(T::Uninstall));
                self.link(364.0, tr(T::Cancel));
            }
            Screen::Error(e) => self.failed(e),
        }
        self.caption();
    }

    fn head(&mut self, title: &str, detail: &str) {
        self.canvas.logo(Rect::new(W / 2.0 - 40.0, 56.0, 80.0, 80.0));
        self.canvas.text(title, Rect::new(30.0, 154.0, W - 60.0, 40.0), 25.0, Weight::Semi, TEXT, true);
        self.canvas.text(detail, Rect::new(50.0, 194.0, W - 100.0, 44.0), 14.5, Weight::Regular, DIM, true);
    }

    fn home(&mut self) {
        let have = self.place.installed();
        let detail = have.as_ref().map_or(tr(T::Tagline).into(), |i| fill(T::Already, &[&i.version]));
        self.head("LinkTok", &detail);
        let newer = have.as_ref().is_some_and(|i| {
            self.plan.as_ref().is_some_and(|p| lk_update::Version::parse(p.version()) > lk_update::Version::parse(&i.version))
        });
        self.button(
            240.0,
            tr(if have.is_none() {
                T::Install
            } else if newer {
                T::Update
            } else {
                T::Reinstall
            }),
        );
        let also = self.component && self.plan.is_some();
        let up = |y: f32, by: f32| if also { y - by } else { y };
        self.check(up(304.0, 6.0), tr(T::DesktopIcon), self.desktop);
        let info = match &self.plan {
            Some(p) => {
                let kind = match p.package.id.as_str() {
                    "windows-x64-v3" => T::Bits64V3,
                    "windows-arm64" => T::Arm,
                    "windows-x86" => T::Bits32,
                    _ => T::Bits64,
                };
                let size = format!("{} MB", p.package.size.div_ceil(1 << 20));
                fill(T::ForThisPc, &[p.version(), &size, tr(kind)])
            }
            None => tr(T::Looking).into(),
        };
        self.canvas.text(&info, Rect::new(30.0, up(350.0, 18.0), W - 60.0, 20.0), 12.5, Weight::Regular, MUTE, true);
        if have.is_some() {
            self.link(up(376.0, 26.0), tr(T::Uninstall));
        } else {
            self.canvas.text(tr(T::OnlyYou), Rect::new(30.0, up(372.0, 20.0), W - 60.0, 20.0), 12.5, Weight::Regular, MUTE, true);
        }
        if also {
            self.canvas.text(tr(T::AlsoWebView), Rect::new(50.0, 386.0, W - 100.0, 36.0), 12.5, Weight::Regular, DIM, true);
        }
    }

    fn working(&mut self) {
        let step = self.report.lock().unwrap().step;
        let version = self.plan.as_ref().map_or(String::new(), |p| p.version().into());
        let cancelling = self.cancel.load(Relaxed);
        let (title, detail) = match step {
            _ if self.job == Job::Uninstall => (tr(T::Removing).to_string(), String::new()),
            Some(Step::Component) => (tr(T::WebView).into(), tr(T::WebViewDetail).into()),
            Some(Step::Placing) => (tr(T::Placing).into(), String::new()),
            _ if cancelling => (tr(T::Cancelling).into(), String::new()),
            None => (tr(T::Looking).into(), String::new()),
            Some(Step::Unpacking { .. }) => (tr(T::Placing).into(), String::new()),
            Some(Step::Downloading { done, total }) => {
                let mb = |n: u64| decimal(n as f64 / 1048576.0);
                let stuck = done < total && self.moved.0.elapsed() > Duration::from_secs(2);
                let title = if stuck { tr(T::Reconnecting).into() } else { fill(T::Downloading, &[&version]) };
                (title, fill(T::Progress, &[&mb(done), &mb(total), &decimal(if stuck { 0.0 } else { self.speed / 1048576.0 })]))
            }
        };
        self.canvas.logo(Rect::new(W / 2.0 - 40.0, 56.0, 80.0, 80.0));
        self.canvas.text(&title, Rect::new(30.0, 164.0, W - 60.0, 40.0), 18.0, Weight::Semi, TEXT, true);
        let bar = Rect::new(80.0, 222.0, W - 160.0, 8.0);
        self.canvas.round(bar, 4.0, HOVER, 1.0);
        if self.job == Job::Install {
            let w = bar.w * self.bar.clamp(0.0, 1.0);
            if w > 1.0 {
                self.canvas.round(Rect { w: w.max(8.0), ..bar }, 4.0, RED, 1.0);
            }
        }
        self.canvas.text(&detail, Rect::new(30.0, 246.0, W - 60.0, 20.0), 13.5, Weight::Regular, DIM, true);
        if self.job == Job::Install && !cancelling && !matches!(step, Some(Step::Placing | Step::Component)) {
            self.link(332.0, tr(T::Cancel));
        }
    }

    fn failed(&mut self, e: &Error) {
        let c = &mut self.canvas;
        c.round(Rect::new(W / 2.0 - 32.0, 60.0, 64.0, 64.0), 32.0, RED, 0.16);
        c.stroke(&[(W / 2.0, 78.0), (W / 2.0, 96.0)], 5.0, RED);
        c.stroke(&[(W / 2.0, 106.5), (W / 2.0 + 0.01, 106.5)], 5.5, RED);
        let title = if self.job == Job::Install { T::Failed } else { T::FailedUninstall };
        c.text(tr(title), Rect::new(30.0, 146.0, W - 60.0, 40.0), 22.0, Weight::Semi, TEXT, true);
        c.text(&error(e), Rect::new(60.0, 184.0, W - 120.0, 80.0), 14.0, Weight::Regular, DIM, true);
        if matches!(e, Error::TooOld(_) | Error::NoPackage) {
            self.button(290.0, tr(T::Close));
        } else {
            self.button(290.0, tr(T::Retry));
            self.link(350.0, tr(T::Close));
        }
    }

    fn ring(&mut self, id: Id, r: Rect, radius: f32) {
        if self.focus == Some(id) {
            let out = |d: f32| Rect::new(r.x - d, r.y - d, r.w + 2.0 * d, r.h + 2.0 * d);
            self.canvas.round(out(4.0), radius + 4.0, TEXT, 0.9);
            self.canvas.round(out(2.0), radius + 2.0, BG, 1.0);
        }
    }

    fn button(&mut self, y: f32, label: &str) {
        let w = (self.canvas.width(label, 15.5, Weight::Semi) + 64.0).max(220.0);
        let r = Rect::new((W - w) / 2.0, y, w, 46.0);
        self.ring(Id::Main, r, 23.0);
        let color = match (self.pressed, self.hover) {
            (Some(Id::Main), _) => draw::mix(RED, BG, 0.15),
            (_, Some(Id::Main)) => RED_HOVER,
            _ => RED,
        };
        self.canvas.round(r, 23.0, color, 1.0);
        self.canvas.label(label, r, 15.5, Weight::Semi, 0xffffff);
        self.widgets.push((Id::Main, r));
    }

    fn link(&mut self, y: f32, label: &str) {
        let w = self.canvas.width(label, 14.0, Weight::Regular) + 32.0;
        let r = Rect::new((W - w) / 2.0, y, w, 32.0);
        self.ring(Id::Link, r, 16.0);
        if self.hover == Some(Id::Link) {
            self.canvas.round(r, 16.0, SURFACE, 1.0);
        }
        self.canvas.label(label, r, 14.0, Weight::Regular, if self.hover == Some(Id::Link) { TEXT } else { DIM });
        self.widgets.push((Id::Link, r));
    }

    fn check(&mut self, y: f32, label: &str, on: bool) {
        const BOX: f32 = 18.0;
        let room = W - 120.0;
        let w = (self.canvas.width(label, 13.5, Weight::Regular) + 1.0).min(room - BOX - 10.0);
        let x = (W - w - BOX - 10.0) / 2.0;
        let line = self.canvas.height(13.5, Weight::Regular);
        let size = self.canvas.text(label, Rect::new(x + BOX + 10.0, y + (BOX - line) / 2.0, w, 40.0), 13.5, Weight::Regular, TEXT, false);
        let b = Rect::new(x, y, BOX, BOX);
        self.ring(Id::Check, b, 5.0);
        let hover = self.hover == Some(Id::Check);
        self.canvas.round(
            b,
            5.0,
            if on {
                RED
            } else if hover {
                DIM
            } else {
                LINE
            },
            1.0,
        );
        if on {
            self.canvas.stroke(&[(x + 4.6, y + 9.4), (x + 7.8, y + 12.6), (x + 13.6, y + 6.0)], 2.0, 0xffffff);
        } else {
            self.canvas.round(Rect::new(x + 1.5, y + 1.5, BOX - 3.0, BOX - 3.0), 3.8, BG, 1.0);
        }
        self.widgets.push((Id::Check, Rect::new(x - 6.0, y - 6.0, w + BOX + 22.0, size.1.max(BOX) + 12.0)));
    }

    fn caption(&mut self) {
        for (id, x) in [(Id::Minimize, W - 92.0), (Id::Close, W - 46.0)] {
            let r = Rect::new(x, 0.0, 46.0, 34.0);
            let hover = self.hover == Some(id);
            if hover {
                self.canvas.round(r, 0.0, if id == Id::Close { RED } else { HOVER }, 1.0);
            }
            let color = if hover { TEXT } else { DIM };
            let (cx, cy) = (x + 23.0, 17.0);
            if id == Id::Close {
                self.canvas.stroke(&[(cx - 4.5, cy - 4.5), (cx + 4.5, cy + 4.5)], 1.3, color);
                self.canvas.stroke(&[(cx - 4.5, cy + 4.5), (cx + 4.5, cy - 4.5)], 1.3, color);
            } else {
                self.canvas.stroke(&[(cx - 5.0, cy), (cx + 5.0, cy)], 1.3, color);
            }
            self.widgets.push((id, r));
        }
    }
}
