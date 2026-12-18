//! M5 model changes: entry icon and colors, group edits, database settings, custom icons,
//! history versions (list, reveal, restore, delete), duplicating an entry, and the
//! content exchange undo builds on.

#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing
)]

use kpz_core::{
    DatabaseSettings, EditError, EntryChange, FieldValue, GroupChange, MAX_CUSTOM_ICON_BYTES, NewDatabase,
    Timestamp, Uuid, Vault, VaultSaveOptions,
};
use kpz_kdbx::CompositeKey;
use kpz_kdbx::crypto::cipher::Cipher;
use kpz_kdbx::crypto::kdf::Kdf;
use kpz_kdbx::header::Compression;
use kpz_kdbx::secret::SecretString;

const T0: Timestamp = Timestamp(63_800_000_000);
const SECRET: &str = "SENTINEL-SECRET-m5";

fn at(n: i64) -> Timestamp {
    Timestamp(T0.0 + n)
}

fn new_vault() -> Vault {
    Vault::create(
        NewDatabase {
            name: "Test Database".to_owned(),
            cipher: Cipher::ChaCha20,
            kdf: Kdf::new_aes(10).unwrap(),
            compression: Compression::Gzip,
        },
        T0,
    )
    .unwrap()
}

fn key() -> CompositeKey {
    CompositeKey::new().with_password(b"m5")
}

fn reopen(v: &Vault) -> Vault {
    let bytes = v
        .save(
            &key(),
            &VaultSaveOptions {
                allow_upgrade: true,
                ..VaultSaveOptions::default()
            },
        )
        .unwrap();
    v.verify_saved(&bytes, &key()).unwrap();
    Vault::open(&bytes, &key()).unwrap()
}

fn set(name: &str, value: &str) -> EntryChange {
    EntryChange::SetField {
        name: name.to_owned(),
        value: FieldValue::Plain(value.into()),
    }
}

fn set_secret(name: &str, value: &str) -> EntryChange {
    EntryChange::SetField {
        name: name.to_owned(),
        value: FieldValue::Protected(SecretString::new(value.to_owned())),
    }
}

/// A vault with one entry, edited twice (two history versions).
fn with_entry() -> (Vault, Uuid) {
    let mut v = new_vault();
    let root = v.root().id();
    let id = v.add_entry(&root, at(1)).unwrap();
    v.edit_entry(
        &id,
        vec![set("Title", "one"), set_secret("Password", SECRET)],
        at(2),
    )
    .unwrap();
    v.edit_entry(
        &id,
        vec![set("Title", "two"), set_secret("Password", "pw2")],
        at(3),
    )
    .unwrap();
    v.edit_entry(&id, vec![set("Title", "three")], at(4)).unwrap();
    (v, id)
}

/// A tiny valid-looking PNG (signature plus a marker byte).
fn png(marker: u8) -> Vec<u8> {
    let mut d = vec![0x89, b'P', b'N', b'G', 0x0D, 0x0A, 0x1A, 0x0A];
    d.extend_from_slice(&[0, 0, 0, 0, marker]);
    d
}

fn modified(v: &Vault, id: &Uuid) -> Option<Timestamp> {
    v.entry_snapshot(id).unwrap().modified
}

// ------------------------------------------------------------------ entry appearance

#[test]
fn entry_icon_and_colors() {
    let (mut v, id) = with_entry();
    let icon = v.add_custom_icon(png(1), None, at(5)).unwrap();
    let history = v.entry(&id).unwrap().history().len();
    v.edit_entry(
        &id,
        vec![
            EntryChange::SetIcon {
                icon_id: Some(12),
                custom_icon: Some(icon),
            },
            EntryChange::SetColors {
                foreground: Some("#FF0000".into()),
                background: None,
            },
        ],
        at(6),
    )
    .unwrap();
    let s = v.entry_snapshot(&id).unwrap();
    assert_eq!(s.icon_id, Some(12));
    assert_eq!(s.custom_icon, Some(icon));
    assert_eq!(s.foreground_color.as_deref(), Some("#FF0000"));
    assert_eq!(
        s.background_color.as_deref(),
        Some(""),
        "a cleared color stays an empty element"
    );
    assert_eq!(s.modified, Some(at(6)));
    assert_eq!(v.entry(&id).unwrap().history().len(), history + 1);

    // `None` keeps the standard icon and removes the custom one.
    v.edit_entry(
        &id,
        vec![EntryChange::SetIcon {
            icon_id: None,
            custom_icon: None,
        }],
        at(7),
    )
    .unwrap();
    let s = v.entry_snapshot(&id).unwrap();
    assert_eq!((s.icon_id, s.custom_icon), (Some(12), None));

    // Refused: nothing changes.
    for change in [
        EntryChange::SetIcon {
            icon_id: Some(69),
            custom_icon: None,
        },
        EntryChange::SetColors {
            foreground: Some("red".into()),
            background: None,
        },
    ] {
        assert_eq!(
            v.edit_entry(&id, vec![set("Title", "x"), change], at(8)),
            Err(EditError::InvalidValue)
        );
    }
    let missing = Uuid([7; 16]);
    assert_eq!(
        v.edit_entry(
            &id,
            vec![EntryChange::SetIcon {
                icon_id: None,
                custom_icon: Some(missing),
            }],
            at(8)
        ),
        Err(EditError::NoSuchIcon)
    );
    assert_eq!(modified(&v, &id), Some(at(7)));
    assert_eq!(v.entry_snapshot(&id).unwrap().title.as_deref(), Some("three"));

    let r = reopen(&v);
    let s = r.entry_snapshot(&id).unwrap();
    assert_eq!(s.icon_id, Some(12));
    assert_eq!(s.foreground_color.as_deref(), Some("#FF0000"));
}

