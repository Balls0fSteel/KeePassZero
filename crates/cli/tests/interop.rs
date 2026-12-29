//! Interop with KeePassXC through `keepassxc-cli` (black box, D5): it reads what we write,
//! we read what it writes, and merges work in both directions. Skipped when
//! `keepassxc-cli` is not on `PATH`, unless `KPZ_REQUIRE_KEEPASSXC=1` (CI) makes that a
//! failure. Every test works in its own temporary folder; the passwords are test values.
//!
//! KDBX stores times in whole seconds, and both apps tell versions of an entry apart by
//! their modification time, so the tests wait a second between changes that must count
//! as separate versions.

#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing,
    clippy::print_stderr
)]

use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::{Command, Output, Stdio};
use std::time::Duration;

const PW: &str = "interop-pass";
const XC: &str = "keepassxc-cli";

struct TempDir(PathBuf);

impl TempDir {
    fn new() -> Self {
        let mut b = [0u8; 8];
        getrandom::fill(&mut b).unwrap();
        let name: String = b.iter().map(|x| format!("{x:02x}")).collect();
        let p = std::env::temp_dir().join(format!("kpz-interop-{name}"));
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

/// Whether `keepassxc-cli` can run; panics instead when CI requires it.
fn have_keepassxc() -> bool {
    let ok = Command::new(XC)
        .arg("--version")
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status()
        .is_ok_and(|s| s.success());
    if !ok {
        assert!(
            std::env::var_os("KPZ_REQUIRE_KEEPASSXC").is_none(),
            "keepassxc-cli is required (KPZ_REQUIRE_KEEPASSXC) but cannot run"
        );
        eprintln!("skipped: keepassxc-cli not found");
    }
    ok
}

fn run(program: &str, args: &[&str], stdin: &str) -> Output {
    let mut child = Command::new(program)
        .args(args)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    // A program may end without reading everything; its output and exit code tell the rest.
    match child.stdin.take().unwrap().write_all(stdin.as_bytes()) {
        Err(e) if e.kind() == std::io::ErrorKind::BrokenPipe => {}
        r => r.unwrap(),
    }
    child.wait_with_output().unwrap()
}

fn text(b: &[u8]) -> String {
    String::from_utf8_lossy(b).into_owned()
}

fn s(p: &Path) -> &str {
    p.to_str().unwrap()
}

/// `kpz` with the password and then `extra` on stdin; must succeed.
fn kpz(args: &[&str], extra: &str) -> String {
    let out = run(env!("CARGO_BIN_EXE_kpz"), args, &format!("{PW}\n{extra}"));
    assert!(
        out.status.success(),
        "kpz {} failed: {}",
        args[0],
        text(&out.stderr)
    );
    text(&out.stdout)
}

/// `keepassxc-cli` with the password and then `extra` on stdin; must succeed. Returns
/// stdout and stderr together (it reports merges and warnings on both).
fn xc(args: &[&str], extra: &str) -> String {
    let out = run(XC, args, &format!("{PW}\n{extra}"));
    let all = format!("{}{}", text(&out.stdout), text(&out.stderr));
    assert!(out.status.success(), "keepassxc-cli {} failed: {all}", args[0]);
    all
}

/// `keepassxc-cli` output without its password prompt.
fn xc_out(args: &[&str]) -> String {
    let out = run(XC, args, &format!("{PW}\n"));
    assert!(
        out.status.success(),
        "keepassxc-cli {} failed: {}",
        args[0],
        text(&out.stderr)
    );
    text(&out.stdout)
}

/// An attachment exported by KeePassXC to a file (its `--stdout` export decodes the
/// bytes as text, which is lossy).
fn xc_attachment(dir: &TempDir, db: &Path, entry: &str, name: &str) -> Vec<u8> {
    let out = dir.path("exported.bin");
    let _ = std::fs::remove_file(&out);
    xc(&["attachment-export", "-q", s(db), entry, name, s(&out)], "");
    std::fs::read(&out).unwrap()
}

fn next_second() {
    std::thread::sleep(Duration::from_millis(1100));
}

/// The `field <name> <value>` lines of `kpz show --reveal`.
fn kpz_field(db: &Path, entry: &str, name: &str) -> String {
    let out = kpz(&["show", s(db), entry, "--reveal", "--password-stdin"], "");
    let prefix = format!("field\t{name}\t");
    out.lines()
        .find_map(|l| l.strip_prefix(&prefix))
        .unwrap_or_else(|| panic!("no field {name}"))
        .to_owned()
}

fn kpz_history(db: &Path, entry: &str) -> usize {
    let out = kpz(&["show", s(db), entry, "--password-stdin"], "");
    out.lines()
        .find_map(|l| l.strip_prefix("history\t"))
        .unwrap()
        .parse()
        .unwrap()
}

/// Titles of the live entries (`kpz ls`, recycle bin left out).
fn kpz_titles(db: &Path) -> Vec<String> {
    let out = kpz(&["ls", s(db), "--password-stdin"], "");
    let mut t: Vec<String> = out
        .lines()
        .filter(|l| l.starts_with("entry\t"))
        .map(|l| l.rsplit('\t').next().unwrap().to_owned())
        .collect();
    t.sort();
    t
}

const PASSWORD: &str = "p&<>\"'\u{e4}\tx";
const NOTES: &str = "line1\nline2";

/// A database written by `kpz`: one entry with awkward values, an attachment and tags,
/// and a second entry that a later edit (one second on) moves to the recycle bin.
fn ours(dir: &TempDir, name: &str, kdf: &str, cipher: &str) -> PathBuf {
    let db = dir.path(name);
    let att = dir.path("att.bin");
    std::fs::write(&att, b"attachment bytes\x00\x01\xff").unwrap();
    let script = format!(
        "add-group\t/\tWork\nadd-entry\tWork\tMail\nset\tWork/Mail\tUserName\tsomeone\n\
         set-protected\tWork/Mail\tPassword\tp&<>\"'\u{e4}\\tx\n\
         set\tWork/Mail\tNotes\tline1\\nline2\nattach\tWork/Mail\tfile.bin\t{}\n\
         tags\tWork/Mail\ta;b\nadd-entry\tWork\tGone\n",
        s(&att)
    );
    kpz(
        &[
            "create",
            s(&db),
            "--password-stdin",
            "--kdf",
            kdf,
            "--cipher",
            cipher,
            "--script",
        ],
        &script,
    );
    next_second();
    kpz(
        &["edit", s(&db), "--password-stdin", "--script"],
        "set\tWork/Mail\tURL\thttps://example.invalid\ndelete-entry\tWork/Gone\n",
    );
    db
}

#[test]
fn keepassxc_reads_what_we_write() {
    if !have_keepassxc() {
        return;
    }
    let dir = TempDir::new();
    for (kdf, cipher) in [
        ("argon2id:8:2:2", "chacha20"),
        ("aes:1000", "aes"),
        ("argon2id:8:2:2", "twofish"),
    ] {
        let db = ours(&dir, &format!("ours-{cipher}.kdbx"), kdf, cipher);
        let ls = xc_out(&["ls", "-q", "-R", "-f", s(&db)]);
        assert!(ls.lines().any(|l| l == "Work/Mail"), "{cipher}: {ls}");
        assert!(ls.lines().any(|l| l == "Recycle Bin/Gone"), "{cipher}: {ls}");
        let show = xc_out(&[
            "show",
            "-q",
            "-s",
            "-a",
            "Password",
            "-a",
            "Notes",
            "-a",
            "URL",
            "-a",
            "UserName",
            "-a",
            "Tags",
            s(&db),
            "Work/Mail",
        ]);
        assert_eq!(
            show,
            // KeePassXC shows tags comma-separated.
            format!("{PASSWORD}\n{NOTES}\nhttps://example.invalid\nsomeone\na,b\n"),
            "{cipher}"
        );
        let att = xc_attachment(&dir, &db, "Work/Mail", "file.bin");
        assert_eq!(att, b"attachment bytes\x00\x01\xff", "{cipher}");
    }
}

#[test]
fn we_read_what_keepassxc_writes() {
    if !have_keepassxc() {
        return;
    }
    let dir = TempDir::new();
    let db = dir.path("theirs.kdbx");
    let att = dir.path("att.bin");
    std::fs::write(&att, b"\x00their bytes\xff").unwrap();
    // keepassxc-cli creates KDBX 3.1 with AES-KDF tuned to at least 100 ms.
    xc(
        &["db-create", "-q", "-p", "-t", "100", s(&db)],
        &format!("{PW}\n"),
    );
    xc(&["mkdir", "-q", s(&db), "Work"], "");
    xc(
        &[
            "add",
            "-q",
            "-u",
            "someone",
            "--url",
            "https://example.invalid",
            "-p",
            s(&db),
            "Work/Mail",
        ],
        &format!("{PASSWORD}\n{PASSWORD}\n"),
    );
    xc(
        &[
            "attachment-import",
            "-q",
            s(&db),
            "Work/Mail",
            "file.bin",
            s(&att),
        ],
        "",
    );
    assert_eq!(
        kpz_field(&db, "Work/Mail", "Password"),
        PASSWORD.replace('\t', "\\t")
    );
    assert_eq!(kpz_field(&db, "Work/Mail", "UserName"), "someone");

    // Upgrade to 4.1 with a cheap KDF; KeePassXC reads every value back.
    next_second();
    kpz(
        &[
            "edit",
            s(&db),
            "--password-stdin",
            "--upgrade",
            "--kdf",
            "aes:1000",
            "--script",
        ],
        "set\tWork/Mail\tNotes\tline1\\nline2\n",
    );
    let info = kpz(&["info", s(&db)], "");
    assert!(info.contains("KDBX 4.1"), "{info}");
    let show = xc_out(&[
        "show",
        "-q",
        "-s",
        "-a",
        "Password",
        "-a",
        "Notes",
        "-a",
        "UserName",
        s(&db),
        "Work/Mail",
    ]);
    assert_eq!(show, format!("{PASSWORD}\n{NOTES}\nsomeone\n"));
    let att_back = xc_attachment(&dir, &db, "Work/Mail", "file.bin");
    assert_eq!(att_back, b"\x00their bytes\xff");
}

#[test]
fn keepassxc_edits_of_our_file_read_back_and_merge() {
    if !have_keepassxc() {
        return;
    }
    let dir = TempDir::new();
    let base = ours(&dir, "base.kdbx", "aes:1000", "chacha20");
    kpz(
        &["edit", s(&base), "--password-stdin", "--script"],
        "add-group\t/\tDoomed\nadd-entry\tDoomed\tInside\n",
    );
    let theirs = dir.path("theirs.kdbx");
    std::fs::copy(&base, &theirs).unwrap();
    let mine = dir.path("mine.kdbx");
    std::fs::copy(&base, &mine).unwrap();
    next_second();

    // KeePassXC: add an entry, rename ours, delete a group for good (recycle, then
    // delete from the bin), delete the recycled entry for good.
    xc(
        &["add", "-q", "-u", "u2", "-p", s(&theirs), "Work/FromXC"],
        "xc-pass\nxc-pass\n",
    );
    xc(&["edit", "-q", "-t", "Mail3", s(&theirs), "Work/Mail"], "");
    xc(&["rmdir", "-q", s(&theirs), "Doomed"], "");
    xc(&["rmdir", "-q", s(&theirs), "Recycle Bin/Doomed"], "");
    xc(&["rm", "-q", s(&theirs), "Recycle Bin/Gone"], "");
    kpz(&["verify", s(&theirs), "--password-stdin"], "");
    assert_eq!(kpz_titles(&theirs), ["FromXC", "Mail3"]);
    assert_eq!(
        kpz_field(&theirs, "Work/Mail3", "Password"),
        PASSWORD.replace('\t', "\\t")
    );

    // Our copy changed earlier; merging theirs (newer) takes their version and keeps
    // ours in history once, and their deletions apply (KeePassXC records the deletion
    // of a group's contents too).
    kpz(
        &["edit", s(&mine), "--password-stdin", "--script"],
        "set\tWork/Mail\tUserName\tkpz-first\n",
    );
    let before = kpz_history(&mine, "Work/Mail");
    next_second();
    let theirs_after = dir.path("theirs-later.kdbx");
    std::fs::copy(&theirs, &theirs_after).unwrap();
    xc(
        &["edit", "-q", "-u", "xc-later", s(&theirs_after), "Work/Mail3"],
        "",
    );
    kpz(&["merge", s(&mine), s(&theirs_after), "--password-stdin"], "");
    assert_eq!(kpz_titles(&mine), ["FromXC", "Mail3"]);
    assert_eq!(kpz_field(&mine, "Work/Mail3", "UserName"), "xc-later");
    let ls = kpz(&["ls", s(&mine), "--all", "--password-stdin"], "");
    assert!(
        !ls.contains("Doomed") && !ls.contains("Inside") && !ls.contains("Gone"),
        "{ls}"
    );
    // Their history: the original, kpz's URL edit, Mail3 (their rename); ours adds
    // "kpz-first" once. No version appears twice.
    assert_eq!(kpz_history(&mine, "Work/Mail3"), before + 2);

    // Merging the same file again changes nothing.
    let again = kpz(&["merge", s(&mine), s(&theirs_after), "--password-stdin"], "");
    assert!(again.contains("entries +0 ~0 >0 -0"), "{again}");
}

#[test]
fn keepassxc_merges_our_newer_copy_without_conflicts() {
    if !have_keepassxc() {
        return;
    }
    let dir = TempDir::new();
    let base = ours(&dir, "base.kdbx", "aes:1000", "aes");
    let theirs = dir.path("theirs.kdbx");
    std::fs::copy(&base, &theirs).unwrap();
    xc(&["edit", "-q", "-t", "Mail2", s(&theirs), "Work/Mail"], "");
    next_second();
    kpz(
        &["edit", s(&base), "--password-stdin", "--script"],
        "add-entry\tWork\tFromKpz\nset-protected\tWork/FromKpz\tPassword\tkp\nset\tWork/Mail\tUserName\tlater\n",
    );
    let out = xc(&["merge", "-q", "-s", s(&theirs), s(&base)], "");
    assert!(!out.contains("conflict"), "KeePassXC reported a conflict: {out}");
    let show = xc_out(&[
        "show",
        "-q",
        "-a",
        "Title",
        "-a",
        "UserName",
        s(&theirs),
        "Work/Mail",
    ]);
    assert_eq!(show, "Mail\nlater\n");
    let pw = xc_out(&["show", "-q", "-s", "-a", "Password", s(&theirs), "Work/FromKpz"]);
    assert_eq!(pw, "kp\n");
    kpz(&["verify", s(&theirs), "--password-stdin"], "");
}

/// Two copies of one database whose recycle bins were made apart, one by KeePassXC and one
/// here: the merged file opens there and shows one bin inside the other.
#[test]
fn keepassxc_shows_two_merged_recycle_bins_nested() {
    if !have_keepassxc() {
        return;
    }
    let dir = TempDir::new();
    let mine = dir.path("mine.kdbx");
    let theirs = dir.path("theirs.kdbx");
    kpz(
        &[
            "create",
            s(&mine),
            "--password-stdin",
            "--kdf",
            "aes:1000",
            "--script",
        ],
        "add-group\t/\tWork\nadd-entry\tWork\tKept\nadd-entry\tWork\tOne\nadd-entry\tWork\tTwo\n",
    );
    std::fs::copy(&mine, &theirs).unwrap();
    next_second();
    kpz(
        &["edit", s(&mine), "--password-stdin", "--script"],
        "delete-entry\tWork/One\n",
    );
    next_second();
    xc(&["rm", "-q", s(&theirs), "Work/Two"], "");

    // Both directions give the same tree; KeePassXC's bin is the later one.
    let mut merged = Vec::new();
    for (name, into, from) in [("a.kdbx", &mine, &theirs), ("b.kdbx", &theirs, &mine)] {
        let db = dir.path(name);
        std::fs::copy(into, &db).unwrap();
        kpz(&["merge", s(&db), s(from), "--password-stdin"], "");
        kpz(&["verify", s(&db), "--password-stdin"], "");
        let mut list: Vec<String> = xc_out(&["ls", "-q", "-R", "-f", s(&db)])
            .lines()
            .map(str::to_owned)
            .collect();
        list.sort();
        assert_eq!(
            list,
            [
                "Recycle Bin/",
                "Recycle Bin/Recycle Bin/",
                "Recycle Bin/Recycle Bin/One",
                "Recycle Bin/Two",
                "Work/",
                "Work/Kept",
            ]
        );
        // Neither app offers what is in there, and nothing is left to merge.
        assert!(!kpz(&["ls", s(&db), "--password-stdin"], "").contains("One"));
        assert!(!xc_out(&["search", "-q", s(&db), "Kept"]).contains("Recycle"));
        merged.push(db);
    }
    let again = kpz(&["merge", s(&merged[0]), s(&merged[1]), "--password-stdin"], "");
    assert!(again.contains("entries +0 ~0 >0 -0"), "{again}");
    // KeePassXC goes on with the outer bin.
    xc(&["rm", "-q", s(&merged[0]), "Work/Kept"], "");
    let list = xc_out(&["ls", "-q", "-R", "-f", s(&merged[0])]);
    assert!(list.lines().any(|l| l == "Recycle Bin/Kept"), "{list}");
}

fn unix_now() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_secs() as i64
}

#[test]
fn keepassxc_and_we_agree_on_one_time_codes_and_references() {
    if !have_keepassxc() {
        return;
    }
    let dir = TempDir::new();
    let db = dir.path("otp.kdbx");
    let b32 = "GEZDGNBVGY3TQOJQGEZDGNBVGY3TQOJQ";
    let b32_512 = "GEZDGNBVGY3TQOJQGEZDGNBVGY3TQOJQGEZDGNBVGY3TQOJQGEZDGNBVGY3TQOJQGEZDGNBVGY3TQOJQGEZDGNBVGY3TQOJQGEZDGNA";
    let script = format!(
        "add-entry\t/\tUri\n\
         set-protected\tUri\totp\totpauth://totp/Ex:a?secret={b32}&issuer=Ex&digits=6\n\
         add-entry\t/\tUri512\n\
         set-protected\tUri512\totp\totpauth://totp/Ex:b?secret={b32_512}&algorithm=SHA512&digits=8&period=60\n\
         add-entry\t/\tTimeOtp\n\
         set-protected\tTimeOtp\tTimeOtp-Secret-Base32\t{b32}\n\
         set\tTimeOtp\tTimeOtp-Length\t7\n\
         add-entry\t/\tLegacy\n\
         set-protected\tLegacy\tTOTP Seed\t{b32}\n\
         set\tLegacy\tTOTP Settings\t30;8\n\
         add-entry\t/\tTarget\n\
         set\tTarget\tUserName\ttarget-user\n\
         set\tTarget\tPassword\ttarget-pass\n\
         add-entry\t/\tRef\n\
         set\tRef\tUserName\t{{REF:U@T:Target}}\n\
         set\tRef\tPassword\t{{REF:P@T:Target}}\n"
    );
    kpz(
        &[
            "create",
            s(&db),
            "--password-stdin",
            "--kdf",
            "argon2id:1:2:2",
            "--script",
        ],
        &script,
    );
    // KeePassXC 2.7.6 does not read the TimeOtp fields; 2.7.10 does.
    let version = text(&Command::new(XC).arg("--version").output().unwrap().stdout);
    let version: Vec<u32> = version.trim().split('.').filter_map(|n| n.parse().ok()).collect();
    let old = version.as_slice() < [2, 7, 10].as_slice();
    if old {
        eprintln!("skipped: the TimeOtp entry needs keepassxc-cli 2.7.10");
    }
    let entries = ["Uri", "Uri512", "Legacy", "TimeOtp"];
    for entry in entries.into_iter().take(if old { 3 } else { 4 }) {
        // Ask both inside one period; retry once if a period boundary fell in between.
        let mut agreed = false;
        for _ in 0..3 {
            let t0 = unix_now();
            let theirs = xc_out(&["show", "-q", "-t", s(&db), entry]).trim().to_owned();
            let ours = kpz(
                &["totp", s(&db), entry, "--password-stdin", "--at", &t0.to_string()],
                "",
            );
            let ours = ours
                .lines()
                .find_map(|l| l.strip_prefix("code\t"))
                .unwrap()
                .to_owned();
            if unix_now() / 30 != t0 / 30 {
                continue;
            }
            assert_eq!(ours, theirs, "{entry}");
            agreed = true;
            break;
        }
        assert!(agreed, "{entry}: no stable period to compare in");
    }
    // KeePassXC resolves the references we store.
    let shown = xc_out(&["show", "-q", "-a", "UserName", "-a", "Password", s(&db), "Ref"]);
    assert_eq!(shown.lines().collect::<Vec<_>>(), ["target-user", "target-pass"]);
}

/// A CSV file KeePassXC exports comes in whole: folders, codes, quotes, line breaks, tags of
/// our own aside. The entries keep the password, address, notes and code.
#[test]
fn a_csv_export_of_keepassxc_can_be_imported() {
    if !have_keepassxc() {
        return;
    }
    let dir = TempDir::new();
    let from = dir.path("from.kdbx");
    kpz(
        &[
            "create",
            s(&from),
            "--password-stdin",
            "--kdf",
            "aes:1000",
            "--script",
        ],
        "add-group\t/\tWork\nadd-entry\tWork\tMail\n\
         set\tWork/Mail\tUserName\tann\nset-protected\tWork/Mail\tPassword\ta\"b,c\\\\d;é\n\
         set\tWork/Mail\tURL\thttps://mail.example\nset\tWork/Mail\tNotes\tone\\ntwo\n\
         set-protected\tWork/Mail\totp\totpauth://totp/x?secret=JBSWY3DPEHPK3PXP&period=30&digits=6\n",
    );
    let csv = dir.path("xc.csv");
    std::fs::write(&csv, xc_out(&["export", "-q", "-f", "csv", s(&from)])).unwrap();
    let to = dir.path("to.kdbx");
    kpz(&["create", s(&to), "--password-stdin", "--kdf", "aes:1000"], "");
    let out = kpz(&["import", s(&to), s(&csv), "--password-stdin"], "");
    assert_eq!(out, "imported\t1\talready here\t0\tcodes\t1\n");
    let listed = kpz(&["search", s(&to), "Mail", "--password-stdin"], "");
    assert!(listed.contains("Database/Imported/Work\tMail"), "{listed}");
    let entry = "Imported/Work/Mail";
    for field in ["UserName", "Password", "URL", "Notes"] {
        assert_eq!(
            kpz_field(&to, entry, field),
            kpz_field(&from, "Work/Mail", field),
            "{field}"
        );
    }
    let code = |db: &Path, e: &str| kpz(&["totp", s(db), e, "--at", "1700000000", "--password-stdin"], "");
    assert_eq!(code(&to, entry), code(&from, "Work/Mail"));
}
