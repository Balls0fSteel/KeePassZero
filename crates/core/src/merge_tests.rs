//! Unit tests for `merge.rs`: vaults built from hand-written documents, one rule per test,
//! then the properties (no-op, idempotence, symmetry, nothing lost).
//!
//! Assertions compare values with `assert!(a == b)` so a failure never prints content.

#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing,
    clippy::too_many_lines
)]

use base64::Engine as _;
use base64::engine::general_purpose::STANDARD as B64;
use kpz_kdbx::crypto::cipher::Cipher;
use kpz_kdbx::crypto::inner_stream::InnerStreamKind;
use kpz_kdbx::crypto::kdf::Kdf;
use kpz_kdbx::header::{Compression, OuterHeader, Version};
use kpz_kdbx::inner_header::{Binary, InnerHeader};
use kpz_kdbx::secret::{SecretBytes, SessionKey};
use kpz_kdbx::xml::{Document, Element, Value};

use crate::merge::MergeReport;
use crate::model::Entry;
use crate::time::Timestamp;
use crate::uuid::Uuid;
use crate::vault::Vault;

// ------------------------------------------------------------------ builders

fn el(name: &str, children: Vec<Element>) -> Element {
    Element {
        name: name.to_owned(),
        attrs: Vec::new(),
        value: Value::None,
        children,
    }
}

fn t(name: &str, text: &str) -> Element {
    Element {
        name: name.to_owned(),
        attrs: Vec::new(),
        value: if text.is_empty() {
            Value::None
        } else {
            Value::Text(text.into())
        },
        children: Vec::new(),
    }
}

fn with_attr(mut e: Element, k: &str, v: &str) -> Element {
    e.attrs.push((k.to_owned(), v.to_owned()));
    e
}

fn uid(n: u8) -> Uuid {
    let mut b = [0u8; 16];
    b[0] = n;
    b[15] = 0x5a;
    Uuid(b)
}

fn u(name: &str, n: u8) -> Element {
    t(name, &uid(n).to_base64())
}

const BASE: i64 = 1_700_000_000;

fn ts(minute: i64) -> Timestamp {
    Timestamp::from_unix(BASE + minute * 60).unwrap()
}

/// A KDBX 4 time `minute` minutes after a fixed base.
fn at(name: &str, minute: i64) -> Element {
    t(name, &ts(minute).to_kdbx4())
}

fn times(modified: i64, moved: i64) -> Element {
    el(
        "Times",
        vec![
            at("CreationTime", 0),
            at("LastModificationTime", modified),
            at("LastAccessTime", modified),
            at("ExpiryTime", 0),
            t("Expires", "False"),
            t("UsageCount", "1"),
            at("LocationChanged", moved),
        ],
    )
}

fn field(key: &str, value: &str) -> Element {
    el("String", vec![t("Key", key), t("Value", value)])
}

fn pfield(key: &str, secret: &str) -> Element {
    el(
        "String",
        vec![
            t("Key", key),
            Element {
                name: "Value".to_owned(),
                attrs: vec![("Protected".to_owned(), "True".to_owned())],
                value: Value::protected(&SessionKey::new().unwrap(), secret),
                children: Vec::new(),
            },
        ],
    )
}

fn binref(name: &str, r: &str) -> Element {
    el(
        "Binary",
        vec![t("Key", name), with_attr(t("Value", ""), "Ref", r)],
    )
}

/// An entry: title, a protected password derived from it, `extra` children, history.
fn entry_full(
    id: u8,
    title: &str,
    modified: i64,
    moved: i64,
    extra: Vec<Element>,
    history: Vec<Element>,
) -> Element {
    let mut c = vec![
        u("UUID", id),
        times(modified, moved),
        field("Title", title),
        pfield("Password", &format!("pw {title}")),
    ];
    c.extend(extra);
    if !history.is_empty() {
        c.push(el("History", history));
    }
    el("Entry", c)
}

fn entry(id: u8, title: &str, modified: i64) -> Element {
    entry_full(id, title, modified, 0, Vec::new(), Vec::new())
}

fn group(id: u8, name: &str, modified: i64, moved: i64, children: Vec<Element>) -> Element {
    let mut c = vec![u("UUID", id), t("Name", name), times(modified, moved)];
    c.extend(children);
    el("Group", c)
}

const ROOT: u8 = 1;

fn document(root_children: Vec<Element>, deleted: &[(u8, i64)], meta: Vec<Element>) -> Document {
    let mut root = vec![u("UUID", ROOT), t("Name", "Root"), times(0, 0)];
    root.extend(root_children);
    let mut r = vec![el("Group", root)];
    if !deleted.is_empty() {
        r.push(el(
            "DeletedObjects",
            deleted
                .iter()
                .map(|&(id, m)| el("DeletedObject", vec![u("UUID", id), at("DeletionTime", m)]))
                .collect(),
        ));
    }
    Document {
        root: el("KeePassFile", vec![el("Meta", meta), el("Root", r)]),
    }
}

fn header(major: u16, minor: u16) -> OuterHeader {
    OuterHeader {
        version: Version { major, minor },
        cipher: Cipher::ChaCha20,
        compression: Compression::Gzip,
        master_seed: vec![0; 32],
        iv: vec![0; 12],
        kdf: Kdf::Aes {
            seed: [0; 32],
            rounds: 1,
        },
        kdf_parameters: None,
        public_custom_data: None,
        stream_start_bytes: None,
        inner_stream: None,
        unknown: Vec::new(),
        header_len: 0,
    }
}

fn vault_with(doc: Document, binaries: &[&[u8]]) -> Vault {
    let inner = InnerHeader {
        stream: InnerStreamKind::ChaCha20,
        stream_key: SecretBytes::new(vec![1; 64]),
        binaries: binaries
            .iter()
            .map(|b| Binary {
                flags: 0,
                data: SecretBytes::new(b.to_vec()),
            })
            .collect(),
        unknown: Vec::new(),
    };
    Vault::from_parts(header(4, 1), Some(inner), doc).unwrap()
}

fn vault(root_children: Vec<Element>) -> Vault {
    vault_with(document(root_children, &[], Vec::new()), &[])
}

fn merge(a: &mut Vault, b: &Vault) -> MergeReport {
    a.merge(b, ts(10_000)).unwrap()
}

// ------------------------------------------------------------------ recycle bins

/// A vault that names `bin` as its recycle bin since minute `since`.
fn binned(bin: u8, since: i64, children: Vec<Element>, deleted: &[(u8, i64)]) -> Vault {
    let meta = vec![u("RecycleBinUUID", bin), at("RecycleBinChanged", since)];
    vault_with(document(children, deleted, meta), &[])
}

fn switch_bin_off(v: &mut Vault) {
    v.meta_mut().recycle_bin_enabled = Some(false);
}

fn group_moved(v: &Vault, id: u8) -> Option<Timestamp> {
    crate::merge::loc(v.group(&uid(id)).expect("group present").times.as_ref())
}

/// Both directions, then each result into the other: the same tree and the same bin, and
/// nothing left to do. Returns `a` with `b` merged into it.
fn merged_both_ways(a: &Vault, b: &Vault) -> Vault {
    let (mut x, mut y) = (a.clone(), b.clone());
    merge(&mut x, b);
    merge(&mut y, a);
    for v in [&x, &y] {
        assert!(entry_state(v) == entry_state(&x) && group_state(v) == group_state(&x));
        assert!(v.meta().recycle_bin_uuid == x.meta().recycle_bin_uuid);
        assert!(v.meta().recycle_bin_enabled == x.meta().recycle_bin_enabled);
        for g in x.groups() {
            let moved = |v: &Vault| crate::merge::loc(v.group(&g.group.id()).unwrap().times.as_ref());
            assert_eq!(moved(v), moved(&x));
        }
    }
    for (v, from) in [(&x, b), (&y, a), (&x, &y), (&y, &x)] {
        let (mut v, before) = (v.clone(), v.to_document());
        let r = merge(&mut v, from);
        assert!(!r.changed(), "{r:?}");
        assert!(v.to_document() == before);
    }
    x
}

/// The merge is refused in both directions and changes nothing.
fn refused_both_ways(a: &Vault, b: &Vault, why: &crate::EditError) {
    for (ours, theirs) in [(a, b), (b, a)] {
        let mut v = ours.clone();
        assert_eq!(v.merge(theirs, ts(10_000)).unwrap_err(), *why);
        assert!(v.to_document() == ours.to_document());
    }
}

