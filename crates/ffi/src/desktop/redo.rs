//! Changes to make again on a merged file. A merge takes an entry from one side whole and
//! the database settings mostly from the file, so a change that is merged as it stands can
//! take back what another program changed, or be lost itself. The clients merge the vault
//! from before the change instead and then use these.
use crate::{Command, DatabaseSettings, EntryDetail, EntryEdit, Vault, VaultError};
use zeroize::Zeroizing;

/// One of these changes, to keep until a merge needs it.
pub enum Redo {
    Edit(String, Vec<EntryEdit>),
    Settings(DatabaseSettings),
    DeleteHistory(String, u32),
}

impl Redo {
    pub fn apply(&self, before: &Vault, merged: &Vault, now: i64) -> Result<(), VaultError> {
        match self {
            Self::Edit(id, changes) => edit(merged, id, changes.clone(), now),
            Self::Settings(wanted) => settings(before, merged, wanted, now),
            Self::DeleteHistory(id, index) => delete_history(before, merged, id, *index, now),
        }
    }
}

/// The edits of one entry. What another program changed in other fields stays; where both
/// changed the same field, this one is current and the other is in the history. A change in
/// the file at the same second or later is a conflict: the file wins those.
pub fn edit(merged: &Vault, id: &str, changes: Vec<EntryEdit>, now: i64) -> Result<(), VaultError> {
    let entry = merged.entry(id.into())?;
    if entry.in_recycle_bin || entry.modified.is_some_and(|t| t >= now) {
        return Err(VaultError::MergeConflict);
    }
    merged.apply(
        Command::EditEntry {
            entry_id: id.into(),
            changes,
        },
        now,
    )?;
    Ok(())
}

/// The settings that differ between `before` and `wanted`. The others stay as they are.
pub fn settings(
    before: &Vault,
    merged: &Vault,
    wanted: &DatabaseSettings,
    now: i64,
) -> Result<(), VaultError> {
    let old = before.database_settings()?;
    let mut new = merged.database_settings()?;
    macro_rules! carry {
        ($($field:ident)*) => {
            $(if old.$field != wanted.$field {
                new.$field = wanted.$field.clone();
            })*
        };
    }
    carry!(name description default_user_name recycle_bin_enabled history_max_items history_max_size color);
    merged.apply(Command::SetDatabaseSettings { settings: new }, now)?;
    Ok(())
}

/// Delete version `index` of the entry in `before`, wherever the merged file keeps it.
pub fn delete_history(
    before: &Vault,
    merged: &Vault,
    id: &str,
    index: u32,
    now: i64,
) -> Result<(), VaultError> {
    let versions = before.entry_history(id.into())?;
    let gone = versions
        .iter()
        .find(|v| v.index == index)
        .ok_or(VaultError::NotFound)?;
    let mut there: Vec<_> = merged
        .entry_history(id.into())?
        .into_iter()
        .filter(|v| same_version(before, id, (index, &gone.entry), merged, (v.index, &v.entry)))
        .map(|v| v.index)
        .collect();
    // The later ones first: a deletion moves the versions after it.
    there.sort_unstable_by(|a, b| b.cmp(a));
    for index in there {
        merged.apply(
            Command::DeleteHistory {
                entry_id: id.into(),
                index,
            },
            now,
        )?;
    }
    Ok(())
}

fn same_version(
    one: &Vault,
    id: &str,
    (i, a): (u32, &EntryDetail),
    other: &Vault,
    (j, b): (u32, &EntryDetail),
) -> bool {
    let files = |e: &EntryDetail| {
        let mut list: Vec<_> = e.attachments.iter().map(|a| (a.name.clone(), a.size)).collect();
        list.sort();
        list
    };
    let names = |e: &EntryDetail| {
        let mut list: Vec<_> = e.fields.iter().map(|f| f.name.clone()).collect();
        list.sort();
        list
    };
    a.modified == b.modified
        && a.tags == b.tags
        && files(a) == files(b)
        && names(a) == names(b)
        && a.fields.iter().all(|f| {
            let read = |v: &Vault, at| {
                v.reveal_history(id.into(), at, f.name.clone())
                    .map(Zeroizing::new)
            };
            matches!((read(one, i), read(other, j)), (Ok(x), Ok(y)) if *x == *y)
        })
}
