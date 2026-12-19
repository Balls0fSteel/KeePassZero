//! A short retry for file operations that fail for a moment on Windows: another program
//! (a virus scanner, the search indexer, a sync client) holds the file open right after it was
//! written or replaced, and the operation fails with "access denied" or "sharing violation"
//! although nothing is wrong. A few tries, 20 ms to 1 s apart, ride that out; anything else, and
//! a failure that lasts, is returned as it is, so callers keep their "kept if it still fails"
//! behaviour. Nothing here logs a path or a name; tests may print the kind and attempt.
use std::io;
use std::time::Duration;

/// Pauses between the tries (eight tries, about 2.3 s in all). Five tries 20 to 160 ms apart were
/// measured to be too few on a busy machine: a virus scan of the file just written held it for
/// longer than that (`ReplaceFileW` kept failing with a sharing violation).
pub const PAUSES_MS: [u64; 7] = [20, 40, 80, 160, 320, 640, 1000];

/// `ERROR_ACCESS_DENIED`, `ERROR_SHARING_VIOLATION`, `ERROR_LOCK_VIOLATION` and
/// `ERROR_UNABLE_TO_REMOVE_REPLACED` (what `ReplaceFileW` says when the old file is held open).
#[cfg(windows)]
const TRANSIENT_OS: [i32; 4] = [5, 32, 33, 1175];

/// Whether an error may pass by itself.
pub fn transient(kind: io::ErrorKind, raw: Option<i32>) -> bool {
    #[cfg(windows)]
    if raw.is_some_and(|code| TRANSIENT_OS.contains(&code)) {
        return true;
    }
    #[cfg(not(windows))]
    let _ = raw;
    matches!(
        kind,
        io::ErrorKind::PermissionDenied | io::ErrorKind::ResourceBusy
    )
}

/// Run `op` up to eight times while it fails for a transient reason.
pub fn with<T>(label: &'static str, mut op: impl FnMut() -> io::Result<T>) -> io::Result<T> {
    let mut tries = 0;
    loop {
        match op() {
            Err(e) if tries < PAUSES_MS.len() && transient(e.kind(), e.raw_os_error()) => {
                note(label, tries, &e);
                if let Some(ms) = PAUSES_MS.get(tries) {
                    std::thread::sleep(Duration::from_millis(*ms));
                }
                tries += 1;
            }
            other => {
                if let Err(e) = &other {
                    note(label, tries, e);
                }
                return other;
            }
        }
    }
}

/// Like [`with`] for removing a file: a file that is already gone is a success.
pub fn remove_file(label: &'static str, path: &std::path::Path) -> io::Result<()> {
    match with(label, || std::fs::remove_file(path)) {
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(()),
        other => other,
    }
}

#[cfg(test)]
fn note(label: &'static str, tries: usize, e: &io::Error) {
    record(
        label,
        format!("try={tries} kind={:?} raw={:?}", e.kind(), e.raw_os_error()),
    );
}

/// Remember what was retried: for a failing assertion to show, and (when `KPZ_RETRY_LOG` names
/// a file) appended there, so repeated runs can be compared. Test builds only.
#[cfg(test)]
pub fn record(label: &'static str, detail: String) {
    use std::io::Write;
    let line = format!("{label} {detail}");
    if let Some(path) = std::env::var_os("KPZ_RETRY_LOG")
        && let Ok(mut file) = std::fs::OpenOptions::new().create(true).append(true).open(path)
    {
        let _ = writeln!(file, "{line}");
    }
    if let Ok(mut log) = LOG.lock() {
        log.push(line);
    }
}

#[cfg(not(test))]
fn note(_label: &'static str, _tries: usize, _e: &io::Error) {}

/// What went wrong and was retried (or not) in this process, for a failing assertion to show.
#[cfg(test)]
pub static LOG: std::sync::Mutex<Vec<String>> = std::sync::Mutex::new(Vec::new());

#[cfg(test)]
pub fn log() -> String {
    LOG.lock().map(|l| l.join("; ")).unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::Cell;

    #[test]
    fn a_transient_failure_is_retried_and_a_lasting_one_is_returned() {
        let calls = Cell::new(0);
        let r = with("test", || {
            calls.set(calls.get() + 1);
            if calls.get() < 3 {
                Err(io::Error::from(io::ErrorKind::PermissionDenied))
            } else {
                Ok(7)
            }
        });
        assert_eq!(r.ok(), Some(7));
        assert_eq!(calls.get(), 3);
        calls.set(0);
        let r: io::Result<()> = with("test", || {
            calls.set(calls.get() + 1);
            Err(io::Error::from(io::ErrorKind::PermissionDenied))
        });
        assert!(r.is_err());
        assert_eq!(
            calls.get(),
            PAUSES_MS.len() + 1,
            "all tries, then the error is returned"
        );
        calls.set(0);
        let r: io::Result<()> = with("test", || {
            calls.set(calls.get() + 1);
            Err(io::Error::from(io::ErrorKind::InvalidData))
        });
        assert!(r.is_err() && calls.get() == 1, "other errors are not retried");
    }

    #[test]
    fn a_file_that_is_already_gone_is_removed_successfully() {
        let path = std::env::temp_dir().join("kpz-retry-no-such-file");
        assert!(remove_file("test", &path).is_ok());
    }
}
