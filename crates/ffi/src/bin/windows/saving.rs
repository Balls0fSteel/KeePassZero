//! An editor works on a private snapshot. The displayed vault is replaced
//! only after the encrypted bytes have been verified and committed.
use super::session::{DB_LIMIT, Opened};
use kpz_ffi::{Command, EntryEdit, SaveOptions, Vault};
use kpz_store::{Backups, FileIdentity, StoreError};
use std::fs::{self, OpenOptions};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{SystemTime, UNIX_EPOCH};

pub type Result<T> = std::result::Result<T, &'static str>;
pub const FAILED: &str = "Could not save. Check the backup folder and free space.";
pub const CONFLICT: &str = "File changed or moved. Your edits are in Recover → pending. Compare both copies.";
pub const KEPT: &str = "Save failed. Find your encrypted edits in Recover → pending.";
pub const DRAFT: &str = "Draft kept as an encrypted copy. Choose Recover and open a pending file.";
pub const FIELDS: [&str; 5] = ["Title", "UserName", "URL", "Password", "Notes"];

#[derive(Clone)]
pub enum Target {
    New(String),
    Existing(String),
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
}

#[cfg(windows)]
pub fn folder() -> Option<PathBuf> {
    std::env::var_os("LOCALAPPDATA")
        .map(PathBuf::from)
        .filter(|p| p.is_absolute())
        .map(|p| p.join("KeePassZero").join("Backups"))
}

fn pending_path(folder: &Path) -> Result<PathBuf> {
    let mut random = [0; 8];
    getrandom::fill(&mut random).map_err(|_| FAILED)?;
    let now = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_err(|_| FAILED)?
        .as_millis();
    Ok(folder.join(format!("pending-{now}-{:016x}.bak", u64::from_be_bytes(random))))
}

