//! Automatic reconciliation is tied to an authenticated reader. Only the
//! ciphertext checkpoint survives closing it. No credential cache or daemon.
use crate::hwkey;
use crate::reader::{Reader, check_cost};
use crate::saving::{self, Result, Source, now};
use kpz_ffi::{
    CancelToken, SecretBytes, Vault, YubiKeyOtp,
    desktop::{
        DB_LIMIT, stage,
        sync::{self, Copies, Watch},
    },
};
use kpz_store::{Backups, FileIdentity};
use std::fs;
use std::os::unix::fs::MetadataExt;
use std::path::{Path, PathBuf};
use std::sync::Arc;

pub const CHECKPOINT: &str = "checkpoint.bak";
const PAUSED: &str = "Automatic sync paused. Check local recovery storage and reopen.";
const FAILED: &str = "Cannot reconcile the current file. Check the original and Recover.";
const CHECK: &str = "Checkpoint could not be merged. Both files kept. Review Recover.";
const CANCELLED: &str = "Sync cancelled.";

/// The caller holds the per-path directory lock. Preserve the previous
/// ciphertext separately when the primary backup covers a different revision.
pub fn record(
    folder: &Path,
    bytes: &[u8],
    identity: &FileIdentity,
    backed_up: Option<&FileIdentity>,
) -> Result<()> {
    let path = folder.join(CHECKPOINT);
    let verify = |b: &[u8]| b == bytes;
    match fs::symlink_metadata(&path) {
        Ok(meta) if meta.is_file() && meta.nlink() == 1 => {
            let old = kpz_store::load_bounded(&path, DB_LIMIT)
                .map_err(|_| PAUSED)?
                .identity;
            if old.sha256 == identity.sha256 {
                return Ok(());
            }
            let history = (!backed_up.is_some_and(|id| id.sha256 == old.sha256)).then(|| Backups {
                dir: folder.into(),
                keep: 3,
            });
            kpz_store::save(&path, bytes, Some(&old), history.as_ref(), verify)
        }
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => kpz_store::save_new(&path, bytes, verify),
        _ => return Err(PAUSED),
    }
    .map(|_| ())
    .map_err(|_| PAUSED)
}

impl Reader {
    pub fn open_live(
        path: &Path,
        key: Option<&Path>,
        password: SecretBytes,
        token: Arc<CancelToken>,
        root: &Path,
    ) -> Result<Self> {
        Self::open_live_keyed(path, key, password, None, token, root)
    }

    pub fn open_live_keyed(
        path: &Path,
        key: Option<&Path>,
        password: SecretBytes,
        device: Option<Arc<YubiKeyOtp>>,
        token: Arc<CancelToken>,
        root: &Path,
    ) -> Result<Self> {
        let mut reader = Self::open_keyed(path, key, password, device, token.clone())?;
        if saving::recovery_path(root, &reader.source.path)
            || !reader
                .source
                .path
                .extension()
                .is_some_and(|e| e.eq_ignore_ascii_case("kdbx"))
            || reader.vault.info().map_err(|_| FAILED)?.needs_upgrade
        {
            return Ok(reader);
        }
        let job = Refresh::new(&reader, root)?;
        match job.run(Some(&token)) {
            Err(message @ (PAUSED | CHECK)) => {
                reader.notice = Some(message);
                Ok(reader)
            }
            result => result,
        }
    }

    pub(crate) fn monitor(&mut self, copies: Copies) {
        if !self
            .source
            .path
            .extension()
            .is_some_and(|ext| ext.eq_ignore_ascii_case("kdbx"))
        {
            return;
        }
        self.watch = Watch::start(self.source.path.clone(), self.source.identity.clone(), copies).ok();
        if self.watch.is_none() {
            self.notice = Some(PAUSED);
        }
    }

    /// Take a private snapshot only when the UI is ready to act on a stable change.
    pub fn refresh(&self, root: &Path) -> Result<Option<Refresh>> {
        if self.watch.as_ref().is_some_and(Watch::ready) {
            return Refresh::new(self, root).map(Some);
        }
        Ok(None)
    }
}

