//! Native Windows client. Win32 calls stay inside the FFI package.
#![cfg_attr(windows, windows_subsystem = "windows")]

#[cfg(windows)]
#[path = "windows/clipboard.rs"]
mod clipboard;
#[cfg(any(windows, test))]
#[path = "windows/saving.rs"]
mod saving;
#[cfg(any(windows, test))]
#[path = "windows/session.rs"]
mod session;
#[cfg(any(windows, test))]
#[path = "windows/sync.rs"]
mod sync;
#[cfg(windows)]
#[path = "windows/ui.rs"]
mod ui;
#[cfg(any(windows, test))]
#[path = "windows/watch.rs"]
mod watch;

#[cfg(windows)]
fn main() {
    // No OS error, field value or path in a crash diagnostic.
    std::panic::set_hook(Box::new(|_| {}));
    ui::run();
}

#[cfg(not(windows))]
fn main() {
    std::process::exit(1);
}
