//! The `Vault` object: one open database behind a mutex.
//!
//! Swift wraps each `Vault` in an actor and calls it off the main thread; the mutex only
//! makes the object safe to share, it is not a concurrency design. A poisoned mutex (a
//! panic inside a call, which release builds turn into an abort anyway) gives `Internal`,
//! never a panic across the FFI; `lock` still clears it.

use std::collections::HashMap;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use kpz_kdbx::CompositeKey;

use crate::cancel::CancelToken;
use crate::command::{Command, Credentials, EntryEdit, kdf, timestamp, uuid};
use crate::error::VaultError;
use crate::records::{
    ApplyResult, DEFAULT_KDF, EntryDetail, EntrySummary, GroupInfo, MatchOptions, MergeReport,
    NewVaultSettings, OtpCode, SaveOptions, SearchOptions, UrlMatch, VaultInfo,
};
use crate::records::{CipherKind, CompressionKind};

struct State {
    vault: kpz_core::Vault,
    /// The key the next save encrypts with.
    key: CompositeKey,
    /// Moves on with every change (`apply`, a merge that changed something).
    revision: u64,
}

/// One open database. Every call after `lock` fails with `Locked`.
#[derive(uniffi::Object)]
pub struct Vault {
    state: Mutex<Option<State>>,
}

impl std::fmt::Debug for Vault {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Vault")
            .field("locked", &self.is_locked())
            .finish_non_exhaustive()
    }
}

impl Vault {
    fn new(vault: kpz_core::Vault, key: CompositeKey) -> Arc<Self> {
        Arc::new(Vault {
            state: Mutex::new(Some(State {
                vault,
                key,
                revision: 0,
            })),
        })
    }

    /// Open with or without a cancel token.
    fn open_with(
        bytes: &[u8],
        key: &CompositeKey,
        cancel: Option<&CancelToken>,
    ) -> Result<kpz_core::Vault, VaultError> {
        Ok(match cancel {
            Some(c) => kpz_core::Vault::open_cancellable(bytes, key, &c.0)?,
            None => kpz_core::Vault::open(bytes, key)?,
        })
    }

    fn guard(&self) -> Result<MutexGuard<'_, Option<State>>, VaultError> {
        self.state.lock().map_err(|_| VaultError::Internal)
    }

    fn with<T>(&self, f: impl FnOnce(&State) -> Result<T, VaultError>) -> Result<T, VaultError> {
        let guard = self.guard()?;
        f(guard.as_ref().ok_or(VaultError::Locked)?)
    }

    fn with_mut<T>(&self, f: impl FnOnce(&mut State) -> Result<T, VaultError>) -> Result<T, VaultError> {
        let mut guard = self.guard()?;
        f(guard.as_mut().ok_or(VaultError::Locked)?)
    }
}

#[uniffi::export]
impl Vault {
    /// Decrypt and read `bytes` (a KDBX 3.1 or 4.x file) with `credentials`. Runs the KDF:
    /// call it off the main thread. Cancelling `cancel` ends it with `Cancelled`.
    #[uniffi::constructor(default(cancel = None))]
    pub fn open(
        bytes: Vec<u8>,
        credentials: Credentials,
        cancel: Option<Arc<CancelToken>>,
    ) -> Result<Arc<Self>, VaultError> {
        let key = credentials.into_key()?;
        let vault = Vault::open_with(&bytes, &key, cancel.as_deref())?;
        Ok(Vault::new(vault, key))
    }

    /// A new, empty KDBX 4.1 database. Nothing is written until `save`.
    #[uniffi::constructor]
    pub fn create(
        settings: NewVaultSettings,
        credentials: Credentials,
        now_unix: i64,
    ) -> Result<Arc<Self>, VaultError> {
        let now = timestamp(now_unix)?;
        let key = credentials.into_key()?;
        if key.is_empty() {
            return Err(VaultError::NoCredentials);
        }
        let db = kpz_core::NewDatabase {
            name: settings.name,
            cipher: settings.cipher.unwrap_or(CipherKind::ChaCha20).into(),
            kdf: kdf(settings.kdf.unwrap_or(DEFAULT_KDF))?,
            compression: settings.compression.unwrap_or(CompressionKind::Gzip).into(),
        };
        let vault = kpz_core::Vault::create(db, now)?;
        Ok(Vault::new(vault, key))
    }

    pub fn info(&self) -> Result<VaultInfo, VaultError> {
        self.with(|s| Ok(VaultInfo::of(&s.vault)))
    }

    /// Every group in tree order (root first, depth-first).
    pub fn groups(&self) -> Result<Vec<GroupInfo>, VaultError> {
        self.with(|s| Ok(s.vault.group_snapshots().iter().map(GroupInfo::from).collect()))
    }

