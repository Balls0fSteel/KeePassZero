//! Best-effort locked memory for the key material an open vault keeps (D12): the
//! composite key and the transformed keys of the file and of the last save.
//!
//! The keys sit in one heap page of their own (16 KiB, aligned to the largest page size of
//! the Macs and iPhones we build for), locked with `mlock` so the system does not write it
//! to swap. A failed `mlock` (a resource limit, an unsupported system) is ignored: the keys
//! are still wiped. On drop the page is wiped, then unlocked. Since nothing else lives in
//! that page, unlocking it cannot unlock another object's memory.
//!
//! Limits: copies made while a key is in use (the KDF's input, a save's keys, the
//! `Key32` values handed to `kpz-kdbx`) live in ordinary memory, wiped on drop but not
//! locked. Swap on macOS is encrypted anyway; the lock mainly keeps keys out of the swap
//! files of an unencrypted or older system.

use kpz_kdbx::secret::{Key32, key32, wipe};

const KEY: usize = 32;
const SLOTS: usize = 6;
/// The largest page size we build for (Apple silicon: 16 KiB; Intel: 4 KiB).
const PAGE: usize = 16 * 1024;

#[repr(C, align(16384))]
struct Page {
    bytes: [u8; KEY * SLOTS],
}

// `align` above must equal PAGE.
const _: () = assert!(std::mem::align_of::<Page>() == PAGE && std::mem::size_of::<Page>() == PAGE);

/// Which key a slot holds.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Slot {
    /// The composite key (`CompositeKey::compose`).
    Composite = 0,
    /// The transformed key of the file the vault was read from (or last verified save).
    File = 1,
    /// The transformed key of the bytes the last `save` returned, until verified.
    Pending = 2,
    /// First and second base part of a hardware-key database (password, key file): the
    /// composite key without the device's response.
    BaseA = 3,
    BaseB = 4,
    /// The composite key from before a credential change, until the file is replaced
    /// (`Vault::file_written`): the file on disk still opens with it.
    Old = 5,
}

/// Six 32-byte keys in a page of their own, locked in RAM where the system allows.
pub(crate) struct LockedKeys {
    page: Box<Page>,
    locked: bool,
}

impl LockedKeys {
    pub(crate) fn new() -> Self {
        let page = Box::new(Page {
            bytes: [0; KEY * SLOTS],
        });
        let locked = lock(&page);
        LockedKeys { page, locked }
    }

    pub(crate) fn set(&mut self, slot: Slot, key: &[u8; KEY]) {
        if let Some(s) = self.page.bytes.get_mut(range(slot)) {
            s.copy_from_slice(key);
        }
    }

    pub(crate) fn clear(&mut self, slot: Slot) {
        if let Some(s) = self.page.bytes.get_mut(range(slot)) {
            wipe(s);
        }
    }

    /// A copy, wiped when dropped.
    pub(crate) fn get(&self, slot: Slot) -> Key32 {
        self.page
            .bytes
            .get(range(slot))
            .and_then(key32)
            .unwrap_or_default()
    }

    /// Whether `mlock` succeeded.
    pub(crate) fn is_locked(&self) -> bool {
        self.locked
    }

    /// The page's address (tests check its alignment).
    #[cfg(test)]
    fn address(&self) -> usize {
        std::ptr::from_ref::<Page>(&self.page) as usize
    }
}

impl Drop for LockedKeys {
    fn drop(&mut self) {
        wipe(&mut self.page.bytes);
        if self.locked {
            unlock(&self.page);
        }
    }
}

fn range(slot: Slot) -> std::ops::Range<usize> {
    let start = slot as usize * KEY;
    start..start + KEY
}

#[cfg(unix)]
fn lock(page: &Page) -> bool {
    let ptr = std::ptr::from_ref(page).cast::<libc::c_void>();
    // SAFETY: `ptr` points to a live, page-aligned allocation of exactly `PAGE` bytes
    // owned by the `Box` in `LockedKeys`, which unlocks it in `Drop` before freeing it.
    // `mlock` only changes how the system pages that memory; it reads and writes nothing.
    #[allow(unsafe_code)]
    let rc = unsafe { libc::mlock(ptr, PAGE) };
    rc == 0
}

#[cfg(unix)]
fn unlock(page: &Page) {
    let ptr = std::ptr::from_ref(page).cast::<libc::c_void>();
    // SAFETY: as in `lock`: the same live allocation, still owned by the `Box`.
    #[allow(unsafe_code)]
    let _ = unsafe { libc::munlock(ptr, PAGE) };
}

#[cfg(not(unix))]
fn lock(_: &Page) -> bool {
    false
}

#[cfg(not(unix))]
fn unlock(_: &Page) {}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, clippy::print_stdout)]

    use super::*;

    #[test]
    fn slots_hold_their_keys_in_a_page_of_their_own() {
        let mut k = LockedKeys::new();
        assert_eq!(k.address() % PAGE, 0);
        k.set(Slot::Composite, &[1; 32]);
        k.set(Slot::File, &[2; 32]);
        k.set(Slot::Pending, &[3; 32]);
        assert_eq!(*k.get(Slot::Composite), [1; 32]);
        assert_eq!(*k.get(Slot::File), [2; 32]);
        assert_eq!(*k.get(Slot::Pending), [3; 32]);
        k.clear(Slot::File);
        assert_eq!(*k.get(Slot::File), [0; 32]);
        assert_eq!(*k.get(Slot::Pending), [3; 32]);
        // Locking is best effort; on the development Macs it succeeds.
        #[cfg(target_os = "macos")]
        assert!(k.is_locked());
        // Two vaults never share a page.
        let other = LockedKeys::new();
        assert_ne!(other.address() / PAGE, k.address() / PAGE);
    }
}
