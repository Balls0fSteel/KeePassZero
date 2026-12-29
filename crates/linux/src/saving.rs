//! An editor only submits a private vault. Encrypt and verify a recovery copy
//! before touching the destination, including when a second writer has won.
use crate::reader::Reader;
use kpz_ffi::desktop::{
    DB_LIMIT, FAILED, cost,
    dbsettings::SettingsChange,
    fields, looks,
    redo::{Made, Redo, SPARED, keep_beside_browser},
    same_fields, stage, transfer,
};
use kpz_ffi::{
    Command, Credentials, EntryEdit, HardwareKey, ImportFile, MergeReport, SaveOptions, Vault, VaultError,
    YubiKeyOtp,
};
use kpz_store::{Backups, FileIdentity, StoreError};
use std::fs::{self, File};
use std::io::ErrorKind;
use std::os::unix::fs::{DirBuilderExt, MetadataExt};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::{Arc, OnceLock};
use std::time::{SystemTime, UNIX_EPOCH};

pub type Result<T> = std::result::Result<T, &'static str>;
pub const KEPT: &str = "Save not confirmed. Open Recover for the encrypted pending copy.";
const READ_ONLY: &str =
    "Not saved: the file or its folder is read-only. Open Recover for the encrypted pending copy.";
const LINKED: &str =
    "Not saved: the file has a second name (a hard link). Open Recover for the encrypted pending copy.";
const FULL: &str = "Not saved: the disk is full. Open Recover for the encrypted pending copy.";
pub const CONFLICT: &str = "File changed or moved. Compare the pending copy in Recover.";
pub const ENCRYPT: &str = "Encryption failed. Locked without saving these changes.";
pub const DRAFT: &str = "Encrypted draft kept in Recover. The database was not changed.";
pub const LOST: &str = "Could not keep an encrypted draft. Unsaved changes were discarded.";
const INVALID: &str = "Cannot apply this change. Check the entry and group.";
const UNCERTAIN: &str = "Replacement completed but sync failed. Check the file and Recover.";

/// How many backups of a database a save keeps, for every writer of this process.
static BACKUPS: AtomicU32 = AtomicU32::new(looks::BACKUPS_DEFAULT);

pub fn set_backups(count: u32) {
    BACKUPS.store(looks::clamp_backups(count), Ordering::Relaxed);
}

#[derive(Clone, PartialEq, Eq)]
pub enum Target {
    Entry(String),
    New(String),
    Group(String),
    NewGroup(String),
}

/// The hardware key part of a new master key.
#[derive(Clone)]
pub enum Hardware {
    None,
    /// The key that protects the database now. It has to answer first, so that another key
    /// that happens to be attached does not take its place.
    Keep(Arc<YubiKeyOtp>),
    New(Arc<YubiKeyOtp>),
}

fn set_key(vault: &Vault, credentials: Credentials, hardware: Hardware, now: i64) -> Result<()> {
    const FAILED: &str = "Cannot use this master key. Nothing was changed.";
    let device = match hardware {
        Hardware::None => None,
        Hardware::Keep(device) => {
            encrypt_with(vault, true, true)?;
            Some(device)
        }
        Hardware::New(device) => Some(device),
    };
    let device = device.map(|d| d as Arc<dyn HardwareKey>);
    vault
        .change_credentials_with_hardware_key(credentials, device, now)
        .map_err(|e| match e {
            VaultError::Unsupported => {
                "The old KDBX 3.1 format cannot use a hardware key. Save another change first; that upgrades the file."
            }
            e => crate::hwkey::describe(&e).unwrap_or(FAILED),
        })
}

