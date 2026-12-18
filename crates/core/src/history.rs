//! An entry's history versions (list, reveal, restore, delete) and duplicating an entry
//! (M5).
//!
//! A history version is addressed by its index in the entry's `History` as stored (oldest
//! first in files KeePass apps write).

use kpz_kdbx::secret::{SecretBytes, SecretString};

use crate::model::{Entry, Times};
use crate::snapshot::EntrySnapshot;
use crate::time::{Time, Timestamp};
use crate::tree::EditError;
use crate::uuid::Uuid;
use crate::vault::{EntryItem, Vault};

impl Vault {
    /// Compare just the selected version. Only field names and ordinary redacted
    /// snapshots leave the vault, even when a password changed.
    pub fn compare_history(
        &self,
        entry: &Uuid,
        index: usize,
    ) -> Option<(EntrySnapshot, EntrySnapshot, Vec<String>)> {
        let current = self.entry_item(entry)?;
        let old = current.entry.history().get(index)?;
        let changed = old
            .fields
            .iter()
            .filter_map(|field| {
                let now = current.entry.field(field.name())?;
                (field.value != now.value || field.is_protected() != now.is_protected())
                    .then(|| field.key.clone())
            })
            .collect();
        let now = self.snapshot_of(&current);
        let previous = self.snapshot_of(&EntryItem {
            entry: old,
            ..current
        });
        Some((previous, now, changed))
    }

    /// Snapshots of the history versions of the first current entry with this UUID, in
    /// stored order (index 0 first). No secret values. `None` when there is no such entry.
    /// Each snapshot carries the entry's current group and recycle-bin state.
    pub fn history_snapshots(&self, entry: &Uuid) -> Option<Vec<EntrySnapshot>> {
        let item = self.entry_item(entry)?;
        Some(
            item.entry
                .history()
                .iter()
                .map(|old| {
                    EntrySnapshot::new(
                        self,
                        &EntryItem {
                            entry: old,
                            group: item.group,
                            path: item.path.clone(),
                            in_recycle_bin: item.in_recycle_bin,
                        },
                    )
                })
                .collect(),
        )
    }

    fn history_version(&self, entry: &Uuid, index: usize) -> Option<&Entry> {
        self.entry(entry)?.history().get(index)
    }

    /// One field's value of a history version, on explicit request.
    pub fn reveal_history(&self, entry: &Uuid, index: usize, field: &str) -> Option<SecretString> {
        self.history_version(entry, index)?
            .field(field)
            .map(|f| f.reveal())
    }

    /// The bytes of an attachment of a history version.
    pub fn history_attachment_data(&self, entry: &Uuid, index: usize, name: &str) -> Option<&SecretBytes> {
        self.binary_data(self.history_version(entry, index)?.attachment(name)?)
    }

    /// Make history version `index` the current version. The current version goes to
    /// history first (unless it was changed in this same second, as with
    /// [`Vault::edit_entry`]), then the entry takes the version's content: fields,
    /// attachments, icon, colors, tags, override URL, auto-type, custom data, expiry and
    /// elements of other apps. It keeps its UUID, place, history, creation time and usage
    /// count; its modification time becomes `now`. History limits apply afterwards.
    pub fn restore_history(&mut self, entry: &Uuid, index: usize, now: Timestamp) -> Result<(), EditError> {
        let e = self.entry_mut(entry)?;
        let version = e.history().get(index).cloned().ok_or(EditError::NoSuchVersion)?;
        let last = e
            .times
            .as_ref()
            .and_then(|t| t.last_modification_time.as_ref())
            .and_then(Time::value);
        if last != Some(now) {
            e.push_history();
        }
        let mut times = e.times.take().unwrap_or_default();
        if let Some(vt) = &version.times {
            times.expires = vt.expires;
            times.expiry_time = vt.expiry_time.clone();
        }
        let restored = Entry {
            uuid: e.uuid,
            previous_parent_group: e.previous_parent_group,
            times: Some(times),
            history: e.history.take(),
            ..version
        };
        *e = restored;
        e.touch(now);
        let mut holder = Entry {
            history: e.history.take(),
            ..Entry::default()
        };
        self.prune_history(&mut holder);
        self.entry_mut(entry)?.history = holder.history;
        Ok(())
    }

    /// Remove history version `index`. The entry's own times do not change. (A merge with
    /// a copy that still has the version brings it back: histories merge as a union.)
    pub fn delete_history(&mut self, entry: &Uuid, index: usize) -> Result<(), EditError> {
        let e = self.entry_mut(entry)?;
        let h = e.history.as_mut().ok_or(EditError::NoSuchVersion)?;
        if index >= h.entries.len() {
            return Err(EditError::NoSuchVersion);
        }
        h.entries.remove(index);
        Ok(())
    }

    /// A copy of an entry with a new UUID, placed right after it in the same group. The
    /// copy has no history; its creation, modification, access and location times are
    /// `now` and its usage count 0. Field values stay sealed as they are; attachments
    /// share the original's binaries.
    pub fn duplicate_entry(&mut self, entry: &Uuid, now: Timestamp) -> Result<Uuid, EditError> {
        let parent = self.entry_parent(entry)?;
        let id = Uuid::random()?;
        let g = self.group_mut(&parent)?;
        let at = g
            .entries
            .iter()
            .position(|e| e.uuid.as_ref() == Some(entry))
            .ok_or(EditError::NoSuchEntry)?;
        let original = g.entries.get(at).ok_or(EditError::NoSuchEntry)?;
        let mut times = original.times.clone().unwrap_or_default();
        let fresh = Times::created(now);
        times.creation_time = fresh.creation_time;
        times.last_modification_time = fresh.last_modification_time;
        times.last_access_time = fresh.last_access_time;
        times.location_changed = fresh.location_changed;
        times.usage_count = Some(0);
        if times.expiry_time.is_none() {
            times.expiry_time = fresh.expiry_time;
        }
        let copy = Entry {
            uuid: Some(id),
            times: Some(times),
            history: None,
            previous_parent_group: None,
            ..original.clone()
        };
        g.entries.insert(at + 1, copy);
        Ok(id)
    }
}
