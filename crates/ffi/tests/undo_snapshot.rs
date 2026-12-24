//! Undo across the private snapshots a desktop save works on.
#![cfg(feature = "desktop-edit")]

use kpz_ffi::{
    Command, Credentials, EntryEdit, KdfSettings, NewVaultSettings, SecretBytes, SecretString, Vault,
};

const NOW: i64 = 1_760_000_000;
type Test = Result<(), Box<dyn std::error::Error>>;

#[test]
fn undo_goes_on_in_the_snapshot_and_leaves_the_other_vault_alone() -> Test {
    let vault = Vault::create(
        NewVaultSettings {
            name: "T".into(),
            cipher: None,
            kdf: Some(KdfSettings::AesKdf { rounds: 10 }),
            compression: None,
        },
        Credentials {
            password: Some(SecretBytes::new(b"x".to_vec())),
            key_file: None,
        },
        NOW,
    )?;
    let group_id = vault.info()?.root_group_id;
    let count = |v: &Vault| v.entries(String::new(), Default::default()).map(|e| e.len());
    let add = |v: &Vault, title: &str| -> Result<String, Box<dyn std::error::Error>> {
        let made = v.apply(
            Command::AddEntry {
                group_id: group_id.clone(),
            },
            NOW,
        )?;
        let entry_id = made.created_id.ok_or("no id")?;
        v.apply(
            Command::EditEntry {
                entry_id: entry_id.clone(),
                changes: vec![EntryEdit::SetField {
                    name: "Title".into(),
                    value: SecretString::new(title.into()),
                    protect: None,
                }],
            },
            NOW,
        )?;
        v.join_undo(2)?;
        Ok(entry_id)
    };
    let first = vault.edit_snapshot()?;
    add(&first, "one")?;
    assert!(!vault.undo_state()?.can_undo);
    let second = first.edit_snapshot()?;
    add(&second, "two")?;
    // Each addition is one step, also the one made in the snapshot before.
    let third = second.edit_snapshot()?;
    third.undo()?;
    assert_eq!((count(&third)?, count(&second)?), (1, 2));
    third.undo()?;
    assert_eq!(count(&third)?, 0);
    assert!(!third.undo_state()?.can_undo);
    third.redo()?;
    third.redo()?;
    assert_eq!(count(&third)?, 2);
    assert!(!third.undo_state()?.can_redo);
    // Locking the replaced vaults takes nothing from the one in use.
    first.lock();
    second.lock();
    third.undo()?;
    assert_eq!(count(&third)?, 1);
    Ok(())
}
