//! The password health report (`Vault.health`).

use std::collections::HashMap;

use kpz_core::health;

use crate::command::timestamp;
use crate::error::VaultError;
use crate::records::EntrySummary;
use crate::tools::{StrengthRating, Weakness};
use crate::vault::Vault;

#[derive(Debug, Clone, Copy, PartialEq, Eq, uniffi::Enum)]
pub enum PasswordExpiry {
    Expired,
    /// Within the asked number of days.
    Soon,
}

/// An entry with at least one finding. No password, only what is wrong with it.
#[derive(Debug, Clone, PartialEq, uniffi::Record)]
pub struct HealthItem {
    pub entry: EntrySummary,
    /// Set when the password is weak.
    pub weak: Option<StrengthRating>,
    /// Why it is weak; may be empty.
    pub weaknesses: Vec<Weakness>,
    /// How many other entries have the same password.
    pub reused_with: u32,
    /// Entries with the same number share a password, within this report only.
    pub reuse_group: Option<u32>,
    pub expiry: Option<PasswordExpiry>,
}

#[derive(Debug, Clone, PartialEq, uniffi::Record)]
pub struct HealthReport {
    /// Passwords checked.
    pub checked: u32,
    /// Weakest first, then the most reused, then expired ones.
    pub items: Vec<HealthItem>,
    /// Entries the user left out of password checks (`EntryEdit.setPasswordChecked`).
    pub excluded: Vec<EntrySummary>,
}

fn n(v: usize) -> u32 {
    u32::try_from(v).unwrap_or(u32::MAX)
}

#[uniffi::export]
impl Vault {
    /// Weak, reused, expired and soon expiring passwords outside the recycle bin, worked out
    /// here from the open vault. Takes a moment on a large vault: call it off the main thread.
    #[uniffi::method(default(soon_days = 30))]
    pub fn health(&self, now_unix: i64, soon_days: u32) -> Result<HealthReport, VaultError> {
        let now = timestamp(now_unix)?;
        self.with(|s| {
            let report = s.vault.health(now, soon_days).map_err(|_| VaultError::Internal)?;
            let mut entries: HashMap<_, _> = s
                .vault
                .entry_snapshots(false)
                .iter()
                .map(|e| (e.uuid, EntrySummary::from(e)))
                .collect();
            Ok(HealthReport {
                checked: n(report.checked),
                items: report
                    .items
                    .into_iter()
                    .filter_map(|i| {
                        let entry = entries.remove(&i.entry)?;
                        Some(HealthItem {
                            entry,
                            weak: i.weak.as_ref().map(|w| w.rating.into()),
                            weaknesses: i
                                .weak
                                .iter()
                                .flat_map(|w| &w.weaknesses)
                                .map(|w| (*w).into())
                                .collect(),
                            reused_with: n(i.reused_with),
                            reuse_group: i.reuse_group.map(n),
                            expiry: i.expiry.map(|e| match e {
                                health::Expiry::Expired => PasswordExpiry::Expired,
                                health::Expiry::Soon => PasswordExpiry::Soon,
                            }),
                        })
                    })
                    .collect(),
                // Asked again: an entry can be left out and have expired.
                excluded: s
                    .vault
                    .entry_snapshots(false)
                    .iter()
                    .filter(|e| report.excluded.contains(&e.uuid))
                    .map(EntrySummary::from)
                    .collect(),
            })
        })
    }
}
