#![windows_subsystem = "windows"]
#[cfg(windows)]
mod draw;
#[cfg(windows)]
mod text;
#[cfg(windows)]
mod win;
#[cfg(windows)]
mod window;
#[cfg(windows)]
mod work;

#[cfg(not(windows))]
fn main() {
    eprintln!("El instalador es solo para Windows");
}

#[cfg(windows)]
fn main() {
    use window::Job;
    use windows_sys::Win32::System::Console::{ATTACH_PARENT_PROCESS, AttachConsole};

    let has = |k: &str| std::env::args().skip(1).any(|a| a.eq_ignore_ascii_case(k));
    let Some(place) = work::Place::here() else { std::process::exit(1) };
    let mine = std::env::current_exe().is_ok_and(|e| e.file_name().is_some_and(|n| n.eq_ignore_ascii_case(work::UNINSTALLER)));
    let job = if has("/desinstalar") || mine { Job::Uninstall } else { Job::Install };
    if !has("/S") {
        window::run(job, place);
        return work::finish();
    }
    unsafe { AttachConsole(ATTACH_PARENT_PROCESS) };
    let r = match job {
        Job::Uninstall => work::uninstall(&place, has("/borrardatos")),
        Job::Install => work::look().and_then(|p| {
            let desktop = !has("/sinescritorio") && (place.installed().is_none() || place.on_desktop());
            work::install(&p, &place, desktop, &mut |_| true)?;
            if work::needs_component()
                && let Err(e) = work::component(&mut |_| true)
            {
                eprintln!("{} ({e})", text::tr(text::T::NoWebView));
            }
            Ok(())
        }),
    };
    if let Err(e) = r {
        use lk_update::Error::*;
        eprintln!("{} ({e})", text::error(&e));
        std::process::exit(match e {
            Offline(_) | Server(_) | NoRelease => 2,
            NoSpace(_) => 3,
            NoPackage | TooOld(_) => 4,
            BadSignature | Corrupt(_) | OldRelease(_) => 5,
            Cancelled | Disk(_) => 1,
        });
    }
    work::finish();
}
