//! Unit tests for `edit.rs`.

#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing,
    clippy::too_many_lines
)]

use kpz_kdbx::crypto::cipher::Cipher;
use kpz_kdbx::crypto::kdf::{Argon2Kind, Kdf};
use kpz_kdbx::header::Compression;
use kpz_kdbx::secret::{SecretBytes, SecretString};
use kpz_kdbx::variant::{VariantDictionary, VariantValue};
use kpz_kdbx::xml::Value;

use crate::edit::{Deletion, EntryChange, NewDatabase};
use crate::model::Entry;
use crate::time::{Time, Timestamp};
use crate::tree::{EditError, FieldValue};
use crate::uuid::Uuid;
use crate::vault::Vault;

const T0: Timestamp = Timestamp(63_800_000_000);

fn at(n: i64) -> Timestamp {
    Timestamp(T0.0 + n)
}

fn t4(ts: Timestamp) -> Option<Time> {
    Some(Time::kdbx4(ts))
}

pub(crate) fn new_vault() -> Vault {
    Vault::create(
        NewDatabase {
            name: "Test Database".to_owned(),
            cipher: Cipher::ChaCha20,
            kdf: Kdf::new_aes(100).unwrap(),
            compression: Compression::Gzip,
        },
        T0,
    )
    .unwrap()
}

fn plain(s: &str) -> FieldValue {
    FieldValue::Plain(s.into())
}

fn secret(s: &str) -> FieldValue {
    FieldValue::Protected(SecretString::new(s.to_owned()))
}

fn set(name: &str, value: FieldValue) -> EntryChange {
    EntryChange::SetField {
        name: name.to_owned(),
        value,
    }
}

fn attach(name: &str, data: &[u8]) -> EntryChange {
    EntryChange::SetAttachment {
        name: name.to_owned(),
        data: SecretBytes::new(data.to_vec()),
        protected: false,
    }
}

fn entry<'a>(v: &'a Vault, id: &Uuid) -> &'a Entry {
    v.entry(id).unwrap()
}

fn field_eq(v: &Vault, id: &Uuid, name: &str, want: &str) -> bool {
    v.reveal(id, name).is_some_and(|s| s.as_str() == want)
}

/// The whole vault as a document, for "nothing changed" checks.
fn snapshot(v: &Vault) -> kpz_kdbx::xml::Document {
    v.to_document()
}

fn parent_of(v: &Vault, id: &Uuid) -> Uuid {
    v.entries(true)
        .into_iter()
        .find(|i| i.entry.uuid.as_ref() == Some(id))
        .unwrap()
        .group
        .id()
}

fn group_parent_of(v: &Vault, id: &Uuid) -> Uuid {
    v.groups()
        .into_iter()
        .find(|g| g.group.uuid.as_ref() == Some(id))
        .unwrap()
        .parent
        .unwrap()
        .id()
}

// ------------------------------------------------------------------ create

#[test]
fn create_writes_keepass_defaults() {
    let v = new_vault();
    assert_eq!(v.version().major, 4);
    assert_eq!(v.version().minor, 1);
    assert!(v.header().kdf_parameters.is_none());
    let ih = v.inner_header().unwrap();
    assert!(ih.binaries.is_empty());
    assert!(ih.stream_key.is_empty());

    let m = v.meta();
    assert_eq!(m.generator.as_deref(), Some("KeePassZero"));
    assert!(m.database_name.as_deref() == Some("Test Database"));
    assert_eq!(m.database_name_changed, t4(T0));
    assert_eq!(m.database_description.as_deref(), Some(""));
    assert_eq!(m.default_user_name.as_deref(), Some(""));
    assert_eq!(m.default_user_name_changed, t4(T0));
    assert_eq!(m.maintenance_history_days, Some(365));
    assert_eq!(m.color.as_deref(), Some(""));
    assert_eq!(m.master_key_changed, t4(T0));
    assert_eq!(m.master_key_change_rec, Some(-1));
    assert_eq!(m.master_key_change_force, Some(-1));
    let mp = m.memory_protection.as_ref().unwrap();
    assert_eq!(
        (
            mp.protect_title,
            mp.protect_user_name,
            mp.protect_password,
            mp.protect_url,
            mp.protect_notes
        ),
        (Some(false), Some(false), Some(true), Some(false), Some(false))
    );
    assert!(m.custom_icons.as_ref().unwrap().icons.is_empty());
    assert_eq!(m.recycle_bin_enabled, Some(true));
    assert_eq!(m.recycle_bin_uuid, Some(Uuid::NIL));
    assert_eq!(m.recycle_bin_changed, t4(T0));
    assert_eq!(m.entry_templates_group, Some(Uuid::NIL));
    assert_eq!(m.entry_templates_group_changed, t4(T0));
    assert_eq!(m.history_max_items, Some(10));
    assert_eq!(m.history_max_size, Some(6_291_456));
    assert_eq!(m.last_selected_group, Some(Uuid::NIL));
    assert_eq!(m.last_top_visible_group, Some(Uuid::NIL));
    assert_eq!(m.settings_changed, t4(T0));
    assert!(m.header_hash.is_none() && m.binaries.is_none());

    let root = v.root();
    assert!(root.uuid.is_some_and(|u| !u.is_nil()));
    assert!(root.name.as_deref() == Some("Test Database"));
    assert_eq!(root.is_expanded, Some(true));
    assert_eq!(root.enable_auto_type, Some(None));
    assert_eq!(root.enable_searching, Some(None));
    assert_eq!(root.last_top_visible_entry, Some(Uuid::NIL));
    let times = root.times.as_ref().unwrap();
    assert_eq!(times.creation_time, t4(T0));
    assert_eq!(times.last_modification_time, t4(T0));
    assert!(root.entries.is_empty() && root.groups.is_empty());
    assert!(v.file().root.deleted_objects.is_some());
    assert!(v.deleted_objects().is_empty());

    let c = v.counts();
    assert_eq!((c.groups, c.entries, c.binaries), (1, 0, 0));
}