#[test]
fn the_older_of_two_bins_goes_into_the_later_one() {
    let a = binned(7, 3, vec![group(7, "Bin", 3, 3, vec![entry(21, "a", 1)])], &[]);
    let b = binned(8, 5, vec![group(8, "Bin", 5, 5, vec![entry(22, "b", 1)])], &[]);
    let v = merged_both_ways(&a, &b);
    assert_eq!(v.recycle_bin(), Some(uid(8)));
    assert_eq!(group_parent(&v, 8), uid(ROOT));
    assert_eq!(group_parent(&v, 7), uid(8));
    assert_eq!((entry_parent(&v, 21), entry_parent(&v, 22)), (uid(7), uid(8)));
    // The time of the move comes from the files.
    assert_eq!(group_moved(&v, 7), Some(ts(5)));
    assert_eq!(v.group(&uid(7)).unwrap().previous_parent_group, Some(uid(ROOT)));

    // Everything that asks sees the inner bin as deleted, and emptying takes it along.
    assert!(v.entries(false).is_empty());
    assert_eq!(v.counts().entries_in_recycle_bin, 2);
    let inner = v
        .group_snapshots()
        .into_iter()
        .find(|g| g.uuid == uid(7))
        .unwrap();
    assert!(inner.in_recycle_bin && !inner.is_recycle_bin);
    let all = crate::SearchOptions::default();
    assert!(v.search("a", &all).is_empty());
    let mut v = v;
    v.empty_recycle_bin(ts(20)).unwrap();
    assert!(!has_group(&v, 7) && !has_entry(&v, 21) && !has_entry(&v, 22));
    // Also on the devices that still have the two bins.
    for old in [&a, &b] {
        let v = merged_both_ways(&v, old);
        assert_eq!(v.recycle_bin(), Some(uid(8)));
        assert!(!has_group(&v, 7) && v.entries(true).is_empty());
    }
}

#[test]
fn two_bins_of_the_same_second_or_without_a_time_go_by_uuid() {
    let side = |bin, id| {
        binned(
            bin,
            5,
            vec![group(bin, "Bin", 5, 5, vec![entry(id, "x", 1)])],
            &[],
        )
    };
    let v = merged_both_ways(&side(7, 21), &side(8, 22));
    assert_eq!(v.recycle_bin(), Some(uid(7)));
    assert_eq!(group_parent(&v, 8), uid(7));

    let untimed = |bin, id| {
        let mut v = side(bin, id);
        v.meta_mut().recycle_bin_changed = None;
        v
    };
    let v = merged_both_ways(&untimed(7, 21), &untimed(8, 22));
    assert_eq!(v.recycle_bin(), Some(uid(7)));
    assert_eq!(group_moved(&v, 8), Some(ts(5)));
}

#[test]
fn an_entry_deleted_into_both_bins_ends_in_the_same_one() {
    let side = |bin, since, moved| {
        let e = entry_full(20, "x", 1, moved, vec![], vec![]);
        binned(bin, since, vec![group(bin, "Bin", since, since, vec![e])], &[])
    };
    let v = merged_both_ways(&side(7, 3, 6), &side(8, 5, 5));
    assert_eq!(entry_parent(&v, 20), uid(7));
    let v = merged_both_ways(&side(7, 5, 5), &side(8, 5, 5));
    assert_eq!(entry_parent(&v, 20), uid(7));
    // Deleted here and moved there in the same second: deleted.
    let live = binned(
        8,
        3,
        vec![
            group(8, "Bin", 3, 3, vec![]),
            group(2, "G", 0, 0, vec![entry_full(20, "x", 1, 6, vec![], vec![])]),
        ],
        &[],
    );
    let v = merged_both_ways(&side(7, 5, 6), &live);
    assert_eq!(entry_parent(&v, 20), uid(7));
}

#[test]
fn a_restored_entry_stays_restored_with_two_bins() {
    let restored = entry_full(20, "x", 1, 9, vec![], vec![]);
    let a = binned(7, 3, vec![restored, group(7, "Bin", 3, 3, vec![])], &[]);
    let gone = entry_full(20, "x", 1, 6, vec![], vec![]);
    let b = binned(8, 5, vec![group(8, "Bin", 5, 5, vec![gone])], &[]);
    let v = merged_both_ways(&a, &b);
    assert_eq!(entry_parent(&v, 20), uid(ROOT));
    assert_eq!(group_parent(&v, 7), uid(8));
}

#[test]
fn bins_already_inside_each_other_change_places() {
    // `a` has 7 inside 8. The other copy still uses 7 and changed that setting later.
    let nested = group(7, "Bin", 3, 5, vec![entry(21, "a", 1)]);
    let a = binned(
        8,
        5,
        vec![group(8, "Bin", 5, 5, vec![entry(22, "b", 1), nested])],
        &[],
    );
    let b = binned(7, 9, vec![group(7, "Bin", 3, 3, vec![entry(23, "c", 1)])], &[]);
    let v = merged_both_ways(&a, &b);
    assert_eq!(v.recycle_bin(), Some(uid(7)));
    assert_eq!(group_parent(&v, 7), uid(ROOT));
    assert_eq!(group_parent(&v, 8), uid(7));
    assert!(v.entries(false).is_empty() && v.counts().entries == 3);

    // An older setting there: nothing moves here.
    let b = binned(7, 4, vec![group(7, "Bin", 3, 3, vec![entry(23, "c", 1)])], &[]);
    let v = merged_both_ways(&a, &b);
    assert_eq!(v.recycle_bin(), Some(uid(8)));
    assert_eq!(entry_parent(&v, 23), uid(7));
    assert!(v.entries(false).is_empty());
}

#[test]
fn a_bin_that_is_an_ordinary_group_elsewhere() {
    let bin = |since, children| binned(8, since, vec![group(8, "Trash", 0, 0, children)], &[]);
    let ordinary = |children| {
        let bin = group(7, "Bin", 3, 3, vec![entry(21, "a", 1)]);
        binned(7, 3, vec![bin, group(8, "Trash", 0, 0, children)], &[])
    };
    // Everything in it is deleted on the side that uses it as the bin, whichever wins.
    for since in [2, 5] {
        let v = merged_both_ways(
            &ordinary(vec![entry(22, "b", 1)]),
            &bin(since, vec![entry(22, "b", 1), entry(23, "c", 1)]),
        );
        assert_eq!(v.recycle_bin(), Some(uid(if since == 2 { 7 } else { 8 })));
        assert!(v.entries(false).is_empty() && v.counts().entries == 3);
        // An entry added there in the meantime would be deleted by the merge.
        refused_both_ways(
            &ordinary(vec![entry(22, "b", 1), entry(24, "new", 4)]),
            &bin(since, vec![entry(22, "b", 1)]),
            &crate::EditError::ConflictingRecycleBins,
        );
        // Also inside a group.
        refused_both_ways(
            &ordinary(vec![group(9, "Sub", 4, 4, vec![])]),
            &bin(since, vec![entry(22, "b", 1)]),
            &crate::EditError::ConflictingRecycleBins,
        );
    }
    // Known there and moved out later, or deleted for good: no objection.
    let out = binned(
        8,
        5,
        vec![
            entry_full(24, "moved", 1, 6, vec![], vec![]),
            group(8, "Trash", 0, 0, vec![]),
        ],
        &[(25, 6)],
    );
    let v = merged_both_ways(&ordinary(vec![entry(24, "moved", 1), entry(25, "gone", 1)]), &out);
    assert_eq!(entry_parent(&v, 24), uid(ROOT));
    assert!(!has_entry(&v, 25));
}

