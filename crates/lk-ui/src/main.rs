#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

fn main() -> eframe::Result {
    if std::env::args().any(|a| a == "--version") {
        println!("LinkTok {}", env!("CARGO_PKG_VERSION"));
        return Ok(());
    }
    if std::env::args().any(|a| a == "--credits") {
        println!("By Linkmail");
        return Ok(());
    }

    #[cfg(unix)]
    lk_api::captcha_window();
    if lk_update::boot() == lk_update::Boot::Exit {
        return Ok(());
    }
    lk_ui::shell::run()
}
