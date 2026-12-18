//! M5 additions to the FFI: undo and redo, entry history, entry icon and colors, group
//! edits, database settings, custom icons, duplicating entries, and the upgrade flags.

#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing,
    clippy::print_stdout,
    clippy::print_stderr
)]

use std::path::PathBuf;
use std::sync::Arc;

use kpz_ffi::{
    CipherKind, Command, CommandKind, Credentials, DatabaseSettings, EntryEdit, GroupEdit, KdfSettings,
    NewVaultSettings, SaveOptions, SearchOptions, SecretBytes, SecretString, Vault, VaultError,
};

const NOW: i64 = 1_700_000_000;
const MASTER: &str = "m5-master";
const SECRET: &str = "SENTINEL-SECRET-m5ffi";
const TITLE: &str = "SENTINEL-TITLE-m5ffi";

fn fixture(name: &str) -> Vec<u8> {
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../tests/fixtures")
        .join(name);
    std::fs::read(path).unwrap()
}

fn password(p: &str) -> Credentials {
    Credentials {
        password: Some(SecretBytes::new(p.as_bytes().to_vec())),
        key_file: None,
    }
}

fn new_vault() -> Arc<Vault> {
    Vault::create(
        NewVaultSettings {
            name: "M5".into(),
            cipher: None,
            kdf: Some(KdfSettings::AesKdf { rounds: 10 }),
            compression: None,
        },
        password(MASTER),
        NOW,
    )
    .unwrap()
}

fn root(v: &Vault) -> String {
    v.info().unwrap().root_group_id
}

fn add_entry(v: &Vault) -> String {
    v.apply(Command::AddEntry { group_id: root(v) }, NOW)
        .unwrap()
        .created_id
        .unwrap()
}

fn set(name: &str, value: &str) -> EntryEdit {
    EntryEdit::SetField {
        name: name.into(),
        value: SecretString::new(value.to_owned()),
        protect: None,
    }
}

fn edit(v: &Vault, id: &str, changes: Vec<EntryEdit>, t: i64) -> u64 {
    v.apply(
        Command::EditEntry {
            entry_id: id.into(),
            changes,
        },
        t,
    )
    .unwrap()
    .revision
}

fn title(v: &Vault, id: &str) -> Option<String> {
    v.entry(id.into()).unwrap().title
}

fn count(v: &Vault) -> usize {
    v.entries(String::new(), SearchOptions::default()).unwrap().len()
}

fn png(marker: u8) -> Vec<u8> {
    let mut d = vec![0x89, b'P', b'N', b'G', 0x0D, 0x0A, 0x1A, 0x0A];
    d.push(marker);
    d
}

fn save_and_verify(v: &Vault) -> Vec<u8> {
    let bytes = v.save(SaveOptions::default(), None).unwrap();
    v.verify_saved(bytes.clone(), None).unwrap();
    bytes
}

// ------------------------------------------------------------------ undo and redo

#[test]
fn undo_and_redo_step_through_edits() {
    let v = new_vault();
    let s = v.undo_state().unwrap();
    assert!(!s.can_undo && !s.can_redo && s.undo_kind.is_none());
    assert_eq!(v.undo(), Err(VaultError::NotFound));
    assert_eq!(v.redo(), Err(VaultError::NotFound));

    let id = add_entry(&v);
    edit(
        &v,
        &id,
        vec![set("Title", "one"), set("Password", SECRET)],
        NOW + 1,
    );
    let r = edit(&v, &id, vec![set("Title", "two")], NOW + 2);
    let s = v.undo_state().unwrap();
    assert_eq!(s.undo_kind, Some(CommandKind::EditEntry));

    let r1 = v.undo().unwrap();
    assert_eq!(r1, r + 1, "an undo is a change");
    assert_eq!(v.revision().unwrap(), r1);
    assert_eq!(title(&v, &id).as_deref(), Some("one"));
    assert_eq!(
        v.reveal(id.clone(), "Password".into()).unwrap(),
        SECRET.as_bytes()
    );
    v.undo().unwrap();
    assert_eq!(title(&v, &id).as_deref(), Some(""));
    let s = v.undo_state().unwrap();
    assert_eq!(s.undo_kind, Some(CommandKind::AddEntry));
    assert_eq!(s.redo_kind, Some(CommandKind::EditEntry));
    v.undo().unwrap();
    assert_eq!(count(&v), 0);
    assert_eq!(v.entry(id.clone()), Err(VaultError::NotFound));
    assert!(!v.undo_state().unwrap().can_undo);

    v.redo().unwrap();
    v.redo().unwrap();
    assert_eq!(title(&v, &id).as_deref(), Some("one"));
    assert!(v.undo_state().unwrap().can_redo);

    // A new edit clears redo.
    edit(&v, &id, vec![set("Title", "three")], NOW + 3);
    let s = v.undo_state().unwrap();
    assert!(s.can_undo && !s.can_redo);
    assert_eq!(v.redo(), Err(VaultError::NotFound));

    // Save bookkeeping is unaffected: a save after an undo verifies and reopens to the
    // undone state.
    v.undo().unwrap();
    let bytes = save_and_verify(&v);
    let reopened = Vault::open(bytes, password(MASTER), None).unwrap();
    assert_eq!(title(&reopened, &id).as_deref(), Some("one"));
    assert!(v.quick_unlock_material().is_ok());
}

