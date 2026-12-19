//! Reconcile only after authentication. Checkpoints are exact KDBX ciphertext.
//! A filename is a discovery hint, never permission to bypass vault checks.
use super::session::{DB_LIMIT, check_cost};
use kpz_ffi::Vault;
use kpz_store::{FileIdentity, Loaded};
use std::fs;
use std::path::{Path, PathBuf};

const MAX_COPIES: usize = 8;

#[derive(Default, PartialEq, Eq, Clone)]
pub struct Copies {
    files: Vec<(PathBuf, FileIdentity)>,
    incomplete: bool,
}

fn candidate(stem: &str, path: &Path) -> bool {
    if !path.extension().is_some_and(|s| s.eq_ignore_ascii_case("kdbx")) {
        return false;
    }
    let Some(name) = path.file_stem().and_then(|s| s.to_str()) else {
        return false;
    };
    let name = name.to_lowercase();
    let Some(tail) = name.strip_prefix(stem) else {
        return false;
    };
    if tail.starts_with(" (") && tail.ends_with(')') {
        return tail.contains("conflicted copy")
            || tail.contains("conflict copy")
            || tail.contains("conflicting copy")
            || tail == " (conflict)";
    }
    let Some(device) = tail.trim_start().strip_prefix('-') else {
        return false;
    };
    let device = device.trim();
    if device.starts_with("conflicted copy") || device.starts_with("conflict-") {
        return true;
    }
    ["desktop", "laptop", "pc"].iter().any(|prefix| {
        device.strip_prefix(prefix).is_some_and(|suffix| {
            if let Some(id) = suffix.strip_prefix('-') {
                !id.is_empty() && id.len() <= 32 && id.bytes().all(|c| c.is_ascii_alphanumeric() || c == b'-')
            } else {
                suffix.len() <= 8 && suffix.bytes().all(|c| c.is_ascii_digit())
            }
        })
    })
}

pub fn scan(path: &Path, cached: Option<&Copies>) -> Copies {
    let mut result = Copies::default();
    let Some(stem) = path.file_stem().and_then(|s| s.to_str()).map(str::to_lowercase) else {
        return result;
    };
    let Some(entries) = path.parent().and_then(|d| fs::read_dir(d).ok()) else {
        result.incomplete = true;
        return result;
    };
    let mut paths = Vec::new();
    for entry in entries.flatten() {
        let p = entry.path();
        if candidate(&stem, &p) && entry.file_type().is_ok_and(|t| t.is_file()) {
            if paths.len() == MAX_COPIES {
                result.incomplete = true;
                break;
            }
            paths.push(p);
        }
    }
    paths.sort();
    let mut remaining = DB_LIMIT;
    for p in paths {
        if let Some((_, id)) = cached.and_then(|c| c.files.iter().find(|(file, _)| file == &p))
            && id.len <= remaining
            && fs::metadata(&p).is_ok_and(|m| m.len() == id.len && m.modified().ok() == id.modified)
        {
            remaining -= id.len;
            result.files.push((p, id.clone()));
            continue;
        }
        match kpz_store::load_bounded(&p, remaining) {
            Ok(f) => {
                remaining -= f.identity.len;
                result.files.push((p, f.identity));
            }
            Err(_) => result.incomplete = true,
        }
    }
    result
}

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

#[derive(Default)]
pub struct Report {
    pub copies: Copies,
    pub imported: usize,
    pub restored: bool,
    pub skipped: bool,
    pub checkpoint_failed: bool,
}

impl Report {
    pub fn changed(&self) -> bool {
        self.restored || self.imported > 0
    }

    pub fn message(&self) -> Option<&'static str> {
        if self.checkpoint_failed {
            Some("Local checkpoint unavailable. Check Recover before closing.")
        } else if self.skipped {
            Some("Some copies could not be merged. Originals kept. Review with Merge copy…")
        } else if self.imported > 0 {
            Some("Merged conflict copies. Originals kept for review.")
        } else if self.restored {
            Some("Merged changes from the previous session and verified the save.")
        } else {
            None
        }
    }
}

fn merge(
    vault: &Vault,
    file: &Path,
    expected: Option<&FileIdentity>,
    disk: &FileIdentity,
    now: i64,
) -> Result<bool, ()> {
    if !file
        .extension()
        .is_some_and(|ext| ext.eq_ignore_ascii_case("bak") || ext.eq_ignore_ascii_case("kdbx"))
        || !fs::symlink_metadata(file).is_ok_and(|m| m.is_file())
    {
        return Err(());
    }
    let data = kpz_store::load_bounded(file, DB_LIMIT).map_err(|_| ())?;
    if expected.is_some_and(|id| id != &data.identity) {
        return Err(());
    }
    if data.identity.sha256 == disk.sha256 {
        return Ok(false);
    }
    check_cost(&data.bytes).map_err(|_| ())?;
    if kpz_kdbx::read_header(&data.bytes).map_err(|_| ())?.version.major != 4 {
        return Err(());
    }
    vault
        .reconcile_file(data.bytes, now)
        .map(|r| r.changed)
        .map_err(|_| ())
}

pub fn collect(
    vault: &Vault,
    path: &Path,
    disk: &FileIdentity,
    previous: Option<&Path>,
    manual: Option<&Path>,
    now: i64,
) -> Report {
    let mut report = Report::default();
    if let Some(file) = previous
        && file.try_exists().unwrap_or(true)
    {
        match merge(vault, file, None, disk, now) {
            Ok(changed) => report.restored = changed,
            Err(()) => report.checkpoint_failed = true,
        }
    }
    report.copies = scan(path, None);
    report.skipped = report.copies.incomplete;
    for (p, id) in &report.copies.files {
        match merge(vault, p, Some(id), disk, now) {
            Ok(true) => report.imported += 1,
            Ok(false) => {}
            Err(()) => report.skipped = true,
        }
    }
    if let Some(p) = manual
        && !report.copies.files.iter().any(|(f, _)| f == p)
    {
        match merge(vault, p, None, disk, now) {
            Ok(true) => report.imported += 1,
            Ok(false) => {}
            Err(()) => report.skipped = true,
        }
    }
    report
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn restrict_automatic_matching_to_conflict_and_device_patterns() {
        for name in [
            "TEST-DESKTOP-123.kdbx",
            "test-PC2.kdbx",
            "test - Laptop-AB.KDBX",
            "test (Device's conflicted copy 2026).kdbx",
            "test-conflict-1.kdbx",
        ] {
            assert!(candidate("test", Path::new(name)));
        }
        for name in [
            "testing-PC2.kdbx",
            "test.kdbx",
            "test-old.kdbx",
            "test-PCbackup.kdbx",
            "test (1).kdbx",
            "test-DESKTOP-123.bak",
            "test-LAPTOP-1.kdbx.tmp",
        ] {
            assert!(!candidate("test", Path::new(name)));
        }
    }
}