/// One edit, saved as one undo step.
pub enum Change {
    /// The fields of an entry, from its editor.
    Fields(Target, Vec<EntryEdit>),
    Group(Target, String),
    Delete(String),
    DeleteGroup(String),
    MoveEntry {
        id: String,
        to: String,
    },
    MoveGroup {
        id: String,
        to: String,
    },
    /// A copy beside the entry; the save selects it.
    Duplicate(String),
    Favorite {
        id: String,
        on: bool,
    },
    /// Edits of an entry made outside its editor: attachments, codes, passkeys, checks.
    Edit(String, Vec<EntryEdit>),
    /// Store a checked one-time code setup in a new entry of the group.
    NewCode {
        group: String,
        uri: kpz_ffi::SecretString,
    },
    RestoreHistory {
        id: String,
        index: u32,
    },
    DeleteHistory {
        id: String,
        index: u32,
    },
    EmptyRecycleBin,
    /// Add what is new in another program's export, in a new top-level group.
    Import(Arc<ImportFile>),
    /// Merge another copy of this database, opened with its master key. Says what came in.
    MergeFile(Vec<u8>, Arc<OnceLock<MergeReport>>),
    Settings(SettingsChange),
    /// A new master key: the password and key file, and the hardware key from now on.
    Key(Credentials, Hardware),
    /// What the browser changed in the open vault, which the snapshot holds already, and with
    /// `revoke` a pairing to remove.
    Browser {
        revoke: Option<String>,
    },
    Undo,
    Redo,
}

/// What a merge with a changed file has to do again: the merged file keeps its own key and
/// header, and a merge takes an entry from one side whole. All but `Browser` merge the vault
/// from before the change.
enum Again {
    Change(Redo),
    /// The settings that changed, key derivation and cipher.
    Settings(Redo, Vec<Command>),
    /// Only the vault from before the change has the key of the file.
    Key(Credentials, Hardware),
    Favorite(String, bool),
    /// The merged file still holds the pairing to remove, if any. The vault holds the rest.
    Browser(Option<String>),
}

fn set_favorite(vault: &Vault, id: &str, on: bool, now: i64) -> Result<bool> {
    let tags = vault.entry(id.into()).map_err(|_| INVALID)?.tags;
    let Some(edit) = fields::favorite_edit(&tags, on) else {
        return Ok(false);
    };
    vault
        .apply(
            Command::EditEntry {
                entry_id: id.into(),
                changes: vec![edit],
            },
            now,
        )
        .map_err(|_| INVALID)?;
    Ok(true)
}

impl Change {
    fn again(&self) -> Option<Again> {
        Some(match self {
            Self::Favorite { id, on } => Again::Favorite(id.clone(), *on),
            Self::Key(credentials, hardware) => Again::Key(credentials.clone(), hardware.clone()),
            Self::Browser { revoke } => Again::Browser(revoke.clone()),
            Self::Settings(change) => Again::Settings(
                Redo::Settings(change.settings.clone()),
                protection_commands(change),
            ),
            Self::Fields(Target::Entry(id), changes) | Self::Edit(id, changes) => {
                Again::Change(Redo::Edit(id.clone(), changes.clone()))
            }
            Self::Group(Target::Group(id), name) => {
                Again::Change(Redo::RenameGroup(id.clone(), name.clone()))
            }
            Self::DeleteHistory { id, index } => Again::Change(Redo::DeleteHistory(id.clone(), *index)),
            Self::Delete(id) => Again::Change(Redo::DeleteEntry(id.clone())),
            Self::DeleteGroup(id) => Again::Change(Redo::DeleteGroup(id.clone())),
            Self::EmptyRecycleBin => Again::Change(Redo::EmptyRecycleBin),
            _ => return None,
        })
    }