#[test]
fn bins_without_a_clear_identity_are_refused() {
    let a = binned(7, 3, vec![group(7, "Bin", 3, 3, vec![entry(21, "a", 1)])], &[]);
    // The UUID names two groups, or an entry on the other side.
    let twice = vec![group(8, "Bin", 5, 5, vec![]), group(8, "Bin", 5, 5, vec![])];
    let refused = crate::EditError::ConflictingRecycleBins;
    refused_both_ways(&a, &binned(8, 5, twice, &[]), &refused);
    let entry_seven = vec![entry(7, "seven", 1), group(8, "Bin", 5, 5, vec![])];
    refused_both_ways(&a, &binned(8, 5, entry_seven, &[]), &refused);

    // The bin is the root group of the other file.
    let mut other_root = binned(9, 5, vec![entry(22, "live", 1)], &[]);
    other_root.file.root.group.uuid = Some(uid(7));
    refused_both_ways(&a, &other_root, &refused);

    // A file that names its own root has no bin.
    let own_root = binned(ROOT, 9, vec![entry(22, "live", 1)], &[]);
    let v = merged_both_ways(&own_root, &a);
    assert_eq!(v.recycle_bin(), Some(uid(7)));
    assert_eq!((entry_parent(&v, 21), entry_parent(&v, 22)), (uid(7), uid(ROOT)));
}

#[test]
fn a_bin_that_is_switched_off_joins_the_other() {
    let a = binned(7, 3, vec![group(7, "Bin", 3, 3, vec![entry(21, "a", 1)])], &[]);
    let mut b = binned(8, 5, vec![group(8, "Bin", 5, 5, vec![entry(22, "b", 1)])], &[]);
    switch_bin_off(&mut b);
    // The newer setting is off: as with one bin, but the two are together.
    let v = merged_both_ways(&a, &b);
    assert!(v.recycle_bin().is_none() && v.meta().recycle_bin_uuid == Some(uid(8)));
    assert_eq!(group_parent(&v, 7), uid(8));
    // The older one is off.
    let mut b = binned(8, 2, vec![group(8, "Bin", 2, 2, vec![entry(22, "b", 1)])], &[]);
    switch_bin_off(&mut b);
    let v = merged_both_ways(&a, &b);
    assert_eq!(v.recycle_bin(), Some(uid(7)));
    assert!(v.entries(false).is_empty());
    // The same second: on.
    let mut b = a.clone();
    switch_bin_off(&mut b);
    assert_eq!(merged_both_ways(&a, &b).recycle_bin(), Some(uid(7)));
}

#[test]
fn a_bin_the_other_side_never_had_or_deleted_stays_the_bin() {
    let a = binned(7, 3, vec![group(7, "Bin", 3, 3, vec![entry(21, "a", 1)])], &[]);
    let none = |since, deleted: &[(u8, i64)]| {
        let mut v = binned(9, since, vec![], deleted);
        v.meta_mut().recycle_bin_uuid = Some(Uuid::NIL);
        v
    };
    // Never had one, and a newer or equal time of its own.
    for since in [3, 9] {
        let v = merged_both_ways(&a, &none(since, &[]));
        assert_eq!(v.recycle_bin(), Some(uid(7)));
        assert!(v.entries(false).is_empty());
    }
    // Deleted it for good, without knowing what else was in it.
    let v = merged_both_ways(&a, &none(9, &[(7, 9)]));
    assert_eq!(v.recycle_bin(), Some(uid(7)));
    assert!(v.entries(false).is_empty() && has_entry(&v, 21));
    // Knowing everything: it is gone, and Meta names none.
    let v = merged_both_ways(&a, &none(9, &[(7, 9), (21, 9)]));
    assert!(!has_group(&v, 7) && !has_entry(&v, 21));
    assert_eq!(v.meta().recycle_bin_uuid, Some(Uuid::NIL));
    // And made a new one: the old bin goes in with what is left of it.
    let anew = binned(8, 10, vec![group(8, "Bin", 10, 10, vec![])], &[(7, 9)]);
    let v = merged_both_ways(&a, &anew);
    assert_eq!((group_parent(&v, 7), entry_parent(&v, 21)), (uid(8), uid(7)));
    // The later bin is the one that is gone.
    let old = binned(8, 5, vec![group(8, "Bin", 5, 5, vec![entry(22, "b", 1)])], &[]);
    let knows = binned(
        7,
        3,
        vec![group(7, "Bin", 3, 3, vec![entry(21, "a", 1)])],
        &[(8, 9), (22, 9)],
    );
    let v = merged_both_ways(&knows, &old);
    assert_eq!(v.recycle_bin(), Some(uid(7)));
    assert!(!has_group(&v, 8) && v.entries(false).is_empty());
}

#[test]
fn a_deleted_entry_without_a_place_goes_to_the_bin() {
    // Group 2 is ambiguous there, so the entry has no parent here. It was in the bin.
    let twin = || group(2, "dup", 1, 1, vec![]);
    let bin = group(
        8,
        "Bin",
        5,
        5,
        vec![group(2, "dup", 1, 1, vec![entry(20, "x", 1)]), twin()],
    );
    let mut v = vault(vec![]);
    let r = merge(&mut v, &binned(8, 5, vec![bin], &[]));
    assert_eq!(r.skipped_ambiguous, 1);
    assert_eq!(entry_parent(&v, 20), uid(8));
}

#[test]
fn two_bins_too_deep_to_nest_are_refused_without_a_change() {
    let deep = |levels: usize| {
        let bin = (1..levels).fold(None, |inner: Option<Element>, n| {
            let id = u8::try_from(n).unwrap() + 100;
            Some(group(id, "deep", 1, 1, inner.into_iter().collect()))
        });
        group(7, "Bin", 3, 3, bin.into_iter().collect())
    };
    let b = binned(8, 5, vec![group(8, "Bin", 5, 5, vec![entry(22, "b", 1)])], &[]);
    let limit = crate::MAX_GROUP_DEPTH;
    let a = binned(7, 3, vec![deep(limit)], &[]);
    refused_both_ways(&a, &b, &crate::EditError::TooDeep);
    let v = merged_both_ways(&binned(7, 3, vec![deep(limit - 1)], &[]), &b);
    let key = kpz_kdbx::CompositeKey::new().with_password(b"x");
    let bytes = v.save(&key, &crate::VaultSaveOptions::default()).unwrap();
    assert!(Vault::open(&bytes, &key).is_ok());
}

#[test]
fn two_bins_merge_in_a_kdbx3_file_too() {
    fn iso(e: &mut Element) {
        if let Value::Text(text) = &e.value
            && let Some(time) = Timestamp::parse_kdbx4(text.as_str())
        {
            e.value = Value::Text(time.to_rfc3339().as_str().into());
        }
        e.children.iter_mut().for_each(iso);
    }
    let old = |v: &Vault| {
        let mut doc = v.to_document();
        iso(&mut doc.root);
        Vault::from_parts(header(3, 1), None, doc).unwrap()
    };
    let a = binned(7, 3, vec![group(7, "Bin", 3, 3, vec![entry(21, "a", 1)])], &[]);
    let b = binned(8, 5, vec![group(8, "Bin", 5, 5, vec![entry(22, "b", 1)])], &[]);
    let (a3, b3) = (old(&a), old(&b));
    assert_eq!(group_moved(&a3, 7), Some(ts(3)));
    for (mut v, from) in [(a3.clone(), &b3), (b3.clone(), &a), (a3, &b)] {
        merge(&mut v, from);
        assert_eq!(v.recycle_bin(), Some(uid(8)));
        assert_eq!(group_parent(&v, 7), uid(8));
        assert_eq!(group_moved(&v, 7), Some(ts(5)));
        assert!(!merge(&mut v, from).changed());
        let saved = Vault::from_kdbx(v.to_kdbx4()).unwrap();
        assert_eq!(group_moved(&saved, 7), Some(ts(5)));
        assert!(saved.entries(false).is_empty());
    }
}

#[test]
fn opaque_attachment_in_history_blocks_pool_changes_only() {
    let opaque = el("Binary", vec![with_attr(t("Value", ""), "Ref", "0")]);
    let old = entry_full(20, "old", 1, 0, vec![opaque], vec![]);
    let doc = document(
        vec![entry_full(20, "current", 2, 0, vec![], vec![old])],
        &[],
        vec![],
    );
    let incoming = vault_with(doc.clone(), &[b"attachment"]);
    assert!(incoming.check_savable(false).is_ok());
    let mut ours = vault(vec![]);
    assert_eq!(
        ours.merge(&incoming, ts(10)).unwrap_err(),
        crate::EditError::CannotConvertPool
    );
    assert!(ours.entry(&uid(20)).is_none());
    let legacy = Vault::from_parts(header(3, 1), None, doc).unwrap();
    assert!(matches!(
        legacy.check_savable(true),
        Err(crate::SaveError::CannotConvertPool)
    ));
}

