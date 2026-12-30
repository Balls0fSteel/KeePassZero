//! Scope every write to an open clipboard. Publish the exclusion, history and
//! cloud formats before the text, and never clear a subsequent copy from another program.
use super::session::{self, expired};
use std::cell::Cell;
use std::time::Instant;
use windows_sys::Win32::{
    Foundation::*,
    System::{DataExchange::*, Memory::*},
};
use windows_sys::core::w;
use zeroize::Zeroizing;

const UNICODE: u32 = 13; // CF_UNICODETEXT

struct Open;
impl Open {
    fn acquire(owner: HWND) -> Option<Self> {
        // Another program (a clipboard manager, remote desktop) can hold the clipboard for a
        // moment: try again instead of failing a copy or leaving a secret behind at exit.
        for pause in [10, 20, 40, 80, 0] {
            // SAFETY: owner is the live top-level window on this thread.
            if unsafe { OpenClipboard(owner) } != 0 {
                return Some(Self);
            }
            std::thread::sleep(std::time::Duration::from_millis(pause));
        }
        None
    }
}
impl Drop for Open {
    fn drop(&mut self) {
        // SAFETY: an `Open` exists only after OpenClipboard succeeded on this thread.
        unsafe {
            CloseClipboard();
        }
    }
}

/// Only read the image formats on an explicit paste. Never empty the
/// clipboard or hold it open while decoding an untrusted screenshot.
pub fn screenshot(owner: HWND) -> Result<(Zeroizing<Vec<u8>>, bool), &'static str> {
    use kpz_ffi::desktop::qr;
    let _guard = Open::acquire(owner).ok_or(qr::CLIPBOARD)?;
    // SAFETY: PNG and CF_DIB (8) both use HGLOBAL. Copy just the reported
    // allocation while it is locked, before releasing the clipboard.
    unsafe {
        let png = RegisterClipboardFormatW(w!("PNG"));
        for format in [png, 8] {
            if format == 0 || IsClipboardFormatAvailable(format) == 0 {
                continue;
            }
            let handle = GetClipboardData(format);
            if handle.is_null() {
                continue;
            }
            let len = GlobalSize(handle);
            if len > qr::MAX_BYTES {
                return Err(qr::LARGE);
            }
            let data = GlobalLock(handle).cast::<u8>();
            if !data.is_null() {
                let bytes = Zeroizing::new(std::slice::from_raw_parts(data, len).to_vec());
                GlobalUnlock(handle);
                return Ok((bytes, format == 8));
            }
        }
    }
    Err(qr::CLIPBOARD)
}

fn publish(format: u32, words: &[u16]) -> bool {
    // SAFETY: we allocate exactly the source size and retain ownership until
    // SetClipboardData succeeds. On failure erase the block before freeing.
    unsafe {
        let memory = GlobalAlloc(GMEM_MOVEABLE, std::mem::size_of_val(words));
        if memory.is_null() {
            return false;
        }
        let dest = GlobalLock(memory).cast::<u16>();
        if dest.is_null() {
            GlobalFree(memory);
            return false;
        }
        dest.copy_from_nonoverlapping(words.as_ptr(), words.len());
        GlobalUnlock(memory);
        if !SetClipboardData(format, memory).is_null() {
            return true;
        }
        let ptr = GlobalLock(memory).cast::<u16>();
        if !ptr.is_null() {
            use zeroize::Zeroize;
            std::slice::from_raw_parts_mut(ptr, words.len()).zeroize();
            GlobalUnlock(memory);
        }
        GlobalFree(memory);
        false
    }
}

thread_local! {
    /// The last copy of any window: its owner and time. A window's own timer waits while a
    /// dialog or menu is open; `expire` does not.
    static LAST: Cell<Option<(HWND, Instant)>> = const { Cell::new(None) };
}

/// Empty the clipboard if it still holds the copy of `owner`. `false`: try again later. Only
/// the owner counts: whoever copies next becomes it, a text box of ours too. The sequence number
/// is no help, Windows raises it once more when the clipboard is closed.
fn empty(owner: HWND) -> bool {
    let Some(_guard) = Open::acquire(owner) else {
        return false;
    };
    // SAFETY: the clipboard is open (`_guard`); these calls only read state or empty it.
    unsafe { GetClipboardOwner() != owner || EmptyClipboard() != 0 }
}

/// Clear the last copy once its time is up. Called for every timer message, also in the message
/// loop of a dialog, a menu or a file dialog, where no window can be borrowed.
pub fn expire() {
    if let Some((owner, at)) = LAST.get()
        && expired(at, Instant::now(), session::clipboard())
        && empty(owner)
    {
        LAST.set(None);
    }
}