#[test]
fn create_gives_a_new_root_uuid_each_time() {
    assert_ne!(new_vault().root().uuid, new_vault().root().uuid);
}

// ------------------------------------------------------------------ groups and entries

#[test]
fn add_and_rename_group() {
    let mut v = new_vault();
    let root = v.root().id();
    let g = v.add_group(&root, "Email", at(1)).unwrap();
    let sub = v.add_group(&g, "Work", at(2)).unwrap();
    assert_eq!(group_parent_of(&v, &sub), g);
    let grp = v.group(&g).unwrap();
    assert!(grp.name.as_deref() == Some("Email"));
    assert_eq!(grp.times.as_ref().unwrap().creation_time, t4(at(1)));
    assert_eq!(grp.enable_auto_type, Some(None));

    v.rename_group(&g, "Mail", at(5)).unwrap();
    let grp = v.group(&g).unwrap();
    assert!(grp.name.as_deref() == Some("Mail"));
    let times = grp.times.as_ref().unwrap();
    assert_eq!(times.last_modification_time, t4(at(5)));
    assert_eq!(times.creation_time, t4(at(1)));

    assert_eq!(
        v.add_group(&Uuid([7; 16]), "x", at(6)).unwrap_err(),
        EditError::NoSuchGroup
    );
    assert_eq!(
        v.rename_group(&Uuid([7; 16]), "x", at(6)).unwrap_err(),
        EditError::NoSuchGroup
    );
    assert_eq!(v.counts().groups, 3);
}

#[test]
fn add_entry_has_standard_fields_protected_per_meta() {
    let mut v = new_vault();
    let root = v.root().id();
    let id = v.add_entry(&root, at(1)).unwrap();
    let e = entry(&v, &id);
    let names: Vec<&str> = e.fields.iter().map(|f| f.name()).collect();
    assert_eq!(names, ["Title", "UserName", "Password", "URL", "Notes"]);
    for f in &e.fields {
        assert!(f.is_empty());
        assert_eq!(f.is_protected(), f.name() == "Password", "{}", f.name());
    }
    assert_eq!(e.icon_id, Some(0));
    let at_ = e.auto_type.as_ref().unwrap();
    assert_eq!(at_.enabled, Some(true));
    assert_eq!(at_.data_transfer_obfuscation, Some(0));
    assert_eq!(e.times.as_ref().unwrap().creation_time, t4(at(1)));
    assert!(e.history().is_empty());

    // Meta asks to protect the title, and has no flag for the password (default: on).
    let mp = v.file.meta.as_mut().unwrap().memory_protection.as_mut().unwrap();
    mp.protect_title = Some(true);
    mp.protect_password = None;
    let id2 = v.add_entry(&root, at(2)).unwrap();
    let e = entry(&v, &id2);
    assert!(e.field("Title").unwrap().is_protected());
    assert!(e.field("Password").unwrap().is_protected());
    assert!(!e.field("URL").unwrap().is_protected());

    assert_eq!(
        v.add_entry(&Uuid([7; 16]), at(3)).unwrap_err(),
        EditError::NoSuchGroup
    );
}

// ------------------------------------------------------------------ edit_entry

#[test]
fn edit_applies_all_changes_with_one_history_copy() {
    let mut v = new_vault();
    let root = v.root().id();
    let id = v.add_entry(&root, at(1)).unwrap();
    v.edit_entry(
        &id,
        vec![
            set("Title", plain("Bank")),
            set("UserName", plain("me")),
            set("Password", secret("hunter2")),
            set("Custom", plain("one")),
            set("Pin", secret("1234")),
            EntryChange::SetTags(Some("a;b".to_owned())),
            EntryChange::SetExpiry(Some(at(100))),
        ],
        at(10),
    )
    .unwrap();
    let e = entry(&v, &id);
    assert_eq!(e.history().len(), 1);
    assert!(field_eq(&v, &id, "Title", "Bank"));
    assert!(field_eq(&v, &id, "UserName", "me"));
    assert!(field_eq(&v, &id, "Password", "hunter2"));
    assert!(field_eq(&v, &id, "Custom", "one"));
    assert!(e.field("Pin").unwrap().is_protected());
    assert!(!e.field("Custom").unwrap().is_protected());
    assert_eq!(e.tags(), ["a", "b"]);
    assert_eq!(e.expiry().and_then(Time::value), Some(at(100)));
    let times = e.times.as_ref().unwrap();
    assert_eq!(times.last_modification_time, t4(at(10)));
    assert_eq!(times.creation_time, t4(at(1)));
    // The history copy is the entry before the edit, without a history of its own.
    let old = &e.history()[0];
    assert!(old.field("Title").unwrap().is_empty());
    assert!(old.history.is_none());
    assert!(old.field("Custom").is_none());
    assert_eq!(old.times.as_ref().unwrap().last_modification_time, t4(at(1)));

    // Second edit: remove a custom field, clear expiry and tags.
    v.edit_entry(
        &id,
        vec![
            EntryChange::RemoveField("Custom".to_owned()),
            EntryChange::SetExpiry(None),
            EntryChange::SetTags(None),
        ],
        at(20),
    )
    .unwrap();
    let e = entry(&v, &id);
    assert_eq!(e.history().len(), 2);
    assert!(e.field("Custom").is_none());
    assert!(e.expiry().is_none());
    assert!(e.tags.is_none());
    assert!(e.history()[1].field("Custom").is_some());
}

#[test]
fn set_field_keeps_other_value_attributes_and_switches_protection() {
    let mut v = new_vault();
    let root = v.root().id();
    let id = v.add_entry(&root, at(1)).unwrap();
    v.edit_entry(&id, vec![set("Password", plain("visible"))], at(2))
        .unwrap();
    assert!(!entry(&v, &id).field("Password").unwrap().is_protected());
    v.edit_entry(&id, vec![set("Password", secret("hidden"))], at(3))
        .unwrap();
    let f = entry(&v, &id).field("Password").unwrap();
    assert!(f.is_protected());
    assert!(matches!(f.value, Value::Protected(_)));
    assert!(field_eq(&v, &id, "Password", "hidden"));
}

