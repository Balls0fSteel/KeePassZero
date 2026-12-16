//! Changing a vault (M2): create a database, add, change, move and delete groups and
//! entries, attachments, history, recycle bin, database settings.
//!
//! No clock (D6): every change takes `now`. Every change to an entry first copies the
//! entry into its history (one copy per [`Vault::edit_entry`] call), then trims history to
//! the limits in `Meta`. Times use the KDBX 4 encoding.

use kpz_kdbx::crypto::cipher::Cipher;
use kpz_kdbx::crypto::kdf::Kdf;
use kpz_kdbx::header::Compression;
use kpz_kdbx::secret::SecretBytes;

use crate::time::Timestamp;
use crate::tree::{EditError, FieldValue};
use crate::uuid::Uuid;
use crate::vault::Vault;

/// Settings for a new database (KDBX.md, "New databases").
#[derive(Debug)]
pub struct NewDatabase {
    /// Database name; also the root group's name.
    pub name: String,
    pub cipher: Cipher,
    pub kdf: Kdf,
    pub compression: Compression,
}

/// One change to an entry. A list of them is applied as one edit (one history copy).
#[derive(Debug)]
pub enum EntryChange {
    /// Add or replace a field.
    SetField {
        name: String,
        value: FieldValue,
    },
    /// Remove a custom field (standard fields cannot be removed: set them empty).
    RemoveField(String),
    /// Add or replace an attachment.
    SetAttachment {
        name: String,
        data: SecretBytes,
        protected: bool,
    },
    RemoveAttachment(String),
    /// Raw tags string (`;` or `,` separated); `None` removes the element.
    SetTags(Option<String>),
    /// `None` clears expiry.
    SetExpiry(Option<Timestamp>),
}

/// What a delete did.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Deletion {
    /// Moved into the recycle bin (created on first use when the bin is enabled).
    MovedToRecycleBin,
    /// Removed for good, with a `DeletedObject` record for each removed entry and group.
    Removed,
}

impl Vault {
    /// A new, empty KDBX 4.1 database (KDBX.md "New databases").
    pub fn create(db: NewDatabase, now: Timestamp) -> Result<Vault, EditError> {
        let _ = (db, now);
        unimplemented!("M2 edit")
    }

    /// Add a group under `parent`; returns its UUID.
    pub fn add_group(&mut self, parent: &Uuid, name: &str, now: Timestamp) -> Result<Uuid, EditError> {
        let _ = (parent, name, now);
        unimplemented!("M2 edit")
    }

    pub fn rename_group(&mut self, group: &Uuid, name: &str, now: Timestamp) -> Result<(), EditError> {
        let _ = (group, name, now);
        unimplemented!("M2 edit")
    }

    /// Add an entry with the five standard fields, empty; returns its UUID.
    pub fn add_entry(&mut self, group: &Uuid, now: Timestamp) -> Result<Uuid, EditError> {
        let _ = (group, now);
        unimplemented!("M2 edit")
    }

    /// Apply `changes` to one entry as one edit.
    pub fn edit_entry(
        &mut self,
        entry: &Uuid,
        changes: Vec<EntryChange>,
        now: Timestamp,
    ) -> Result<(), EditError> {
        let _ = (entry, changes, now);
        unimplemented!("M2 edit")
    }

    pub fn move_entry(&mut self, entry: &Uuid, to: &Uuid, now: Timestamp) -> Result<(), EditError> {
        let _ = (entry, to, now);
        unimplemented!("M2 edit")
    }

    pub fn move_group(&mut self, group: &Uuid, to: &Uuid, now: Timestamp) -> Result<(), EditError> {
        let _ = (group, to, now);
        unimplemented!("M2 edit")
    }

    /// Delete an entry: into the recycle bin when enabled and the entry is not already in
    /// it, else for good.
    pub fn delete_entry(&mut self, entry: &Uuid, now: Timestamp) -> Result<Deletion, EditError> {
        let _ = (entry, now);
        unimplemented!("M2 edit")
    }

    /// Delete a group with its contents, by the same rule as [`Vault::delete_entry`].
    pub fn delete_group(&mut self, group: &Uuid, now: Timestamp) -> Result<Deletion, EditError> {
        let _ = (group, now);
        unimplemented!("M2 edit")
    }

    /// Remove everything in the recycle bin for good.
    pub fn empty_recycle_bin(&mut self, now: Timestamp) -> Result<(), EditError> {
        let _ = now;
        unimplemented!("M2 edit")
    }

    /// Change the KDF (a new seed comes with the new parameters).
    pub fn set_kdf(&mut self, kdf: Kdf, now: Timestamp) {
        let _ = (kdf, now);
        unimplemented!("M2 edit")
    }

    pub fn set_cipher(&mut self, cipher: Cipher, now: Timestamp) {
        let _ = (cipher, now);
        unimplemented!("M2 edit")
    }

    pub fn set_compression(&mut self, compression: Compression, now: Timestamp) {
        let _ = (compression, now);
        unimplemented!("M2 edit")
    }

    /// Record that the credentials changed (`Meta/MasterKeyChanged`). The new key itself is
    /// passed to the next save.
    pub fn credentials_changed(&mut self, now: Timestamp) {
        let _ = now;
        unimplemented!("M2 edit")
    }
}