    /// Returns the entry to select.
    fn apply(self, vault: &Vault, now: i64) -> Result<Option<String>> {
        let run = |cmd| vault.apply(cmd, now).map_err(|_| INVALID);
        let edit = |entry_id: String, changes: Vec<EntryEdit>| {
            if changes.is_empty() {
                return Err(INVALID);
            }
            run(Command::EditEntry {
                entry_id: entry_id.clone(),
                changes,
            })?;
            Ok(Some(entry_id))
        };
        match self {
            Self::Fields(Target::New(group_id), changes) => {
                let id = run(Command::NewEntry { group_id })?.created_id.ok_or(INVALID)?;
                let done = edit(id, changes)?;
                vault.join_undo(2).map_err(|_| INVALID)?;
                return Ok(done);
            }
            Self::Fields(Target::Entry(id), changes) | Self::Edit(id, changes) => return edit(id, changes),
            Self::Fields(..) => return Err(INVALID),
            Self::Group(target, name) => {
                if name.trim().is_empty() {
                    return Err(INVALID);
                }
                run(match target {
                    Target::Group(group_id) => Command::RenameGroup { group_id, name },
                    Target::NewGroup(parent_id) => Command::AddGroup { parent_id, name },
                    _ => return Err(INVALID),
                })?;
            }
            Self::Delete(entry_id) => {
                run(Command::DeleteEntry { entry_id })?;
            }
            Self::DeleteGroup(group_id) => {
                run(Command::DeleteGroup { group_id })?;
            }
            Self::MoveEntry { id, to } => {
                run(Command::MoveEntry {
                    entry_id: id,
                    to_group_id: to,
                })?;
            }
            Self::MoveGroup { id, to } => {
                run(Command::MoveGroup {
                    group_id: id,
                    to_parent_id: to,
                })?;
            }
            Self::Duplicate(entry_id) => return Ok(run(Command::DuplicateEntry { entry_id })?.created_id),
            Self::Favorite { id, on } => {
                if !set_favorite(vault, &id, on, now)? {
                    return Err("Nothing changed.");
                }
            }
            Self::NewCode { group, uri } => {
                return Ok(run(Command::SetUpOneTimeCode {
                    group_id: Some(group),
                    entry_id: None,
                    uri,
                })?
                .created_id);
            }
            Self::RestoreHistory { id, index } => {
                run(Command::RestoreHistory {
                    entry_id: id.clone(),
                    index,
                })?;
                return Ok(Some(id));
            }
            Self::DeleteHistory { id, index } => {
                run(Command::DeleteHistory { entry_id: id, index })?;
            }
            Self::EmptyRecycleBin => {
                run(Command::EmptyRecycleBin)?;
            }
            Self::Import(file) => {
                let done = vault
                    .import_entries(&file, None, transfer::GROUP.into(), true, now)
                    .map_err(|_| "Cannot import that file. Nothing was changed.")?;
                if done.created_id.is_none() {
                    return Err("Every entry in that file is already here. Nothing was imported.");
                }
            }
            Self::MergeFile(bytes, came) => {
                cost::check(&bytes).map_err(
                    |_| "This file asks for unusually much memory or work to unlock, or is no KeePass database. Nothing was merged.",
                )?;
                let report = vault.reconcile_file(bytes, now).map_err(|e| match e {
                    VaultError::WrongKey => {
                        "This file needs the same master key as the open database, and has another one. Nothing was merged."
                    }
                    _ => crate::hwkey::describe(&e).unwrap_or(
                        "This file is damaged, is not a copy of the open database, or its changes do not fit together with the ones here. Nothing was merged.",
                    ),
                })?;
                if !report.changed {
                    return Err("Everything in that file is already here.");
                }
                let _ = came.set(report);
            }
            Self::Settings(change) => {
                let protection = protection_commands(&change);
                run(Command::SetDatabaseSettings {
                    settings: change.settings,
                })?;
                for command in protection {
                    run(command)?;
                }
            }
            Self::Key(credentials, hardware) => set_key(vault, credentials, hardware, now)?,
            Self::Browser { revoke } => {
                if let Some(name) = revoke
                    && !vault.revoke_browser_association(name, now).map_err(|_| INVALID)?
                {
                    return Err("That pairing is gone already.");
                }
            }
            Self::Undo => {
                vault.undo().map_err(|_| "There is nothing to undo.")?;
            }
            Self::Redo => {
                vault.redo().map_err(|_| "There is nothing to redo.")?;
            }
        }
        Ok(None)
    }
}