#[test]
fn incoming_only_extensions_block_loss_before_merge() {
    let base = document(vec![entry(20, "current", 1)], &[(30, 2)], vec![]);
    for location in 0..4 {
        let mut incoming = base.clone();
        let extension = t("PluginData", "keep");
        let root = &mut incoming.root.children[1];
        match location {
            0 => incoming.root.children[0].children.push(extension),
            1 => root.children[1].children.push(extension),
            2 => root.children[1].children[0].children.push(extension),
            _ => root.children[0]
                .children
                .last_mut()
                .unwrap()
                .children
                .push(el("History", vec![extension])),
        }
        let mut ours = vault_with(base.clone(), &[]);
        let theirs = vault_with(incoming, &[]);
        assert_eq!(
            ours.merge(&theirs, ts(10)).unwrap_err(),
            crate::EditError::UnmergeableExtensions
        );
        assert!(!merge(&mut theirs.clone(), &theirs).changed());
    }
}

// ------------------------------------------------------------------ inspection

fn current(v: &Vault, id: u8) -> &Entry {
    v.entry(&uid(id)).expect("entry present")
}

fn has_entry(v: &Vault, id: u8) -> bool {
    v.entry(&uid(id)).is_some()
}

fn has_group(v: &Vault, id: u8) -> bool {
    v.group(&uid(id)).is_some()
}

fn title(e: &Entry) -> String {
    e.plain("Title").unwrap_or_default().to_owned()
}

fn history_titles(e: &Entry) -> Vec<String> {
    e.history().iter().map(title).collect()
}

fn history_times(e: &Entry) -> Vec<Option<Timestamp>> {
    e.history()
        .iter()
        .map(|h| {
            h.times
                .as_ref()
                .and_then(|t| t.last_modification_time.as_ref())
                .and_then(crate::time::Time::value)
        })
        .collect()
}

fn entry_parent(v: &Vault, id: u8) -> Uuid {
    v.entries(true)
        .into_iter()
        .find(|i| i.entry.uuid == Some(uid(id)))
        .map(|i| i.group.id())
        .expect("entry present")
}

fn group_parent(v: &Vault, id: u8) -> Uuid {
    v.groups()
        .into_iter()
        .find(|g| g.group.uuid == Some(uid(id)))
        .and_then(|g| g.parent.map(crate::model::Group::id))
        .expect("group present")
}

fn group_name(v: &Vault, id: u8) -> String {
    v.group(&uid(id)).expect("group present").name().to_owned()
}

/// One entry version without the parts merges may legitimately differ in (access time,
/// usage count, location, pool references), with its attachment bytes.
type VersionKey = (Element, Vec<Option<Vec<u8>>>);

fn version_key(v: &Vault, e: &Entry) -> VersionKey {
    let mut c = e.clone();
    c.history = None;
    c.previous_parent_group = None;
    if let Some(tm) = c.times.as_mut() {
        tm.last_access_time = None;
        tm.usage_count = None;
        tm.location_changed = None;
    }
    for a in &mut c.attachments {
        a.value_attrs.retain(|(k, _)| k != "Ref");
    }
    let data = e
        .attachments
        .iter()
        .map(|a| v.binary_data(a).map(|d| d.as_bytes().to_vec()))
        .collect();
    (c.to_element(), data)
}

type EntryState = (Uuid, Uuid, VersionKey, Vec<VersionKey>);

/// Current entries with their parent, content and history, sorted by UUID.
fn entry_state(v: &Vault) -> Vec<EntryState> {
    let mut out: Vec<EntryState> = v
        .entries(true)
        .iter()
        .map(|i| {
            (
                i.entry.id(),
                i.group.id(),
                version_key(v, i.entry),
                i.entry.history().iter().map(|h| version_key(v, h)).collect(),
            )
        })
        .collect();
    out.sort_by_key(|x| x.0);
    out
}

/// Groups with their parent and own properties (no children, no location), sorted.
fn group_state(v: &Vault) -> Vec<(Uuid, Uuid, Element)> {
    let mut out: Vec<(Uuid, Uuid, Element)> = v
        .groups()
        .iter()
        .map(|g| {
            let mut c = g.group.clone();
            c.entries.clear();
            c.groups.clear();
            c.previous_parent_group = None;
            if let Some(tm) = c.times.as_mut() {
                tm.location_changed = None;
            }
            (
                c.id(),
                g.parent.map_or(Uuid::NIL, crate::model::Group::id),
                c.to_element(),
            )
        })
        .collect();
    out.sort_by_key(|x| x.0);
    out
}

/// Every version (current and history) of every entry.
fn all_versions(v: &Vault) -> Vec<(Uuid, VersionKey)> {
    let mut out = Vec::new();
    for i in v.entries(true) {
        out.push((i.entry.id(), version_key(v, i.entry)));
        for h in i.entry.history() {
            out.push((i.entry.id(), version_key(v, h)));
        }
    }
    out
}

// ------------------------------------------------------------------ a richer pair

/// Two copies of one database after independent changes on two devices.
fn pair() -> (Vault, Vault) {
    let meta = |name_changed: i64, name: &str| {
        vec![
            t("DatabaseName", name),
            at("DatabaseNameChanged", name_changed),
            t("HistoryMaxItems", "-1"),
            t("HistoryMaxSize", "-1"),
        ]
    };
    let ours = document(
        vec![
            group(
                2,
                "Work",
                10,
                0,
                vec![
                    entry_full(
                        20,
                        "mail ours",
                        30,
                        0,
                        vec![binref("a.txt", "0")],
                        vec![entry(20, "mail v1", 5)],
                    ),
                    entry(21, "vpn", 12),
                ],
            ),
            group(
                3,
                "Home",
                10,
                0,
                vec![entry(30, "router", 10), entry(31, "only ours", 40)],
            ),
            group(4, "Old", 10, 0, vec![entry(40, "stale", 10)]),
            entry(50, "moved by them", 10),
        ],
        &[(90, 50)],
        meta(5, "ours name"),
    );
    let theirs = document(
        vec![
            group(
                2,
                "Work renamed",
                25,
                0,
                vec![
                    entry_full(
                        20,
                        "mail theirs",
                        20,
                        0,
                        vec![binref("b.txt", "1")],
                        vec![entry(20, "mail v1", 5)],
                    ),
                    entry(21, "vpn new", 35),
                    entry_full(50, "moved by them", 10, 33, Vec::new(), Vec::new()),
                ],
            ),
            group(
                3,
                "Home",
                10,
                0,
                vec![entry(30, "router", 10), entry(32, "only theirs", 45)],
            ),
            group(
                5,
                "New group",
                26,
                26,
                vec![group(6, "New sub", 27, 27, vec![entry(60, "deep", 27)])],
            ),
        ],
        &[(4, 60), (40, 60), (91, 70)],
        meta(8, "theirs name"),
    );
    (
        vault_with(ours, &[b"ours attachment"]),
        vault_with(theirs, &[b"shared", b"theirs attachment"]),
    )
}

// ------------------------------------------------------------------ properties

#[test]
fn merging_an_identical_copy_changes_nothing() {
    let (mut a, _) = pair();
    let (copy, _) = pair();
    let before = a.to_document();
    let r = merge(&mut a, &copy);
    assert!(!r.changed(), "report: {r:?}");
    assert!(a.to_document() == before);
}

#[test]
fn merging_an_identical_v3_copy_keeps_the_v3_pool() {
    let build = || {
        let bins = el(
            "Binaries",
            vec![with_attr(t("Binary", &B64.encode(b"v3 data")), "ID", "0")],
        );
        let mut doc = document(
            vec![entry_full(20, "e", 1, 0, vec![binref("x.bin", "0")], Vec::new())],
            &[],
            Vec::new(),
        );
        doc.root.children[0].children.push(bins);
        Vault::from_parts(header(3, 1), None, doc).unwrap()
    };
    let mut a = build();
    let before = a.to_document();
    let r = merge(&mut a, &build());
    assert!(!r.changed());
    assert!(a.inner_header().is_none());
    assert!(a.to_document() == before);
}

