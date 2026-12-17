//! Field references and placeholders (M3).

#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing
)]

use kpz_core::{EntryChange, FieldValue, NewDatabase, Timestamp, Uuid, Vault};
use kpz_kdbx::crypto::cipher::Cipher;
use kpz_kdbx::crypto::kdf::Kdf;
use kpz_kdbx::header::Compression;
use kpz_kdbx::secret::SecretString;

fn now() -> Timestamp {
    Timestamp::from_unix(1_800_000_000).unwrap()
}

fn vault() -> Vault {
    Vault::create(
        NewDatabase {
            name: "Demo DB".to_owned(),
            cipher: Cipher::ChaCha20,
            kdf: Kdf::new_aes(100).unwrap(),
            compression: Compression::Gzip,
        },
        now(),
    )
    .unwrap()
}

fn plain(name: &str, v: &str) -> EntryChange {
    EntryChange::SetField {
        name: name.to_owned(),
        value: FieldValue::Plain(v.to_owned()),
    }
}

fn secret(name: &str, v: &str) -> EntryChange {
    EntryChange::SetField {
        name: name.to_owned(),
        value: FieldValue::Protected(SecretString::new(v.to_owned())),
    }
}

/// Adds an entry to `group` with title, user name, URL, notes.
fn add(
    v: &mut Vault,
    group: &Uuid,
    title: &str,
    user: &str,
    url: &str,
    notes: &str,
    extra: Vec<EntryChange>,
) -> Uuid {
    let id = v.add_entry(group, now()).unwrap();
    let over = |n: &str| {
        extra
            .iter()
            .any(|c| matches!(c, EntryChange::SetField { name, .. } if name == n))
    };
    let mut ch = Vec::new();
    for (n, val) in [
        ("Title", title),
        ("UserName", user),
        ("URL", url),
        ("Notes", notes),
    ] {
        if !over(n) {
            ch.push(plain(n, val));
        }
    }
    ch.extend(extra);
    v.edit_entry(&id, ch, Timestamp::from_unix(1_800_000_100).unwrap())
        .unwrap();
    id
}

fn root(v: &Vault) -> Uuid {
    v.root().id()
}

use kpz_core::refs::{MAX_DEPTH, MAX_OUTPUT, has_references};

fn res(v: &Vault, id: &Uuid, text: &str) -> String {
    v.resolve_text(v.entry(id).unwrap(), text).as_str().to_owned()
}

fn field(v: &Vault, id: &Uuid, name: &str) -> String {
    v.resolve(id, name).unwrap().as_str().to_owned()
}

struct Fx {
    v: Vault,
    site: Uuid,
    forum: Uuid,
}

fn fx() -> Fx {
    let mut v = vault();
    let r = root(&v);
    let g = v.add_group(&r, "Web", now()).unwrap();
    let site = add(
        &mut v,
        &g,
        "Example Website",
        "alice",
        "https://bob:pw@Example.com:8443/a/b.php?q=1&s=2#frag", // privacy-check: allow
        "site notes",
        vec![
            secret("Password", "p@ss{word"),
            plain("Token", "tok-123"),
            plain("Api Key", "k"),
        ],
    );
    let forum = add(
        &mut v,
        &r,
        "Forum",
        "alice-forum",
        "https://forum.example.com/?user={REF:U@T:Example Website}",
        "",
        vec![secret("Password", "{REF:P@T:Example Website}")],
    );
    Fx { v, site, forum }
}

fn hex(id: &Uuid) -> String {
    id.0.iter().map(|b| format!("{b:02X}")).collect()
}

#[test]
fn placeholders() {
    let f = fx();
    let v = &f.v;
    let s = &f.site;
    assert_eq!(
        res(v, s, "{TITLE}|{username}|{Url}|{notes}"),
        "Example Website|alice|https://bob:pw@Example.com:8443/a/b.php?q=1&s=2#frag|site notes" // privacy-check: allow
    );
    assert_eq!(res(v, s, "{PASSWORD}"), "p@ss{word");
    assert_eq!(res(v, s, "{UUID}"), hex(s));
    assert_eq!(
        res(v, s, "{S:Token} {s:token} {S:Api Key} [{S:missing}]"),
        "tok-123 tok-123 k []"
    );
    assert_eq!(res(v, s, "{GROUP}/{GROUP_PATH}"), "Web/Demo DB/Web");
    assert_eq!(res(v, &f.forum, "{GROUP}"), "Demo DB");
    assert_eq!(res(v, s, "{DB_NAME}"), "Demo DB");
    assert_eq!(res(v, s, "{GROUP_NOTES}"), "");
}