    /// Entries matching `query` in document order; an empty query lists every entry (the
    /// recycle bin's only with `include_recycle_bin`).
    pub fn entries(&self, query: String, options: SearchOptions) -> Result<Vec<EntrySummary>, VaultError> {
        self.with(|s| {
            // An empty query matches every entry the options allow.
            let hits = s.vault.search(&query, &(&options).into());
            let all: HashMap<kpz_core::Uuid, EntrySummary> = s
                .vault
                .entry_snapshots(true)
                .iter()
                .map(|e| (e.uuid, EntrySummary::from(e)))
                .collect();
            Ok(hits.iter().filter_map(|id| all.get(id).cloned()).collect())
        })
    }

    pub fn entry(&self, id: String) -> Result<EntryDetail, VaultError> {
        let id = uuid(&id)?;
        self.with(|s| {
            s.vault
                .entry_snapshot(&id)
                .map(|e| EntryDetail::from(&e))
                .ok_or(VaultError::NotFound)
        })
    }

    /// The value of one field, as stored (references unresolved). An explicit reveal: the
    /// caller holds the bytes as briefly as the action needs.
    pub fn reveal(&self, id: String, field: String) -> Result<Vec<u8>, VaultError> {
        let id = uuid(&id)?;
        self.with(|s| {
            let value = s.vault.reveal(&id, &field).ok_or(VaultError::NotFound)?;
            Ok(value.as_str().as_bytes().to_vec())
        })
    }

    /// The value of one field with field references and placeholders resolved.
    pub fn resolve(&self, id: String, field: String) -> Result<Vec<u8>, VaultError> {
        let id = uuid(&id)?;
        self.with(|s| {
            let value = s.vault.resolve(&id, &field).ok_or(VaultError::NotFound)?;
            Ok(value.as_str().as_bytes().to_vec())
        })
    }

    /// An attachment's bytes.
    pub fn attachment(&self, id: String, name: String) -> Result<Vec<u8>, VaultError> {
        let id = uuid(&id)?;
        self.with(|s| {
            s.vault
                .attachment_data(&id, &name)
                .map(|d| d.as_bytes().to_vec())
                .ok_or(VaultError::NotFound)
        })
    }

    /// Whether a value set for `field` on entry `id` would be stored protected (the
    /// default of the protect toggle in an editor).
    pub fn should_protect(&self, id: String, field: String) -> Result<bool, VaultError> {
        let id = uuid(&id)?;
        self.with(|s| Ok(s.vault.should_protect(&id, &field)))
    }

    /// The current one-time code of entry `id`; `nil` when it has no OTP settings.
    pub fn totp(&self, id: String, now_unix: i64) -> Result<Option<OtpCode>, VaultError> {
        let id = uuid(&id)?;
        let now = timestamp(now_unix)?;
        self.with(|s| {
            if s.vault.entry(&id).is_none() {
                return Err(VaultError::NotFound);
            }
            Ok(s.vault.otp(&id, now)?.map(|c| OtpCode {
                code: c.code.as_str().to_owned(),
                period: c.period,
                remaining: c.remaining,
            }))
        })
    }

    /// Entries whose URLs match `url`, best match first.
    pub fn match_url(&self, url: String, options: MatchOptions) -> Result<Vec<UrlMatch>, VaultError> {
        self.with(|s| {
            Ok(s.vault
                .match_url(&url, &(&options).into())
                .iter()
                .map(UrlMatch::from)
                .collect())
        })
    }

    /// Perform one edit. A refused edit changes nothing and keeps the revision.
    pub fn apply(&self, command: Command, now_unix: i64) -> Result<ApplyResult, VaultError> {
        let now = timestamp(now_unix)?;
        self.with_mut(|s| {
            let mut created = None;
            let mut deletion = None;
            let v = &mut s.vault;
            match command {
                Command::AddGroup { parent_id, name } => {
                    created = Some(v.add_group(&uuid(&parent_id)?, &name, now)?);
                }
                Command::RenameGroup { group_id, name } => v.rename_group(&uuid(&group_id)?, &name, now)?,
                Command::MoveGroup {
                    group_id,
                    to_parent_id,
                } => v.move_group(&uuid(&group_id)?, &uuid(&to_parent_id)?, now)?,
                Command::DeleteGroup { group_id } => {
                    deletion = Some(v.delete_group(&uuid(&group_id)?, now)?);
                }
                Command::AddEntry { group_id } => {
                    created = Some(v.add_entry(&uuid(&group_id)?, now)?);
                }
                Command::EditEntry { entry_id, changes } => {
                    let id = uuid(&entry_id)?;
                    let changes = changes
                        .into_iter()
                        .map(|c: EntryEdit| c.into_change(|name| v.should_protect(&id, name)))
                        .collect::<Result<Vec<_>, _>>()?;
                    v.edit_entry(&id, changes, now)?;
                }
                Command::MoveEntry {
                    entry_id,
                    to_group_id,
                } => {
                    v.move_entry(&uuid(&entry_id)?, &uuid(&to_group_id)?, now)?;
                }
                Command::DeleteEntry { entry_id } => {
                    deletion = Some(v.delete_entry(&uuid(&entry_id)?, now)?);
                }
                Command::EmptyRecycleBin => v.empty_recycle_bin(now)?,
                Command::SetKdf { kdf: settings } => v.set_kdf(kdf(settings)?, now),
                Command::SetCipher { cipher } => v.set_cipher(cipher.into(), now),
                Command::SetCompression { compression } => v.set_compression(compression.into(), now),
                Command::ChangeCredentials { credentials } => {
                    let key = credentials.into_key()?;
                    if key.is_empty() {
                        return Err(VaultError::NoCredentials);
                    }
                    v.credentials_changed(now);
                    s.key = key;
                }
            }
            s.revision = s.revision.saturating_add(1);
            Ok(ApplyResult {
                revision: s.revision,
                created_id: created.map(|u| u.to_string()),
                deletion: deletion.map(Into::into),
            })
        })
    }

