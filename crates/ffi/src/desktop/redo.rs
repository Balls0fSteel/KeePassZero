//! Changes to make again on a merged file. A merge takes an entry from one side whole and
//! the database settings mostly from the file, so a change that is merged as it stands can
//! take back what another program changed, or be lost itself. The clients merge the vault
//! from before the change instead and then use these.
use crate::{Command, DatabaseSettings, EntryDetail, EntryEdit, Vault, VaultError};
use zeroize::Zeroizing;

/// One of these changes, to keep until a merge needs it.
pub enum Redo {
    Edit(String, Vec<EntryEdit>),
    RenameGroup(String, String),
    Settings(DatabaseSettings),
    DeleteHistory(String, u32),
}

impl Redo {
    /// Make the change on `merged`, the vault from `before` it merged with the file. An error
    /// leaves `merged` as it was. Where [`Redo::merges_whole`] says so, merging the changed
    /// vault itself can still work then.
    pub fn apply(&self, before: &Vault, merged: &Vault, now: i64) -> Result<(), VaultError> {
        match self {
            Self::Edit(id, changes) => edit(before, merged, id, changes.clone(), now),
            Self::RenameGroup(group_id, name) => merged
                .apply(
                    Command::RenameGroup {
                        group_id: group_id.clone(),
                        name: name.clone(),
                    },
                    now,
                )
                .map(|_| ()),
            Self::Settings(wanted) => settings(before, merged, wanted, now),
            Self::DeleteHistory(id, index) => delete_history(before, merged, id, *index, now),
        }
    }

    /// The entry or group is gone from the file, or the file has a later change of it: the
    /// merge rules decide between the two sides.
    pub fn merges_whole(&self) -> bool {
        matches!(self, Self::Edit(..) | Self::RenameGroup(..))
    }

    /// The entry whose content must show in the file for the change to be saved.
    pub fn entry(&self) -> Option<&str> {
        match self {
            Self::Edit(id, _) => Some(id),
            _ => None,
        }
    }
}

/// The edits of one entry. What another program changed in other fields stays; where both
/// changed the same field, this one is current and the other is in the history. A change in
/// the file at the same second or later is a conflict: the file wins those.
fn edit(
    before: &Vault,
    merged: &Vault,
    id: &str,
    mut changes: Vec<EntryEdit>,
    now: i64,
) -> Result<(), VaultError> {
    let entry = merged.entry(id.into())?;
    let old = before.entry(id.into())?;
    let changed = entry.modified != old.modified || !super::same_fields(before, merged, id);
    if changed && entry.modified.is_some_and(|t| t >= now) {
        return Err(VaultError::MergeConflict);
    }
    // The other side may have removed the same field or file already.
    changes.retain(|change| match change {
        EntryEdit::RemoveField { name } => entry.fields.iter().any(|f| f.name == *name),
        EntryEdit::RemoveAttachment { name } => entry.attachments.iter().any(|a| a.name == *name),
        EntryEdit::RemoveOneTimeCode => entry.has_otp,
        EntryEdit::RemovePasskey => entry.has_passkey,
        _ => true,
    });
    for change in &mut changes {
        if let EntryEdit::SetTags { tags } = change
            && entry.tags != old.tags
        {
            *tags = merge_tags(&old.tags, &entry.tags, tags.as_deref().unwrap_or_default());
        }
    }
    if changes.is_empty() {
        return Ok(());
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

/// The tags of the file with those added and without those removed here.
fn merge_tags(old: &[String], theirs: &[String], wanted: &str) -> Option<String> {
    let wanted = super::fields::parse_tags(wanted);
    let has = |list: &[String], tag: &str| list.iter().any(|t| t.to_lowercase() == tag.to_lowercase());
    let mut tags: Vec<String> = theirs
        .iter()
        .filter(|t| has(&wanted, t) || !has(old, t))
        .cloned()
        .collect();
    for tag in wanted {
        if !has(&tags, &tag) && !has(old, &tag) {
            tags.push(tag);
        }
    }
    (!tags.is_empty()).then(|| tags.join(";"))
}

/// The settings that differ between `before` and `wanted`. The others stay as they are.
fn settings(before: &Vault, merged: &Vault, wanted: &DatabaseSettings, now: i64) -> Result<(), VaultError> {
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
fn delete_history(before: &Vault, merged: &Vault, id: &str, index: u32, now: i64) -> Result<(), VaultError> {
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tags_added_and_removed_on_both_sides_come_together() {
        let list = |t: &str| super::super::fields::parse_tags(t);
        let merge = |old: &str, theirs: &str, ours: &str| merge_tags(&list(old), &list(theirs), ours);
        assert_eq!(merge("a;b", "a;b;c", "a;d").as_deref(), Some("a;c;d"));
        assert_eq!(merge("a;b", "b", "A;b;d").as_deref(), Some("b;d"));
        assert_eq!(merge("a", "", ""), None);
        assert_eq!(merge("a", "a;X", "a;x").as_deref(), Some("a;X"));
    }
}