// ------------------------------------------------------------------ groups

#[test]
fn edit_group_sets_everything_at_once() {
    let mut v = new_vault();
    let root = v.root().id();
    let g = v.add_group(&root, "Old", at(1)).unwrap();
    let icon = v.add_custom_icon(png(2), Some("logo".into()), at(1)).unwrap();
    v.edit_group(
        &g,
        vec![
            GroupChange::SetName("New".into()),
            GroupChange::SetNotes("notes here".into()),
            GroupChange::SetIcon {
                icon_id: Some(3),
                custom_icon: Some(icon),
            },
            GroupChange::SetTags(Some("a;b".into())),
            GroupChange::SetExpiry(Some(at(100))),
        ],
        at(5),
    )
    .unwrap();
    let snap = v.group_snapshots().into_iter().find(|s| s.uuid == g).unwrap();
    assert_eq!(snap.name, "New");
    assert_eq!(snap.notes.as_deref(), Some("notes here"));
    assert_eq!((snap.icon_id, snap.custom_icon), (Some(3), Some(icon)));
    assert_eq!(snap.tags, ["a", "b"]);
    assert_eq!(snap.expires_at, Some(at(100)));
    let t = v.group(&g).unwrap().times.as_ref().unwrap();
    assert_eq!(t.last_modification_time.as_ref().unwrap().value(), Some(at(5)));

    assert_eq!(
        v.edit_group(
            &g,
            vec![
                GroupChange::SetName("Other".into()),
                GroupChange::SetIcon {
                    icon_id: None,
                    custom_icon: Some(Uuid([9; 16])),
                },
            ],
            at(6)
        ),
        Err(EditError::NoSuchIcon)
    );
    assert_eq!(
        v.group(&g).unwrap().name(),
        "New",
        "a refused edit changes nothing"
    );
    assert_eq!(
        v.edit_group(&Uuid([9; 16]), vec![], at(6)),
        Err(EditError::NoSuchGroup)
    );

    let r = reopen(&v);
    let snap = r.group_snapshots().into_iter().find(|s| s.uuid == g).unwrap();
    assert_eq!(snap.notes.as_deref(), Some("notes here"));
}

// ------------------------------------------------------------------ database settings

#[test]
fn database_settings_read_write_and_times() {
    let mut v = new_vault();
    let s = v.database_settings();
    assert_eq!(s.name, "Test Database");
    assert!(s.recycle_bin_enabled);
    assert_eq!((s.history_max_items, s.history_max_size), (10, 6 * 1024 * 1024));
    assert_eq!(s.color, "");

    let changed = DatabaseSettings {
        description: "desc".into(),
        history_max_items: 3,
        color: "#00ff00".into(),
        ..s.clone()
    };
    v.set_database_settings(&changed, at(10)).unwrap();
    let m = v.meta();
    let tv = |t: &Option<kpz_core::Time>| t.as_ref().and_then(kpz_core::Time::value);
    assert_eq!(tv(&m.database_description_changed), Some(at(10)));
    assert_eq!(
        tv(&m.database_name_changed),
        Some(T0),
        "unchanged settings keep their time"
    );
    assert_eq!(tv(&m.default_user_name_changed), Some(T0));
    assert_eq!(tv(&m.recycle_bin_changed), Some(T0));
    assert_eq!(tv(&m.settings_changed), Some(at(10)));
    assert_eq!(v.database_settings(), changed);

    let off = DatabaseSettings {
        recycle_bin_enabled: false,
        name: "Renamed".into(),
        default_user_name: "me".into(),
        ..changed.clone()
    };
    v.set_database_settings(&off, at(11)).unwrap();
    let m = v.meta();
    assert_eq!(tv(&m.recycle_bin_changed), Some(at(11)));
    assert_eq!(tv(&m.database_name_changed), Some(at(11)));
    assert_eq!(tv(&m.default_user_name_changed), Some(at(11)));
    assert_eq!(v.recycle_bin(), None);

    for bad in [
        DatabaseSettings {
            color: "green".into(),
            ..off.clone()
        },
        DatabaseSettings {
            history_max_items: -2,
            ..off.clone()
        },
        DatabaseSettings {
            history_max_size: -5,
            ..off.clone()
        },
    ] {
        assert_eq!(
            v.set_database_settings(&bad, at(12)),
            Err(EditError::InvalidValue)
        );
    }
    assert_eq!(v.database_settings(), off);
    // Unchanged settings write nothing, not even `SettingsChanged`.
    v.set_database_settings(&off, at(13)).unwrap();
    assert_eq!(tv(&v.meta().settings_changed), Some(at(11)));

    assert_eq!(reopen(&v).database_settings(), off);
    assert!(!format!("{off:?}").contains("Renamed"));
}