#[test]
fn refused_edits_change_nothing() {
    let mut v = new_vault();
    let root = v.root().id();
    let id = v.add_entry(&root, at(1)).unwrap();
    v.edit_entry(&id, vec![attach("a.txt", b"data")], at(2)).unwrap();
    let before = snapshot(&v);
    let binaries = v.binary_count();

    let cases: Vec<(Vec<EntryChange>, EditError)> = vec![
        (
            vec![
                set("Title", plain("changed")),
                EntryChange::RemoveField("Missing".to_owned()),
            ],
            EditError::NoSuchField,
        ),
        (
            vec![
                set("Title", plain("changed")),
                EntryChange::RemoveField("Password".to_owned()),
            ],
            EditError::StandardField,
        ),
        (
            vec![
                attach("new.bin", b"new data"),
                EntryChange::RemoveAttachment("missing.bin".to_owned()),
            ],
            EditError::NoSuchField,
        ),
        (
            // Removing twice: the second removal finds nothing.
            vec![
                set("X", plain("x")),
                EntryChange::RemoveField("X".to_owned()),
                EntryChange::RemoveField("X".to_owned()),
            ],
            EditError::NoSuchField,
        ),
    ];
    for (changes, err) in cases {
        assert_eq!(v.edit_entry(&id, changes, at(3)).unwrap_err(), err);
        assert!(snapshot(&v) == before, "a refused edit changed the vault");
        assert_eq!(v.binary_count(), binaries);
    }
    assert_eq!(
        v.edit_entry(&Uuid([9; 16]), vec![set("Title", plain("x"))], at(3))
            .unwrap_err(),
        EditError::NoSuchEntry
    );
    assert!(snapshot(&v) == before);

    // A field set earlier in the same edit can be removed in it.
    v.edit_entry(
        &id,
        vec![set("Y", plain("y")), EntryChange::RemoveField("Y".to_owned())],
        at(4),
    )
    .unwrap();
    assert!(entry(&v, &id).field("Y").is_none());
}

#[test]
fn ambiguous_uuid_is_refused() {
    let mut v = new_vault();
    let root = v.root().id();
    let g = v.add_group(&root, "G", at(1)).unwrap();
    let id = v.add_entry(&root, at(1)).unwrap();
    // A second entry with the same UUID, as some files have (kept as read, D4).
    let copy = entry(&v, &id).clone();
    v.file.root.group.groups[0].entries.push(copy);
    let before = snapshot(&v);
    let change = || vec![set("Title", plain("x"))];
    assert_eq!(
        v.edit_entry(&id, change(), at(2)).unwrap_err(),
        EditError::Ambiguous
    );
    assert_eq!(v.move_entry(&id, &g, at(2)).unwrap_err(), EditError::Ambiguous);
    assert_eq!(v.delete_entry(&id, at(2)).unwrap_err(), EditError::Ambiguous);
    assert!(snapshot(&v) == before);

    // An entry sharing a group's UUID makes the group ambiguous too.
    let mut clash = entry(&v, &id).clone();
    clash.uuid = Some(g);
    v.file.root.group.entries.push(clash);
    assert_eq!(v.add_entry(&g, at(3)).unwrap_err(), EditError::Ambiguous);
    assert_eq!(v.rename_group(&g, "x", at(3)).unwrap_err(), EditError::Ambiguous);
}

#[test]
fn history_is_pruned_by_count() {
    let mut v = new_vault();
    v.file.meta.as_mut().unwrap().history_max_items = Some(3);
    let root = v.root().id();
    let id = v.add_entry(&root, at(1)).unwrap();
    for i in 0..6 {
        v.edit_entry(&id, vec![set("Title", plain(&format!("t{i}")))], at(10 + i))
            .unwrap();
    }
    let e = entry(&v, &id);
    assert_eq!(e.history().len(), 3);
    // Oldest dropped first: the remaining copies hold t2, t3, t4.
    let titles: Vec<String> = e
        .history()
        .iter()
        .map(|h| h.plain("Title").unwrap().to_owned())
        .collect();
    assert!(titles == ["t2", "t3", "t4"]);

    // 0 keeps no history; -1 is no limit.
    v.file.meta.as_mut().unwrap().history_max_items = Some(0);
    v.edit_entry(&id, vec![set("Title", plain("z"))], at(30)).unwrap();
    assert!(entry(&v, &id).history().is_empty());
    v.file.meta.as_mut().unwrap().history_max_items = Some(-1);
    for i in 0..15 {
        v.edit_entry(&id, vec![set("Title", plain("y"))], at(40 + i))
            .unwrap();
    }
    assert_eq!(entry(&v, &id).history().len(), 15);
}

#[test]
fn history_is_pruned_by_size_counting_attachments() {
    let mut v = new_vault();
    v.file.meta.as_mut().unwrap().history_max_items = Some(-1);
    v.file.meta.as_mut().unwrap().history_max_size = Some(2_500);
    let root = v.root().id();
    let id = v.add_entry(&root, at(1)).unwrap();
    // Each history copy holds a 1000-byte attachment: at most two fit in 2500 bytes.
    v.edit_entry(&id, vec![attach("big", &[1u8; 1000])], at(2))
        .unwrap();
    for i in 0..4 {
        v.edit_entry(&id, vec![set("Title", plain(&format!("{i}")))], at(3 + i))
            .unwrap();
    }
    let e = entry(&v, &id);
    assert_eq!(e.history().len(), 2);
    let total: u64 = e.history().iter().map(|h| h.approx_size(&v)).sum();
    assert!(total <= 2_500);

    // The default limit (6 MiB) applies when Meta has none.
    v.file.meta.as_mut().unwrap().history_max_size = None;
    v.file.meta.as_mut().unwrap().history_max_items = None;
    v.edit_entry(&id, vec![set("Title", plain("x"))], at(20)).unwrap();
    assert_eq!(entry(&v, &id).history().len(), 3);
}