#[test]
fn refused_command_leaves_no_trace() {
    let v = new_vault();
    let id = add_entry(&v);
    let rev = v.revision().unwrap();
    let state = v.undo_state().unwrap();
    // The first change is fine, the second refused: nothing of the edit stays.
    let err = v.apply(
        Command::EditEntry {
            entry_id: id.clone(),
            changes: vec![set("Title", "x"), EntryEdit::RemoveField { name: "Title".into() }],
        },
        NOW + 1,
    );
    assert_eq!(err.unwrap_err(), VaultError::InvalidArgument);
    assert_eq!(v.revision().unwrap(), rev);
    assert_eq!(v.undo_state().unwrap(), state);
    assert_eq!(title(&v, &id).as_deref(), Some(""));
    assert_eq!(v.entry(id).unwrap().history_count, 0);
}

#[test]
fn key_and_header_changes_clear_undo() {
    let v = new_vault();
    for cmd in [
        Command::SetCipher {
            cipher: CipherKind::Aes256,
        },
        Command::SetKdf {
            kdf: KdfSettings::AesKdf { rounds: 20 },
        },
        Command::ChangeCredentials {
            credentials: password("new"),
        },
    ] {
        add_entry(&v);
        assert!(v.undo_state().unwrap().can_undo);
        v.undo().unwrap();
        assert!(v.undo_state().unwrap().can_redo);
        v.apply(cmd, NOW).unwrap();
        let s = v.undo_state().unwrap();
        assert!(!s.can_undo && !s.can_redo);
    }
    // And the vault still saves with the new key.
    let bytes = save_and_verify(&v);
    Vault::open(bytes, password("new"), None).unwrap();
}

#[test]
fn offline_edits_to_one_entry_survive_reconciliation_and_reopen() {
    let left = new_vault();
    let id = add_entry(&left);
    let base = save_and_verify(&left);
    let right = Vault::open(base, password(MASTER), None).unwrap();
    edit(&left, &id, vec![set("Title", "first")], NOW + 1);
    edit(&right, &id, vec![set("Title", "second")], NOW + 2);
    let incoming = save_and_verify(&right);
    let merged = left.reconcile_file(incoming, NOW + 3).unwrap();
    assert!(merged.changed && merged.needs_write_back);
    let union = save_and_verify(&left);
    let reopened = Vault::open(union.clone(), password(MASTER), None).unwrap();
    assert!(title(&reopened, &id).as_deref() == Some("second"));
    let history = reopened.entry_history(id).unwrap();
    assert!(history.iter().any(|v| v.entry.title.as_deref() == Some("first")));
    let received = right.reconcile_file(union, NOW + 4).unwrap();
    assert!(received.changed && !received.needs_write_back);
}

#[test]
fn reconciliation_distinguishes_stale_and_unrelated_files() {
    let v = new_vault();
    let base = save_and_verify(&v);
    add_entry(&v);
    let stale = v.reconcile_file(base, NOW + 2).unwrap();
    assert!(!stale.changed && stale.needs_write_back);
    let saved = save_and_verify(&v);
    let same = v.reconcile_file(saved, NOW + 3).unwrap();
    assert!(!same.changed && !same.needs_write_back);
    let unrelated = save_and_verify(&new_vault());
    assert_eq!(
        v.reconcile_file(unrelated, NOW + 4).unwrap_err(),
        VaultError::MergeConflict
    );
}