fn protection_commands(change: &SettingsChange) -> Vec<Command> {
    let kdf = change.kdf.map(|kdf| Command::SetKdf { kdf });
    let cipher = change.cipher.map(|cipher| Command::SetCipher { cipher });
    kdf.into_iter().chain(cipher).collect()
}

#[derive(Debug)]
pub enum Failure {
    Retry(&'static str),
    Lock(&'static str),
}

impl From<&'static str> for Failure {
    fn from(message: &'static str) -> Self {
        Self::Lock(message)
    }
}

pub struct Write {
    pub snapshot: Arc<Vault>,
    pub source: Source,
    pub root: PathBuf,
    pub change: Change,
    pub upgrade: bool,
}

#[derive(Clone)]
pub struct Source {
    pub requested: PathBuf,
    pub path: PathBuf,
    pub digest: String,
    pub identity: FileIdentity,
}

pub struct Saved {
    pub reader: Reader,
    pub selected: Option<String>,
    pub message: &'static str,
}

fn private_dir(dir: &Path) -> Result<()> {
    fs::DirBuilder::new()
        .recursive(true)
        .mode(0o700)
        .create(dir)
        .map_err(|_| FAILED)?;
    let meta = fs::symlink_metadata(dir).map_err(|_| FAILED)?;
    if !meta.is_dir() || meta.mode() & 0o077 != 0 {
        return Err(FAILED);
    }
    Ok(())
}

/// Whether a hardware key protects this database: every save asks it.
pub(crate) fn keyed(vault: &Vault) -> bool {
    vault.uses_hardware_key().unwrap_or(false)
}

pub(crate) fn encrypt(vault: &Vault, upgrade: bool) -> Result<Vec<u8>> {
    encrypt_with(vault, upgrade, true)
}

/// For a copy in Recover. It keeps the KDF seed of a database with a hardware key, so the key
/// is not asked, and opens with the same key as the file.
fn encrypt_copy(vault: &Vault) -> Result<Vec<u8>> {
    encrypt_with(vault, true, !keyed(vault))
}

fn encrypt_with(vault: &Vault, allow_upgrade: bool, renew_kdf_seed: bool) -> Result<Vec<u8>> {
    let options = SaveOptions {
        allow_upgrade,
        renew_kdf_seed,
    };
    let bytes = vault
        .save(options, None)
        .map_err(|e| crate::hwkey::describe(&e).unwrap_or(ENCRYPT))?;
    if bytes.len() as u64 > DB_LIMIT {
        return Err("The edited database exceeds 512 MiB.");
    }
    Ok(bytes)
}

/// The same state and advisory lock are used by all Linux writers.
pub fn recovery_root() -> Option<PathBuf> {
    let absolute = |name| {
        std::env::var_os(name)
            .map(PathBuf::from)
            .filter(|p| p.is_absolute())
    };
    absolute("XDG_STATE_HOME")
        .or_else(|| absolute("HOME").map(|home| home.join(".local/state")))
        .map(|state| state.join("keepasszero/recovery"))
}

pub fn recovery_path(root: &Path, path: &Path) -> bool {
    path.starts_with(root) || path.extension().is_some_and(|s| s.eq_ignore_ascii_case("bak"))
}

pub fn prepare_folder(root: &Path, digest: &str) -> Result<PathBuf> {
    if digest.len() != 64 || !digest.bytes().all(|c| c.is_ascii_hexdigit()) {
        return Err(FAILED);
    }
    private_dir(root)?;
    let folder = root.join(digest);
    private_dir(&folder)?;
    Ok(folder)
}

pub fn writer(folder: &Path) -> Result<File> {
    let guard = File::open(folder).map_err(|_| FAILED)?;
    guard
        .try_lock()
        .map_err(|_| "Another writer is saving. Please retry.")?;
    Ok(guard)
}

impl Write {
    fn prepare(&self) -> Result<PathBuf> {
        if recovery_path(&self.root, &self.source.path) {
            return Err("Recovery copies are read-only.");
        }
        prepare_folder(&self.root, &self.source.digest)
    }

