//! Saving a vault (M2): the model back to a KDBX 4.1 container (D4), and the check that
//! saved bytes open to the same vault (D11, SECURITY_DESIGN.md "Saving" step 3).

use kpz_kdbx::header::Version;
use kpz_kdbx::{CancelToken, CompositeKey, DerivedKey, Kdbx, SaveOptions};

use crate::edit::GENERATOR;
use crate::model::{Attachment, CustomData, Entry, Group, KeePassFile, Times};
use crate::time::Time;
use crate::uuid::Uuid;
use crate::vault::{V3Binary, Vault};

/// Why a save was refused or failed. Holds no content.
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub enum SaveError {
    /// The vault was read from KDBX 3.1 and the caller did not allow the upgrade to 4.1
    /// (KDBX.md: "after the user agrees").
    UpgradeNotAllowed,
    /// The saved bytes did not open, or opened to different counts.
    VerifyFailed,
    /// KDBX 3.1 attachments that cannot be converted to KDBX 4.1 without loss (one did not
    /// decode, or `Meta/Binaries` holds content we do not know).
    CannotConvertPool,
    Kdbx(kpz_kdbx::Error),
}

impl std::fmt::Display for SaveError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            SaveError::UpgradeNotAllowed => f.write_str("saving converts this KDBX 3.1 database to KDBX 4.1"),
            SaveError::VerifyFailed => f.write_str("the saved database did not read back the same"),
            SaveError::CannotConvertPool => {
                f.write_str("the KDBX 3.1 attachments cannot be converted to KDBX 4.1 without loss")
            }
            SaveError::Kdbx(e) => e.fmt(f),
        }
    }
}

impl std::error::Error for SaveError {}

impl From<kpz_kdbx::Error> for SaveError {
    fn from(e: kpz_kdbx::Error) -> Self {
        SaveError::Kdbx(e)
    }
}

/// Choices for [`Vault::save`].
#[derive(Debug, Clone, Default)]
pub struct VaultSaveOptions {
    pub kdbx: SaveOptions,
    /// Allow saving a vault read from KDBX 3.1 (it is always written as 4.1).
    pub allow_upgrade: bool,
}

impl Vault {
    /// Read from a format older than KDBX 4: a save converts it to 4.1.
    pub fn needs_upgrade(&self) -> bool {
        self.header.version.major < 4
    }

    /// The vault as a KDBX 4.1 container, ready for [`kpz_kdbx::save`]: times in the KDBX 4
    /// encoding, binaries in the inner header with references by index, `Meta/HeaderHash`
    /// and `Meta/Binaries` removed, `Meta/Generator` naming this app; everything else as
    /// read (D4).
    pub fn to_kdbx4(&self) -> Kdbx {
        let v = self.converted();
        Kdbx {
            document: v.to_document(),
            header: v.header,
            inner_header: v.inner_header,
        }
    }

    /// Serialize and encrypt as KDBX 4.1.
    pub fn save(&self, key: &CompositeKey, options: &VaultSaveOptions) -> Result<Vec<u8>, SaveError> {
        self.save_with(key, options, None)
    }

    /// [`Vault::save`] whose key derivation stops with
    /// `SaveError::Kdbx(kpz_kdbx::Error::Cancelled)` once `cancel` is cancelled.
    pub fn save_cancellable(
        &self,
        key: &CompositeKey,
        options: &VaultSaveOptions,
        cancel: &CancelToken,
    ) -> Result<Vec<u8>, SaveError> {
        self.save_with(key, options, Some(cancel))
    }

    /// The refusals of a save that do not depend on the key: `UpgradeNotAllowed` and
    /// `CannotConvertPool`. Lets a caller fail before it runs the KDF.
    pub fn check_savable(&self, allow_upgrade: bool) -> Result<(), SaveError> {
        if self.needs_upgrade() && !allow_upgrade {
            return Err(SaveError::UpgradeNotAllowed);
        }
        if !self.pool_convertible() {
            return Err(SaveError::CannotConvertPool);
        }
        Ok(())
    }

    /// Serialize and encrypt as KDBX 4.1 with a key derived beforehand (see
    /// [`kpz_kdbx::save_derived`]): the file gets that key's KDF and seed, and no KDF runs.
    pub fn save_derived(&self, key: &DerivedKey, allow_upgrade: bool) -> Result<Vec<u8>, SaveError> {
        self.check_savable(allow_upgrade)?;
        Ok(kpz_kdbx::save_derived(&self.to_kdbx4(), key)?)
    }

