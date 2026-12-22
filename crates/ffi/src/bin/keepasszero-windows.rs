//! Native Windows client. Win32 calls stay inside the FFI package.
#![cfg_attr(windows, windows_subsystem = "windows")]

#[cfg(any(windows, test))]
#[path = "windows/attachments.rs"]
mod attachments;
#[cfg(windows)]
#[path = "windows/browser.rs"]
mod browser;
#[cfg(any(windows, test))]
#[path = "windows/browser_gate.rs"]
mod browser_gate;
#[cfg(any(windows, test))]
#[path = "windows/browser_manifest.rs"]
mod browser_manifest;
#[cfg(windows)]
#[path = "windows/browser_ui.rs"]
mod browser_ui;
#[cfg(windows)]
#[path = "windows/clipboard.rs"]
mod clipboard;
#[cfg(any(windows, test))]
#[path = "windows/dbsettings.rs"]
mod dbsettings;
#[cfg(windows)]
#[path = "windows/dialog.rs"]
mod dialog;
#[cfg(any(windows, test))]
#[path = "windows/edition.rs"]
mod edition;
#[cfg(any(windows, test))]
#[path = "windows/fields.rs"]
mod fields;
#[cfg(windows)]
#[path = "windows/form.rs"]
mod form;
#[cfg(windows)]
#[path = "windows/genbox.rs"]
mod genbox;
#[cfg(any(windows, test))]
#[path = "windows/groups.rs"]
mod groups;
#[cfg(any(windows, test))]
#[path = "windows/hello.rs"]
mod hello;
#[cfg(any(windows, test))]
#[path = "windows/history.rs"]
mod history;
#[cfg(any(windows, test))]
#[path = "windows/hwkey.rs"]
mod hwkey;
#[cfg(any(windows, test))]
#[path = "windows/instances.rs"]
mod instances;
#[cfg(windows)]
#[path = "windows/modal.rs"]
mod modal;
#[cfg(any(windows, test))]
#[path = "windows/newdb.rs"]
mod newdb;
#[cfg(any(windows, test))]
#[path = "windows/otpsetup.rs"]
mod otpsetup;
#[cfg(any(windows, test))]
#[path = "windows/passgen.rs"]
mod passgen;
#[cfg(any(windows, test))]
#[path = "windows/retry.rs"]
mod retry;
#[cfg(any(windows, test))]
#[path = "windows/saving.rs"]
mod saving;
#[cfg(any(windows, test))]
#[path = "windows/session.rs"]
mod session;
#[cfg(any(windows, test))]
#[path = "windows/settings.rs"]
mod settings;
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