    /// Called only on a worker. A draft can be converted without upgrading
    /// the user's file. The draft itself is never a replacement candidate.
    pub fn draft(self) -> Result<PathBuf> {
        let folder = self.prepare()?;
        self.change.apply(&self.snapshot, now()?)?;
        let data = encrypt_copy(&self.snapshot)?;
        stage(&folder, &data, &self.snapshot)
    }

    pub fn commit(self) -> std::result::Result<Saved, Failure> {
        self.commit_or_keep(&mut None)
    }

    /// `commit`. When the hardware key did not answer, the change can be tried again; `kept`
    /// is then an encrypted copy of it in Recover, for a database that was locked meanwhile.
    /// The caller removes the copy when the change is still open.
    pub fn commit_or_keep(self, kept: &mut Option<PathBuf>) -> std::result::Result<Saved, Failure> {
        let folder = self.prepare().map_err(Failure::Retry)?;
        let now = now()?;
        let mut vault = self.snapshot;
        // The content of an edited entry must show in a merged file. Of the other changes a
        // merge keeps what the core's rules say, except those it would drop: they are redone.
        let content = matches!(
            self.change,
            Change::Fields(Target::New(_), _) | Change::NewCode { .. } | Change::RestoreHistory { .. }
        );
        let step = match self.change {
            Change::Undo => Some("The file changed elsewhere. Nothing was undone."),
            Change::Redo => Some("The file changed elsewhere. Nothing was redone."),
            _ => None,
        };
        let again = match self.change.again() {
            Some(redo) => Some((vault.edit_snapshot().map_err(|_| ENCRYPT)?, redo)),
            None => None,
        };
        let selected = self.change.apply(&vault, now).map_err(Failure::Retry)?;
        let mut bytes = match encrypt(&vault, self.upgrade) {
            Ok(bytes) => bytes,
            Err(text) if keyed(&vault) => {
                *kept = encrypt_copy(&vault)
                    .and_then(|data| stage(&folder, &data, &vault))
                    .ok();
                return Err(Failure::Retry(text));
            }
            Err(text) => return Err(text.into()),
        };
        let pending = stage(&folder, &bytes, &vault).map_err(Failure::Retry)?;
        let path = &self.source.path;
        // A per-database directory lock survives replacement of the database
        // inode. The kernel releases it on close, including after a crash.
        let _guard = writer(&folder).map_err(|_| KEPT)?;
        let mut backed_up = self.source.identity.clone();
        let write =
            |v: &Vault, data: &[u8], expected: &FileIdentity| self.source.replace(&folder, v, data, expected);
        let mut message = "Saved and verified";
        let written = match write(&vault, &bytes, &self.source.identity) {
            Ok(id) => id,
            Err(StoreError::Changed) if step.is_some() => {
                // Going back would take the other program's changes along. The refresh that
                // follows merges them and starts without undo steps.
                let _ = fs::remove_file(&pending);
                return Err(Failure::Retry(step.unwrap_or(CONFLICT)));
            }
            Err(StoreError::Changed) => {
                let meta = fs::symlink_metadata(path).map_err(|_| CONFLICT)?;
                if !meta.is_file() {
                    return Err(KEPT.into());
                }
                if meta.permissions().readonly() {
                    return Err(READ_ONLY.into());
                }
                if meta.nlink() != 1 {
                    return Err(LINKED.into());
                }
                let disk = kpz_store::load_bounded(path, DB_LIMIT).map_err(|_| CONFLICT)?;
                cost::check(&disk.bytes).map_err(|_| CONFLICT)?;
                let merge = |local: &Vault| local.merged_for_save(&disk.bytes, now).map_err(|_| CONFLICT);
                let mut check = content.then(|| selected.clone()).flatten();
                let merged = match &again {
                    None | Some((_, Again::Browser(_))) => merge(&vault)?.0,
                    Some((before, _)) => merge(before)?.0,
                };
                let mut spared = false;
                let merged = match again {
                    None => merged,
                    Some((before, Again::Change(redo))) => {
                        // Here even when nothing of it was left to do.
                        let binned = |v: &Vault| {
                            let entry = redo.entry().and_then(|id| v.entry(id.into()).ok());
                            entry.is_some_and(|e| e.in_recycle_bin)
                        };
                        match redo.apply(&before, &merged, now) {
                            Ok(Made::Clash) => return Err(CONFLICT.into()),
                            Ok(_) if binned(&merged) && !binned(&before) => {
                                return Err(CONFLICT.into());
                            }
                            Ok(made) => {
                                spared = made == Made::Spared;
                                merged
                            }
                            Err(_) if redo.merges_whole() => {
                                check = redo.entry().map(str::to_owned);
                                merge(&vault)?.0
                            }
                            Err(_) => return Err(CONFLICT.into()),
                        }
                    }
                    Some((before, Again::Settings(redo, protection))) => {
                        redo.apply(&before, &merged, now).map_err(|_| CONFLICT)?;
                        for command in protection {
                            merged.apply(command, now).map_err(|_| CONFLICT)?;
                        }
                        merged
                    }
                    Some((_, Again::Key(credentials, hardware))) => {
                        set_key(&merged, credentials, hardware, now).map_err(|_| CONFLICT)?;
                        merged
                    }
                    Some((_, Again::Favorite(id, on))) => {
                        set_favorite(&merged, &id, on, now).map_err(|_| CONFLICT)?;
                        merged
                    }
                    Some((_, Again::Browser(revoke))) => {
                        keep_beside_browser(&vault, &merged, now).map_err(|_| CONFLICT)?;
                        if let Some(name) = revoke {
                            merged
                                .revoke_browser_association(name, now)
                                .map_err(|_| CONFLICT)?;
                        }
                        merged
                    }
                };
                // Never claim a successful edit if a later entry or deletion won.
                // Keep both versions for a deliberate comparison in that case.
                // An entry edited in the recycle bin may be there.
                let binned = |v: &Vault, id: &str| v.entry(id.into()).map_or(true, |e| e.in_recycle_bin);
                if let Some(id) = &check
                    && (!same_fields(&vault, &merged, id) || (binned(&merged, id) && !binned(&vault, id)))
                {
                    return Err(CONFLICT.into());
                }
                vault = merged;
                bytes = encrypt(&vault, self.upgrade).map_err(|_| KEPT)?;
                message = if spared {
                    SPARED
                } else {
                    "Merged outside changes and saved"
                };
                backed_up = disk.identity.clone();
                write(&vault, &bytes, &disk.identity).map_err(store_failure)?
            }
            Err(error) => return Err(store_failure(error).into()),
        };
        let current = kpz_store::load_bounded(path, DB_LIMIT).map_err(|_| KEPT)?;
        if current.identity.sha256 != written.sha256 || current.bytes != bytes {
            return Err(CONFLICT.into());
        }
        // The file has the vault's key now; an older one is of no more use.
        let _ = vault.file_written();
        if vault.info().map_err(|_| KEPT)?.needs_upgrade {
            vault = vault.reopen_verified(&current.bytes).map_err(|_| KEPT)?;
        }
        let source = Source {
            identity: current.identity.clone(),
            ..self.source
        };
        let mut reader = Reader::from_vault(vault, source).map_err(|_| KEPT)?;
        if crate::sync::record(&folder, &current.bytes, &current.identity, Some(&backed_up)).is_err() {
            // The pending version may predate a concurrent merge.
            message = "Saved. Checkpoint unavailable. Pending copy retained in Recover.";
        } else {
            if fs::remove_file(pending).is_err() {
                message = "Saved. An extra pending copy remains in Recover.";
            }
            // Empty baseline deliberately rechecks siblings that arrived during editing.
            reader.monitor(Default::default());
        }
        if let Some(warning) = reader.notice {
            message = warning;
        }
        Ok(Saved {
            reader,
            selected,
            message,
        })
    }
}

impl Source {
    pub(crate) fn replace(
        &self,
        folder: &Path,
        v: &Vault,
        data: &[u8],
        expected: &FileIdentity,
    ) -> kpz_store::Result<FileIdentity> {
        let policy = Backups {
            dir: folder.to_owned(),
            keep: BACKUPS.load(Ordering::Relaxed) as usize,
        };
        let path = &self.path;
        let meta = fs::symlink_metadata(path).map_err(|_| StoreError::Changed)?;
        if self.requested.canonicalize().as_ref().ok() != Some(path)
            || !meta.is_file()
            || meta.permissions().readonly()
            || meta.nlink() != 1
            || kpz_store::path_digest(path).ok().as_ref() != Some(&self.digest)
        {
            return Err(StoreError::Changed);
        }
        // Renaming in a writable directory alone can bypass a read-only
        // ACL on the original. Check write access without truncating it.
        File::options()
            .write(true)
            .open(path)
            .map_err(|e| StoreError::Io {
                step: kpz_store::Step::CheckUnchanged,
                kind: e.kind(),
            })?;
        kpz_store::save(path, data, Some(expected), Some(&policy), |read| {
            v.verify_saved(read.to_vec(), None).is_ok()
        })
    }
}

pub(crate) fn now() -> Result<i64> {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs() as i64)
        .map_err(|_| FAILED)
}