    fn save_with(
        &self,
        key: &CompositeKey,
        options: &VaultSaveOptions,
        cancel: Option<&CancelToken>,
    ) -> Result<Vec<u8>, SaveError> {
        self.check_savable(options.allow_upgrade)?;
        let kdbx = self.to_kdbx4();
        Ok(match cancel {
            Some(c) => kpz_kdbx::save_cancellable(&kdbx, key, &options.kdbx, c)?,
            None => kpz_kdbx::save(&kdbx, key, &options.kdbx)?,
        })
    }

    /// Open `bytes` with `key` and check they hold this vault: same counts, same entry and
    /// group UUIDs. For the safe-save sequence (D11).
    ///
    /// Counts, UUIDs, the whole document and the attachments are compared with this vault
    /// as a save writes it ([`Vault::to_kdbx4`]):
    /// binaries added since the file was read and no longer referenced are not written.
    pub fn verify_saved(&self, bytes: &[u8], key: &CompositeKey) -> Result<(), SaveError> {
        self.verify_opened(&Vault::open(bytes, key)?)
    }

    /// [`Vault::verify_saved`] whose key derivation stops with
    /// `SaveError::Kdbx(kpz_kdbx::Error::Cancelled)` once `cancel` is cancelled.
    pub fn verify_saved_cancellable(
        &self,
        bytes: &[u8],
        key: &CompositeKey,
        cancel: &CancelToken,
    ) -> Result<(), SaveError> {
        self.verify_opened(&Vault::open_cancellable(bytes, key, cancel)?)
    }

    /// The check of [`Vault::verify_saved`] on saved bytes the caller opened itself (for
    /// example with [`Vault::open_with_cache`], with the key the save derived).
    pub fn verify_opened(&self, saved: &Vault) -> Result<(), SaveError> {
        let expected = self.converted();
        if saved.counts() != expected.counts() || saved.ids() != expected.ids() {
            return Err(SaveError::VerifyFailed);
        }
        // Content, not only structure: the whole document (every value, history version,
        // deletion record and element of other apps) and every attachment's bytes and
        // flags must read back as written.
        let binaries = |v: &Vault| {
            v.inner_header
                .as_ref()
                .map(|ih| {
                    ih.binaries
                        .iter()
                        .map(|b| (b.flags, b.data.clone()))
                        .collect::<Vec<_>>()
                })
                .unwrap_or_default()
        };
        if saved.to_document() != expected.to_document() || binaries(saved) != binaries(&expected) {
            return Err(SaveError::VerifyFailed);
        }
        Ok(())
    }

    /// Group and entry UUIDs (current objects), each list sorted.
    fn ids(&self) -> (Vec<Option<Uuid>>, Vec<Option<Uuid>>) {
        let mut groups: Vec<Option<Uuid>> = self.groups().iter().map(|g| g.group.uuid).collect();
        let mut entries: Vec<Option<Uuid>> = self.entries(true).iter().map(|e| e.entry.uuid).collect();
        groups.sort();
        entries.sort();
        (groups, entries)
    }

    /// A copy of this vault converted to KDBX 4.1 form (see [`Vault::to_kdbx4`]).
    fn converted(&self) -> Vault {
        let mut v = Vault {
            header: self.header.clone(),
            inner_header: self.inner_header.clone(),
            file: self.file.clone(),
            v3_pool: self
                .v3_pool
                .iter()
                .map(|b| V3Binary {
                    id: b.id.clone(),
                    data: b.data.clone(),
                })
                .collect(),
            pool_original: self.pool_original,
            key: self.key.clone(),
        };
        v.ensure_kdbx4_pool();
        v.drop_unused_binaries();
        v.refs_from_pool_index();
        times_file(&mut v.file);
        if let Some(m) = v.file.meta.as_mut() {
            m.header_hash = None;
            m.binaries = None;
            m.generator = Some(GENERATOR.to_owned());
        }
        v.header.version = Version { major: 4, minor: 1 };
        // KDBX 3.1 records that have no place in a 4.1 header.
        v.header.stream_start_bytes = None;
        v.header.inner_stream = None;
        v
    }

