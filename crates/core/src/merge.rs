//! Merging a newer copy of the database into the open vault (D11; SECURITY_DESIGN.md
//! "Saving"): KeePass synchronize semantics, worked out from the public behaviour, not
//! from any GPL source (D5).

use crate::time::Timestamp;
use crate::tree::EditError;
use crate::vault::Vault;

/// What a merge changed. Counts only, no content.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct MergeReport {
    pub entries_added: usize,
    pub entries_updated: usize,
    pub entries_moved: usize,
    pub entries_deleted: usize,
    pub groups_added: usize,
    pub groups_updated: usize,
    pub groups_moved: usize,
    pub groups_deleted: usize,
    /// Older versions added to entry histories.
    pub history_added: usize,
    pub meta_updated: bool,
}

impl MergeReport {
    pub fn changed(&self) -> bool {
        *self != MergeReport::default()
    }
}

impl Vault {
    /// Merge `other` (typically the file as it is now on disk, changed by another app or
    /// device) into this vault.
    pub fn merge(&mut self, other: &Vault, now: Timestamp) -> Result<MergeReport, EditError> {
        let _ = (other, now);
        unimplemented!("M2 merge")
    }
}