#[test]
fn merging_twice_changes_nothing_the_second_time() {
    let (mut a, b) = pair();
    let first = merge(&mut a, &b);
    assert!(first.changed());
    let after_first = a.to_document();
    let second = merge(&mut a, &b);
    assert!(!second.changed(), "second report: {second:?}");
    assert!(a.to_document() == after_first);
}

#[test]
fn merge_is_symmetric_in_content() {
    let (mut a, b) = pair();
    let (a2, mut b2) = pair();
    merge(&mut a, &b);
    merge(&mut b2, &a2);
    assert!(entry_state(&a) == entry_state(&b2));
    assert!(group_state(&a).len() == group_state(&b2).len());
    // Group properties: equal except the root, which keeps each side's own (identical here).
    assert!(group_state(&a) == group_state(&b2));
}

#[test]
fn no_version_is_lost() {
    let (mut a, b) = pair();
    let (a_orig, _) = pair();
    let mut expected = all_versions(&a_orig);
    expected.extend(all_versions(&b));
    merge(&mut a, &b);
    let got = all_versions(&a);
    // Entry 40 and group 4 were deleted in `b` after their last change: honoured.
    for (id, key) in expected {
        if id == uid(40) {
            continue;
        }
        assert!(
            got.iter().any(|(gid, gk)| *gid == id && *gk == key),
            "a version of {id:?} is missing"
        );
    }
}

#[test]
fn rich_pair_report() {
    let (mut a, b) = pair();
    let r = merge(&mut a, &b);
    // 32 and 60 added; 21 updated (20 is newer here); 50 moved; 40 and group 4 deleted.
    assert_eq!(r.entries_added, 2);
    assert_eq!(r.entries_updated, 1);
    assert_eq!(r.entries_moved, 1);
    assert_eq!(r.entries_deleted, 1);
    assert_eq!(r.groups_added, 2);
    assert_eq!(r.groups_updated, 1);
    assert_eq!(r.groups_deleted, 1);
    assert_eq!(r.deleted_records, 3);
    assert!(r.meta_updated);
    assert_eq!(r.skipped_ambiguous, 0);
    assert!(group_name(&a, 2) == "Work renamed");
    assert!(group_parent(&a, 6) == uid(5));
    assert!(entry_parent(&a, 60) == uid(6));
    assert!(has_entry(&a, 31));
    assert!(!has_group(&a, 4));
    assert!(a.meta().database_name.as_deref() == Some("theirs name"));
}

// ------------------------------------------------------------------ entries in both

#[test]
fn newer_theirs_wins_and_ours_goes_to_history() {
    let mut a = vault_with(
        document(
            vec![entry_full(
                20,
                "old",
                10,
                0,
                vec![
                    binref("keep.bin", "0"),
                    t("Tags", "a"),
                    el(
                        "CustomData",
                        vec![el("Item", vec![t("Key", "k"), t("Value", "ours")])],
                    ),
                ],
                Vec::new(),
            )],
            &[],
            Vec::new(),
        ),
        &[b"our bytes"],
    );
    let b = vault_with(
        document(
            vec![entry_full(
                20,
                "new",
                20,
                0,
                vec![
                    field("Extra", "added field"),
                    binref("theirs.bin", "1"),
                    t("Tags", "b;c"),
                    t("IconID", "12"),
                    t("ForegroundColor", "#FF0000"),
                    el(
                        "CustomData",
                        vec![el("Item", vec![t("Key", "k"), t("Value", "theirs")])],
                    ),
                    with_attr(t("FutureEntryThing", "x"), "v", "1"),
                ],
                Vec::new(),
            )],
            &[],
            Vec::new(),
        ),
        &[b"unused", b"their bytes"],
    );
    let r = merge(&mut a, &b);
    assert_eq!(r.entries_updated, 1);
    assert_eq!(r.history_added, 1);
    let e = current(&a, 20);
    assert!(title(e) == "new");
    assert!(e.plain("Extra") == Some("added field"));
    assert!(e.tags() == vec!["b", "c"]);
    assert_eq!(e.icon_id, Some(12));
    assert!(e.custom_data.as_ref().and_then(|c| c.get("k")) == Some("theirs"));
    assert!(e.unknown.len() == 1);
    assert!(
        a.attachment_data(&uid(20), "theirs.bin")
            .map(SecretBytes::as_bytes)
            == Some(&b"their bytes"[..])
    );
    assert!(a.attachment_data(&uid(20), "keep.bin").is_none());
    assert!(history_titles(e) == vec!["old".to_owned()]);
    let old = &e.history()[0];
    assert!(a.attachment_data_of(old, "keep.bin").map(SecretBytes::as_bytes) == Some(&b"our bytes"[..]));
}

#[test]
fn newer_ours_stays_and_theirs_goes_to_history() {
    let mut a = vault(vec![entry(20, "ours", 30)]);
    let b = vault(vec![entry(20, "theirs", 20)]);
    let r = merge(&mut a, &b);
    assert_eq!(r.entries_updated, 0);
    assert_eq!(r.history_added, 1);
    let e = current(&a, 20);
    assert!(title(e) == "ours");
    assert!(history_titles(e) == vec!["theirs".to_owned()]);
}

#[test]
fn equal_times_keep_ours_and_a_different_theirs_in_history() {
    let mut a = vault(vec![entry(20, "ours", 30)]);
    let b = vault(vec![entry(20, "theirs", 30)]);
    let r = merge(&mut a, &b);
    assert_eq!(r.history_added, 1);
    let e = current(&a, 20);
    assert!(title(e) == "ours");
    assert!(history_titles(e) == vec!["theirs".to_owned()]);

    // Same time, same content (only access data differs): nothing to do.
    let mut a = vault(vec![entry(20, "same", 30)]);
    let mut doc = document(vec![entry(20, "same", 30)], &[], Vec::new());
    let times = &mut doc.root.children[1].children[0].children[3].children[1];
    assert!(times.name == "Times");
    times.children[2] = at("LastAccessTime", 99);
    times.children[5] = t("UsageCount", "42");
    let b = vault_with(doc, &[]);
    assert!(!merge(&mut a, &b).changed());
}

#[test]
fn missing_modification_time_counts_as_oldest() {
    let mut a = vault(vec![el("Entry", vec![u("UUID", 20), field("Title", "no time")])]);
    let b = vault(vec![entry(20, "timed", 1)]);
    merge(&mut a, &b);
    let e = current(&a, 20);
    assert!(title(e) == "timed");
    assert!(history_titles(e) == vec!["no time".to_owned()]);
}

#[test]
fn histories_are_united_ordered_and_deduplicated() {
    let mut a = vault(vec![entry_full(
        20,
        "cur ours",
        50,
        0,
        Vec::new(),
        vec![entry(20, "v10", 10), entry(20, "v30 ours", 30)],
    )]);
    let b = vault(vec![entry_full(
        20,
        "cur theirs",
        40,
        0,
        Vec::new(),
        vec![
            entry(20, "v10", 10),        // same version: kept once
            entry(20, "v30 theirs", 30), // same time, other content: both kept
            entry(20, "v20", 20),
        ],
    )]);
    let r = merge(&mut a, &b);
    assert_eq!(r.history_added, 3);
    let e = current(&a, 20);
    assert!(title(e) == "cur ours");
    let titles = history_titles(e);
    assert!(titles == vec!["v10", "v20", "v30 ours", "v30 theirs", "cur theirs"]);
    let times = history_times(e);
    assert!(times.windows(2).all(|w| w[0] <= w[1]));
}

#[test]
fn history_limits_apply_after_the_union() {
    let meta = vec![t("HistoryMaxItems", "2")];
    let mut a = vault_with(
        document(
            vec![entry_full(
                20,
                "cur",
                50,
                0,
                Vec::new(),
                vec![entry(20, "v40", 40)],
            )],
            &[],
            meta,
        ),
        &[],
    );
    let b = vault(vec![entry_full(
        20,
        "cur",
        50,
        0,
        Vec::new(),
        vec![entry(20, "v10", 10), entry(20, "v20", 20), entry(20, "v45", 45)],
    )]);
    let r = merge(&mut a, &b);
    let e = current(&a, 20);
    assert!(history_titles(e) == vec!["v40", "v45"]);
    assert_eq!(r.history_added, 1);
    // The pruned versions come back on the next merge and are pruned again: no change.
    assert!(!merge(&mut a, &b).changed());
}

// ------------------------------------------------------------------ location

