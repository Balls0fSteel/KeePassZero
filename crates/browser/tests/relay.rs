//! The proxy relay: frames pass both ways over a Unix socket, bounded; the binary works
//! end to end against a listener in a temporary folder.
#![cfg(unix)]
#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::indexing_slicing,
    clippy::panic
)]

use std::io::Write;
use std::os::unix::net::{UnixListener, UnixStream};
use std::process::{Command, Stdio};

use kpz_browser::framing::{self, FrameError, MAX_MESSAGE};
use kpz_browser::relay::{RelayEnd, relay};

#[test]
fn frames_pass_both_ways_and_the_end_is_reported() {
    // browser side: (browser_w -> proxy stdin), (proxy stdout -> browser_r)
    let (mut browser_w, proxy_in) = UnixStream::pair().unwrap();
    let (proxy_out, mut browser_r) = UnixStream::pair().unwrap();
    let (proxy_sock, mut app) = UnixStream::pair().unwrap();
    let handle = std::thread::spawn(move || relay(proxy_in, proxy_out, proxy_sock));

    framing::write_message(&mut browser_w, br#"{"action":"get-databasehash"}"#).unwrap();
    assert_eq!(
        framing::read_message(&mut app).unwrap().unwrap(),
        br#"{"action":"get-databasehash"}"#
    );
    framing::write_message(&mut app, b"reply").unwrap();
    assert_eq!(framing::read_message(&mut browser_r).unwrap().unwrap(), b"reply");

    // The browser goes away: clean end, and the app sees the socket close.
    drop(browser_w);
    assert!(matches!(handle.join().unwrap(), RelayEnd::BrowserClosed));
    assert!(framing::read_message(&mut app).unwrap().is_none());
}

#[test]
fn app_closing_ends_the_relay() {
    let (_browser_w, proxy_in) = UnixStream::pair().unwrap();
    let (proxy_out, _browser_r) = UnixStream::pair().unwrap();
    let (proxy_sock, app) = UnixStream::pair().unwrap();
    let handle = std::thread::spawn(move || relay(proxy_in, proxy_out, proxy_sock));
    drop(app);
    assert!(matches!(handle.join().unwrap(), RelayEnd::AppClosed));
}

#[test]
fn oversized_frames_end_the_relay_in_both_directions() {
    let too_big = u32::try_from(MAX_MESSAGE + 1).unwrap().to_ne_bytes();

    let (mut browser_w, proxy_in) = UnixStream::pair().unwrap();
    let (proxy_out, _browser_r) = UnixStream::pair().unwrap();
    let (proxy_sock, mut app) = UnixStream::pair().unwrap();
    let handle = std::thread::spawn(move || relay(proxy_in, proxy_out, proxy_sock));
    browser_w.write_all(&too_big).unwrap();
    assert!(matches!(
        handle.join().unwrap(),
        RelayEnd::Failed(FrameError::TooLarge)
    ));
    assert!(framing::read_message(&mut app).unwrap().is_none());

    let (_browser_w, proxy_in) = UnixStream::pair().unwrap();
    let (proxy_out, mut browser_r) = UnixStream::pair().unwrap();
    let (proxy_sock, mut app) = UnixStream::pair().unwrap();
    let handle = std::thread::spawn(move || relay(proxy_in, proxy_out, proxy_sock));
    app.write_all(&too_big).unwrap();
    assert!(matches!(
        handle.join().unwrap(),
        RelayEnd::Failed(FrameError::TooLarge)
    ));
    assert!(framing::read_message(&mut browser_r).unwrap().is_none());
}

#[test]
fn the_binary_relays_over_a_socket_given_by_argument() {
    let dir = std::env::temp_dir().join(format!("kpz-proxy-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("b.sock");
    let listener = UnixListener::bind(&path).unwrap();

    let mut child = Command::new(env!("CARGO_BIN_EXE_keepasszero-proxy"))
        .arg("--socket")
        .arg(&path)
        .arg("chrome-extension://origin-ignored/")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();
    let (mut app, _) = listener.accept().unwrap();
    let mut stdin = child.stdin.take().unwrap();
    let mut stdout = child.stdout.take().unwrap();

    framing::write_message(&mut stdin, b"ping").unwrap();
    assert_eq!(framing::read_message(&mut app).unwrap().unwrap(), b"ping");
    framing::write_message(&mut app, b"pong").unwrap();
    assert_eq!(framing::read_message(&mut stdout).unwrap().unwrap(), b"pong");

    drop(stdin);
    assert!(child.wait().unwrap().success());
    std::fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn the_binary_without_a_socket_exits_with_a_fixed_code() {
    let out = Command::new(env!("CARGO_BIN_EXE_keepasszero-proxy"))
        .env_remove("KEEPASSZERO_BROWSER_SOCKET")
        .arg("--socket")
        .arg("/nonexistent-dir-for-test/none.sock")
        .stdin(Stdio::null())
        .output()
        .unwrap();
    assert_eq!(out.status.code(), Some(3));
    assert!(!String::from_utf8_lossy(&out.stderr).contains("nonexistent"));
}

#[cfg(target_os = "linux")]
#[test]
fn the_binary_finds_the_socket_in_the_runtime_folder() {
    let dir = std::env::temp_dir().join(format!("kpz-runtime-{}", std::process::id()));
    std::fs::create_dir_all(dir.join("keepasszero")).unwrap();
    let start = || {
        Command::new(env!("CARGO_BIN_EXE_keepasszero-proxy"))
            .env_remove("KEEPASSZERO_BROWSER_SOCKET")
            .env("XDG_RUNTIME_DIR", &dir)
            .stdin(Stdio::null())
            .stderr(Stdio::null())
            .status()
            .unwrap()
    };
    assert_eq!(start().code(), Some(3), "nobody listens");
    let _listener = UnixListener::bind(dir.join("keepasszero/kpz-b.sock")).unwrap();
    assert_eq!(start().code(), Some(0));
    std::fs::remove_dir_all(&dir).unwrap();
}

#[cfg(not(target_os = "linux"))]
#[test]
fn the_binary_without_any_path_source_exits_with_code_two() {
    // No argument, no environment variable, and (in tests) no build-time group.
    if option_env!("KPZ_BROWSER_GROUP").is_some_and(|g| !g.is_empty()) {
        return;
    }
    let out = Command::new(env!("CARGO_BIN_EXE_keepasszero-proxy"))
        .env_remove("KEEPASSZERO_BROWSER_SOCKET")
        .stdin(Stdio::null())
        .output()
        .unwrap();
    assert_eq!(out.status.code(), Some(2));
}