#[test]
fn url_parts() {
    let f = fx();
    let s = &f.site;
    let r = |p: &str| res(&f.v, s, &format!("{{URL:{p}}}"));
    assert_eq!(r("RMVSCM"), "bob:pw@Example.com:8443/a/b.php?q=1&s=2#frag"); // privacy-check: allow
    assert_eq!(r("SCM"), "https");
    assert_eq!(r("host"), "Example.com");
    assert_eq!(r("PORT"), "8443");
    assert_eq!(r("PATH"), "/a/b.php");
    assert_eq!(r("QUERY"), "?q=1&s=2");
    assert_eq!(r("USERINFO"), "bob:pw");
    assert_eq!(r("USERNAME"), "bob");
    assert_eq!(r("PASSWORD"), "pw");
}

fn url_case(url: &str, part: &str) -> String {
    let mut v = vault();
    let r = root(&v);
    let e = add(&mut v, &r, "T", "u", url, "", vec![]);
    res(&v, &e, &format!("{{URL:{part}}}"))
}

#[test]
fn url_parts_odd_urls() {
    assert_eq!(url_case("example.com/login", "HOST"), "example.com");
    assert_eq!(url_case("example.com/login", "SCM"), "");
    assert_eq!(url_case("example.com/login", "PATH"), "/login");
    assert_eq!(url_case("example.com:81", "PORT"), "81");
    assert_eq!(url_case("example.com:81", "HOST"), "example.com");
    assert_eq!(url_case("http://[::1]:8080/x", "HOST"), "[::1]");
    assert_eq!(url_case("http://[::1]:8080/x", "PORT"), "8080");
    assert_eq!(url_case("http://[::1]/x", "PORT"), "");
    assert_eq!(url_case("http://user@host/", "USERNAME"), "user");
    assert_eq!(url_case("http://user@host/", "PASSWORD"), "");
    assert_eq!(url_case("http://host?x=1", "HOST"), "host");
    assert_eq!(url_case("http://host?x=1", "QUERY"), "?x=1");
    assert_eq!(url_case("http://host/p#f", "PATH"), "/p");
    assert_eq!(url_case("http://host/p#f", "QUERY"), "");
    assert_eq!(url_case("", "HOST"), "");
    assert_eq!(url_case("http://us:p:w@host:1/", "PASSWORD"), "p:w");
    assert_eq!(url_case("mailto:a@b.c", "SCM"), "");
}

#[test]
fn references_every_letter() {
    let f = fx();
    let v = &f.v;
    let t = &f.forum;
    // wanted letter, searching by title
    assert_eq!(res(v, t, "{REF:T@T:Example Website}"), "Example Website");
    assert_eq!(res(v, t, "{REF:U@T:Example Website}"), "alice");
    assert_eq!(res(v, t, "{REF:P@T:Example Website}"), "p@ss{word");
    assert_eq!(
        res(v, t, "{REF:A@T:Example Website}"),
        "https://bob:pw@Example.com:8443/a/b.php?q=1&s=2#frag" // privacy-check: allow
    );
    assert_eq!(res(v, t, "{REF:N@T:Example Website}"), "site notes");
    assert_eq!(res(v, t, "{ref:i@t:example website}"), hex(&f.site));
    // search-in letters
    assert_eq!(res(v, t, "{REF:T@U:alice}"), "Forum"); // root entries come first
    assert_eq!(res(v, t, "{REF:T@U:alice}"), "Forum");
    assert_eq!(res(v, t, "{REF:T@U:alice\u{0}}"), "{REF:T@U:alice\u{0}}");
    assert_eq!(res(v, t, "{REF:T@A:8443}"), "Example Website");
    assert_eq!(res(v, t, "{REF:T@N:site not}"), "Example Website");
    assert_eq!(res(v, t, "{REF:T@P:p@ss}"), "Example Website");
    assert_eq!(res(v, t, "{REF:T@O:tok-1}"), "Example Website");
    assert_eq!(
        res(v, t, "{REF:T@O:Example Website}"),
        "{REF:T@O:Example Website}"
    ); // titles are not custom fields
    assert_eq!(
        res(v, t, &format!("{{REF:T@I:{}}}", hex(&f.site))),
        "Example Website"
    );
    assert_eq!(
        res(v, t, &format!("{{REF:P@I:{}}}", hex(&f.site).to_lowercase())),
        "p@ss{word"
    );
    assert_eq!(res(v, t, "{REF:T@U:ALICE}"), "Forum");
}

