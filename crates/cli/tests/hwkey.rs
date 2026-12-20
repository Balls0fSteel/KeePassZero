//! `kpz` with the test-only fake hardware key (`--hwkey-fake`): a database protected by a
//! password and a fake key round-trips through create, info, edit and verify.

#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing
)]

use std::io::Write;
use std::path::PathBuf;
use std::process::{Command, Output, Stdio};

const PW: &str = "test-pass";
const SECRET: &str = "00112233445566778899aabbccddeeff00112233";

fn kpz(args: &[&str], stdin: &str, secret: Option<&str>) -> Output {
    let mut cmd = Command::new(env!("CARGO_BIN_EXE_kpz"));
    cmd.args(args)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    cmd.env_remove("KPZ_TEST_HWKEY_FAKE_SECRET");
    if let Some(s) = secret {
        cmd.env("KPZ_TEST_HWKEY_FAKE_SECRET", s);
    }
    let mut child = cmd.spawn().unwrap();
    child.stdin.take().unwrap().write_all(stdin.as_bytes()).unwrap();
    child.wait_with_output().unwrap()
}

fn db_path() -> PathBuf {
    let mut b = [0u8; 8];
    getrandom::fill(&mut b).unwrap();
    let name: String = b.iter().map(|x| format!("{x:02x}")).collect();
    std::env::temp_dir().join(format!("kpz-hw-test-{name}.kdbx"))
}

fn text(b: &[u8]) -> String {
    String::from_utf8_lossy(b).into_owned()
}

#[test]
fn fake_hardware_key_round_trip() {
    if cfg!(all(feature = "tui", target_os = "linux")) {
        let out = kpz(&["info", "unused", "--hwkey-fake"], "", None);
        assert_eq!(out.status.code(), Some(1));
        return;
    }
    let db = db_path();
    let f = db.to_str().unwrap();
    let out = kpz(
        &[
            "create",
            f,
            "--password-stdin",
            "--hwkey-fake",
            "--kdf",
            "aes:1000",
            "--script",
        ],
        &format!("{PW}\nadd-group\t/\tWork\n"),
        Some(SECRET),
    );
    assert!(out.status.success(), "{}", text(&out.stderr));

    // Opens with the right device and password.
    let out = kpz(
        &["info", f, "--password-stdin", "--hwkey-fake"],
        &format!("{PW}\n"),
        Some(SECRET),
    );
    assert!(out.status.success(), "{}", text(&out.stderr));
    assert!(text(&out.stdout).contains("groups\t"));

    // Edit saves again (new seed, device asked again), and the result still opens.
    let out = kpz(
        &["edit", f, "--password-stdin", "--hwkey-fake"],
        &format!("{PW}\nadd-entry\tWork\tMail\n"),
        Some(SECRET),
    );
    assert!(out.status.success(), "{}", text(&out.stderr));
    let out = kpz(
        &["verify", f, "--password-stdin", "--hwkey-fake"],
        &format!("{PW}\n"),
        Some(SECRET),
    );
    assert!(out.status.success(), "{}", text(&out.stderr));
    assert!(text(&out.stdout).contains("entries 1"));

    // Wrong secret: wrong key (exit 2). No device: a clean error, exit 5.
    let out = kpz(
        &["info", f, "--password-stdin", "--hwkey-fake"],
        &format!("{PW}\n"),
        Some("aabbcc"),
    );
    assert_eq!(out.status.code(), Some(2));
    let out = kpz(
        &["info", f, "--password-stdin", "--hwkey-fake"],
        &format!("{PW}\n"),
        None,
    );
    assert_eq!(out.status.code(), Some(5));
    assert!(text(&out.stderr).contains("no hardware key"));
    // Without the key at all: wrong key.
    let out = kpz(&["info", f, "--password-stdin"], &format!("{PW}\n"), None);
    assert_eq!(out.status.code(), Some(2));

    // A save without the device writes nothing: the file is byte for byte as it was.
    let before = std::fs::read(&db).unwrap();
    let out = kpz(
        &["edit", f, "--password-stdin", "--hwkey-fake"],
        &format!("{PW}\nadd-entry\tWork\tX\n"),
        None,
    );
    assert_eq!(out.status.code(), Some(5));
    assert_eq!(std::fs::read(&db).unwrap(), before);
    let _ = std::fs::remove_file(&db);
}
