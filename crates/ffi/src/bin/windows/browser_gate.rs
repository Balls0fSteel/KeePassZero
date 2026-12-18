//! The portable rules of browser support on Windows (no Win32 here, so they are tested on
//! any host): the per-database [`Gate`], the choice of which window answers a new browser
//! connection ([`pick`]) and the live dirty check ([`dirty`]).
//!
//! - **The gate** is what keeps a browser edit from landing after the final save of a
//!   window's database. Every browser request enters the gate of the vault it is bound to.
//!   The window pauses the gate before it snapshots the vault for a save and retires it when
//!   the vault is replaced, locked or closed; a paused or retired gate refuses new requests
//!   (the browser sees "Database not opened"), refuses waiting questions, and
//!   [`Gate::wait_quiet`] tells when the requests already inside have left, so the snapshot
//!   holds every browser edit and nothing can change the vault behind it.
//! - **Which window answers:** the unlocked window that was in front last ([`pick`]).
//! - **Dirty** is read live from the vault's revision, never from a flag ([`dirty`]).
#![cfg_attr(not(windows), allow(dead_code))] // only the Windows build uses it outside tests
use std::sync::Arc;
use std::sync::atomic::{AtomicU8, AtomicU64, AtomicUsize, Ordering};
use std::time::{Duration, Instant};

const OPEN: u8 = 0;
const PAUSED: u8 = 1;
const RETIRED: u8 = 2;

/// The plain reply for a request the gate refused: the protocol's "Database not opened".
pub const NOT_OPENED: &[u8] = br#"{"action":"","error":"Database not opened","errorCode":1}"#;

/// Admission of browser requests to one database (one unlocked session of one window).
pub struct Gate {
    owner: u64,
    state: AtomicU8,
    inflight: AtomicUsize,
}

/// A request inside the gate. Dropping it leaves.
pub struct Entry<'a>(&'a Gate);

impl Drop for Entry<'_> {
    fn drop(&mut self) {
        self.0.inflight.fetch_sub(1, Ordering::SeqCst);
    }
}

impl Gate {
    /// An open gate for the window `owner`.
    pub fn new(owner: u64) -> Arc<Gate> {
        Arc::new(Gate {
            owner,
            state: AtomicU8::new(OPEN),
            inflight: AtomicUsize::new(0),
        })
    }

    /// The window this gate belongs to.
    pub fn owner(&self) -> u64 {
        self.owner
    }

    pub fn is_open(&self) -> bool {
        self.state.load(Ordering::SeqCst) == OPEN
    }

    /// Refuse new requests until [`resume`](Gate::resume). Does not wait; see
    /// [`wait_quiet`](Gate::wait_quiet).
    pub fn pause(&self) {
        let _ = self
            .state
            .compare_exchange(OPEN, PAUSED, Ordering::SeqCst, Ordering::SeqCst);
    }

    /// Admit requests again after a pause that did not end with a new vault. A retired gate
    /// stays closed for good.
    pub fn resume(&self) {
        let _ = self
            .state
            .compare_exchange(PAUSED, OPEN, Ordering::SeqCst, Ordering::SeqCst);
    }

    /// Close for good (the vault was replaced, locked or its window is closing).
    pub fn retire(&self) {
        self.state.store(RETIRED, Ordering::SeqCst);
    }

    pub fn is_retired(&self) -> bool {
        self.state.load(Ordering::SeqCst) == RETIRED
    }

    /// Enter with a request; `None` when the gate is not open. The count goes up before the
    /// state is read, so a pause followed by [`wait_quiet`](Gate::wait_quiet) never misses a
    /// request that saw the gate open.
    pub fn enter(&self) -> Option<Entry<'_>> {
        self.inflight.fetch_add(1, Ordering::SeqCst);
        if self.state.load(Ordering::SeqCst) == OPEN {
            Some(Entry(self))
        } else {
            self.inflight.fetch_sub(1, Ordering::SeqCst);
            None
        }
    }

    /// Requests inside the gate now.
    pub fn inside(&self) -> usize {
        self.inflight.load(Ordering::SeqCst)
    }

    /// Wait until no request is inside, at most `limit`. `true` when quiet.
    pub fn wait_quiet(&self, limit: Duration) -> bool {
        let start = Instant::now();
        while self.inside() > 0 {
            if start.elapsed() >= limit {
                return false;
            }
            std::thread::sleep(Duration::from_millis(5));
        }
        true
    }
}

