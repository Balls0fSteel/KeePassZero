//! An editor works on a private snapshot. The displayed vault is replaced
//! only after the encrypted bytes have been verified and committed.
use super::{
    session::{DB_LIMIT, Opened},
    sync,
};
use kpz_ffi::desktop::batch::Batch;
use kpz_ffi::desktop::redo::{Made, Redo, keep_beside_browser};
pub use kpz_ffi::desktop::{FAILED, FIELDS, export_encrypted, recover};
use kpz_ffi::desktop::{pending_path, same_fields, stage};
use kpz_ffi::{
    Command, Credentials, EntryEdit, HardwareKey, ImportFile, SaveOptions, SecretString, Vault, VaultError,
    YubiKeyOtp,
};
use kpz_store::{Backups, FileIdentity, StoreError};
use std::fs::{self, OpenOptions};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

pub type Result<T> = std::result::Result<T, &'static str>;
pub const CONFLICT: &str = "File changed or moved. Your edits are in Recover → pending. Compare both copies.";
/// The same for a change that came while nothing was being saved.
pub const CHANGED: &str = "The file was moved, changed or has another key now. Unlock it again. Your last version is in Recover → pending.";
pub const KEPT: &str = "Save failed. Find your encrypted edits in Recover → pending.";
pub const READ_ONLY: &str = "The database file is read-only. Nothing was changed in it. Find your encrypted edits in Recover → pending.";
pub const DRAFT: &str = "Draft kept as an encrypted copy. Choose Recover and open a pending file.";

#[derive(Clone)]
pub enum Target {
    New(String),
    Existing(String),
    /// A group, move or delete command. It saves through the same verified,
    /// merging path as an entry edit and carries no field changes.
    Structure(Change),
}

/// New master key parts. Never printed or compared.
#[derive(Clone)]
pub struct KeyChange(pub Credentials);
impl std::fmt::Debug for KeyChange {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("KeyChange")
    }
}

/// A change of what protects the database that involves a hardware key (D15): the new
/// password and key file (either may be empty when a key stays) and the key to use from
/// now on, or none. It cannot be applied as a command: the vault asks the key, once, at the
/// change (a touch). It is applied to the private snapshot like any change, so a refusal or a
/// failed save leaves the visible vault as it was.
#[derive(Clone)]
pub struct HwKeyChange {
    pub credentials: Credentials,
    pub device: Option<Arc<YubiKeyOtp>>,
}
impl std::fmt::Debug for HwKeyChange {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("HwKeyChange")
    }
}

impl HwKeyChange {
    /// Apply the change to `vault` (may wait for a touch: a worker calls this).
    fn apply(&self, vault: &Vault, now: i64) -> std::result::Result<(), Failure> {
        let device = self.device.clone().map(|d| d as Arc<dyn HardwareKey>);
        vault
            .change_credentials_with_hardware_key(self.credentials.clone(), device, now)
            .map_err(|e| match (&e, super::hwkey::describe(&e)) {
                (_, Some(text)) => Failure::Device(text),
                (VaultError::NoCredentials, _) => Failure::Device(
                    "A database needs a password, a key file or a hardware key. Nothing was changed.",
                ),
                (VaultError::Unsupported, _) => {
                    Failure::Device("A KDBX 3.1 database cannot use a hardware key. Nothing was changed.")
                }
                _ => Failure::Device("Cannot change the master key. Nothing was changed."),
            })
    }
}

pub use kpz_ffi::desktop::dbsettings::SettingsChange;

/// What a merge must put back after it rebased the change on a changed disk
/// copy. The merge keeps the disk copy's header and keys, so a change of the
/// key, the KDF or the cipher would be lost without this.
#[derive(Default)]
pub struct Rebase {
    /// Merge this snapshot instead of the edited one: the disk copy still has
    /// the old credentials, which only the snapshot from before the change holds.
    merge_from: Option<Arc<Vault>>,
    reapply: Vec<Command>,
    /// A key change to apply again to the merged copy (R13). It may ask the key once more
    /// (a touch); a refusal then is a conflict: the encrypted version stays in Recover.
    reapply_key: Option<HwKeyChange>,
    /// Set or clear the favorite tag again (entry, on), on the tags the disk copy has.
    reapply_favorite: Option<(String, bool)>,
    /// An edit of an entry, the settings that changed or a deletion, made again on the
    /// merged copy, so that nothing changed elsewhere is taken back and nothing is lost.
    redo: Option<Redo>,
    /// The snapshot holds logins updated from the browser: keep what else changed in them.
    browser: bool,
    /// The change cannot be made on another copy: if the file changed, write nothing and say this.
    refuse: Option<&'static str>,
}

impl Rebase {
    fn redo(before: &Vault, redo: Redo) -> Result<Self> {
        Ok(Self {
            merge_from: Some(before.edit_snapshot().map_err(|_| FAILED)?),
            redo: Some(redo),
            ..Self::default()
        })
    }
}

/// One group or placement command. Deletion follows the core's recycle bin rule.
#[derive(Clone, Debug)]
pub enum Change {
    AddGroup {
        parent: String,
        name: String,
    },
    RenameGroup {
        id: String,
        name: String,
    },
    DeleteGroup {
        id: String,
    },
    DeleteEntry {
        id: String,
    },
    MoveEntry {
        id: String,
        to: String,
    },
    /// Make history version `index` the current entry; the present one goes to history.
    RestoreHistory {
        id: String,
        index: u32,
    },
    DeleteHistory {
        id: String,
        index: u32,
    },
    /// Remove everything in the recycle bin for good.
    EmptyRecycleBin,
    MoveGroup {
        id: String,
        to: String,
    },
    Settings(SettingsChange),
    /// New credentials for the next save (not for a hardware-key vault).
    Key(KeyChange),
    /// New credentials and a hardware key added, kept, replaced or removed.
    HwKey(HwKeyChange),
    /// Store the one-time code of a checked setup link: in `entry`, or in a new entry of
    /// `group` (exactly one of the two).
    OneTimeCode {
        group: Option<String>,
        entry: Option<String>,
        uri: SecretString,
    },
    /// Take the one-time code or the passkey out of an entry.
    Remove {
        id: String,
        what: EntryEdit,
    },
    /// Add the entries of another program's export in a new top-level group, without those
    /// already here. The new entries have ids of their own from the moment they are applied to
    /// the private snapshot, so a merge with a changed file adds them once and drops none; it
    /// is never applied a second time.
    Import {
        file: Arc<ImportFile>,
        group: String,
    },
    /// A copy of an entry beside it; the save selects the copy.
    DuplicateEntry {
        id: String,
    },
    /// Take back the last change of this session, or make it again.
    Undo,
    Redo,
    /// Mark an entry as a favorite with its tag, or take the tag away.
    Favorite {
        id: String,
        on: bool,
    },
    /// The same for all chosen entries.
    Batch(Batch),
}

/// Set or clear the favorite tag, starting from the tags the entry has in `vault`. `false`
/// when it was that way already and nothing changed.
fn set_favorite(vault: &Vault, id: &str, on: bool, now: i64) -> std::result::Result<bool, VaultError> {
    let tags = vault.entry(id.into())?.tags;
    let Some(edit) = super::fields::favorite_edit(&tags, on) else {
        return Ok(false);
    };
    vault.apply(
        Command::EditEntry {
            entry_id: id.into(),
            changes: vec![edit],
        },
        now,
    )?;
    Ok(true)
}

/// Undo and redo exchange the whole content, so a merge with a changed file would not take
/// anything back: the newer entries of the file win.
pub const NOT_UNDONE: &str = "The file changed elsewhere. Nothing was undone.";
pub const NOT_REDONE: &str = "The file changed elsewhere. Nothing was redone.";

/// Nothing in the export is new.
pub const NOTHING_NEW: &str = "Every entry in that file is already here. Nothing was imported.";

impl Change {
    /// The commands to apply, in order.
    fn commands(self) -> Vec<Command> {
        match self {
            Change::Settings(SettingsChange {
                settings,
                kdf,
                cipher,
            }) => {
                let mut list = vec![Command::SetDatabaseSettings { settings }];
                list.extend(kdf.map(|kdf| Command::SetKdf { kdf }));
                list.extend(cipher.map(|cipher| Command::SetCipher { cipher }));
                list
            }
            other => other.command().into_iter().collect(),
        }
    }

    /// What a merge with a changed disk copy has to redo; see [`Rebase`].
    fn rebase(&self, before: &Arc<Vault>) -> Result<Option<Rebase>> {
        Ok(match self {
            Change::Key(KeyChange(credentials)) => Some(Rebase {
                merge_from: Some(before.edit_snapshot().map_err(|_| FAILED)?),
                reapply: vec![Command::ChangeCredentials {
                    credentials: credentials.clone(),
                }],
                ..Default::default()
            }),
            Change::Settings(SettingsChange {
                kdf,
                cipher,
                settings,
            }) => {
                let mut reapply: Vec<Command> = kdf.iter().map(|kdf| Command::SetKdf { kdf: *kdf }).collect();
                reapply.extend(cipher.iter().map(|cipher| Command::SetCipher { cipher: *cipher }));
                Some(Rebase {
                    merge_from: Some(before.edit_snapshot().map_err(|_| FAILED)?),
                    reapply,
                    redo: Some(Redo::Settings(settings.clone())),
                    ..Default::default()
                })
            }
            Change::RenameGroup { id, name } => {
                Some(Rebase::redo(before, Redo::RenameGroup(id.clone(), name.clone()))?)
            }
            Change::DeleteHistory { id, index } => {
                Some(Rebase::redo(before, Redo::DeleteHistory(id.clone(), *index))?)
            }
            Change::DeleteEntry { id } => Some(Rebase::redo(before, Redo::DeleteEntry(id.clone()))?),
            Change::DeleteGroup { id } => Some(Rebase::redo(before, Redo::DeleteGroup(id.clone()))?),
            Change::EmptyRecycleBin => Some(Rebase::redo(before, Redo::EmptyRecycleBin)?),
            Change::OneTimeCode {
                entry: Some(id), uri, ..
            } => {
                let edit = EntryEdit::SetOneTimeCode { uri: uri.clone() };
                Some(Rebase::redo(before, Redo::Edit(id.clone(), vec![edit]))?)
            }
            Change::Remove { id, what } => {
                Some(Rebase::redo(before, Redo::Edit(id.clone(), vec![what.clone()]))?)
            }
            Change::Batch(batch) => batch.redo().map(|r| Rebase::redo(before, r)).transpose()?,
            _ => None,
        })
    }

    fn command(self) -> Option<Command> {
        Some(match self {
            Change::EmptyRecycleBin => Command::EmptyRecycleBin,
            Change::MoveGroup { id, to } => Command::MoveGroup {
                group_id: id,
                to_parent_id: to,
            },
            Change::Key(KeyChange(credentials)) => Command::ChangeCredentials { credentials },
            // Vault calls of their own, made by `Write::commit_at`.
            Change::HwKey(_)
            | Change::Import { .. }
            | Change::DuplicateEntry { .. }
            | Change::Undo
            | Change::Redo
            | Change::Batch(_)
            | Change::Favorite { .. } => return None,
            // `commands` splits this one up before it gets here.
            Change::Settings(SettingsChange { settings, .. }) => Command::SetDatabaseSettings { settings },
            Change::AddGroup { parent, name } => Command::AddGroup {
                parent_id: parent,
                name,
            },
            Change::RenameGroup { id, name } => Command::RenameGroup { group_id: id, name },
            Change::DeleteGroup { id } => Command::DeleteGroup { group_id: id },
            Change::DeleteEntry { id } => Command::DeleteEntry { entry_id: id },
            Change::MoveEntry { id, to } => Command::MoveEntry {
                entry_id: id,
                to_group_id: to,
            },
            Change::RestoreHistory { id, index } => Command::RestoreHistory { entry_id: id, index },
            Change::DeleteHistory { id, index } => Command::DeleteHistory { entry_id: id, index },
            Change::OneTimeCode { group, entry, uri } => Command::SetUpOneTimeCode {
                group_id: group,
                entry_id: entry,
                uri,
            },
            Change::Remove { id, what } => Command::EditEntry {
                entry_id: id,
                changes: vec![what],
            },
        })
    }
}

pub struct Write {
    pub path: PathBuf,
    pub expected: FileIdentity,
    pub folder: PathBuf,
    pub target: Target,
    pub changes: Vec<EntryEdit>,
    pub upgrade: bool,
    pub draft_only: bool,
}

pub struct Saved {
    pub opened: Opened,
    pub selected: String,
    pub merged: bool,
    pub draft_kept: bool,
    pub encrypted: Vec<u8>,
    pub refreshed: bool,
    pub report: sync::Report,
}

#[cfg(windows)]
pub fn folder() -> Option<PathBuf> {
    std::env::var_os("LOCALAPPDATA")
        .map(PathBuf::from)
        .filter(|p| p.is_absolute())
        .map(|p| p.join("KeePassZero").join("Backups"))
}