#[test]
fn attachments_are_deduplicated_replaced_and_removed() {
    let mut v = new_vault();
    let root = v.root().id();
    let a = v.add_entry(&root, at(1)).unwrap();
    let b = v.add_entry(&root, at(1)).unwrap();
    v.edit_entry(&a, vec![attach("x.txt", b"same bytes")], at(2))
        .unwrap();
    v.edit_entry(&b, vec![attach("y.txt", b"same bytes")], at(2))
        .unwrap();
    assert_eq!(v.binary_count(), 1, "identical data is stored once");
    assert_eq!(v.attachment_data(&a, "x.txt").unwrap().as_bytes(), b"same bytes");
    assert_eq!(entry(&v, &b).attachment("y.txt").unwrap().reference(), Some("0"));

    // Replacing keeps the name, points at new data; the old version stays in history.
    v.edit_entry(&a, vec![attach("x.txt", b"other bytes")], at(3))
        .unwrap();
    assert_eq!(v.binary_count(), 2);
    let e = entry(&v, &a);
    assert_eq!(e.attachments.len(), 1);
    assert_eq!(e.attachment("x.txt").unwrap().reference(), Some("1"));
    assert_eq!(v.attachment_data(&a, "x.txt").unwrap().as_bytes(), b"other bytes");
    let old = &e.history()[1];
    assert_eq!(
        v.attachment_data_of(old, "x.txt").unwrap().as_bytes(),
        b"same bytes"
    );

    v.edit_entry(&a, vec![EntryChange::RemoveAttachment("x.txt".to_owned())], at(4))
        .unwrap();
    assert!(entry(&v, &a).attachments.is_empty());
    assert_eq!(v.counts().damaged_attachments, 0);
}

// ------------------------------------------------------------------ moves

#[test]
fn move_entry_records_location_and_previous_parent() {
    let mut v = new_vault();
    let root = v.root().id();
    let g = v.add_group(&root, "G", at(1)).unwrap();
    let id = v.add_entry(&root, at(1)).unwrap();
    v.move_entry(&id, &g, at(5)).unwrap();
    assert_eq!(parent_of(&v, &id), g);
    let e = entry(&v, &id);
    assert_eq!(e.previous_parent_group, Some(root));
    assert_eq!(e.times.as_ref().unwrap().location_changed, t4(at(5)));
    assert!(e.history().is_empty());

    // Already there: nothing changes.
    let before = snapshot(&v);
    v.move_entry(&id, &g, at(9)).unwrap();
    assert!(snapshot(&v) == before);

    assert_eq!(
        v.move_entry(&id, &Uuid([3; 16]), at(9)).unwrap_err(),
        EditError::NoSuchGroup
    );
    assert_eq!(
        v.move_entry(&Uuid([3; 16]), &g, at(9)).unwrap_err(),
        EditError::NoSuchEntry
    );
    assert!(snapshot(&v) == before);
}

#[test]
fn move_group_rules() {
    let mut v = new_vault();
    let root = v.root().id();
    let a = v.add_group(&root, "A", at(1)).unwrap();
    let b = v.add_group(&a, "B", at(1)).unwrap();
    let c = v.add_group(&root, "C", at(1)).unwrap();
    let before = snapshot(&v);
    assert_eq!(
        v.move_group(&a, &b, at(2)).unwrap_err(),
        EditError::IntoOwnSubgroup
    );
    assert_eq!(
        v.move_group(&a, &a, at(2)).unwrap_err(),
        EditError::IntoOwnSubgroup
    );
    assert_eq!(v.move_group(&root, &c, at(2)).unwrap_err(), EditError::RootGroup);
    assert_eq!(
        v.move_group(&a, &Uuid([3; 16]), at(2)).unwrap_err(),
        EditError::NoSuchGroup
    );
    v.move_group(&b, &a, at(2)).unwrap(); // already there
    assert!(snapshot(&v) == before);

    v.move_group(&a, &c, at(3)).unwrap();
    assert_eq!(group_parent_of(&v, &a), c);
    assert_eq!(group_parent_of(&v, &b), a);
    let g = v.group(&a).unwrap();
    assert_eq!(g.previous_parent_group, Some(root));
    assert_eq!(g.times.as_ref().unwrap().location_changed, t4(at(3)));
}

// ------------------------------------------------------------------ deletion

#[test]
fn delete_entry_creates_the_bin_then_removes_for_good() {
    let mut v = new_vault();
    let root = v.root().id();
    let id = v.add_entry(&root, at(1)).unwrap();
    let id2 = v.add_entry(&root, at(1)).unwrap();
    assert!(v.recycle_bin().is_none());

    assert_eq!(v.delete_entry(&id, at(5)).unwrap(), Deletion::MovedToRecycleBin);
    let bin = v.recycle_bin().unwrap();
    let g = v.group(&bin).unwrap();
    assert!(g.name.as_deref() == Some("Recycle Bin"));
    assert_eq!(g.icon_id, Some(43));
    assert_eq!(g.enable_auto_type, Some(Some(false)));
    assert_eq!(g.enable_searching, Some(Some(false)));
    assert_eq!(group_parent_of(&v, &bin), root);
    assert_eq!(v.meta().recycle_bin_changed, t4(at(5)));
    assert_eq!(parent_of(&v, &id), bin);
    assert_eq!(entry(&v, &id).previous_parent_group, Some(root));
    assert!(v.deleted_objects().is_empty());
    assert_eq!(v.counts().entries_in_recycle_bin, 1);

    // The second delete reuses the bin.
    assert_eq!(v.delete_entry(&id2, at(6)).unwrap(), Deletion::MovedToRecycleBin);
    assert_eq!(v.recycle_bin(), Some(bin));
    assert_eq!(v.counts().groups, 2);

    // Deleting from the bin removes for good, with a deleted-object record.
    assert_eq!(v.delete_entry(&id, at(7)).unwrap(), Deletion::Removed);
    assert!(v.entry(&id).is_none());
    let d = v.deleted_objects();
    assert_eq!(d.len(), 1);
    assert_eq!(d[0].uuid, Some(id));
    assert_eq!(d[0].deletion_time, t4(at(7)));
}

