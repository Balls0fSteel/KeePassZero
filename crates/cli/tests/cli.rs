//! `kpz` end to end on fixtures. Test credentials are public (tests/fixtures/MANIFEST.md).

#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use std::io::Write;
use std::path::PathBuf;
use std::process::{Command, Output, Stdio};

fn fixture(name: &str) -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../tests/fixtures")
        .join(name)
}

fn kpz(args: &[&str], stdin: Option<&str>) -> Output {
    let mut child = Command::new(env!("CARGO_BIN_EXE_kpz"))
        .args(args)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    {
        let mut input = child.stdin.take().unwrap();
        if let Some(s) = stdin {
            input.write_all(s.as_bytes()).unwrap();
        }
    }
    child.wait_with_output().unwrap()
}

fn text(b: &[u8]) -> String {
    String::from_utf8_lossy(b).into_owned()
}

const DB: &str = "k40_argon2d_aes_pw_pykeepass_history.kdbx";

#[test]
fn info_reads_the_header_without_credentials() {
    let f = fixture("k40_argon2id_chacha20_pw.kdbx");
    let out = kpz(&["info", f.to_str().unwrap()], None);
    assert!(out.status.success());
    let s = text(&out.stdout);
    assert!(s.contains("format\tKDBX 4.0"));
    assert!(s.contains("cipher\tChaCha20"));
    assert!(s.contains("kdf\tArgon2id"));
    assert!(!s.contains("entries"), "no counts without credentials");
}

#[test]
fn info_with_credentials_counts() {
    let f = fixture("k40_argon2d_aes_pw_recyclebin.kdbx");
    let out = kpz(
        &["info", f.to_str().unwrap(), "--password-stdin"],
        Some("demopass\n"),
    );
    assert!(out.status.success());
    let s = text(&out.stdout);
    assert!(s.contains("entries\t3"));
    assert!(s.contains("entries in recycle bin\t1"));
}

#[test]
fn ls_hides_the_recycle_bin_unless_all() {
    let f = fixture("k40_argon2d_aes_pw_recyclebin.kdbx");
    let plain = text(
        &kpz(
            &["ls", f.to_str().unwrap(), "--password-stdin"],
            Some("demopass\n"),
        )
        .stdout,
    );
    let all = text(
        &kpz(
            &["ls", f.to_str().unwrap(), "--all", "--password-stdin"],
            Some("demopass\n"),
        )
        .stdout,
    );
    assert_eq!(plain.lines().filter(|l| l.starts_with("entry\t")).count(), 2);
    assert_eq!(all.lines().filter(|l| l.starts_with("entry\t")).count(), 3);
}

#[test]
fn show_reveals_protected_fields_only_when_asked() {
    let f = fixture(DB);
    let path = f.to_str().unwrap();
    let hidden = kpz(
        &["show", path, "pykeepass/Changed entry", "--password-stdin"],
        Some("demopass\n"),
    );
    assert!(hidden.status.success());
    let s = text(&hidden.stdout);
    assert!(s.contains("field\tTitle\tChanged entry"));
    assert!(
        !s.contains("second password"),
        "protected value shown without --reveal"
    );
    let shown = kpz(
        &["show", path, "Changed entry", "--reveal", "--password-stdin"],
        Some("demopass\n"),
    );
    assert!(text(&shown.stdout).contains("second password"));
}

#[test]
fn key_file_only() {
    let f = fixture("k3_aeskdf100_keyfile_xmlv1.kdbx");
    let k = fixture("keyfile_xmlv1.key");
    let out = kpz(
        &[
            "ls",
            f.to_str().unwrap(),
            "--no-password",
            "--key-file",
            k.to_str().unwrap(),
        ],
        None,
    );
    assert!(out.status.success(), "{}", text(&out.stderr));
    assert!(text(&out.stdout).lines().any(|l| l.starts_with("entry\t")));
}

#[test]
fn errors_have_exit_codes_and_no_secrets() {
    let f = fixture(DB);
    let path = f.to_str().unwrap();
    let wrong = kpz(&["ls", path, "--password-stdin"], Some("not-the-password\n"));
    assert_eq!(wrong.status.code(), Some(2));
    let err = text(&wrong.stderr);
    assert!(err.contains("wrong key"));
    assert!(!err.contains("not-the-password"));
    assert!(!err.contains(DB), "error names the database file");

    let damaged = kpz(&["info", fixture("bad_random_data.kdbx").to_str().unwrap()], None);
    assert_eq!(damaged.status.code(), Some(3));
    let unsupported = kpz(&["info", fixture("kdb1_pw.kdb").to_str().unwrap()], None);
    assert_eq!(unsupported.status.code(), Some(4));
}

#[test]
fn passwords_are_never_taken_from_arguments() {
    let f = fixture(DB);
    let out = kpz(&["ls", f.to_str().unwrap(), "--password", "demopass"], None);
    assert_eq!(out.status.code(), Some(1));
    assert!(out.stdout.is_empty());
}
