//! Native Windows client. Win32 calls stay inside the FFI package.
#![cfg_attr(windows, windows_subsystem = "windows")]

// The rules shared with the Linux client.
#[cfg(any(windows, test))]
use kpz_ffi::desktop::{attachments, batch, cost, fields, groups, history, otpsetup, passgen};

#[cfg(any(windows, test))]
#[path = "windows/autostart.rs"]
mod autostart;
#[cfg(windows)]
#[path = "windows/browser.rs"]
mod browser;
#[cfg(windows)]
#[path = "windows/browser_registry.rs"]
mod browser_registry;
#[cfg(windows)]
#[path = "windows/browser_ui.rs"]
mod browser_ui;
#[cfg(windows)]
#[path = "windows/clipboard.rs"]
mod clipboard;
#[cfg(windows)]
#[path = "windows/control.rs"]
mod control;
#[cfg(any(windows, test))]
#[path = "windows/dbsettings.rs"]
mod dbsettings;
#[cfg(any(windows, test))]
#[path = "windows/details.rs"]
mod details;
#[cfg(windows)]
#[path = "windows/dialog.rs"]
mod dialog;
#[cfg(windows)]
#[path = "windows/draw.rs"]
mod draw;
#[cfg(any(windows, test))]
#[path = "windows/edition.rs"]
mod edition;
#[cfg(windows)]
#[path = "windows/form.rs"]
mod form;
#[cfg(windows)]
#[path = "windows/genbox.rs"]
mod genbox;
#[cfg(any(windows, test))]
#[path = "windows/glyphs.rs"]
mod glyphs;
#[cfg(any(windows, test))]
#[path = "windows/hello.rs"]
mod hello;
#[cfg(any(windows, test))]
#[path = "windows/hwkey.rs"]
mod hwkey;
#[cfg(windows)]
#[path = "windows/iconbox.rs"]
mod iconbox;
#[cfg(any(windows, test))]
#[path = "windows/instances.rs"]
mod instances;
#[cfg(any(windows, test))]
#[path = "windows/listing.rs"]
mod listing;
#[cfg(windows)]
#[path = "windows/listpick.rs"]
mod listpick;
#[cfg(windows)]
#[path = "windows/localtime.rs"]
mod localtime;
#[cfg(windows)]
#[path = "windows/modal.rs"]
mod modal;
#[cfg(any(windows, test))]
#[path = "windows/newdb.rs"]
mod newdb;
#[cfg(windows)]
#[path = "windows/oldpass.rs"]
mod oldpass;
#[cfg(windows)]
#[path = "windows/openfile.rs"]
mod openfile;
#[cfg(windows)]
#[path = "windows/panes.rs"]
mod panes;
#[cfg(any(windows, test))]
#[path = "windows/retry.rs"]
mod retry;
#[cfg(any(windows, test))]
#[path = "windows/saving.rs"]
mod saving;
#[cfg(windows)]
#[path = "windows/scroll.rs"]
mod scroll;
#[cfg(any(windows, test))]
#[path = "windows/session.rs"]
mod session;
#[cfg(any(windows, test))]
#[path = "windows/settings.rs"]
mod settings;
#[cfg(any(windows, test))]
#[path = "windows/single.rs"]
mod single;
#[cfg(any(windows, test))]
#[path = "windows/sync.rs"]
mod sync;
#[cfg(windows)]
#[path = "windows/theme.rs"]
mod theme;
#[cfg(any(windows, test))]
#[path = "windows/tray.rs"]
mod tray;
#[cfg(windows)]
#[path = "windows/ui.rs"]
mod ui;
#[cfg(windows)]
#[path = "windows/update.rs"]
mod update;
#[cfg(any(windows, test))]
#[path = "windows/watch.rs"]
mod watch;
#[cfg(windows)]
#[path = "windows/widgets.rs"]
mod widgets;

#[cfg(windows)]
fn main() {
    // No OS error, field value or path in a crash diagnostic.
    std::panic::set_hook(Box::new(|_| {}));
    // The uninstaller calls this (packaging/windows/vaultbadger.nsi). It can be a copy of the program
    // that runs: then the folder that was removed comes after it.
    let mut args = std::env::args_os().skip(1);
    if args.next().is_some_and(|a| a == "--unregister") {
        let program = match args.next() {
            Some(folder) => std::env::current_exe().ok().and_then(|exe| {
                exe.file_name()
                    .map(|name| std::path::Path::new(&folder).join(name))
            }),
            None => std::env::current_exe().ok(),
        };
        if let Some(program) = program {
            browser_ui::unregister(&program);
            autostart::unregister(&program);
        }
        return;
    }
    ui::run();
}

#[cfg(not(windows))]
fn main() {
    std::process::exit(1);
}