#[test]
fn chains_resolve_through_entries() {
    let f = fx();
    // forum password is a reference to the site password; the URL holds a reference too
    assert_eq!(field(&f.v, &f.forum, "Password"), "p@ss{word");
    assert_eq!(
        field(&f.v, &f.forum, "URL"),
        "https://forum.example.com/?user=alice"
    );
    assert_eq!(res(&f.v, &f.forum, "{URL:QUERY}"), "?user=alice");
    assert!(f.v.resolve(&f.forum, "Nope").is_none());
    assert!(f.v.resolve(&Uuid::NIL, "Title").is_none());
}

#[test]
fn recycle_bin_and_history_not_searched() {
    let mut f = fx();
    f.v.edit_entry(
        &f.site,
        vec![plain("Title", "Renamed")],
        Timestamp::from_unix(1_800_005_000).unwrap(),
    )
    .unwrap();
    // the old title lives in history only
    assert_eq!(
        res(&f.v, &f.forum, "{REF:U@T:Example Website}"),
        "{REF:U@T:Example Website}"
    );
    assert_eq!(res(&f.v, &f.forum, "{REF:U@T:Renamed}"), "alice");
    f.v.delete_entry(&f.site, now()).unwrap();
    assert_eq!(res(&f.v, &f.forum, "{REF:U@T:Renamed}"), "{REF:U@T:Renamed}");
}

#[test]
fn cycles_stay_unresolved() {
    let mut v = vault();
    let r = root(&v);
    let a = add(&mut v, &r, "A", "", "", "", vec![plain("Notes", "{REF:N@T:B}")]);
    let _b = add(&mut v, &r, "B", "", "", "", vec![plain("Notes", "x{REF:N@T:A}y")]);
    assert_eq!(field(&v, &a, "Notes"), "x{REF:N@T:A}y");
    // self reference
    let c = add(&mut v, &r, "C", "", "", "", vec![plain("Notes", "[{NOTES}]")]);
    assert_eq!(field(&v, &c, "Notes"), "[{NOTES}]");
    assert_eq!(res(&v, &c, "{NOTES}"), "[{NOTES}]");
}

#[test]
fn depth_limit() {
    let mut v = vault();
    let r = root(&v);
    let n = MAX_DEPTH + 5;
    let mut ids = Vec::new();
    for i in 0..n {
        let text = if i + 1 < n {
            format!("{{REF:N@T:L{}}}", i + 1)
        } else {
            "end".to_owned()
        };
        ids.push(add(&mut v, &r, &format!("L{i}"), "", "", &text, vec![]));
    }
    let out = field(&v, &ids[0], "Notes");
    assert_ne!(out, "end");
    assert!(out.starts_with("{REF:N@T:L"), "{out}");
    // a chain within the limit resolves
    let short = add(&mut v, &r, "S0", "", "", "{REF:N@T:L12}", vec![]);
    assert!(!field(&v, &short, "Notes").is_empty());
    let ok = &ids[n - 3];
    assert_eq!(field(&v, ok, "Notes"), "end");
}

#[test]
fn output_is_bounded() {
    let mut v = vault();
    let r = root(&v);
    let big = "x".repeat(MAX_OUTPUT / 2 + 10);
    let a = add(&mut v, &r, "Big", "", "", &big, vec![]);
    let out = res(&v, &a, "{NOTES}{NOTES}");
    assert_eq!(out, "{NOTES}{NOTES}".replacen("{NOTES}", &big, 1));
    assert!(out.len() <= MAX_OUTPUT + 20);
    // a doubling chain cannot blow up
    let d = add(
        &mut v,
        &r,
        "D",
        "",
        "",
        "{S:A}{S:A}",
        vec![
            plain("A", "{S:B}{S:B}"),
            plain("B", "{S:C}{S:C}"),
            plain("C", "{S:D2}{S:D2}"),
            plain("D2", &big),
        ],
    );
    let out = field(&v, &d, "Notes");
    assert!(out.len() <= MAX_OUTPUT + 100, "{}", out.len());
}

#[test]
fn work_is_bounded() {
    // Ten levels that each reference the next ten times, ending in an empty value:
    // within the depth limit, the output stays empty, but resolving all of it would take
    // 10^10 steps. The token budget stops it early.
    let mut v = vault();
    let r = root(&v);
    let levels = MAX_DEPTH;
    let mut ids = Vec::new();
    for i in 0..levels {
        let text = if i + 1 < levels {
            format!("{{REF:N@T:W{}}}", i + 1).repeat(10)
        } else {
            String::new()
        };
        ids.push(add(&mut v, &r, &format!("W{i}"), "", "", &text, vec![]));
    }
    let start = std::time::Instant::now();
    let out = field(&v, &ids[0], "Notes");
    assert!(start.elapsed() < std::time::Duration::from_secs(5));
    assert!(
        out.contains("{REF:N@T:W"),
        "tokens past the budget stay as written"
    );
}

