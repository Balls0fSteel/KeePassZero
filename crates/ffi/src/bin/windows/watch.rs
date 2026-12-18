//! One watch per authenticated revision. Only paths and file identities
//! enter the polling thread. Dropping the watch cancels it and discards late signals.
use super::{saving::Revision, session::DB_LIMIT, sync};
use kpz_store::FileIdentity;
use std::{path::Path, sync::mpsc, time::Duration};

pub struct Watch {
    pub revision: Revision,
    signal: mpsc::Receiver<()>,
    _cancel: mpsc::Sender<()>,
}

impl Watch {
    pub fn start(revision: Revision, expected: FileIdentity, copies: sync::Copies) -> std::io::Result<Self> {
        let path = revision.path.clone();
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
                let current = sync::scan(&path, cache);
                let stable = changed.as_ref() == Some(&current);
                changed = (current != copies).then_some(current);
                if primary || stable {
                    let _ = tx.send(());
                    break;
                }
            }
        })?;
        Ok(Self {
            revision,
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
            && std::fs::metadata(path).is_ok_and(|m| {
                m.is_file() && m.len() == self.baseline.len && m.modified().ok() == self.baseline.modified
            })
        {
            return false;
        }
        self.ticks = 0;
        let Ok(file) = kpz_store::load_bounded(path, DB_LIMIT) else {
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
mod tests {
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
