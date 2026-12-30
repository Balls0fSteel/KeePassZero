//! The `Vault` object: one open database behind a mutex.
//!
//! Swift wraps each `Vault` in an actor and calls it off the main thread; the mutex only
//! makes the object safe to share, it is not a concurrency design. A poisoned mutex (a
//! panic inside a call, which release builds turn into an abort anyway) gives `Internal`,
//! never a panic across the FFI; `lock` still clears it.
//!
//! **The KDF runs outside the mutex.** `save`, `verify_saved` and `merge` take what they
//! need under the lock (a copy of the key, the KDF to use), release it, run the KDF and
//! decrypt or encrypt as far as that needs no vault, then take the lock again. So `lock`
//! returns at once while a KDF runs; it also cancels that KDF (an internal token every
//! derivation listens to), and the call returns `Locked` with what it derived wiped.
//! `save` serializes the vault as it is when it takes the lock the second time (edits made
//! meanwhile are included); if the credentials or KDF settings changed meanwhile it starts
//! again.
//!
//! **Transformed keys are kept** (D20): the key that opened the file, and the one the last
//! save used until `verify_saved` accepts its bytes. `verify_saved` and `merge` use them
//! when the file's KDF fingerprint matches, so a save and its verification run the KDF
//! once, and quick unlock can store the key (`quick_unlock_material`).
//!
//! Key material (composite key, transformed keys) lives in a page locked in RAM where the
//! system allows ([`crate::locked`]).

use kpz_hwkey::HwKeyError;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use kpz_kdbx::crypto::kdf::Kdf;
use kpz_kdbx::secret::{Key32, SecretBytes};
use kpz_kdbx::{CachedKey, CompositeKey, DerivedKey};

use crate::cancel::CancelToken;
use crate::command::{Command, CommandKind, Credentials, EntryEdit, GroupEdit, kdf, timestamp, uuid};
use crate::error::VaultError;
use crate::hwkey::{Device, HardwareKey};
use crate::locked::{LockedKeys, Slot};
use crate::quick::Material;
use crate::records::{
    ApplyResult, CredentialIdentity, CustomIconInfo, DEFAULT_KDF, DatabaseSettings, DeletionKind,
    EntryDetail, EntrySummary, GroupInfo, HistoryComparison, HistoryVersion, MatchOptions, MergeReport,
    NewVaultSettings, OtpCode, PasskeyAssertion, PasskeyInfo, PasskeyRegistration, SaveOptions,
    SearchOptions, TagInfo, UndoState, UnlockPath, UrlMatch, VaultInfo,
};
use crate::records::{CipherKind, CompressionKind};
use crate::tools::OneTimeCodeSettings;
use crate::undo::History;

/// A hardware-key database's session: the device, and how many base parts (password, key
/// file; at most 2) sit in the `BaseA` and `BaseB` slots. The base parts are the composite
/// key WITHOUT the device's response: every save asks the device again for the renewed KDF
/// seed (D18), so the stored `Composite` slot is only good for the KDF `composite_fp` names.
struct HwState {
    device: Arc<dyn HardwareKey>,
    parts: usize,
    /// Fingerprint of the KDF whose response is in the `Composite` slot.
    composite_fp: Option<[u8; 32]>,
    /// The open-time answer (keyed hash) the device must repeat before the first save, so a
    /// different or non-deterministic device cannot silently re-key the file. `None` for a
    /// database created in this session until its first save.
    proof: Option<Arc<kpz_hwkey::OpenProof>>,
    /// The proof has been checked (or just made) and no device error happened since. Shared
    /// with the snapshots, because a desktop save asks through one and then drops it: after
    /// an error there, the next save (from this vault again) has to check too.
    proof_checked: Arc<AtomicBool>,
}

/// The hashed password and key-file parts of `credentials`, in composition order.
fn base_parts(credentials: &Credentials) -> Result<Vec<Key32>, VaultError> {
    let mut parts = Vec::with_capacity(2);
    if let Some(p) = &credentials.password {
        parts.push(kpz_kdbx::keys::password_part(p.as_bytes()));
    }
    if let Some(k) = &credentials.key_file {
        parts.push(kpz_kdbx::keys::key_file_part(k.as_bytes())?);
    }
    Ok(parts)
}

/// Refuse a KeePass database as the key file of a database. Every save changes it, and the
/// open one would replace itself by the save that takes it as its key: nothing opens it then.
/// Unlocking with one still works.
fn new_key_file(credentials: &Credentials) -> Result<(), VaultError> {
    let start = credentials.key_file.as_ref().and_then(|k| k.as_bytes().get(..4));
    if start == Some(&[0x03, 0xD9, 0xA2, 0x9A]) {
        return Err(VaultError::InvalidKeyFile);
    }
    Ok(())
}

fn base_key(parts: &[Key32]) -> CompositeKey {
    parts
        .iter()
        .fold(CompositeKey::new(), |key, p| key.with_part(p.clone()))
}

/// How often `save` starts again when the credentials or KDF settings change while its KDF
/// runs, before it gives up with `Internal`.
const SAVE_ATTEMPTS: usize = 3;

pub(crate) struct State {
    pub(crate) vault: kpz_core::Vault,
    /// The composite key (always), the file's transformed key (valid with `file_kdf`) and
    /// the last save's (valid with `pending_kdf`).
    keys: LockedKeys,
    /// No password, key file or other part: saving is refused (anyone could open it).
    key_empty: bool,
    /// The KDF of the file the `File` key opens. `None` when there is no such file: a new
    /// vault, or credentials changed and not yet saved and verified.
    file_kdf: Option<Kdf>,
    /// The KDF of the bytes the last `save` returned, until `verify_saved` accepts them.
    pending_kdf: Option<Kdf>,
    /// The `Old` key is set (never for a database that had a hardware key).
    has_old_key: bool,
    /// The composite key opens the file on disk, not only bytes that were verified.
    key_in_file: bool,
    /// The revision and key epoch that `verify_saved` accepted last, and the
    /// ones the host subsequently confirmed replaced the database file.
    verified: Option<(u64, u64)>,
    written: Option<(u64, u64)>,
    /// The composite key is known to give the `File` key. Not after a quick unlock that
    /// skipped the KDF: the first save then checks it before it writes anything.
    composite_checked: bool,
    /// Moves on when the credentials or the KDF settings change.
    key_epoch: u64,
    /// Moves on with every change (`apply`, `undo`, `redo`, a merge that changed
    /// something).
    revision: u64,
    unlock: UnlockPath,
    /// Undo and redo snapshots (the `undo` module).
    history: History,
    /// Set for a database protected by a hardware key.
    hw: Option<HwState>,
    /// What the user allowed browsers until the lock, which drops it with everything else.
    pub(crate) browser_grants: crate::browser::Grants,
    /// The one entry awaiting a verified browser registration write. Never
    /// allow reconciliation to attach the key to a changed login.
    pub(crate) browser_registration: Option<crate::browser::PendingRegistration>,
}

impl State {
    /// Bind one browser account choice to this set of entries and credentials.
    pub(crate) fn passkey_revision(&self) -> (u64, u64) {
        (self.revision, self.key_epoch)
    }

    pub(crate) fn passkey_written(&self) -> bool {
        self.written == Some(self.passkey_revision())
    }

    /// A failed live edit can be removed entirely, including the new group.
    /// Never restore a snapshot across another edit, key change or merge.
    pub(crate) fn discard_registration(&mut self, before: (u64, u64)) -> Option<u64> {
        self.browser_registration = None;
        if self.passkey_revision() != (before.0.saturating_add(1), before.1) {
            return None;
        }
        self.vault = self.history.before_registration()?.clone();
        self.history.pop_undo()?;
        self.revision = self.revision.saturating_add(1);
        Some(self.revision)
    }

    fn check_registration_target(&self, disk: &kpz_core::Vault) -> Result<(), VaultError> {
        if let Some(pending) = &self.browser_registration {
            let before = self
                .history
                .before_registration()
                .ok_or(VaultError::MergeConflict)?;
            pending.check_merge(before, disk)?;
        }
        Ok(())
    }

    fn new(vault: kpz_core::Vault, key: &CompositeKey, unlock: UnlockPath) -> Self {
        let mut keys = LockedKeys::new();
        keys.set(Slot::Composite, &key.compose());
        State {
            vault,
            keys,
            key_empty: key.is_empty(),
            file_kdf: None,
            pending_kdf: None,
            has_old_key: false,
            key_in_file: false,
            verified: None,
            written: None,
            composite_checked: true,
            key_epoch: 0,
            revision: 0,
            unlock,
            history: History::default(),
            hw: None,
            browser_grants: Default::default(),
            browser_registration: None,
        }
    }