    /// Serialize and encrypt as KDBX 4.1. Before the bytes replace a file, write them to a
    /// temporary file, read them back and pass them to `verify_saved` (D11) with no edit in
    /// between. Cancelling `cancel` ends the key derivation with `Cancelled`.
    #[uniffi::method(default(cancel = None))]
    pub fn save(
        &self,
        options: SaveOptions,
        cancel: Option<Arc<CancelToken>>,
    ) -> Result<Vec<u8>, VaultError> {
        self.with(|s| {
            let opts = kpz_core::VaultSaveOptions {
                kdbx: kpz_kdbx::SaveOptions {
                    renew_kdf_seed: options.renew_kdf_seed,
                },
                allow_upgrade: options.allow_upgrade,
            };
            Ok(match &cancel {
                Some(c) => s.vault.save_cancellable(&s.key, &opts, &c.0)?,
                None => s.vault.save(&s.key, &opts)?,
            })
        })
    }

    /// Check that `bytes` (a saved file, read back) open with this vault's key to exactly
    /// this vault. `SaveFailed` when they do not; `Cancelled` when `cancel` stopped the key
    /// derivation (nothing was checked: the file must not replace the old one).
    #[uniffi::method(default(cancel = None))]
    pub fn verify_saved(&self, bytes: Vec<u8>, cancel: Option<Arc<CancelToken>>) -> Result<(), VaultError> {
        self.with(|s| {
            let result = match &cancel {
                Some(c) => s.vault.verify_saved_cancellable(&bytes, &s.key, &c.0),
                None => s.vault.verify_saved(&bytes, &s.key),
            };
            result.map_err(|e| match e {
                kpz_core::SaveError::Kdbx(kpz_kdbx::Error::Cancelled) => VaultError::Cancelled,
                // Bytes that do not open are a failed save, not a wrong password.
                kpz_core::SaveError::Kdbx(_) => VaultError::SaveFailed,
                other => other.into(),
            })
        })
    }

    /// Merge another copy of the database (the file as it is now on disk) into this one.
    /// `other_credentials`: `nil` to open it with this vault's key. The key this vault
    /// saves with does not change; use `ChangeCredentials` to adopt new ones. Cancelling
    /// `cancel` ends the key derivation with `Cancelled` and changes nothing.
    #[uniffi::method(default(cancel = None))]
    pub fn merge(
        &self,
        other_bytes: Vec<u8>,
        other_credentials: Option<Credentials>,
        now_unix: i64,
        cancel: Option<Arc<CancelToken>>,
    ) -> Result<MergeReport, VaultError> {
        let now = timestamp(now_unix)?;
        let other_key = other_credentials.map(Credentials::into_key).transpose()?;
        self.with_mut(|s| {
            let key = other_key.as_ref().unwrap_or(&s.key);
            let other = Vault::open_with(&other_bytes, key, cancel.as_deref())?;
            let report = s.vault.merge(&other, now)?;
            if report.changed() {
                s.revision = s.revision.saturating_add(1);
            }
            Ok(MergeReport::of(&report, s.revision))
        })
    }

    /// The current revision: 0 after open or create, one more per change.
    pub fn revision(&self) -> Result<u64, VaultError> {
        self.with(|s| Ok(s.revision))
    }

    /// Drop the decrypted database and the key. Every later call fails with `Locked`.
    pub fn lock(&self) {
        let mut guard = self.state.lock().unwrap_or_else(PoisonError::into_inner);
        *guard = None;
    }

    pub fn is_locked(&self) -> bool {
        self.state
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .is_none()
    }
}
