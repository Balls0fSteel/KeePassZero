//! Changes to make again on a merged file. A merge takes an entry from one side whole and
//! the database settings mostly from the file, so a change that is merged as it stands can
//! take back what another program changed, or be lost itself. The clients merge the vault
//! from before the change instead and then use these.
use super::batch::{Act, Batch, by_id, unique};
use crate::command::CommandKind;
use crate::{
    Command, DatabaseSettings, EntryDetail, EntryEdit, EntrySummary, GroupInfo, SearchOptions, SecretString,
    Vault, VaultError,
};
use std::collections::{HashMap, HashSet};
use zeroize::Zeroizing;

/// One of these changes, to keep until a merge needs it.
pub enum Redo {
    Edit(String, Vec<EntryEdit>),
    RenameGroup(String, String),
    Settings(DatabaseSettings),
    DeleteHistory(String, u32),
    DeleteEntry(String),
    DeleteGroup(String),
    EmptyRecycleBin,
    /// A deletion or a change of tags of several entries.
    Batch(Batch),
}

/// How a change came out on the merged file.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Made {
    Whole,
    /// Something to delete for good was changed, moved or added in the file. It is still there.
    Spared,
    /// Both sides changed the same value and the history does not keep the other one. The
    /// merged vault must not be saved.
    Clash,
}

/// For the user, after [`Made::Spared`].
pub const SPARED: &str = "Merged and saved. What changed elsewhere was not deleted.";

impl Redo {
    /// Make the change on `merged`, the vault from `before` it merged with the file. After an
    /// error `merged` is of no more use. Where [`Redo::merges_whole`] says so, merging the changed
    /// vault itself can still work then.
    pub fn apply(&self, before: &Vault, merged: &Vault, now: i64) -> Result<Made, VaultError> {
        match self {
            Self::Edit(id, changes) => return edit(before, merged, id, changes.clone(), now),
            Self::DeleteEntry(id) => {
                return delete_entries(before, merged, std::slice::from_ref(id), now);
            }
            Self::DeleteGroup(_) | Self::EmptyRecycleBin => return delete(before, merged, self, now),
            Self::Batch(batch) => match batch.act {
                Act::Delete { .. } => return delete_entries(before, merged, &batch.ids, now),
                // `Batch::redo` leaves a move to the merge.
                Act::Move(_) => Err(VaultError::Unsupported),
                _ => batch.tag_again(merged, now),
            },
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
        .map(|()| Made::Whole)
    }

    /// The entry or group is gone from the file, or the file has a later change of the same
    /// field: the merge rules decide between the two sides.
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
/// changed the same field, this one is current and the other must be in the history. If the
/// file changed that field at the same second or later, it is a conflict: the file wins.
fn edit(
    before: &Vault,
    merged: &Vault,
    id: &str,
    mut changes: Vec<EntryEdit>,
    now: i64,
) -> Result<Made, VaultError> {
    let entry = merged.entry(id.into())?;
    let old = before.entry(id.into())?;
    let changed = entry.modified != old.modified || !super::same_fields(before, merged, id);
    let newer = entry.modified.is_some_and(|t| t >= now);
    // The core dates a change after a time ahead of this clock. At the same second it would
    // look like a rival of the version it builds on.
    let at = if changed && entry.modified == Some(now) {
        now.saturating_add(1)
    } else {
        now
    };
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
        return Ok(Made::Whole);
    }
    let theirs = changed.then(|| merged.edit_snapshot()).transpose()?;
    merged.apply(
        Command::EditEntry {
            entry_id: id.into(),
            changes,
        },
        at,
    )?;
    let Some(theirs) = theirs else {
        return Ok(Made::Whole);
    };
    if !overwritten(before, &theirs, merged, id)? {
        return Ok(Made::Whole);
    }
    if newer {
        return Err(VaultError::MergeConflict);
    }
    let kept = merged
        .entry_history(id.into())?
        .iter()
        .any(|v| same_version(&theirs, id, (None, &entry), merged, (Some(v.index), &v.entry)));
    Ok(if kept { Made::Whole } else { Made::Clash })
}

/// Whether `merged` shows another value where the file, `theirs`, had changed one.
fn overwritten(before: &Vault, theirs: &Vault, merged: &Vault, id: &str) -> Result<bool, VaultError> {
    let (old, new) = (before.entry(id.into())?, theirs.entry(id.into())?);
    let there = merged.entry(id.into())?;
    let expiry = there.expires_at;
    let icon = |e: &EntryDetail| (e.icon_id, e.custom_icon_id.clone());
    let lost_icon = icon(&new) != icon(&old) && icon(&new) != icon(&there);
    let lost = |read: &dyn Fn(&Vault) -> Option<Zeroizing<Vec<u8>>>| {
        let changed = read(theirs);
        changed != read(before) && changed != read(merged)
    };
    let both = || [&old, &new].into_iter();
    Ok((new.expires_at != old.expires_at && new.expires_at != expiry)
        || lost_icon
        || both()
            .flat_map(|e| &e.fields)
            .any(|f| lost(&|v| v.reveal(id.into(), f.name.clone()).ok().map(Zeroizing::new)))
        || both()
            .flat_map(|e| &e.attachments)
            .any(|a| lost(&|v| v.attachment(id.into(), a.name.clone()).ok().map(Zeroizing::new))))
}

/// The groups, parents first, and all entries of a vault.
struct Tree {
    groups: Vec<GroupInfo>,
    entries: Vec<EntrySummary>,
    bin_enabled: bool,
}

impl Tree {
    fn of(vault: &Vault) -> Result<Self, VaultError> {
        Ok(Self {
            groups: vault.groups()?,
            entries: vault.entries(
                String::new(),
                SearchOptions {
                    include_recycle_bin: true,
                    ..SearchOptions::default()
                },
            )?,
            bin_enabled: vault.database_settings()?.recycle_bin_enabled,
        })
    }