    /// Mark this session as hardware-key protected with these base parts.
    fn set_hw(
        &mut self,
        device: Arc<dyn HardwareKey>,
        parts: &[Key32],
        composite_fp: Option<[u8; 32]>,
        proof: Option<Arc<kpz_hwkey::OpenProof>>,
    ) {
        for (slot, part) in [Slot::BaseA, Slot::BaseB].into_iter().zip(parts) {
            self.keys.set(slot, part);
        }
        self.hw = Some(HwState {
            device,
            parts: parts.len().min(2),
            composite_fp,
            proof_checked: Arc::default(),
            proof,
        });
    }

    /// Adopt `key` as the composite key after a credential change: no file opens with it
    /// until a save is verified. The caller has checked everything that can fail.
    fn adopt_key(&mut self, key: &CompositeKey, now: kpz_core::Timestamp) {
        self.vault.credentials_changed(now);
        // A second change before the file is replaced keeps the first old key: that one
        // opens the file.
        if std::mem::take(&mut self.key_in_file) && self.hw.is_none() {
            let old = self.keys.get(Slot::Composite);
            self.keys.set(Slot::Old, &old);
            self.has_old_key = true;
        }
        self.keys.set(Slot::Composite, &key.compose());
        self.key_empty = false;
        self.file_kdf = None;
        self.pending_kdf = None;
        self.keys.clear(Slot::File);
        self.keys.clear(Slot::Pending);
        self.composite_checked = true;
        self.key_epoch = self.key_epoch.wrapping_add(1);
    }

    /// Copy `from`'s hardware-key state (device, base parts, composite fingerprint, open
    /// proof and whether it was checked) into this state. Not the composite key (the caller
    /// sets the one that fits) and not the transformed keys.
    #[cfg(feature = "desktop-edit")]
    fn carry_hw(&mut self, from: &State) {
        let Some(h) = &from.hw else { return };
        for (slot, _) in [Slot::BaseA, Slot::BaseB].into_iter().zip(0..h.parts) {
            self.keys.set(slot, &from.keys.get(slot));
        }
        self.hw = Some(HwState {
            device: h.device.clone(),
            parts: h.parts,
            composite_fp: h.composite_fp,
            proof: h.proof.clone(),
            proof_checked: h.proof_checked.clone(),
        });
    }

    /// The composite key without the device's response.
    fn hw_base(&self) -> CompositeKey {
        let mut key = CompositeKey::new();
        let n = self.hw.as_ref().map_or(0, |h| h.parts);
        for slot in [Slot::BaseA, Slot::BaseB].into_iter().take(n) {
            key = key.with_part(self.keys.get(slot));
        }
        key
    }

    fn opened(opened: kpz_core::OpenedVault, key: &CompositeKey, unlock: UnlockPath) -> Self {
        let mut s = State::new(opened.vault, key, unlock);
        s.keys.set(Slot::File, opened.key.transformed());
        s.file_kdf = Some(opened.key.kdf().clone());
        s.composite_checked = opened.kdf_ran;
        s.key_in_file = true;
        s
    }

    fn composite(&self) -> CompositeKey {
        CompositeKey::from_composed(self.keys.get(Slot::Composite))
    }

    /// The key of the file on disk while a changed key is not saved yet.
    fn old_composite(&self) -> Option<CompositeKey> {
        self.has_old_key
            .then(|| CompositeKey::from_composed(self.keys.get(Slot::Old)))
    }

    /// Copies of the kept transformed keys with their fingerprints, last save first.
    fn cached(&self) -> Vec<([u8; 32], Key32)> {
        let mut out = Vec::with_capacity(2);
        if let Some(k) = &self.pending_kdf {
            out.push((k.fingerprint(), self.keys.get(Slot::Pending)));
        }
        if let Some(k) = &self.file_kdf {
            out.push((k.fingerprint(), self.keys.get(Slot::File)));
        }
        out
    }
}

/// Give `to` the seed (AES-KDF) or salt (Argon2) of `from`, when both are the same family.
fn copy_seed(to: &mut Kdf, from: &Kdf) {
    match (to, from) {
        (Kdf::Aes { seed: a, .. }, Kdf::Aes { seed: b, .. }) => *a = *b,
        (Kdf::Argon2 { salt: a, .. }, Kdf::Argon2 { salt: b, .. }) => a.clone_from(b),
        _ => {}
    }
}

fn as_cached(keys: &[([u8; 32], Key32)]) -> Vec<CachedKey<'_>> {
    keys.iter()
        .map(|(fingerprint, transformed)| CachedKey {
            fingerprint,
            transformed,
        })
        .collect()
}

/// What a save takes from the vault before it releases the lock.
struct SavePlan {
    kdf: Kdf,
    composite: Key32,
    /// The file's key, reusable as it is (no new seed, same KDF).
    reuse: Option<Key32>,
    /// The file's KDF and key, when the composite key still has to be checked against it.
    check: Option<(Kdf, Key32)>,
    epoch: u64,
}

/// One open database. Every call after `lock` fails with `Locked`.
#[derive(uniffi::Object)]
pub struct Vault {
    state: Mutex<Option<State>>,
    /// Cancelled by `lock`: every KDF this vault runs listens to it.
    locked: kpz_kdbx::CancelToken,
}

impl std::fmt::Debug for Vault {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Vault")
            .field("locked", &self.is_locked())
            .finish_non_exhaustive()
    }
}

impl Vault {
    /// Recheck the user's password against this session, without opening another
    /// copy or changing anything. Use the actual file key even if a quick unlock
    /// skipped the KDF. A hardware key contributes a separate possession factor,
    /// so compare the base parts that are already held for that session.
    #[cfg(feature = "desktop-edit")]
    pub(crate) fn check_passkey_user(&self, credentials: Credentials) -> Result<bool, VaultError> {
        use subtle::ConstantTimeEq;
        if credentials.password.as_ref().is_none_or(|p| p.is_empty()) {
            return Ok(false);
        }
        let candidate = credentials.into_key()?.compose();
        let (kdf, expected, epoch) = self.with(|s| {
            let (kdf, key) = if s.hw.is_some() {
                (None, s.hw_base().compose())
            } else if let Some(kdf) = &s.file_kdf {
                (Some(kdf.clone()), s.keys.get(Slot::File))
            } else {
                // A new vault or a key change that has not been saved yet.
                (None, s.keys.get(Slot::Composite))
            };
            Ok((kdf, key, s.key_epoch))
        })?;
        let actual = match kdf {
            Some(kdf) => kdf.transform_cancellable(&candidate, &self.locked)?,
            None => candidate,
        };
        let verified = bool::from(actual.as_slice().ct_eq(expected.as_slice()));
        self.with(|s| Ok(verified && epoch == s.key_epoch))
    }

    fn merge_copy(
        &self,
        other_bytes: Vec<u8>,
        other_credentials: Option<Credentials>,
        now_unix: i64,
        cancel: Option<Arc<CancelToken>>,
        reconcile: bool,
    ) -> Result<MergeReport, VaultError> {
        let now = timestamp(now_unix)?;
        if other_credentials.is_some() && self.with(|s| Ok(s.hw.is_some()))? {
            // The other copy needs the device too: it is opened with this vault's key.
            return Err(VaultError::InvalidArgument);
        }
        let other_key = other_credentials.map(Credentials::into_key).transpose()?;
        let token = self.token(cancel.as_deref());
        token.check().map_err(|e| self.stopped(e.into()))?;
        let open = |key: &CompositeKey, cached: &[([u8; 32], Key32)]| {
            kpz_core::Vault::open_with_cache(&other_bytes, key, &as_cached(cached), Some(&token))
                .map_err(|e| self.stopped(e.into()))
        };
        // While a new key waits for its save, a copy changed elsewhere has the old one.
        let old = match other_key {
            Some(_) => None,
            None => self.with(|s| Ok(s.old_composite()))?,
        };
        let opened = match old.map(|key| open(&key, &[])) {
            None | Some(Err(VaultError::WrongKey)) => None,
            Some(done) => Some(done?),
        };
        let mut other = match (opened, other_key) {
            (Some(opened), _) => opened,
            (None, Some(key)) => open(&key, &[])?,
            (None, None) => {
                let (key, cached, _) = self.key_for(&other_bytes)?;
                open(&key, &cached)?
            }
        };
        self.with_mut(|s| {
            if reconcile && (s.vault.root().id().is_nil() || s.vault.root().id() != other.vault.root().id()) {
                return Err(VaultError::MergeConflict);
            }
            s.check_registration_target(&other.vault)?;
            let before = s.vault.clone();
            let report = match s.vault.merge(&other.vault, now) {
                Ok(r) => r,
                Err(e) => {
                    // A refused merge leaves nothing of itself behind.
                    s.vault = before;
                    return Err(e.into());
                }
            };
            if report.skipped_ambiguous > 0
                || s.browser_registration
                    .as_ref()
                    .is_some_and(|p| !before.same_active_entry(&s.vault, &p.entry))
            {
                // Writing the result would drop what was skipped: refuse the whole merge.
                s.vault = before;
                return Err(VaultError::MergeConflict);
            }
            // A sync client can replace a saved local file with a sibling copy.
            // Reuse the already-open incoming vault to check for missing edits.
            let needs_write_back = if reconcile {
                match other.vault.merge(&s.vault, now) {
                    Ok(r) if r.skipped_ambiguous == 0 => r.changed(),
                    _ => {
                        s.vault = before;
                        return Err(VaultError::MergeConflict);
                    }
                }
            } else {
                false
            };
            drop(before);
            // Undo across any accepted merge could drop the other copy's changes, even
            // when the merge itself changed nothing here.
            s.history.clear();
            if report.changed() {
                s.revision = s.revision.saturating_add(1);
            }
            Ok(MergeReport::of(&report, s.revision, needs_write_back))
        })
    }