// ------------------------------------------------------------------ custom icons

#[test]
fn custom_icons_add_list_remove() {
    let (mut v, id) = with_entry();
    assert!(v.custom_icons().is_empty());
    assert_eq!(
        v.add_custom_icon(b"GIF89a".to_vec(), None, at(5)),
        Err(EditError::InvalidValue)
    );
    let mut big = png(0);
    big.resize(MAX_CUSTOM_ICON_BYTES + 1, 0);
    assert_eq!(v.add_custom_icon(big, None, at(5)), Err(EditError::InvalidValue));

    let a = v.add_custom_icon(png(1), Some("a".into()), at(5)).unwrap();
    let b = v.add_custom_icon(png(2), None, at(5)).unwrap();
    assert_eq!(
        v.add_custom_icon(png(1), None, at(6)).unwrap(),
        a,
        "same bytes, same icon"
    );
    let list = v.custom_icons();
    assert_eq!(list.len(), 2);
    assert_eq!(
        (list[0].uuid, list[0].name.as_deref(), list[0].size),
        (a, Some("a"), 13)
    );
    assert_eq!(list[0].modified, Some(at(5)));
    assert_eq!(v.custom_icon_data(&b), Some(png(2).as_slice()));

    let root = v.root().id();
    let g = v.add_group(&root, "G", at(5)).unwrap();
    v.edit_group(
        &g,
        vec![GroupChange::SetIcon {
            icon_id: None,
            custom_icon: Some(a),
        }],
        at(6),
    )
    .unwrap();
    v.edit_entry(
        &id,
        vec![EntryChange::SetIcon {
            icon_id: None,
            custom_icon: Some(a),
        }],
        at(6),
    )
    .unwrap();
    // A history version with the icon too.
    v.edit_entry(&id, vec![set("Title", "four")], at(7)).unwrap();
    let older = v.clone();
    let before = modified(&v, &id);

    v.remove_custom_icon(&a, at(8)).unwrap();
    assert_eq!(v.remove_custom_icon(&a, at(8)), Err(EditError::NoSuchIcon));
    assert_eq!(v.custom_icons().len(), 1);
    assert_eq!(v.entry_snapshot(&id).unwrap().custom_icon, None);
    assert_eq!(modified(&v, &id), before, "a clean-up, not an edit");
    let gs = v.group_snapshots().into_iter().find(|s| s.uuid == g).unwrap();
    assert_eq!(gs.custom_icon, None);
    let hist = v.history_snapshots(&id).unwrap();
    assert_eq!(
        hist.last().unwrap().custom_icon,
        Some(a),
        "history is left as it was"
    );
    assert!(v.deleted_objects().iter().any(|d| d.uuid == Some(a)));

    // A merge with the copy from before the removal does not bring the icon back.
    v.merge(&older, at(9)).unwrap();
    assert!(v.custom_icon_data(&a).is_none());

    let r = reopen(&v);
    assert_eq!(r.custom_icons().len(), 1);
    assert_eq!(r.custom_icon_data(&b), Some(png(2).as_slice()));
}

// ------------------------------------------------------------------ history