/// `path` for a Win32 call, NUL terminated. The standard library opens paths beyond the old
/// 260 character limit by itself, but a call of our own needs the `\\?\` form for them,
/// unless the administrator lifted the limit. Without it a database in a deep folder opened
/// and then could not be saved.
#[cfg(windows)]
fn long_path(path: &Path) -> Vec<u16> {
    use std::os::windows::ffi::OsStrExt;
    use std::path::{Component, Prefix};
    let full = std::path::absolute(path).unwrap_or_else(|_| path.to_path_buf());
    let text: Vec<u16> = full.as_os_str().encode_wide().collect();
    let prefix = match full.components().next() {
        _ if text.len() < 240 => None,
        Some(Component::Prefix(p)) => match p.kind() {
            Prefix::Disk(_) => Some((r"\\?\", 0)),
            Prefix::UNC(..) => Some((r"\\?\UNC\", 2)),
            _ => None,
        },
        _ => None,
    };
    let (lead, skip) = prefix.unwrap_or(("", 0));
    lead.encode_utf16()
        .chain(text.into_iter().skip(skip))
        .chain([0])
        .collect()
}

#[cfg(windows)]
fn replace(temp: &Path, destination: &Path) -> std::io::Result<()> {
    use windows_sys::Win32::Storage::FileSystem::ReplaceFileW;
    let from = long_path(temp);
    let to = long_path(destination);
    // One try: a scanner or indexer can make it fail for a moment, but the store tries again
    // itself and looks before each try whether the database is still the one that was read.
    // SAFETY: both UTF-16 paths are terminated and live through this synchronous
    // call. Keep the existing file's ACL. Never ignore a metadata merge failure.
    let ok = unsafe {
        ReplaceFileW(
            to.as_ptr(),
            from.as_ptr(),
            std::ptr::null(),
            0,
            std::ptr::null(),
            std::ptr::null(),
        )
    };
    if ok == 0 {
        Err(std::io::Error::last_os_error())
    } else {
        Ok(())
    }
}

#[cfg(not(windows))]
fn replace(temp: &Path, destination: &Path) -> std::io::Result<()> {
    fs::rename(temp, destination)
}

/// The file carries the read-only attribute, so a save cannot replace it.
pub fn read_only(path: &Path) -> bool {
    fs::metadata(path).is_ok_and(|m| m.permissions().readonly())
}

/// Saves of a form or of browser changes that are still running, in every window.
static WRITES: AtomicUsize = AtomicUsize::new(0);

/// Counts one of them from before its thread starts until it is dropped.
pub struct Busy(());
impl Busy {
    pub fn new() -> Self {
        WRITES.fetch_add(1, Ordering::SeqCst);
        Self(())
    }
}
impl Drop for Busy {
    fn drop(&mut self) {
        WRITES.fetch_sub(1, Ordering::SeqCst);
    }
}

/// Wait until no such save runs, at most `limit`: Windows is about to end the process.
pub fn finish_writes(limit: Duration) {
    let start = Instant::now();
    while WRITES.load(Ordering::SeqCst) > 0 && start.elapsed() < limit {
        std::thread::sleep(Duration::from_millis(10));
    }
}

pub type Outcome = std::result::Result<Saved, Failure>;

pub enum Failure {
    Resume,
    Unstaged(&'static str),
    Stored(&'static str),
    // Storage failed, but the verified KDBX can still be exported after locking.
    InMemory(Vec<u8>),
    /// The hardware key could not be used (unplugged, not touched, cancelled, wrong key).
    /// Nothing was written and nothing was lost: the edits stay where they were and the
    /// session stays open, so the user can plug the key in and save again.
    Device(&'static str),
}

impl From<&'static str> for Failure {
    fn from(reason: &'static str) -> Self {
        Self::Unstaged(reason)
    }
}
impl std::fmt::Display for Failure {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(match self {
            Self::Resume => "Cannot reconcile the previous session.",
            Self::Unstaged(message) | Self::Stored(message) | Self::Device(message) => message,
            Self::InMemory(_) => "Encrypted draft awaits export.",
        })
    }
}
impl std::fmt::Debug for Failure {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        std::fmt::Display::fmt(self, f)
    }
}
impl std::error::Error for Failure {}

/// Encrypt the vault. A hardware-key vault asks its key here (a touch), so this may wait.
/// `keep_seed`: for the copy a lock keeps (a draft in Recover): a hardware-key vault is
/// saved with the KDF seed it has, which needs no key at all while its key is cached, so a
/// lock never waits for a touch (review R1). The copy opens with the same credentials and
/// key as the file on disk.
fn encrypt(vault: &Vault, upgrade: bool, keep_seed: bool) -> std::result::Result<Vec<u8>, Failure> {
    let hardware = vault.uses_hardware_key().unwrap_or(false);
    let bytes = vault
        .save(
            SaveOptions {
                allow_upgrade: upgrade,
                renew_kdf_seed: !(hardware && keep_seed),
            },
            None,
        )
        .map_err(|e| match super::hwkey::describe(&e) {
            Some(text) if hardware => Failure::Device(text),
            _ => Failure::Unstaged("Cannot encrypt these changes. Check the file format."),
        })?;
    if bytes.len() as u64 > DB_LIMIT {
        return Err("The edited database exceeds 512 MiB.".into());
    }
    Ok(bytes)
}

/// Whether `vault` has a hardware key (its saves ask the key).
#[cfg(test)]
pub fn is_keyed(vault: &Vault) -> bool {
    vault.uses_hardware_key().unwrap_or(false)
}

impl Write {
    pub fn commit(self, vault: Arc<Vault>) -> Outcome {
        let now = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map_err(|_| FAILED)?
            .as_secs() as i64;
        self.commit_at(vault, now)
    }

    fn commit_at(self, vault: Arc<Vault>, now: i64) -> Outcome {
        let structure = matches!(self.target, Target::Structure(_));
        if self.changes.is_empty() && !structure {
            return Err("No changes to save.".into());
        }
        // Every command applied below is undone again if the write fails before
        // anything is staged, so a failed save leaves the vault as it was. The
        // vault is a private snapshot with its own undo steps, and each applied
        // command is exactly one step.
        let mut applied = 0usize;
        let rollback = |vault: &Vault, applied: usize| {
            for _ in 0..applied {
                let _ = vault.undo();
            }
        };
        let mut rebase = None;
        let selected = match self.target {
            Target::Structure(Change::HwKey(change)) => {
                // The key is asked here, before anything changes. A refusal leaves the
                // snapshot as it was, and a failed save drops the snapshot with the change
                // in it: the visible vault never sees a change that was not saved.
                //
                // The disk copy may change before the write (R13). It then still has the
                // old protection, which only a snapshot from before the change holds, so
                // keep one for the merge.
                let before = vault.edit_snapshot().map_err(|_| FAILED)?;
                change.apply(&vault, now)?;
                rebase = Some(Rebase {
                    merge_from: Some(before),
                    reapply: Vec::new(),
                    reapply_key: Some(change),
                    ..Default::default()
                });
                String::new()
            }
            Target::Structure(Change::Import { file, group }) => {
                let done = vault
                    .import_entries(&file, None, group, true, now)
                    .map_err(|_| "Cannot import that file. Nothing was changed.")?;
                if done.created_id.is_none() {
                    return Err(NOTHING_NEW.into());
                }
                applied += 1;
                String::new()
            }
            Target::Structure(change @ (Change::Undo | Change::Redo)) => {
                // The private snapshot carries the undo steps. It is dropped if the save fails.
                let undo = matches!(change, Change::Undo);
                if undo { vault.undo() } else { vault.redo() }.map_err(|_| {
                    if undo {
                        "There is nothing to undo."
                    } else {
                        "There is nothing to redo."
                    }
                })?;
                rebase = Some(Rebase {
                    refuse: Some(if undo { NOT_UNDONE } else { NOT_REDONE }),
                    ..Default::default()
                });
                String::new()
            }
            Target::Structure(Change::DuplicateEntry { id }) => {
                let done = vault
                    .apply(Command::DuplicateEntry { entry_id: id }, now)
                    .map_err(|_| "Cannot duplicate this entry.")?;
                applied += 1;
                match done.created_id {
                    Some(id) => id,
                    None => {
                        rollback(&vault, applied);
                        return Err(FAILED.into());
                    }
                }
            }
            Target::Structure(Change::Favorite { id, on }) => {
                // A merge takes a whole entry from one side. If the disk copy changed, merge
                // the state from before this edit and set the tag again there, so that tags
                // and values changed in that entry elsewhere stay.
                let before = vault.edit_snapshot().map_err(|_| FAILED)?;
                if !set_favorite(&vault, &id, on, now).map_err(|_| "Cannot change this entry.")? {
                    return Err("No changes to save.".into());
                }
                applied += 1;
                rebase = Some(Rebase {
                    merge_from: Some(before),
                    reapply_favorite: Some((id, on)),
                    ..Default::default()
                });
                String::new()
            }
            Target::Structure(Change::Batch(batch)) => {
                // One undo step for all of them, or no change at all.
                rebase = Change::Batch(batch.clone()).rebase(&vault)?;
                if !batch
                    .apply(&vault, now)
                    .map_err(|_| "Cannot apply this change. Nothing was changed.")?
                {
                    return Err("No changes to save.".into());
                }
                applied += 1;
                String::new()
            }
            Target::Structure(change) => {
                // No entry values are submitted, so a merge has no local
                // edit to keep apart. The core's merge rules decide.
                rebase = change.rebase(&vault)?;
                for command in change.commands() {
                    vault
                        .apply(command, now)
                        .map_err(|_| "Cannot apply this change.")?;
                    applied += 1;
                }
                String::new()
            }
            Target::New(group_id) => {
                let created = vault
                    .apply(Command::AddEntry { group_id }, now)
                    .map_err(|_| FAILED)?;
                applied += 1;
                match created.created_id {
                    Some(id) => id,
                    None => {
                        rollback(&vault, applied);
                        return Err(FAILED.into());
                    }
                }
            }
            Target::Existing(id) => {
                rebase = Some(Rebase::redo(
                    &vault,
                    Redo::Edit(id.clone(), self.changes.clone()),
                )?);
                id
            }
        };
        if !structure {
            let edit = vault.apply(
                Command::EditEntry {
                    entry_id: selected.clone(),
                    changes: self.changes,
                },
                now,
            );
            if edit.is_err() {
                // The new entry must not stay behind empty.
                rollback(&vault, applied);
                return Err("Cannot apply these changes.".into());
            }
            applied += 1;
        }
        let bytes = match encrypt(&vault, self.upgrade, self.draft_only) {
            Ok(bytes) => bytes,
            Err(failure) => {
                rollback(&vault, applied);
                return Err(failure);
            }
        };
        let pending = match stage(&self.folder, &bytes, &vault) {
            Ok(path) => path,
            Err(_) => {
                vault.verify_saved(bytes.clone(), None).map_err(|_| FAILED)?;
                return Err(Failure::InMemory(bytes));
            }
        };
        if self.draft_only {
            return Err(Failure::Stored(DRAFT));
        }
        // One save is one step to undo, however many commands it took.
        let _ = vault.join_undo(u32::try_from(applied).unwrap_or(u32::MAX));
        Revision {
            path: self.path,
            folder: self.folder,
            selected,
            bytes,
        }
        .finish(
            vault,
            Some(pending),
            now,
            Mode::Save(&self.expected, self.upgrade, rebase.as_ref()),
        )
    }
}

/// Save what the vault already holds: changes that came from the browser (a saved login, a
/// pairing). The same verified path as an edit from the form: encrypt, stage a recovery copy,
/// replace the file only if it is still the one this session read, verify the readback, and
/// merge with a changed disk copy (the merge keeps the local changes). No entry values are
/// submitted, so the merge has no draft to keep apart.
pub struct Flush {
    pub path: PathBuf,
    pub expected: FileIdentity,
    pub folder: PathBuf,
    pub upgrade: bool,
    /// Only stage the encrypted copy in the recovery folder (the file needs an upgrade the
    /// user has not agreed to, and the window is locking).
    pub draft_only: bool,
}

impl Flush {
    /// `vault` is a private snapshot (`edit_snapshot`) taken while no browser request could
    /// change the visible vault.
    pub fn commit(self, vault: Arc<Vault>) -> Outcome {
        let now = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map_err(|_| FAILED)?
            .as_secs() as i64;
        let bytes = encrypt(&vault, self.upgrade, self.draft_only)?;
        let pending = match stage(&self.folder, &bytes, &vault) {
            Ok(path) => path,
            Err(_) => {
                vault.verify_saved(bytes.clone(), None).map_err(|_| FAILED)?;
                return Err(Failure::InMemory(bytes));
            }
        };
        if self.draft_only {
            return Err(Failure::Stored(DRAFT));
        }
        let rebase = Rebase {
            browser: true,
            ..Rebase::default()
        };
        Revision {
            path: self.path,
            folder: self.folder,
            selected: String::new(),
            bytes,
        }
        .finish(
            vault,
            Some(pending),
            now,
            Mode::Save(&self.expected, self.upgrade, Some(&rebase)),
        )
    }
}

/// A verified local revision. A late provider replacement must be merged
/// before any write, even if it races back to the original file identity.
pub struct Revision {
    pub path: PathBuf,
    pub folder: PathBuf,
    pub selected: String,
    pub bytes: Vec<u8>,
}

enum Mode<'a> {
    Save(&'a FileIdentity, bool, Option<&'a Rebase>),
    Resume(&'a FileIdentity),
    Update(Option<&'a Path>),
}

pub fn resume(path: PathBuf, folder: PathBuf, expected: FileIdentity, vault: Arc<Vault>) -> Outcome {
    fs::create_dir_all(&folder).map_err(|_| Failure::Resume)?;
    let now = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_err(|_| Failure::Resume)?
        .as_secs() as i64;
    Revision {
        path,
        folder,
        selected: String::new(),
        bytes: Vec::new(),
    }
    .finish(vault, None, now, Mode::Resume(&expected))
    .map_err(|_| Failure::Resume)
}

/// Whether the history of the entry in `merged` has the version `ours`.
fn in_history(merged: &Vault, ours: &kpz_ffi::EntryDetail) -> bool {
    merged.entry_history(ours.id.clone()).is_ok_and(|versions| {
        versions
            .iter()
            .any(|v| v.entry.modified == ours.modified && v.entry.fields == ours.fields)
    })
}

impl Revision {
    #[cfg(test)]
    pub fn reconcile(self, vault: Arc<Vault>) -> Outcome {
        self.update(vault, None)
    }

    pub fn update(self, vault: Arc<Vault>, manual: Option<&Path>) -> Outcome {
        // Preserve the exact last verified ciphertext, including when a
        // provider has replaced the file with an unreadable or unrelated one.
        let pending = fs::create_dir_all(&self.folder)
            .map_err(|_| FAILED)
            .and_then(|_| pending_path(&self.folder))
            .and_then(|p| export_encrypted(&self.bytes, &p).map(|_| p));
        let Ok(pending) = pending else {
            return Err(Failure::InMemory(self.bytes));
        };
        let now = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map_err(|_| Failure::Stored(KEPT))?
            .as_secs() as i64;
        match self.finish(vault, Some(pending), now, Mode::Update(manual)) {
            Err(Failure::Stored(CONFLICT)) => Err(Failure::Stored(CHANGED)),
            other => other,
        }
    }

    fn finish(self, vault: Arc<Vault>, pending: Option<PathBuf>, now: i64, mode: Mode<'_>) -> Outcome {
        // Serialize cooperating Windows instances. Stale lock files are harmless:
        // the lock is held by the handle, never by the existence of the file.
        let guard = OpenOptions::new()
            .create(true)
            .truncate(false)
            .write(true)
            .open(self.folder.join("writer.lock"))
            .map_err(|_| Failure::Stored(KEPT))?;
        // Let two near-simultaneous saves serialize, then reconcile the
        // second against the first. Never wait indefinitely for another app.
        let start = std::time::Instant::now();
        loop {
            match guard.try_lock() {
                Ok(()) => break,
                Err(fs::TryLockError::WouldBlock) if start.elapsed().as_secs() < 2 => {
                    std::thread::sleep(std::time::Duration::from_millis(25));
                }
                Err(_) => return Err(Failure::Stored(KEPT)),
            }
        }
        let policy = Backups {
            dir: self.folder,
            keep: kpz_ffi::desktop::looks::clamp_backups(super::settings::current().backups) as usize,
        };
        let write = |v: &Vault, data: &[u8], expected: &FileIdentity| {
            if read_only(&self.path) {
                return Err(StoreError::Io {
                    step: kpz_store::Step::Replace,
                    kind: std::io::ErrorKind::PermissionDenied,
                });
            }
            kpz_store::replace_verified(
                &self.path,
                data,
                expected,
                &policy,
                |readback| v.verify_saved(readback.to_vec(), None).is_ok(),
                replace,
            )
        };
        // One bounded retry. Never write a merge against anything except
        // the exact disk revision that participated in it.
        let mut merged = false;
        let mut draft_kept = false;
        let mut vault = vault;
        let selected = self.selected;
        let mut refreshed = false;
        let bytes = self.bytes;
        let mut report = sync::Report::default();
        let initial = match mode {
            Mode::Save(id, ..) => Some(write(&vault, &bytes, id)),
            _ => None,
        };
        let identity = match initial {
            Some(Ok(id)) => id,
            None | Some(Err(StoreError::Changed)) => {
                if let Mode::Save(
                    _,
                    _,
                    Some(Rebase {
                        refuse: Some(why), ..
                    }),
                ) = mode
                {
                    if let Some(file) = &pending {
                        let _ = super::retry::remove_file("pending", file);
                    }
                    return Err(Failure::Unstaged(why));
                }
                drop(bytes);
                let disk =
                    kpz_store::load_bounded(&self.path, DB_LIMIT).map_err(|_| Failure::Stored(CONFLICT))?;
                super::cost::check(&disk.bytes).map_err(|_| Failure::Stored(CONFLICT))?;
                // The entry to compare with the draft afterwards, if any.
                let mut compare = (!selected.is_empty()).then(|| selected.clone());
                let mut taken = false;
                let update = matches!(mode, Mode::Update(_));
                let (combined, mut needs_write) = if let Mode::Resume(expected) = mode {
                    if disk.identity != *expected {
                        return Err(Failure::Resume);
                    }
                    (vault.clone(), false)
                } else {
                    let (source, reapply) = match mode {
                        Mode::Save(_, _, Some(r)) => {
                            (r.merge_from.as_ref().unwrap_or(&vault), r.reapply.as_slice())
                        }
                        _ => (&vault, [].as_slice()),
                    };
                    // The disk copy is merged into the private snapshot. A hardware-key
                    // vault asks its key here only if the file's KDF seed differs from the
                    // one the stored key answers (a touch, ended by Cancel, a lock or close).
                    let merge = |source: &Vault| {
                        source.merged_for_save(&disk.bytes, now).map_err(|e| {
                            match super::hwkey::describe(&e) {
                                // The key could not be used: nothing was changed, stay open.
                                Some(text) if matches!(mode, Mode::Update(_)) => Failure::Device(text),
                                // An edit is staged in Recover; the visible vault is untouched.
                                _ => Failure::Stored(CONFLICT),
                            }
                        })
                    };
                    let (mut combined, mut changed) = merge(source)?;
                    if let Mode::Save(
                        _,
                        _,
                        Some(Rebase {
                            redo: Some(redo),
                            merge_from: Some(before),
                            ..
                        }),
                    ) = mode
                    {
                        let binned = |v: &Vault| {
                            let entry = redo.entry().and_then(|id| v.entry(id.into()).ok());
                            entry.is_some_and(|e| e.in_recycle_bin)
                        };
                        let made = redo.apply(before, &combined, now);
                        if made == Ok(Made::Clash) {
                            return Err(Failure::Stored(CONFLICT));
                        }
                        if let Ok(made) = made {
                            report.spared = made == Made::Spared;
                            changed = true;
                            compare = None;
                            // Edited, but deleted elsewhere: the draft shows it was here.
                            taken = binned(&combined) && !binned(before);
                        } else if redo.merges_whole() {
                            // The merge rules decide, and the encrypted draft stays when they
                            // are against the edit.
                            (combined, changed) = merge(&vault)?;
                            compare = redo.entry().map(str::to_owned);
                        } else {
                            return Err(Failure::Stored(CONFLICT));
                        }
                    }
                    // The disk copy keeps its own header and key: redo the change of key, KDF or cipher.
                    if let Mode::Save(
                        _,
                        _,
                        Some(Rebase {
                            reapply_key: Some(change),
                            ..
                        }),
                    ) = mode
                    {
                        // The new key may be asked once more here (a touch). Whatever goes
                        // wrong, the encrypted local version is already in Recover.
                        change
                            .apply(&combined, now)
                            .map_err(|_| Failure::Stored(CONFLICT))?;
                        changed = true;
                    }
                    if let Mode::Save(_, _, Some(Rebase { browser: true, .. })) = mode {
                        keep_beside_browser(&vault, &combined, now).map_err(|_| Failure::Stored(CONFLICT))?;
                    }
                    if let Mode::Save(_, _, Some(r)) = mode
                        && let Some((id, on)) = &r.reapply_favorite
                    {
                        changed |=
                            set_favorite(&combined, id, *on, now).map_err(|_| Failure::Stored(CONFLICT))?;
                    }
                    for command in reapply {
                        combined
                            .apply(command.clone(), now)
                            .map_err(|_| Failure::Stored(CONFLICT))?;
                        changed = true;
                    }
                    (combined, changed)
                };
                drop(disk.bytes);
                if !matches!(mode, Mode::Save(..)) {
                    let previous = if matches!(mode, Mode::Resume(_)) {
                        Some(sync::checkpoint(&policy.dir, &self.path).map_err(|_| Failure::Resume)?)
                    } else {
                        None
                    };
                    let manual = if let Mode::Update(p) = mode { p } else { None };
                    report = sync::collect(
                        &combined,
                        &self.path,
                        &disk.identity,
                        previous.as_deref(),
                        manual,
                        now,
                    );
                    needs_write |= report.changed();
                }
                // A file that lacked nothing of ours was changed after our edit, not against it: the
                // history of the entry shows ours. Else a deletion or a newer edit removed it.
                let compare = compare.filter(|id| {
                    !update
                        || vault
                            .entry(id.clone())
                            .is_ok_and(|ours| needs_write || !in_history(&combined, &ours))
                });
                draft_kept = taken || compare.is_some_and(|id| !same_fields(&vault, &combined, &id));
                vault = combined;
                merged = true;
                if !matches!(mode, Mode::Save(..)) && !needs_write {
                    refreshed = true;
                    disk.identity
                } else {
                    let merged_bytes = encrypt(&vault, matches!(mode, Mode::Save(_, true, _)), false)
                        .map_err(|_| Failure::Stored(KEPT))?;
                    write(&vault, &merged_bytes, &disk.identity).map_err(|e| match e {
                        StoreError::Changed => Failure::Stored(CONFLICT),
                        _ => Failure::Stored(KEPT),
                    })?
                }
            }
            Some(Err(_)) if read_only(&self.path) => return Err(Failure::Stored(READ_ONLY)),
            Some(Err(_)) => return Err(Failure::Stored(KEPT)),
        };
        // Never retire the recovery file if an uncoordinated writer won the swap.
        let current = kpz_store::load_bounded(&self.path, DB_LIMIT).map_err(|_| Failure::Stored(KEPT))?;
        if current.identity.sha256 != identity.sha256 {
            return Err(Failure::Stored(CONFLICT));
        }
        // The file has the vault's key now; an older one is of no more use.
        let _ = vault.file_written();
        if !report.checkpoint_failed {
            report.checkpoint_failed = !sync::remember(
                &policy.dir,
                &self.path,
                &current,
                match mode {
                    Mode::Save(old, ..) => Some(old),
                    _ => None,
                },
            );
        }
        if !draft_kept
            && !report.checkpoint_failed
            && let Some(file) = pending
        {
            // A scanner or indexer can hold the file for a moment; if it still fails the copy
            // is kept (an extra recovery file is harmless, a lost one is not).
            let _ = super::retry::remove_file("pending", &file);
        }
        Ok(Saved {
            opened: Opened {
                vault,
                identity: current.identity,
            },
            selected,
            merged,
            draft_kept,
            encrypted: current.bytes,
            refreshed,
            report,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::settings;
    use kpz_ffi::{Credentials, SecretBytes};
    type Test = std::result::Result<(), Box<dyn std::error::Error>>;
    const FAST: &str = "k40_aeskdf10_aes_pw.kdbx";
    fn fixture(name: &str) -> PathBuf {
        Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../tests/fixtures")
            .join(name)
    }
    struct Scratch(PathBuf);
    impl Scratch {
        fn new() -> Result<Self> {
            let path = pending_path(&std::env::temp_dir())?.with_extension("tests");
            fs::create_dir(&path).map_err(|_| FAILED)?;
            Ok(Self(path))
        }
        /// No copy with this prefix is left; on failure say which are, and what the retries saw.
        #[track_caller]
        fn none(&self, prefix: &str) {
            self.count(prefix, 0);
        }
        #[track_caller]
        fn count(&self, prefix: &str, want: usize) {
            let found = self.copies(prefix);
            assert!(
                found.len() == want,
                "wanted {want} `{prefix}` copies, found {:?}; folder: {:?}; retries: {}",
                found.iter().filter_map(|p| p.file_name()).collect::<Vec<_>>(),
                fs::read_dir(self.0.join("Backups"))
                    .into_iter()
                    .flatten()
                    .flatten()
                    .map(|e| e.file_name())
                    .collect::<Vec<_>>(),
                super::super::retry::log()
            );
        }
        fn copies(&self, prefix: &str) -> Vec<PathBuf> {
            fs::read_dir(self.0.join("Backups"))
                .into_iter()
                .flatten()
                .flatten()
                .filter(|f| f.file_name().to_string_lossy().starts_with(prefix))
                .map(|d| d.path())
                .collect()
        }
        fn write(&self, opened: &Opened) -> Result<Write> {
            let group = opened.vault.info().map_err(|_| FAILED)?.root_group_id;
            Ok(Write {
                path: self.0.join("test.kdbx"),
                folder: self.0.join("Backups"),
                expected: opened.identity.clone(),
                target: Target::New(group),
                changes: vec![EntryEdit::SetField {
                    name: FIELDS.first().ok_or(FAILED)?.to_string(),
                    value: SecretString::new("Unicode 測試".into()),
                    protect: None,
                }],
                upgrade: false,
                draft_only: false,
            })
        }
    }
    impl Drop for Scratch {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }
    fn open(path: &Path, key: bool) -> Result<Opened> {
        let file = kpz_store::load_bounded(path, DB_LIMIT).map_err(|_| FAILED)?;
        let key_file = if key {
            Some(SecretBytes::new(
                fs::read(fixture("gen_keyfile_raw32.key")).map_err(|_| FAILED)?,
            ))
        } else {
            None
        };
        let password = if key { "fixturepass" } else { "demopass" };
        let vault = Vault::open(
            file.bytes,
            Credentials {
                key_file,
                password: Some(SecretBytes::new(password.as_bytes().to_vec())),
            },
            None,
        )
        .map_err(|_| FAILED)?;
        Ok(Opened {
            vault,
            identity: file.identity,
        })
    }
    fn revision(d: &Scratch, saved: &Saved) -> Revision {
        Revision {
            path: d.0.join("test.kdbx"),
            folder: d.0.join("Backups"),
            selected: saved.selected.clone(),
            bytes: saved.encrypted.clone(),
        }
    }

    fn reopen(d: &Scratch) -> std::result::Result<Saved, Box<dyn std::error::Error>> {
        let path = d.0.join("test.kdbx");
        let primary = open(&path, false)?;
        Ok(resume(
            path,
            d.0.join("Backups"),
            primary.identity,
            primary.vault.edit_snapshot()?,
        )?)
    }

    #[test]
    fn a_database_in_a_very_deep_folder_with_other_letters_is_saved() -> Test {
        let mut d = Scratch::new()?;
        let top = d.0.clone();
        // Well beyond 260 characters, whatever the temporary folder is called.
        for _ in 0..6 {
            d.0.push(format!("árvíztűrő 測試 {}", "x".repeat(40)));
        }
        fs::create_dir_all(&d.0)?;
        let path = d.0.join("test.kdbx");
        fs::copy(fixture(FAST), &path)?;
        let base = open(&path, false)?;
        let saved = d.write(&base)?.commit(base.vault.edit_snapshot()?)?;
        open(&path, false)?.vault.entry(saved.selected.clone())?;
        // A merge with a changed file takes the same way.
        fs::copy(fixture(FAST), &path)?;
        let merged = d
            .write(&saved.opened)?
            .commit(saved.opened.vault.edit_snapshot()?)?;
        assert!(merged.merged);
        open(&path, false)?.vault.entry(saved.selected)?;
        d.0 = top;
        Ok(())
    }

    #[test]
    fn a_read_only_file_is_left_alone_and_named_as_the_reason() -> Test {
        let d = Scratch::new()?;
        let path = d.0.join("test.kdbx");
        fs::copy(fixture(FAST), &path)?;
        let base = open(&path, false)?;
        let before = fs::read(&path)?;
        let original = fs::metadata(&path)?.permissions();
        let mut locked = original.clone();
        locked.set_readonly(true);
        fs::set_permissions(&path, locked)?;
        assert!(read_only(&path));
        let result = d.write(&base)?.commit(base.vault.edit_snapshot()?);
        fs::set_permissions(&path, original)?;
        assert!(matches!(result, Err(Failure::Stored(READ_ONLY))));
        assert!(fs::read(&path)? == before);
        d.count("pending-", 1);
        Ok(())
    }

    #[test]
    fn an_import_is_one_edit_that_a_changed_file_neither_loses_nor_doubles() -> Test {
        const CSV: &[u8] = b"name,url,username,password\n\
            Import one,https://one.example,u,first-pass\nImport two,https://two.example,u,second-pass\n";
        let import = |d: &Scratch, base: &Opened| -> std::result::Result<Write, Box<dyn std::error::Error>> {
            let mut write = d.write(base)?;
            write.target = Target::Structure(Change::Import {
                file: ImportFile::read(SecretBytes::new(CSV.to_vec()))?,
                group: "Imported".into(),
            });
            write.changes = Vec::new();
            Ok(write)
        };
        // The new group, and how many imported entries there are.
        let count = |vault: &Vault| -> std::result::Result<(usize, usize), VaultError> {
            Ok((
                vault.groups()?.iter().filter(|g| g.name == "Imported").count(),
                vault
                    .entries("Import".into(), kpz_ffi::SearchOptions::default())?
                    .iter()
                    .filter(|e| e.title.as_deref().is_some_and(|t| t.starts_with("Import ")))
                    .count(),
            ))
        };
        let d = Scratch::new()?;
        let path = d.0.join("test.kdbx");
        fs::copy(fixture(FAST), &path)?;
        let base = open(&path, false)?;
        // Another program adds an entry after this session read the file.
        let other = d.write(&base)?.commit(base.vault.edit_snapshot()?)?;
        let merged = import(&d, &base)?.commit(base.vault.edit_snapshot()?)?;
        assert!(merged.merged && !merged.draft_kept);
        let disk = open(&path, false)?;
        assert_eq!(count(&disk.vault)?, (1, 2));
        disk.vault.entry(other.selected)?;
        d.none("pending-");
        // The visible vault was never touched, and reconciling again adds nothing.
        assert_eq!(count(&base.vault)?, (0, 0));
        let again = revision(&d, &merged).reconcile(merged.opened.vault.edit_snapshot()?)?;
        assert_eq!(count(&again.opened.vault)?, (1, 2));
        // The same file again: refused, and nothing is written.
        let before = fs::read(&path)?;
        let refused = import(&d, &again.opened)?.commit(again.opened.vault.edit_snapshot()?);
        assert!(matches!(refused, Err(Failure::Unstaged(NOTHING_NEW))));
        assert!(fs::read(&path)? == before);
        // A file that is gone: the import is in the recovery copy, not lost.
        let snapshot = base.vault.edit_snapshot()?;
        let write = import(&d, &base)?;
        fs::remove_file(&path)?;
        assert!(matches!(write.commit(snapshot), Err(Failure::Stored(_))));
        let pending = d.copies("pending-").pop().ok_or(FAILED)?;
        assert_eq!(count(&open(&pending, false)?.vault)?, (1, 2));
        Ok(())
    }

    #[test]
    fn a_favorite_and_a_copy_keep_what_changed_on_disk() -> Test {
        let d = Scratch::new()?;
        let path = d.0.join("test.kdbx");
        fs::copy(fixture(FAST), &path)?;
        let base = open(&path, false)?;
        let all = |vault: &Vault| vault.entries(String::new(), kpz_ffi::SearchOptions::default());
        let id = all(&base.vault)?.first().ok_or(FAILED)?.id.clone();
        let change = |base: &Opened, change: Change| -> Result<Write> {
            let mut write = d.write(base)?;
            write.target = Target::Structure(change);
            write.changes = Vec::new();
            Ok(write)
        };
        let star = |on| Change::Favorite { id: id.clone(), on };
        let start = SystemTime::now().duration_since(UNIX_EPOCH)?.as_secs() as i64;
        // Elsewhere the entry gets tags and another user name after this session read the file.
        let mut other = d.write(&base)?;
        other.target = Target::Existing(id.clone());
        other.changes = vec![
            EntryEdit::SetTags {
                tags: Some("work;Bank".into()),
            },
            EntryEdit::SetField {
                name: "UserName".into(),
                value: SecretString::new("elsewhere".into()),
                protect: None,
            },
        ];
        other.commit_at(base.vault.edit_snapshot()?, start + 10)?;
        let saved = change(&base, star(true))?.commit_at(base.vault.edit_snapshot()?, start + 20)?;
        assert!(saved.merged && !saved.draft_kept);
        let entry = open(&path, false)?.vault.entry(id.clone())?;
        assert_eq!(entry.tags, ["work", "Bank", "Favorite"]);
        assert_eq!(entry.user_name.as_deref(), Some("elsewhere"));
        d.none("pending-");
        // Nothing to do is refused, and taking the tag away leaves the others.
        let again = change(&saved.opened, star(true))?.commit(saved.opened.vault.edit_snapshot()?);
        assert!(matches!(again, Err(Failure::Unstaged(_))));
        let off =
            change(&saved.opened, star(false))?.commit_at(saved.opened.vault.edit_snapshot()?, start + 30)?;
        assert!(!off.merged);
        assert_eq!(off.opened.vault.entry(id.clone())?.tags, ["work", "Bank"]);
        // A copy merges once with another program's entry, and the save names it.
        let added = d.write(&off.opened)?.commit(off.opened.vault.edit_snapshot()?)?;
        let copy = change(&off.opened, Change::DuplicateEntry { id: id.clone() })?
            .commit(off.opened.vault.edit_snapshot()?)?;
        assert!(copy.merged && !copy.draft_kept && copy.selected != id);
        let disk = open(&path, false)?.vault;
        assert_eq!(disk.entry(copy.selected)?.user_name.as_deref(), Some("elsewhere"));
        disk.entry(added.selected)?;
        assert_eq!(all(&disk)?.len(), all(&base.vault)?.len() + 2);
        Ok(())
    }

    #[test]
    fn an_edit_keeps_a_passkey_and_writes_the_usual_aes_kdf_id() -> Test {
        const USUAL: [u8; 16] = [
            0xC9, 0xD9, 0xF3, 0x9A, 0x62, 0x8A, 0x44, 0x60, 0xBF, 0x74, 0x0D, 0x08, 0xC1, 0x8A, 0x4F, 0xEA,
        ];
        let d = Scratch::new()?;
        let path = d.0.join("test.kdbx");
        fs::copy(fixture(FAST), &path)?;
        let base = open(&path, false)?;
        let id = base
            .vault
            .apply(
                Command::CreatePasskey {
                    group_id: Some(base.vault.info()?.root_group_id),
                    entry_id: None,
                    rp_id: "example.org".into(),
                    user_name: "demo".into(),
                    user_handle: vec![1, 2, 3],
                },
                1_800_000_000,
            )?
            .created_id
            .ok_or(FAILED)?;
        let fields = |vault: &Vault| -> std::result::Result<Vec<(String, Vec<u8>)>, VaultError> {
            vault
                .entry(id.clone())?
                .fields
                .into_iter()
                .filter(|f| f.name.starts_with("KPEX_PASSKEY_"))
                .map(|f| Ok((f.name.clone(), vault.reveal(id.clone(), f.name)?)))
                .collect()
        };
        let before = fields(&base.vault)?;
        assert!(before.len() >= 4);
        let mut write = d.write(&base)?;
        write.target = Target::Existing(id.clone());
        write.commit(base.vault.edit_snapshot()?)?;
        let saved = open(&path, false)?;
        assert!(fields(&saved.vault)? == before, "the passkey is unchanged");
        assert!(
            saved
                .vault
                .passkey_assert(id.clone(), vec![0; 32], 1_800_000_000)
                .is_ok()
        );
        let bytes = fs::read(&path)?;
        let header = bytes.get(..1024.min(bytes.len())).ok_or(FAILED)?;
        assert!(
            header.windows(16).any(|w| w == USUAL),
            "KeePassium knows this id only"
        );
        Ok(())
    }

    #[test]
    fn a_failed_edit_leaves_the_vault_as_it_was() -> Test {
        let d = Scratch::new()?;
        let path = d.0.join("test.kdbx");
        fs::copy(fixture(FAST), &path)?;
        let base = open(&path, false)?;
        let vault = base.vault.edit_snapshot()?;
        let all = kpz_ffi::SearchOptions {
            include_recycle_bin: true,
            ..Default::default()
        };
        let before = (vault.entries(String::new(), all.clone())?, vault.groups()?);
        let bad = || EntryEdit::RemoveAttachment {
            name: "no-such-attachment".into(),
        };
        // New entry, then an edit the core refuses: no empty entry stays.
        let mut write = d.write(&base)?;
        write.changes = vec![bad()];
        assert!(write.commit(vault.clone()).is_err());
        assert_eq!(
            (vault.entries(String::new(), all.clone())?, vault.groups()?),
            before
        );
        // Same for an existing entry whose edit is refused after a good change.
        let id = before.0.first().ok_or(FAILED)?.id.clone();
        let mut write = d.write(&base)?;
        write.target = Target::Existing(id);
        write.changes.push(bad());
        assert!(write.commit(vault.clone()).is_err());
        assert_eq!(
            (vault.entries(String::new(), all.clone())?, vault.groups()?),
            before
        );
        // The vault is still usable and saves a good change.
        d.write(&base)?.commit(vault.clone())?;
        assert_eq!(vault.entries(String::new(), all)?.len(), before.0.len() + 1);
        Ok(())
    }

    #[test]
    fn closed_session_and_conflict_copies_reconcile_once() -> Test {
        let d = Scratch::new()?;
        let path = d.0.join("test.kdbx");
        fs::copy(fixture(FAST), &path)?;
        let base = open(&path, false)?;
        let local = d.write(&base)?.commit(base.vault.edit_snapshot()?)?;
        let checkpoint = sync::checkpoint(&d.0.join("Backups"), &path)?;
        assert!(fs::read(&checkpoint)? == local.encrypted);
        local.opened.vault.lock();
        fs::copy(fixture(FAST), &path)?;
        let mut sources = Vec::new();
        for name in [
            "test-DESKTOP-123.kdbx",
            "test (conflicted copy 2026).KDBX",
            "test-LAPTOP-1.kdbx",
        ] {
            let other = base.vault.edit_snapshot()?;
            let id = other
                .apply(
                    Command::AddEntry {
                        group_id: other.info()?.root_group_id,
                    },
                    1_800_000_000,
                )?
                .created_id
                .ok_or(FAILED)?;
            let bytes = encrypt(&other, false, false)?;
            let file = d.0.join(name);
            fs::write(&file, &bytes)?;
            sources.push((id, file, bytes));
        }
        let combined = reopen(&d)?;
        assert!(combined.report.restored && !combined.report.skipped && combined.report.message().is_some());
        assert_eq!(combined.report.imported, 3);
        assert!(combined.encrypted == fs::read(&checkpoint)?);
        combined.opened.vault.entry(local.selected)?;
        for (id, file, bytes) in sources {
            combined.opened.vault.entry(id)?;
            assert!(fs::read(file)? == bytes);
        }
        let again = reopen(&d)?;
        assert!(again.refreshed && !again.report.changed());
        assert!(combined.opened.identity == again.opened.identity);
        Ok(())
    }

    #[test]
    fn damaged_checkpoint_and_unrelated_copies_do_not_replace_primary() -> Test {
        let d = Scratch::new()?;
        let path = d.0.join("test.kdbx");
        fs::copy(fixture(FAST), &path)?;
        let first = reopen(&d)?;
        let checkpoint = sync::checkpoint(&d.0.join("Backups"), &path)?;
        fs::write(&checkpoint, b"bad")?;
        fs::write(d.0.join("test-DESKTOP-X.kdbx"), b"bad")?;
        let unrelated = Vault::create(
            kpz_ffi::NewVaultSettings {
                name: "Other".into(),
                cipher: None,
                compression: None,
                kdf: Some(kpz_ffi::KdfSettings::AesKdf { rounds: 10 }),
            },
            Credentials {
                password: Some(SecretBytes::new(b"demopass".to_vec())),
                key_file: None,
            },
            1_800_000_000,
        )?;
        fs::write(d.0.join("test-PC-X.kdbx"), encrypt(&unrelated, false, false)?)?;
        let next = reopen(&d)?;
        assert!(next.report.skipped && next.report.checkpoint_failed && next.refreshed);
        assert!(first.opened.identity == next.opened.identity);
        assert!(fs::read(checkpoint)? == b"bad");
        Ok(())
    }

    #[test]
    fn custom_suffix_requires_explicit_selection() -> Test {
        let d = Scratch::new()?;
        let path = d.0.join("test.kdbx");
        fs::copy(fixture(FAST), &path)?;
        let original = reopen(&d)?;
        let sibling = original.opened.vault.edit_snapshot()?;
        let id = sibling
            .apply(
                Command::AddEntry {
                    group_id: sibling.info()?.root_group_id,
                },
                1_800_000_000,
            )?
            .created_id
            .ok_or(FAILED)?;
        let bytes = encrypt(&sibling, false, false)?;
        let file = d.0.join("test-Archive.kdbx");
        fs::write(&file, &bytes)?;
        let untouched = reopen(&d)?;
        assert!(untouched.opened.identity == original.opened.identity);
        let merged = revision(&d, &untouched).update(untouched.opened.vault.edit_snapshot()?, Some(&file))?;
        assert_eq!(merged.report.imported, 1);
        open(&path, false)?.vault.entry(id)?;
        assert!(fs::read(file)? == bytes);
        Ok(())
    }

    #[test]
    fn late_sibling_is_merged_once_and_incoming_superset_is_not_rewritten() -> Test {
        use super::super::watch::Watch;
        let d = Scratch::new()?;
        let path = d.0.join("test.kdbx");
        fs::copy(fixture(FAST), &path)?;
        let base = open(&path, false)?;
        let local = d.write(&base)?.commit(base.vault.edit_snapshot()?)?;
        let watch = Watch::start(
            revision(&d, &local),
            local.opened.identity.clone(),
            sync::Copies::default(),
        )?;
        assert!(!watch.ready());
        let sibling = base.vault.edit_snapshot()?;
        let remote_id = sibling
            .apply(
                Command::AddEntry {
                    group_id: sibling.info()?.root_group_id,
                },
                1_800_000_000,
            )?
            .created_id
            .ok_or(FAILED)?;
        sibling.apply(
            Command::EditEntry {
                entry_id: remote_id.clone(),
                changes: vec![EntryEdit::SetField {
                    name: "Title".into(),
                    value: SecretString::new("Provider edit".into()),
                    protect: None,
                }],
            },
            1_800_000_000,
        )?;
        let incoming = encrypt(&sibling, false, false)?;
        let download = d.0.join("download");
        fs::write(&download, &incoming)?;
        // Exercise the metadata-change path deterministically even on a
        // coarse clock when the two encrypted files happen to be equal in
        // length. The 30-second equal-metadata path has its own probe test.
        if let Some(time) = local.opened.identity.modified {
            OpenOptions::new()
                .write(true)
                .open(&download)?
                .set_modified(time + std::time::Duration::from_secs(4))?;
        }
        replace(&download, &path)?;
        let start = std::time::Instant::now();
        while !watch.ready() {
            if start.elapsed().as_secs() > 12 {
                return Err("monitor timeout".into());
            }
            std::thread::sleep(std::time::Duration::from_millis(25));
        }
        let combined = watch.revision.reconcile(local.opened.vault.edit_snapshot()?)?;
        assert!(combined.merged && !combined.refreshed && !combined.draft_kept);
        let reopened = open(&path, false)?;
        reopened.vault.entry(local.selected.clone())?;
        reopened.vault.entry(remote_id)?;
        if let Some(out) = std::env::var_os("KPZ_PROVIDER_OUTPUT") {
            recover(&path, &reopened.identity, Path::new(&out))?;
        }
        assert!(
            d.copies("kpz-backup-")
                .iter()
                .any(|b| fs::read(b).is_ok_and(|v| v == incoming))
        );
        // A provider echo containing both edits must not cause another upload.
        let echo = revision(&d, &local).reconcile(local.opened.vault.edit_snapshot()?)?;
        assert!(echo.refreshed && echo.opened.identity == reopened.identity);
        let remote = d.write(&reopened)?.commit(reopened.vault.edit_snapshot()?)?;
        let count = d.copies("kpz-backup-").len();
        let refreshed = revision(&d, &combined).reconcile(combined.opened.vault.edit_snapshot()?)?;
        assert!(refreshed.refreshed && refreshed.opened.identity == remote.opened.identity);
        refreshed.opened.vault.entry(remote.selected)?;
        assert_eq!(d.copies("kpz-backup-").len(), count);
        d.none("pending-");
        Ok(())
    }

    #[test]
    fn a_later_edit_elsewhere_of_our_saved_entry_is_no_conflict() -> Test {
        let d = Scratch::new()?;
        let path = d.0.join("test.kdbx");
        fs::copy(fixture(FAST), &path)?;
        let base = open(&path, false)?;
        let local = d
            .write(&base)?
            .commit_at(base.vault.edit_snapshot()?, 1_800_000_000)?;
        let other = local.opened.vault.edit_snapshot()?;
        other.apply(
            Command::EditEntry {
                entry_id: local.selected.clone(),
                changes: vec![EntryEdit::SetField {
                    name: "Title".into(),
                    value: SecretString::new("Updated".into()),
                    protect: None,
                }],
            },
            1_800_000_010,
        )?;
        let incoming = encrypt(&other, false, false)?;
        fs::write(&path, &incoming)?;
        let result = revision(&d, &local).reconcile(local.opened.vault.edit_snapshot()?)?;
        assert!(result.refreshed && !result.draft_kept);
        assert!(fs::read(&path)? == incoming);
        assert!(
            result
                .opened
                .vault
                .entry(local.selected.clone())?
                .title
                .as_deref()
                == Some("Updated")
        );
        // The newer version was made from ours, which is in its history: nothing was lost.
        assert!(!result.opened.vault.entry_history(local.selected)?.is_empty());
        d.none("pending-");
        Ok(())
    }

    #[test]
    fn an_update_that_leaves_no_version_of_our_edit_keeps_the_draft() -> Test {
        // Without history a newer edit elsewhere, made from an older copy, replaces ours; and a
        // deletion elsewhere removes it. Neither leaves anything in the merged file.
        for deleted in [false, true] {
            let d = Scratch::new()?;
            let path = d.0.join("test.kdbx");
            fs::copy(fixture(FAST), &path)?;
            let base = open(&path, false)?;
            let mut settings = base.vault.database_settings()?;
            settings.history_max_items = 0;
            settings.recycle_bin_enabled = false;
            let start = base.vault.edit_snapshot()?;
            let limits = Command::SetDatabaseSettings {
                settings: settings.clone(),
            };
            start.apply(limits, 1_799_999_990)?;
            let first = d.write(&base)?.commit_at(start, 1_800_000_000)?;
            // Elsewhere an older copy, which lacks our next edit, is changed later.
            let other = first.opened.vault.edit_snapshot()?;
            let title = |value: &str| Command::EditEntry {
                entry_id: first.selected.clone(),
                changes: vec![EntryEdit::SetField {
                    name: "Title".into(),
                    value: SecretString::new(value.into()),
                    protect: None,
                }],
            };
            let ours = first.opened.vault.edit_snapshot()?;
            ours.apply(title("Ours"), 1_800_000_005)?;
            let later = if deleted {
                Command::DeleteEntry {
                    entry_id: first.selected.clone(),
                }
            } else {
                title("Theirs")
            };
            other.apply(later, 1_800_000_010)?;
            let incoming = encrypt(&other, false, false)?;
            fs::write(&path, &incoming)?;
            let mut job = revision(&d, &first);
            job.bytes = encrypt(&ours, false, false)?;
            let result = job.reconcile(ours)?;
            assert!(result.refreshed && fs::read(&path)? == incoming);
            assert!(result.draft_kept, "deleted: {deleted}");
            assert_eq!(d.copies("pending-").len(), 1);
            if deleted {
                // The next change has nothing of ours to lose.
                settings.description = "elsewhere".into();
                other.apply(Command::SetDatabaseSettings { settings }, 1_800_000_020)?;
                let again = revision(&d, &result);
                fs::write(&path, encrypt(&other, false, false)?)?;
                assert!(!again.reconcile(result.opened.vault.edit_snapshot()?)?.draft_kept);
                assert_eq!(d.copies("pending-").len(), 1);
            }
        }
        Ok(())
    }

    #[test]
    fn late_invalid_or_missing_file_preserves_verified_local_ciphertext() -> Test {
        let d = Scratch::new()?;
        let path = d.0.join("test.kdbx");
        fs::copy(fixture(FAST), &path)?;
        let base = open(&path, false)?;
        let local = d.write(&base)?.commit(base.vault.edit_snapshot()?)?;
        fs::write(&path, b"incomplete")?;
        let attempt = || -> Outcome {
            revision(&d, &local).reconcile(local.opened.vault.edit_snapshot().map_err(|_| FAILED)?)
        };
        assert!(matches!(attempt(), Err(Failure::Stored(CHANGED))));
        assert!(fs::read(&path)? == b"incomplete");
        fs::remove_file(&path)?;
        assert!(matches!(attempt(), Err(Failure::Stored(CHANGED))));
        assert!(!path.exists());
        let copies = d.copies("pending-");
        assert_eq!(copies.len(), 2);
        for copy in copies {
            assert!(fs::read(&copy)? == local.encrypted);
            open(&copy, false)?.vault.entry(local.selected.clone())?;
        }
        Ok(())
    }

    #[test]
    fn stale_delivery_restores_previously_saved_edit_without_new_input() -> Test {
        let d = Scratch::new()?;
        let path = d.0.join("test.kdbx");
        fs::copy(fixture(FAST), &path)?;
        let base = open(&path, false)?;
        let local = d.write(&base)?.commit(base.vault.edit_snapshot()?)?;
        fs::copy(fixture(FAST), &path)?;
        let result = revision(&d, &local).reconcile(local.opened.vault.edit_snapshot()?)?;
        assert!(!result.refreshed);
        open(&path, false)?.vault.entry(local.selected)?;
        Ok(())
    }

    #[test]
    fn encrypted_roundtrip_history_rotation_and_restore() -> Test {
        let d = Scratch::new()?;
        let path = d.0.join("test.kdbx");
        fs::copy(fixture(FAST), &path)?;
        let source = open(&path, false)?;
        // The core coalesces changes within one second. Use a deterministic clock.
        let start = 1_800_000_000;
        let mut saved = d
            .write(&source)?
            .commit_at(source.vault.edit_snapshot()?, start)?;
        let backup = d.copies("kpz-backup-").pop().ok_or(FAILED)?;
        let restored = d.0.join("restored.kdbx");
        let prior = open(&backup, false)?;
        assert!(prior.identity.sha256 == source.identity.sha256);
        recover(&backup, &prior.identity, &restored)?;
        assert!(recover(&backup, &prior.identity, &path).is_err());
        assert!(open(&restored, false)?.identity.sha256 == source.identity.sha256);
        assert!(
            open(&path, false)?
                .vault
                .entry(saved.selected.clone())?
                .title
                .as_deref()
                == Some("Unicode 測試")
        );
        assert!(source.vault.entry(saved.selected.clone()).is_err());
        for i in 0..11 {
            let mut write = d.write(&saved.opened)?;
            write.target = Target::Existing(saved.selected.clone());
            write.changes = vec![EntryEdit::SetField {
                name: "Password".into(),
                value: SecretString::new(format!("demo-{i}")),
                protect: Some(true),
            }];
            saved = write.commit_at(saved.opened.vault.edit_snapshot()?, start + i + 1)?;
        }
        let current = open(&path, false)?;
        assert!(current.vault.reveal(saved.selected.clone(), "Password".into())? == b"demo-10");
        assert!(!current.vault.entry_history(saved.selected)?.is_empty());
        d.none("pending-");
        // Optional synthetic-only output for cross-OS black-box interoperability.
        if let Some(out) = std::env::var_os("KPZ_INTEROP_OUTPUT") {
            recover(&path, &current.identity, Path::new(&out))?;
        }
        let backups = d.copies("kpz-backup-");
        assert_eq!(backups.len(), 10);
        for b in backups {
            open(&b, false)?;
        }
        Ok(())
    }
    #[test]
    fn external_change_and_missing_source_leave_recoverable_edits() -> Test {
        let d = Scratch::new()?;
        let path = d.0.join("test.kdbx");
        fs::copy(fixture(FAST), &path)?;
        let source = open(&path, false)?;
        fs::write(&path, b"external")?;
        assert!(matches!(
            d.write(&source)?.commit(source.vault.edit_snapshot()?),
            Err(Failure::Stored(CONFLICT))
        ));
        assert!(fs::read(&path)? == b"external");
        fs::remove_file(&path)?;
        assert!(matches!(
            d.write(&source)?.commit(source.vault.edit_snapshot()?),
            Err(Failure::Stored(CONFLICT))
        ));
        assert!(!path.exists());
        let pending = d.copies("pending-");
        assert_eq!(pending.len(), 2);
        for file in pending {
            let recovered = open(&file, false)?;
            assert!(recovered.vault.info()?.entry_count == source.vault.info()?.entry_count + 1);
            fs::write(&file, b"changed")?;
            assert!(recover(&file, &recovered.identity, &path).is_err());
            assert!(!path.exists());
        }
        Ok(())
    }
    #[test]
    fn locked_writer_and_unavailable_backup_folder_preserve_original() -> Test {
        let d = Scratch::new()?;
        let path = d.0.join("test.kdbx");
        fs::copy(fixture(FAST), &path)?;
        let source = open(&path, false)?;
        let mut bad = d.write(&source)?;
        bad.folder = path.clone();
        let Err(Failure::InMemory(encrypted)) = bad.commit(source.vault.edit_snapshot()?) else {
            return Err("unavailable backup directory lost draft".into());
        };
        let exported = d.0.join("emergency.kdbx");
        export_encrypted(&encrypted, &exported)?;
        assert_eq!(
            open(&exported, false)?.vault.info()?.entry_count,
            source.vault.info()?.entry_count + 1
        );
        assert!(export_encrypted(&encrypted, &path).is_err());
        let job = d.write(&source)?;
        fs::create_dir(&job.folder)?;
        let guard = fs::File::create(job.folder.join("writer.lock"))?;
        guard.try_lock()?;
        assert!(matches!(
            job.commit(source.vault.edit_snapshot()?),
            Err(Failure::Stored(KEPT))
        ));
        assert!(open(&path, false)?.identity.sha256 == source.identity.sha256);
        d.count("pending-", 1);
        Ok(())
    }
    #[test]
    fn upgrade_requires_consent_and_draft_never_replaces() -> Test {
        let d = Scratch::new()?;
        let path = d.0.join("test.kdbx");
        fs::copy(fixture("k3_aeskdf6000_salsa20_pw.kdbx"), &path)?;
        let source = open(&path, false)?;
        assert!(d.write(&source)?.commit(source.vault.edit_snapshot()?).is_err());
        let mut job = d.write(&source)?;
        job.upgrade = true;
        job.draft_only = true;
        assert!(matches!(
            job.commit(source.vault.edit_snapshot()?),
            Err(Failure::Stored(DRAFT))
        ));
        assert!(open(&path, false)?.identity.sha256 == source.identity.sha256);
        let mut job = d.write(&source)?;
        job.upgrade = true;
        job.commit(source.vault.edit_snapshot()?)?;
        assert_eq!(open(&path, false)?.vault.info()?.version_major, 4);
        assert!(
            open(&d.copies("kpz-backup-").pop().ok_or(FAILED)?, false)?
                .identity
                .sha256
                == source.identity.sha256
        );
        Ok(())
    }
    #[test]
    fn key_file_and_attachments_survive() -> Test {
        let d = Scratch::new()?;
        let path = d.0.join("test.kdbx");
        fs::copy(
            fixture("gen_k41_chacha20_argon2id_nocomp_pw_keyfile_raw32.kdbx"),
            &path,
        )?;
        let source = open(&path, true)?;
        let before = source.vault.info()?;
        assert!(before.attachment_count > 0);
        d.write(&source)?.commit(source.vault.edit_snapshot()?)?;
        let merged = d.write(&source)?.commit(source.vault.edit_snapshot()?)?;
        assert!(merged.merged && !merged.draft_kept);
        assert!(open(&path, false).is_err());
        let after = open(&path, true)?.vault.info()?;
        assert!(
            after.attachment_count == before.attachment_count && after.entry_count == before.entry_count + 2
        );
        Ok(())
    }

    #[cfg(windows)]
    #[test]
    fn read_only_and_open_without_delete_sharing_keep_recovery() -> Test {
        use std::os::windows::fs::OpenOptionsExt;
        let d = Scratch::new()?;
        let path = d.0.join("test.kdbx");
        fs::copy(fixture(FAST), &path)?;
        let source = open(&path, false)?;
        let original = fs::metadata(&path)?.permissions();
        let mut restricted = original.clone();
        restricted.set_readonly(true);
        fs::set_permissions(&path, restricted)?;
        let refused = d.write(&source)?.commit(source.vault.edit_snapshot()?);
        fs::set_permissions(&path, original)?;
        assert!(matches!(refused, Err(Failure::Stored(READ_ONLY))));
        let handle = OpenOptions::new().read(true).share_mode(1).open(&path)?;
        let blocked = d.write(&source)?.commit(source.vault.edit_snapshot()?);
        drop(handle);
        assert!(matches!(blocked, Err(Failure::Stored(KEPT))));
        assert!(open(&path, false)?.identity.sha256 == source.identity.sha256);
        d.count("pending-", 2);
        for pending in d.copies("pending-") {
            open(&pending, false)?;
        }
        assert!(
            fs::read_dir(&d.0)?
                .flatten()
                .all(|e| !e.file_name().to_string_lossy().ends_with(".tmp"))
        );
        Ok(())
    }

    #[test]
    fn independent_sessions_merge_and_back_up_exact_disk_copy() -> Test {
        let d = Scratch::new()?;
        let path = d.0.join("test.kdbx");
        fs::copy(fixture(FAST), &path)?;
        let first = open(&path, false)?;
        let second = open(&path, false)?;
        let first_saved = d.write(&first)?.commit(first.vault.edit_snapshot()?)?;
        let saved = d.write(&second)?.commit(second.vault.edit_snapshot()?)?;
        assert!(saved.merged && !saved.draft_kept && d.copies("pending-").is_empty());
        let disk = open(&path, false)?;
        assert!(disk.identity == saved.opened.identity);
        disk.vault.entry(first_saved.selected)?;
        disk.vault.entry(saved.selected)?;
        assert_eq!(
            disk.vault.info()?.entry_count,
            second.vault.info()?.entry_count + 2
        );
        assert!(
            d.copies("kpz-backup-")
                .iter()
                .any(|b| kpz_store::identity(b)
                    .is_ok_and(|id| id.sha256 == first_saved.opened.identity.sha256))
        );
        let next = d
            .write(&saved.opened)?
            .commit(saved.opened.vault.edit_snapshot()?)?;
        assert!(!next.merged);
        Ok(())
    }

    #[test]
    fn simultaneous_saves_combine_both_additions() -> Test {
        let d = Scratch::new()?;
        let path = d.0.join("test.kdbx");
        fs::copy(fixture(FAST), &path)?;
        let base = open(&path, false)?;
        let barrier = Arc::new(std::sync::Barrier::new(2));
        let spawn = || -> std::result::Result<_, Box<dyn std::error::Error>> {
            let job = d.write(&base)?;
            let snapshot = base.vault.edit_snapshot()?;
            let barrier = barrier.clone();
            Ok(std::thread::spawn(move || {
                barrier.wait();
                job.commit(snapshot)
            }))
        };
        let (a, b) = (spawn()?, spawn()?);
        let first = a.join().map_err(|_| FAILED)??;
        let second = b.join().map_err(|_| FAILED)??;
        assert_ne!(first.merged, second.merged);
        let disk = open(&path, false)?;
        disk.vault.entry(first.selected)?;
        disk.vault.entry(second.selected)?;
        d.none("pending-");
        Ok(())
    }

    #[test]
    fn newer_deletion_and_changed_disk_kdf_survive_merge() -> Test {
        let d = Scratch::new()?;
        let path = d.0.join("test.kdbx");
        fs::copy(fixture(FAST), &path)?;
        let initial = open(&path, false)?;
        let start = 1_800_000_000;
        let base = d
            .write(&initial)?
            .commit_at(initial.vault.edit_snapshot()?, start)?;
        let remote = base.opened.vault.edit_snapshot()?;
        let delete = Command::DeleteEntry {
            entry_id: base.selected.clone(),
        };
        remote.apply(delete.clone(), start + 5)?;
        if remote.entry(base.selected.clone()).is_ok() {
            remote.apply(delete, start + 6)?;
        }
        let kdf = kpz_ffi::KdfSettings::AesKdf { rounds: 1000 };
        remote.apply(Command::SetKdf { kdf }, start + 7)?;
        fs::write(&path, encrypt(&remote, false, false)?)?;
        let mut job = d.write(&base.opened)?;
        job.target = Target::Existing(base.selected.clone());
        job.changes = vec![EntryEdit::SetField {
            name: "Title".into(),
            value: SecretString::new("edited".into()),
            protect: None,
        }];
        let result = job.commit_at(base.opened.vault.edit_snapshot()?, start + 1)?;
        assert!(result.merged && result.draft_kept);
        let disk = open(&path, false)?;
        assert!(disk.vault.info()?.kdf == kdf);
        assert!(disk.vault.entry(base.selected.clone()).is_err());
        let draft = open(&d.copies("pending-").pop().ok_or(FAILED)?, false)?;
        assert!(draft.vault.entry(base.selected)?.title.as_deref() == Some("edited"));
        Ok(())
    }

    #[test]
    fn concurrent_password_edits_keep_history_and_recover_losing_draft() -> Test {
        let start = 1_800_000_000;
        for offset in [-1, 0, 1] {
            let d = Scratch::new()?;
            let path = d.0.join("test.kdbx");
            fs::copy(fixture(FAST), &path)?;
            let source = open(&path, false)?;
            let base = d
                .write(&source)?
                .commit_at(source.vault.edit_snapshot()?, start)?;
            let edit = |value: &str, time| -> Outcome {
                let mut job = d.write(&base.opened)?;
                job.target = Target::Existing(base.selected.clone());
                job.changes = vec![EntryEdit::SetField {
                    name: "Password".into(),
                    value: SecretString::new(value.into()),
                    protect: Some(true),
                }];
                job.commit_at(base.opened.vault.edit_snapshot().map_err(|_| FAILED)?, time)
            };
            edit("disk", start + 10)?;
            let result = edit("local", start + 10 + offset)?;
            let (winner, other) = if offset > 0 {
                ("local", "disk")
            } else {
                ("disk", "local")
            };
            assert!(result.merged && result.draft_kept == (offset <= 0));
            let disk = open(&path, false)?;
            let id = base.selected;
            assert!(disk.vault.reveal(id.clone(), "Password".into())? == winner.as_bytes());
            assert!(disk.vault.entry_history(id.clone())?.iter().any(|item| {
                disk.vault
                    .reveal_history(id.clone(), item.index, "Password".into())
                    .is_ok_and(|b| b == other.as_bytes())
            }));
            let drafts = d.copies("pending-");
            assert_eq!(drafts.len(), usize::from(offset <= 0));
            for draft in drafts {
                assert!(open(&draft, false)?.vault.reveal(id.clone(), "Password".into())? == b"local");
            }
            if offset > 0
                && let Some(out) = std::env::var_os("KPZ_MERGE_OUTPUT")
            {
                recover(&path, &disk.identity, Path::new(&out))?;
            }
        }
        Ok(())
    }

    #[test]
    fn different_root_or_changed_credentials_stop_replacement() -> Test {
        let d = Scratch::new()?;
        let path = d.0.join("test.kdbx");
        fs::copy(fixture(FAST), &path)?;
        let base = open(&path, false)?;
        let credentials = |pw: &str| Credentials {
            password: Some(SecretBytes::new(pw.as_bytes().to_vec())),
            key_file: None,
        };
        let other = Vault::create(
            kpz_ffi::NewVaultSettings {
                name: "Other".into(),
                cipher: None,
                compression: None,
                kdf: Some(kpz_ffi::KdfSettings::AesKdf { rounds: 10 }),
            },
            credentials("demopass"),
            1_800_000_000,
        )?;
        let rekeyed = base.vault.edit_snapshot()?;
        rekeyed.apply(
            Command::ChangeCredentials {
                credentials: credentials("changed"),
            },
            1_800_000_001,
        )?;
        for disk in [other, rekeyed] {
            let bytes = encrypt(&disk, false, false)?;
            fs::write(&path, &bytes)?;
            assert!(matches!(
                d.write(&base)?.commit(base.vault.edit_snapshot()?),
                Err(Failure::Stored(CONFLICT))
            ));
            assert!(fs::read(&path)? == bytes);
        }
        d.count("pending-", 2);
        assert!(d.copies("kpz-backup-").is_empty());
        Ok(())
    }

    fn structural(d: &Scratch, opened: &Opened, change: Change) -> Result<Write> {
        let mut job = d.write(opened)?;
        job.target = Target::Structure(change);
        job.changes = Vec::new();
        Ok(job)
    }

    fn group_id(vault: &Vault, name: &str) -> Result<String> {
        vault
            .groups()
            .map_err(|_| FAILED)?
            .into_iter()
            .find(|g| g.name == name)
            .map(|g| g.id)
            .ok_or(FAILED)
    }

    #[test]
    fn group_commands_move_and_recycle_save_verified() -> Test {
        let d = Scratch::new()?;
        let path = d.0.join("test.kdbx");
        fs::copy(fixture(FAST), &path)?;
        let initial = open(&path, false)?;
        let root = initial.vault.info()?.root_group_id;
        let start = 1_800_000_000;
        let entry = d
            .write(&initial)?
            .commit_at(initial.vault.edit_snapshot()?, start)?;
        // New group, then rename.
        let next = structural(
            &d,
            &entry.opened,
            Change::AddGroup {
                parent: root.clone(),
                name: "Café 測試".into(),
            },
        )?
        .commit_at(entry.opened.vault.edit_snapshot()?, start + 1)?;
        let created = group_id(&next.opened.vault, "Café 測試")?;
        let next = structural(
            &d,
            &next.opened,
            Change::RenameGroup {
                id: created.clone(),
                name: "Renamed".into(),
            },
        )?
        .commit_at(next.opened.vault.edit_snapshot()?, start + 2)?;
        assert!(group_id(&open(&path, false)?.vault, "Renamed")? == created);
        // Move the entry in.
        let next = structural(
            &d,
            &next.opened,
            Change::MoveEntry {
                id: entry.selected.clone(),
                to: created.clone(),
            },
        )?
        .commit_at(next.opened.vault.edit_snapshot()?, start + 3)?;
        let disk = open(&path, false)?;
        assert!(disk.vault.entry(entry.selected.clone())?.group_id == created);
        // The prediction used for the confirmation must match what the core does.
        let info = disk.vault.info()?;
        let folders = disk.vault.groups()?;
        let predicted = super::super::groups::group_removal(&folders, &created, info.recycle_bin_enabled)?;
        let probe = disk.vault.edit_snapshot()?;
        let result = probe.apply(
            Command::DeleteGroup {
                group_id: created.clone(),
            },
            start + 4,
        )?;
        assert!(
            (predicted == super::super::groups::Removal::Recycle)
                == (result.deletion == Some(kpz_ffi::DeletionKind::MovedToRecycleBin))
        );
        // Delete the entry: into the bin first.
        let next = structural(
            &d,
            &next.opened,
            Change::DeleteEntry {
                id: entry.selected.clone(),
            },
        )?
        .commit_at(next.opened.vault.edit_snapshot()?, start + 5)?;
        let disk = open(&path, false)?;
        if info.recycle_bin_enabled {
            assert!(disk.vault.entry(entry.selected.clone())?.in_recycle_bin);
            // Deleting from inside the bin is permanent.
            structural(
                &d,
                &next.opened,
                Change::DeleteEntry {
                    id: entry.selected.clone(),
                },
            )?
            .commit_at(next.opened.vault.edit_snapshot()?, start + 6)?;
            assert!(open(&path, false)?.vault.entry(entry.selected).is_err());
        } else {
            assert!(disk.vault.entry(entry.selected).is_err());
        }
        d.none("pending-");
        assert!(!d.copies("kpz-backup-").is_empty());
        Ok(())
    }

    #[test]
    fn group_command_merges_with_a_changed_disk_file() -> Test {
        let d = Scratch::new()?;
        let path = d.0.join("test.kdbx");
        fs::copy(fixture(FAST), &path)?;
        let initial = open(&path, false)?;
        let root = initial.vault.info()?.root_group_id;
        let start = 1_800_000_000;
        let base = d
            .write(&initial)?
            .commit_at(initial.vault.edit_snapshot()?, start)?;
        // Another program adds a group and an entry first.
        let remote = base.opened.vault.edit_snapshot()?;
        remote.apply(
            Command::AddGroup {
                parent_id: root.clone(),
                name: "Remote group".into(),
            },
            start + 1,
        )?;
        let other = remote.apply(
            Command::AddEntry {
                group_id: root.clone(),
            },
            start + 2,
        )?;
        fs::write(&path, encrypt(&remote, false, false)?)?;
        let result = structural(
            &d,
            &base.opened,
            Change::AddGroup {
                parent: root,
                name: "Local group".into(),
            },
        )?
        .commit_at(base.opened.vault.edit_snapshot()?, start + 3)?;
        assert!(result.merged && !result.draft_kept);
        let disk = open(&path, false)?;
        group_id(&disk.vault, "Remote group")?;
        group_id(&disk.vault, "Local group")?;
        disk.vault.entry(other.created_id.ok_or(FAILED)?)?;
        disk.vault.entry(base.selected)?;
        d.none("pending-");
        Ok(())
    }

    #[test]
    fn refused_group_command_changes_nothing() -> Test {
        let d = Scratch::new()?;
        let path = d.0.join("test.kdbx");
        fs::copy(fixture(FAST), &path)?;
        let before = fs::read(&path)?;
        let initial = open(&path, false)?;
        let root = initial.vault.info()?.root_group_id;
        // The root cannot be deleted and an unknown group cannot be renamed.
        for change in [
            Change::DeleteGroup { id: root.clone() },
            Change::RenameGroup {
                id: "00000000000000000000000000000001".into(),
                name: "x".into(),
            },
        ] {
            let result =
                structural(&d, &initial, change)?.commit_at(initial.vault.edit_snapshot()?, 1_800_000_000);
            assert!(result.is_err());
        }
        assert!(fs::read(&path)? == before);
        Ok(())
    }

    fn attach(d: &Scratch, opened: &Opened, id: &str, change: EntryEdit) -> Result<Write> {
        let mut job = d.write(opened)?;
        job.target = Target::Existing(id.into());
        job.changes = vec![change];
        Ok(job)
    }

    fn add(name: &str, data: &[u8]) -> EntryEdit {
        EntryEdit::SetAttachment {
            name: name.into(),
            data: SecretBytes::new(data.to_vec()),
            protected: false,
        }
    }

    fn names(vault: &Vault, id: &str) -> Result<Vec<(String, Option<u64>)>> {
        Ok(vault
            .entry(id.into())
            .map_err(|_| FAILED)?
            .attachments
            .into_iter()
            .map(|a| (a.name, a.size))
            .collect())
    }

    #[test]
    fn attachment_add_and_remove_save_verified_and_survive_reopen() -> Test {
        let d = Scratch::new()?;
        let path = d.0.join("test.kdbx");
        fs::copy(fixture(FAST), &path)?;
        let initial = open(&path, false)?;
        let base = d.write(&initial)?.commit(initial.vault.edit_snapshot()?)?;
        let id = base.selected.clone();
        let payload: Vec<u8> = (0..=255u8).cycle().take(70_000).collect();
        let added = attach(&d, &base.opened, &id, add("Café 測試.bin", &payload))?
            .commit(base.opened.vault.edit_snapshot()?)?;
        assert!(!added.merged && !added.draft_kept);
        d.none("pending-");
        let disk = open(&path, false)?;
        assert_eq!(
            names(&disk.vault, &id)?,
            [("Café 測試.bin".to_string(), Some(70_000))]
        );
        assert_eq!(
            disk.vault.attachment(id.clone(), "Café 測試.bin".into())?,
            payload
        );
        let removed = attach(
            &d,
            &added.opened,
            &id,
            EntryEdit::RemoveAttachment {
                name: "Café 測試.bin".into(),
            },
        )?
        .commit(added.opened.vault.edit_snapshot()?)?;
        assert!(!removed.draft_kept);
        assert!(names(&open(&path, false)?.vault, &id)?.is_empty());
        Ok(())
    }

    #[test]
    fn attachment_change_merges_with_a_changed_disk_file() -> Test {
        let d = Scratch::new()?;
        let path = d.0.join("test.kdbx");
        fs::copy(fixture(FAST), &path)?;
        let initial = open(&path, false)?;
        let start = 1_800_000_000;
        let base = d
            .write(&initial)?
            .commit_at(initial.vault.edit_snapshot()?, start)?;
        let id = base.selected.clone();
        let root = initial.vault.info()?.root_group_id;
        // Another program adds an unrelated entry first.
        let remote = base.opened.vault.edit_snapshot()?;
        let other = remote
            .apply(Command::AddEntry { group_id: root }, start + 1)?
            .created_id
            .ok_or(FAILED)?;
        fs::write(&path, encrypt(&remote, false, false)?)?;
        let result = attach(&d, &base.opened, &id, add("keep.txt", b"kept bytes"))?
            .commit_at(base.opened.vault.edit_snapshot()?, start + 2)?;
        assert!(result.merged && !result.draft_kept);
        let disk = open(&path, false)?;
        disk.vault.entry(other)?;
        assert_eq!(names(&disk.vault, &id)?, [("keep.txt".to_string(), Some(10))]);
        assert_eq!(disk.vault.attachment(id, "keep.txt".into())?, b"kept bytes");
        d.none("pending-");
        Ok(())
    }

    #[test]
    fn a_change_keeps_what_changed_elsewhere_in_the_same_place() -> Test {
        let d = Scratch::new()?;
        let path = d.0.join("test.kdbx");
        fs::copy(fixture(FAST), &path)?;
        let initial = open(&path, false)?;
        let start = 1_800_000_000;
        let base = d
            .write(&initial)?
            .commit_at(initial.vault.edit_snapshot()?, start)?;
        let id = base.selected.clone();
        // Elsewhere the entry gets a new password and the database a description.
        let elsewhere = |from: &Opened, time| -> Test {
            let remote = from.vault.edit_snapshot()?;
            let changes = vec![set("Password", "rotated", Some(true))];
            remote.apply(
                Command::EditEntry {
                    entry_id: id.clone(),
                    changes,
                },
                time,
            )?;
            let mut settings = remote.database_settings()?;
            settings.description = "elsewhere".into();
            remote.apply(Command::SetDatabaseSettings { settings }, time)?;
            fs::write(&path, encrypt(&remote, false, false)?)?;
            Ok(())
        };
        let password = |v: &Vault| v.reveal(id.clone(), "Password".into());
        let count = |v: &Vault| v.entry_history(id.clone()).map(|h| h.len());

        elsewhere(&base.opened, start + 1)?;
        let mut job = d.write(&base.opened)?;
        job.target = Target::Existing(id.clone());
        job.changes = vec![set("Notes", "here", None)];
        let saved = job.commit_at(base.opened.vault.edit_snapshot()?, start + 2)?;
        assert!(saved.merged && !saved.draft_kept);
        let disk = open(&path, false)?;
        assert!(password(&disk.vault)? == b"rotated");
        assert!(disk.vault.entry(id.clone())?.notes.as_deref() == Some("here"));

        // A deleted version stays deleted, a changed limit stays changed.
        let change = |from: &Opened, change, time| -> Outcome {
            let mut job = d.write(from)?;
            job.target = Target::Structure(change);
            job.changes = Vec::new();
            job.commit_at(from.vault.edit_snapshot().map_err(|_| FAILED)?, time)
        };
        let before = count(&saved.opened.vault)?;
        elsewhere(&saved.opened, start + 3)?;
        let gone = Change::DeleteHistory {
            id: id.clone(),
            index: 0,
        };
        let saved = change(&saved.opened, gone, start + 4)?;
        assert!(saved.merged && count(&open(&path, false)?.vault)? == before);
        let mut settings = saved.opened.vault.database_settings()?;
        settings.history_max_items = 3;
        elsewhere(&saved.opened, start + 5)?;
        let limits = Change::Settings(SettingsChange {
            settings,
            kdf: None,
            cipher: None,
        });
        change(&saved.opened, limits, start + 6)?;
        let now = open(&path, false)?.vault.database_settings()?;
        assert!(now.history_max_items == 3 && now.description == "elsewhere");
        d.none("pending-");
        Ok(())
    }

    #[test]
    fn an_icon_is_one_edit_and_stays_through_merges_and_drafts() -> Test {
        let d = Scratch::new()?;
        let path = d.0.join("test.kdbx");
        fs::copy(fixture(FAST), &path)?;
        let initial = open(&path, false)?;
        let start = 1_800_000_000;
        let base = d
            .write(&initial)?
            .commit_at(initial.vault.edit_snapshot()?, start)?;
        let id = base.selected.clone();
        let icon = |v: &Vault| v.entry(id.clone()).map(|e| e.icon_id);
        let history = |v: &Vault| v.entry_history(id.clone()).map(|h| h.len());
        let chosen = |n| EntryEdit::SetIcon {
            icon_id: Some(n),
            custom_icon_id: None,
        };
        let edit = |from: &Opened, changes| -> Result<Write> {
            let mut job = d.write(from)?;
            job.target = Target::Existing(id.clone());
            job.changes = changes;
            Ok(job)
        };

        // The icon and a field are saved as one edit: one version, one step back.
        let versions = history(&base.opened.vault)?;
        let saved = edit(&base.opened, vec![set("Notes", "here", None), chosen(12)])?
            .commit_at(base.opened.vault.edit_snapshot()?, start + 1)?;
        assert_eq!(icon(&saved.opened.vault)?, Some(12));
        assert_eq!(history(&saved.opened.vault)?, versions + 1);
        let back = saved.opened.vault.edit_snapshot()?;
        back.undo()?;
        assert_eq!(icon(&back)?, icon(&base.opened.vault)?);
        back.redo()?;
        assert_eq!(icon(&back)?, Some(12));

        // Another program changes the notes: making the change again keeps both.
        let elsewhere = |from: &Opened, changes, time| -> Test {
            let remote = from.vault.edit_snapshot()?;
            remote.apply(
                Command::EditEntry {
                    entry_id: id.clone(),
                    changes,
                },
                time,
            )?;
            fs::write(&path, encrypt(&remote, false, false)?)?;
            Ok(())
        };
        elsewhere(&saved.opened, vec![set("Notes", "remote", None)], start + 2)?;
        let merged = edit(&saved.opened, vec![chosen(30)])?
            .commit_at(saved.opened.vault.edit_snapshot()?, start + 3)?;
        assert!(merged.merged && !merged.draft_kept);
        let disk = open(&path, false)?;
        assert_eq!(icon(&disk.vault)?, Some(30));
        assert!(disk.vault.entry(id.clone())?.notes.as_deref() == Some("remote"));

        // Both change the icon, and theirs is the later one: the draft keeps ours.
        elsewhere(&merged.opened, vec![chosen(40)], start + 9)?;
        let lost = edit(&merged.opened, vec![chosen(50)])?
            .commit_at(merged.opened.vault.edit_snapshot()?, start + 4)?;
        assert!(lost.draft_kept);
        assert_eq!(icon(&open(&path, false)?.vault)?, Some(40));
        let ours = open(&d.copies("pending-").pop().ok_or(FAILED)?, false)?;
        assert_eq!(icon(&ours.vault)?, Some(50));
        Ok(())
    }

    #[test]
    fn a_save_keeps_as_many_backups_as_the_settings_say() -> Test {
        let d = Scratch::new()?;
        let path = d.0.join("test.kdbx");
        fs::copy(fixture(FAST), &path)?;
        let _ = settings::update(|s| s.backups = 2);
        let mut opened = open(&path, false)?;
        for n in 0..4 {
            let job = d.write(&opened)?;
            opened = job
                .commit_at(opened.vault.edit_snapshot()?, 1_800_000_000 + n)?
                .opened;
        }
        // Only the rotating copies: a merge or a new file has its own beside them.
        let kept = d.copies("kpz-backup-").len();
        let _ = settings::update(|s| s.backups = 10);
        assert_eq!(kept, 2);
        Ok(())
    }

    #[test]
    fn a_code_joins_a_newer_change_of_another_field() -> Test {
        let d = Scratch::new()?;
        let path = d.0.join("test.kdbx");
        fs::copy(fixture(FAST), &path)?;
        let initial = open(&path, false)?;
        let start = 1_800_000_000;
        let base = d
            .write(&initial)?
            .commit_at(initial.vault.edit_snapshot()?, start)?;
        let id = base.selected.clone();
        let remote = base.opened.vault.edit_snapshot()?;
        remote.apply(
            Command::EditEntry {
                entry_id: id.clone(),
                changes: vec![set("Notes", "remote", None)],
            },
            start + 5,
        )?;
        fs::write(&path, encrypt(&remote, false, false)?)?;
        let mut job = d.write(&base.opened)?;
        job.target = Target::Structure(Change::OneTimeCode {
            group: None,
            entry: Some(id.clone()),
            uri: SecretString::new("otpauth://totp/x?secret=GEZDGNBVGY3TQOJQ".into()),
        });
        job.changes = Vec::new();
        let result = job.commit_at(base.opened.vault.edit_snapshot()?, start + 2)?;
        assert!(result.merged && !result.draft_kept);
        let entry = open(&path, false)?.vault.entry(id)?;
        assert!(entry.has_otp && entry.notes.as_deref() == Some("remote"));
        // Later than what it builds on, also with a clock that is behind.
        assert!(entry.modified > Some(start + 5));
        d.none("pending-");
        Ok(())
    }

    #[test]
    fn an_attachment_joins_a_newer_change_of_another_field() -> Test {
        let d = Scratch::new()?;
        let path = d.0.join("test.kdbx");
        fs::copy(fixture(FAST), &path)?;
        let initial = open(&path, false)?;
        let start = 1_800_000_000;
        let base = d
            .write(&initial)?
            .commit_at(initial.vault.edit_snapshot()?, start)?;
        let id = base.selected.clone();
        // The same entry changes elsewhere, later than the local attachment.
        let remote = base.opened.vault.edit_snapshot()?;
        remote.apply(
            Command::EditEntry {
                entry_id: id.clone(),
                changes: vec![EntryEdit::SetField {
                    name: "Notes".into(),
                    value: SecretString::new("remote".into()),
                    protect: None,
                }],
            },
            start + 5,
        )?;
        fs::write(&path, encrypt(&remote, false, false)?)?;
        let result = attach(&d, &base.opened, &id, add("added.txt", b"x"))?
            .commit_at(base.opened.vault.edit_snapshot()?, start + 2)?;
        assert!(result.merged && !result.draft_kept);
        let vault = open(&path, false)?.vault;
        assert!(vault.attachment(id.clone(), "added.txt".into())? == b"x");
        assert!(vault.entry(id)?.notes.as_deref() == Some("remote"));
        d.none("pending-");
        Ok(())
    }

    fn set(name: &str, value: &str, protect: Option<bool>) -> EntryEdit {
        EntryEdit::SetField {
            name: name.into(),
            value: SecretString::new(value.into()),
            protect,
        }
    }

    fn custom(vault: &Vault, id: &str) -> Result<Vec<(String, bool)>> {
        let mut list: Vec<_> = vault
            .entry(id.into())
            .map_err(|_| FAILED)?
            .fields
            .into_iter()
            .filter(|f| !FIELDS.contains(&f.name.as_str()))
            .map(|f| (f.name, f.protected))
            .collect();
        list.sort();
        Ok(list)
    }

    #[test]
    fn custom_fields_and_tags_save_verified_and_survive_reopen() -> Test {
        let d = Scratch::new()?;
        let path = d.0.join("test.kdbx");
        fs::copy(fixture(FAST), &path)?;
        let initial = open(&path, false)?;
        let base = d.write(&initial)?.commit(initial.vault.edit_snapshot()?)?;
        let id = base.selected.clone();
        let mut job = attach(&d, &base.opened, &id, set("Pin", "1234", Some(false)))?;
        job.changes.push(set("Token", "s3cret Café", Some(true)));
        job.changes.push(EntryEdit::SetTags {
            tags: Some("work;bank".into()),
        });
        let added = job.commit(base.opened.vault.edit_snapshot()?)?;
        assert!(!added.draft_kept && d.copies("pending-").is_empty());
        let disk = open(&path, false)?;
        assert_eq!(
            custom(&disk.vault, &id)?,
            [("Pin".to_string(), false), ("Token".to_string(), true)]
        );
        assert!(disk.vault.reveal(id.clone(), "Token".into())? == "s3cret Café".as_bytes());
        assert_eq!(disk.vault.entry(id.clone())?.tags, ["work", "bank"]);
        // Protect the plain field, rename the protected one (value revealed), drop the tags.
        let mut job = attach(
            &d,
            &added.opened,
            &id,
            EntryEdit::RemoveField { name: "Pin".into() },
        )?;
        job.changes.push(set("Pin", "1234", Some(true)));
        job.changes.push(EntryEdit::RemoveField { name: "Token".into() });
        job.changes.push(set("Token2", "s3cret Café", Some(true)));
        job.changes.push(EntryEdit::SetTags { tags: None });
        let changed = job.commit(added.opened.vault.edit_snapshot()?)?;
        assert!(!changed.draft_kept);
        let disk = open(&path, false)?;
        assert_eq!(
            custom(&disk.vault, &id)?,
            [("Pin".to_string(), true), ("Token2".to_string(), true)]
        );
        assert!(disk.vault.entry(id.clone())?.tags.is_empty());
        // Remove one field again.
        let removed = attach(
            &d,
            &changed.opened,
            &id,
            EntryEdit::RemoveField { name: "Pin".into() },
        )?
        .commit(changed.opened.vault.edit_snapshot()?)?;
        assert!(!removed.draft_kept);
        assert_eq!(
            custom(&open(&path, false)?.vault, &id)?,
            [("Token2".to_string(), true)]
        );
        // A refused name leaves the file alone.
        let before = fs::read(&path)?;
        assert!(
            attach(
                &d,
                &removed.opened,
                &id,
                EntryEdit::RemoveField { name: "Title".into() }
            )?
            .commit(removed.opened.vault.edit_snapshot()?)
            .is_err()
        );
        assert!(fs::read(&path)? == before);
        Ok(())
    }

    #[test]
    fn custom_field_change_merges_with_a_changed_disk_file() -> Test {
        let d = Scratch::new()?;
        let path = d.0.join("test.kdbx");
        fs::copy(fixture(FAST), &path)?;
        let initial = open(&path, false)?;
        let start = 1_800_000_000;
        let base = d
            .write(&initial)?
            .commit_at(initial.vault.edit_snapshot()?, start)?;
        let id = base.selected.clone();
        let root = initial.vault.info()?.root_group_id;
        let remote = base.opened.vault.edit_snapshot()?;
        remote.apply(Command::AddEntry { group_id: root }, start + 1)?;
        fs::write(&path, encrypt(&remote, false, false)?)?;
        let mut job = attach(&d, &base.opened, &id, set("Token", "kept", Some(true)))?;
        job.changes.push(EntryEdit::SetTags {
            tags: Some("merged".into()),
        });
        let result = job.commit_at(base.opened.vault.edit_snapshot()?, start + 2)?;
        assert!(result.merged && !result.draft_kept);
        let disk = open(&path, false)?;
        assert_eq!(custom(&disk.vault, &id)?, [("Token".to_string(), true)]);
        assert!(disk.vault.reveal(id.clone(), "Token".into())? == b"kept");
        assert_eq!(disk.vault.entry(id)?.tags, ["merged"]);
        d.none("pending-");
        Ok(())
    }

    #[test]
    fn a_custom_field_or_tag_joins_a_newer_change_of_another_field() -> Test {
        for edit in [
            vec![set("Token", "added", Some(true))],
            vec![EntryEdit::SetTags {
                tags: Some("added".into()),
            }],
        ] {
            let d = Scratch::new()?;
            let path = d.0.join("test.kdbx");
            fs::copy(fixture(FAST), &path)?;
            let initial = open(&path, false)?;
            let start = 1_800_000_000;
            let base = d
                .write(&initial)?
                .commit_at(initial.vault.edit_snapshot()?, start)?;
            let id = base.selected.clone();
            let remote = base.opened.vault.edit_snapshot()?;
            remote.apply(
                Command::EditEntry {
                    entry_id: id.clone(),
                    changes: vec![set("Notes", "remote", None)],
                },
                start + 5,
            )?;
            fs::write(&path, encrypt(&remote, false, false)?)?;
            let mut job = attach(&d, &base.opened, &id, set("Pin", "1", Some(false)))?;
            job.changes = edit;
            let result = job.commit_at(base.opened.vault.edit_snapshot()?, start + 2)?;
            assert!(result.merged && !result.draft_kept);
            let vault = open(&path, false)?.vault;
            let entry = vault.entry(id.clone())?;
            assert!(entry.notes.as_deref() == Some("remote"));
            assert!(entry.tags == ["added"] || vault.reveal(id, "Token".into())? == b"added");
            d.none("pending-");
        }
        Ok(())
    }

    #[test]
    fn deleting_for_good_spares_what_was_restored_changed_or_added_elsewhere() -> Test {
        for change in [Change::EmptyRecycleBin, Change::DeleteGroup { id: String::new() }] {
            let d = Scratch::new()?;
            let path = d.0.join("test.kdbx");
            fs::copy(fixture(FAST), &path)?;
            let start = 1_800_000_000;
            let vault = open(&path, false)?.vault;
            let root = vault.info()?.root_group_id;
            let created = |r: kpz_ffi::ApplyResult| r.created_id.ok_or("nothing made");
            let add = |parent: &str, name: &str| {
                let (parent_id, name) = (parent.to_owned(), name.to_owned());
                vault.apply(Command::AddGroup { parent_id, name }, start)
            };
            let entry = |vault: &Vault, group: &str, at| {
                let group_id = group.to_owned();
                vault.apply(Command::AddEntry { group_id }, at)
            };
            let top = created(add(&root, "Top")?)?;
            let (kept, gone) = (created(add(&top, "Kept")?)?, created(add(&top, "Gone")?)?);
            let restored = created(entry(&vault, &kept, start)?)?;
            let changed = created(entry(&vault, &kept, start)?)?;
            let same = [
                created(entry(&vault, &kept, start)?)?,
                created(entry(&vault, &gone, start)?)?,
            ];
            let group_id = top.clone();
            vault.apply(Command::DeleteGroup { group_id }, start)?;
            fs::write(&path, encrypt(&vault, false, false)?)?;
            let base = open(&path, false)?;

            let remote = base.vault.edit_snapshot()?;
            remote.apply(
                Command::MoveEntry {
                    entry_id: restored.clone(),
                    to_group_id: root.clone(),
                },
                start + 5,
            )?;
            remote.apply(
                Command::EditEntry {
                    entry_id: changed.clone(),
                    changes: vec![set("Password", "rotated", None)],
                },
                start + 5,
            )?;
            let added = created(entry(&remote, &kept, start + 5)?)?;
            fs::write(&path, encrypt(&remote, false, false)?)?;

            let change = match change {
                Change::DeleteGroup { .. } => Change::DeleteGroup { id: top },
                other => other,
            };
            let saved = commit(&d, &base, change, start + 10)?;
            assert!(saved.merged && saved.report.message() == Some(kpz_ffi::desktop::redo::SPARED));
            let disk = open(&path, false)?.vault;
            assert!(!disk.entry(restored)?.in_recycle_bin);
            assert!(disk.reveal(changed, "Password".into())? == b"rotated");
            assert!(disk.entry(added)?.group_id == kept);
            assert!(same.into_iter().all(|id| disk.entry(id).is_err()));
            assert!(disk.groups()?.iter().all(|g| g.id != gone));
        }
        Ok(())
    }

    #[test]
    fn without_a_history_a_value_changed_on_both_sides_is_a_conflict() -> Test {
        let d = Scratch::new()?;
        let path = d.0.join("test.kdbx");
        fs::copy(fixture(FAST), &path)?;
        let start = 1_800_000_000;
        let vault = open(&path, false)?.vault;
        let group_id = vault.info()?.root_group_id;
        let made = vault.apply(Command::AddEntry { group_id }, start)?;
        let id = made.created_id.ok_or("nothing made")?;
        let mut settings = vault.database_settings()?;
        settings.history_max_items = 0;
        vault.apply(Command::SetDatabaseSettings { settings }, start)?;
        fs::write(&path, encrypt(&vault, false, false)?)?;
        let base = open(&path, false)?;
        let remote = base.vault.edit_snapshot()?;
        remote.apply(
            Command::EditEntry {
                entry_id: id.clone(),
                changes: vec![set("Password", "theirs", None)],
            },
            start + 5,
        )?;
        fs::write(&path, encrypt(&remote, false, false)?)?;
        let result = attach(&d, &base, &id, set("Password", "ours", None))?
            .commit_at(base.vault.edit_snapshot()?, start + 10);
        assert!(matches!(result, Err(Failure::Stored(CONFLICT))));
        assert!(open(&path, false)?.vault.reveal(id.clone(), "Password".into())? == b"theirs");
        let pending = d.copies("pending-");
        let copy = open(pending.first().ok_or("no draft")?, false)?;
        assert!(copy.vault.reveal(id, "Password".into())? == b"ours");
        Ok(())
    }

    #[test]
    fn a_login_updated_from_the_browser_keeps_what_changed_elsewhere() -> Test {
        let d = Scratch::new()?;
        let path = d.0.join("test.kdbx");
        fs::copy(fixture(FAST), &path)?;
        let start = SystemTime::now().duration_since(UNIX_EPOCH)?.as_secs() as i64 - 60;
        let initial = open(&path, false)?;
        let base = d
            .write(&initial)?
            .commit_at(initial.vault.edit_snapshot()?, start)?;
        let id = base.selected.clone();
        let edit = |vault: &Vault, changes, at| {
            let entry_id = id.clone();
            vault.apply(Command::EditEntry { entry_id, changes }, at)
        };
        let remote = base.opened.vault.edit_snapshot()?;
        let theirs = vec![
            set("URL", "https://new.example", None),
            set("Password", "theirs", None),
            add("new.txt", b"x"),
        ];
        edit(&remote, theirs, start + 5)?;
        fs::write(&path, encrypt(&remote, false, false)?)?;
        let local = base.opened.vault.edit_snapshot()?;
        let ours = vec![set("UserName", "user-two", None), set("Password", "ours", None)];
        edit(&local, ours, start + 10)?;
        let flush = Flush {
            path: path.clone(),
            expected: base.opened.identity.clone(),
            folder: d.0.join("Backups"),
            upgrade: false,
            draft_only: false,
        };
        assert!(flush.commit(local)?.merged);
        let disk = open(&path, false)?.vault;
        for (field, value) in [
            ("URL", "https://new.example"),
            ("UserName", "user-two"),
            ("Password", "ours"),
        ] {
            assert!(disk.reveal(id.clone(), field.into())? == value.as_bytes());
        }
        assert!(disk.attachment(id.clone(), "new.txt".into())? == b"x");
        let history = disk.entry_history(id.clone())?;
        assert!(history.iter().any(|v| {
            disk.reveal_history(id.clone(), v.index, "Password".into())
                .is_ok_and(|p| p == b"theirs")
        }));
        Ok(())
    }

    #[test]
    fn an_undo_never_takes_back_what_changed_elsewhere() -> Test {
        let d = Scratch::new()?;
        let path = d.0.join("test.kdbx");
        fs::copy(fixture(FAST), &path)?;
        let start = 1_800_000_000;
        let initial = open(&path, false)?;
        let base = d
            .write(&initial)?
            .commit_at(initial.vault.edit_snapshot()?, start)?;
        let remote = base.opened.vault.edit_snapshot()?;
        remote.apply(
            Command::EditEntry {
                entry_id: base.selected.clone(),
                changes: vec![set("Password", "rotated", None)],
            },
            start + 5,
        )?;
        let other = encrypt(&remote, false, false)?;
        fs::write(&path, &other)?;
        let result = commit(&d, &base.opened, Change::Undo, start + 10);
        assert!(matches!(result, Err(Failure::Unstaged(NOT_UNDONE))));
        assert!(fs::read(&path)? == other);
        // Merged in, the change elsewhere is not a step to undo.
        let merged = revision(&d, &base).reconcile(base.opened.vault.edit_snapshot()?)?;
        assert!(matches!(
            commit(&d, &merged.opened, Change::Undo, start + 15),
            Err(Failure::Unstaged(_))
        ));
        assert!(
            open(&path, false)?
                .vault
                .reveal(base.selected, "Password".into())?
                == b"rotated"
        );
        Ok(())
    }

    #[test]
    fn restore_and_delete_history_versions_save_verified_and_survive_reopen() -> Test {
        let d = Scratch::new()?;
        let path = d.0.join("test.kdbx");
        fs::copy(fixture(FAST), &path)?;
        let initial = open(&path, false)?;
        let start = 1_800_000_000;
        let base = d
            .write(&initial)?
            .commit_at(initial.vault.edit_snapshot()?, start)?;
        let id = base.selected.clone();
        let mut current = base;
        for (i, notes) in ["second", "third"].into_iter().enumerate() {
            current = attach(&d, &current.opened, &id, set("Notes", notes, None))?
                .commit_at(current.opened.vault.edit_snapshot()?, start + 10 + i as i64)?;
        }
        let versions = current.opened.vault.entry_history(id.clone())?;
        assert!(versions.len() >= 2);
        let before = versions.len();
        // The oldest stored version had no notes; the comparison names the field only.
        let compare = current.opened.vault.compare_history(id.clone(), 0)?;
        assert!(super::super::history::compare_text(&compare).contains("Notes"));
        let restored = structural(
            &d,
            &current.opened,
            Change::RestoreHistory {
                id: id.clone(),
                index: 0,
            },
        )?
        .commit_at(current.opened.vault.edit_snapshot()?, start + 20)?;
        assert!(!restored.draft_kept);
        let disk = open(&path, false)?;
        assert!(
            disk.vault
                .reveal(id.clone(), "Notes".into())
                .is_ok_and(|n| n.is_empty())
                || disk.vault.reveal(id.clone(), "Notes".into()).is_err()
        );
        assert_eq!(disk.vault.entry_history(id.clone())?.len(), before + 1);
        let deleted = structural(
            &d,
            &restored.opened,
            Change::DeleteHistory {
                id: id.clone(),
                index: 0,
            },
        )?
        .commit_at(restored.opened.vault.edit_snapshot()?, start + 30)?;
        assert!(!deleted.draft_kept);
        assert_eq!(open(&path, false)?.vault.entry_history(id.clone())?.len(), before);
        // An index that does not exist changes nothing.
        let bytes = fs::read(&path)?;
        assert!(
            structural(&d, &deleted.opened, Change::RestoreHistory { id, index: 999 })?
                .commit_at(deleted.opened.vault.edit_snapshot()?, start + 40)
                .is_err()
        );
        assert!(fs::read(&path)? == bytes);
        Ok(())
    }
    fn creds(password: &str) -> Credentials {
        Credentials {
            password: Some(SecretBytes::new(password.as_bytes().to_vec())),
            key_file: None,
        }
    }

    /// Open the test file with a password; `Err` when the credentials are wrong.
    fn open_with(path: &Path, password: &str) -> std::result::Result<Arc<Vault>, kpz_ffi::VaultError> {
        let file = kpz_store::load_bounded(path, DB_LIMIT).map_err(|_| kpz_ffi::VaultError::Internal)?;
        Vault::open(file.bytes, creds(password), None)
    }

    fn commit(d: &Scratch, saved: &Opened, change: Change, at: i64) -> std::result::Result<Saved, Failure> {
        structural(d, saved, change)?.commit_at(saved.vault.edit_snapshot().map_err(|_| FAILED)?, at)
    }

    fn rekey(password: &str) -> Change {
        Change::Key(KeyChange(creds(password)))
    }

    #[test]
    fn a_new_database_reopens_with_its_credentials_and_saves_like_any_other() -> Test {
        use super::super::newdb;
        let d = Scratch::new()?;
        let path = d.0.join("test.kdbx");
        let created = newdb::create(
            newdb::Request {
                path: path.clone(),
                name: "Brand new".into(),
                key: newdb::KeyRequest {
                    password: Some(SecretBytes::new(b"demopass".to_vec())),
                    key: newdb::KeyChoice::None,
                },
                hardware: None,
            },
            Arc::new(kpz_ffi::CancelToken::new()),
        )?;
        // Opening it again as an unlock does (resume checks and checkpoints it).
        let again = open(&path, false)?;
        assert!(again.identity == created.identity);
        assert_eq!(again.vault.info()?.name.as_deref(), Some("Brand new"));
        let first = d
            .write(&again)?
            .commit_at(again.vault.edit_snapshot()?, 1_800_000_000)?;
        assert!(!first.merged && !first.draft_kept);
        let disk = open(&path, false)?;
        assert_eq!(
            disk.vault.entry(first.selected)?.title.as_deref(),
            Some("Unicode 測試")
        );
        // The first save made a backup of the file the dialog created.
        assert!(!d.copies("kpz-backup-").is_empty());
        let checkpoint = reopen(&d)?;
        assert!(checkpoint.opened.vault.info().is_ok());
        Ok(())
    }

    #[test]
    fn changing_the_master_key_replaces_the_old_credentials_and_backs_up() -> Test {
        let d = Scratch::new()?;
        let path = d.0.join("test.kdbx");
        fs::copy(fixture(FAST), &path)?;
        let before = fs::read(&path)?;
        let base = open(&path, false)?;
        let changed = commit(&d, &base, rekey("new pass 測試"), 1_800_000_000)?;
        assert!(!changed.merged && !changed.draft_kept);
        // Old credentials fail, new ones open.
        assert!(open_with(&path, "demopass").is_err());
        assert!(open_with(&path, "new pass 測試").is_ok());
        // The previous version is kept, and still opens with the old credentials.
        let backups = d.copies("kpz-backup-");
        assert_eq!(backups.len(), 1);
        assert!(fs::read(backups.first().ok_or(FAILED)?)? == before);
        assert!(open_with(backups.first().ok_or(FAILED)?, "demopass").is_ok());
        d.none("pending-");
        // The session goes on with the new credentials and saves again with them.
        let second = d
            .write(&changed.opened)?
            .commit_at(changed.opened.vault.edit_snapshot()?, 1_800_000_010)?;
        assert!(!second.draft_kept);
        assert!(open_with(&path, "demopass").is_err());
        assert!(open_with(&path, "new pass 測試")?.entry(second.selected).is_ok());
        Ok(())
    }

    #[test]
    fn changing_the_master_key_merges_a_changed_disk_copy_made_with_the_old_credentials() -> Test {
        let d = Scratch::new()?;
        let path = d.0.join("test.kdbx");
        fs::copy(fixture(FAST), &path)?;
        let initial = open(&path, false)?;
        let start = 1_800_000_000;
        let base = d
            .write(&initial)?
            .commit_at(initial.vault.edit_snapshot()?, start)?;
        // Another program saves a new entry with the OLD credentials first.
        let remote = base.opened.vault.edit_snapshot()?;
        let other = remote.apply(
            Command::AddEntry {
                group_id: base.opened.vault.info()?.root_group_id,
            },
            start + 1,
        )?;
        let remote_bytes = encrypt(&remote, false, false)?;
        fs::write(&path, &remote_bytes)?;
        let changed = commit(&d, &base.opened, rekey("rotated"), start + 2)?;
        assert!(changed.merged && !changed.draft_kept);
        // The merged file has the new credentials and both sides' entries.
        assert!(open_with(&path, "demopass").is_err());
        let disk = open_with(&path, "rotated")?;
        disk.entry(other.created_id.ok_or(FAILED)?)?;
        disk.entry(base.selected)?;
        // The disk copy that was merged is kept as it was, with the old credentials.
        let backup = d
            .copies("kpz-backup-")
            .into_iter()
            .find(|p| fs::read(p).is_ok_and(|b| b == remote_bytes))
            .ok_or(FAILED)?;
        assert!(open_with(&backup, "demopass").is_ok());
        d.none("pending-");
        // And the session carries on with the new credentials.
        assert!(changed.opened.vault.edit_snapshot().is_ok());
        let more = d
            .write(&changed.opened)?
            .commit_at(changed.opened.vault.edit_snapshot()?, start + 3)?;
        assert!(open_with(&path, "rotated")?.entry(more.selected).is_ok());
        Ok(())
    }

    #[test]
    fn changing_the_master_key_is_refused_safely_when_the_disk_copy_has_other_credentials() -> Test {
        let d = Scratch::new()?;
        let path = d.0.join("test.kdbx");
        fs::copy(fixture(FAST), &path)?;
        let base = open(&path, false)?;
        // Another instance already changed the key on disk.
        let remote = base.vault.edit_snapshot()?;
        remote.apply(
            Command::ChangeCredentials {
                credentials: creds("someone else"),
            },
            1_800_000_001,
        )?;
        let remote_bytes = encrypt(&remote, false, false)?;
        fs::write(&path, &remote_bytes)?;
        let result = commit(&d, &base, rekey("mine"), 1_800_000_002);
        assert!(matches!(result, Err(Failure::Stored(CONFLICT))));
        assert!(fs::read(&path)? == remote_bytes);
        // The encrypted local version stays in Recover as a pending file.
        d.count("pending-", 1);
        assert!(open_with(&path, "someone else").is_ok());
        Ok(())
    }

    #[test]
    fn blank_or_failed_credentials_change_nothing() -> Test {
        let d = Scratch::new()?;
        let path = d.0.join("test.kdbx");
        fs::copy(fixture(FAST), &path)?;
        let bytes = fs::read(&path)?;
        let base = open(&path, false)?;
        let result = commit(
            &d,
            &base,
            Change::Key(KeyChange(Credentials::default())),
            1_800_000_000,
        );
        assert!(result.is_err());
        assert!(fs::read(&path)? == bytes);
        assert!(open_with(&path, "demopass").is_ok());
        Ok(())
    }

    #[test]
    fn database_settings_kdf_and_cipher_round_trip_and_stay_openable() -> Test {
        use kpz_ffi::{CipherKind, KdfSettings};
        let d = Scratch::new()?;
        let path = d.0.join("test.kdbx");
        fs::copy(fixture(FAST), &path)?;
        let base = open(&path, false)?;
        let mut settings = base.vault.database_settings()?;
        settings.name = "Renamed 測試".into();
        settings.description = "About".into();
        settings.default_user_name = "someone".into();
        settings.recycle_bin_enabled = false;
        settings.history_max_items = 7;
        settings.history_max_size = 2 * 1024 * 1024;
        let kdf = KdfSettings::Argon2id {
            memory: 8 << 20,
            iterations: 2,
            parallelism: 2,
        };
        let saved = commit(
            &d,
            &base,
            Change::Settings(SettingsChange {
                settings: settings.clone(),
                kdf: Some(kdf),
                cipher: Some(CipherKind::ChaCha20),
            }),
            1_800_000_000,
        )?;
        assert!(!saved.merged);
        let disk = open(&path, false)?;
        assert!(disk.vault.database_settings()? == settings);
        let info = disk.vault.info()?;
        assert!(info.kdf == kdf && info.cipher == CipherKind::ChaCha20);
        // The preview's own opening checks accept what the sheet wrote.
        assert!(super::super::cost::check(&fs::read(&path)?).is_ok());
        assert!(!d.copies("kpz-backup-").is_empty());
        // Settings only (no new KDF or cipher) leave the header as it was.
        let mut again = settings.clone();
        again.name = "Second".into();
        commit(
            &d,
            &saved.opened,
            Change::Settings(SettingsChange {
                settings: again,
                kdf: None,
                cipher: None,
            }),
            1_800_000_010,
        )?;
        let info = open(&path, false)?.vault.info()?;
        assert!(info.kdf == kdf && info.cipher == CipherKind::ChaCha20);
        assert_eq!(info.name.as_deref(), Some("Second"));
        Ok(())
    }

    #[test]
    fn a_new_kdf_survives_a_merge_with_a_changed_disk_file() -> Test {
        use kpz_ffi::{CipherKind, KdfSettings};
        let d = Scratch::new()?;
        let path = d.0.join("test.kdbx");
        fs::copy(fixture(FAST), &path)?;
        let initial = open(&path, false)?;
        let start = 1_800_000_000;
        let base = d
            .write(&initial)?
            .commit_at(initial.vault.edit_snapshot()?, start)?;
        let remote = base.opened.vault.edit_snapshot()?;
        let other = remote.apply(
            Command::AddEntry {
                group_id: base.opened.vault.info()?.root_group_id,
            },
            start + 1,
        )?;
        fs::write(&path, encrypt(&remote, false, false)?)?;
        let kdf = KdfSettings::AesKdf { rounds: 20_000 };
        let settings = base.opened.vault.database_settings()?;
        let saved = commit(
            &d,
            &base.opened,
            Change::Settings(SettingsChange {
                settings,
                kdf: Some(kdf),
                cipher: Some(CipherKind::ChaCha20),
            }),
            start + 2,
        )?;
        assert!(saved.merged);
        let disk = open(&path, false)?;
        disk.vault.entry(other.created_id.ok_or(FAILED)?)?;
        disk.vault.entry(base.selected)?;
        let info = disk.vault.info()?;
        assert!(info.kdf == kdf && info.cipher == CipherKind::ChaCha20);
        d.none("pending-");
        Ok(())
    }

    #[test]
    fn emptying_the_recycle_bin_removes_its_contents_for_good() -> Test {
        let d = Scratch::new()?;
        let path = d.0.join("test.kdbx");
        fs::copy(fixture(FAST), &path)?;
        let initial = open(&path, false)?;
        let start = 1_800_000_000;
        let mut at = start;
        let mut next = d.write(&initial)?.commit_at(initial.vault.edit_snapshot()?, at)?;
        let entry = next.selected.clone();
        // Make sure the bin is on, then delete the entry into it.
        let mut settings = next.opened.vault.database_settings()?;
        if !settings.recycle_bin_enabled {
            settings.recycle_bin_enabled = true;
            at += 1;
            next = commit(
                &d,
                &next.opened,
                Change::Settings(SettingsChange {
                    settings,
                    kdf: None,
                    cipher: None,
                }),
                at,
            )?;
        }
        at += 1;
        next = commit(&d, &next.opened, Change::DeleteEntry { id: entry.clone() }, at)?;
        let disk = open(&path, false)?;
        assert!(disk.vault.entry(entry.clone())?.in_recycle_bin);
        assert!(disk.vault.info()?.entries_in_recycle_bin >= 1);
        // A concurrent disk change in another place merges with the emptying.
        let remote = next.opened.vault.edit_snapshot()?;
        let added = remote.apply(
            Command::AddEntry {
                group_id: next.opened.vault.info()?.root_group_id,
            },
            at + 1,
        )?;
        fs::write(&path, encrypt(&remote, false, false)?)?;
        let emptied = commit(&d, &next.opened, Change::EmptyRecycleBin, at + 2)?;
        assert!(emptied.merged);
        let disk = open(&path, false)?;
        assert!(disk.vault.entry(entry).is_err());
        assert_eq!(disk.vault.info()?.entries_in_recycle_bin, 0);
        disk.vault.entry(added.created_id.ok_or(FAILED)?)?;
        assert!(!d.copies("kpz-backup-").is_empty());
        // Emptying an empty bin is harmless.
        commit(&d, &emptied.opened, Change::EmptyRecycleBin, at + 3)?;
        Ok(())
    }

    #[test]
    fn moving_a_group_saves_and_refuses_a_move_into_itself() -> Test {
        let d = Scratch::new()?;
        let path = d.0.join("test.kdbx");
        fs::copy(fixture(FAST), &path)?;
        let initial = open(&path, false)?;
        let root = initial.vault.info()?.root_group_id;
        let start = 1_800_000_000;
        let mut at = start;
        let mut state = Opened {
            vault: initial.vault.clone(),
            identity: initial.identity.clone(),
        };
        for name in ["Alpha", "Beta"] {
            at += 1;
            state = commit(
                &d,
                &state,
                Change::AddGroup {
                    parent: root.clone(),
                    name: name.into(),
                },
                at,
            )?
            .opened;
        }
        let alpha = group_id(&state.vault, "Alpha")?;
        let beta = group_id(&state.vault, "Beta")?;
        at += 1;
        state = commit(
            &d,
            &state,
            Change::MoveGroup {
                id: alpha.clone(),
                to: beta.clone(),
            },
            at,
        )?
        .opened;
        let disk = open(&path, false)?;
        let moved = disk
            .vault
            .groups()?
            .into_iter()
            .find(|g| g.id == alpha)
            .ok_or(FAILED)?;
        assert_eq!(moved.parent_id.as_deref(), Some(beta.as_str()));
        // Into its own subtree is refused by the core and writes nothing.
        let bytes = fs::read(&path)?;
        assert!(
            commit(
                &d,
                &state,
                Change::MoveGroup {
                    id: beta.clone(),
                    to: alpha.clone(),
                },
                at + 1,
            )
            .is_err()
        );
        assert!(fs::read(&path)? == bytes);
        // The root cannot move either.
        assert!(commit(&d, &state, Change::MoveGroup { id: root, to: beta }, at + 2,).is_err());
        assert!(fs::read(&path)? == bytes);
        Ok(())
    }

    use kpz_ffi::desktop::batch::Act;

    /// The open file, its new entries and the group beside them.
    type Several = (Opened, Vec<String>, String);

    /// `n` entries in the root of the test file and a group "Work", saved at `start`.
    fn several(
        d: &Scratch,
        n: usize,
        start: i64,
    ) -> std::result::Result<Several, Box<dyn std::error::Error>> {
        let path = d.0.join("test.kdbx");
        fs::copy(fixture(FAST), &path)?;
        let vault = open(&path, false)?.vault;
        let root = vault.info()?.root_group_id;
        let mut ids = Vec::new();
        for _ in 0..n {
            let group_id = root.clone();
            let made = vault.apply(Command::AddEntry { group_id }, start)?;
            ids.push(made.created_id.ok_or(FAILED)?);
        }
        let name = "Work".to_owned();
        let made = vault.apply(
            Command::AddGroup {
                parent_id: root,
                name,
            },
            start,
        )?;
        fs::write(&path, encrypt(&vault, false, false)?)?;
        Ok((open(&path, false)?, ids, made.created_id.ok_or(FAILED)?))
    }

    fn all(ids: &[String], act: Act) -> Change {
        let ids = ids.to_vec();
        Change::Batch(Batch { ids, act })
    }

    /// Change the file as another program would.
    fn elsewhere(d: &Scratch, base: &Opened, commands: Vec<Command>, at: i64) -> Test {
        let remote = base.vault.edit_snapshot()?;
        for command in commands {
            remote.apply(command, at)?;
        }
        fs::write(d.0.join("test.kdbx"), encrypt(&remote, false, false)?)?;
        Ok(())
    }

    #[test]
    fn an_action_on_several_entries_is_one_save_and_one_undo_step() -> Test {
        let d = Scratch::new()?;
        let start = 1_800_000_000;
        let (base, ids, work) = several(&d, 3, start)?;
        let saved = commit(&d, &base, all(&ids, Act::Move(work.clone())), start + 1)?;
        d.count("previous-", d.copies("previous-").len().min(1));
        let disk = open(&d.0.join("test.kdbx"), false)?.vault;
        for id in &ids {
            assert!(disk.entry(id.clone())?.group_id == work);
        }
        // One step back takes them all back, and there is no second one.
        let back = commit(&d, &saved.opened, Change::Undo, start + 2)?;
        let state = back.opened.vault.undo_state()?;
        assert!(!state.can_undo && state.can_redo);
        let disk = open(&d.0.join("test.kdbx"), false)?.vault;
        for id in &ids {
            assert!(disk.entry(id.clone())?.group_id != work);
        }
        // One that is not there: nothing is written.
        let bytes = fs::read(d.0.join("test.kdbx"))?;
        let mut wrong = ids.clone();
        wrong.push("0123456789abcdef0123456789abcdef".into());
        assert!(commit(&d, &back.opened, all(&wrong, Act::Favorite(true)), start + 3).is_err());
        assert!(fs::read(d.0.join("test.kdbx"))? == bytes);
        d.none("pending-");
        Ok(())
    }

    #[test]
    fn tags_of_several_entries_join_what_changed_in_the_file() -> Test {
        let d = Scratch::new()?;
        let start = 1_800_000_000;
        let (base, ids, _) = several(&d, 3, start)?;
        let [changed, gone, same] = ids.as_slice() else {
            return Err("ids".into());
        };
        let entry_id = changed.clone();
        let tags = Some("theirs".to_owned());
        let changes = vec![set("Password", "rotated", None), EntryEdit::SetTags { tags }];
        let entry = gone.clone();
        elsewhere(
            &d,
            &base,
            vec![
                Command::EditEntry { entry_id, changes },
                Command::DeleteEntry {
                    entry_id: entry.clone(),
                },
                Command::DeleteEntry { entry_id: entry },
            ],
            start + 5,
        )?;
        // At the same second as the other change, which must not make rivals of the two.
        let saved = commit(&d, &base, all(&ids, Act::AddTags(vec!["mine".into()])), start + 5)?;
        assert!(saved.merged && !saved.draft_kept);
        let disk = open(&d.0.join("test.kdbx"), false)?.vault;
        assert_eq!(disk.entry(changed.clone())?.tags, ["theirs", "mine"]);
        // The first version and the one of the other program, which was not written over.
        assert_eq!(disk.entry(changed.clone())?.history_count, 2);
        assert!(disk.reveal(changed.clone(), "Password".into())? == b"rotated");
        assert!(disk.entry(gone.clone()).is_err());
        assert_eq!(disk.entry(same.clone())?.tags, ["mine"]);
        d.none("pending-");
        Ok(())
    }

    #[test]
    fn deleting_several_for_good_spares_the_one_changed_elsewhere() -> Test {
        let d = Scratch::new()?;
        let start = 1_800_000_000;
        let (base, ids, work) = several(&d, 4, start)?;
        let binned = commit(&d, &base, all(&ids, Act::Delete { for_good: false }), start + 1)?;
        let [changed, restored, one, two] = ids.as_slice() else {
            return Err("ids".into());
        };
        assert!(binned.opened.vault.entry(one.clone())?.in_recycle_bin);
        elsewhere(
            &d,
            &binned.opened,
            vec![
                Command::EditEntry {
                    entry_id: changed.clone(),
                    changes: vec![set("Password", "rotated", None)],
                },
                Command::MoveEntry {
                    entry_id: restored.clone(),
                    to_group_id: work.clone(),
                },
            ],
            start + 5,
        )?;
        let delete = all(&ids, Act::Delete { for_good: true });
        let saved = commit(&d, &binned.opened, delete, start + 10)?;
        assert!(saved.merged && saved.report.message() == Some(kpz_ffi::desktop::redo::SPARED));
        let disk = open(&d.0.join("test.kdbx"), false)?.vault;
        assert!(disk.reveal(changed.clone(), "Password".into())? == b"rotated");
        assert!(disk.entry(restored.clone())?.group_id == work);
        assert!(disk.entry(one.clone()).is_err() && disk.entry(two.clone()).is_err());
        Ok(())
    }

    #[test]
    fn entries_moved_or_recycled_together_keep_what_changed_in_the_file() -> Test {
        for recycle in [false, true] {
            let d = Scratch::new()?;
            let start = 1_800_000_000;
            let (base, ids, work) = several(&d, 3, start)?;
            let changed = ids.first().ok_or("ids")?.clone();
            elsewhere(
                &d,
                &base,
                vec![Command::EditEntry {
                    entry_id: changed.clone(),
                    changes: vec![set("Password", "rotated", None)],
                }],
                start + 5,
            )?;
            let act = if recycle {
                Act::Delete { for_good: false }
            } else {
                Act::Move(work.clone())
            };
            let saved = commit(&d, &base, all(&ids, act), start + 10)?;
            assert!(saved.merged && !saved.draft_kept);
            let disk = open(&d.0.join("test.kdbx"), false)?.vault;
            for id in &ids {
                let entry = disk.entry(id.clone())?;
                assert!(entry.in_recycle_bin == recycle && (recycle || entry.group_id == work));
            }
            assert!(disk.reveal(changed, "Password".into())? == b"rotated");
            d.none("pending-");
        }
        Ok(())
    }

    #[test]
    fn a_hardware_key_is_asked_once_for_several_entries() -> Test {
        let d = Scratch::new()?;
        let bus = Fake::one();
        let mut state = make_keyed(&d, &bus)?;
        let mut ids = Vec::new();
        for at in 0..3 {
            let snapshot = state.vault.edit_snapshot()?;
            let saved = d.write(&state)?.commit_at(snapshot, 1_800_000_000 + at)?;
            ids.push(saved.selected);
            state = saved.opened;
        }
        let asked = |state: &Opened, change, at| -> std::result::Result<_, Box<dyn std::error::Error>> {
            let calls = bus.calls();
            let saved = commit(&d, state, change, at)?;
            Ok((bus.calls() - calls, saved.opened))
        };
        let (one, state) = asked(
            &state,
            all(ids.get(..1).ok_or("ids")?, Act::Favorite(true)),
            1_800_000_010,
        )?;
        let (three, _) = asked(&state, all(&ids, Act::Delete { for_good: false }), 1_800_000_011)?;
        assert!(one > 0 && one == three, "{one} and {three}");
        Ok(())
    }

    // ------------------------------------------------------------ hardware keys

    use super::super::hwkey::{self, fake::Fake};

    fn secret(text: &str) -> Option<SecretBytes> {
        Some(SecretBytes::new(text.as_bytes().to_vec()))
    }

    /// A new keyed database (password `pw`) in `d`, made through the same code as the form.
    fn make_keyed(d: &Scratch, bus: &Fake) -> std::result::Result<Opened, Box<dyn std::error::Error>> {
        let key = hwkey::Key::open(bus, "fake-0", 2)?;
        Ok(super::super::newdb::create(
            super::super::newdb::Request {
                path: d.0.join("test.kdbx"),
                name: "Keyed".into(),
                key: super::super::newdb::KeyRequest {
                    password: secret("pw"),
                    key: super::super::newdb::KeyChoice::None,
                },
                hardware: Some(key),
            },
            Arc::new(kpz_ffi::CancelToken::new()),
        )?)
    }

    fn reopen_keyed(d: &Scratch, bus: &Fake) -> std::result::Result<Arc<Vault>, Box<dyn std::error::Error>> {
        let key = hwkey::Key::open(bus, "fake-0", 2)?;
        let bytes = fs::read(d.0.join("test.kdbx"))?;
        Ok(Vault::open_with_hardware_key(
            bytes,
            Credentials {
                password: secret("pw"),
                key_file: None,
            },
            key.device,
            None,
        )?)
    }

    fn titles(vault: &Vault) -> std::result::Result<Vec<String>, Box<dyn std::error::Error>> {
        let mut all: Vec<String> = vault
            .entries(String::new(), kpz_ffi::SearchOptions::default())?
            .into_iter()
            .filter_map(|e| e.title)
            .collect();
        all.sort();
        Ok(all)
    }

    fn titles_on_disk(
        d: &Scratch,
        bus: &Fake,
    ) -> std::result::Result<Vec<String>, Box<dyn std::error::Error>> {
        let vault = reopen_keyed(d, bus)?;
        titles(&vault)
    }

    #[test]
    fn a_keyed_database_is_saved_from_a_snapshot_with_a_touch_and_reopens_with_the_key() -> Test {
        let d = Scratch::new()?;
        let bus = Fake::one();
        let created = make_keyed(&d, &bus)?;
        assert!(is_keyed(&created.vault));
        let saved = d
            .write(&created)?
            .commit_at(created.vault.edit_snapshot()?, 1_800_000_000)?;
        // Saved from a private snapshot: the new vault holds the entry, the source does not.
        assert!(!Arc::ptr_eq(&saved.opened.vault, &created.vault));
        assert_eq!(titles(&saved.opened.vault)?, ["Unicode 測試"]);
        assert!(titles(&created.vault)?.is_empty());
        assert!(is_keyed(&saved.opened.vault));
        // The file opens with the password and the key, not without the key.
        assert_eq!(titles_on_disk(&d, &bus)?, ["Unicode 測試"]);
        let bytes = fs::read(d.0.join("test.kdbx"))?;
        assert!(
            Vault::open(
                bytes,
                Credentials {
                    password: secret("pw"),
                    key_file: None
                },
                None
            )
            .is_err()
        );
        Ok(())
    }

    #[test]
    fn a_missing_key_fails_the_save_without_losing_anything_and_a_lock_copy_needs_no_key() -> Test {
        let d = Scratch::new()?;
        let bus = Fake::one();
        let created = make_keyed(&d, &bus)?;
        let on_disk = fs::read(d.0.join("test.kdbx"))?;
        bus.unplug_all();
        let calls = bus.calls();
        // A normal save asks the key, fails with a message and writes nothing; the visible
        // vault never saw the edit.
        let Err(Failure::Device(text)) = d
            .write(&created)?
            .commit_at(created.vault.edit_snapshot()?, 1_800_000_000)
        else {
            return Err("expected a device failure".into());
        };
        assert!(text.contains("hardware key"));
        assert!(bus.calls() > calls);
        assert!(titles(&created.vault)?.is_empty());
        assert_eq!(fs::read(d.0.join("test.kdbx"))?, on_disk);
        // The copy a lock keeps never touches the device (review R1): it is staged in Recover and
        // opens with the same credentials and key as the file on disk.
        let calls = bus.calls();
        let mut draft = d.write(&created)?;
        draft.draft_only = true;
        let Err(Failure::Stored(_)) = draft.commit_at(created.vault.edit_snapshot()?, 1_800_000_001) else {
            return Err("expected the draft to be stored".into());
        };
        assert_eq!(bus.calls(), calls, "the lock copy must not ask the key");
        assert_eq!(d.copies("pending-").len(), 1);
        let staged = fs::read(d.copies("pending-").first().ok_or("copy")?)?;
        let other = Fake::one();
        let key = hwkey::Key::open(other.as_ref(), "fake-0", 2)?;
        let reopened = Vault::open_with_hardware_key(
            staged,
            Credentials {
                password: secret("pw"),
                key_file: None,
            },
            key.device,
            None,
        )?;
        assert_eq!(titles(&reopened)?, ["Unicode 測試"]);
        Ok(())
    }

    #[test]
    fn an_outside_change_is_merged_into_a_keyed_vault_and_the_result_still_opens() -> Test {
        let d = Scratch::new()?;
        let bus = Fake::one();
        let created = make_keyed(&d, &bus)?;
        // Another program saves the file first (a new entry, its own KDF seed).
        let other_bus = Fake::one();
        let remote = reopen_keyed(&d, &other_bus)?;
        let root = remote.info()?.root_group_id;
        let added = remote.apply(Command::AddEntry { group_id: root }, 1_800_000_000)?;
        remote.apply(
            Command::EditEntry {
                entry_id: added.created_id.ok_or(FAILED)?,
                changes: vec![EntryEdit::SetField {
                    name: "Title".into(),
                    value: SecretString::new("From elsewhere".into()),
                    protect: None,
                }],
            },
            1_800_000_001,
        )?;
        fs::write(d.0.join("test.kdbx"), remote.save(SaveOptions::default(), None)?)?;
        // This session saves its own edit from the identity it read: merged, not overwritten.
        let saved = d
            .write(&created)?
            .commit_at(created.vault.edit_snapshot()?, 1_800_000_010)?;
        assert!(saved.merged);
        assert!(is_keyed(&saved.opened.vault));
        let want = ["From elsewhere", "Unicode 測試"];
        assert_eq!(titles(&saved.opened.vault)?, want);
        assert_eq!(titles_on_disk(&d, &bus)?, want);
        Ok(())
    }

    #[test]
    fn the_checking_of_a_changed_file_without_the_key_changes_nothing_and_stays_open() -> Test {
        let d = Scratch::new()?;
        let bus = Fake::one();
        let created = make_keyed(&d, &bus)?;
        let remote = reopen_keyed(&d, &Fake::one())?;
        let root = remote.info()?.root_group_id;
        remote.apply(
            Command::AddGroup {
                parent_id: root,
                name: "Elsewhere".into(),
            },
            1_800_000_000,
        )?;
        fs::write(d.0.join("test.kdbx"), remote.save(SaveOptions::default(), None)?)?;
        bus.unplug_all();
        let revision = Revision {
            path: d.0.join("test.kdbx"),
            folder: d.0.join("Backups"),
            selected: String::new(),
            bytes: fs::read(d.0.join("test.kdbx"))?,
        };
        let before = created.vault.revision()?;
        let Err(Failure::Device(_)) = revision.update(created.vault.edit_snapshot()?, None) else {
            return Err("a missing key must not lock or lose anything".into());
        };
        assert_eq!(created.vault.revision()?, before);
        Ok(())
    }

    fn change(
        d: &Scratch,
        opened: &Opened,
        change: HwKeyChange,
        copy: Arc<Vault>,
    ) -> std::result::Result<Saved, Failure> {
        let mut write = d.write(opened).map_err(Failure::from)?;
        write.target = Target::Structure(Change::HwKey(change));
        write.changes = Vec::new();
        write.expected =
            kpz_store::identity(&d.0.join("test.kdbx")).map_err(|_| Failure::Unstaged(FAILED))?;
        write.commit_at(copy, 1_800_000_100)
    }

    #[test]
    fn a_key_is_added_replaced_and_removed_with_the_master_key() -> Test {
        let d = Scratch::new()?;
        fs::copy(fixture(FAST), d.0.join("test.kdbx"))?;
        let plain = open(&d.0.join("test.kdbx"), false)?;
        let bus = Fake::one();
        let key = hwkey::Key::open(bus.as_ref(), "fake-0", 2)?;
        // Add: a plain database gets a key (from a snapshot, as every plain save does).
        let creds = || Credentials {
            password: secret("demopass"),
            key_file: None,
        };
        let added = change(
            &d,
            &plain,
            HwKeyChange {
                credentials: creds(),
                device: Some(key.device.clone()),
            },
            plain.vault.edit_snapshot()?,
        )?;
        assert!(is_keyed(&added.opened.vault));
        let bytes = fs::read(d.0.join("test.kdbx"))?;
        assert!(Vault::open(bytes.clone(), creds(), None).is_err());
        assert!(Vault::open_with_hardware_key(bytes, creds(), key.device.clone(), None).is_ok());
        // Keeping the key while the password changes works on a snapshot of the keyed vault.
        let again = change(
            &d,
            &added.opened,
            HwKeyChange {
                credentials: Credentials {
                    password: secret("newpass"),
                    key_file: None,
                },
                device: Some(key.device.clone()),
            },
            added.opened.vault.edit_snapshot()?,
        )?;
        assert!(is_keyed(&again.opened.vault));
        // Removing the key needs something else to protect the database: refused, nothing changed.
        let none = change(
            &d,
            &again.opened,
            HwKeyChange {
                credentials: Credentials::default(),
                device: None,
            },
            again.opened.vault.edit_snapshot()?,
        );
        let Err(Failure::Device(text)) = none else {
            return Err("removing the last protection must be refused".into());
        };
        assert!(text.contains("Nothing was changed"));
        assert!(is_keyed(&again.opened.vault));
        // With a password it goes: the database opens without the device, and not with the old password.
        let removed = change(
            &d,
            &again.opened,
            HwKeyChange {
                credentials: Credentials {
                    password: secret("plainpass"),
                    key_file: None,
                },
                device: None,
            },
            again.opened.vault.edit_snapshot()?,
        )?;
        assert!(!is_keyed(&removed.opened.vault));
        let bytes = fs::read(d.0.join("test.kdbx"))?;
        assert!(
            Vault::open(
                bytes,
                Credentials {
                    password: secret("plainpass"),
                    key_file: None
                },
                None
            )
            .is_ok()
        );
        Ok(())
    }

    /// A key change made while the file changed on disk (R13): the disk copy still has the
    /// old protection, so it is merged from the snapshot of before the change and the
    /// change is applied again.
    fn change_after_outside_save(
        d: &Scratch,
        opened: &Opened,
        remote: &Vault,
        change_to: HwKeyChange,
    ) -> std::result::Result<Saved, Failure> {
        let path = d.0.join("test.kdbx");
        let mut write = d.write(opened).map_err(Failure::from)?;
        write.target = Target::Structure(Change::HwKey(change_to));
        write.changes = Vec::new();
        write.expected = kpz_store::identity(&path).map_err(|_| Failure::Unstaged(FAILED))?;
        // Another program saves first, with the old protection.
        let bytes = remote
            .save(SaveOptions::default(), None)
            .map_err(|_| Failure::Unstaged(FAILED))?;
        fs::write(&path, bytes).map_err(|_| Failure::Unstaged(FAILED))?;
        write.commit_at(opened.vault.edit_snapshot().map_err(|_| FAILED)?, 1_800_000_100)
    }

    #[test]
    fn adding_a_key_survives_a_changed_disk_copy() -> Test {
        let d = Scratch::new()?;
        fs::copy(fixture(FAST), d.0.join("test.kdbx"))?;
        let plain = open(&d.0.join("test.kdbx"), false)?;
        let remote = plain.vault.edit_snapshot()?;
        let other = remote.apply(
            Command::AddEntry {
                group_id: plain.vault.info()?.root_group_id,
            },
            1_800_000_001,
        )?;
        let bus = Fake::one();
        let key = hwkey::Key::open(bus.as_ref(), "fake-0", 2)?;
        let creds = || Credentials {
            password: secret("demopass"),
            key_file: None,
        };
        let saved = change_after_outside_save(
            &d,
            &plain,
            &remote,
            HwKeyChange {
                credentials: creds(),
                device: Some(key.device.clone()),
            },
        )?;
        assert!(saved.merged && is_keyed(&saved.opened.vault));
        d.none("pending-");
        let bytes = fs::read(d.0.join("test.kdbx"))?;
        assert!(Vault::open(bytes.clone(), creds(), None).is_err());
        let disk = Vault::open_with_hardware_key(bytes, creds(), key.device.clone(), None)?;
        disk.entry(other.created_id.ok_or(FAILED)?)?;
        Ok(())
    }

    #[test]
    fn changing_a_keyed_databases_password_survives_a_changed_disk_copy() -> Test {
        let d = Scratch::new()?;
        let bus = Fake::one();
        let created = make_keyed(&d, &bus)?;
        let key = hwkey::Key::open(bus.as_ref(), "fake-0", 2)?;
        // The file on disk, then a copy another program saves with its own KDF seed.
        let first = d
            .write(&created)?
            .commit_at(created.vault.edit_snapshot()?, 1_800_000_000)?;
        let remote = reopen_keyed(&d, &Fake::one())?;
        remote.apply(
            Command::AddGroup {
                parent_id: remote.info()?.root_group_id,
                name: "Elsewhere".into(),
            },
            1_800_000_001,
        )?;
        let saved = change_after_outside_save(
            &d,
            &first.opened,
            &remote,
            HwKeyChange {
                credentials: Credentials {
                    password: secret("newpass"),
                    key_file: None,
                },
                device: Some(key.device.clone()),
            },
        )?;
        assert!(saved.merged && is_keyed(&saved.opened.vault));
        d.none("pending-");
        let open_with = |password: &str| {
            Vault::open_with_hardware_key(
                fs::read(d.0.join("test.kdbx")).unwrap_or_default(),
                Credentials {
                    password: secret(password),
                    key_file: None,
                },
                key.device.clone(),
                None,
            )
        };
        assert!(open_with("pw").is_err());
        let disk = open_with("newpass")?;
        assert!(disk.groups()?.iter().any(|g| g.name == "Elsewhere"));
        Ok(())
    }

    #[test]
    fn a_failed_credential_change_on_a_keyed_vault_rolls_back() -> Test {
        let d = Scratch::new()?;
        let bus = Fake::one();
        let created = make_keyed(&d, &bus)?;
        let key = hwkey::Key::open(bus.as_ref(), "fake-0", 2)?;
        let revision = created.vault.revision()?;
        let new_password = || HwKeyChange {
            credentials: Credentials {
                password: secret("newpass"),
                key_file: None,
            },
            device: Some(key.device.clone()),
        };
        // 1. The key is gone at the change: refused, the visible vault is untouched.
        let on_disk = fs::read(d.0.join("test.kdbx"))?;
        bus.unplug_all();
        let Err(Failure::Device(_)) = change(&d, &created, new_password(), created.vault.edit_snapshot()?)
        else {
            return Err("expected a device failure".into());
        };
        bus.plug().plug_in();
        // 2. The change is applied to the snapshot but the file cannot be written: the new
        // password lives only in the dropped snapshot.
        let path = d.0.join("test.kdbx");
        let mut permissions = fs::metadata(&path)?.permissions();
        permissions.set_readonly(true);
        fs::set_permissions(&path, permissions.clone())?;
        let failed = change(&d, &created, new_password(), created.vault.edit_snapshot()?);
        #[allow(clippy::permissions_set_readonly_false)]
        permissions.set_readonly(false);
        fs::set_permissions(&path, permissions)?;
        assert!(failed.is_err());
        assert_eq!(fs::read(&path)?, on_disk);
        // The visible vault is as it was: same revision, still keyed, and a later save
        // writes a file that opens with the old password and not the new one.
        assert_eq!(created.vault.revision()?, revision);
        assert!(is_keyed(&created.vault));
        d.write(&created)?
            .commit_at(created.vault.edit_snapshot()?, 1_800_000_200)?;
        let open_with = |password: &str| {
            Vault::open_with_hardware_key(
                fs::read(&path).unwrap_or_default(),
                Credentials {
                    password: secret(password),
                    key_file: None,
                },
                key.device.clone(),
                None,
            )
        };
        assert!(open_with("pw").is_ok());
        assert!(open_with("newpass").is_err());
        Ok(())
    }
}