    /// Rebase a private desktop edit on authenticated disk contents. Keep the
    /// disk header (including KDF settings and unknown records) and use the same
    /// two-direction compatibility checks as reconcile_file. Neither input is
    /// mutated. The flag says whether the incoming disk copy lacks local
    /// data. Callers must bound the incoming KDF before calling this.
    ///
    /// **Hardware-key vaults:** the key that opens `bytes` is found the way `key_for`
    /// finds it: the stored composite key when its KDF fingerprint is the incoming
    /// file's, else the device is asked for the response to the file's own seed (a touch
    /// may be awaited, so call this off the UI thread; the vault is not held meanwhile,
    /// and a device error such as `HardwareKeyMissing` or `Cancelled` is returned as it
    /// is). A merge with a file of the same KDF never asks the device. The result carries
    /// the hardware-key state of this vault (device, base parts, open proof and whether
    /// it was checked) and the fingerprint of the incoming file's KDF, so saving it is
    /// exactly like saving this vault: only the same device can write the file (D18).
    #[cfg(feature = "desktop-edit")]
    pub fn merged_for_save(&self, bytes: &[u8], now_unix: i64) -> Result<(Arc<Self>, bool), VaultError> {
        let now = timestamp(now_unix)?;
        let (key, cached, _) = self.key_for(bytes)?;
        let keyed = self.with(|s| Ok(s.hw.is_some()))?;
        // The kept transformed keys only belong to the stored composite key of a keyed
        // vault; a plain vault has always read the file afresh here.
        let cached = if keyed { cached } else { Vec::new() };
        let mut disk = kpz_core::Vault::open_with_cache(bytes, &key, &as_cached(&cached), None)?;
        drop(cached);
        self.with(|s| {
            let root = s.vault.root().id();
            if root.is_nil()
                || root != disk.vault.root().id()
                || (disk.vault.needs_upgrade() && !s.vault.needs_upgrade())
                || (disk.vault.needs_upgrade() && disk.vault.meta().header_hash.is_none())
            {
                return Err(VaultError::MergeConflict);
            }
            s.check_registration_target(&disk.vault)?;
            let report = disk.vault.merge(&s.vault, now)?;
            if report.skipped_ambiguous != 0
                || s.browser_registration
                    .as_ref()
                    .is_some_and(|p| !s.vault.same_active_entry(&disk.vault, &p.entry))
                || s.vault.clone().merge(&disk.vault, now)?.skipped_ambiguous != 0
            {
                return Err(VaultError::MergeConflict);
            }
            let fp = disk.key.kdf().fingerprint();
            let mut state = State::opened(disk, &key, UnlockPath::Credentials);
            state.browser_grants = s.browser_grants.clone();
            if s.hw.is_some() {
                // `key` opens the incoming file, so it is the composite key of that KDF.
                state.carry_hw(s);
                if let Some(h) = &mut state.hw {
                    h.composite_fp = Some(fp);
                }
            }
            Ok((Self::new(state), report.changed()))
        })
    }

    /// Reopen a just-upgraded file using the existing credentials, adopting
    /// its converted KDBX 4 header and attachment layout. Like a normal open,
    /// this authenticates the new file without relying on a cached key.
    #[cfg(feature = "desktop-edit")]
    pub fn reopen_verified(&self, bytes: &[u8]) -> Result<Arc<Self>, VaultError> {
        let key = self.with(|s| {
            if s.hw.is_some() || !s.composite_checked || s.key_empty {
                return Err(VaultError::Unsupported);
            }
            Ok(s.composite())
        })?;
        let opened = kpz_core::Vault::open_with_cache(bytes, &key, &[], None)?;
        self.with(|s| {
            s.vault
                .verify_opened(&opened.vault)
                .map_err(|_| VaultError::SaveFailed)
        })?;
        Ok(Self::new(State::opened(opened, &key, UnlockPath::Credentials)))
    }

    /// Isolate a desktop save from the visible vault. Only credential-based
    /// sessions with a checked composite can start an independent write.
    ///
    /// **Hardware-key vaults** get a snapshot that saves exactly like this vault: the
    /// same device (shared, so a cancel reaches both), base parts, stored composite key
    /// and its KDF fingerprint, the kept transformed keys, and the open proof with its
    /// checked flag. A renewing save asks the device (D18); a save with
    /// `renew_kdf_seed: false` needs no device while the transformed key of the current
    /// seed is kept (R1). The proof travels with the snapshot, so a different device
    /// cannot write a file this one opened: the first save of a snapshot whose proof is
    /// unchecked makes the device repeat its open-time answer, as for this vault. A
    /// snapshot of a vault made in this session and never saved has no proof yet; its
    /// first save defines it, in the snapshot only. This vault is never touched by what
    /// the snapshot does, so a failed save or credential change is undone by dropping it.
    ///
    /// Undo and redo come along, so they go on working in the snapshot once it takes this
    /// vault's place. A merge (`merged_for_save`) starts without them.
    #[cfg(feature = "desktop-edit")]
    pub fn edit_snapshot(&self) -> Result<Arc<Self>, VaultError> {
        self.with(|s| {
            if s.key_empty || !s.composite_checked {
                return Err(VaultError::WrongKey);
            }
            let mut state = State::new(s.vault.clone(), &s.composite(), UnlockPath::Credentials);
            state.history = s.history.clone();
            state.browser_grants = s.browser_grants.clone();
            if s.hw.is_some() {
                state.carry_hw(s);
                // What the key-less no-renew save reuses: the kept transformed keys.
                if let Some(k) = &s.file_kdf {
                    state.keys.set(Slot::File, &s.keys.get(Slot::File));
                    state.file_kdf = Some(k.clone());
                }
                if let Some(k) = &s.pending_kdf {
                    state.keys.set(Slot::Pending, &s.keys.get(Slot::Pending));
                    state.pending_kdf = Some(k.clone());
                }
            }
            Ok(Self::new(state))
        })
    }

    /// The key that opens `bytes` (a copy of this database), the kept transformed keys and
    /// the key epoch. For a hardware-key vault the composite key depends on the file's KDF
    /// seed: the stored one is used when it belongs to that KDF, else the device is asked
    /// (this call may block for a touch; the vault is not held meanwhile).
    #[allow(clippy::type_complexity)]
    fn key_for(&self, bytes: &[u8]) -> Result<(CompositeKey, Vec<([u8; 32], Key32)>, u64), VaultError> {
        let (hw, composite, cached, epoch) = self.with(|s| {
            let hw = s.hw.as_ref().map(|h| {
                (
                    h.device.clone(),
                    h.proof_checked.clone(),
                    s.hw_base(),
                    h.composite_fp,
                )
            });
            Ok((hw, s.composite(), s.cached(), s.key_epoch))
        })?;
        let key = match hw {
            None => composite,
            Some((device, checked, base, fp)) => {
                let header = kpz_kdbx::read_header(bytes)?;
                if Some(header.kdf.fingerprint()) == fp {
                    composite
                } else {
                    let device = Device(device, checked);
                    let ask = || kpz_hwkey::unlock_key_for_header(&base, &header, &device);
                    ask()
                        .or_else(|e| if e == HwKeyError::NoDevice { ask() } else { Err(e) })
                        .map_err(|e| self.stopped(e.into()))?
                }
            }
        };
        Ok((key, cached, epoch))
    }