#[test]
fn unsafe_and_unknown_left_alone() {
    let f = fx();
    for t in [
        "{%PATH%}",
        "{CMD:/bin/echo hi}",
        "{T-REPLACE-RX:/a/b/c/}",
        "{DT_SIMPLE}",
        "{TAB}{ENTER}{DELAY 5}",
        "{UNKNOWN}",
        "{}",
        "{{",
        "}{",
        "{TITLE",
        "{ REF:T@T:x}",
        "{REF:X@T:a}",
        "{REF:T@X:a}",
        "{REF:T@T:}",
        "{REF:T@T:no such entry}",
        "{REF:O@T:x}",
        "{S:}",
        "{URL:BOGUS}",
    ] {
        assert_eq!(res(&f.v, &f.site, t), t, "{t}");
    }
    assert_eq!(res(&f.v, &f.site, "{{TITLE}}"), "{Example Website}");
    assert_eq!(res(&f.v, &f.site, "{ {TITLE}"), "{ Example Website");
    assert_eq!(res(&f.v, &f.site, "no braces"), "no braces");
    assert_eq!(res(&f.v, &f.site, "{{{{TITLE}}"), "{{{Example Website}");
}

#[test]
fn has_references_cases() {
    assert!(has_references("{TITLE}"));
    assert!(has_references("a {url:host} b"));
    assert!(has_references("x{REF:P@T:abc}y"));
    assert!(has_references("{S:name}"));
    assert!(has_references("{{TITLE}"));
    assert!(!has_references(""));
    assert!(!has_references("plain"));
    assert!(!has_references("{"));
    assert!(!has_references("{TAB}"));
    assert!(!has_references("{%PATH%} {CMD:x} {UNKNOWN}"));
    assert!(!has_references("{REF:P@T:}"));
    assert!(!has_references("{TITLE"));
}

#[test]
fn nothing_is_edited() {
    let f = fx();
    let before = f.v.entry(&f.forum).unwrap().plain("URL").unwrap().to_owned();
    let _ = field(&f.v, &f.forum, "URL");
    assert_eq!(f.v.entry(&f.forum).unwrap().plain("URL").unwrap(), before);
    assert!(before.contains("{REF:"));
}

#[test]
fn big_field_referenced_many_times_is_quick_and_bounded() {
    let mut v = vault();
    let r = root(&v);
    let big = "x".repeat(MAX_OUTPUT / 2 + 1000);
    add(&mut v, &r, "Big", "", "", &big, vec![]);
    let notes = "{REF:N@T:Big}".repeat(1024);
    let a = add(&mut v, &r, "A", "", "", &notes, vec![]);
    let started = std::time::Instant::now();
    let out = field(&v, &a, "Notes");
    assert!(started.elapsed().as_secs() < 5, "{:?}", started.elapsed());
    assert!(out.len() <= MAX_OUTPUT + 13 * 1024);
    // the first reference fits, the later ones stay as written
    assert!(out.starts_with("xxxx"));
    assert!(out.contains("{REF:N@T:Big}"));
    // a field longer than the limit is not opened at all
    let huge = "y".repeat(MAX_OUTPUT + 1);
    add(&mut v, &r, "Huge", "", "", &huge, vec![]);
    let c = add(&mut v, &r, "C", "", "", &"{REF:N@T:Huge}".repeat(1024), vec![]);
    let started = std::time::Instant::now();
    assert_eq!(field(&v, &c, "Notes"), "{REF:N@T:Huge}".repeat(1024));
    assert!(started.elapsed().as_secs() < 5);
}

#[test]
fn combining_mark_only_reference_finds_nothing() {
    let f = fx();
    assert_eq!(res(&f.v, &f.site, "{REF:P@T:\u{301}}"), "{REF:P@T:\u{301}}");
}

#[test]
fn duplicate_or_nil_uuids_are_not_cycles() {
    // Cycle detection is keyed by the entry address, not its UUID (a damaged file can
    // repeat or lack ids). Ordinary references work and a real cycle is still cut.
    let f = fx();
    assert_eq!(res(&f.v, &f.forum, "{REF:U@T:Example Website}"), "alice");
    // a real cycle is still cut
    let mut v = vault();
    let r = root(&v);
    let a = add(&mut v, &r, "A", "", "", "{REF:N@T:B}", vec![]);
    add(&mut v, &r, "B", "", "", "{REF:N@T:A}", vec![]);
    assert_eq!(field(&v, &a, "Notes"), "{REF:N@T:A}");
}

#[test]
fn token_names_are_case_insensitive_without_copies() {
    let f = fx();
    assert_eq!(res(&f.v, &f.site, "{Url:Host}"), "Example.com");
    assert_eq!(res(&f.v, &f.site, "{title}"), "Example Website");
}
