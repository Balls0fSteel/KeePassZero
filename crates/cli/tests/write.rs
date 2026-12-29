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

/// A save that worked is a success, also when nobody reads the output.
#[cfg(unix)]
#[test]
fn a_reader_that_went_away_is_no_failure() {
    let dir = TempDir::new();
    let db = dir.path("a.kdbx");
    let args = ["create", s(&db), "--password-stdin", "--kdf", FAST];
    assert!(kpz(&args, &format!("{PW}\n")).status.success());
    let mut child = Command::new(env!("CARGO_BIN_EXE_kpz"))
        .args(["edit", s(&db), "--password-stdin"])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    drop(child.stdout.take());
    drop(child.stderr.take());
    let script = format!("{PW}\nadd-entry\t/\tMail\n");
    child.stdin.take().unwrap().write_all(script.as_bytes()).unwrap();
    assert_eq!(child.wait().unwrap().code(), Some(0));
    let list = kpz(&["ls", s(&db), "--password-stdin"], &format!("{PW}\n"));
    assert!(text(&list.stdout).contains("Mail"));
}

#[test]
fn a_protected_or_linked_file_is_not_replaced() {
    let dir = TempDir::new();
    let db = dir.path("a.kdbx");
    let args = ["create", s(&db), "--password-stdin", "--kdf", FAST];
    assert!(kpz(&args, &format!("{PW}\n")).status.success());
    let before = std::fs::read(&db).unwrap();
    let refused = || {
        let out = kpz(
            &["edit", s(&db), "--password-stdin"],
            &format!("{PW}\nadd-entry\t/\tMail\n"),
        );
        assert_eq!(out.status.code(), Some(5));
        assert!(text(&out.stderr).contains("read-only"));
        assert!(std::fs::read(&db).unwrap() == before);
    };
    let writable = std::fs::metadata(&db).unwrap().permissions();
    let mut locked = writable.clone();
    locked.set_readonly(true);
    std::fs::set_permissions(&db, locked).unwrap();
    refused();
    std::fs::set_permissions(&db, writable).unwrap();
    #[cfg(unix)]
    {
        std::fs::hard_link(&db, dir.path("b.kdbx")).unwrap();
        refused();
    }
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

fn run_ok(args: &[&str], stdin: &str) -> String {
    let out = kpz(args, stdin);
    assert!(out.status.success(), "failed: {}", text(&out.stderr));
    text(&out.stdout)
}

fn edit_ok(db: &Path, script: &str) -> String {
    run_ok(&["edit", s(db), "--password-stdin"], &format!("{PW}\n{script}"))
}

fn show(db: &Path, entry: &str, extra: &[&str]) -> String {
    let mut args = vec!["show", s(db), entry, "--password-stdin"];
    args.extend_from_slice(extra);
    run_ok(&args, &format!("{PW}\n"))
}

#[test]
fn script_sets_favorite_expiry_and_a_copy() {
    let dir = TempDir::new();
    let db = create(&dir);
    edit_ok(
        &db,
        "tags\tWork/Mail\tone\nfavorite\tWork/Mail\tyes\nexpires\tWork/Mail\t2030-01-31 07:05\n",
    );
    let shown = show(&db, "Work/Mail", &[]);
    assert!(shown.contains("tags\tone, Favorite"), "{shown}");
    assert!(shown.contains("expires\t2030-01-31T07:05:00Z"), "{shown}");
    let made = edit_ok(
        &db,
        "duplicate-entry\tWork/Mail\nfavorite\tMail\tno\n"
            .replace("Mail\tno", "x\tno")
            .lines()
            .next()
            .unwrap(),
    );
    let copy = made.trim().strip_prefix("entry\t").unwrap().to_owned();
    edit_ok(&db, &format!("favorite\t{copy}\tno\nexpires\t{copy}\t\n"));
    let shown = show(&db, &copy, &["--reveal"]);
    assert!(
        shown.contains("tags\tone\n") && !shown.contains("expires\t"),
        "{shown}"
    );
    assert!(shown.contains("field\tPassword\tpw-one"));
    for bad in ["favorite\tWork/Mail\tmaybe", "expires\tWork/Mail\tsoon"] {
        let out = kpz(&["edit", s(&db), "--password-stdin"], &format!("{PW}\n{bad}\n"));
        assert!(!out.status.success());
    }
}

#[test]
fn script_sets_and_removes_a_one_time_code() {
    let dir = TempDir::new();
    let db = create(&dir);
    let totp = || {
        kpz(
            &["totp", s(&db), "Work/Mail", "--at", "59", "--password-stdin"],
            &format!("{PW}\n"),
        )
    };
    // The RFC 6238 test key; its code at 59 seconds is known.
    edit_ok(
        &db,
        "set-otp\tWork/Mail\tgezd gnbv gy3t qojq gezd gnbv gy3t qojq\n",
    );
    assert!(text(&totp().stdout).contains("code\t287082"));
    let out = kpz(
        &["edit", s(&db), "--password-stdin"],
        &format!("{PW}\nset-otp\tWork/Mail\tnot-a-key\n"),
    );
    assert!(!out.status.success() && !text(&out.stderr).contains("not-a-key"));
    edit_ok(&db, "remove-otp\tWork/Mail\n");
    assert!(!totp().status.success());
}

#[test]
fn history_is_listed_shown_restored_and_deleted() {
    let dir = TempDir::new();
    let db = create(&dir);
    std::thread::sleep(std::time::Duration::from_millis(1100));
    edit_ok(&db, "set\tWork/Mail\tPassword\tpw-two\n");
    let list = || {
        run_ok(
            &["history", s(&db), "Work/Mail", "--password-stdin"],
            &format!("{PW}\n"),
        )
    };
    let lines = list();
    assert_eq!(lines.lines().count(), 1, "{lines}");
    assert!(lines.starts_with("version\t0\t") && lines.ends_with("\tMail\tuser-one\n"));
    let time = lines.split('\t').nth(2).unwrap().to_owned();
    let version = |extra: &[&str]| {
        let mut args = vec!["history", s(&db), "Work/Mail", "--index", "0", "--password-stdin"];
        args.extend_from_slice(extra);
        run_ok(&args, &format!("{PW}\n"))
    };
    assert!(!version(&[]).contains("pw-one"));
    assert!(version(&["--reveal"]).contains("field\tPassword\tpw-one"));
    let out = kpz(
        &["edit", s(&db), "--password-stdin"],
        &format!("{PW}\nrestore-history\tWork/Mail\t0\t2001-01-01T00:00:00Z\n"),
    );
    assert!(!out.status.success(), "another time must stop it");
    std::thread::sleep(std::time::Duration::from_millis(1100));
    edit_ok(&db, &format!("restore-history\tWork/Mail\t0\t{time}\n"));
    assert!(show(&db, "Work/Mail", &["--reveal"]).contains("field\tPassword\tpw-one"));
    assert_eq!(list().lines().count(), 2);
    edit_ok(&db, &format!("delete-history\tWork/Mail\t0\t{time}\n"));
    assert_eq!(list().lines().count(), 1);
}

#[test]
fn an_attachment_goes_to_a_new_file_only() {
    let dir = TempDir::new();
    let db = create(&dir);
    let from = dir.path("in.bin");
    std::fs::write(&from, [0u8, 1, 2, 255]).unwrap();
    // A backslash of a Windows path would start an escape in the script.
    let named = s(&from).replace('\\', r"\\");
    edit_ok(&db, &format!("attach\tWork/Mail\tdata.bin\t{named}\n"));
    let to = dir.path("out.bin");
    let save = |name: &str| {
        kpz(
            &[
                "save-attachment",
                s(&db),
                "Work/Mail",
                name,
                s(&to),
                "--password-stdin",
            ],
            &format!("{PW}\n"),
        )
    };
    assert!(!save("other").status.success() && !to.exists());
    assert!(save("data.bin").status.success());
    assert_eq!(std::fs::read(&to).unwrap(), [0u8, 1, 2, 255]);
    assert!(!save("data.bin").status.success(), "must not overwrite");
}

#[test]
fn settings_are_shown_and_changed() {
    let dir = TempDir::new();
    let db = create(&dir);
    edit_ok(
        &db,
        "setting\tname\tNew name\nsetting\tdefault-user-name\tann\nsetting\trecycle-bin\tno\nsetting\thistory-items\t\nsetting\thistory-mib\t2\n",
    );
    let out = kpz(
        &[
            "settings",
            s(&db),
            "--kdf",
            "aes:20000",
            "--cipher",
            "aes",
            "--password-stdin",
        ],
        &format!("{PW}\n"),
    );
    assert!(out.status.success() && text(&out.stderr).contains("100,000 rounds"));
    let shown = run_ok(&["settings", s(&db), "--password-stdin"], &format!("{PW}\n"));
    for line in [
        "name\tNew name\n",
        "default-user-name\tann\n",
        "recycle-bin\tno\n",
        "history-items\tunlimited\n",
        "history-mib\t2\n",
        "cipher\tAES-256",
        "20000",
    ] {
        assert!(shown.contains(line), "{shown}");
    }
    // Settings this version could not open again are refused.
    let before = std::fs::read(&db).unwrap();
    let out = kpz(
        &[
            "settings",
            s(&db),
            "--kdf",
            "argon2id:4096:2:2",
            "--password-stdin",
        ],
        "",
    );
    assert!(!out.status.success());
    assert_eq!(std::fs::read(&db).unwrap(), before);
}

#[test]
fn a_new_key_file_is_made_and_never_replaces_one() {
    let dir = TempDir::new();
    let db = create(&dir);
    let key = dir.path("new.keyx");
    let passwd = || {
        kpz(
            &["passwd", s(&db), "--create-key-file", s(&key), "--password-stdin"],
            &format!("{PW}\nnew-pass\n"),
        )
    };
    let out = passwd();
    assert!(out.status.success(), "{}", text(&out.stderr));
    let made = std::fs::read(&key).unwrap();
    assert_eq!(ls(&db, "new-pass", false).status.code(), Some(2));
    run_ok(
        &["ls", s(&db), "--key-file", s(&key), "--password-stdin"],
        "new-pass\n",
    );
    let other = dir.path("other.kdbx");
    let create = || {
        kpz(
            &[
                "create",
                s(&other),
                "--create-key-file",
                s(&key),
                "--new-no-password",
                "--kdf",
                FAST,
            ],
            "",
        )
    };
    assert!(!create().status.success() && !other.exists());
    assert_eq!(std::fs::read(&key).unwrap(), made);
    std::fs::remove_file(&key).unwrap();
    assert!(create().status.success());
    run_ok(&["ls", s(&other), "--key-file", s(&key), "--no-password"], "");
}

#[test]
fn show_resolves_references_only_when_asked() {
    let dir = TempDir::new();
    let db = create(&dir);
    edit_ok(
        &db,
        "add-entry\tWork\tOther\nset\tWork/Other\tUserName\t{REF:P@T:Mail}\nset\tWork/Other\tPassword\t{REF:P@T:Mail}\n",
    );
    assert!(show(&db, "Work/Other", &["--reveal"]).contains("field\tUserName\t{REF:P@T:Mail}"));
    // A plain field can lead to a password.
    assert!(!show(&db, "Work/Other", &["--resolve"]).contains("pw-one"));
    let shown = show(&db, "Work/Other", &["--resolve", "--reveal"]);
    assert!(shown.contains("field\tUserName\tpw-one") && shown.contains("field\tPassword\tpw-one"));
}

/// Start `kpz`, send the password, let another program change the file with `theirs`, then
/// send the rest.
fn with_change_meanwhile(db: &Path, args: &[&str], rest: &str, theirs: &[(&[&str], &str)]) -> Output {
    let mut child = Command::new(env!("CARGO_BIN_EXE_kpz"))
        .args(args)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    let mut stdin = child.stdin.take().unwrap();
    stdin.write_all(format!("{PW}\n").as_bytes()).unwrap();
    std::thread::sleep(std::time::Duration::from_millis(1500));
    for (more, script) in theirs {
        let mut args = vec![more[0], s(db), "--password-stdin"];
        args.extend(&more[1..]);
        run_ok(&args, &format!("{PW}\n{script}"));
    }
    // KeePass times count in seconds.
    std::thread::sleep(std::time::Duration::from_millis(1100));
    stdin.write_all(rest.as_bytes()).unwrap();
    drop(stdin);
    child.wait_with_output().unwrap()
}

#[test]
fn a_change_made_while_a_command_waits_for_input_is_kept() {
    let dir = TempDir::new();
    let db = create(&dir);
    let theirs: [(&[&str], &str); 2] = [
        (
            &["edit"],
            "set\tWork/Mail\tPassword\trotated\nsetting\thistory-items\t3\n",
        ),
        (&["settings", "--kdf", "aes:2000"], ""),
    ];
    let kept = |password: &str, rounds: &str| {
        let line = format!("{password}\n");
        let shown = run_ok(
            &["show", s(&db), "Work/Mail", "--reveal", "--password-stdin"],
            &line,
        );
        let settings = run_ok(&["settings", s(&db), "--password-stdin"], &line);
        assert!(shown.contains("field\tPassword\trotated"));
        assert!(settings.contains("history-items\t3\n") && settings.contains(rounds));
        shown
    };
    let out = with_change_meanwhile(
        &db,
        &["edit", s(&db), "--password-stdin"],
        "set\tWork/Mail\tUserName\tuser-two\n",
        &theirs,
    );
    assert!(out.status.success(), "{}", text(&out.stderr));
    assert!(kept(PW, "2000").contains("field\tUserName\tuser-two"));

    let theirs: [(&[&str], &str); 1] = [(&["settings", "--kdf", "aes:3000"], "")];
    let out = with_change_meanwhile(
        &db,
        &["passwd", s(&db), "--password-stdin"],
        "new-pass\n",
        &theirs,
    );
    assert!(out.status.success(), "{}", text(&out.stderr));
    assert_eq!(ls(&db, PW, false).status.code(), Some(2));
    kept("new-pass", "3000");
}

/// Some systems and services set a hard limit of 0 for core dumps, which only root can raise.
#[cfg(unix)]
#[test]
fn a_hard_core_limit_of_zero_is_fine() {
    let out = Command::new("sh")
        .args([
            "-c",
            "ulimit -Hc 0; exec \"$0\" generate",
            env!("CARGO_BIN_EXE_kpz"),
        ])
        .output()
        .unwrap();
    assert_eq!(out.status.code(), Some(0));
}
