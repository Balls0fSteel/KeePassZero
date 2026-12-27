//! What the list of databases to reopen needs to stay right: only one process of the user
//! keeps it, and windows closed in one go stay in it together.
use std::cell::{Cell, RefCell};
use std::fs::{File, TryLockError};
use std::os::unix::fs::{DirBuilderExt, OpenOptionsExt};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

/// Windows closed no further apart than this were closed as one session.
const TOGETHER: Duration = Duration::from_secs(10);

thread_local! {
    static OTHER: Cell<bool> = const { Cell::new(false) };
    static CLOSED: RefCell<Closed> = RefCell::new(Closed::default());
}

/// The windows closed last.
#[derive(Default)]
struct Closed {
    paths: Vec<PathBuf>,
    last: Option<Instant>,
    /// Quit closes every window, however long one takes.
    quitting: bool,
}

impl Closed {
    fn add(&mut self, path: Option<PathBuf>, now: Instant) {
        if !self.quitting && self.last.is_some_and(|last| now.duration_since(last) > TOGETHER) {
            self.paths.clear();
        }
        self.last = Some(now);
        if let Some(path) = path
            && !self.paths.contains(&path)
        {
            self.paths.push(path);
        }
    }

    fn quit(&mut self, open: impl IntoIterator<Item = PathBuf>, now: Instant) {
        for path in open {
            self.add(Some(path), now);
        }
        self.last = Some(now);
        self.quitting = true;
    }
}

/// A window closes, with `path` if it shows a database. The databases of this session.
pub(super) fn closing(path: Option<PathBuf>, now: Instant) -> Vec<PathBuf> {
    CLOSED.with_borrow_mut(|closed| {
        closed.add(path, now);
        closed.paths.clone()
    })
}

/// All windows are about to close, with these databases.
pub(super) fn quitting(open: impl IntoIterator<Item = PathBuf>) {
    CLOSED.with_borrow_mut(|closed| closed.quit(open, Instant::now()));
}

/// Whether another process holds the lock, and with it the list of databases to reopen.
pub(super) fn other() -> bool {
    OTHER.get()
}

/// The lock file of the user: in the runtime folder, else in the state folder. It stays empty.
pub(super) fn lock_file(runtime: Option<PathBuf>, state: Option<&Path>) -> Option<PathBuf> {
    match runtime.filter(|p| p.is_absolute()) {
        Some(folder) => Some(folder.join("keepasszero.lock")),
        None => Some(state?.join("instance.lock")),
    }
}

/// Take the lock, to be held as long as the process lives. The system drops it with the
/// process, so a file left after a crash does not matter.
pub(super) fn claim(file: &Path) -> Option<File> {
    if let Some(folder) = file.parent() {
        let _ = std::fs::DirBuilder::new()
            .recursive(true)
            .mode(0o700)
            .create(folder);
    }
    let lock = std::fs::OpenOptions::new()
        .append(true)
        .create(true)
        .mode(0o600)
        .open(file);
    // Where there can be no lock, the app does what it did without one.
    let lock = lock.ok()?;
    match lock.try_lock() {
        Ok(()) => {
            OTHER.set(false);
            Some(lock)
        }
        Err(TryLockError::WouldBlock) => {
            OTHER.set(true);
            None
        }
        Err(TryLockError::Error(_)) => None,
    }
}

/// Forget what other tests closed or locked.
#[cfg(test)]
pub(super) fn reset() {
    CLOSED.take();
    OTHER.set(false);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn windows_closed_together_stay_together() {
        let start = Instant::now();
        let at = |seconds| start + Duration::from_secs(seconds);
        let path = |name: &str| Some(PathBuf::from(name));
        let mut closed = Closed::default();
        closed.add(path("/a"), at(0));
        closed.add(None, at(8));
        closed.add(path("/b"), at(16));
        closed.add(path("/a"), at(26));
        assert!(closed.paths == [PathBuf::from("/a"), PathBuf::from("/b")]);
        // Working on after closing one drops it.
        closed.add(path("/c"), at(37));
        assert!(closed.paths == [PathBuf::from("/c")]);
        // Quit keeps all, however long the closing takes.
        closed.quit(["/d".into(), "/e".into()], at(100));
        closed.add(path("/d"), at(100));
        closed.add(path("/e"), at(200));
        assert!(closed.paths == [PathBuf::from("/d"), PathBuf::from("/e")]);
    }

    #[test]
    fn one_process_has_the_lock() -> Result<(), Box<dyn std::error::Error>> {
        let folder = std::env::temp_dir().join(format!("kpz-lock-{}", std::process::id()));
        let file = lock_file(None, Some(&folder)).ok_or("no file")?;
        assert!(file == folder.join("instance.lock"));
        assert!(lock_file(Some("relative".into()), Some(&folder)) == Some(file.clone()));
        assert!(lock_file(Some("/run/x".into()), None) == Some("/run/x/keepasszero.lock".into()));
        let first = claim(&file);
        assert!(first.is_some() && !other());
        // As a second process would: its own open file.
        assert!(claim(&file).is_none() && other());
        drop(first);
        // The file that stays behind does not matter. A program that another test starts right
        // now has the open file for a moment, and with it the lock.
        let since = Instant::now();
        let mut again = claim(&file);
        while again.is_none() && since.elapsed() < Duration::from_secs(5) {
            std::thread::sleep(Duration::from_millis(5));
            again = claim(&file);
        }
        assert!(file.is_file() && again.is_some() && !other());
        assert!(std::fs::read(&file)?.is_empty());
        std::fs::remove_dir_all(&folder)?;
        Ok(())
    }
}