#[test]
fn two_devices_make_the_same_first_bin() {
    let mut a = new_vault();
    // The UUID is part of what other devices expect: it must not change between versions.
    a.file.root.group.uuid = Some(Uuid([7; 16]));
    let root = a.root_id();
    let x = a.add_entry(&root, at(1)).unwrap();
    let y = a.add_entry(&root, at(1)).unwrap();
    let mut b = a.clone();
    a.delete_entry(&x, at(2)).unwrap();
    b.delete_entry(&y, at(5)).unwrap();
    let bin = a.recycle_bin().unwrap();
    assert_eq!(bin.to_string(), "1b59e076646f2ff1d7447f82e9ab2f87");
    assert_eq!(b.recycle_bin(), Some(bin));
    a.merge(&b, at(9)).unwrap();
    assert!(a.entries(false).is_empty());
    assert_eq!(a.counts().groups, 2);
    // Another database gets another one.
    let mut other = new_vault();
    let e = other.add_entry(&other.root_id(), at(1)).unwrap();
    other.delete_entry(&e, at(2)).unwrap();
    assert_ne!(other.recycle_bin(), Some(bin));
}

#[test]
fn a_bin_id_that_is_taken_or_was_deleted_gives_way_to_a_random_one() {
    let first_bin = |v: &mut Vault, n| {
        let e = v.add_entry(&v.root_id(), at(n)).unwrap();
        v.delete_entry(&e, at(n)).unwrap();
        v.recycle_bin().unwrap()
    };
    let base = new_vault();
    let derived = first_bin(&mut base.clone(), 1);

    // An entry or a group has it.
    let mut v = base.clone();
    let e = v.add_entry(&v.root_id(), at(1)).unwrap();
    v.entry_mut(&e).unwrap().uuid = Some(derived);
    assert_ne!(first_bin(&mut v, 2), derived);
    assert_eq!(v.uuid_uses(&derived), (0, 1));
    let mut v = base.clone();
    let g = v.add_group(&v.root_id(), "G", at(1)).unwrap();
    v.group_mut(&g).unwrap().uuid = Some(derived);
    assert_ne!(first_bin(&mut v, 2), derived);

    // The root group has no UUID.
    let mut v = base.clone();
    v.file.root.group.uuid = None;
    assert!(!v.new_bin_id().unwrap().is_nil());
    assert_ne!(v.new_bin_id().unwrap(), v.new_bin_id().unwrap());

    // Deleted for good and made again on one side: the other device, which knows the old
    // bin and put something new in it, keeps that deleted.
    let mut a = base.clone();
    let bin = first_bin(&mut a, 1);
    assert_eq!(bin, derived);
    let mut b = a.clone();
    a.delete_group(&bin, at(3)).unwrap();
    let again = first_bin(&mut a, 4);
    assert_ne!(again, derived);
    let e = b.add_entry(&b.root_id(), at(2)).unwrap();
    b.delete_entry(&e, at(2)).unwrap();
    let mut other = b.clone();
    other.merge(&a, at(9)).unwrap();
    a.merge(&b, at(9)).unwrap();
    for v in [&a, &other] {
        assert_eq!(v.recycle_bin(), Some(again));
        assert_eq!(parent_of(v, &e), derived);
        assert!(v.entries(false).is_empty());
    }
}

#[test]
fn delete_with_bin_disabled_removes_for_good() {
    let mut v = new_vault();
    v.file.meta.as_mut().unwrap().recycle_bin_enabled = Some(false);
    let root = v.root().id();
    let id = v.add_entry(&root, at(1)).unwrap();
    assert_eq!(v.delete_entry(&id, at(2)).unwrap(), Deletion::Removed);
    assert_eq!(v.counts().groups, 1, "no bin created");
    assert_eq!(v.deleted_objects().len(), 1);

    // Absent flag counts as enabled.
    v.file.meta.as_mut().unwrap().recycle_bin_enabled = None;
    let id = v.add_entry(&root, at(3)).unwrap();
    assert_eq!(v.delete_entry(&id, at(4)).unwrap(), Deletion::MovedToRecycleBin);
}

#[test]
fn bin_named_in_meta_but_missing_is_created_again() {
    let mut v = new_vault();
    v.file.meta.as_mut().unwrap().recycle_bin_uuid = Some(Uuid([5; 16]));
    let root = v.root().id();
    let id = v.add_entry(&root, at(1)).unwrap();
    assert_eq!(v.delete_entry(&id, at(2)).unwrap(), Deletion::MovedToRecycleBin);
    let bin = v.recycle_bin().unwrap();
    assert_ne!(bin, Uuid([5; 16]));
    assert_eq!(parent_of(&v, &id), bin);
}

