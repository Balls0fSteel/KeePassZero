//! What every modal helper (forms, prompts, the generator, the browser question, file
//! dialogs, message boxes) shares: it must not hold the lock back.
//!
//! A modal helper runs its own message loop, so the main loop's `step()` does not run while
//! one is open, and a session lock, a suspend, a log-off or the idle time running out would
//! wait for the user to close it. The window procedure therefore calls [`request_lock`] for
//! those events (it also queues the lock command as before), and every helper polls
//! [`must_close`] on a timer of [`POLL_MS`]:
//!
//! - dialogs of ours poll in their own procedure and take their Cancel path, which wipes
//!   masked boxes ([`on_timer`]);
//! - file dialogs and message boxes (not ours) are guarded by a timer on their owner window
//!   ([`Guard`], [`message_box`]) that posts a close command to the open popup.
//!
//! Once the dialog is gone the queued lock command runs, and the window locks. An idle time that
//! runs out under a helper makes the same request, and the window's next tick locks it. The
//! request is cleared when `step()` has drained the queue ([`clear`]). It is per thread: the user
//! interface has one thread, and tests of other dialogs on their own threads stay unaffected.
//! Nothing here logs or carries text.
use std::cell::Cell;
use std::time::{Duration, Instant};
use windows_sys::Win32::Foundation::{HWND, LPARAM, WPARAM};
use windows_sys::Win32::UI::WindowsAndMessaging::*;

/// The id of the timer a dialog sets on itself.
pub const TIMER: usize = 0x4B50;
/// How often a modal helper checks. Half a second is quick enough for a lock and cheap.
pub const POLL_MS: u32 = 500;

thread_local! {
    static LOCK_NOW: Cell<bool> = const { Cell::new(false) };
    static TOUCHED: Cell<Option<Instant>> = const { Cell::new(None) };
    /// What the guard on this thread sends to the popup that is open: message and wparam.
    static CLOSER: Cell<(u32, usize)> = const { Cell::new((WM_CLOSE, 0)) };
}

/// A lock, suspend or log-off is on its way: open helpers must close.
pub fn request_lock() {
    LOCK_NOW.set(true);
}

pub fn lock_requested() -> bool {
    LOCK_NOW.get()
}

/// The queue was drained and the locks ran.
pub fn clear() {
    LOCK_NOW.set(false);
}

/// The user did something (the main loop saw input, or a dialog got a command). A helper that
/// closes for a lock takes its Cancel path, which is not the user.
pub fn touch() {
    if !lock_requested() {
        TOUCHED.set(Some(Instant::now()));
    }
}

/// When the user last did something, as far as this module was told.
pub fn touched() -> Option<Instant> {
    TOUCHED.get()
}

/// Whether the idle time is up, judged by the last [`touch`] (a helper opening counts).
pub fn idle_expired(touched: Instant, now: Instant, limit: Option<Duration>) -> bool {
    limit.is_some_and(|limit| super::session::expired(touched, now, limit))
}

/// Whether an open helper must close now.
pub fn must_close() -> bool {
    lock_requested()
        || idle_expired(
            TOUCHED.get().unwrap_or_else(Instant::now),
            Instant::now(),
            super::session::idle(),
        )
}

/// A dialog of ours is opening: start its poll and count the opening as input.
pub fn arm(dialog: HWND) {
    touch();
    // SAFETY: a timer on a dialog of this thread; killed when the dialog ends.
    unsafe { SetTimer(dialog, TIMER, POLL_MS, None) };
}

/// A dialog of ours got `WM_TIMER`: `true` when it must now take its Cancel path.
pub fn on_timer(dialog: HWND, timer: WPARAM) -> bool {
    if timer != TIMER {
        return false;
    }
    let close = must_close();
    if close {
        // The idle time counts as a lock from here on: no helper that would follow this one
        // stays open, and closing it is not input.
        request_lock();
        // SAFETY: the timer is the dialog's own.
        unsafe { KillTimer(dialog, TIMER) };
    }
    close
}

unsafe extern "system" fn watch(owner: HWND, _msg: u32, _id: usize, _time: u32) {
    if !must_close() {
        return;
    }
    request_lock();
    // SAFETY: plain queries and a posted message on windows of this thread.
    unsafe {
        let popup = GetLastActivePopup(owner);
        if !popup.is_null() && popup != owner {
            let (message, wparam) = CLOSER.get();
            PostMessageW(popup, message, wparam, 0 as LPARAM);
        }
    }
}

/// Watches the popup (a file dialog, a message box) that is open over `owner`, and closes it
/// when [`must_close`]. Dropping it stops the watch.
pub struct Guard {
    owner: HWND,
    id: usize,
    before: (u32, usize),
}

impl Guard {
    /// For a common file dialog: it gets `WM_CLOSE` (a cancel).
    pub fn file_dialog(owner: HWND) -> Guard {
        Guard::new(owner, WM_CLOSE, 0)
    }

    /// For a message box: the button `button` (`IDNO`, `IDOK`, ...) is pressed for the user.
    pub fn message_box(owner: HWND, button: i32) -> Guard {
        Guard::new(owner, WM_COMMAND, button as usize)
    }

    fn new(owner: HWND, message: u32, wparam: usize) -> Guard {
        touch();
        let before = CLOSER.replace((message, wparam));
        // SAFETY: a timer with a callback on a window of this thread; killed on drop.
        let id = if owner.is_null() {
            0
        } else {
            unsafe { SetTimer(owner, TIMER + 1, POLL_MS, Some(watch)) }
        };
        Guard { owner, id, before }
    }
}

impl Drop for Guard {
    fn drop(&mut self) {
        if self.id != 0 {
            // SAFETY: the timer set in `new`.
            unsafe { KillTimer(self.owner, TIMER + 1) };
        }
        CLOSER.set(self.before);
        // The user answered it, unless the lock did.
        touch();
    }
}

/// `MessageBoxW` that closes (as `closing`: `IDNO` for a Yes/No box, `IDOK` otherwise) when
/// the window must lock.
pub fn message_box(owner: HWND, text: *const u16, title: *const u16, flags: u32, closing: i32) -> i32 {
    if lock_requested() {
        return closing;
    }
    // The button of a box with only OK has the id of Cancel, so such a box ignores `IDOK`. It can
    // be closed instead, and answers `IDOK` then.
    let _guard = if flags & 0xF == MB_OK {
        Guard::new(owner, WM_CLOSE, 0)
    } else {
        Guard::message_box(owner, closing)
    };
    // SAFETY: the callers pass NUL-terminated strings that outlive the call.
    unsafe { MessageBoxW(owner, text, title, flags) }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_lock_request_closes_helpers_until_cleared_and_idle_is_judged_by_touches() {
        assert!(!lock_requested());
        request_lock();
        assert!(lock_requested() && must_close());
        let before = touched();
        touch();
        assert!(touched() == before, "a helper closed by a lock is no input");
        clear();
        assert!(!lock_requested());
        touch();
        assert!(touched() > before);
        let now = Instant::now();
        let limit = Some(Duration::from_secs(60));
        assert!(!idle_expired(now, now + Duration::from_secs(59), limit));
        assert!(idle_expired(now, now + Duration::from_secs(60), limit));
        assert!(
            !idle_expired(now, now + Duration::from_secs(9999), None),
            "never is never"
        );
    }
}