    fn group(&self, id: &str) -> Option<&GroupInfo> {
        self.groups.iter().find(|g| g.id == id)
    }

    /// The group and every group in it.
    fn within(&self, id: &str) -> HashSet<&str> {
        let mut found = HashSet::new();
        for g in &self.groups {
            if g.id == id || g.parent_id.as_deref().is_some_and(|p| found.contains(p)) {
                found.insert(g.id.as_str());
            }
        }
        found
    }

    /// Whether the group is there, whether it is in the recycle bin, and whether deleting it is
    /// for good. The rule is the core's (`delete_group`).
    fn fate(&self, what: &Redo) -> Option<(bool, bool)> {
        let (binned, holds_bin) = match what {
            Redo::DeleteGroup(id) => {
                let inside = self.within(id);
                let holds = self
                    .groups
                    .iter()
                    .any(|g| g.is_recycle_bin && inside.contains(g.id.as_str()));
                (self.group(id)?.in_recycle_bin, holds)
            }
            _ => (true, true),
        };
        Some((binned, binned || holds_bin || !self.bin_enabled))
    }

    /// What a deletion takes: groups, parents first, and entries.
    fn taken(&self, what: &Redo) -> (Vec<&GroupInfo>, Vec<&EntrySummary>) {
        let (top, keep_top) = match what {
            Redo::DeleteGroup(id) => (Some(id.as_str()), false),
            _ => {
                let bin = self.groups.iter().find(|g| g.is_recycle_bin);
                (bin.map(|g| g.id.as_str()), true)
            }
        };
        let inside = top.map(|id| self.within(id)).unwrap_or_default();
        let groups = self
            .groups
            .iter()
            .filter(|g| inside.contains(g.id.as_str()) && !(keep_top && Some(g.id.as_str()) == top));
        let entries = self
            .entries
            .iter()
            .filter(|e| inside.contains(e.group_id.as_str()));
        (groups.collect(), entries.collect())
    }
}

/// Delete entries on the merged file, by the rule of `delete` for each. One that was deleted
/// there too needs nothing.
fn delete_entries(before: &Vault, merged: &Vault, ids: &[String], now: i64) -> Result<Made, VaultError> {
    let (old, new) = (by_id(before)?, by_id(merged)?);
    let bin = |v: &Vault| Ok::<_, VaultError>(v.database_settings()?.recycle_bin_enabled);
    let (old_bin, new_bin) = (bin(before)?, bin(merged)?);
    let mut going = Vec::new();
    let mut spared = false;
    for id in unique(ids) {
        let was = old.get(id).ok_or(VaultError::NotFound)?;
        let Some(there) = new.get(id) else { continue };
        let for_good = was.in_recycle_bin || !old_bin;
        let for_good_there = there.in_recycle_bin || !new_bin;
        if !for_good && there.in_recycle_bin {
            // In the recycle bin already. Once more would be for good.
            continue;
        }
        if !for_good && for_good_there {
            return Err(VaultError::MergeConflict);
        }
        // Into the recycle bin with all that changed, or for good if it is as it was.
        let recycled = !for_good_there && !was.in_recycle_bin;
        if recycled
            || (there.group_id == was.group_id
                && there.in_recycle_bin == was.in_recycle_bin
                && unchanged(before, merged, id)?)
        {
            going.push(crate::command::uuid(id)?);
        } else {
            spared = true;
        }
    }
    let at = crate::command::timestamp(now)?;
    if !going.is_empty() {
        merged.edit_core(CommandKind::DeleteEntry, |v| {
            for id in &going {
                v.delete_entry(id, at)?;
            }
            Ok(())
        })?;
    }
    Ok(if spared { Made::Spared } else { Made::Whole })
}

/// Delete groups on the merged file. What goes for good must be as it was here: an entry that was
/// taken out of the recycle bin, changed or added elsewhere stays, with its groups.
fn delete(before: &Vault, merged: &Vault, what: &Redo, now: i64) -> Result<Made, VaultError> {
    let (old, new) = (Tree::of(before)?, Tree::of(merged)?);
    let (was_binned, for_good) = old.fate(what).ok_or(VaultError::NotFound)?;
    let Some((binned, for_good_there)) = new.fate(what) else {
        // Deleted there too.
        return Ok(Made::Whole);
    };
    if !for_good && binned {
        // In the recycle bin already. Once more would be for good.
        return Ok(Made::Whole);
    }
    if !for_good && for_good_there {
        return Err(VaultError::MergeConflict);
    }
    if !for_good_there && !was_binned {
        // Into the recycle bin, with all that changed.
        let command = match what {
            Redo::DeleteGroup(id) => Command::DeleteGroup { group_id: id.clone() },
            _ => return Err(VaultError::Internal),
        };
        merged.apply(command, now)?;
        return Ok(Made::Whole);
    }

    // Groups in the place they had here. One that moved keeps what is in it.
    let (old_groups, old_entries) = old.taken(what);
    let mut placed = HashSet::new();
    for g in &old_groups {
        let known = |id: &str| old_groups.iter().any(|g| g.id == id);
        if let Some(there) = new.group(&g.id)
            && there.parent_id == g.parent_id
            && there.in_recycle_bin == g.in_recycle_bin
            && g.parent_id
                .as_ref()
                .is_none_or(|p| !known(p) || placed.contains(p.as_str()))
        {
            placed.insert(g.id.as_str());
        }
    }
    let there: HashMap<&str, &EntrySummary> = new.entries.iter().map(|e| (e.id.as_str(), e)).collect();
    let mut entries = HashSet::new();
    for e in &old_entries {
        let in_place = |there: &EntrySummary| {
            let group = old_groups.iter().any(|g| g.id == e.group_id);
            there.group_id == e.group_id
                && there.in_recycle_bin == e.in_recycle_bin
                && (!group || placed.contains(e.group_id.as_str()))
        };
        if there.get(e.id.as_str()).is_some_and(|there| in_place(there)) && unchanged(before, merged, &e.id)?
        {
            entries.insert(e.id.as_str());
        }
    }
    // A group goes when all that is in it goes. Children come after their parents.
    let mut groups = HashSet::new();
    for g in old_groups.iter().rev() {
        if placed.contains(g.id.as_str())
            && new.group(&g.id).is_some_and(|there| same_group(g, there))
            && new
                .entries
                .iter()
                .all(|e| e.group_id != g.id || entries.contains(e.id.as_str()))
            && new
                .groups
                .iter()
                .all(|c| c.parent_id.as_ref() != Some(&g.id) || groups.contains(c.id.as_str()))
        {
            groups.insert(g.id.as_str());
        }
    }
    let holds_bin = new
        .groups
        .iter()
        .any(|g| g.is_recycle_bin && old_groups.iter().any(|o| o.id == g.id));
    if let Redo::DeleteGroup(id) = what
        && holds_bin
        && !groups.contains(id.as_str())
    {
        // Without the recycle bin the rest could only go into a new one.
        return Err(VaultError::MergeConflict);
    }

    let (there_groups, there_entries) = new.taken(what);
    let spared = there_groups.iter().any(|g| !groups.contains(g.id.as_str()))
        || there_entries.iter().any(|e| !entries.contains(e.id.as_str()))
        || old_groups
            .iter()
            .any(|g| !groups.contains(g.id.as_str()) && new.group(&g.id).is_some())
        || old_entries
            .iter()
            .any(|e| !entries.contains(e.id.as_str()) && there.contains_key(e.id.as_str()));
    // The topmost groups take the rest along.
    let at = kpz_core::Timestamp::from_unix(now).ok_or(VaultError::InvalidArgument)?;
    let id = |id: &str| kpz_core::Uuid::from_hex(id).ok_or(VaultError::NotFound);
    let kind = match what {
        Redo::DeleteGroup(_) => CommandKind::DeleteGroup,
        _ => CommandKind::EmptyRecycleBin,
    };
    merged.edit_core(kind, |v| {
        for e in &new.entries {
            if entries.contains(e.id.as_str()) && !groups.contains(e.group_id.as_str()) {
                v.delete_entry(&id(&e.id)?, at)?;
            }
        }
        for g in &new.groups {
            if groups.contains(g.id.as_str())
                && g.parent_id.as_ref().is_none_or(|p| !groups.contains(p.as_str()))
            {
                v.delete_group(&id(&g.id)?, at)?;
            }
        }
        Ok(())
    })?;
    Ok(if spared { Made::Spared } else { Made::Whole })
}

/// The entry in the file is the one that was here. A tie in time keeps the other side's
/// version in the history.
fn unchanged(before: &Vault, merged: &Vault, id: &str) -> Result<bool, VaultError> {
    let (old, new) = (before.entry(id.into())?, merged.entry(id.into())?);
    Ok(old.modified == new.modified
        && new.history_count <= old.history_count
        && super::same_fields(before, merged, id))
}

fn same_group(a: &GroupInfo, b: &GroupInfo) -> bool {
    a.name == b.name
        && a.notes == b.notes
        && a.icon_id == b.icon_id
        && a.custom_icon_id == b.custom_icon_id
        && a.tags == b.tags
        && a.expires_at == b.expires_at
}

/// `merged` is `ours`, with logins the browser updated and nobody saved yet, merged with the
/// file. An updated entry came whole from here. Where the file had a newer version than the
/// one updated, that becomes current again with the user name and password from here: the
/// browser changes nothing else. An entry whose history does not hold that version stays as
/// it was merged.
pub fn keep_beside_browser(ours: &Vault, merged: &Vault, now: i64) -> Result<(), VaultError> {
    let versions = |v: &Vault| {
        v.read_core(|v| -> HashMap<String, usize> {
            let count = |e: &kpz_core::Entry| e.history.as_ref().map_or(0, |h| h.entries.len());
            let entries = v.entries(true);
            entries
                .iter()
                .map(|i| (i.entry.id().to_string(), count(i.entry)))
                .collect()
        })
    };
    let there = versions(merged)?;
    // A passkey save has already checked its whole target against the disk
    // version. Replaying only the two login fields could strip the new key.
    let registration = ours.with(|s| Ok(s.browser_registration.as_ref().map(|p| p.entry.to_string())))?;
    for (id, count) in versions(ours)? {
        if registration.as_ref() == Some(&id) {
            continue;
        }
        if there.get(&id).is_none_or(|n| *n <= count) {
            continue;
        }
        let (local, current) = (ours.entry(id.clone())?, merged.entry(id.clone())?);
        if !same_version(ours, &id, (None, &local), merged, (None, &current)) {
            continue;
        }
        let known = ours.entry_history(id.clone())?;
        let Some(updated) = known.last() else {
            continue;
        };
        let all = merged.entry_history(id.clone())?;
        let theirs = all.iter().rev().find(|v| {
            v.entry.modified >= updated.entry.modified
                && !known.iter().any(|k| {
                    same_version(
                        ours,
                        &id,
                        (Some(k.index), &k.entry),
                        merged,
                        (Some(v.index), &v.entry),
                    )
                })
        });
        let Some(theirs) = theirs else {
            continue;
        };
        let mut changes = Vec::new();
        for name in ["UserName", "Password"] {
            match ours.reveal(id.clone(), name.into()) {
                Ok(value) => {
                    let value = Zeroizing::new(value);
                    let text = std::str::from_utf8(&value).map_err(|_| VaultError::Internal)?;
                    changes.push(EntryEdit::SetField {
                        name: name.into(),
                        value: SecretString::new(text.to_owned()),
                        protect: None,
                    });
                }
                Err(VaultError::NotFound) => {}
                Err(e) => return Err(e),
            }
        }
        let at = local.modified.map_or(now, |t| now.max(t.saturating_add(1)));
        merged.apply(
            Command::RestoreHistory {
                entry_id: id.clone(),
                index: theirs.index,
            },
            at,
        )?;
        merged.apply(
            Command::EditEntry {
                entry_id: id,
                changes,
            },
            at,
        )?;
    }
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
        .filter(|v| {
            same_version(
                before,
                id,
                (Some(index), &gone.entry),
                merged,
                (Some(v.index), &v.entry),
            )
        })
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

/// Compare two versions of an entry, each the current one or one from the history.
fn same_version(
    one: &Vault,
    id: &str,
    (i, a): (Option<u32>, &EntryDetail),
    other: &Vault,
    (j, b): (Option<u32>, &EntryDetail),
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
        && (a.icon_id, &a.custom_icon_id) == (b.icon_id, &b.custom_icon_id)
        && files(a) == files(b)
        && names(a) == names(b)
        && a.fields.iter().all(|f| {
            let read = |v: &Vault, at: Option<u32>| {
                match at {
                    Some(at) => v.reveal_history(id.into(), at, f.name.clone()),
                    None => v.reveal(id.into(), f.name.clone()),
                }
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

    /// The recycle bin is emptied here while the file has another one: what was in the bin
    /// here goes, and what was deleted elsewhere stays in the bin.
    #[test]
    fn emptying_the_bin_leaves_what_another_one_held() -> Result<(), VaultError> {
        use crate::{Credentials, KdfSettings, NewVaultSettings, SaveOptions, SecretBytes};
        let login = || Credentials {
            password: Some(SecretBytes::new(b"x".to_vec())),
            key_file: None,
        };
        let now = 1_760_000_000;
        let settings = NewVaultSettings {
            name: "T".into(),
            cipher: None,
            kdf: Some(KdfSettings::AesKdf { rounds: 10 }),
            compression: None,
        };
        let here = Vault::create(settings, login(), now)?;
        let root = here.info()?.root_group_id;
        let add = |v: &Vault| {
            let group_id = root.clone();
            let made = v.apply(Command::AddEntry { group_id }, now)?;
            made.created_id.ok_or(VaultError::Internal)
        };
        let bin = |v: &Vault| v.info()?.recycle_bin_id.ok_or(VaultError::NotFound);
        let delete = |v: &Vault, id: &str, at| v.apply(Command::DeleteEntry { entry_id: id.into() }, at);
        let (first, mine, theirs) = (add(&here)?, add(&here)?, add(&here)?);
        // Once its bin was deleted for good, a database gets a different one on each device.
        delete(&here, &first, now + 1)?;
        here.apply(
            Command::DeleteGroup {
                group_id: bin(&here)?,
            },
            now + 2,
        )?;
        let there = Vault::open(here.save(SaveOptions::default(), None)?, login(), None)?;
        delete(&here, &mine, now + 3)?;
        delete(&there, &theirs, now + 4)?;
        let (inner, outer) = (bin(&here)?, bin(&there)?);
        assert_ne!(inner, outer);

        let (merged, _) = here.merged_for_save(&there.save(SaveOptions::default(), None)?, now + 5)?;
        assert_eq!(bin(&merged)?, outer);
        let made = Redo::EmptyRecycleBin.apply(&here, &merged, now + 6)?;
        assert_eq!(made, Made::Spared);
        assert!(merged.entry(mine).is_err());
        assert!(merged.entry(theirs)?.in_recycle_bin);
        let inner = merged.groups()?.into_iter().find(|g| g.id == inner);
        assert!(inner.is_some_and(|g| g.in_recycle_bin && !g.is_recycle_bin));
        // Once more, now that both are together: everything goes.
        merged.apply(Command::EmptyRecycleBin, now + 7)?;
        assert_eq!(merged.info()?.entries_in_recycle_bin, 0);
        assert_eq!(merged.groups()?.len(), 2);
        Ok(())
    }
}
