//! Reconcile only after authentication. Checkpoints are exact KDBX ciphertext.
//! A filename is a discovery hint, never permission to bypass vault checks.
use super::DB_LIMIT;
use crate::Vault;
use kpz_store::FileIdentity;
use std::path::{Path, PathBuf};
use std::{fs, sync::mpsc, time::Duration};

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
    for entry in entries {
        let Ok(entry) = entry else {
            result.incomplete = true;
            continue;
        };
        let p = entry.path();
        if candidate(&stem, &p) {
            if !entry.file_type().is_ok_and(|t| t.is_file()) {
                result.incomplete = true;
                continue;
            }
            if paths.len() == MAX_COPIES {
                // No arbitrary subset when directory enumeration order changes.
                result.incomplete = true;
                return result;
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

#[derive(Default)]
pub struct Report {
    pub copies: Copies,
    pub imported: usize,
    pub restored: bool,
    pub skipped: bool,
    pub checkpoint_failed: bool,
    /// A deletion left what had changed in the file.
    pub spared: bool,
}

impl Report {
    pub fn changed(&self) -> bool {
        self.restored || self.imported > 0
    }

    pub fn message(&self) -> Option<&'static str> {
        if self.checkpoint_failed {
            Some(
                "The last local copy could not be read, perhaps because of a new master key. Look at it in Recover.",
            )
        } else if self.skipped {
            Some("Some copies could not be merged. Originals kept. Review with Merge a copy…")
        } else if self.spared {
            Some(super::redo::SPARED)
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
    apply: &mut impl FnMut(Vec<u8>) -> Result<bool, ()>,
    file: &Path,
    expected: Option<&FileIdentity>,
    disk: &FileIdentity,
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
    super::cost::check(&data.bytes).map_err(|_| ())?;
    if kpz_kdbx::read_header(&data.bytes).map_err(|_| ())?.version.major != 4 {
        return Err(());
    }
    apply(data.bytes)
}

pub fn collect(
    vault: &Vault,
    path: &Path,
    disk: &FileIdentity,
    previous: Option<&Path>,
    manual: Option<&Path>,
    now: i64,
) -> Report {
    collect_with(path, disk, previous, manual, |bytes| {
        vault
            .reconcile_file(bytes, now)
            .map(|r| r.changed)
            .map_err(|_| ())
    })
}

/// The command-line editor owns a core vault directly. Apply the same
/// discovery, size, version and KDF checks before either client merges.
pub fn collect_with(
    path: &Path,
    disk: &FileIdentity,
    previous: Option<&Path>,
    manual: Option<&Path>,
    mut apply: impl FnMut(Vec<u8>) -> Result<bool, ()>,
) -> Report {
    let mut report = Report::default();
    if let Some(file) = previous
        && !matches!(fs::symlink_metadata(file),Err(e) if e.kind()==std::io::ErrorKind::NotFound)
    {
        match merge(&mut apply, file, None, disk) {
            Ok(changed) => report.restored = changed,
            Err(()) => report.checkpoint_failed = true,
        }
    }
    report.copies = scan(path, None);
    report.skipped = report.copies.incomplete;
    for (p, id) in &report.copies.files {
        match merge(&mut apply, p, Some(id), disk) {
            Ok(true) => report.imported += 1,
            Ok(false) => {}
            Err(()) => report.skipped = true,
        }
    }
    if let Some(p) = manual
        && !report.copies.files.iter().any(|(f, _)| f == p)
    {
        match merge(&mut apply, p, None, disk) {
            Ok(true) => report.imported += 1,
            Ok(false) => {}
            Err(()) => report.skipped = true,
        }
    }
    report
}

/// One watch per authenticated revision. Only paths and file identities
/// enter the polling thread. Dropping the watch cancels it and discards late signals.
pub struct Watch {
    signal: mpsc::Receiver<()>,
    _cancel: mpsc::Sender<()>,
}

impl Watch {
    pub fn start(path: PathBuf, expected: FileIdentity, copies: Copies) -> std::io::Result<Self> {
        let (tx, signal) = mpsc::channel();
        let (cancel, stop) = mpsc::channel();
        std::thread::Builder::new().spawn(move || {
            let mut probe = Probe::new(expected);
            let mut changed = None;
            let mut ticks = 0u8;
            while let Err(mpsc::RecvTimeoutError::Timeout) = stop.recv_timeout(Duration::from_secs(2)) {
                let primary = probe.changed(&path);
                ticks = (ticks + 1) % 15;
                let cache = (ticks != 0 && changed.is_none()).then_some(&copies);
                let current = scan(&path, cache);
                let stable = changed.as_ref() == Some(&current);
                changed = (current != copies).then_some(current);
                if primary || stable {
                    let _ = tx.send(());
                    break;
                }
            }
        })?;
        Ok(Self {
            signal,
            _cancel: cancel,
        })
    }

    pub fn ready(&self) -> bool {
        !matches!(self.signal.try_recv(), Err(mpsc::TryRecvError::Empty))
    }
}

struct Probe {
    baseline: FileIdentity,
    ticks: u8,
    candidate: Option<[u8; 32]>,
    failures: u8,
}

impl Probe {
    fn new(baseline: FileIdentity) -> Self {
        Self {
            baseline,
            ticks: 0,
            candidate: None,
            failures: 0,
        }
    }

    fn changed(&mut self, path: &Path) -> bool {
        self.ticks += 1;
        // A provider can preserve size and timestamp. Check content at
        // least every 30 seconds, and sooner on metadata changes.
        if self.ticks < 15
            && self.candidate.is_none()
            && self.failures == 0
            && std::fs::symlink_metadata(path).is_ok_and(|m| {
                m.is_file() && m.len() == self.baseline.len && m.modified().ok() == self.baseline.modified
            })
        {
            return false;
        }
        self.ticks = 0;
        let Ok(file) = std::fs::symlink_metadata(path).and_then(|meta| {
            if meta.is_file() {
                kpz_store::load_bounded(path, DB_LIMIT).map_err(|_| std::io::ErrorKind::InvalidData.into())
            } else {
                Err(std::io::ErrorKind::InvalidData.into())
            }
        }) else {
            // Allow temporary sharing violations and rename gaps. Persistent
            // failure triggers the worker to safeguard the last local copy.
            self.candidate = None;
            self.failures += 1;
            return self.failures >= 3;
        };
        self.failures = 0;
        if file.identity.sha256 == self.baseline.sha256 {
            self.baseline = file.identity;
            self.candidate = None;
            return false;
        }
        // Debounce partial downloads. The writer reads again under its guard.
        self.candidate.replace(file.identity.sha256) == Some(file.identity.sha256)
    }
}

#[cfg(test)]
mod probe_tests {
    use super::*;
    #[test]
    fn equal_metadata_replacements_rename_gaps_and_timestamp_echoes() -> Result<(), Box<dyn std::error::Error>>
    {
        let mut nonce = [0; 8];
        getrandom::fill(&mut nonce).map_err(|_| "randomness")?;
        let path = std::env::temp_dir().join(format!("kpz-probe-{:016x}", u64::from_be_bytes(nonce)));
        std::fs::File::create_new(&path)?;
        std::fs::write(&path, b"one")?;
        let id = kpz_store::identity(&path)?;
        let mut probe = Probe::new(id.clone());
        let time = id.modified.ok_or("no timestamp")?;
        std::fs::write(&path, b"two")?;
        std::fs::File::options()
            .write(true)
            .open(&path)?
            .set_modified(time)?;
        for _ in 0..15 {
            assert!(!probe.changed(&path));
        }
        assert!(probe.changed(&path));
        std::fs::write(&path, b"one")?;
        assert!(!probe.changed(&path));
        std::fs::remove_file(&path)?;
        assert!(!probe.changed(&path));
        std::fs::write(&path, b"partial")?;
        assert!(!probe.changed(&path));
        std::fs::write(&path, b"one")?;
        assert!(!probe.changed(&path));
        std::fs::remove_file(&path)?;
        assert!(!probe.changed(&path));
        assert!(!probe.changed(&path));
        assert!(probe.changed(&path));
        Ok(())
    }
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