#[test]
fn delete_group_moves_then_removes_with_records_for_everything_inside() {
    let mut v = new_vault();
    let root = v.root().id();
    let a = v.add_group(&root, "A", at(1)).unwrap();
    let b = v.add_group(&a, "B", at(1)).unwrap();
    let e1 = v.add_entry(&a, at(1)).unwrap();
    let e2 = v.add_entry(&b, at(1)).unwrap();
    assert_eq!(v.delete_group(&root, at(2)).unwrap_err(), EditError::RootGroup);

    assert_eq!(v.delete_group(&a, at(2)).unwrap(), Deletion::MovedToRecycleBin);
    let bin = v.recycle_bin().unwrap();
    assert_eq!(group_parent_of(&v, &a), bin);
    assert_eq!(v.counts().entries_in_recycle_bin, 2);

    assert_eq!(v.delete_group(&a, at(3)).unwrap(), Deletion::Removed);
    let mut ids: Vec<Uuid> = v.deleted_objects().iter().filter_map(|d| d.uuid).collect();
    ids.sort();
    let mut want = vec![a, b, e1, e2];
    want.sort();
    assert_eq!(ids, want);
    assert!(v.deleted_objects().iter().all(|d| d.deletion_time == t4(at(3))));
    assert_eq!(v.counts().groups, 2);
    assert_eq!(v.counts().entries, 0);
}

#[test]
fn deleting_the_bin_removes_it_and_clears_meta() {
    let mut v = new_vault();
    let root = v.root().id();
    let id = v.add_entry(&root, at(1)).unwrap();
    v.delete_entry(&id, at(2)).unwrap();
    let bin = v.recycle_bin().unwrap();
    assert_eq!(v.delete_group(&bin, at(3)).unwrap(), Deletion::Removed);
    assert_eq!(v.meta().recycle_bin_uuid, Some(Uuid::NIL));
    assert_eq!(v.meta().recycle_bin_changed, t4(at(3)));
    assert!(v.group(&bin).is_none());
    assert_eq!(v.deleted_objects().len(), 2, "the entry and the bin");

    // A group holding the bin is removed for good too, not moved into its own subgroup.
    let a = v.add_group(&root, "A", at(4)).unwrap();
    let x = v.add_entry(&root, at(4)).unwrap();
    v.delete_entry(&x, at(5)).unwrap();
    let bin = v.recycle_bin().unwrap();
    v.move_group(&bin, &a, at(6)).unwrap();
    assert_eq!(v.delete_group(&a, at(7)).unwrap(), Deletion::Removed);
    assert_eq!(v.meta().recycle_bin_uuid, Some(Uuid::NIL));
    assert_eq!(v.counts().groups, 1);
}

#[test]
fn empty_recycle_bin_removes_its_contents() {
    let mut v = new_vault();
    let root = v.root().id();
    v.empty_recycle_bin(at(1)).unwrap(); // no bin: nothing to do
    let g = v.add_group(&root, "G", at(1)).unwrap();
    let inner = v.add_entry(&g, at(1)).unwrap();
    let e = v.add_entry(&root, at(1)).unwrap();
    v.delete_group(&g, at(2)).unwrap();
    v.delete_entry(&e, at(2)).unwrap();
    let bin = v.recycle_bin().unwrap();
    v.empty_recycle_bin(at(3)).unwrap();
    let b = v.group(&bin).unwrap();
    assert!(b.entries.is_empty() && b.groups.is_empty());
    let mut ids: Vec<Uuid> = v.deleted_objects().iter().filter_map(|d| d.uuid).collect();
    ids.sort();
    let mut want = vec![g, inner, e];
    want.sort();
    assert_eq!(ids, want);
    assert_eq!(v.counts().entries, 0);
}

// ------------------------------------------------------------------ settings

fn kdf_dict() -> VariantDictionary {
    VariantDictionary {
        version: 0x0100,
        items: vec![("Unknown".to_owned(), VariantValue::U32(7))],
    }
}

#[test]
fn set_kdf_keeps_parameters_only_for_the_same_kind() {
    let mut v = new_vault();
    v.header.kdf_parameters = Some(kdf_dict());
    v.set_kdf(Kdf::new_aes(200).unwrap(), at(1));
    assert!(
        v.header().kdf_parameters == Some(kdf_dict()),
        "same kind keeps the dictionary"
    );
    assert!(matches!(v.header().kdf, Kdf::Aes { rounds: 200, .. }));
    assert_eq!(v.meta().settings_changed, t4(at(1)));

    v.set_kdf(Kdf::new_argon2id(1 << 20, 2, 1).unwrap(), at(2));
    assert!(
        v.header().kdf_parameters.is_none(),
        "kind changed: dictionary dropped"
    );

    // Argon2id to Argon2d is a change of kind too.
    v.header.kdf_parameters = Some(kdf_dict());
    let mut d = Kdf::new_argon2id(1 << 20, 2, 1).unwrap();
    if let Kdf::Argon2 { kind, .. } = &mut d {
        *kind = Argon2Kind::D;
    }
    v.set_kdf(d, at(3));
    assert!(v.header().kdf_parameters.is_none());
}

#[test]
fn set_cipher_compression_and_credentials() {
    let mut v = new_vault();
    v.set_cipher(Cipher::Aes256Cbc, at(1));
    assert_eq!(v.header().cipher, Cipher::Aes256Cbc);
    v.set_compression(Compression::None, at(2));
    assert_eq!(v.header().compression, Compression::None);
    assert_eq!(v.meta().settings_changed, t4(at(2)));
    v.credentials_changed(at(3));
    assert_eq!(v.meta().master_key_changed, t4(at(3)));
}

#[test]
fn field_value_debug_is_redacted() {
    let s = format!("{:?} {:?}", plain("visible-text"), secret("secret-text"));
    assert!(!s.contains("visible-text") && !s.contains("secret-text"));
    let c = format!(
        "{:?}",
        vec![
            set("Custom-name", plain("visible-text")),
            EntryChange::SetTags(Some("tag-text".to_owned())),
            attach("file-name.txt", b"bytes"),
            EntryChange::RemoveField("Custom-name".to_owned()),
        ]
    );
    for needle in ["visible-text", "tag-text", "file-name", "Custom-name"] {
        assert!(!c.contains(needle));
    }
    let d = format!(
        "{:?}",
        NewDatabase {
            name: "Secret Name".to_owned(),
            cipher: Cipher::ChaCha20,
            kdf: Kdf::new_aes(100).unwrap(),
            compression: Compression::Gzip,
        }
    );
    assert!(!d.contains("Secret Name"));
}