    /// A hardware-key save: ask the device for the response to the renewed seed, derive,
    /// serialize. Nothing changes in the session before the device has answered, so a
    /// missing device fails the call with the edits still in memory.
    ///
    /// **Without the device** (R1): with `renew_kdf_seed: false`, when the session still
    /// holds the transformed key of the vault's current KDF whose response is in the
    /// stored composite (`composite_fp`, and the key kept from the last read or save), the
    /// save reuses both and never asks the device. This is what writes the encrypted
    /// recovery copy of unsaved edits at lock time when the key is unplugged or nobody can
    /// touch it. Why it cannot write a wrong key: the stored composite and the transformed
    /// key are the ones that opened the file on disk (or, after a save of this session, the
    /// ones that save wrote, verified with `verify_saved`), the seed does not change, so the
    /// copy opens with exactly the credentials and key that open the main file. The open
    /// proof is not consulted because no response is produced, so nothing can differ from
    /// the open-time answer; a no-renew save that finds no such cached key (a database made
    /// this session and never saved, credentials just changed, another KDF) asks the device
    /// as before and fails with its error when it is missing.
    fn save_hardware(
        &self,
        options: &SaveOptions,
        token: &kpz_kdbx::CancelToken,
    ) -> Result<Vec<u8>, VaultError> {
        // The first ask after the key was taken out and put back fails, because its connection
        // is gone. So a missing key is asked for once more, now with the check of the proof.
        let mut again = true;
        for _ in 0..SAVE_ATTEMPTS {
            let (base, device, checked, kdf, epoch, to_check, reuse) = self.with(|s| {
                s.vault.check_savable(options.allow_upgrade)?;
                let hw = s.hw.as_ref().ok_or(VaultError::Internal)?;
                let checked = hw.proof_checked.clone();
                let to_check = if checked.load(Ordering::SeqCst) {
                    None
                } else {
                    hw.proof.clone()
                };
                let mut kdf = s.vault.header().kdf.clone();
                // The header holds the base settings; the seed that is current is the one
                // of the last save or read (`composite_fp`). Settings edited since (another
                // KDF fingerprint with that seed) need a new response.
                let reuse = match (options.renew_kdf_seed, hw.composite_fp) {
                    (false, Some(fp)) => [&s.pending_kdf, &s.file_kdf]
                        .into_iter()
                        .flatten()
                        .find(|k| k.fingerprint() == fp)
                        .and_then(|current| {
                            let mut same = kdf.clone();
                            copy_seed(&mut same, current);
                            (same.fingerprint() == fp).then_some((same, fp))
                        })
                        .and_then(|(same, fp)| {
                            s.cached()
                                .into_iter()
                                .find(|(f, _)| *f == fp)
                                .map(|(_, key)| (same, key))
                        }),
                    _ => None,
                };
                let reuse = reuse.map(|(same, key)| {
                    kdf = same;
                    key
                });
                Ok((
                    s.hw_base(),
                    hw.device.clone(),
                    checked,
                    kdf,
                    s.key_epoch,
                    to_check,
                    reuse,
                ))
            })?;
            if let Some(key) = reuse {
                kdf.check()?;
                let derived = DerivedKey::from_parts(kdf, key);
                drop(base);
                let saved = self.with_mut(|s| {
                    if s.key_epoch != epoch {
                        return Ok(None);
                    }
                    let bytes = s.vault.save_derived(&derived, options.allow_upgrade)?;
                    // Same KDF and key as before: Composite, composite_fp and the proof
                    // state are unchanged.
                    s.keys.set(Slot::Pending, derived.transformed());
                    s.pending_kdf = Some(derived.kdf().clone());
                    Ok(Some(bytes))
                })?;
                if let Some(bytes) = saved {
                    return Ok(bytes);
                }
                continue;
            }
            // Before the first save of the session, and after any device error: the device
            // must repeat its open-time answer, else a save would re-key the file (outside
            // the lock: a touch may be awaited).
            let device = Device(device, checked.clone());
            if let Some(proof) = to_check {
                if let Err(e) = proof.check(&device) {
                    if e == HwKeyError::NoDevice && std::mem::take(&mut again) {
                        continue;
                    }
                    return Err(self.stopped(e.into()));
                }
                checked.store(true, Ordering::SeqCst);
            }
            // Outside the lock: the device may wait for a touch, and the KDF runs.
            let keys =
                match kpz_hwkey::prepare_save(&base, &kdf, options.renew_kdf_seed, &device, Some(token)) {
                    Ok(k) => k,
                    Err(HwKeyError::NoDevice) if std::mem::take(&mut again) => continue,
                    Err(e) => return Err(self.stopped(e.into())),
                };
            drop(base);
            let saved = self.with_mut(|s| {
                if s.key_epoch != epoch {
                    return Ok(None);
                }
                let bytes = s.vault.save_derived(&keys.derived, options.allow_upgrade)?;
                s.keys.set(Slot::Pending, keys.derived.transformed());
                s.pending_kdf = Some(keys.derived.kdf().clone());
                // The key that opens these bytes (for `verify_saved`).
                s.keys.set(Slot::Composite, &keys.composite.compose());
                if let Some(h) = &mut s.hw {
                    h.composite_fp = Some(keys.derived.kdf().fingerprint());
                    if h.proof.is_none() {
                        // A database created in this session: this save's answer is the proof.
                        h.proof = Some(Arc::new(keys.proof));
                    }
                    h.proof_checked.store(true, Ordering::SeqCst);
                }
                Ok(Some(bytes))
            })?;
            if let Some(bytes) = saved {
                return Ok(bytes);
            }
        }
        Err(VaultError::Internal)
    }

    fn new(state: State) -> Arc<Self> {
        Arc::new(Vault {
            state: Mutex::new(Some(state)),
            locked: kpz_kdbx::CancelToken::new(),
        })
    }

