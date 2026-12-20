//! GTK desktop editor. AppImage and native builds use
//! the same binary and the same vault API as the other desktop clients.
#![forbid(unsafe_code)]

#[cfg(target_os = "linux")]
mod desktop;
#[cfg(target_os = "linux")]
mod reader;
#[cfg(target_os = "linux")]
mod saving;

#[cfg(target_os = "linux")]
fn main() -> gtk4::glib::ExitCode {
    // Panic messages from widget code must never include user data.
    std::panic::set_hook(Box::new(|_| {}));
    if !kpz_ffi::harden_process() {
        return gtk4::glib::ExitCode::FAILURE;
    }
    desktop::run()
}

#[cfg(not(target_os = "linux"))]
fn main() {
    std::process::exit(1);
}
