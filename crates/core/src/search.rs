//! Search (M3): the as-you-type search of UX.md over one vault.
//!
//! Matches title, user name, URL, notes, tags, custom field names and the values of fields
//! that are not sensitive; sensitive values only when [`SearchOptions::include_protected`]
//! says so. Query syntax: words (all must match), `"quoted phrases"`, field prefixes
//! (`title:`, `user:`, `url:`, `notes:`, `tag:`), and `-` to exclude a term. Case and
//! diacritics are folded.
//!
//! Skeleton from the M3 push; the search worker fills it in.

use crate::uuid::Uuid;
use crate::vault::Vault;

/// What a search looks at.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct SearchOptions {
    /// Also match the values of sensitive fields (protected or named like a secret).
    pub include_protected: bool,
    /// Also return entries inside the recycle bin.
    pub include_recycle_bin: bool,
    /// Leave out entries that have expired (they are returned by default).
    pub exclude_expired: bool,
}

impl Vault {
    /// Entries matching `query`, in document order. An empty query matches every entry
    /// the options allow.
    pub fn search(&self, query: &str, options: &SearchOptions) -> Vec<Uuid> {
        let _ = (query, options);
        Vec::new()
    }
}