#[test]
fn newer_location_moves_the_entry_and_records_the_old_parent() {
    let mut a = vault(vec![
        group(
            2,
            "A",
            1,
            0,
            vec![entry_full(20, "e", 5, 5, Vec::new(), Vec::new())],
        ),
        group(3, "B", 1, 0, Vec::new()),
    ]);
    let b = vault(vec![
        group(2, "A", 1, 0, Vec::new()),
        group(
            3,
            "B",
            1,
            0,
            vec![entry_full(20, "e", 5, 9, Vec::new(), Vec::new())],
        ),
    ]);
    let r = merge(&mut a, &b);
    assert_eq!(r.entries_moved, 1);
    assert!(entry_parent(&a, 20) == uid(3));
    let e = current(&a, 20);
    assert!(e.previous_parent_group == Some(uid(2)));
    assert!(
        e.times
            .as_ref()
            .unwrap()
            .location_changed
            .as_ref()
            .unwrap()
            .value()
            == Some(ts(9))
    );
}

#[test]
fn older_location_does_not_move() {
    let mut a = vault(vec![
        group(
            2,
            "A",
            1,
            0,
            vec![entry_full(20, "e", 5, 9, Vec::new(), Vec::new())],
        ),
        group(3, "B", 1, 0, Vec::new()),
    ]);
    let b = vault(vec![
        group(2, "A", 1, 0, Vec::new()),
        group(
            3,
            "B",
            1,
            0,
            vec![entry_full(20, "e", 5, 5, Vec::new(), Vec::new())],
        ),
    ]);
    let r = merge(&mut a, &b);
    assert!(!r.changed());
    assert!(entry_parent(&a, 20) == uid(2));
}

#[test]
fn newer_location_into_a_group_deleted_here_brings_the_group_back() {
    // They moved an entry that we still have into a group that we deleted. The other
    // direction keeps the group for it (rule 4), so this one does too: otherwise the two
    // devices would never agree on where the entry is.
    let a = vault_with(
        document(
            vec![group(
                2,
                "A",
                1,
                0,
                vec![entry_full(20, "e", 5, 5, Vec::new(), Vec::new())],
            )],
            &[(3, 50)],
            Vec::new(),
        ),
        &[],
    );
    let b = vault(vec![
        group(2, "A", 1, 0, Vec::new()),
        group(
            3,
            "B",
            1,
            0,
            vec![entry_full(20, "e", 5, 9, Vec::new(), Vec::new())],
        ),
    ]);
    let v = merged_both_ways(&a, &b);
    assert!(entry_parent(&v, 20) == uid(3));

    // An older move does not: the group stays deleted.
    let b = vault(vec![
        group(2, "A", 1, 0, Vec::new()),
        group(
            3,
            "B",
            1,
            0,
            vec![entry_full(20, "e", 5, 4, Vec::new(), Vec::new())],
        ),
    ]);
    let v = merged_both_ways(&a, &b);
    assert!(!has_group(&v, 3) && entry_parent(&v, 20) == uid(2));
}

#[test]
fn groups_move_by_newer_location_and_never_into_themselves() {
    let mut a = vault(vec![
        group(2, "A", 1, 0, vec![group(4, "G", 1, 1, Vec::new())]),
        group(3, "B", 1, 0, Vec::new()),
    ]);
    let b = vault(vec![
        group(2, "A", 1, 0, Vec::new()),
        group(3, "B", 1, 0, vec![group(4, "G", 1, 7, Vec::new())]),
    ]);
    let r = merge(&mut a, &b);
    assert_eq!(r.groups_moved, 1);
    assert!(group_parent(&a, 4) == uid(3));
    assert!(a.group(&uid(4)).unwrap().previous_parent_group == Some(uid(2)));

    // Here B lies in A; there A was moved into B later: moving A into B would make a
    // cycle unless B moves out first. Theirs lists B (parent root) before A, so B moves
    // to the root first, then A into B.
    let mut a = vault(vec![group(2, "A", 1, 1, vec![group(3, "B", 1, 1, Vec::new())])]);
    let b = vault(vec![group(3, "B", 1, 8, vec![group(2, "A", 1, 8, Vec::new())])]);
    merge(&mut a, &b);
    assert!(group_parent(&a, 3) == uid(ROOT));
    assert!(group_parent(&a, 2) == uid(3));

    // A target inside the moving group is refused.
    let mut a = vault(vec![group(2, "A", 1, 5, vec![group(3, "B", 1, 9, Vec::new())])]);
    let b = vault(vec![group(3, "B", 1, 1, vec![group(2, "A", 1, 8, Vec::new())])]);
    // Theirs: B has the older location (stays in A); A's newer move into B would be a cycle.
    merge(&mut a, &b);
    assert!(group_parent(&a, 2) == uid(ROOT));
    assert!(group_parent(&a, 3) == uid(2));
}

// ------------------------------------------------------------------ groups in both

#[test]
fn group_properties_follow_the_newer_side() {
    let props = |name: &str, m: i64, notes: &str, icon: &str| {
        vec![group(
            2,
            name,
            m,
            0,
            vec![
                t("Notes", notes),
                t("IconID", icon),
                t("Tags", notes),
                el(
                    "CustomData",
                    vec![el("Item", vec![t("Key", "k"), t("Value", notes)])],
                ),
            ],
        )]
    };
    let mut a = vault(props("ours", 5, "ours notes", "1"));
    let b = vault(props("theirs", 9, "theirs notes", "2"));
    let r = merge(&mut a, &b);
    assert_eq!(r.groups_updated, 1);
    let g = a.group(&uid(2)).unwrap();
    assert!(g.name() == "theirs" && g.notes.as_deref() == Some("theirs notes"));
    assert_eq!(g.icon_id, Some(2));
    assert!(g.custom_data.as_ref().and_then(|c| c.get("k")) == Some("theirs notes"));

    let mut a = vault(props("ours", 9, "ours notes", "1"));
    let b = vault(props("theirs", 5, "theirs notes", "2"));
    assert!(!merge(&mut a, &b).changed());
    assert!(group_name(&a, 2) == "ours");
}

// ------------------------------------------------------------------ only in other

#[test]
fn objects_only_in_theirs_are_added_with_their_subtree() {
    let mut a = vault(Vec::new());
    let b = vault_with(
        document(
            vec![group(
                2,
                "New",
                1,
                1,
                vec![
                    entry_full(
                        20,
                        "with file",
                        1,
                        1,
                        vec![binref("f", "0")],
                        vec![entry(20, "old", 0)],
                    ),
                    group(3, "Sub", 1, 1, vec![entry(30, "deep", 1)]),
                ],
            )],
            &[],
            Vec::new(),
        ),
        &[b"file bytes"],
    );
    let r = merge(&mut a, &b);
    assert_eq!((r.groups_added, r.entries_added), (2, 2));
    assert!(group_parent(&a, 3) == uid(2));
    assert!(entry_parent(&a, 30) == uid(3));
    assert!(a.attachment_data(&uid(20), "f").map(SecretBytes::as_bytes) == Some(&b"file bytes"[..]));
    assert!(history_titles(current(&a, 20)) == vec!["old".to_owned()]);
}

#[test]
fn objects_deleted_here_are_not_brought_back() {
    let mut a = vault_with(
        document(Vec::new(), &[(20, 5), (21, 5), (2, 5), (30, 5)], Vec::new()),
        &[],
    );
    let b = vault(vec![
        entry(20, "deleted here later", 3),
        entry(21, "changed after deletion", 8),
        group(2, "deleted group", 1, 1, vec![entry(30, "inside", 2)]),
    ]);
    let r = merge(&mut a, &b);
    assert!(!has_entry(&a, 20));
    assert!(has_entry(&a, 21));
    assert!(!has_group(&a, 2) && !has_entry(&a, 30));
    assert_eq!(r.entries_added, 1);

    // A deleted group with something changed inside after the deletion comes back whole.
    let mut a = vault_with(document(Vec::new(), &[(2, 5)], Vec::new()), &[]);
    let b = vault(vec![group(2, "G", 1, 1, vec![entry(30, "edited later", 9)])]);
    merge(&mut a, &b);
    assert!(has_group(&a, 2) && entry_parent(&a, 30) == uid(2));
}