#[test]
fn merge_that_changes_clears_undo() {
    let v = new_vault();
    let id = add_entry(&v);
    edit(&v, &id, vec![set("Title", "base")], NOW + 1);
    let base = save_and_verify(&v);

    // Another device edits the same file.
    let other = Vault::open(base.clone(), password(MASTER), None).unwrap();
    edit(&other, &id, vec![set("Title", "theirs")], NOW + 10);
    let theirs = other.save(SaveOptions::default(), None).unwrap();

    // Even merging an unchanged copy ends undo.
    let report = v.merge(base, None, NOW + 2, None).unwrap();
    assert!(!report.changed);
    assert!(!v.undo_state().unwrap().can_undo);

    let report = v.merge(theirs, None, NOW + 11, None).unwrap();
    assert!(report.changed);
    let s = v.undo_state().unwrap();
    assert!(!s.can_undo && !s.can_redo, "no undo across a merge");
    assert_eq!(title(&v, &id).as_deref(), Some("theirs"));
}

#[test]
fn undo_is_bounded() {
    let v = new_vault();
    let id = add_entry(&v);
    for i in 0..60 {
        edit(&v, &id, vec![set("Title", &format!("t{i}"))], NOW + 1 + i);
    }
    let mut undone = 0;
    while v.undo().is_ok() {
        undone += 1;
    }
    assert_eq!(undone, 50);
    assert_eq!(title(&v, &id).as_deref(), Some("t9"));
}

#[test]
fn lock_drops_undo() {
    let v = new_vault();
    add_entry(&v);
    v.lock();
    assert_eq!(v.undo(), Err(VaultError::Locked));
    assert_eq!(v.undo_state(), Err(VaultError::Locked));
}

// ------------------------------------------------------------------ history

#[test]
fn history_list_reveal_restore_delete() {
    let v = new_vault();
    let id = add_entry(&v);
    edit(
        &v,
        &id,
        vec![set("Title", TITLE), set("Password", SECRET)],
        NOW + 1,
    );
    edit(
        &v,
        &id,
        vec![set("Title", "now"), set("Password", "pw2")],
        NOW + 2,
    );
    let versions = v.entry_history(id.clone()).unwrap();
    assert_eq!(versions.len(), 2);
    let comparison = v.compare_history(id.clone(), 1).unwrap();
    assert!(comparison.changed_fields.iter().any(|k| k == "Password"));
    assert!(comparison.changed_fields.iter().any(|k| k == "Title"));
    for snapshot in [&comparison.previous, &comparison.current] {
        assert!(
            snapshot
                .fields
                .iter()
                .any(|f| f.name == "Password" && f.value.is_none())
        );
    }
    let wire = <kpz_ffi::HistoryComparison as uniffi::Lower<kpz_ffi::UniFfiTag>>::lower(comparison)
        .destroy_into_vec();
    for secret in [SECRET, "pw2"] {
        assert!(!wire.windows(secret.len()).any(|w| w == secret.as_bytes()));
    }
    assert_eq!(v.compare_history(id.clone(), 2), Err(VaultError::NotFound));
    assert_eq!(versions[1].index, 1);
    assert_eq!(versions[1].entry.title.as_deref(), Some(TITLE));
    assert_eq!(versions[1].entry.id, id);
    let pw = versions[1]
        .entry
        .fields
        .iter()
        .find(|f| f.name == "Password")
        .unwrap();
    assert!(pw.sensitive && pw.value.is_none());
    let debug = format!("{versions:?}");
    assert!(!debug.contains(SECRET) && !debug.contains(TITLE));
    let wire = <Vec<kpz_ffi::HistoryVersion> as uniffi::Lower<kpz_ffi::UniFfiTag>>::lower(versions.clone())
        .destroy_into_vec();
    assert!(
        !wire.windows(SECRET.len()).any(|w| w == SECRET.as_bytes()),
        "no secret in the record"
    );
    assert_eq!(
        v.reveal_history(id.clone(), 1, "Password".into()).unwrap(),
        SECRET.as_bytes()
    );
    assert_eq!(
        v.reveal_history(id.clone(), 7, "Password".into()),
        Err(VaultError::NotFound)
    );
    assert_eq!(v.entry_history("00".repeat(16)), Err(VaultError::NotFound));

    v.apply(
        Command::RestoreHistory {
            entry_id: id.clone(),
            index: 1,
        },
        NOW + 3,
    )
    .unwrap();
    assert_eq!(title(&v, &id).as_deref(), Some(TITLE));
    assert_eq!(
        v.reveal(id.clone(), "Password".into()).unwrap(),
        SECRET.as_bytes()
    );
    assert_eq!(v.entry(id.clone()).unwrap().history_count, 3);
    assert_eq!(
        v.undo_state().unwrap().undo_kind,
        Some(CommandKind::RestoreHistory)
    );

    v.apply(
        Command::DeleteHistory {
            entry_id: id.clone(),
            index: 0,
        },
        NOW + 4,
    )
    .unwrap();
    assert_eq!(v.entry(id.clone()).unwrap().history_count, 2);
    assert_eq!(
        v.apply(
            Command::DeleteHistory {
                entry_id: id.clone(),
                index: 5,
            },
            NOW + 4,
        )
        .unwrap_err(),
        VaultError::NotFound
    );
    v.undo().unwrap();
    assert_eq!(v.entry(id).unwrap().history_count, 3);
}

