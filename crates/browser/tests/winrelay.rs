//! The Windows proxy: frames pass both ways over a real named pipe, bounded; the binary
//! exits with the fixed codes.
#![cfg(windows)]
#![allow(
    unsafe_code,
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::indexing_slicing,
    clippy::panic
)]

use std::io::Write;
use std::process::{Command, Stdio};

use kpz_browser::framing::{self, MAX_MESSAGE};
use kpz_browser::winpipe::{Event, Pipe, wide};
use windows_sys::Win32::Foundation::INVALID_HANDLE_VALUE;
use windows_sys::Win32::Storage::FileSystem::{FILE_FLAG_OVERLAPPED, PIPE_ACCESS_DUPLEX};
use windows_sys::Win32::System::Pipes::{
    CreateNamedPipeW, PIPE_READMODE_BYTE, PIPE_REJECT_REMOTE_CLIENTS, PIPE_TYPE_BYTE, PIPE_WAIT,
};

fn name(tag: &str) -> String {
    format!(r"\\.\pipe\kpz-test-relay-{}-{tag}", std::process::id())
}

/// A server instance with the default descriptor (a test double; the real server's
/// descriptor is tested in the client).
fn server(name: &str) -> Pipe {
    let w = wide(name);
    // SAFETY: valid name; the handle is overlapped and owned by the returned Pipe.
    unsafe {
        let h = CreateNamedPipeW(
            w.as_ptr(),
            PIPE_ACCESS_DUPLEX | FILE_FLAG_OVERLAPPED,
            PIPE_TYPE_BYTE | PIPE_READMODE_BYTE | PIPE_WAIT | PIPE_REJECT_REMOTE_CLIENTS,
            1,
            65536,
            65536,
            0,
            std::ptr::null(),
        );
        assert_ne!(h, INVALID_HANDLE_VALUE);
        Pipe::from_raw(h)
    }
}

#[test]
fn the_binary_relays_over_a_pipe_given_by_argument() {
    let n = name("relay");
    let mut app = server(&n);
    let stop = Event::new().unwrap();
    let accept = {
        let app = app.clone();
        std::thread::spawn(move || app.wait_connect(&stop).unwrap())
    };

    let mut child = Command::new(env!("CARGO_BIN_EXE_keepasszero-proxy"))
        .arg("--pipe")
        .arg(&n)
        .arg("chrome-extension://origin-ignored/")
        .arg("--parent-window=0")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();
    assert!(accept.join().unwrap());
    let mut stdin = child.stdin.take().unwrap();
    let mut stdout = child.stdout.take().unwrap();

    framing::write_message(&mut stdin, b"ping").unwrap();
    assert_eq!(framing::read_message(&mut app).unwrap().unwrap(), b"ping");
    framing::write_message(&mut app, b"pong").unwrap();
    assert_eq!(framing::read_message(&mut stdout).unwrap().unwrap(), b"pong");

    // Both directions at once on the one pipe handle (the reason for overlapped I/O).
    let mut writer = app.clone();
    let t = std::thread::spawn(move || {
        for _ in 0..50 {
            framing::write_message(&mut writer, b"down").unwrap();
        }
    });
    for _ in 0..50 {
        framing::write_message(&mut stdin, b"up").unwrap();
        assert_eq!(framing::read_message(&mut app).unwrap().unwrap(), b"up");
    }
    for _ in 0..50 {
        assert_eq!(framing::read_message(&mut stdout).unwrap().unwrap(), b"down");
    }
    t.join().unwrap();

    drop(stdin);
    assert!(child.wait().unwrap().success());
    assert!(framing::read_message(&mut app).unwrap().is_none());
}

#[test]
fn the_server_of_a_pipe_is_checked_to_be_the_current_user() {
    let n = name("owner");
    let app = server(&n);
    let stop = Event::new().unwrap();
    let accept = {
        let app = app.clone();
        std::thread::spawn(move || app.wait_connect(&stop).unwrap())
    };
    let client = Pipe::connect(&n).unwrap();
    assert!(accept.join().unwrap());
    assert!(
        client.server_is_current_user(),
        "this test process runs the server end"
    );
}

#[test]
fn an_oversized_frame_from_the_browser_ends_the_proxy_with_code_one() {
    let n = name("big");
    let app = server(&n);
    let stop = Event::new().unwrap();
    let accept = {
        let app = app.clone();
        std::thread::spawn(move || app.wait_connect(&stop).unwrap())
    };
    let mut child = Command::new(env!("CARGO_BIN_EXE_keepasszero-proxy"))
        .arg("--pipe")
        .arg(&n)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();
    assert!(accept.join().unwrap());
    let mut stdin = child.stdin.take().unwrap();
    stdin
        .write_all(&u32::try_from(MAX_MESSAGE + 1).unwrap().to_ne_bytes())
        .unwrap();
    stdin.flush().unwrap();
    assert_eq!(child.wait().unwrap().code(), Some(1));
}

#[test]
fn the_binary_without_a_listener_exits_with_a_fixed_code() {
    let out = Command::new(env!("CARGO_BIN_EXE_keepasszero-proxy"))
        .env_remove("KEEPASSZERO_BROWSER_PIPE")
        .arg("--pipe")
        .arg(r"\\.\pipe\kpz-test-relay-nobody-listens")
        .stdin(Stdio::null())
        .output()
        .unwrap();
    assert_eq!(out.status.code(), Some(3));
    assert!(!String::from_utf8_lossy(&out.stderr).contains("nobody"));
}

#[test]
fn a_busy_pipe_is_waited_for() {
    let n = name("busy");
    let app = server(&n);
    let first = Pipe::connect(&n).unwrap();
    // The only instance is taken; it is free again after longer than half a second.
    let t = std::thread::spawn(move || {
        std::thread::sleep(std::time::Duration::from_millis(1200));
        drop(first);
        app.disconnect();
        app.wait_connect(&Event::new().unwrap()).unwrap()
    });
    assert!(Pipe::connect(&n).is_ok());
    assert!(t.join().unwrap());
}