// ---------------------------------------------------------------- review regressions

#[test]
fn a_recycle_bin_naming_the_root_group_is_ignored() {
    let mut v = new_vault();
    let root = v.root_id();
    let e = v.add_entry(&root, at(1)).unwrap();
    v.file.meta.as_mut().unwrap().recycle_bin_uuid = Some(root);
    // Deleting creates a real bin instead of treating the root as one.
    assert_eq!(v.delete_entry(&e, at(2)).unwrap(), Deletion::MovedToRecycleBin);
    let bin = v.meta().recycle_bin_uuid.unwrap();
    assert!(bin != root);
    v.empty_recycle_bin(at(3)).unwrap();
    assert!(v.group(&root).is_some());
}

#[test]
fn duplicate_field_names_are_refused() {
    let mut v = new_vault();
    let root = v.root_id();
    let e = v.add_entry(&root, at(1)).unwrap();
    let dup = v.entry_mut(&e).unwrap();
    let copy = dup.fields.last().cloned().unwrap();
    dup.fields.push(copy.clone());
    let name = copy.name().to_owned();
    for change in [EntryChange::RemoveField(name.clone()), set(&name, plain("x"))] {
        assert_eq!(
            v.edit_entry(&e, vec![change], at(2)),
            Err(EditError::AmbiguousName)
        );
    }
}

#[test]
fn an_empty_edit_changes_nothing() {
    let mut v = new_vault();
    let root = v.root_id();
    let e = v.add_entry(&root, at(1)).unwrap();
    v.edit_entry(&e, vec![], at(2)).unwrap();
    assert!(entry(&v, &e).history().is_empty());
}

#[test]
fn history_limits_drop_the_oldest_by_time() {
    let mut v = new_vault();
    v.file.meta.as_mut().unwrap().history_max_items = Some(2);
    let root = v.root_id();
    let e = v.add_entry(&root, at(1)).unwrap();
    v.edit_entry(&e, vec![set("URL", plain("a"))], at(30)).unwrap();
    v.edit_entry(&e, vec![set("URL", plain("b"))], at(40)).unwrap();
    // Stored out of order: newest first.
    v.entry_mut(&e)
        .unwrap()
        .history
        .as_mut()
        .unwrap()
        .entries
        .reverse();
    v.edit_entry(&e, vec![set("URL", plain("c"))], at(50)).unwrap();
    let times: Vec<Option<Timestamp>> = entry(&v, &e)
        .history()
        .iter()
        .map(|h| {
            h.times
                .as_ref()
                .and_then(|t| t.last_modification_time.as_ref())
                .and_then(Time::value)
        })
        .collect();
    assert!(!times.contains(&Some(at(1))), "the oldest version went first");
    assert_eq!(times.len(), 2);
}

#[test]
fn dedupe_keeps_the_stronger_protection() {
    let mut v = new_vault();
    let root = v.root_id();
    let e = v.add_entry(&root, at(1)).unwrap();
    v.edit_entry(&e, vec![attach("a", b"same")], at(2)).unwrap();
    let change = EntryChange::SetAttachment {
        name: "b".to_owned(),
        data: SecretBytes::new(b"same".to_vec()),
        protected: true,
    };
    v.edit_entry(&e, vec![change], at(3)).unwrap();
    let ih = v.inner_header.as_ref().unwrap();
    assert_eq!(ih.binaries.len(), 1);
    assert!(ih.binaries.iter().all(|b| b.protected()));
}

#[test]
fn edits_in_the_same_second_join_one_version() {
    let mut v = new_vault();
    let root = v.root_id();
    let e = v.add_entry(&root, at(1)).unwrap();
    v.edit_entry(&e, vec![set("Title", plain("a"))], at(1)).unwrap();
    v.edit_entry(&e, vec![set("UserName", plain("b"))], at(1))
        .unwrap();
    assert!(entry(&v, &e).history().is_empty());
    assert!(field_eq(&v, &e, "UserName", "b"));
    v.edit_entry(&e, vec![set("UserName", plain("c"))], at(2))
        .unwrap();
    v.edit_entry(&e, vec![set("URL", plain("d"))], at(2)).unwrap();
    let h = entry(&v, &e).history();
    assert_eq!(h.len(), 1);
    assert_eq!(v.reveal_in(&h[0], "UserName").unwrap().as_str(), "b");
}

#[test]
fn groups_nest_no_deeper_than_a_file_can_hold() {
    use crate::tree::MAX_GROUP_DEPTH;
    let mut v = new_vault();
    let root = v.root_id();
    let mut g = root;
    for _ in 0..MAX_GROUP_DEPTH {
        g = v.add_group(&g, "G", at(1)).unwrap();
    }
    assert_eq!(v.add_group(&g, "G", at(1)), Err(EditError::TooDeep));
    // A two-level group cannot move below depth MAX - 1 either.
    let a = v.add_group(&root, "A", at(1)).unwrap();
    v.add_group(&a, "B", at(1)).unwrap();
    assert_eq!(v.move_group(&a, &g, at(2)), Err(EditError::TooDeep));
    // The deepest vault edits allow saves and reopens.
    let key = kpz_kdbx::CompositeKey::new().with_password(b"x");
    let bytes = v.save(&key, &Default::default()).unwrap();
    assert!(Vault::open(&bytes, &key).is_ok());
}

#[test]
fn should_protect_follows_the_field_the_database_and_the_name() {
    let mut v = new_vault();
    let root = v.root_id();
    let e = v.add_entry(&root, at(1)).unwrap();
    assert!(v.should_protect(&e, "Password"));
    assert!(!v.should_protect(&e, "UserName"));
    assert!(!v.should_protect(&e, "Extra"));
    v.edit_entry(&e, vec![set("Extra", secret("x"))], at(2)).unwrap();
    assert!(v.should_protect(&e, "Extra"));
    assert!(v.should_protect(&e, "otp"));
}

