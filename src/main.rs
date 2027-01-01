#![cfg_attr(windows, windows_subsystem = "windows")]

#[cfg(windows)]
fn main() -> windows::core::Result<()> {
    nothing_tray::win::tray::run()
}

#[cfg(not(windows))]
fn main() {
    eprintln!("Nothing Tray only runs on Windows.");
}
