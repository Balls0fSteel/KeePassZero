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
use std::sync::atomic::{AtomicU64, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::{Duration, Instant};

const OPEN: usize = 0;
const PAUSED: usize = 1;
const RETIRED: usize = 2;
/// The low bits of [`Gate::word`] hold the state, the rest counts the requests inside.
const STATE: usize = 3;
const ONE: usize = 4;

/// The plain reply for a request the gate refused: the protocol's "Database not opened".
pub const NOT_OPENED: &[u8] = br#"{"action":"","error":"Database not opened","errorCode":1}"#;

/// Admission of browser requests to one database (one unlocked session of one window).
pub struct Gate {
    owner: u64,
    /// State and count in one word, so "nobody is inside, close now" is one step.
    word: AtomicUsize,
    /// When the last request left.
    left: Mutex<Option<Instant>>,
}

/// A request inside the gate. Dropping it leaves.
pub struct Entry<'a>(&'a Gate);

impl Drop for Entry<'_> {
    fn drop(&mut self) {
        *self.0.left.lock().unwrap_or_else(PoisonError::into_inner) = Some(Instant::now());
        self.0.word.fetch_sub(ONE, Ordering::SeqCst);
    }
}

impl Gate {
    /// An open gate for the window `owner`.
    pub fn new(owner: u64) -> Arc<Gate> {
        Arc::new(Gate {
            owner,
            word: AtomicUsize::new(OPEN),
            left: Mutex::new(None),
        })
    }

    /// The window this gate belongs to.
    pub fn owner(&self) -> u64 {
        self.owner
    }

    fn state(&self) -> usize {
        self.word.load(Ordering::SeqCst) & STATE
    }

    /// Change the state when `allowed` agrees with the present word.
    fn switch(&self, to: usize, allowed: impl Fn(usize) -> bool) -> bool {
        self.word
            .try_update(Ordering::SeqCst, Ordering::SeqCst, |word| {
                allowed(word).then_some((word & !STATE) | to)
            })
            .is_ok()
    }

    pub fn is_open(&self) -> bool {
        self.state() == OPEN
    }

    /// Refuse new requests until [`resume`](Gate::resume). Does not wait; see
    /// [`wait_quiet`](Gate::wait_quiet).
    pub fn pause(&self) {
        self.switch(PAUSED, |word| word & STATE == OPEN);
    }

    /// Pause only if no request is inside. `true`: the gate is paused and quiet. `false`:
    /// nothing changed, so a question that is being answered is not refused by the pause.
    pub fn pause_if_quiet(&self) -> bool {
        self.switch(PAUSED, |word| word == OPEN || word == PAUSED)
    }

    /// How long ago the last request left; `None` when there was none.
    pub fn since_last(&self) -> Option<Duration> {
        self.left
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .map(|at| at.elapsed())
    }

    /// Admit requests again after a pause that did not end with a new vault. A retired gate
    /// stays closed for good.
    pub fn resume(&self) {
        self.switch(OPEN, |word| word & STATE == PAUSED);
    }

    /// Close for good (the vault was replaced, locked or its window is closing).
    pub fn retire(&self) {
        self.switch(RETIRED, |_| true);
    }

    pub fn is_retired(&self) -> bool {
        self.state() == RETIRED
    }

    /// Enter with a request; `None` when the gate is not open. The state is checked and the
    /// count raised in one step, so a pause followed by [`wait_quiet`](Gate::wait_quiet)
    /// never misses a request that saw the gate open.
    pub fn enter(&self) -> Option<Entry<'_>> {
        self.word
            .try_update(Ordering::SeqCst, Ordering::SeqCst, |word| {
                (word & STATE == OPEN).then_some(word + ONE)
            })
            .is_ok()
            .then(|| Entry(self))
    }

    /// Requests inside the gate now.
    pub fn inside(&self) -> usize {
        self.word.load(Ordering::SeqCst) / ONE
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
    fn a_quiet_pause_never_shuts_out_a_request_that_is_inside() {
        let gate = Gate::new(1);
        assert!(gate.since_last().is_none());
        let inside = gate.enter();
        assert!(!gate.pause_if_quiet() && gate.is_open());
        drop(inside);
        assert!(gate.since_last().is_some());
        assert!(gate.pause_if_quiet() && !gate.is_open());
        assert!(gate.pause_if_quiet(), "already paused and quiet");
        gate.retire();
        assert!(!gate.pause_if_quiet() && gate.is_retired());
    }

    #[test]
    fn a_waiter_sees_a_request_that_left_from_another_thread() {
        let gate = Gate::new(1);
        let g = gate.clone();
        // Told, not guessed: on a busy machine the request could come and go unseen.
        let (entered, inside) = std::sync::mpsc::channel();
        let (paused, go) = std::sync::mpsc::channel::<()>();
        let t = std::thread::spawn(move || {
            let e = g.enter();
            let _ = entered.send(e.is_some());
            let _ = go.recv();
            std::thread::sleep(Duration::from_millis(40));
            drop(e);
        });
        assert_eq!(inside.recv(), Ok(true));
        gate.pause();
        assert_eq!(gate.inside(), 1);
        assert!(paused.send(()).is_ok());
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