#[test]
fn entries_whose_parent_is_missing_go_to_our_root() {
    // Their group 2 is ambiguous (two groups share the UUID): skipped, so the new entry in
    // it has no parent here.
    let mut a = vault(Vec::new());
    let b = vault(vec![
        group(2, "dup one", 1, 1, vec![entry(20, "new", 1)]),
        group(2, "dup two", 1, 1, Vec::new()),
    ]);
    let r = merge(&mut a, &b);
    assert_eq!(r.skipped_ambiguous, 1);
    assert!(!has_group(&a, 2));
    assert!(entry_parent(&a, 20) == uid(ROOT));
}

// ------------------------------------------------------------------ only here

#[test]
fn objects_deleted_there_after_our_last_change_go() {
    let mut a = vault(vec![
        entry(20, "deleted there", 3),
        entry(21, "changed after their deletion", 8),
        entry(22, "never seen there", 8),
        group(
            2,
            "deleted group",
            1,
            1,
            vec![entry(23, "inside", 2), group(3, "sub", 1, 1, Vec::new())],
        ),
        group(4, "kept: changed inside", 1, 1, vec![entry(24, "new inside", 9)]),
    ]);
    let b = vault_with(
        document(
            Vec::new(),
            &[(20, 5), (21, 5), (2, 5), (23, 5), (3, 5), (4, 5)],
            Vec::new(),
        ),
        &[],
    );
    let r = merge(&mut a, &b);
    assert!(!has_entry(&a, 20));
    assert!(has_entry(&a, 21) && has_entry(&a, 22));
    assert!(!has_group(&a, 2) && !has_group(&a, 3) && !has_entry(&a, 23));
    assert!(has_group(&a, 4) && has_entry(&a, 24));
    assert_eq!(r.entries_deleted, 2);
    assert_eq!(r.groups_deleted, 2);
    // Their records are kept.
    let recorded: Vec<Uuid> = a.deleted_objects().iter().filter_map(|d| d.uuid).collect();
    for id in [20, 21, 2, 4] {
        assert!(recorded.contains(&uid(id)));
    }
}

#[test]
fn a_group_deleted_there_stays_when_something_inside_still_exists_there() {
    // They moved the entry out before deleting the group, but our move is newer.
    let mut a = vault(vec![group(
        2,
        "G",
        1,
        1,
        vec![entry_full(20, "e", 1, 4, Vec::new(), Vec::new())],
    )]);
    let b = vault_with(
        document(
            vec![entry_full(20, "e", 1, 3, Vec::new(), Vec::new())],
            &[(2, 5)],
            Vec::new(),
        ),
        &[],
    );
    merge(&mut a, &b);
    assert!(has_group(&a, 2) && entry_parent(&a, 20) == uid(2));
}

// ------------------------------------------------------------------ records and meta

#[test]
fn deleted_objects_are_a_union_with_the_latest_time() {
    let mut a = vault_with(document(Vec::new(), &[(80, 5), (81, 9)], Vec::new()), &[]);
    let b = vault_with(
        document(Vec::new(), &[(80, 7), (81, 2), (82, 1)], Vec::new()),
        &[],
    );
    let r = merge(&mut a, &b);
    assert_eq!(r.deleted_records, 2);
    let time_of = |id: u8| {
        let v: Vec<_> = a
            .deleted_objects()
            .iter()
            .filter(|d| d.uuid == Some(uid(id)))
            .map(|d| d.deletion_time.as_ref().unwrap().value())
            .collect();
        v
    };
    assert!(time_of(80) == vec![Some(ts(7))]);
    assert!(time_of(81) == vec![Some(ts(9))]);
    assert!(time_of(82) == vec![Some(ts(1))]);
}

#[test]
fn meta_fields_follow_their_change_times_and_icons_and_data_unite() {
    let icon = |id: u8, data: &[u8], m: i64| {
        el(
            "Icon",
            vec![
                u("UUID", id),
                t("Data", &B64.encode(data)),
                at("LastModificationTime", m),
            ],
        )
    };
    let item = |k: &str, v: &str, m: i64| {
        el(
            "Item",
            vec![t("Key", k), t("Value", v), at("LastModificationTime", m)],
        )
    };
    let ours_meta = vec![
        t("DatabaseName", "ours"),
        at("DatabaseNameChanged", 5),
        t("DatabaseDescription", "ours desc"),
        at("DatabaseDescriptionChanged", 9),
        t("DefaultUserName", "ours user"),
        at("DefaultUserNameChanged", 1),
        t("Color", "#111111"),
        el(
            "CustomIcons",
            vec![icon(70, b"ours 70", 5), icon(71, b"ours 71", 9)],
        ),
        t("RecycleBinEnabled", "True"),
        u("RecycleBinUUID", 9),
        at("RecycleBinChanged", 1),
        el("CustomData", vec![item("a", "ours a", 5), item("b", "ours b", 9)]),
    ];
    let theirs_meta = vec![
        t("DatabaseName", "theirs"),
        at("DatabaseNameChanged", 7),
        t("DatabaseDescription", "theirs desc"),
        at("DatabaseDescriptionChanged", 3),
        t("DefaultUserName", "theirs user"),
        at("DefaultUserNameChanged", 2),
        t("Color", "#222222"),
        el(
            "CustomIcons",
            vec![
                icon(70, b"theirs 70", 8),
                icon(71, b"theirs 71", 3),
                icon(72, b"theirs 72", 1),
            ],
        ),
        t("RecycleBinEnabled", "False"),
        u("RecycleBinUUID", 8),
        at("RecycleBinChanged", 4),
        el(
            "CustomData",
            vec![
                item("a", "theirs a", 8),
                item("b", "theirs b", 3),
                item("c", "theirs c", 1),
            ],
        ),
    ];
    let mut a = vault_with(document(Vec::new(), &[], ours_meta), &[]);
    let b = vault_with(document(Vec::new(), &[], theirs_meta), &[]);
    let r = merge(&mut a, &b);
    assert!(r.meta_updated);
    let m = a.meta();
    assert!(m.database_name.as_deref() == Some("theirs"));
    assert!(m.database_description.as_deref() == Some("ours desc"));
    assert!(m.default_user_name.as_deref() == Some("theirs user"));
    assert!(m.color.as_deref() == Some("#111111"));
    assert!(m.recycle_bin_enabled == Some(false) && m.recycle_bin_uuid == Some(uid(8)));
    let icons = m.custom_icons.as_ref().unwrap();
    let data = |id: u8| icons.get(&uid(id)).and_then(|i| i.data.clone());
    assert!(data(70) == Some(b"theirs 70".to_vec()));
    assert!(data(71) == Some(b"ours 71".to_vec()));
    assert!(data(72) == Some(b"theirs 72".to_vec()));
    let cd = m.custom_data.as_ref().unwrap();
    assert!(
        cd.get("a") == Some("theirs a") && cd.get("b") == Some("ours b") && cd.get("c") == Some("theirs c")
    );
    assert!(!merge(&mut a, &b).changed());
}

// ------------------------------------------------------------------ ambiguity, formats

#[test]
fn ambiguous_uuids_are_left_alone() {
    let mut a = vault(vec![
        entry(20, "dup one", 1),
        entry(20, "dup two", 1),
        entry(21, "plain", 1),
    ]);
    let b = vault(vec![
        entry(20, "newer", 9),
        el("Entry", vec![field("Title", "no uuid")]),
        // 21 is an entry here and a group there.
        group(21, "group there", 9, 9, Vec::new()),
    ]);
    let before = a.to_document();
    let r = merge(&mut a, &b);
    assert_eq!(r.skipped_ambiguous, 3);
    assert!(!r.changed(), "report: {r:?}");
    assert!(a.to_document() == before);
}