// ---------------------------------------------------------------- sealing (D12)

fn contains(hay: &[u8], needle: &[u8]) -> bool {
    hay.windows(needle.len()).any(|w| w == needle)
}

/// The sealing invariant of [`Vault`], checked over the whole model: every sealed value is
/// under this vault's key, a field's value is sealed exactly when the field is sensitive,
/// and `sentinel` appears neither in plain text nor in any ciphertext.
pub(crate) fn assert_sealed(v: &Vault, sentinel: &str) {
    let doc = v.to_document();
    let mut n = 0;
    doc.root.for_each_value(&mut |value| match value {
        Value::Text(t) => assert!(!t.contains(sentinel), "plaintext sentinel in the model"),
        _ => {
            if let Some(s) = value.sealed() {
                n += 1;
                assert!(s.key().same(&v.key), "sealed under another key");
                assert!(v.seals(s));
                assert!(!contains(s.ciphertext(), sentinel.as_bytes()));
            }
        }
    });
    assert!(n > 0, "nothing sealed");
    fn fields(e: &Entry, key: &kpz_kdbx::secret::SessionKey) {
        for f in &e.fields {
            match f.sealed() {
                Some(s) => {
                    assert!(f.is_sensitive(), "a plain field is sealed");
                    assert!(s.key().same(key));
                }
                None => assert!(!f.is_sensitive() || f.is_empty(), "a sensitive field is plain"),
            }
        }
        e.history().iter().for_each(|h| fields(h, key));
    }
    for item in v.entries(true) {
        fields(item.entry, &v.key);
    }
    assert!(!format!("{v:?}").contains(sentinel));
}

#[test]
fn edits_and_history_keep_secrets_sealed() {
    let mut v = new_vault();
    let root = v.root().id();
    let e = v.add_entry(&root, at(1)).unwrap();
    v.edit_entry(
        &e,
        vec![
            set("Title", plain("title")),
            set("Password", secret("SENTINEL-pw-one")),
            // Named like a secret but given as plain: written unprotected, held sealed.
            set("otp", plain("otpauth://SENTINEL-seed")),
            set("PIN", secret("SENTINEL-pin")),
        ],
        at(10),
    )
    .unwrap();
    v.edit_entry(&e, vec![set("Password", secret("SENTINEL-pw-two"))], at(20))
        .unwrap();
    assert_sealed(&v, "SENTINEL");

    let check = |v: &Vault| {
        assert!(field_eq(v, &e, "Password", "SENTINEL-pw-two"));
        assert!(field_eq(v, &e, "otp", "otpauth://SENTINEL-seed"));
        assert!(field_eq(v, &e, "PIN", "SENTINEL-pin"));
        let cur = entry(v, &e);
        let otp = cur.field("otp").unwrap();
        assert!(!otp.is_protected() && otp.is_sensitive() && otp.plain().is_none());
        assert!(matches!(otp.value, Value::SealedText(_)));
        assert_eq!(otp.len(), "otpauth://SENTINEL-seed".len());
        assert_eq!(cur.plain("Title"), Some("title"));
        // The history copy holds the earlier value, sealed under the same key.
        let old = cur.history().last().unwrap();
        assert_eq!(v.reveal_in(old, "Password").unwrap().as_str(), "SENTINEL-pw-one");
        assert_sealed(v, "SENTINEL");
    };
    check(&v);

    // Saved and read back (a new vault with its own key): same values, still sealed.
    let key = kpz_kdbx::CompositeKey::new().with_password(b"x");
    let bytes = v.save(&key, &crate::save::VaultSaveOptions::default()).unwrap();
    v.verify_saved(&bytes, &key).unwrap();
    let back = Vault::open(&bytes, &key).unwrap();
    assert!(!back.key.same(&v.key));
    check(&back);
    // The unprotected secret stays unprotected in the file.
    let saved = back.entry(&e).unwrap().field("otp").unwrap();
    assert!(!saved.value_attrs.iter().any(|(k, _)| k == "Protected"));

    // A field renamed away from a secret name gets plain again when sealed anew.
    let mut f = entry(&v, &e).field("otp").unwrap().clone();
    f.key = "note".to_owned();
    f.seal(&v.key);
    assert_eq!(f.plain(), Some("otpauth://SENTINEL-seed"));
}

#[test]
fn reveal_after_the_source_vault_is_gone() {
    // A value copied out keeps its key alive; it opens correctly after the vault drops.
    let mut v = new_vault();
    let root = v.root().id();
    let e = v.add_entry(&root, at(1)).unwrap();
    v.edit_entry(&e, vec![set("Password", secret("SENTINEL-x"))], at(2))
        .unwrap();
    let f = entry(&v, &e).field("Password").unwrap().clone();
    drop(v);
    assert_eq!(f.reveal().as_str(), "SENTINEL-x");
}

#[test]
fn a_new_entry_starts_with_the_default_user_name() {
    let mut v = Vault::create(
        NewDatabase {
            name: "T".into(),
            cipher: Cipher::ChaCha20,
            kdf: Kdf::new_aes(10).unwrap(),
            compression: Compression::None,
        },
        at(0),
    )
    .unwrap();
    let root = v.root().id();
    let bare = v.new_entry(&root, at(1)).unwrap();
    assert!(field_eq(&v, &bare, "UserName", ""));
    let mut s = v.database_settings();
    s.default_user_name = "robin".into();
    v.set_database_settings(&s, at(2)).unwrap();
    let id = v.new_entry(&root, at(3)).unwrap();
    assert!(field_eq(&v, &id, "UserName", "robin"));
    assert!(entry(&v, &id).history().is_empty());
    let plain = v.add_entry(&root, at(4)).unwrap();
    assert!(field_eq(&v, &plain, "UserName", ""));
}
