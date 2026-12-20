//! Windows checkpoint storage and retry policy.
use super::session::DB_LIMIT;
pub use kpz_ffi::desktop::sync::{Copies, Report, collect};
use kpz_store::{FileIdentity, Loaded};
use std::fs;
use std::path::{Path, PathBuf};

pub fn checkpoint(folder: &Path, path: &Path) -> std::io::Result<PathBuf> {
    Ok(folder.join(format!("checkpoint-{}.bak", kpz_store::path_digest(path)?)))
}

/// Run a store call; a plain I/O failure (a scanner holding the file for a moment) is tried a
/// few times more. Anything else (changed, verify, exists) is final. `true` on success.
fn stored<T>(mut op: impl FnMut() -> kpz_store::Result<T>) -> bool {
    for pause in super::retry::PAUSES_MS {
        match op() {
            Ok(_) => return true,
            Err(kpz_store::StoreError::Io { step, kind }) => {
                #[cfg(test)]
                super::retry::record("checkpoint", format!("pause={pause} step={step:?} kind={kind:?}"));
                #[cfg(not(test))]
                let _ = (step, kind);
                std::thread::sleep(std::time::Duration::from_millis(pause));
            }
            Err(_) => return false,
        }
    }
    op().is_ok()
}

// Caller holds writer.lock. Never follow a planted link or truncate the
// last good checkpoint in place.
pub fn remember(folder: &Path, path: &Path, current: &Loaded, backed_up: Option<&FileIdentity>) -> bool {
    let Ok(dest) = checkpoint(folder, path) else {
        return false;
    };
    let verify = |data: &[u8]| data == current.bytes;
    match fs::symlink_metadata(&dest) {
        Ok(meta) if meta.is_file() => {
            let Ok(old) = kpz_store::load_bounded(&dest, DB_LIMIT) else {
                return false;
            };
            // The ordinary save already backed up its prior primary. Keep
            // a separate generation if the checkpoint held something else.
            let preserve = !backed_up.is_some_and(|id| id.sha256 == old.identity.sha256);
            let history = preserve.then(|| kpz_store::Backups {
                dir: folder.into(),
                keep: 3,
            });
            old.identity.sha256 == current.identity.sha256
                || stored(|| {
                    kpz_store::save(
                        &dest,
                        &current.bytes,
                        Some(&old.identity),
                        history.as_ref(),
                        verify,
                    )
                })
        }
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
            stored(|| kpz_store::save_new(&dest, &current.bytes, verify))
        }
        _ => false,
    }
}
