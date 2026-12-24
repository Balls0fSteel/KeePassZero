//! An undo that is saved holds against another device that already has the change.

use kpz_ffi::{
    Command, Credentials, EntryEdit, KdfSettings, NewVaultSettings, SaveOptions, SecretBytes, SecretString,
    Vault,
};

const NOW: i64 = 1_760_000_000;
type Test = Result<(), Box<dyn std::error::Error>>;

fn login() -> Credentials {
    Credentials {
        password: Some(SecretBytes::new(b"x".to_vec())),
        key_file: None,
    }
}

fn title(v: &Vault, entry_id: &str, title: &str, now: i64) -> Test {
    v.apply(
        Command::EditEntry {
            entry_id: entry_id.into(),
            changes: vec![EntryEdit::SetField {
                name: "Title".into(),
                value: SecretString::new(title.into()),
                protect: None,
            }],
        },
        now,
    )?;
    Ok(())
}

#[test]
fn a_saved_undo_is_not_taken_back_by_another_device() -> Test {
    let v = Vault::create(
        NewVaultSettings {
            name: "T".into(),
            cipher: None,
            kdf: Some(KdfSettings::AesKdf { rounds: 10 }),
            compression: None,
        },
        login(),
        NOW,
    )?;
    let group_id = v.info()?.root_group_id;
    let id = v
        .apply(Command::AddEntry { group_id }, NOW)?
        .created_id
        .ok_or("no id")?;
    title(&v, &id, "before", NOW + 10)?;
    title(&v, &id, "after", NOW + 20)?;
    let changed = v.save(SaveOptions::default(), None)?;
    let device = Vault::open(changed.clone(), login(), None)?;

    v.undo()?;
    let undone = v.save(SaveOptions::default(), None)?;
    let now_titled = |v: &Vault, want: &str| -> Result<bool, Box<dyn std::error::Error>> {
        Ok(v.entry(id.clone())?.title.as_deref() == Some(want))
    };
    device.merge(undone, None, NOW + 60, None)?;
    assert!(now_titled(&device, "before")?);
    v.merge(changed, None, NOW + 60, None)?;
    assert!(now_titled(&v, "before")?);
    Ok(())
}
