//! `kpz` writing commands end to end: create, edit, merge, passwd, verify. Every test
//! works in its own temporary folder; the passwords are test values.

#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing
)]

use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::{Command, Output, Stdio};

/// A fresh folder under the system temp folder, removed on drop.
struct TempDir(PathBuf);

impl TempDir {
    fn new() -> Self {
        let mut b = [0u8; 8];
        getrandom::fill(&mut b).unwrap();
        let name: String = b.iter().map(|x| format!("{x:02x}")).collect();
        let p = std::env::temp_dir().join(format!("kpz-cli-test-{name}"));
        std::fs::create_dir(&p).unwrap();
        TempDir(p)
    }
    fn path(&self, name: &str) -> PathBuf {
        self.0.join(name)
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn kpz(args: &[&str], stdin: &str) -> Output {
    let mut child = Command::new(env!("CARGO_BIN_EXE_kpz"))
        .args(args)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    child.stdin.take().unwrap().write_all(stdin.as_bytes()).unwrap();
    child.wait_with_output().unwrap()
}

fn s(p: &Path) -> &str {
    p.to_str().unwrap()
}

fn text(b: &[u8]) -> String {
    String::from_utf8_lossy(b).into_owned()
}

const PW: &str = "test-pass";
const FAST: &str = "aes:1000";

/// A new database with one group and one entry.
fn create(dir: &TempDir) -> PathBuf {
    let db = dir.path("db.kdbx");
    let script = format!(
        "{PW}\nadd-group\t/\tWork\nadd-entry\tWork\tMail\nset\tWork/Mail\tUserName\tuser-one\nset-protected\tWork/Mail\tPassword\tpw-one\n"
    );
    let out = kpz(
        &["create", s(&db), "--password-stdin", "--kdf", FAST, "--script"],
        &script,
    );
    assert!(out.status.success(), "create failed: {}", text(&out.stderr));
    db
}

fn ls(db: &Path, pw: &str, all: bool) -> Output {
    let mut args = vec!["ls", s(db), "--password-stdin"];
    if all {
        args.push("--all");
    }
    kpz(&args, &format!("{pw}\n"))
}

fn entry_lines(out: &Output) -> Vec<String> {
    text(&out.stdout)
        .lines()
        .filter(|l| l.starts_with("entry\t"))
        .map(str::to_owned)
        .collect()
}

#[test]
fn create_then_read_back() {
    let dir = TempDir::new();
    let db = create(&dir);
    let info = kpz(&["info", s(&db)], "");
    assert!(text(&info.stdout).contains("format\tKDBX 4.1"));
    let out = ls(&db, PW, false);
    assert!(out.status.success());
    assert_eq!(entry_lines(&out).len(), 1);
    let show = kpz(
        &["show", s(&db), "Work/Mail", "--reveal", "--password-stdin"],
        &format!("{PW}\n"),
    );
    let shown = text(&show.stdout);
    assert!(shown.contains("field\tUserName\tuser-one"));
    assert!(shown.contains("field\tPassword\tpw-one"));
    let verify = kpz(&["verify", s(&db), "--password-stdin"], &format!("{PW}\n"));
    assert!(verify.status.success(), "verify failed: {}", text(&verify.stderr));
}

#[test]
fn create_refuses_an_existing_file() {
    let dir = TempDir::new();
    let db = create(&dir);
    let before = std::fs::read(&db).unwrap();
    // The existing-file check precedes the password prompt. Sending input here
    // races the child's exit and can fail with BrokenPipe on Linux.
    let out = kpz(&["create", s(&db), "--password-stdin", "--kdf", FAST], "");
    assert!(!out.status.success());
    assert!(text(&out.stderr).contains("create does not overwrite"));
    assert!(std::fs::read(&db).unwrap() == before);
}

#[test]
fn edit_keeps_history_and_uses_the_recycle_bin() {
    let dir = TempDir::new();
    let db = create(&dir);
    // A change in the same second as the last one joins it without a history copy.
    std::thread::sleep(std::time::Duration::from_millis(1100));
    let out = kpz(
        &["edit", s(&db), "--password-stdin"],
        &format!("{PW}\nset\tWork/Mail\tUserName\tuser-two\n"),
    );
    assert!(out.status.success(), "edit failed: {}", text(&out.stderr));
    let show = text(
        &kpz(
            &["show", s(&db), "Work/Mail", "--password-stdin"],
            &format!("{PW}\n"),
        )
        .stdout,
    );
    assert!(show.contains("field\tUserName\tuser-two"));
    assert!(
        show.lines()
            .any(|l| l.starts_with("history\t") && l != "history\t0")
    );

    let out = kpz(
        &["edit", s(&db), "--password-stdin"],
        &format!("{PW}\ndelete-entry\tWork/Mail\n"),
    );
    assert!(out.status.success());
    assert_eq!(entry_lines(&ls(&db, PW, false)).len(), 0);
    assert_eq!(entry_lines(&ls(&db, PW, true)).len(), 1);
}

#[test]
fn a_failing_script_line_changes_nothing() {
    let dir = TempDir::new();
    let db = create(&dir);
    let before = std::fs::read(&db).unwrap();
    let out = kpz(
        &["edit", s(&db), "--password-stdin"],
        &format!("{PW}\nset\tWork/Mail\tURL\tu\ndelete-entry\tNo/Such\n"),
    );
    assert!(!out.status.success());
    let err = text(&out.stderr);
    assert!(err.contains("line 2"));
    assert!(!err.contains("No/Such"));
    assert!(std::fs::read(&db).unwrap() == before);
}

#[test]
fn passwd_changes_the_credentials() {
    let dir = TempDir::new();
    let db = create(&dir);
    let out = kpz(
        &["passwd", s(&db), "--password-stdin"],
        &format!("{PW}\nnew-pass\n"),
    );
    assert!(out.status.success(), "passwd failed: {}", text(&out.stderr));
    assert!(ls(&db, "new-pass", false).status.success());
    assert_eq!(ls(&db, PW, false).status.code(), Some(2));
}

#[test]
fn merge_brings_in_changes_from_the_other_copy() {
    let dir = TempDir::new();
    let a = create(&dir);
    let b = dir.path("copy.kdbx");
    std::fs::copy(&a, &b).unwrap();
    let out = kpz(
        &["edit", s(&b), "--password-stdin"],
        &format!("{PW}\nadd-entry\tWork\tBank\n"),
    );
    assert!(out.status.success());
    let out = kpz(
        &["edit", s(&a), "--password-stdin"],
        &format!("{PW}\nset\tWork/Mail\tURL\turl-a\n"),
    );
    assert!(out.status.success());
    let out = kpz(&["merge", s(&a), s(&b), "--password-stdin"], &format!("{PW}\n"));
    assert!(out.status.success(), "merge failed: {}", text(&out.stderr));
    assert_eq!(entry_lines(&ls(&a, PW, false)).len(), 2);
    let show = text(
        &kpz(
            &["show", s(&a), "Work/Mail", "--password-stdin"],
            &format!("{PW}\n"),
        )
        .stdout,
    );
    assert!(show.contains("field\tURL\turl-a"));
}

#[test]
fn kdbx31_needs_upgrade_to_save() {
    let dir = TempDir::new();
    let db = dir.path("old.kdbx");
    std::fs::copy(
        Path::new(env!("CARGO_MANIFEST_DIR")).join("../../tests/fixtures/k3_aeskdf6000_salsa20_pw.kdbx"),
        &db,
    )
    .unwrap();
    let before = std::fs::read(&db).unwrap();
    let edit = |extra: &[&str]| {
        let mut args = vec!["edit", s(&db), "--password-stdin"];
        args.extend_from_slice(extra);
        kpz(&args, "demopass\n")
    };
    let out = edit(&[]);
    assert!(!out.status.success());
    assert!(text(&out.stderr).contains("--upgrade"));
    assert!(std::fs::read(&db).unwrap() == before);
    let out = edit(&["--upgrade"]);
    assert!(out.status.success(), "upgrade failed: {}", text(&out.stderr));
    assert!(text(&kpz(&["info", s(&db)], "").stdout).contains("format\tKDBX 4.1"));
}

#[test]
fn backups_rotate() {
    let dir = TempDir::new();
    let db = create(&dir);
    let backups = dir.path("backups");
    for i in 0..3 {
        let out = kpz(
            &[
                "edit",
                s(&db),
                "--password-stdin",
                "--backups",
                s(&backups),
                "--keep",
                "2",
            ],
            &format!("{PW}\nset\tWork/Mail\tURL\tu{i}\n"),
        );
        assert!(out.status.success(), "edit failed: {}", text(&out.stderr));
    }
    assert_eq!(std::fs::read_dir(&backups).unwrap().count(), 2);
}

#[test]
fn end_of_input_is_not_an_empty_password() {
    let dir = TempDir::new();
    let db = dir.path("db.kdbx");
    let out = kpz(&["create", s(&db), "--password-stdin", "--kdf", FAST], "");
    assert!(!out.status.success());
    assert!(text(&out.stderr).contains("no new password on stdin"));
    assert!(!db.exists());
    let db = create(&dir);
    let out = kpz(&["ls", s(&db), "--password-stdin"], "");
    assert!(!out.status.success());
}

#[test]
fn set_keeps_a_protected_field_protected() {
    let dir = TempDir::new();
    let db = create(&dir);
    let edit = |script: &str| {
        let out = kpz(&["edit", s(&db), "--password-stdin"], &format!("{PW}\n{script}"));
        assert!(out.status.success(), "edit failed: {}", text(&out.stderr));
        text(&out.stdout)
    };
    edit("set-protected\tWork/Mail\tExtra\tone\n");
    edit("set\tWork/Mail\tExtra\ttwo\n");
    let show = text(
        &kpz(
            &["show", s(&db), "Work/Mail", "--password-stdin"],
            &format!("{PW}\n"),
        )
        .stdout,
    );
    assert!(show.contains("field\tExtra\t(hidden"), "{show}");
}

#[test]
fn new_uuids_print_only_after_a_save() {
    let dir = TempDir::new();
    let db = create(&dir);
    // A script whose save fails (a 3.1 upgrade is not allowed here) prints nothing.
    let v3 = dir.path("v3.kdbx");
    std::fs::copy(
        Path::new(env!("CARGO_MANIFEST_DIR")).join("../../tests/fixtures/k3_aeskdf6000_salsa20_pw.kdbx"),
        &v3,
    )
    .unwrap();
    let out = kpz(
        &["edit", s(&v3), "--password-stdin"],
        "demopass\nadd-group\t/\tNew\n",
    );
    assert!(!out.status.success());
    assert!(text(&out.stdout).is_empty(), "printed before saving");
    let out = kpz(
        &["edit", s(&db), "--password-stdin"],
        &format!("{PW}\nadd-group\t/\tNew\n"),
    );
    assert!(text(&out.stdout).starts_with("group\t"));
}

#[test]
fn import_report_and_export() {
    let dir = TempDir::new();
    let db = create(&dir);
    let csv = dir.path("in.csv");
    std::fs::write(
        &csv,
        "name,url,username,password\nShop,https://shop.example,ann,pw-one\nBank,,bob,\"vK7#qLz9!m,Wx2$RtB4\"\n",
    )
    .unwrap();
    let import = || {
        kpz(
            &["import", s(&db), s(&csv), "--password-stdin"],
            &format!("{PW}\n"),
        )
    };
    let out = import();
    assert!(out.status.success(), "{}", text(&out.stderr));
    assert_eq!(text(&out.stdout), "imported\t2\talready here\t0\tcodes\t0\n");
    // The second time nothing is new, and the file does not change.
    let before = std::fs::read(&db).unwrap();
    assert_eq!(text(&import().stdout), "imported\t0\talready here\t2\tcodes\t0\n");
    assert_eq!(std::fs::read(&db).unwrap(), before);

    let out = kpz(&["report", s(&db), "--password-stdin"], &format!("{PW}\n"));
    let report = text(&out.stdout);
    assert_eq!(report.matches("weak,reused:1").count(), 2, "{report}");
    assert!(report.ends_with("checked\t3\n"));
    assert!(!report.contains("pw-one"));

    let to = dir.path("out.csv");
    let export = || {
        kpz(
            &["export", s(&db), s(&to), "--password-stdin"],
            &format!("{PW}\n"),
        )
    };
    assert!(export().status.success());
    let written = std::fs::read_to_string(&to).unwrap();
    assert!(written.contains("\"Database/Imported\",\"Bank\",\"bob\",\"vK7#qLz9!m,Wx2$RtB4\""));
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        assert_eq!(
            std::fs::metadata(&to).unwrap().permissions().mode() & 0o777,
            0o600
        );
    }
    assert!(!export().status.success(), "export must not overwrite");
}
