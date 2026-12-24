//! Import, export and the health report through the FFI surface.

#![allow(clippy::unwrap_used, clippy::panic, clippy::indexing_slicing)]

use std::sync::Arc;

use kpz_ffi::{
    Command, CommandKind, Credentials, EntryEdit, ImportError, ImportFile, ImportFormat, KdfSettings,
    NewVaultSettings, SearchOptions, SecretBytes, StrengthRating, Vault,
};

const NOW: i64 = 1_760_000_000;
const CSV: &[u8] = b"name,url,username,password,note,totp\n\
    One,https://one.example,u,password1,,JBSWY3DPEHPK3PXP\n\
    Two,https://two.example,u,password1,,\n\
    Three,https://three.example,u,vK7#qLz9!mWx2$RtB4,,\n";

fn vault() -> Arc<Vault> {
    let settings = NewVaultSettings {
        name: "T".into(),
        cipher: None,
        kdf: Some(KdfSettings::AesKdf { rounds: 10 }),
        compression: None,
    };
    Vault::create(
        settings,
        Credentials {
            password: Some(SecretBytes::new(b"x".to_vec())),
            key_file: None,
        },
        NOW,
    )
    .unwrap()
}

fn file(bytes: &[u8]) -> Result<Arc<ImportFile>, ImportError> {
    ImportFile::read(SecretBytes::new(bytes.to_vec()))
}

#[test]
fn import_report_and_undo() {
    let v = vault();
    let f = file(CSV).unwrap();
    let s = v.import_summary(&f, NOW).unwrap();
    assert_eq!(s.format, ImportFormat::Csv);
    assert_eq!((s.entries, s.already_here, s.codes), (3, 0, 1));
    let done = v
        .import_entries(&f, None, "From Chrome".into(), true, NOW)
        .unwrap();
    assert!(done.created_id.is_some());
    assert_eq!(
        v.undo_state().unwrap().undo_kind,
        Some(CommandKind::ImportEntries)
    );

    let r = v.health(NOW, 30).unwrap();
    assert_eq!(r.checked, 3);
    assert_eq!(r.items.len(), 2);
    assert!(
        r.items
            .iter()
            .all(|i| i.reused_with == 1 && i.weak.is_some_and(|w| w != StrengthRating::Fair))
    );
    // Leave one out: the other is no longer reused, only weak.
    let id = r.items[0].entry.id.clone();
    v.apply(
        Command::EditEntry {
            entry_id: id.clone(),
            changes: vec![EntryEdit::SetPasswordChecked { checked: false }],
        },
        NOW + 1,
    )
    .unwrap();
    let r = v.health(NOW, 30).unwrap();
    assert_eq!((r.items.len(), r.excluded.len()), (1, 1));
    assert_eq!((r.items[0].reused_with, &r.excluded[0].id), (0, &id));

    // Again: nothing new, so no change at all.
    let revision = v.revision().unwrap();
    let again = v.import_entries(&f, None, "Again".into(), true, NOW + 2).unwrap();
    assert_eq!((again.created_id, again.revision), (None, revision));

    let csv = v.export_csv().unwrap();
    assert_eq!(csv.as_bytes().iter().filter(|b| **b == b'\n').count(), 4);

    v.undo().unwrap();
    v.undo().unwrap();
    assert!(
        v.entries(String::new(), SearchOptions::default())
            .unwrap()
            .is_empty()
    );
}

#[test]
fn refusals_and_lock() {
    assert_eq!(file(b"nothing").unwrap_err(), ImportError::NotRecognized);
    assert_eq!(file(b"{\"encrypted\":true}").unwrap_err(), ImportError::Encrypted);
    let v = vault();
    let f = file(CSV).unwrap();
    assert!(
        v.import_entries(&f, Some("0".repeat(32)), "x".into(), true, NOW)
            .is_err()
    );
    assert_eq!(v.revision().unwrap(), 0);
    v.lock();
    assert!(v.export_csv().is_err());
    assert!(v.health(NOW, 30).is_err());
}