#[cfg(windows)]
fn replace(temp: &Path, destination: &Path) -> std::io::Result<()> {
    use std::os::windows::ffi::OsStrExt;
    use windows_sys::Win32::Storage::FileSystem::ReplaceFileW;
    let wide = |path: &Path| path.as_os_str().encode_wide().chain([0]).collect::<Vec<_>>();
    let from = wide(temp);
    let to = wide(destination);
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

pub type Outcome = std::result::Result<Saved, Failure>;

pub enum Failure {
    Retry(&'static str),
    Stored(&'static str),
    // Storage failed, but the verified KDBX can still be exported after locking.
    InMemory(Vec<u8>),
}

impl From<&'static str> for Failure {
    fn from(reason: &'static str) -> Self {
        Self::Retry(reason)
    }
}
impl std::fmt::Display for Failure {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(match self {
            Self::Retry(message) | Self::Stored(message) => message,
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

fn stage(folder: &Path, bytes: &[u8], vault: &Vault) -> Result<PathBuf> {
    fs::create_dir_all(folder).map_err(|_| FAILED)?;
    let pending = pending_path(folder)?;
    kpz_store::save_new(&pending, bytes, |data| {
        vault.verify_saved(data.to_vec(), None).is_ok()
    })
    .map_err(|_| FAILED)?;
    Ok(pending)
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
        if self.changes.is_empty() {
            return Err("No changes to save.".into());
        }
        let selected = match self.target {
            Target::New(group_id) => vault
                .apply(Command::AddEntry { group_id }, now)
                .map_err(|_| FAILED)?
                .created_id
                .ok_or(FAILED)?,
            Target::Existing(id) => id,
        };
        vault
            .apply(
                Command::EditEntry {
                    entry_id: selected.clone(),
                    changes: self.changes,
                },
                now,
            )
            .map_err(|_| "Cannot apply these changes.")?;
        let bytes = vault
            .save(
                SaveOptions {
                    allow_upgrade: self.upgrade,
                    ..Default::default()
                },
                None,
            )
            .map_err(|_| "Cannot encrypt these changes. Check the file format.")?;
        if bytes.len() as u64 > DB_LIMIT {
            return Err("The edited database exceeds 512 MiB.".into());
        }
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
        // Serialize cooperating Windows instances. Stale lock files are harmless:
        // the lock is held by the handle, never by the existence of the file.
        let guard = OpenOptions::new()
            .create(true)
            .truncate(false)
            .write(true)
            .open(self.folder.join("writer.lock"))
            .map_err(|_| Failure::Stored(KEPT))?;
        guard.try_lock().map_err(|_| Failure::Stored(KEPT))?;
        if fs::metadata(&self.path).is_ok_and(|m| m.permissions().readonly()) {
            return Err(Failure::Stored(KEPT));
        }
        let policy = Backups {
            dir: self.folder,
            keep: 10,
        };
        let identity = kpz_store::replace_verified(
            &self.path,
            &bytes,
            &self.expected,
            &policy,
            |data| vault.verify_saved(data.to_vec(), None).is_ok(),
            replace,
        )
        .map_err(|err| {
            if matches!(err, StoreError::Changed) {
                Failure::Stored(CONFLICT)
            } else {
                Failure::Stored(KEPT)
            }
        })?;
        // Never retire the recovery file if an uncoordinated writer won the swap.
        let current = kpz_store::load_bounded(&self.path, DB_LIMIT).map_err(|_| Failure::Stored(KEPT))?;
        if current.identity.sha256 != identity.sha256 {
            return Err(Failure::Stored(CONFLICT));
        }
        let _ = fs::remove_file(pending);
        Ok(Saved {
            opened: Opened {
                vault,
                identity: current.identity,
            },
            selected,
        })
    }
}

/// The user has authenticated this exact ciphertext by unlocking it. Preserve
/// its format and key, and refuse any change between unlock and export.
pub fn recover(source: &Path, expected: &FileIdentity, destination: &Path) -> Result<()> {
    let file = kpz_store::load_bounded(source, DB_LIMIT).map_err(|_| FAILED)?;
    if file.identity != *expected {
        return Err("The backup changed. Open it again.");
    }
    export_encrypted(&file.bytes, destination)
}

pub fn export_encrypted(bytes: &[u8], destination: &Path) -> Result<()> {
    kpz_store::save_new(destination, bytes, |readback| readback == bytes)
        .map_err(|_| "Choose a new file in a writable folder. Existing files are never replaced.")?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use kpz_ffi::{Credentials, SecretBytes, SecretString};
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
        assert!(d.copies("pending-").is_empty());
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
        assert_eq!(d.copies("pending-").len(), 1);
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
        assert!(open(&path, false).is_err());
        let after = open(&path, true)?.vault.info()?;
        assert!(
            after.attachment_count == before.attachment_count && after.entry_count == before.entry_count + 1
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
        assert!(matches!(refused, Err(Failure::Stored(KEPT))));
        let handle = OpenOptions::new().read(true).share_mode(1).open(&path)?;
        let blocked = d.write(&source)?.commit(source.vault.edit_snapshot()?);
        drop(handle);
        assert!(matches!(blocked, Err(Failure::Stored(KEPT))));
        assert!(open(&path, false)?.identity.sha256 == source.identity.sha256);
        assert_eq!(d.copies("pending-").len(), 2);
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
    fn independent_sessions_never_overwrite_another_save() -> Test {
        let d = Scratch::new()?;
        let path = d.0.join("test.kdbx");
        fs::copy(fixture(FAST), &path)?;
        let first = open(&path, false)?;
        let second = open(&path, false)?;
        let first_saved = d.write(&first)?.commit(first.vault.edit_snapshot()?)?;
        let stale = d.write(&second)?.commit(second.vault.edit_snapshot()?);
        assert!(matches!(stale, Err(Failure::Stored(CONFLICT))));
        assert!(open(&path, false)?.identity.sha256 == first_saved.opened.identity.sha256);
        let pending = d.copies("pending-").pop().ok_or(FAILED)?;
        let alternate = open(&pending, false)?;
        assert!(alternate.vault.entry(first_saved.selected).is_err());
        assert_eq!(
            alternate.vault.info()?.entry_count,
            first_saved.opened.vault.info()?.entry_count
        );
        Ok(())
    }
}
