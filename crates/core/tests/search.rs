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

// ------------------------------------------------------------------ library filters (M4)

#[test]
fn group_filter_with_and_without_subgroups() {
    let mut f = fx();
    let r = root(&f.v);
    let work = f.v.add_group(&r, "Work", now()).unwrap();
    let deep = f.v.add_group(&work, "Deep", now()).unwrap();
    let w = add(&mut f.v, &work, "W", "", "", "", vec![]);
    let d = add(&mut f.v, &deep, "D", "", "", "", vec![]);
    let only = |g: Uuid, sub: bool| SearchOptions {
        group: Some(g),
        include_subgroups: sub,
        ..opts()
    };
    assert_eq!(f.v.search("", &only(work, false)), vec![w]);
    assert_eq!(f.v.search("", &only(work, true)), vec![w, d]);
    assert_eq!(f.v.search("", &only(r, false)), vec![f.a, f.b, f.c]);
    assert_eq!(f.v.search("", &only(r, true)).len(), 5);
    // With a query, and an unknown group.
    assert_eq!(f.v.search("D", &only(work, true)), vec![d]);
    assert_eq!(f.v.search("", &only(Uuid([9; 16]), true)), Vec::<Uuid>::new());

    // Group snapshots count entries below them.
    let snaps = f.v.group_snapshots();
    let work_snap = snaps.iter().find(|g| g.uuid == work).unwrap();
    assert_eq!((work_snap.entry_count, work_snap.total_entry_count), (1, 2));
    assert_eq!(snaps[0].total_entry_count, 5);
}

#[test]
fn recycle_bin_contents_through_the_group_filter() {
    let mut f = fx();
    f.v.delete_entry(&f.b, now()).unwrap();
    let bin = f.v.recycle_bin().unwrap();
    let in_bin = SearchOptions {
        group: Some(bin),
        include_subgroups: true,
        ..opts()
    };
    // Without `include_recycle_bin`: naming the bin is enough.
    assert_eq!(f.v.search("", &in_bin), vec![f.b]);
    let snap = f.v.search_snapshots("", &in_bin);
    assert!(snap[0].in_recycle_bin);
    let bin_group = f.v.group_snapshots().into_iter().find(|g| g.uuid == bin).unwrap();
    assert!(bin_group.is_recycle_bin && bin_group.in_recycle_bin);
}

#[test]
fn otp_passkey_tag_and_expiry_filters() {
    let mut f = fx();
    f.v.edit_entry(
        &f.a,
        vec![secret("otp", "otpauth://totp/x?secret=JBSWY3DPEHPK3PXP")],
        now(),
    )
    .unwrap();
    f.v.edit_entry(
        &f.c,
        vec![
            secret("TimeOtp-Secret-Base32", "JBSWY3DPEHPK3PXP"),
            secret("KPEX_PASSKEY_PRIVATE_KEY_PEM", "pem"),
        ],
        now(),
    )
    .unwrap();
    let otp = SearchOptions {
        has_otp: true,
        ..opts()
    };
    assert_eq!(f.v.search("", &otp), vec![f.a, f.c]);
    let pk = SearchOptions {
        has_passkey: true,
        ..opts()
    };
    assert_eq!(f.v.search("", &pk), vec![f.c]);
    let snaps = f.v.search_snapshots("", &opts());
    assert_eq!(
        snaps
            .iter()
            .map(|s| (s.has_otp, s.has_passkey))
            .collect::<Vec<_>>(),
        vec![(true, false), (false, false), (true, true)]
    );

    let tag = |t: &str| SearchOptions {
        tag: Some(t.to_owned()),
        ..opts()
    };
    assert_eq!(f.v.search("", &tag("WORK")), vec![f.a]);
    assert_eq!(f.v.search("", &tag("wor")), Vec::<Uuid>::new());
    assert_eq!(f.v.search("", &tag("social")), vec![f.b]);

    let past = Timestamp::from_unix(1_700_000_000).unwrap();
    let soon = Timestamp::from_unix(1_800_100_000).unwrap();
    let later = Timestamp::from_unix(1_900_000_000).unwrap();
    f.v.edit_entry(&f.a, vec![EntryChange::SetExpiry(Some(past))], now())
        .unwrap();
    f.v.edit_entry(&f.b, vec![EntryChange::SetExpiry(Some(soon))], now())
        .unwrap();
    f.v.edit_entry(&f.c, vec![EntryChange::SetExpiry(Some(later))], now())
        .unwrap();
    let within = SearchOptions {
        expires_before: Some(Timestamp::from_unix(1_800_000_000 + 7 * 86_400).unwrap()),
        ..opts()
    };
    assert_eq!(f.v.search("", &within), vec![f.a, f.b]);
}

#[test]
fn tag_counts() {
    let mut f = fx();
    f.v.edit_entry(
        &f.c,
        vec![EntryChange::SetTags(Some("work; Finance ;finance".to_owned()))],
        now(),
    )
    .unwrap();
    let tags: Vec<(String, usize)> =
        f.v.tag_counts(false)
            .into_iter()
            .map(|t| (t.name, t.entries))
            .collect();
    assert_eq!(
        tags,
        vec![
            ("finance".to_owned(), 2),
            ("social".to_owned(), 1),
            ("Work".to_owned(), 2)
        ]
    );
    f.v.delete_entry(&f.b, now()).unwrap();
    assert_eq!(f.v.tag_counts(false).len(), 2);
    assert_eq!(f.v.tag_counts(true).len(), 3);
    assert!(!format!("{:?}", f.v.tag_counts(true)).contains("social"));
}

/// A reproducible release workload. No disk fixture, real credentials or timing
/// thresholds. Report each operation separately to avoid measuring setup as search.
#[test]
#[ignore = "large release workload"]
#[expect(clippy::print_stderr, reason = "only synthetic workload counts and timings")]
fn large_vault_round_trip_and_search() {
    use kpz_core::VaultSaveOptions;
    use kpz_kdbx::CompositeKey;
    use std::time::Instant;

    let mut v = vault();
    let group = root(&v);
    let count = 10_000;
    let mut ids = Vec::with_capacity(count);
    for i in 0..count {
        ids.push(add(
            &mut v,
            &group,
            &format!("Account {i:05}"),
            "demo",
            "https://example.org",
            "Synthetic benchmark",
            vec![secret("Password", "synthetic")],
        ));
    }
    let key = CompositeKey::new().with_password(b"synthetic");
    let start = Instant::now();
    let bytes = v.save(&key, &VaultSaveOptions::default()).unwrap();
    let save = start.elapsed();
    let start = Instant::now();
    v.verify_saved(&bytes, &key).unwrap();
    let verify = start.elapsed();
    drop(v);
    let start = Instant::now();
    let reopened = Vault::open(&bytes, &key).unwrap();
    let open = start.elapsed();
    let start = Instant::now();
    let found = reopened.search("09999", &opts());
    let search = start.elapsed();
    assert!(found.len() == 1 && found.last() == ids.last());
    assert!(reopened.search("Account", &opts()) == ids);
    eprintln!("entries={count} save={save:?} verify={verify:?} open={open:?} search={search:?}");
}
