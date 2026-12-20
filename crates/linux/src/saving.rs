//! An editor only submits a private vault. Encrypt and verify a recovery copy
//! before touching the destination, including when a second writer has won.
use crate::reader::{Reader, check_cost};
use kpz_ffi::desktop::{DB_LIMIT, FAILED, same_fields, stage};
use kpz_ffi::{Command, EntryEdit, SaveOptions, Vault};
use kpz_store::{Backups, FileIdentity, StoreError};
use std::fs::{self, File};
use std::os::unix::fs::{DirBuilderExt, MetadataExt};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{SystemTime, UNIX_EPOCH};

pub type Result<T> = std::result::Result<T, &'static str>;
pub const KEPT: &str = "Save not confirmed. Open Recover for the encrypted pending copy.";
pub const CONFLICT: &str = "File changed or moved. Compare the pending copy in Recover.";
pub const ENCRYPT: &str = "Encryption failed. Locked without saving these changes.";
pub const DRAFT: &str = "Encrypted draft kept in Recover. The database was not changed.";
pub const LOST: &str = "Could not keep an encrypted draft. Unsaved changes were discarded.";
const INVALID: &str = "Cannot apply this change. Check the entry and group.";
const UNCERTAIN: &str = "Replacement completed but sync failed. Check the file and Recover.";

#[derive(Clone, PartialEq, Eq)]
pub enum Target {
    Entry(String),
    New(String),
    Group(String),
    NewGroup(String),
}

pub enum Change {
    Fields(Target, Vec<EntryEdit>),
    Group(Target, String),
    Delete(String),
}

impl Change {
    fn apply(self, vault: &Vault, now: i64) -> Result<Option<String>> {
        let run = |cmd| vault.apply(cmd, now).map_err(|_| INVALID);
        match self {
            Self::Fields(target, changes) => {
                let id = match target {
                    Target::Entry(id) => id,
                    Target::New(group_id) => {
                        run(Command::AddEntry { group_id })?.created_id.ok_or(INVALID)?
                    }
                    _ => return Err(INVALID),
                };
                if changes.is_empty() {
                    return Err(INVALID);
                }
                run(Command::EditEntry {
                    entry_id: id.clone(),
                    changes,
                })?;
                Ok(Some(id))
            }
            Self::Group(target, name) => {
                if name.trim().is_empty() {
                    return Err(INVALID);
                }
                run(match target {
                    Target::Group(group_id) => Command::RenameGroup { group_id, name },
                    Target::NewGroup(parent_id) => Command::AddGroup { parent_id, name },
                    _ => return Err(INVALID),
                })?;
                Ok(None)
            }
            Self::Delete(entry_id) => {
                run(Command::DeleteEntry { entry_id })?;
                Ok(None)
            }
        }
    }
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

pub(crate) fn encrypt(vault: &Vault, upgrade: bool) -> Result<Vec<u8>> {
    let bytes = vault
        .save(
            SaveOptions {
                allow_upgrade: upgrade,
                renew_kdf_seed: true,
            },
            None,
        )
        .map_err(|_| ENCRYPT)?;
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
    pub fn draft(self) -> Result<()> {
        let folder = self.prepare()?;
        self.change.apply(&self.snapshot, now()?)?;
        let data = encrypt(&self.snapshot, true)?;
        stage(&folder, &data, &self.snapshot)?;
        Ok(())
    }

    pub fn commit(self) -> std::result::Result<Saved, Failure> {
        let folder = self.prepare().map_err(Failure::Retry)?;
        let now = now()?;
        let mut vault = self.snapshot;
        let selected = self.change.apply(&vault, now).map_err(Failure::Retry)?;
        let mut bytes = encrypt(&vault, self.upgrade)?;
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
            Err(StoreError::Changed) => {
                let meta = fs::symlink_metadata(path).map_err(|_| CONFLICT)?;
                if !meta.is_file() || meta.permissions().readonly() || meta.nlink() != 1 {
                    return Err(KEPT.into());
                }
                let disk = kpz_store::load_bounded(path, DB_LIMIT).map_err(|_| CONFLICT)?;
                check_cost(&disk.bytes).map_err(|_| CONFLICT)?;
                let (merged, _) = vault.merged_for_save(&disk.bytes, now).map_err(|_| CONFLICT)?;
                // Never claim a successful edit if a later entry or deletion won.
                // Keep both versions for a deliberate comparison in that case.
                if let Some(id) = &selected {
                    if !same_fields(&vault, &merged, id)
                        || !merged
                            .entries(String::new(), Default::default())
                            .map_err(|_| CONFLICT)?
                            .iter()
                            .any(|e| &e.id == id)
                    {
                        return Err(CONFLICT.into());
                    }
                } else {
                    // Structural edits and deletions require the original revision.
                    return Err(CONFLICT.into());
                }
                vault = merged;
                bytes = encrypt(&vault, self.upgrade).map_err(|_| KEPT)?;
                message = "Merged outside changes and saved";
                backed_up = disk.identity.clone();
                write(&vault, &bytes, &disk.identity).map_err(store_failure)?
            }
            Err(error) => return Err(store_failure(error).into()),
        };
        let current = kpz_store::load_bounded(path, DB_LIMIT).map_err(|_| KEPT)?;
        if current.identity.sha256 != written.sha256 || current.bytes != bytes {
            return Err(CONFLICT.into());
        }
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
            keep: 10,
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