/// What was copied last, and whether it may stay while no database is open.
#[derive(Default)]
pub struct Clipboard(Option<Instant>, bool);

impl Clipboard {
    /// Copy a generated password. It belongs to no database, so it stays without one until its
    /// time is up, a lock or the end of the window.
    pub fn copy_generated(&mut self, owner: HWND, value: &str) -> Option<()> {
        self.copy(owner, value)?;
        self.1 = true;
        Some(())
    }

    /// Whether what was copied has to go once no database is open.
    pub fn needs_database(&self) -> bool {
        !self.1
    }

    #[cfg(test)]
    pub fn holds(&self) -> bool {
        self.0.is_some()
    }

    pub fn copy(&mut self, owner: HWND, value: &str) -> Option<()> {
        if value.is_empty() || value.contains('\0') {
            return None;
        }
        let mut words = Zeroizing::new(Vec::with_capacity(value.len() + 1));
        words.extend(value.encode_utf16());
        words.push(0);
        let _guard = Open::acquire(owner)?;
        // SAFETY: the clipboard is open (`_guard`) for this whole block; the format names are
        // NUL-terminated wide literals; `publish` owns each memory block it hands over.
        unsafe {
            let exclude = RegisterClipboardFormatW(w!("ExcludeClipboardContentFromMonitorProcessing"));
            // Win+V history and cloud sync honour these two (DWORD 0 = not allowed).
            let history = RegisterClipboardFormatW(w!("CanIncludeInClipboardHistory"));
            let cloud = RegisterClipboardFormatW(w!("CanUploadToCloudClipboard"));
            if exclude == 0 || history == 0 || cloud == 0 || EmptyClipboard() == 0 {
                return None;
            }
            self.0 = None;
            if !publish(exclude, &[1, 0])
                || !publish(history, &[0, 0])
                || !publish(cloud, &[0, 0])
                || !publish(UNICODE, &words)
            {
                EmptyClipboard();
                return None;
            }
        }
        let now = Instant::now();
        self.0 = Some(now);
        LAST.set(Some((owner, now)));
        self.1 = false;
        Some(())
    }

    pub fn clear(&mut self, owner: HWND, force: bool) {
        let Some(at) = self.0 else { return };
        if !force && !expired(at, Instant::now(), session::clipboard()) {
            return;
        }
        if empty(owner) {
            self.0 = None;
        } else {
            // Another program holds the clipboard. A lock must not leave this for its full
            // time: without a database the next tick tries again.
            self.1 &= !force;
        }
    }
}

#[cfg(all(test, windows))]
pub mod tests {
    #![allow(clippy::unwrap_used, clippy::expect_used, clippy::indexing_slicing)]

    use super::*;
    use windows_sys::Win32::UI::WindowsAndMessaging::{CreateWindowExW, DestroyWindow};

    /// Tests run side by side and share one clipboard: one that copies takes its turn first.
    pub fn turn() -> std::sync::MutexGuard<'static, ()> {
        static TURN: std::sync::Mutex<()> = std::sync::Mutex::new(());
        TURN.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// A synthetic PNG in the same registered format as a screenshot tool.
    pub fn put_picture(window: HWND, bytes: &[u8]) -> bool {
        let Some(_guard) = Open::acquire(window) else {
            return false;
        };
        let words: Vec<_> = bytes
            .chunks(2)
            .map(|p| u16::from_le_bytes([p[0], p.get(1).copied().unwrap_or(0)]))
            .collect();
        // SAFETY: the calling test owns the open clipboard.
        unsafe {
            let png = RegisterClipboardFormatW(w!("PNG"));
            png != 0 && EmptyClipboard() != 0 && publish(png, &words)
        }
    }

    /// Make the last copy of this thread as old as its time limit.
    pub fn age_last() {
        if let Some((owner, at)) = LAST.get() {
            LAST.set(at.checked_sub(session::clipboard()).map(|at| (owner, at)));
        }
    }

    /// Whether a copy of this thread still waits to be cleared.
    pub fn waits() -> bool {
        LAST.get().is_some()
    }

    /// A message-only window that owns the clipboard in the test (never shown).
    fn owner() -> HWND {
        // SAFETY: the predefined STATIC class, no parent but HWND_MESSAGE (-3), no user data.
        let h = unsafe {
            CreateWindowExW(
                0,
                w!("STATIC"),
                w!(""),
                0,
                0,
                0,
                0,
                0,
                -3isize as HWND,
                std::ptr::null_mut(),
                std::ptr::null_mut(),
                std::ptr::null(),
            )
        };
        assert!(!h.is_null());
        h
    }