    /// Write every resolved attachment's `Ref` from its pool index, so a reference can
    /// never point at another binary than the one the model holds.
    fn refs_from_pool_index(&mut self) {
        for_each_attachment(&mut self.file.root.group, &mut |a| {
            if let Some(i) = a.pool_index {
                a.value_attrs.retain(|(k, _)| k != "Ref");
                a.value_attrs.push(("Ref".to_owned(), i.to_string()));
            }
        });
    }

    /// Drop binaries added since the file was read (index >= `pool_original`) that no
    /// entry or history version refers to, and renumber the references. Binaries present
    /// when the file was read stay even when unreferenced (D4).
    fn drop_unused_binaries(&mut self) {
        let Some(ih) = self.inner_header.as_mut() else {
            return;
        };
        let mut used = vec![false; ih.binaries.len()];
        for_each_attachment(&mut self.file.root.group, &mut |a| {
            if let Some(slot) = a.pool_index.and_then(|i| used.get_mut(i)) {
                *slot = true;
            }
        });
        let mut map: Vec<Option<usize>> = Vec::with_capacity(used.len());
        let mut next = 0;
        for (i, u) in used.iter().enumerate() {
            if *u || i < self.pool_original {
                map.push(Some(next));
                next += 1;
            } else {
                map.push(None);
            }
        }
        if next == used.len() {
            return;
        }
        let mut i = 0;
        ih.binaries.retain(|_| {
            let keep = map.get(i).copied().flatten().is_some();
            i += 1;
            keep
        });
        for_each_attachment(&mut self.file.root.group, &mut |a| {
            let Some(new) = a.pool_index.and_then(|i| map.get(i).copied().flatten()) else {
                return;
            };
            if a.pool_index != Some(new) {
                a.pool_index = Some(new);
                for (k, v) in &mut a.value_attrs {
                    if k == "Ref" {
                        *v = new.to_string();
                    }
                }
            }
        });
    }
}

fn for_each_attachment(g: &mut Group, f: &mut dyn FnMut(&mut Attachment)) {
    fn entry(e: &mut Entry, f: &mut dyn FnMut(&mut Attachment)) {
        e.attachments.iter_mut().for_each(&mut *f);
        if let Some(h) = &mut e.history {
            for old in &mut h.entries {
                entry(old, f);
            }
        }
    }
    for e in &mut g.entries {
        entry(e, f);
    }
    for c in &mut g.groups {
        for_each_attachment(c, f);
    }
}

// ---------------------------------------------------------------- times to KDBX 4 form

/// A parsed time in the KDBX 4 encoding; an unparsed one stays as read.
fn t4(t: &mut Option<Time>) {
    if let Some(ts) = t.as_ref().and_then(Time::value) {
        *t = Some(Time::kdbx4(ts));
    }
}

fn times_times(t: &mut Option<Times>) {
    if let Some(t) = t {
        t4(&mut t.last_modification_time);
        t4(&mut t.creation_time);
        t4(&mut t.last_access_time);
        t4(&mut t.expiry_time);
        t4(&mut t.location_changed);
    }
}

fn times_custom_data(d: &mut Option<CustomData>) {
    if let Some(d) = d {
        for i in &mut d.items {
            t4(&mut i.last_modification_time);
        }
    }
}

pub(crate) fn times_entry(e: &mut Entry) {
    times_times(&mut e.times);
    times_custom_data(&mut e.custom_data);
    if let Some(h) = &mut e.history {
        h.entries.iter_mut().for_each(times_entry);
    }
}

fn times_group(g: &mut Group) {
    times_times(&mut g.times);
    times_custom_data(&mut g.custom_data);
    g.entries.iter_mut().for_each(times_entry);
    g.groups.iter_mut().for_each(times_group);
}

fn times_file(f: &mut KeePassFile) {
    if let Some(m) = &mut f.meta {
        t4(&mut m.settings_changed);
        t4(&mut m.database_name_changed);
        t4(&mut m.database_description_changed);
        t4(&mut m.default_user_name_changed);
        t4(&mut m.master_key_changed);
        t4(&mut m.recycle_bin_changed);
        t4(&mut m.entry_templates_group_changed);
        if let Some(icons) = &mut m.custom_icons {
            for i in &mut icons.icons {
                t4(&mut i.last_modification_time);
            }
        }
        times_custom_data(&mut m.custom_data);
    }
    times_group(&mut f.root.group);
    if let Some(d) = &mut f.root.deleted_objects {
        for o in &mut d.objects {
            t4(&mut o.deletion_time);
        }
    }
}
