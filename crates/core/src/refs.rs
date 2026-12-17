//! Field references and placeholders (M3, KDBX.md "Conventions").
//!
//! Values are stored unresolved; these functions resolve them for display, copy and
//! AutoFill. `{REF:<field>@<search-in>:<text>}` references another entry's field;
//! placeholders such as `{TITLE}`, `{USERNAME}`, `{PASSWORD}`, `{URL}`, `{NOTES}` and
//! `{S:<custom field>}` refer to the entry itself. Resolution is bounded in depth and
//! stops at cycles; anything unknown is left as written. Syntax comes from KeePass's
//! public help pages only (D5).
//!
//! Skeleton from the M3 push; the references worker fills it in.

use kpz_kdbx::secret::SecretString;

use crate::model::Entry;
use crate::uuid::Uuid;
use crate::vault::Vault;

impl Vault {
    /// The value of `field` of `entry` with references and placeholders resolved. `None`
    /// when the entry or field does not exist. The result may hold a secret.
    pub fn resolve(&self, entry: &Uuid, field: &str) -> Option<SecretString> {
        let e = self.entry(entry)?;
        let raw = e.field(field)?.reveal();
        Some(self.resolve_text(e, raw.as_str()))
    }

    /// `text` with references and placeholders resolved in the context of `entry`.
    pub fn resolve_text(&self, entry: &Entry, text: &str) -> SecretString {
        let _ = entry;
        SecretString::new(text.to_owned())
    }
}

/// Whether `text` contains something [`Vault::resolve_text`] would replace (a reference or
/// a known placeholder). Lets the UI mark a field as computed.
pub fn has_references(text: &str) -> bool {
    text.contains('{')
}