fn store_failure(error: StoreError) -> &'static str {
    match error {
        StoreError::Changed => CONFLICT,
        StoreError::Io {
            step: kpz_store::Step::SyncDir,
            ..
        } => UNCERTAIN,
        // Not the file: the folder for the backups.
        StoreError::Io {
            step: kpz_store::Step::Backup,
            kind: ErrorKind::PermissionDenied | ErrorKind::ReadOnlyFilesystem,
        } => KEPT,
        StoreError::Io { kind, .. } => match kind {
            ErrorKind::PermissionDenied | ErrorKind::ReadOnlyFilesystem => READ_ONLY,
            ErrorKind::StorageFull | ErrorKind::QuotaExceeded => FULL,
            _ => KEPT,
        },
        _ => KEPT,
    }
}

pub struct CopyInfo {
    pub path: PathBuf,
    pub pending: bool,
    pub checkpoint: bool,
    pub modified: i64,
    subsecond: i64,
    pub size: u64,
    pub database: String,
}

pub fn copies(root: &Path) -> Result<Vec<CopyInfo>> {
    let mut list = Vec::new();
    if !root.try_exists().map_err(|_| FAILED)? {
        return Ok(list);
    }
    private_dir(root)?;
    for item in fs::read_dir(root).map_err(|_| FAILED)? {
        let item = item.map_err(|_| FAILED)?;
        let database = item.file_name().to_string_lossy().into_owned();
        if database.len() != 64
            || !database.bytes().all(|c| c.is_ascii_hexdigit())
            || !item.file_type().is_ok_and(|t| t.is_dir())
        {
            continue;
        }
        for file in fs::read_dir(item.path()).map_err(|_| FAILED)? {
            let file = file.map_err(|_| FAILED)?;
            let name = file.file_name();
            let name = name.to_string_lossy();
            let pending = name.starts_with("pending-");
            let checkpoint = name == crate::sync::CHECKPOINT;
            if !(pending || checkpoint || name.starts_with("kpz-backup-"))
                || !name.ends_with(".bak")
                || !file.file_type().is_ok_and(|t| t.is_file())
            {
                continue;
            }
            if let Ok(meta) = file.metadata() {
                list.push(CopyInfo {
                    path: file.path(),
                    pending,
                    checkpoint,
                    modified: meta.mtime(),
                    subsecond: meta.mtime_nsec(),
                    size: meta.len(),
                    database: database.clone(),
                });
            }
        }
    }
    list.sort_by_key(|c| std::cmp::Reverse((c.modified, c.subsecond, c.pending)));
    Ok(list)
}

#[cfg(test)]
pub(crate) mod tests;
