//! Unit tests for `save.rs`.

#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing
)]

use kpz_kdbx::CompositeKey;
use kpz_kdbx::header::Version;
use kpz_kdbx::inner_header::Binary;
use kpz_kdbx::secret::SecretBytes;
use kpz_kdbx::xml::{Element, Value};

use crate::edit::EntryChange;
use crate::edit_tests::new_vault;
use crate::model::Attachment;
use crate::save::{SaveError, VaultSaveOptions};
use crate::time::{Time, TimeEncoding, Timestamp};
use crate::vault::{V3Binary, Vault};

fn attach(name: &str, data: &[u8]) -> EntryChange {
    EntryChange::SetAttachment {
        name: name.to_owned(),
        data: SecretBytes::new(data.to_vec()),
        protected: false,
    }
}

fn now() -> Timestamp {
    Timestamp(63_800_000_100)
}

fn reopen(v: &Vault) -> Vault {
    Vault::from_kdbx(v.to_kdbx4()).unwrap()
}

#[test]
fn new_vault_converts_and_reads_back_the_same() {
    let mut v = new_vault();
    let root = v.root().id();
    let g = v.add_group(&root, "G", now()).unwrap();
    let e = v.add_entry(&g, now()).unwrap();
    v.edit_entry(&e, vec![attach("a", b"bytes")], now()).unwrap();
    let k = v.to_kdbx4();
    assert_eq!(k.header.version, Version { major: 4, minor: 1 });
    assert_eq!(k.inner_header.as_ref().unwrap().binaries.len(), 1);
    let back = Vault::from_kdbx(k).unwrap();
    assert_eq!(back.counts(), v.counts());
    assert!(back.to_document() == v.to_document());
    assert_eq!(back.attachment_data(&e, "a").unwrap().as_bytes(), b"bytes");
}

#[test]
fn meta_header_hash_removed_and_generator_named() {
    let mut v = new_vault();
    let m = v.file.meta.as_mut().unwrap();
    m.header_hash = Some("aGFzaA==".to_owned());
    m.generator = Some("Other App".to_owned());
    let back = reopen(&v);
    assert!(back.meta().header_hash.is_none());
    assert_eq!(back.meta().generator.as_deref(), Some("KeePassZero"));
    // The vault itself is not changed by the conversion.
    assert!(v.meta().header_hash.is_some());
    assert!(v.meta().generator.as_deref() == Some("Other App"));
}

#[test]
fn unreferenced_binaries_added_later_are_dropped_and_references_renumbered() {
    let mut v = new_vault();
    v.file.meta.as_mut().unwrap().history_max_items = Some(0);
    // Two binaries were in the file as read; nothing refers to the first.
    let ih = v.inner_header.as_mut().unwrap();
    for data in [b"orphan".as_slice(), b"original"] {
        ih.binaries.push(Binary {
            flags: 0,
            data: SecretBytes::new(data.to_vec()),
        });
    }
    v.pool_original = 2;
    let root = v.root().id();
    let e = v.add_entry(&root, now()).unwrap();
    v.edit_entry(&e, vec![attach("keep-orig", b"original")], now())
        .unwrap();
    v.edit_entry(&e, vec![attach("gone", b"dropped later")], now())
        .unwrap();
    v.edit_entry(&e, vec![attach("last", b"last added")], now())
        .unwrap();
    v.edit_entry(&e, vec![EntryChange::RemoveAttachment("gone".to_owned())], now())
        .unwrap();
    assert_eq!(v.binary_count(), 4);
    assert_eq!(
        v.entry(&e).unwrap().attachment("last").unwrap().reference(),
        Some("3")
    );

    let back = reopen(&v);
    assert_eq!(
        back.binary_count(),
        3,
        "the original orphan stays, the new one goes"
    );
    let ih = back.inner_header().unwrap();
    assert_eq!(ih.binaries[0].data.as_bytes(), b"orphan");
    assert_eq!(ih.binaries[1].data.as_bytes(), b"original");
    assert_eq!(ih.binaries[2].data.as_bytes(), b"last added");
    let ent = back.entry(&e).unwrap();
    assert_eq!(ent.attachment("last").unwrap().reference(), Some("2"));
    assert_eq!(ent.attachment("keep-orig").unwrap().reference(), Some("1"));
    assert_eq!(
        back.attachment_data(&e, "last").unwrap().as_bytes(),
        b"last added"
    );
    assert_eq!(back.counts().damaged_attachments, 0);
    // The vault keeps its pool until it is saved.
    assert_eq!(v.binary_count(), 4);
}

