//! One memory budget for opening a database (SECURITY_DESIGN.md, M9).
//!
//! Every length in a file is attacker-controlled, and a small file can ask for a lot:
//! gzip expands a thousandfold, and a tiny XML payload holds millions of elements. The
//! per-stage limits in [`crate::limits`] each bound one buffer; the budget bounds the
//! *sum* of what an open holds at once: the decrypted block stream, the decompressed
//! payload, the element tree built from it and, in `kpz-core`, the model built from that.
//! Each stage charges the bytes it is about to hold and releases them when it drops them.
//! Going over gives [`Error::LimitExceeded`] ("memory"), a static text with no content.
//!
//! The numbers are estimates (sizes of the buffers plus a fixed cost per element), not
//! allocator measurements: the aim is a hard bound of the right order, not an exact count.

use crate::error::{Error, Result};
use crate::limits::MAX_OPEN_MEMORY;

/// Bytes charged against a limit. Cheap to copy; one value follows one open.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MemoryBudget {
    limit: usize,
    used: usize,
}

impl Default for MemoryBudget {
    /// A budget of [`MAX_OPEN_MEMORY`].
    fn default() -> Self {
        Self::new(MAX_OPEN_MEMORY)
    }
}

impl MemoryBudget {
    pub fn new(limit: usize) -> Self {
        MemoryBudget { limit, used: 0 }
    }

    /// Account for `n` more bytes held; `LimitExceeded("memory")` (and nothing charged)
    /// when that passes the limit.
    pub fn charge(&mut self, n: usize) -> Result<()> {
        match self.used.checked_add(n) {
            Some(total) if total <= self.limit => {
                self.used = total;
                Ok(())
            }
            _ => Err(Error::LimitExceeded("memory")),
        }
    }

    /// Account for `n` bytes freed (never below zero).
    pub fn release(&mut self, n: usize) {
        self.used = self.used.saturating_sub(n);
    }

    pub fn used(&self) -> usize {
        self.used
    }

    pub fn limit(&self) -> usize {
        self.limit
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;

    #[test]
    fn charges_release_and_refuse() {
        let mut b = MemoryBudget::new(100);
        b.charge(60).unwrap();
        assert_eq!(b.charge(41), Err(Error::LimitExceeded("memory")));
        assert_eq!(b.used(), 60, "a refused charge changes nothing");
        b.release(30);
        b.charge(70).unwrap();
        assert_eq!(b.used(), 100);
        b.release(1000);
        assert_eq!(b.used(), 0);
        assert_eq!(b.charge(usize::MAX), Err(Error::LimitExceeded("memory")));
    }
}
