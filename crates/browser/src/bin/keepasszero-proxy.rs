//! `keepasszero-proxy`: the native-messaging host the browser starts. It relays frames
//! between its stdin/stdout and the app's Unix domain socket and does nothing else (D1: no
//! network). Unix only.
//!
//! Socket path, first that is set:
//! 1. `--socket <path>` (other arguments, such as the origin Chrome passes, are ignored);
//! 2. the environment variable `KEEPASSZERO_BROWSER_SOCKET`;
//! 3. the first line of the file `keepasszero-socket` next to this executable, which the
//!    app writes when it turns browser support on (the app-group folder's name depends on
//!    the signing team, so the proxy cannot guess it).
//!
//! Exit codes: 0 the browser or the app closed cleanly, 1 a frame or I/O failure, 2 no
//! socket path, 3 cannot connect, 4 unsupported platform. Messages on stderr are fixed text:
//! no paths, no frame contents.

#![allow(clippy::print_stderr)]

#[cfg(unix)]
fn main() {
    std::process::exit(run());
}

#[cfg(unix)]
fn socket_path() -> Option<std::path::PathBuf> {
    use std::path::PathBuf;
    let mut args = std::env::args_os().skip(1);
    while let Some(a) = args.next() {
        if a == "--socket" {
            return args
                .next()
                .map(PathBuf::from)
                .filter(|p| !p.as_os_str().is_empty());
        }
    }
    if let Some(p) = std::env::var_os("KEEPASSZERO_BROWSER_SOCKET").filter(|p| !p.is_empty()) {
        return Some(PathBuf::from(p));
    }
    let exe = std::env::current_exe().ok()?;
    let file = exe.parent()?.join("keepasszero-socket");
    let text = std::fs::read_to_string(file).ok()?;
    let line = text.lines().next()?.trim();
    (!line.is_empty()).then(|| PathBuf::from(line))
}

#[cfg(unix)]
fn run() -> i32 {
    use kpz_browser::relay::{RelayEnd, relay};
    use std::os::unix::net::UnixStream;

    let Some(path) = socket_path() else {
        eprintln!("keepasszero-proxy: no socket path (see --socket)");
        return 2;
    };
    let Ok(socket) = UnixStream::connect(path) else {
        eprintln!("keepasszero-proxy: KeePassZero is not listening");
        return 3;
    };
    match relay(std::io::stdin(), std::io::stdout(), socket) {
        RelayEnd::BrowserClosed | RelayEnd::AppClosed => 0,
        RelayEnd::Failed(_) => 1,
    }
}

#[cfg(not(unix))]
fn main() {
    eprintln!("keepasszero-proxy: unsupported on this platform");
    std::process::exit(4);
}