// ------------------------------------------------------------------ appearance, groups

#[test]
fn icons_colors_groups_and_custom_icons() {
    let v = new_vault();
    assert_eq!(
        v.apply(
            Command::AddCustomIcon {
                png: b"not a png".to_vec(),
                name: None
            },
            NOW
        )
        .unwrap_err(),
        VaultError::InvalidArgument
    );
    let icon = v
        .apply(
            Command::AddCustomIcon {
                png: png(1),
                name: Some("logo".into()),
            },
            NOW,
        )
        .unwrap()
        .created_id
        .unwrap();
    let icons = v.custom_icons().unwrap();
    assert_eq!(icons.len(), 1);
    assert_eq!((icons[0].id.as_str(), icons[0].size), (icon.as_str(), 9));
    assert_eq!(icons[0].name.as_deref(), Some("logo"));
    assert_eq!(v.custom_icon(icon.clone()).unwrap(), png(1));

    let id = add_entry(&v);
    edit(
        &v,
        &id,
        vec![
            EntryEdit::SetIcon {
                icon_id: Some(5),
                custom_icon_id: Some(icon.clone()),
            },
            EntryEdit::SetColors {
                foreground: Some("#112233".into()),
                background: Some("#445566".into()),
            },
        ],
        NOW + 1,
    );
    let d = v.entry(id.clone()).unwrap();
    assert_eq!(
        (d.icon_id, d.custom_icon_id.as_deref()),
        (Some(5), Some(icon.as_str()))
    );
    assert_eq!(d.background_color.as_deref(), Some("#445566"));
    let missing = v.apply(
        Command::EditEntry {
            entry_id: id.clone(),
            changes: vec![EntryEdit::SetIcon {
                icon_id: None,
                custom_icon_id: Some("ab".repeat(16)),
            }],
        },
        NOW + 2,
    );
    assert_eq!(missing.unwrap_err(), VaultError::NotFound);

    let group = v
        .apply(
            Command::AddGroup {
                parent_id: root(&v),
                name: "G".into(),
            },
            NOW,
        )
        .unwrap()
        .created_id
        .unwrap();
    v.apply(
        Command::EditGroup {
            group_id: group.clone(),
            changes: vec![
                GroupEdit::SetName {
                    name: "Renamed".into(),
                },
                GroupEdit::SetNotes {
                    notes: "group notes".into(),
                },
                GroupEdit::SetIcon {
                    icon_id: Some(7),
                    custom_icon_id: Some(icon.clone()),
                },
            ],
        },
        NOW + 3,
    )
    .unwrap();
    let g = v.groups().unwrap().into_iter().find(|g| g.id == group).unwrap();
    assert_eq!(g.name, "Renamed");
    assert_eq!(g.notes.as_deref(), Some("group notes"));
    assert_eq!(
        (g.icon_id, g.custom_icon_id.as_deref()),
        (Some(7), Some(icon.as_str()))
    );

    v.apply(
        Command::RemoveCustomIcon {
            icon_id: icon.clone(),
        },
        NOW + 4,
    )
    .unwrap();
    assert!(v.custom_icons().unwrap().is_empty());
    assert_eq!(v.entry(id.clone()).unwrap().custom_icon_id, None);
    assert_eq!(v.custom_icon(icon.clone()), Err(VaultError::NotFound));
    v.undo().unwrap();
    assert_eq!(v.custom_icons().unwrap().len(), 1);
    assert_eq!(
        v.entry(id).unwrap().custom_icon_id.as_deref(),
        Some(icon.as_str())
    );

    let bytes = save_and_verify(&v);
    let r = Vault::open(bytes, password(MASTER), None).unwrap();
    assert_eq!(r.custom_icon(icon).unwrap(), png(1));
}

// ------------------------------------------------------------------ settings, duplicate

