//! Scope every write to an open clipboard. Publish the exclusion format
//! before the text, and never clear a subsequent copy from another program.
use super::session::{self, expired};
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
        // SAFETY: owner is the live top-level window on this thread.
        (unsafe { OpenClipboard(owner) } != 0).then(|| Self)
    }
}
impl Drop for Open {
    fn drop(&mut self) {
        unsafe {
            CloseClipboard();
        }
    }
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

#[derive(Default)]
pub struct Clipboard(Option<(u32, Instant)>);

impl Clipboard {
    pub fn copy(&mut self, owner: HWND, value: &str) -> Option<()> {
        if value.is_empty() || value.contains('\0') {
            return None;
        }
        let mut words = Zeroizing::new(Vec::with_capacity(value.len() + 1));
        words.extend(value.encode_utf16());
        words.push(0);
        let _guard = Open::acquire(owner)?;
        unsafe {
            let exclude = RegisterClipboardFormatW(w!("ExcludeClipboardContentFromMonitorProcessing"));
            if exclude == 0 || EmptyClipboard() == 0 {
                return None;
            }
            self.0 = None;
            if !publish(exclude, &[1, 0]) || !publish(UNICODE, &words) {
                EmptyClipboard();
                return None;
            }
            self.0 = Some((GetClipboardSequenceNumber(), Instant::now()));
        }
        Some(())
    }

    pub fn clear(&mut self, owner: HWND, force: bool) {
        let Some((number, at)) = self.0 else { return };
        if !force && !expired(at, Instant::now(), session::clipboard()) {
            return;
        }
        let Some(_guard) = Open::acquire(owner) else {
            return;
        };
        unsafe {
            if GetClipboardOwner() != owner || GetClipboardSequenceNumber() != number || EmptyClipboard() != 0
            {
                self.0 = None;
            }
        }
    }
}