    fn dword_of(name: windows_sys::core::PCWSTR) -> Option<u32> {
        // SAFETY: the clipboard is open in the caller; the locked block is at least 4 bytes
        // for a DWORD format and is only read.
        unsafe {
            let format = RegisterClipboardFormatW(name);
            if IsClipboardFormatAvailable(format) == 0 {
                return None;
            }
            let h = GetClipboardData(format);
            if h.is_null() || GlobalSize(h) < 4 {
                return None;
            }
            let p = GlobalLock(h).cast::<u32>();
            let v = p.read_unaligned();
            GlobalUnlock(h);
            Some(v)
        }
    }

    /// The text any program would paste now.
    fn text() -> Option<String> {
        let _guard = Open::acquire(std::ptr::null_mut()).expect("open clipboard");
        // SAFETY: the clipboard is open; Windows ends its text with a NUL.
        unsafe {
            let h = GetClipboardData(UNICODE);
            if h.is_null() {
                return None;
            }
            let p = GlobalLock(h).cast::<u16>();
            let length = (0..).take_while(|i| *p.add(*i) != 0).count();
            let text = String::from_utf16_lossy(std::slice::from_raw_parts(p, length));
            GlobalUnlock(h);
            Some(text)
        }
    }

    #[test]
    fn a_copy_leaves_the_clipboard_on_a_lock_and_when_its_time_is_up() {
        let _turn = turn();
        let (window, other) = (owner(), owner());
        let mut clipboard = Clipboard::default();
        assert!(clipboard.copy(window, "test-secret").is_some());
        assert_eq!(text().as_deref(), Some("test-secret"));
        clipboard.clear(window, false);
        assert_eq!(text().as_deref(), Some("test-secret"));
        clipboard.clear(window, true);
        assert_eq!(text(), None);

        assert!(clipboard.copy(window, "test-secret").is_some());
        age_last();
        expire();
        assert_eq!(text(), None);
        assert!(!waits());

        // What was copied since then stays.
        assert!(clipboard.copy(window, "test-secret").is_some());
        assert!(Clipboard::default().copy(other, "foreign").is_some());
        clipboard.clear(window, true);
        assert_eq!(text().as_deref(), Some("foreign"));
        assert!(!clipboard.holds());
        assert!(empty(other));
        LAST.set(None);
        // SAFETY: the windows were created above and are destroyed once.
        unsafe {
            DestroyWindow(window);
            DestroyWindow(other);
        }
    }

    #[test]
    fn a_lock_that_finds_the_clipboard_busy_tries_again() {
        let _turn = turn();
        let window = owner();
        let mut clipboard = Clipboard::default();
        assert!(clipboard.copy_generated(window, "test-secret").is_some());
        assert!(!clipboard.needs_database());
        // Another thread's window has it open, as another program would.
        let (held, is_held) = std::sync::mpsc::channel();
        let (release, released) = std::sync::mpsc::channel::<()>();
        let other = std::thread::spawn(move || {
            let window = owner();
            let guard = Open::acquire(window).expect("open clipboard");
            held.send(()).unwrap();
            let _ = released.recv();
            drop(guard);
            // SAFETY: the window was created above and is destroyed once.
            unsafe { DestroyWindow(window) };
        });
        is_held.recv().unwrap();
        clipboard.clear(window, true);
        let (kept, retried) = (clipboard.holds(), clipboard.needs_database());
        release.send(()).unwrap();
        other.join().unwrap();
        assert!(kept && retried);
        clipboard.clear(window, true);
        // SAFETY: the window was created above and is destroyed once.
        unsafe { DestroyWindow(window) };
    }

    #[test]
    fn a_secret_copy_opts_out_of_history_and_cloud_sync() {
        let _turn = turn();
        let window = owner();
        let mut clipboard = Clipboard::default();
        assert!(clipboard.copy(window, "test-secret").is_some());
        let guard = Open::acquire(window).expect("open clipboard");
        assert_eq!(
            dword_of(w!("ExcludeClipboardContentFromMonitorProcessing")),
            Some(1)
        );
        assert_eq!(dword_of(w!("CanIncludeInClipboardHistory")), Some(0));
        assert_eq!(dword_of(w!("CanUploadToCloudClipboard")), Some(0));
        drop(guard);
        clipboard.clear(window, true);
        // SAFETY: the window was created above and is destroyed once.
        unsafe { DestroyWindow(window) };
    }
}
