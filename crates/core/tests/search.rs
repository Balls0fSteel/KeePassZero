//! Search over a vault (M3).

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
        value: FieldValue::Plain(v.into()),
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

use kpz_core::SearchOptions;

fn opts() -> SearchOptions {
    SearchOptions::default()
}

struct Fx {
    v: Vault,
    a: Uuid,
    b: Uuid,
    c: Uuid,
}

fn fx() -> Fx {
    let mut v = vault();
    let r = root(&v);
    let a = add(
        &mut v,
        &r,
        "Café Bank",
        "alice@example.org",
        "https://bank.example.com",
        "Main account",
        vec![
            plain("Branch", "Zürich central"),
            secret("PIN", "s3cretpin"),
            EntryChange::SetTags(Some("finance;Work".to_owned())),
        ],
    );
    let b = add(
        &mut v,
        &r,
        "Forum",
        "bob",
        "https://forum.example.net",
        "Old notes",
        vec![EntryChange::SetTags(Some("social".to_owned()))],
    );
    let c = add(
        &mut v,
        &r,
        "Straße Shop",
        "carol",
        "",
        "",
        vec![plain("Loyalty number", "12345")],
    );
    v.edit_entry(&a, vec![secret("Password", "hunter2xyz")], now())
        .unwrap();
    Fx { v, a, b, c }
}

#[test]
fn empty_query_matches_all_in_order() {
    let f = fx();
    assert_eq!(f.v.search("", &opts()), vec![f.a, f.b, f.c]);
    assert_eq!(f.v.search("   ", &opts()), vec![f.a, f.b, f.c]);
}

#[test]
fn plain_terms_and_and() {
    let f = fx();
    assert_eq!(f.v.search("forum", &opts()), vec![f.b]);
    assert_eq!(f.v.search("example", &opts()), vec![f.a, f.b]);
    assert_eq!(f.v.search("example bank", &opts()), vec![f.a]);
    assert_eq!(f.v.search("example nothing", &opts()), Vec::<Uuid>::new());
    // user name, URL, notes, tags, custom field name and value
    assert_eq!(f.v.search("alice", &opts()), vec![f.a]);
    assert_eq!(f.v.search("main account", &opts()), vec![f.a]);
    assert_eq!(f.v.search("old", &opts()), vec![f.b]);
    assert_eq!(f.v.search("social", &opts()), vec![f.b]);
    assert_eq!(f.v.search("loyalty", &opts()), vec![f.c]);
    assert_eq!(f.v.search("12345", &opts()), vec![f.c]);
}

#[test]
fn quoted_phrases() {
    let f = fx();
    assert_eq!(f.v.search("\"main account\"", &opts()), vec![f.a]);
    assert_eq!(f.v.search("notes:\"old notes\"", &opts()), vec![f.b]);
    // unterminated quote runs to the end
    assert_eq!(f.v.search("\"main acc", &opts()), vec![f.a]);
}

#[test]
fn prefixes() {
    let f = fx();
    assert_eq!(f.v.search("title:bank", &opts()), vec![f.a]);
    assert_eq!(f.v.search("title:alice", &opts()), Vec::<Uuid>::new());
    assert_eq!(f.v.search("user:bob", &opts()), vec![f.b]);
    assert_eq!(f.v.search("username:bob", &opts()), vec![f.b]);
    assert_eq!(f.v.search("USER:bob", &opts()), vec![f.b]);
    assert_eq!(f.v.search("user:forum", &opts()), Vec::<Uuid>::new());
    assert_eq!(f.v.search("url:forum.example", &opts()), vec![f.b]);
    assert_eq!(f.v.search("notes:account", &opts()), vec![f.a]);
    assert_eq!(f.v.search("notes:bank", &opts()), Vec::<Uuid>::new());
    // tag is exact and folded
    assert_eq!(f.v.search("tag:work", &opts()), vec![f.a]);
    assert_eq!(f.v.search("tag:wor", &opts()), Vec::<Uuid>::new());
    assert_eq!(f.v.search("tag:finance tag:work", &opts()), vec![f.a]);
    // unknown prefix is a plain term, which here matches nothing
    assert_eq!(f.v.search("nope:bank", &opts()), Vec::<Uuid>::new());
    // prefix with nothing after it adds no term
    assert_eq!(f.v.search("title:", &opts()), vec![f.a, f.b, f.c]);
}

#[test]
fn exclusion() {
    let f = fx();
    assert_eq!(f.v.search("-bank", &opts()), vec![f.b, f.c]);
    assert_eq!(f.v.search("example -bank", &opts()), vec![f.b]);
    assert_eq!(f.v.search("-title:forum -user:carol", &opts()), vec![f.a]);
    assert_eq!(f.v.search("-\"main account\"", &opts()), vec![f.b, f.c]);
    assert_eq!(f.v.search("-tag:social", &opts()), vec![f.a, f.c]);
    // a lone dash is an ordinary term
    assert_eq!(f.v.search("-", &opts()), Vec::<Uuid>::new());
}

#[test]
fn folding() {
    let f = fx();
    assert_eq!(f.v.search("cafe", &opts()), vec![f.a]);
    assert_eq!(f.v.search("CAFÉ", &opts()), vec![f.a]);
    assert_eq!(f.v.search("zurich", &opts()), vec![f.a]);
    assert_eq!(f.v.search("zürich", &opts()), vec![f.a]);
    assert_eq!(f.v.search("strasse", &opts()), Vec::<Uuid>::new());
    assert_eq!(f.v.search("straße", &opts()), vec![f.c]);
    assert_eq!(f.v.search("TAG:WORK", &opts()), vec![f.a]);
}