    fn guard(&self) -> Result<MutexGuard<'_, Option<State>>, VaultError> {
        self.state.lock().map_err(|_| VaultError::Internal)
    }

    pub(crate) fn with<T>(&self, f: impl FnOnce(&State) -> Result<T, VaultError>) -> Result<T, VaultError> {
        let guard = self.guard()?;
        f(guard.as_ref().ok_or(VaultError::Locked)?)
    }

    pub(crate) fn with_mut<T>(
        &self,
        f: impl FnOnce(&mut State) -> Result<T, VaultError>,
    ) -> Result<T, VaultError> {
        let mut guard = self.guard()?;
        f(guard.as_mut().ok_or(VaultError::Locked)?)
    }

    /// The token a KDF of this vault listens to: the caller's, and `lock`'s.
    fn token(&self, cancel: Option<&CancelToken>) -> kpz_kdbx::CancelToken {
        match cancel {
            Some(c) => c.0.or(&self.locked),
            None => self.locked.clone(),
        }
    }

    /// A KDF stopped by `lock` reports `Locked`, not `Cancelled`.
    fn stopped(&self, e: VaultError) -> VaultError {
        if e == VaultError::Cancelled && self.locked.is_cancelled() {
            VaultError::Locked
        } else {
            e
        }
    }

    /// Rust-only (not exported): the value of database custom-data item `key`.
    pub fn database_custom_data(&self, key: &str) -> Result<Option<String>, VaultError> {
        self.with(|s| Ok(s.vault.database_custom_data(key).map(str::to_owned)))
    }

    /// Rust-only (not exported): set or remove database custom-data item `key`; returns
    /// whether anything changed (then the revision moves on and undo and redo are cleared).
    pub fn set_database_custom_data(
        &self,
        key: &str,
        value: Option<&str>,
        now_unix: i64,
    ) -> Result<bool, VaultError> {
        let now = timestamp(now_unix)?;
        self.edit_core_lasting(|v| v.set_database_custom_data(key, value, now))
    }

    /// Read the core vault (for the browser connection, which lives in another module).
    pub(crate) fn read_core<T>(&self, f: impl FnOnce(&kpz_core::Vault) -> T) -> Result<T, VaultError> {
        self.with(|s| Ok(f(&s.vault)))
    }

    /// One undoable change of the core vault, made outside `apply` (the browser saving a
    /// login): the vault is restored when `f` fails, otherwise the step is recorded as
    /// `kind` and the revision moves on. The lock is held only while `f` runs.
    pub(crate) fn edit_core<T>(
        &self,
        kind: crate::command::CommandKind,
        f: impl FnOnce(&mut kpz_core::Vault) -> Result<T, VaultError>,
    ) -> Result<T, VaultError> {
        self.with_mut(|s| {
            let before = s.vault.clone();
            match f(&mut s.vault) {
                Ok(v) => {
                    s.history.record(before, kind);
                    s.revision = s.revision.saturating_add(1);
                    Ok(v)
                }
                Err(e) => {
                    s.vault = before;
                    Err(e)
                }
            }
        })
    }

    /// A change that must outlive undo (database custom data): `f` says whether it changed
    /// anything; if so the revision moves on and undo and redo are cleared, so that undoing
    /// an older edit cannot take the change back with it.
    pub(crate) fn edit_core_lasting(
        &self,
        f: impl FnOnce(&mut kpz_core::Vault) -> bool,
    ) -> Result<bool, VaultError> {
        self.with_mut(|s| {
            let changed = f(&mut s.vault);
            if changed {
                s.history.clear();
                s.revision = s.revision.saturating_add(1);
            }
            Ok(changed)
        })
    }

    /// Whether the key material of this vault sits in memory locked against swapping
    /// (best effort, see `crate::locked`). `false` once locked. Not exported to Swift.
    pub fn key_memory_locked(&self) -> bool {
        self.state
            .lock()
            .ok()
            .and_then(|g| g.as_ref().map(|s| s.keys.is_locked()))
            .unwrap_or(false)
    }

    fn save_plan(&self, options: &SaveOptions) -> Result<SavePlan, VaultError> {
        self.with(|s| {
            s.vault.check_savable(options.allow_upgrade)?;
            if s.key_empty {
                return Err(VaultError::NoCredentials);
            }
            let mut kdf = s.vault.header().kdf.clone();
            if options.renew_kdf_seed {
                kdf.renew_seed()?;
            } else if let Some(file) = s.file_kdf.as_ref().filter(|f| f.same_settings(&kdf)) {
                // The header has the seed of the opening; a save since then has written another.
                kdf = file.clone();
            }
            kdf.check()?;
            let file_fits = s
                .file_kdf
                .as_ref()
                .is_some_and(|f| f.fingerprint() == kdf.fingerprint());
            let check = if s.composite_checked {
                None
            } else {
                let file = s.file_kdf.clone().ok_or(VaultError::Internal)?;
                Some((file, s.keys.get(Slot::File)))
            };
            Ok(SavePlan {
                // With `check`, the save proves this key before it writes with it.
                reuse: file_fits.then(|| s.keys.get(Slot::File)),
                kdf,
                composite: s.keys.get(Slot::Composite),
                check,
                epoch: s.key_epoch,
            })
        })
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
        let cancel = cancel.as_deref().map(|c| &c.0);
        let opened = kpz_core::Vault::open_with_cache(&bytes, &key, &[], cancel)?;
        Ok(Vault::new(State::opened(opened, &key, UnlockPath::Credentials)))
    }

    /// Open with quick-unlock material from `quick_unlock_material` (format: the `quick`
    /// module). When the file's KDF still has the fingerprint in the material, its
    /// transformed key opens the file and no KDF runs; otherwise the KDF runs on its
    /// composite key (cancellable as in `open`). `unlock_path` tells which happened; after
    /// `QuickUnlockWithKdf` store `quick_unlock_material()` again. Material that is
    /// malformed, from another database or stale (the credentials changed) gives
    /// `WrongKey`: fall back to the full credentials.
    #[uniffi::constructor(default(cancel = None))]
    pub fn open_with_quick_unlock(
        bytes: Vec<u8>,
        material: SecretBytes,
        cancel: Option<Arc<CancelToken>>,
    ) -> Result<Arc<Self>, VaultError> {
        let m = Material::parse(material.as_bytes()).ok_or(VaultError::WrongKey)?;
        drop(material);
        let key = CompositeKey::from_composed(m.composite.clone());
        let cached = [CachedKey {
            fingerprint: &m.fingerprint,
            transformed: &m.transformed,
        }];
        let cancel = cancel.as_deref().map(|c| &c.0);
        let opened = kpz_core::Vault::open_with_cache(&bytes, &key, &cached, cancel)?;
        let path = if opened.kdf_ran {
            UnlockPath::QuickUnlockWithKdf
        } else {
            UnlockPath::QuickUnlockWithoutKdf
        };
        Ok(Vault::new(State::opened(opened, &key, path)))
    }

    /// Open a KDBX 4 database protected by a hardware key (D15): `credentials` (password,
    /// key file; may be empty) plus the device's response to the file's KDF seed. The device
    /// is asked once, then the KDF runs; call off the main thread (a touch may be awaited).
    /// Errors: `HardwareKeyMissing`, `HardwareKeyTimeout`, `HardwareKeyNotTouched`,
    /// `HardwareKeyFailed` (a response that is not 20 bytes, or a transport failure),
    /// `Cancelled`, `Unsupported` (KDBX 3.1), `WrongKey` (wrong credentials or a response
    /// of another key). Every `save` asks the device again; the session refuses quick
    /// unlock and `ChangeCredentials`.
    #[uniffi::constructor(default(cancel = None))]
    pub fn open_with_hardware_key(
        bytes: Vec<u8>,
        credentials: Credentials,
        device: Arc<dyn HardwareKey>,
        cancel: Option<Arc<CancelToken>>,
    ) -> Result<Arc<Self>, VaultError> {
        let parts = base_parts(&credentials)?;
        drop(credentials);
        let base = base_key(&parts);
        let header = kpz_kdbx::read_header(&bytes)?;
        let (key, proof) =
            kpz_hwkey::unlock_key_with_proof(&base, &header, &Device(device.clone(), Arc::default()))?;
        drop(base);
        let cancel = cancel.as_deref().map(|c| &c.0);
        let opened = kpz_core::Vault::open_with_cache(&bytes, &key, &[], cancel)?;
        let fp = opened.key.kdf().fingerprint();
        let mut state = State::opened(opened, &key, UnlockPath::Credentials);
        state.set_hw(device, &parts, Some(fp), Some(Arc::new(proof)));
        Ok(Vault::new(state))
    }

    /// A new, empty KDBX 4.1 database protected by a hardware key. The device is first
    /// asked at the first `save` (for the seed that save writes), so a missing device shows
    /// there. `credentials` may be empty: the key alone then protects the database.
    #[uniffi::constructor]
    pub fn create_with_hardware_key(
        settings: NewVaultSettings,
        credentials: Credentials,
        device: Arc<dyn HardwareKey>,
        now_unix: i64,
    ) -> Result<Arc<Self>, VaultError> {
        let now = timestamp(now_unix)?;
        new_key_file(&credentials)?;
        let parts = base_parts(&credentials)?;
        drop(credentials);
        let vault = new_core_vault(settings, now)?;
        let mut state = State::new(vault, &base_key(&parts), UnlockPath::Credentials);
        state.key_empty = false;
        state.set_hw(device, &parts, None, None);
        Ok(Vault::new(state))
    }

    /// Whether this vault is protected by a hardware key (its saves ask the device).
    pub fn uses_hardware_key(&self) -> Result<bool, VaultError> {
        self.with(|s| Ok(s.hw.is_some()))
    }

    /// Change what protects the database, including its hardware key (D15), as one edit.
    ///
    /// - `device = Some(d)`: from now on `credentials` (may be empty: the key alone) plus
    ///   `d` protect the database. On a plain session this adds a key; on a hardware-key
    ///   session it replaces the credentials and/or the device (pass the current device to
    ///   keep it). Refused with `Unsupported` for a KDBX 3.1 session (no known convention).
    /// - `device = None`: the database is protected by `credentials` alone (they must not
    ///   be empty: `NoCredentials`). On a hardware-key session this removes the key; on a
    ///   plain session it is `ChangeCredentials`.
    ///
    /// When the device is asked: once, here, before anything changes, for the challenge of
    /// the session's current KDF seed (a touch may be awaited: call off the main thread).
    /// The next `save` renews the seed (D18) and so cannot be asked beforehand; this answer
    /// proves that the new device is present and answers, and is kept as the proof the
    /// first save checks, so the save does not ask for it again and the replaced device's
    /// proof is gone. On any error (`HardwareKeyMissing`, `HardwareKeyTimeout`,
    /// `HardwareKeyNotTouched`, `HardwareKeyFailed`, `Cancelled`, `Unsupported`,
    /// `NoCredentials`, a bad key file) the session is exactly as it was and the next save
    /// still uses the old protection.
    ///
    /// Like `ChangeCredentials`: counts as a change (`revision` moves), clears undo and
    /// redo, and no file opens with the new key until a save is verified. The session then
    /// refuses quick unlock while it has a hardware key. `ChangeCredentials` itself still
    /// refuses hardware-key sessions with `Unsupported`.
    pub fn change_credentials_with_hardware_key(
        &self,
        credentials: Credentials,
        device: Option<Arc<dyn HardwareKey>>,
        now_unix: i64,
    ) -> Result<(), VaultError> {
        let now = timestamp(now_unix)?;
        new_key_file(&credentials)?;
        let parts = base_parts(&credentials)?;
        drop(credentials);
        let Some(device) = device else {
            if parts.is_empty() {
                return Err(VaultError::NoCredentials);
            }
            let key = base_key(&parts);
            return self.with_mut(|s| {
                s.adopt_key(&key, now);
                if s.hw.take().is_some() {
                    s.keys.clear(Slot::BaseA);
                    s.keys.clear(Slot::BaseB);
                }
                s.history.clear();
                s.revision = s.revision.saturating_add(1);
                Ok(())
            });
        };
        let base = base_key(&parts);
        let mut again = true;
        for _ in 0..SAVE_ATTEMPTS {
            let (header, epoch) = self.with(|s| Ok((s.vault.header().clone(), s.key_epoch)))?;
            // An error of this device also makes the present one prove itself again: they can
            // be one.
            let checked = self.with(|s| Ok(s.hw.as_ref().map(|h| h.proof_checked.clone())))?;
            // Outside the lock: the device may wait for a touch.
            let asked = Device(device.clone(), checked.unwrap_or_default());
            let (_, proof) = match kpz_hwkey::unlock_key_with_proof(&base, &header, &asked) {
                Err(HwKeyError::NoDevice) if std::mem::take(&mut again) => continue,
                answer => answer.map_err(|e| self.stopped(e.into()))?,
            };
            let proof = Arc::new(proof);
            let done = self.with_mut(|s| {
                if s.key_epoch != epoch {
                    // The KDF settings or credentials changed while the device was asked.
                    return Ok(false);
                }
                s.adopt_key(&base, now);
                s.keys.clear(Slot::BaseA);
                s.keys.clear(Slot::BaseB);
                s.set_hw(device.clone(), &parts, None, Some(proof.clone()));
                if let Some(h) = &mut s.hw {
                    // Just answered: the first save need not repeat the open-time check.
                    h.proof_checked.store(true, Ordering::SeqCst);
                }
                s.history.clear();
                s.revision = s.revision.saturating_add(1);
                Ok(true)
            })?;
            if done {
                return Ok(());
            }
        }
        Err(VaultError::Internal)
    }

    /// A new, empty KDBX 4.1 database. Nothing is written until `save`.
    #[uniffi::constructor]
    pub fn create(
        settings: NewVaultSettings,
        credentials: Credentials,
        now_unix: i64,
    ) -> Result<Arc<Self>, VaultError> {
        let now = timestamp(now_unix)?;
        new_key_file(&credentials)?;
        let key = credentials.into_key()?;
        if key.is_empty() {
            return Err(VaultError::NoCredentials);
        }
        let vault = new_core_vault(settings, now)?;
        Ok(Vault::new(State::new(vault, &key, UnlockPath::Credentials)))
    }

    /// How this vault was opened.
    pub fn unlock_path(&self) -> Result<UnlockPath, VaultError> {
        self.with(|s| Ok(s.unlock))
    }

    /// The material quick unlock wraps (D20; format: the `quick` module): the composite
    /// key, the transformed key of the file on disk and its KDF fingerprint. Wrap it and
    /// drop the `Data` at once. Refresh the stored copy after a full unlock, after
    /// `QuickUnlockWithKdf`, and after a save that `verify_saved` accepted (a save draws a
    /// new KDF seed). `NotFound` while no file matches the key (a new vault, or credentials
    /// changed and not yet saved); `NoCredentials` for a database without credentials.
    pub fn quick_unlock_material(&self) -> Result<SecretBytes, VaultError> {
        self.with(|s| {
            if s.hw.is_some() {
                // The composite key holds a response good for one KDF seed, and every save
                // renews the seed: a wrapped copy would open without the device or not at
                // all. Hardware-key databases always unlock with credentials and device.
                return Err(VaultError::Unsupported);
            }
            if s.key_empty {
                return Err(VaultError::NoCredentials);
            }
            let kdf = s.file_kdf.as_ref().ok_or(VaultError::NotFound)?;
            Ok(Material::encode(
                &s.keys.get(Slot::Composite),
                &s.keys.get(Slot::File),
                &kdf.fingerprint(),
            ))
        })
    }

    pub fn info(&self) -> Result<VaultInfo, VaultError> {
        self.with(|s| Ok(VaultInfo::of(&s.vault)))
    }

    /// Read from a format older than KDBX 4, so a save converts it. Cheap, unlike
    /// [`Self::info`], which counts everything: for callers that ask on a timer.
    pub fn needs_upgrade(&self) -> Result<bool, VaultError> {
        self.with(|s| Ok(s.vault.needs_upgrade()))
    }

    /// Every group in tree order (root first, depth-first).
    pub fn groups(&self) -> Result<Vec<GroupInfo>, VaultError> {
        self.with(|s| Ok(s.vault.group_snapshots().iter().map(GroupInfo::from).collect()))
    }

    /// Entries matching `query` in document order; an empty query lists every entry (the
    /// recycle bin's only with `include_recycle_bin`).
    ///
    /// The options also give the sidebar's lists: one group (`group_id`, optionally with
    /// `include_subgroups`), the recycle bin (its id as `group_id`), a tag, one-time
    /// codes, passkeys, and entries expiring before a time.
    pub fn entries(&self, query: String, options: SearchOptions) -> Result<Vec<EntrySummary>, VaultError> {
        // With `include_protected` the text can be a part of a password.
        let query = zeroize::Zeroizing::new(query);
        let core = options.to_core()?;
        self.with(|s| {
            if let Some(g) = &core.group
                && s.vault.group(g).is_none()
            {
                return Err(VaultError::NotFound);
            }
            // An empty query matches every entry the options allow. Only hits are
            // snapshotted.
            Ok(s.vault
                .search_snapshots(&query, &core)
                .iter()
                .map(EntrySummary::from)
                .collect())
        })
    }

    /// Every tag of the entries with its entry count, sorted by name (case and diacritics
    /// ignored). Entries in the recycle bin count only with `include_recycle_bin`.
    #[uniffi::method(default(include_recycle_bin = false))]
    pub fn tags(&self, include_recycle_bin: bool) -> Result<Vec<TagInfo>, VaultError> {
        self.with(|s| {
            Ok(s.vault
                .tag_counts(include_recycle_bin)
                .into_iter()
                .map(TagInfo::from)
                .collect())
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

    /// The one-time-code settings of entry `id`, its key included, for an editor; `nil` when
    /// it has none. `InvalidArgument` when they are unreadable, `Unsupported` for a kind the
    /// apps do not set up (counter-based): both can still be replaced or removed.
    pub fn one_time_code_settings(&self, id: String) -> Result<Option<OneTimeCodeSettings>, VaultError> {
        let id = uuid(&id)?;
        self.with(|s| {
            if s.vault.entry(&id).is_none() {
                return Err(VaultError::NotFound);
            }
            s.vault
                .otp_settings(&id)?
                .map(|o| OneTimeCodeSettings::of(&o))
                .transpose()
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

    /// Passkeys for relying party `rp_id` (exact domain, case ignored), in document
    /// order; the recycle bin and entries with unreadable passkey fields are left out. No
    /// private key: sign with `passkey_assert`.
    pub fn passkeys(&self, rp_id: String) -> Result<Vec<PasskeyInfo>, VaultError> {
        self.with(|s| {
            Ok(s.vault
                .passkeys(&rp_id)
                .into_iter()
                .map(PasskeyInfo::from)
                .collect())
        })
    }

    /// Sign in with the passkey of entry `entry_id`: authenticator data (UP, UV, BE, BS,
    /// counter 0) and an ES256 signature over it and `client_data_hash` (32 bytes, else
    /// `InvalidArgument`). Changes nothing in the vault; `now_unix` is checked like every
    /// time argument and kept for a later usage record. `NotFound` when the entry has no
    /// passkey, `InvalidArgument` when its fields are unreadable.
    pub fn passkey_assert(
        &self,
        entry_id: String,
        client_data_hash: Vec<u8>,
        now_unix: i64,
    ) -> Result<PasskeyAssertion, VaultError> {
        let id = uuid(&entry_id)?;
        timestamp(now_unix)?;
        self.with(|s| {
            let a = s.vault.passkey(&id)?.assert(&client_data_hash)?;
            Ok(PasskeyAssertion {
                credential_id: a.credential_id,
                authenticator_data: a.authenticator_data,
                signature: a.signature,
                user_handle: a.user_handle,
            })
        })
    }

    /// The registration answer for the passkey of entry `entry_id` (after
    /// `Command.createPasskey`): credential id, authenticator data with the attested
    /// credential data (AAGUID all zeros, COSE ES256 key) and a "none" attestation object.
    pub fn passkey_registration(&self, entry_id: String) -> Result<PasskeyRegistration, VaultError> {
        let id = uuid(&entry_id)?;
        self.with(|s| {
            let r = s.vault.passkey(&id)?.registration();
            Ok(PasskeyRegistration {
                credential_id: r.credential_id,
                attestation_object: r.attestation_object,
                authenticator_data: r.authenticator_data,
            })
        })
    }

    /// Identities for the system's credential identity store, with no secret values:
    /// per entry outside the recycle bin, a password identity per URL host when it has a
    /// password, a one-time-code identity per host when it has OTP settings, and a passkey
    /// identity (relying party, user name, credential id, user handle) when it holds one.
    /// Only unprotected URL and user-name fields are used; references are not resolved.
    pub fn credential_identities(&self) -> Result<Vec<CredentialIdentity>, VaultError> {
        self.with(|s| {
            Ok(s.vault
                .credential_identities()
                .into_iter()
                .map(CredentialIdentity::from)
                .collect())
        })
    }

    /// Perform one edit. A refused edit changes nothing and keeps the revision. An
    /// undoable command (all but `SetKdf`, `SetCipher`, `SetCompression` and
    /// `ChangeCredentials`, which clear undo and redo) can be reverted with `undo`; any
    /// new edit clears redo.
    pub fn apply(&self, command: Command, now_unix: i64) -> Result<ApplyResult, VaultError> {
        let now = timestamp(now_unix)?;
        self.change(command.kind(), |s| perform(s, command, now))
    }

    /// Undo the last `count` commands together from now on: one edit of the user that took
    /// several commands.
    pub fn join_undo(&self, count: u32) -> Result<(), VaultError> {
        self.with_mut(|s| {
            s.history.join(count as usize);
            Ok(())
        })
    }

    /// Revert the last undoable command; returns the new revision (an undo is a change).
    /// `NotFound` when there is nothing to undo.
    pub fn undo(&self) -> Result<u64, VaultError> {
        self.with_mut(|s| {
            let mut step = s.history.pop_undo().ok_or(VaultError::NotFound)?;
            if !s.vault.restore_content(step.vault_mut()) {
                s.history.clear();
                return Err(VaultError::Internal);
            }
            s.history.push_redo(step);
            s.revision = s.revision.saturating_add(1);
            Ok(s.revision)
        })
    }

    /// Repeat the last undone command; returns the new revision. `NotFound` when there is
    /// nothing to redo.
    pub fn redo(&self) -> Result<u64, VaultError> {
        self.with_mut(|s| {
            let mut step = s.history.pop_redo().ok_or(VaultError::NotFound)?;
            if !s.vault.restore_content(step.vault_mut()) {
                s.history.clear();
                return Err(VaultError::Internal);
            }
            s.history.push_undo(step);
            s.revision = s.revision.saturating_add(1);
            Ok(s.revision)
        })
    }

    /// Whether undo and redo are possible and the kind of command each would affect.
    pub fn undo_state(&self) -> Result<UndoState, VaultError> {
        self.with(|s| Ok(s.history.state()))
    }

    /// The history versions of entry `id`, in stored order (oldest first in files KeePass
    /// apps write). No secret values, as in `entry`.
    pub fn entry_history(&self, id: String) -> Result<Vec<HistoryVersion>, VaultError> {
        let id = uuid(&id)?;
        self.with(|s| {
            let versions = s.vault.history_snapshots(&id).ok_or(VaultError::NotFound)?;
            Ok(versions
                .iter()
                .enumerate()
                .map(|(i, v)| HistoryVersion {
                    index: u32::try_from(i).unwrap_or(u32::MAX),
                    entry: EntryDetail::from(v),
                })
                .collect())
        })
    }

    pub fn compare_history(&self, id: String, index: u32) -> Result<HistoryComparison, VaultError> {
        let id = uuid(&id)?;
        let index = usize::try_from(index).map_err(|_| VaultError::NotFound)?;
        self.with(|s| {
            let (previous, current, changed_fields) =
                s.vault.compare_history(&id, index).ok_or(VaultError::NotFound)?;
            Ok(HistoryComparison {
                previous: EntryDetail::from(&previous),
                current: EntryDetail::from(&current),
                changed_fields,
            })
        })
    }

    /// The value of one field of history version `index`, as stored. An explicit reveal,
    /// as `reveal`.
    pub fn reveal_history(&self, id: String, index: u32, field: String) -> Result<Vec<u8>, VaultError> {
        let id = uuid(&id)?;
        let index = usize::try_from(index).map_err(|_| VaultError::NotFound)?;
        self.with(|s| {
            let value = s
                .vault
                .reveal_history(&id, index, &field)
                .ok_or(VaultError::NotFound)?;
            Ok(value.as_str().as_bytes().to_vec())
        })
    }

    /// An attachment's bytes in history version `index`.
    pub fn history_attachment(&self, id: String, index: u32, name: String) -> Result<Vec<u8>, VaultError> {
        let id = uuid(&id)?;
        let index = usize::try_from(index).map_err(|_| VaultError::NotFound)?;
        self.with(|s| {
            s.vault
                .history_attachment_data(&id, index, &name)
                .map(|d| d.as_bytes().to_vec())
                .ok_or(VaultError::NotFound)
        })
    }

    /// The settings `Command.setDatabaseSettings` writes.
    pub fn database_settings(&self) -> Result<DatabaseSettings, VaultError> {
        self.with(|s| Ok(s.vault.database_settings().into()))
    }

    /// Every custom icon of the database.
    pub fn custom_icons(&self) -> Result<Vec<CustomIconInfo>, VaultError> {
        self.with(|s| Ok(s.vault.custom_icons().iter().map(CustomIconInfo::from).collect()))
    }

    /// A custom icon's image bytes (PNG in practice). Not secret.
    pub fn custom_icon(&self, id: String) -> Result<Vec<u8>, VaultError> {
        let id = uuid(&id)?;
        self.with(|s| {
            s.vault
                .custom_icon_data(&id)
                .map(<[u8]>::to_vec)
                .ok_or(VaultError::NotFound)
        })
    }

    /// Serialize and encrypt as KDBX 4.1. Before the bytes replace a file, write them to a
    /// temporary file, read them back and pass them to `verify_saved` (D11) with no edit in
    /// between. Cancelling `cancel` ends the key derivation with `Cancelled`; `lock` during
    /// the save ends it with `Locked`. The KDF runs without holding the vault, so `lock` and
    /// reads do not wait for it.
    #[uniffi::method(default(cancel = None))]
    pub fn save(
        &self,
        options: SaveOptions,
        cancel: Option<Arc<CancelToken>>,
    ) -> Result<Vec<u8>, VaultError> {
        let token = self.token(cancel.as_deref());
        token.check().map_err(|e| self.stopped(e.into()))?;
        if self.with(|s| Ok(s.hw.is_some()))? {
            return self.save_hardware(&options, &token);
        }
        for _ in 0..SAVE_ATTEMPTS {
            let plan = self.save_plan(&options)?;
            // Outside the lock: the KDF runs here.
            let composite = CompositeKey::from_composed(plan.composite);
            let checked_now = match plan.check {
                Some((file_kdf, file_key)) => {
                    // After a quick unlock that skipped the KDF, prove that the stored
                    // composite key gives the file's key before writing with it: a wrong
                    // one would write a file the user's credentials do not open.
                    let derived = DerivedKey::derive(file_kdf, &composite, Some(&token))
                        .map_err(|e| self.stopped(e.into()))?;
                    if derived.transformed().as_slice() != file_key.as_slice() {
                        return Err(VaultError::WrongKey);
                    }
                    true
                }
                None => false,
            };
            let derived = match plan.reuse {
                Some(key) => DerivedKey::from_parts(plan.kdf, key),
                None => DerivedKey::derive(plan.kdf, &composite, Some(&token))
                    .map_err(|e| self.stopped(e.into()))?,
            };
            drop(composite);
            let saved = self.with_mut(|s| {
                if checked_now {
                    s.composite_checked = true;
                }
                if s.key_epoch != plan.epoch {
                    // Credentials or KDF settings changed meanwhile: derive again.
                    return Ok(None);
                }
                let bytes = s.vault.save_derived(&derived, options.allow_upgrade)?;
                s.keys.set(Slot::Pending, derived.transformed());
                s.pending_kdf = Some(derived.kdf().clone());
                Ok(Some(bytes))
            })?;
            if let Some(bytes) = saved {
                return Ok(bytes);
            }
        }
        Err(VaultError::Internal)
    }

    /// Check that `bytes` (a saved file, read back) open with this vault's key to exactly
    /// this vault. `SaveFailed` when they do not; `Cancelled` when `cancel` stopped the key
    /// derivation (nothing was checked: the file must not replace the old one); `Locked`
    /// when the vault was locked meanwhile. Bytes from the last `save` open with the key
    /// that save derived (their KDF fingerprint matches), so no second KDF runs. Once they
    /// pass, they are the vault's file: `quick_unlock_material` describes them.
    #[uniffi::method(default(cancel = None))]
    pub fn verify_saved(&self, bytes: Vec<u8>, cancel: Option<Arc<CancelToken>>) -> Result<(), VaultError> {
        let token = self.token(cancel.as_deref());
        token.check().map_err(|e| self.stopped(e.into()))?;
        let (composite, cached, epoch) = self.key_for(&bytes).map_err(|e| match e {
            // Bytes that cannot even be read are a failed save.
            VaultError::NotKdbx | VaultError::Damaged | VaultError::Unsupported => VaultError::SaveFailed,
            other => other,
        })?;
        let opened = kpz_core::Vault::open_with_cache(&bytes, &composite, &as_cached(&cached), Some(&token))
            .map_err(|e| match e {
                kpz_kdbx::Error::Cancelled => self.stopped(VaultError::Cancelled),
                // Bytes that do not open are a failed save, not a wrong password.
                _ => VaultError::SaveFailed,
            })?;
        drop((composite, cached));
        self.with_mut(|s| {
            if s.key_epoch != epoch {
                return Err(VaultError::SaveFailed);
            }
            s.vault.verify_opened(&opened.vault).map_err(|e| match e {
                kpz_core::SaveError::Kdbx(_) => VaultError::SaveFailed,
                other => other.into(),
            })?;
            s.keys.set(Slot::File, opened.key.transformed());
            s.file_kdf = Some(opened.key.kdf().clone());
            s.pending_kdf = None;
            s.keys.clear(Slot::Pending);
            s.verified = Some(s.passkey_revision());
            if opened.kdf_ran {
                s.composite_checked = true;
            }
            Ok(())
        })
    }

    /// Merge another copy of the database (the file as it is now on disk) into this one.
    /// `other_credentials`: `nil` to open it with this vault's key. The key this vault
    /// saves with does not change; use `ChangeCredentials` to adopt new ones. Cancelling
    /// `cancel` ends the key derivation with `Cancelled` and changes nothing. The other
    /// copy is opened without holding the vault; with this vault's key, a copy whose KDF
    /// is unchanged opens without running the KDF. A merge that changed anything clears
    /// undo and redo; a refused one changes nothing.
    #[uniffi::method(default(cancel = None))]
    pub fn merge(
        &self,
        other_bytes: Vec<u8>,
        other_credentials: Option<Credentials>,
        now_unix: i64,
        cancel: Option<Arc<CancelToken>>,
    ) -> Result<MergeReport, VaultError> {
        self.merge_copy(other_bytes, other_credentials, now_unix, cancel, false)
    }

    /// A file watcher may only reconcile copies of this same database.
    pub fn reconcile_file(&self, bytes: Vec<u8>, now_unix: i64) -> Result<MergeReport, VaultError> {
        self.merge_copy(bytes, None, now_unix, None, true)
    }

    /// The app replaced the file with the bytes `verify_saved` accepted last. Not for a copy
    /// kept beside it. Until then a changed master key is not in the file, and merging a copy
    /// with the old key still works.
    pub fn file_written(&self) -> Result<(), VaultError> {
        self.with_mut(|s| {
            // Changed once more meanwhile: the file has neither the old nor the current key.
            s.written = s.verified;
            if s.passkey_written() {
                s.browser_registration = None;
            }
            if s.verified.is_some_and(|(_, epoch)| epoch == s.key_epoch) {
                s.keys.clear(Slot::Old);
                s.has_old_key = false;
                s.key_in_file = true;
            }
            Ok(())
        })
    }

    /// The current revision: 0 after open or create, one more per change.
    pub fn revision(&self) -> Result<u64, VaultError> {
        self.with(|s| Ok(s.revision))
    }

    /// Drop the decrypted database and the keys (wiped). Every later call fails with
    /// `Locked`. Returns at once even while a save, verify or merge runs its KDF: that KDF
    /// is cancelled and the call returns `Locked`.
    pub fn lock(&self) {
        self.locked.cancel();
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

/// An empty database with `settings`.
fn new_core_vault(
    settings: NewVaultSettings,
    now: kpz_core::Timestamp,
) -> Result<kpz_core::Vault, VaultError> {
    let db = kpz_core::NewDatabase {
        name: settings.name,
        cipher: settings.cipher.unwrap_or(CipherKind::ChaCha20).into(),
        kdf: kdf(settings.kdf.unwrap_or(DEFAULT_KDF))?,
        compression: settings.compression.unwrap_or(CompressionKind::Gzip).into(),
    };
    Ok(kpz_core::Vault::create(db, now)?)
}

pub(crate) type Applied = (Option<kpz_core::Uuid>, Option<DeletionKind>);

/// The work of `Vault::apply`: perform `command` on the state. On `Err` the caller restores
/// the vault; key changes happen only after every check has passed.
impl Vault {
    /// Run one change: a refused one leaves nothing behind, a done one is an undo step of
    /// `kind` and a new revision.
    pub(crate) fn change(
        &self,
        kind: CommandKind,
        run: impl FnOnce(&mut State) -> Result<Applied, VaultError>,
    ) -> Result<ApplyResult, VaultError> {
        self.with_mut(|s| {
            // Taken before the change: the undo step, and what a refused command restores
            // (core edits check first, but a command never leaves half a change behind).
            let before = s.vault.clone();
            match run(s) {
                Ok((created, deletion)) => {
                    if kind == CommandKind::ImportEntries && created.is_none() {
                        // Nothing was new: no change, no undo step.
                        s.vault = before;
                        return Ok(ApplyResult {
                            revision: s.revision,
                            created_id: None,
                            deletion: None,
                        });
                    }
                    if kind.undoable() {
                        s.history.record(before, kind);
                    } else {
                        s.history.clear();
                    }
                    s.revision = s.revision.saturating_add(1);
                    Ok(ApplyResult {
                        revision: s.revision,
                        created_id: created.map(|u| u.to_string()),
                        deletion,
                    })
                }
                Err(e) => {
                    s.vault = before;
                    Err(e)
                }
            }
        })
    }
}

fn perform(s: &mut State, command: Command, now: kpz_core::Timestamp) -> Result<Applied, VaultError> {
    let mut created = None;
    let mut deletion = None;
    let v = &mut s.vault;
    match command {
        Command::AddGroup { parent_id, name } => {
            created = Some(v.add_group(&uuid(&parent_id)?, &name, now)?);
        }
        Command::RenameGroup { group_id, name } => v.rename_group(&uuid(&group_id)?, &name, now)?,
        Command::EditGroup { group_id, changes } => {
            let changes = changes
                .into_iter()
                .map(GroupEdit::into_change)
                .collect::<Result<Vec<_>, _>>()?;
            v.edit_group(&uuid(&group_id)?, changes, now)?;
        }
        Command::MoveGroup {
            group_id,
            to_parent_id,
        } => v.move_group(&uuid(&group_id)?, &uuid(&to_parent_id)?, now)?,
        Command::DeleteGroup { group_id } => {
            deletion = Some(v.delete_group(&uuid(&group_id)?, now)?.into());
        }
        Command::AddEntry { group_id } => {
            created = Some(v.add_entry(&uuid(&group_id)?, now)?);
        }
        Command::NewEntry { group_id } => {
            created = Some(v.new_entry(&uuid(&group_id)?, now)?);
        }
        Command::EditEntry { entry_id, changes } => {
            let id = uuid(&entry_id)?;
            let changes = changes
                .into_iter()
                .map(|c: EntryEdit| c.into_changes(v, &id))
                .collect::<Result<Vec<_>, _>>()?
                .into_iter()
                .flatten()
                .collect();
            v.edit_entry(&id, changes, now)?;
        }
        Command::MoveEntry {
            entry_id,
            to_group_id,
        } => {
            v.move_entry(&uuid(&entry_id)?, &uuid(&to_group_id)?, now)?;
        }
        Command::DeleteEntry { entry_id } => {
            deletion = Some(v.delete_entry(&uuid(&entry_id)?, now)?.into());
        }
        Command::DuplicateEntry { entry_id } => {
            created = Some(v.duplicate_entry(&uuid(&entry_id)?, now)?);
        }
        Command::RestoreHistory { entry_id, index } => {
            let index = usize::try_from(index).map_err(|_| VaultError::NotFound)?;
            v.restore_history(&uuid(&entry_id)?, index, now)?;
        }
        Command::DeleteHistory { entry_id, index } => {
            let index = usize::try_from(index).map_err(|_| VaultError::NotFound)?;
            v.delete_history(&uuid(&entry_id)?, index)?;
        }
        Command::EmptyRecycleBin => v.empty_recycle_bin(now)?,
        Command::SetDatabaseSettings { settings } => v.set_database_settings(&settings.into(), now)?,
        Command::AddCustomIcon { png, name } => {
            created = Some(v.add_custom_icon(png, name, now)?);
        }
        Command::RemoveCustomIcon { icon_id } => v.remove_custom_icon(&uuid(&icon_id)?, now)?,
        Command::SetKdf { kdf: settings } => {
            v.set_kdf(kdf(settings)?, now);
            s.key_epoch = s.key_epoch.wrapping_add(1);
        }
        Command::SetCipher { cipher } => v.set_cipher(cipher.into(), now),
        Command::SetCompression { compression } => v.set_compression(compression.into(), now),
        Command::ChangeCredentials { credentials } => {
            if s.hw.is_some() {
                // Changing the parts of a hardware-key database is not supported yet.
                return Err(VaultError::Unsupported);
            }
            new_key_file(&credentials)?;
            let key = credentials.into_key()?;
            if key.is_empty() {
                return Err(VaultError::NoCredentials);
            }
            s.adopt_key(&key, now);
        }
        Command::CreatePasskey {
            group_id,
            entry_id,
            rp_id,
            user_name,
            user_handle,
        } => {
            let target = match (group_id, entry_id) {
                (Some(g), None) => kpz_core::PasskeyTarget::NewEntryIn(uuid(&g)?),
                (None, Some(e)) => kpz_core::PasskeyTarget::Entry(uuid(&e)?),
                _ => return Err(VaultError::InvalidArgument),
            };
            let (id, _) = v.create_passkey(target, &rp_id, &user_name, &user_handle, now)?;
            created = Some(id);
        }
        Command::SetUpOneTimeCode {
            group_id,
            entry_id,
            uri,
        } => {
            let settings = kpz_core::otp::parse_setup_link(uri.as_str())?;
            match (group_id, entry_id) {
                (Some(g), None) => {
                    let target = kpz_core::OtpTarget::NewEntryIn(uuid(&g)?);
                    created = Some(v.set_up_otp(target, &settings, now)?);
                }
                (None, Some(e)) => {
                    v.set_up_otp(kpz_core::OtpTarget::Entry(uuid(&e)?), &settings, now)?;
                }
                _ => return Err(VaultError::InvalidArgument),
            }
        }
    }
    Ok((created, deletion))
}