#[test]
fn database_settings_and_info_flags() {
    let v = new_vault();
    let s = v.database_settings().unwrap();
    assert_eq!(s.name, "M5");
    assert!(s.recycle_bin_enabled);
    let new = DatabaseSettings {
        name: TITLE.into(),
        description: "d".into(),
        default_user_name: "u".into(),
        recycle_bin_enabled: false,
        history_max_items: 5,
        history_max_size: -1,
        color: "#abcdef".into(),
    };
    assert!(!format!("{new:?}").contains(TITLE));
    v.apply(
        Command::SetDatabaseSettings {
            settings: new.clone(),
        },
        NOW + 1,
    )
    .unwrap();
    assert_eq!(v.database_settings().unwrap(), new);
    let info = v.info().unwrap();
    assert_eq!(info.name.as_deref(), Some(TITLE));
    assert!(!info.recycle_bin_enabled);
    assert!(!info.needs_upgrade && !info.missing_header_hash);
    let bad = DatabaseSettings {
        color: "blue".into(),
        ..new.clone()
    };
    assert_eq!(
        v.apply(Command::SetDatabaseSettings { settings: bad }, NOW + 2)
            .unwrap_err(),
        VaultError::InvalidArgument
    );
    v.undo().unwrap();
    assert_eq!(v.database_settings().unwrap(), s);

    // KDBX 3.1: the upgrade flag, and the header-hash flag as the file has it.
    for name in [
        "k3_aeskdf6000_salsa20_pw.kdbx",
        "k3_aeskdf6000_chacha20inner_pw.kdbx",
    ] {
        let pw = if name.contains("chacha20inner") {
            "password"
        } else {
            "demopass"
        };
        let bytes = fixture(name);
        let k3 = Vault::open(bytes.clone(), password(pw), None).unwrap();
        let info = k3.info().unwrap();
        assert!(info.needs_upgrade, "{name}");
        let key = kpz_kdbx::CompositeKey::new().with_password(pw.as_bytes());
        let core = kpz_core::Vault::open(&bytes, &key).unwrap();
        assert_eq!(
            info.missing_header_hash,
            core.meta().header_hash.is_none(),
            "{name}"
        );
    }
}

#[test]
fn duplicate_entry() {
    let v = new_vault();
    let id = add_entry(&v);
    edit(
        &v,
        &id,
        vec![set("Title", "orig"), set("Password", SECRET)],
        NOW + 1,
    );
    let res = v
        .apply(Command::DuplicateEntry { entry_id: id.clone() }, NOW + 2)
        .unwrap();
    let copy = res.created_id.unwrap();
    assert_ne!(copy, id);
    let d = v.entry(copy.clone()).unwrap();
    assert_eq!(d.title.as_deref(), Some("orig"));
    assert_eq!(d.history_count, 0);
    assert_eq!(
        v.reveal(copy.clone(), "Password".into()).unwrap(),
        SECRET.as_bytes()
    );
    assert_eq!(count(&v), 2);
    v.undo().unwrap();
    assert_eq!(count(&v), 1);
    assert_eq!(v.entry(copy), Err(VaultError::NotFound));
}

#[test]
fn new_commands_print_no_content() {
    let cmds = [
        Command::EditGroup {
            group_id: TITLE.into(),
            changes: vec![GroupEdit::SetNotes { notes: SECRET.into() }],
        },
        Command::AddCustomIcon {
            png: SECRET.as_bytes().to_vec(),
            name: Some(TITLE.into()),
        },
        Command::EditEntry {
            entry_id: TITLE.into(),
            changes: vec![EntryEdit::SetColors {
                foreground: Some(SECRET.into()),
                background: None,
            }],
        },
    ];
    for c in cmds {
        let text = format!("{c:?}");
        assert!(!text.contains(SECRET) && !text.contains(TITLE), "{text}");
    }
    let e = GroupEdit::SetName { name: SECRET.into() };
    assert!(!format!("{e:?}").contains(SECRET));
}

/// An accepted merge clears undo even when it changed nothing here (Codex M5 review).
#[test]
fn a_merge_that_changes_nothing_still_clears_undo() {
    let vault = new_vault();
    let root = vault.groups().unwrap()[0].id.clone();
    vault
        .apply(
            Command::AddGroup {
                parent_id: root,
                name: "G".into(),
            },
            NOW,
        )
        .unwrap();
    let bytes = vault.save(SaveOptions::default(), None).unwrap();
    vault.verify_saved(bytes.clone(), None).unwrap();
    assert!(vault.undo_state().unwrap().can_undo);
    let report = vault.merge(bytes, None, NOW + 10, None).unwrap();
    assert!(!report.changed);
    assert!(!vault.undo_state().unwrap().can_undo);
}