/// A window as the provider sees it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Candidate {
    pub owner: u64,
    /// Holds an unlocked database whose gate is open.
    pub answers: bool,
    /// Higher is more recent: when the window was last in front or used.
    pub stamp: u64,
}

/// The rule for which database answers a new browser connection: among the windows that
/// hold an unlocked database with an open gate, the one used last. A locked window (or
/// one whose gate is closed because it is saving, locking or closing) never answers; with
/// none left the connection is closed.
pub fn pick(windows: &[Candidate]) -> Option<u64> {
    windows
        .iter()
        .filter(|w| w.answers)
        .max_by_key(|w| (w.stamp, std::cmp::Reverse(w.owner)))
        .map(|w| w.owner)
}

static STAMP: AtomicU64 = AtomicU64::new(1);

/// A new, larger recency stamp.
pub fn next_stamp() -> u64 {
    STAMP.fetch_add(1, Ordering::SeqCst)
}

/// Whether a vault holds changes that a save has not covered: its live `revision` differs
/// from `covered`, the revision the last save snapshot (or the opened file) had. No vault
/// (`None`) is never dirty; a vault without a covered revision always is.
pub fn dirty(revision: Option<u64>, covered: Option<u64>) -> bool {
    match (revision, covered) {
        (None, _) => false,
        (Some(r), Some(c)) => r != c,
        (Some(_), None) => true,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn c(owner: u64, answers: bool, stamp: u64) -> Candidate {
        Candidate {
            owner,
            answers,
            stamp,
        }
    }

    #[test]
    fn the_frontmost_unlocked_window_answers() {
        let windows = [c(1, true, 5), c(2, true, 9), c(3, true, 7)];
        assert_eq!(pick(&windows), Some(2));
    }

    #[test]
    fn a_locked_window_never_answers_however_recent() {
        let windows = [c(1, true, 5), c(2, false, 99)];
        assert_eq!(pick(&windows), Some(1));
        assert_eq!(pick(&[c(1, false, 5), c(2, false, 6)]), None);
        assert_eq!(pick(&[]), None);
    }

    #[test]
    fn stamps_grow() {
        let a = next_stamp();
        let b = next_stamp();
        assert!(b > a);
    }

    #[test]
    fn requests_are_refused_once_the_gate_closes_and_inside_ones_are_waited_for() {
        let gate = Gate::new(7);
        assert_eq!(gate.owner(), 7);
        let inside = gate.enter();
        assert!(inside.is_some() && gate.inside() == 1);
        gate.pause();
        assert!(gate.enter().is_none(), "no new request after the pause");
        assert_eq!(gate.inside(), 1, "a refused request leaves no trace");
        assert!(!gate.wait_quiet(Duration::from_millis(30)), "one is still inside");
        drop(inside);
        assert!(gate.wait_quiet(Duration::from_millis(30)));
        gate.resume();
        assert!(gate.is_open() && gate.enter().is_some());
        gate.retire();
        gate.resume();
        assert!(gate.is_retired() && !gate.is_open(), "a retired gate stays shut");
        assert!(gate.enter().is_none());
    }

    #[test]
    fn a_waiter_sees_a_request_that_left_from_another_thread() {
        let gate = Gate::new(1);
        let g = gate.clone();
        let entry_gate = gate.clone();
        let t = std::thread::spawn(move || {
            let e = g.enter();
            std::thread::sleep(Duration::from_millis(40));
            drop(e);
        });
        while entry_gate.inside() == 0 {
            std::thread::yield_now();
        }
        gate.pause();
        assert!(gate.wait_quiet(Duration::from_secs(5)));
        assert!(t.join().is_ok());
    }

    #[test]
    fn dirty_is_the_revision_against_what_a_save_covered() {
        assert!(!dirty(Some(3), Some(3)));
        assert!(dirty(Some(4), Some(3)), "a browser edit moved the revision");
        assert!(dirty(Some(0), Some(3)), "any difference counts");
        assert!(dirty(Some(1), None));
        assert!(!dirty(None, Some(3)), "a locked vault holds nothing");
    }
}