#[test]
fn protected_only_by_option() {
    let f = fx();
    assert_eq!(f.v.search("s3cretpin", &opts()), Vec::<Uuid>::new());
    assert_eq!(f.v.search("hunter2", &opts()), Vec::<Uuid>::new());
    let with = SearchOptions {
        include_protected: true,
        ..opts()
    };
    assert_eq!(f.v.search("s3cretpin", &with), vec![f.a]);
    assert_eq!(f.v.search("HUNTER2", &with), vec![f.a]);
    assert_eq!(f.v.search("-hunter2", &with), vec![f.b, f.c]);
}

#[test]
fn recycle_bin() {
    let mut f = fx();
    f.v.delete_entry(&f.b, now()).unwrap();
    assert_eq!(f.v.search("forum", &opts()), Vec::<Uuid>::new());
    let with = SearchOptions {
        include_recycle_bin: true,
        ..opts()
    };
    assert_eq!(f.v.search("forum", &with), vec![f.b]);
    assert_eq!(f.v.search("", &opts()), vec![f.a, f.c]);
}

#[test]
fn expired() {
    let mut f = fx();
    let past = Timestamp::from_unix(1_700_000_000).unwrap();
    let future = Timestamp::from_unix(1_900_000_000).unwrap();
    f.v.edit_entry(&f.a, vec![EntryChange::SetExpiry(Some(past))], now())
        .unwrap();
    f.v.edit_entry(&f.b, vec![EntryChange::SetExpiry(Some(future))], now())
        .unwrap();
    let o = SearchOptions {
        exclude_expired: true,
        now: Some(now()),
        ..opts()
    };
    assert_eq!(f.v.search("", &o), vec![f.b, f.c]);
    // default keeps them; no clock means nothing is expired
    assert_eq!(f.v.search("", &opts()), vec![f.a, f.b, f.c]);
    let no_clock = SearchOptions {
        exclude_expired: true,
        ..opts()
    };
    assert_eq!(f.v.search("", &no_clock), vec![f.a, f.b, f.c]);
}

#[test]
fn history_is_not_searched() {
    let mut f = fx();
    f.v.edit_entry(
        &f.b,
        vec![plain("Title", "Renamed")],
        Timestamp::from_unix(1_800_001_000).unwrap(),
    )
    .unwrap();
    assert!(!f.v.entry(&f.b).unwrap().history().is_empty());
    assert_eq!(f.v.search("title:forum", &opts()), Vec::<Uuid>::new());
    assert_eq!(f.v.search("renamed", &opts()), vec![f.b]);
}

#[test]
fn debug_of_query_has_no_text() {
    let q = kpz_core::search::Query::parse("SENTINEL-hunter title:other");
    let d = format!("{q:?}");
    assert!(!d.contains("SENTINEL") && !d.contains("other"), "{d}");
    assert!(!q.is_empty());
    assert!(kpz_core::search::Query::parse("").is_empty());
    assert_eq!(fx().v.search_query(&q, &opts()), Vec::<Uuid>::new());
}

#[test]
fn many_entries() {
    let mut v = vault();
    let r = root(&v);
    let mut last = None;
    for i in 0..300 {
        last = Some(add(&mut v, &r, &format!("Entry {i}"), "u", "", "", vec![]));
    }
    assert_eq!(v.search("entry 299", &opts()), vec![last.unwrap()]);
    assert_eq!(v.search("entry", &opts()).len(), 300);
}

#[test]
fn prefix_then_space_and_long_s() {
    let f = fx();
    assert_eq!(
        f.v.search("title: forum", &opts()),
        f.v.search("title:forum", &opts())
    );
    assert_eq!(
        f.v.search("-title: forum", &opts()),
        f.v.search("-title:forum", &opts())
    );
    assert_eq!(f.v.search("tag:   work", &opts()), vec![f.a]);
    // a prefix at the very end is ignored
    assert_eq!(f.v.search("title:", &opts()), f.v.search("", &opts()));
    assert_eq!(f.v.search("forum title:", &opts()), f.v.search("forum", &opts()));
    // U+017F folds to s
    assert_eq!(
        f.v.search("stra\u{17f}\u{17f}e", &opts()),
        f.v.search("strasse", &opts())
    );
    assert_eq!(f.v.search("\u{17f}ocial", &opts()), f.v.search("social", &opts()));
}

#[test]
fn snapshots_only_for_hits_in_document_order() {
    let mut v = vault();
    let r = root(&v);
    let long = format!("{}needle", "Notes text. ".repeat(200));
    let a = add(&mut v, &r, "Alpha needle", "u", "", "", vec![]);
    let _b = add(&mut v, &r, "Beta", "u", "", "short", vec![]);
    let c = add(&mut v, &r, "Gamma", "u", "", &long, vec![]);
    let snaps = v.search_snapshots("needle", &opts());
    let ids: Vec<Uuid> = snaps.iter().map(|s| s.uuid).collect();
    assert_eq!(ids, vec![a, c]);
    assert_eq!(ids, v.search("needle", &opts()));
    assert_eq!(snaps[0].title.as_deref(), Some("Alpha needle"));
    // An empty query gives every entry.
    assert_eq!(v.search_snapshots("", &opts()).len(), v.search("", &opts()).len());
}
