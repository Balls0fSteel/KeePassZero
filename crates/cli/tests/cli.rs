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

const OTP_DB: &str = "gen_k41_chacha20_argon2id_pw_otp_refs.kdbx";

#[test]
fn totp_prints_the_code_at_a_given_time() {
    let f = fixture(OTP_DB);
    let out = kpz(
        &[
            "totp",
            f.to_str().unwrap(),
            "RFC 6238 SHA-1",
            "--at",
            "59",
            "--password-stdin",
        ],
        Some("fixturepass\n"),
    );
    assert!(out.status.success(), "{}", text(&out.stderr));
    assert_eq!(text(&out.stdout), "code\t94287082\nremaining\t1\n");
    let out = kpz(
        &["totp", f.to_str().unwrap(), "Reference", "--password-stdin"],
        Some("fixturepass\n"),
    );
    assert_eq!(out.status.code(), Some(5));
    assert!(text(&out.stderr).contains("no one-time code"));
}

#[test]
fn search_lists_matches_and_takes_queries_after_double_dash() {
    let f = fixture(OTP_DB);
    let out = kpz(
        &[
            "search",
            f.to_str().unwrap(),
            "--password-stdin",
            "--",
            "title:rfc -sha-256",
        ],
        Some("fixturepass\n"),
    );
    assert!(out.status.success(), "{}", text(&out.stderr));
    let s = text(&out.stdout);
    assert_eq!(s.lines().count(), 1);
    assert!(s.contains("\tDatabase/Codes\tRFC 6238 SHA-1"));
    // Protected values only with --protected.
    let args = |extra: &[&'static str]| {
        let mut a = vec!["search", f.to_str().unwrap(), "--password-stdin"];
        a.extend_from_slice(extra);
        a.push("sentinel-pw");
        kpz(&a, Some("fixturepass\n"))
    };
    assert_eq!(text(&args(&[]).stdout), "");
    assert_eq!(text(&args(&["--protected"]).stdout).lines().count(), 1);
}

#[test]
fn generate_and_strength() {
    let out = kpz(&["generate", "--length", "32", "--each-class"], None);
    assert!(out.status.success());
    let pw = text(&out.stdout);
    assert_eq!(pw.trim_end().chars().count(), 32);
    let out = kpz(&["generate", "--words", "5", "--separator", "."], None);
    assert_eq!(text(&out.stdout).trim_end().split('.').count(), 5);
    let out = kpz(&["strength"], Some("password\n"));
    let s = text(&out.stdout);
    assert!(s.contains("rating\tVeryWeak"), "{s}");
    assert!(s.contains("CommonPassword"));
    assert!(!s.contains("password\n"), "the password is never printed");
    let out = kpz(&["strength"], Some(&pw));
    assert!(
        text(&out.stdout).contains("rating\tVeryStrong"),
        "a generated password rates high"
    );
    assert!(kpz(&["generate", "extra"], None).status.code() == Some(1));
}

/// A closed terminal window must not leave the app running with an open database.
#[cfg(all(target_os = "linux", feature = "tui"))]
#[test]
fn the_terminal_app_ends_with_its_terminal() -> Result<(), std::io::Error> {
    use std::process::{Command, Stdio};
    use std::time::{Duration, Instant};
    let dir = std::env::temp_dir().join(format!("kpz-hangup-{}", std::process::id()));
    std::fs::create_dir_all(&dir)?;
    let file = dir.join("pid");
    let shell = format!(
        "echo $$ > '{}'; exec '{}' tui",
        file.display(),
        env!("CARGO_BIN_EXE_kpz")
    );
    // `script` gives it a terminal, which goes away with `script`.
    let started = Command::new("script")
        .args(["-qfc", &shell, "/dev/null"])
        .env("XDG_STATE_HOME", &dir)
        .stdin(Stdio::piped())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn();
    let Ok(mut window) = started else {
        // No `script` command here, so there is nothing to try it with.
        return std::fs::remove_dir_all(&dir);
    };
    let wait = |done: &dyn Fn() -> bool| {
        let start = Instant::now();
        while !done() && start.elapsed() < Duration::from_secs(10) {
            std::thread::sleep(Duration::from_millis(50));
        }
        done()
    };
    let pid = || {
        std::fs::read_to_string(&file)
            .unwrap_or_default()
            .trim()
            .to_owned()
    };
    assert!(wait(&|| !pid().is_empty()));
    let command = format!("/proc/{}/comm", pid());
    let runs = || std::fs::read_to_string(&command).is_ok_and(|name| name.trim() == "kpz");
    assert!(wait(&runs));
    // It is reading keys by now.
    std::thread::sleep(Duration::from_millis(500));
    window.kill()?;
    window.wait()?;
    assert!(wait(&|| !runs()));
    std::fs::remove_dir_all(&dir)
}