pub struct Refresh {
    source: Source,
    vault: Arc<Vault>,
    root: PathBuf,
}

impl Refresh {
    pub(crate) fn new(reader: &Reader, root: &Path) -> Result<Self> {
        Ok(Self {
            source: reader.source.clone(),
            vault: reader.vault.edit_snapshot().map_err(|_| FAILED)?,
            root: root.into(),
        })
    }

    /// Re-read under the writer lock. The watcher only signals a change. It
    /// never decides which bytes to write or holds the unlocked database.
    pub fn run(self, cancel: Option<&CancelToken>) -> Result<Reader> {
        let Self { source, vault, root } = self;
        let path = &source.path;
        let check = || {
            if cancel.is_some_and(CancelToken::is_cancelled) {
                Err(CANCELLED)
            } else {
                Ok(())
            }
        };
        check()?;
        let folder = saving::prepare_folder(&root, &source.digest).map_err(|_| PAUSED)?;
        // Briefly overlap a competing writer without abandoning the watcher.
        let mut guard = saving::writer(&folder);
        for delay in [50, 100, 200, 400] {
            if guard.is_ok() {
                break;
            }
            check()?;
            std::thread::sleep(std::time::Duration::from_millis(delay));
            guard = saving::writer(&folder);
        }
        let _guard = guard.map_err(|_| PAUSED)?;
        if !fs::symlink_metadata(path).is_ok_and(|m| m.is_file())
            || source.requested.canonicalize().as_ref().ok() != Some(path)
            || kpz_store::path_digest(path).ok().as_ref() != Some(&source.digest)
        {
            return Err(FAILED);
        }
        let now = now()?;
        let mut disk = kpz_store::load_bounded(path, DB_LIMIT).map_err(|_| FAILED)?;
        let changed = disk.identity.sha256 != source.identity.sha256;
        let (vault, missing) = if changed {
            check_cost(&disk.bytes).map_err(|_| FAILED)?;
            vault
                .merged_for_save(&disk.bytes, now)
                .map_err(|e| hwkey::describe(&e).unwrap_or(FAILED))?
        } else {
            (vault, false)
        };
        check()?;
        let previous = folder.join(CHECKPOINT);
        let report = sync::collect(&vault, path, &disk.identity, Some(&previous), None, now);
        if report.checkpoint_failed {
            return Err(CHECK);
        }
        check()?;
        let before = disk.identity.clone();
        let write = missing || report.changed();
        let mut pending = None;
        if write {
            let bytes = saving::encrypt(&vault, false)?;
            check()?;
            pending = Some(stage(&folder, &bytes, &vault)?);
            let written = source
                .replace(&folder, &vault, &bytes, &before)
                .map_err(|_| saving::KEPT)?;
            disk = kpz_store::load_bounded(path, DB_LIMIT).map_err(|_| saving::KEPT)?;
            if disk.identity.sha256 != written.sha256 || disk.bytes != bytes {
                return Err(saving::CONFLICT);
            }
        } else if kpz_store::load_bounded(path, DB_LIMIT)
            .map_err(|_| FAILED)?
            .identity
            != before
        {
            return Err(FAILED);
        }
        // When the provider replaced the primary, the old checkpoint may
        // be the only copy of a losing local value. Keep that generation.
        record(&folder, &disk.bytes, &disk.identity, write.then_some(&before)).map_err(|_| FAILED)?;
        let cleanup_failed = pending.is_some_and(|p| fs::remove_file(p).is_err());
        let mut reader = Reader::from_vault(
            vault,
            Source {
                identity: disk.identity,
                ..source
            },
        )?;
        reader.notice = if cleanup_failed {
            Some("Saved. Extra pending copy retained in Recover.")
        } else if report.skipped {
            Some("Some conflict copies could not be merged. Review the originals.")
        } else if report.imported > 0 {
            Some("Merged conflict copies. Originals kept for review.")
        } else if write {
            Some("Merged changes from disk and verified the save.")
        } else if changed {
            Some("Updated from disk without rewriting.")
        } else {
            None
        };
        reader.monitor(report.copies);
        Ok(reader)
    }
}