#[test]
fn history_list_reveal_restore_delete() {
    let (mut v, id) = with_entry();
    let hist = v.history_snapshots(&id).unwrap();
    // Versions: the empty new entry, "one", "two".
    assert_eq!(hist.len(), 3);
    assert_eq!(hist[1].title.as_deref(), Some("one"));
    assert_eq!(hist[1].modified, Some(at(2)));
    assert!(
        hist[1].field("Password").unwrap().value.is_none(),
        "no secret in a snapshot"
    );
    assert_eq!(hist[1].uuid, id);
    assert!(!format!("{:?}", hist[1]).contains(SECRET));
    assert_eq!(v.reveal_history(&id, 1, "Password").unwrap().as_str(), SECRET);
    assert!(v.reveal_history(&id, 3, "Password").is_none());
    assert!(v.history_snapshots(&Uuid([5; 16])).is_none());

    v.restore_history(&id, 1, at(10)).unwrap();
    let s = v.entry_snapshot(&id).unwrap();
    assert_eq!(s.title.as_deref(), Some("one"));
    assert_eq!(v.reveal(&id, "Password").unwrap().as_str(), SECRET);
    assert_eq!(s.uuid, id);
    assert_eq!(s.modified, Some(at(10)));
    assert_eq!(s.created, Some(at(1)), "creation time kept");
    let hist = v.history_snapshots(&id).unwrap();
    assert_eq!(hist.len(), 4, "the version before the restore went to history");
    assert_eq!(hist[3].title.as_deref(), Some("three"));
    assert!(
        v.entry(&id)
            .unwrap()
            .history()
            .iter()
            .all(|h| h.history.is_none())
    );

    assert_eq!(v.restore_history(&id, 9, at(11)), Err(EditError::NoSuchVersion));
    assert_eq!(v.delete_history(&id, 9), Err(EditError::NoSuchVersion));
    v.delete_history(&id, 0).unwrap();
    let hist = v.history_snapshots(&id).unwrap();
    assert_eq!(hist.len(), 3);
    assert_eq!(hist[0].title.as_deref(), Some("one"));
    assert_eq!(
        modified(&v, &id),
        Some(at(10)),
        "deleting history is not an edit of the entry"
    );

    let r = reopen(&v);
    assert_eq!(r.history_snapshots(&id).unwrap().len(), 3);
}

#[test]
fn restore_respects_history_limits() {
    let (mut v, id) = with_entry();
    let s = DatabaseSettings {
        history_max_items: 2,
        ..v.database_settings()
    };
    v.set_database_settings(&s, at(5)).unwrap();
    v.restore_history(&id, 0, at(6)).unwrap();
    assert_eq!(v.history_snapshots(&id).unwrap().len(), 2);
}

// ------------------------------------------------------------------ duplicate

#[test]
fn duplicate_entry_copies_without_history() {
    let (mut v, id) = with_entry();
    let root = v.root().id();
    let other = v.add_entry(&root, at(5)).unwrap();
    let copy = v.duplicate_entry(&id, at(20)).unwrap();
    assert_ne!(copy, id);
    let order: Vec<Uuid> = v.root().entries.iter().map(|e| e.id()).collect();
    assert_eq!(order, [id, copy, other], "right after the original");
    let s = v.entry_snapshot(&copy).unwrap();
    assert_eq!(s.title.as_deref(), Some("three"));
    assert_eq!(s.history_count, 0);
    assert_eq!((s.created, s.modified), (Some(at(20)), Some(at(20))));
    assert_eq!(s.usage_count, Some(0));
    assert_eq!(v.reveal(&copy, "Password").unwrap().as_str(), "pw2");
    // The original is untouched.
    assert_eq!(v.entry_snapshot(&id).unwrap().history_count, 3);
    assert_eq!(modified(&v, &id), Some(at(4)));
    assert_eq!(
        v.duplicate_entry(&Uuid([5; 16]), at(21)),
        Err(EditError::NoSuchEntry)
    );
    let r = reopen(&v);
    assert_eq!(r.reveal(&copy, "Password").unwrap().as_str(), "pw2");
}

// ------------------------------------------------------------------ snapshots for undo

#[test]
fn clone_and_swap_content_keep_values_sealed() {
    let (mut v, id) = with_entry();
    let mut snapshot = v.clone();
    v.edit_entry(&id, vec![set_secret("Password", "changed")], at(30))
        .unwrap();
    assert!(v.swap_content(&mut snapshot));
    assert_eq!(v.reveal(&id, "Password").unwrap().as_str(), "pw2");
    assert_eq!(snapshot.reveal(&id, "Password").unwrap().as_str(), "changed");
    // Every sealed value is still under this vault's key.
    let pw = v.entry(&id).unwrap().field("Password").unwrap();
    assert!(v.seals(pw.sealed().unwrap()));
    // A vault with another key is refused.
    let (mut stranger, _) = with_entry();
    assert!(!v.swap_content(&mut stranger));
    assert_eq!(v.reveal(&id, "Password").unwrap().as_str(), "pw2");
    reopen(&v);
}