#[test]
fn v3_vault_merged_with_v4_moves_the_pool_to_kdbx4_form() {
    let bins = el(
        "Binaries",
        vec![
            with_attr(t("Binary", &B64.encode(b"v3 one")), "ID", "0"),
            with_attr(t("Binary", &B64.encode(b"shared bytes")), "ID", "1"),
        ],
    );
    let mut doc = document(
        vec![entry_full(
            20,
            "v3 entry",
            1,
            0,
            vec![binref("one", "0"), binref("two", "1")],
            Vec::new(),
        )],
        &[],
        Vec::new(),
    );
    doc.root.children[0].children.push(bins);
    let mut a = Vault::from_parts(header(3, 1), None, doc).unwrap();
    let b = vault_with(
        document(
            vec![
                entry_full(
                    20,
                    "v3 entry",
                    1,
                    0,
                    vec![binref("one", "1"), binref("two", "0")],
                    Vec::new(),
                ),
                entry_full(
                    21,
                    "new",
                    2,
                    0,
                    vec![binref("same", "0"), binref("fresh", "2")],
                    Vec::new(),
                ),
            ],
            &[],
            Vec::new(),
        ),
        &[b"shared bytes", b"v3 one", b"brand new"],
    );
    let r = merge(&mut a, &b);
    assert_eq!(r.entries_added, 1);
    assert_eq!(r.entries_updated, 0);
    assert!(a.inner_header().is_some());
    assert!(a.meta().binaries.is_none());
    let data = |id: u8, name: &str| a.attachment_data(&uid(id), name).map(|d| d.as_bytes().to_vec());
    assert!(data(20, "one") == Some(b"v3 one".to_vec()));
    assert!(data(20, "two") == Some(b"shared bytes".to_vec()));
    assert!(data(21, "same") == Some(b"shared bytes".to_vec()));
    assert!(data(21, "fresh") == Some(b"brand new".to_vec()));
    // Identical data is stored once.
    assert_eq!(a.binary_count(), 3);
}

#[test]
fn a_version_written_differently_by_another_app_is_the_same_version() {
    // Black-box: KeePassXC rewrites a history version with fields in another order, an
    // empty password marked protected and an empty DefaultSequence. Same time, same
    // content: one version, not two.
    use crate::edit::EntryChange;
    use crate::tree::FieldValue;
    let mut a = crate::edit_tests::new_vault();
    let root = a.root_id();
    let t = |n: i64| Timestamp(63_800_000_000 + n);
    let e = a.add_entry(&root, t(1)).unwrap();
    let set = |v: &str| EntryChange::SetField {
        name: "UserName".to_owned(),
        value: FieldValue::Plain(v.into()),
    };
    a.entry_mut(&e).unwrap().tags = Some("a;b".to_owned());
    a.edit_entry(&e, vec![set("one")], t(10)).unwrap();
    let mut b = Vault::from_kdbx(a.to_kdbx4()).unwrap();
    let bkey = b.key.clone();
    {
        let old = &mut b.entry_mut(&e).unwrap().history.as_mut().unwrap().entries[0];
        old.fields.reverse();
        old.tags = Some("b , a".to_owned());
        for f in &mut old.fields {
            if f.key == "Password" {
                f.value = Value::protected(&bkey, "");
                f.value_attrs.push(("Protected".to_owned(), "True".to_owned()));
            }
        }
        old.auto_type
            .get_or_insert_with(Default::default)
            .default_sequence = Some(String::new());
    }
    b.edit_entry(&e, vec![set("two")], t(20)).unwrap();
    let r = a.merge(&b, t(30)).unwrap();
    let h = a.entry(&e).unwrap().history();
    assert_eq!(h.len(), 2, "the original once, then our version 'one'");
    assert_eq!(r.history_added, 1);
}

#[test]
fn defaults_another_app_writes_out_make_no_new_version() {
    // Black-box: KeePassXC writes icon 0, auto-type and empty standard fields where the file
    // had none.
    use crate::edit::EntryChange;
    use crate::model::{AutoType, Field};
    use crate::tree::FieldValue;
    let mut a = crate::edit_tests::new_vault();
    let root = a.root_id();
    let t = |n: i64| Timestamp(63_800_000_000 + n);
    let e = a.add_entry(&root, t(1)).unwrap();
    {
        let bare = a.entry_mut(&e).unwrap();
        bare.fields.clear();
        bare.icon_id = None;
        bare.auto_type = None;
    }
    let mut b = Vault::from_kdbx(a.to_kdbx4()).unwrap();
    let bkey = b.key.clone();
    {
        let full = b.entry_mut(&e).unwrap();
        full.icon_id = Some(0);
        full.auto_type = Some(AutoType {
            enabled: Some(true),
            data_transfer_obfuscation: Some(0),
            default_sequence: Some(String::new()),
            ..AutoType::default()
        });
        for key in ["Title", "UserName", "Password", "URL", "Notes"] {
            full.fields
                .push(Field::new(key, FieldValue::Plain("".into()), &bkey));
        }
    }
    let change = EntryChange::SetField {
        name: "UserName".to_owned(),
        value: FieldValue::Plain("new".into()),
    };
    b.edit_entry(&e, vec![change], t(20)).unwrap();
    assert_eq!(a.merge(&b, t(30)).unwrap().history_added, 1);
    // What is no default still counts.
    let mut c = Vault::from_kdbx(a.to_kdbx4()).unwrap();
    c.entry_mut(&e).unwrap().auto_type.as_mut().unwrap().enabled = Some(false);
    assert!(!crate::merge::same_version(
        &a,
        a.entry(&e).unwrap(),
        &c,
        c.entry(&e).unwrap()
    ));
}

// ------------------------------------------------------------------ sealing (D12)

#[test]
fn merge_reseals_values_from_the_other_vault() {
    use crate::edit_tests::{assert_sealed, new_vault};
    use crate::time::Time;
    use crate::{EntryChange, FieldValue};
    let pw = |s: &str| EntryChange::SetField {
        name: "Password".to_owned(),
        value: FieldValue::Protected(kpz_kdbx::secret::SecretString::new(s.to_owned())),
    };
    let t = |n: i64| Timestamp(63_800_000_000 + n);
    let mut a = new_vault();
    let root = a.root().id();
    let e = a.add_entry(&root, t(1)).unwrap();
    a.edit_entry(&e, vec![pw("SENTINEL-ours")], t(10)).unwrap();
    let mut b = Vault::from_kdbx(a.to_kdbx4()).unwrap();
    assert!(!a.key.same(&b.key), "each vault has its own key");
    b.edit_entry(&e, vec![pw("SENTINEL-theirs")], t(20)).unwrap();
    let added = b.add_entry(&root, t(21)).unwrap();
    b.edit_entry(
        &added,
        vec![
            pw("SENTINEL-new"),
            EntryChange::SetField {
                name: "TOTP Seed".to_owned(),
                value: FieldValue::Plain("SENTINEL-seed".into()),
            },
        ],
        t(22),
    )
    .unwrap();
    // An element of another app holding a protected value, in a group.
    let bkey = b.key.clone();
    b.group_mut(&root).unwrap().unknown.push(crate::model::Unknown {
        element: Element {
            name: "Plugin".to_owned(),
            attrs: vec![("Protected".to_owned(), "True".to_owned())],
            value: Value::protected(&bkey, "SENTINEL-plugin"),
            children: Vec::new(),
        },
        after: 0,
    });
    if let Some(t) = b.group_mut(&root).unwrap().times.as_mut() {
        t.last_modification_time = Some(Time::kdbx4(Timestamp(63_800_000_030)));
    }

    a.merge(&b, t(40)).unwrap();
    drop(b);
    drop(bkey);
    assert_sealed(&a, "SENTINEL");
    assert_eq!(a.reveal(&e, "Password").unwrap().as_str(), "SENTINEL-theirs");
    let old = a.entry(&e).unwrap().history();
    assert!(
        old.iter()
            .any(|h| a.reveal_in(h, "Password").unwrap().as_str() == "SENTINEL-ours")
    );
    assert_eq!(a.reveal(&added, "Password").unwrap().as_str(), "SENTINEL-new");
    assert_eq!(a.reveal(&added, "TOTP Seed").unwrap().as_str(), "SENTINEL-seed");
    let plugin = a
        .root()
        .unknown
        .iter()
        .find(|u| u.element.name == "Plugin")
        .unwrap();
    assert!(a.seals(plugin.element.value.sealed().unwrap()));
    assert_eq!(
        plugin.element.value,
        Value::protected(&kpz_kdbx::secret::SessionKey::new().unwrap(), "SENTINEL-plugin")
    );
    // Merging the same again changes nothing and stays sealed.
    let again = Vault::from_kdbx(a.to_kdbx4()).unwrap();
    let r = a.merge(&again, t(50)).unwrap();
    assert!(!r.changed());
    assert_sealed(&a, "SENTINEL");
}
