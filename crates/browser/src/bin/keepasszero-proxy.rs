//! `keepasszero-proxy`: the native-messaging host the browser starts. It relays frames
//! between its stdin/stdout and the app's Unix domain socket (Windows: named pipe) and does
//! nothing else (D1: no network).
//!
//! Windows: the pipe is `\\.\pipe\keepasszero-browser-<hash of the user's SID>` (see
//! `kpz_browser::winpipe`); `--pipe <name>` or `KEEPASSZERO_BROWSER_PIPE` override it for
//! tests. Exit codes are the same, with 2 = the user's SID is unknown and 3 = the pipe is
//! not there or refuses us.
//!
//! Socket path, first that is set:
//! 1. `--socket <path>` (other arguments, such as the origin Chrome passes, are ignored);
//! 2. the environment variable `KEEPASSZERO_BROWSER_SOCKET`;
//! 3. the socket in the app-group container: the group identifier is fixed at build time
//!    (`KPZ_BROWSER_GROUP`, from the signing configuration, never tracked) and the folder
//!    is `~/Library/Group Containers/<group>` (see `kpz_browser::socket`). Nothing is
//!    written into the app bundle. On Linux it is `kpz-b.sock` in the folder `keepasszero`
//!    of the user's runtime folder (`XDG_RUNTIME_DIR`).
//!
//! Exit codes: 0 the browser or the app closed cleanly, 1 a frame or I/O failure, 2 no
//! socket path, 3 cannot connect, 4 unsupported platform, 5 the socket path is too long. Messages on stderr are fixed text:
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
    None
}

/// The path when none was given; `Err(5)`/`Err(2)` are exit codes.
#[cfg(target_os = "linux")]
fn default_socket() -> Result<std::path::PathBuf, i32> {
    use kpz_browser::socket::{SocketPathError, runtime_socket_path};
    runtime_socket_path().map_err(|e| if e == SocketPathError::TooLong { 5 } else { 2 })
}

/// The path from the build-time group; `Err(5)`/`Err(2)` are exit codes.
#[cfg(all(unix, not(target_os = "linux")))]
fn default_socket() -> Result<std::path::PathBuf, i32> {
    use kpz_browser::socket::{SocketPathError, socket_path_for_group};
    let Some(group) = option_env!("KPZ_BROWSER_GROUP").filter(|g| !g.is_empty()) else {
        return Err(2);
    };
    let Some(home) = std::env::var_os("HOME").filter(|h| !h.is_empty()) else {
        return Err(2);
    };
    socket_path_for_group(std::path::Path::new(&home), group).map_err(|e| match e {
        SocketPathError::TooLong => 5,
        _ => 2,
    })
}

#[cfg(unix)]
fn run() -> i32 {
    use kpz_browser::relay::{RelayEnd, relay};
    use std::os::unix::net::UnixStream;

    let path = match socket_path() {
        Some(p) => p,
        None => match default_socket() {
            Ok(p) => p,
            Err(5) => {
                eprintln!("keepasszero-proxy: the socket path is too long");
                return 5;
            }
            Err(code) => {
                eprintln!("keepasszero-proxy: no socket path (see --socket)");
                return code;
            }
        },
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

#[cfg(windows)]
fn main() {
    std::process::exit(run());
}

#[cfg(windows)]
fn pipe_name() -> Option<String> {
    let mut args = std::env::args_os().skip(1);
    while let Some(a) = args.next() {
        if a == "--pipe" {
            return args
                .next()
                .and_then(|p| p.into_string().ok())
                .filter(|p| !p.is_empty());
        }
    }
    if let Some(p) = std::env::var("KEEPASSZERO_BROWSER_PIPE")
        .ok()
        .filter(|p| !p.is_empty())
    {
        return Some(p);
    }
    kpz_browser::winpipe::pipe_name().ok()
}

#[cfg(windows)]
fn run() -> i32 {
    use kpz_browser::winpipe::Pipe;
    use kpz_browser::winrelay::{RelayEnd, relay};

    let Some(name) = pipe_name() else {
        eprintln!("keepasszero-proxy: no pipe name (see --pipe)");
        return 2;
    };
    let Ok(pipe) = Pipe::connect(&name) else {
        eprintln!("keepasszero-proxy: KeePassZero is not listening");
        return 3;
    };
    // The pipe name is public: only a server that runs as this user is KeePassZero.
    if !pipe.server_is_current_user() {
        eprintln!("keepasszero-proxy: KeePassZero is not listening");
        return 3;
    }
    match relay(std::io::stdin(), std::io::stdout(), pipe) {
        RelayEnd::BrowserClosed | RelayEnd::AppClosed => 0,
        RelayEnd::Failed(_) => 1,
    }
}

#[cfg(not(any(unix, windows)))]
fn main() {
    eprintln!("keepasszero-proxy: unsupported on this platform");
    std::process::exit(4);
}
