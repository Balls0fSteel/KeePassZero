//! Password health: which entries have a weak, reused or expired password. Everything is
//! computed here from the open vault; nothing leaves the device (D1).
//!
//! The report names entries and counts, never a password. Passwords are compared through
//! keyed fingerprints whose key is dropped with the report's computation.
//!
//! An entry is left out of the password checks when the user said so: `QualityCheck` is
//! `False` (KDBX 4.1, KeePass 2.x and KeePassXC write it) or the older `KnownBad` custom-data
//! item is true. It still counts as expired.

use std::collections::HashMap;

use crate::fingerprint::Fingerprints;
use crate::model::Entry;
use crate::refs::has_references;
use crate::snapshot::PASSWORD;
use crate::strength::{Rating, Weakness, estimate};
use crate::time::{Time, Timestamp};
use crate::uuid::Uuid;
use crate::vault::Vault;

/// Custom-data item of older KeePassXC versions for "leave out of reports".
pub(crate) const KNOWN_BAD: &str = "KnownBad";

/// Whether an entry's password has expired.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Expiry {
    /// The time has passed.
    Expired,
    /// It passes within the asked number of days.
    Soon,
}

/// One entry with at least one finding.
#[derive(Clone, Debug, PartialEq)]
pub struct HealthItem {
    pub entry: Uuid,
    /// Set when the password is weak: its estimate, and why it is low.
    pub weak: Option<Weak>,
    /// How many other entries have the same password.
    pub reused_with: usize,
    /// Entries with the same number share a password. Numbers mean nothing beyond this report.
    pub reuse_group: Option<usize>,
    pub expiry: Option<Expiry>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Weak {
    pub rating: Rating,
    pub bits: f64,
    pub weaknesses: Vec<Weakness>,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct HealthReport {
    /// Entries with a password that was checked.
    pub checked: usize,
    /// Entries whose password the user excluded from checks.
    pub excluded: Vec<Uuid>,
    /// Worst first: weakest passwords, then the most reused, then expired ones.
    pub items: Vec<HealthItem>,
}

impl Entry {
    /// Whether the user excluded this entry's password from quality checks.
    pub fn is_excluded_from_checks(&self) -> bool {
        self.quality_check == Some(false)
            || self
                .custom_data
                .as_ref()
                .and_then(|d| d.get(KNOWN_BAD))
                .is_some_and(|v| v.eq_ignore_ascii_case("true"))
    }
}

impl Vault {
    /// Check every entry outside the recycle bin. `soon_days`: how early an expiry is worth
    /// a mention.
    ///
    /// A password below [`Rating::Fair`] counts as weak. A password that is a reference to
    /// another entry's field is neither weak nor reused: it is that other entry's password.
    pub fn health(&self, now: Timestamp, soon_days: u32) -> kpz_kdbx::Result<HealthReport> {
        let prints = Fingerprints::new()?;
        let soon = Timestamp(now.0.saturating_add(i64::from(soon_days) * 86_400));
        let mut report = HealthReport::default();
        let mut found: Vec<(HealthItem, Option<[u8; 32]>)> = Vec::new();
        let mut uses: HashMap<[u8; 32], (usize, usize)> = HashMap::new();
        for item in self.entries(false) {
            let e = item.entry;
            let expiry = e.expiry().and_then(Time::value).and_then(|at| {
                if at <= now {
                    Some(Expiry::Expired)
                } else {
                    (at <= soon).then_some(Expiry::Soon)
                }
            });
            let mut weak = None;
            let mut print = None;
            if let Some(field) = e.field(PASSWORD).filter(|f| !f.is_empty()) {
                if e.is_excluded_from_checks() {
                    report.excluded.push(e.id());
                } else {
                    let password = field.reveal();
                    if !has_references(password.as_str()) {
                        report.checked += 1;
                        let s = estimate(password.as_str());
                        if s.rating < Rating::Fair {
                            weak = Some(Weak {
                                rating: s.rating,
                                bits: s.bits,
                                weaknesses: s.weaknesses,
                            });
                        }
                        let p = prints.of([password.as_str().as_bytes()]);
                        let next = uses.len();
                        uses.entry(p).or_insert((0, next)).0 += 1;
                        print = Some(p);
                    }
                }
            }
            if weak.is_some() || print.is_some() || expiry.is_some() {
                found.push((
                    HealthItem {
                        entry: e.id(),
                        weak,
                        reused_with: 0,
                        reuse_group: None,
                        expiry,
                    },
                    print,
                ));
            }
        }
        for (mut item, print) in found {
            if let Some((count, group)) = print.and_then(|p| uses.get(&p))
                && *count > 1
            {
                item.reused_with = count - 1;
                item.reuse_group = Some(*group);
            }
            if item.weak.is_some() || item.reuse_group.is_some() || item.expiry.is_some() {
                report.items.push(item);
            }
        }
        report.items.sort_by(|a, b| {
            let bits = |i: &HealthItem| i.weak.as_ref().map_or(f64::INFINITY, |w| w.bits);
            bits(a)
                .total_cmp(&bits(b))
                .then(b.reused_with.cmp(&a.reused_with))
                .then(a.reuse_group.cmp(&b.reuse_group))
        });
        Ok(report)
    }
}