#[test]
fn binaries_referenced_only_from_history_are_kept() {
    let mut v = new_vault();
    let root = v.root().id();
    let e = v.add_entry(&root, now()).unwrap();
    v.edit_entry(&e, vec![attach("a", b"first")], now()).unwrap();
    let later = Timestamp(now().0 + 60);
    v.edit_entry(&e, vec![EntryChange::RemoveAttachment("a".to_owned())], later)
        .unwrap();
    let back = reopen(&v);
    assert_eq!(back.binary_count(), 1);
    let ent = back.entry(&e).unwrap();
    let old = ent.history().last().unwrap();
    assert_eq!(back.attachment_data_of(old, "a").unwrap().as_bytes(), b"first");
}

#[test]
fn kdbx3_vault_converts_pool_times_and_version() {
    let mut v = new_vault();
    v.header.version = Version { major: 3, minor: 1 };
    v.inner_header = None;
    v.pool_original = 1;
    v.v3_pool = vec![V3Binary {
        id: Some("0".to_owned()),
        data: Some(SecretBytes::new(b"v3 data".to_vec())),
    }];
    v.file.meta.as_mut().unwrap().binaries = Some(Element {
        name: "Binaries".to_owned(),
        ..Element::default()
    });
    let iso = "2024-01-02T03:04:05Z";
    let root = v.root().id();
    let e = v.add_entry(&root, now()).unwrap();
    {
        let ent = v.entry_mut(&e).unwrap();
        let t = ent.times.as_mut().unwrap();
        t.creation_time = Some(Time::parse(iso));
        t.last_access_time = Some(Time::parse("not a time"));
        let mut a = Attachment::new("file", 0);
        a.value_attrs = vec![("Ref".to_owned(), "0".to_owned())];
        a.pool_index = Some(0);
        ent.attachments.push(a);
    }
    v.file.meta.as_mut().unwrap().database_name_changed = Some(Time::parse(iso));
    assert!(v.needs_upgrade());

    let k = v.to_kdbx4();
    assert_eq!(k.header.version, Version { major: 4, minor: 1 });
    assert!(k.header.stream_start_bytes.is_none() && k.header.inner_stream.is_none());
    let back = Vault::from_kdbx(k).unwrap();
    assert!(!back.needs_upgrade());
    assert!(back.meta().binaries.is_none());
    assert_eq!(back.attachment_data(&e, "file").unwrap().as_bytes(), b"v3 data");
    let t = back.entry(&e).unwrap().times.clone().unwrap();
    let c = t.creation_time.unwrap();
    assert_eq!(c.encoding(), TimeEncoding::Binary);
    assert_eq!(c.value(), Timestamp::parse_iso8601(iso));
    let raw = t.last_access_time.unwrap();
    assert_eq!(raw.encoding(), TimeEncoding::Unparsed);
    assert!(raw.raw() == "not a time", "unparsed times stay as read");
    let n = back.meta().database_name_changed.clone().unwrap();
    assert_eq!(n.encoding(), TimeEncoding::Binary);
}

#[test]
fn kdbx3_save_needs_the_upgrade_allowed() {
    let mut v = new_vault();
    assert!(!v.needs_upgrade());
    v.header.version = Version { major: 3, minor: 1 };
    let key = CompositeKey::new().with_password(b"pw");
    assert_eq!(
        v.save(&key, &VaultSaveOptions::default()).unwrap_err(),
        SaveError::UpgradeNotAllowed
    );
}

#[test]
fn verify_saved_rejects_bytes_that_do_not_open() {
    let v = new_vault();
    let key = CompositeKey::new().with_password(b"pw");
    assert!(matches!(
        v.verify_saved(b"not a database", &key),
        Err(SaveError::Kdbx(_))
    ));
}

#[test]
fn unknown_elements_stay_verbatim() {
    let mut v = new_vault();
    let odd = Element {
        name: "FutureThing".to_owned(),
        attrs: vec![("a".to_owned(), "b".to_owned())],
        value: Value::Text("2024-01-02T03:04:05Z".to_owned()),
        children: Vec::new(),
    };
    v.file.root.group.unknown.push(crate::model::Unknown {
        element: odd.clone(),
        after: 0,
    });
    let back = reopen(&v);
    assert!(back.root().unknown.iter().any(|u| u.element == odd));
}
