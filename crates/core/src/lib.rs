//! The KeePassZero model: a [`Vault`] built from an opened KDBX document, edited (M2),
//! merged and saved back losslessly.
//!
//! No I/O (D6): the caller passes bytes in and, where needed, the current time.
//!
//! Losslessness (D4): every element of the document lands either in a typed field or in the
//! `unknown` list of the object that contains it (see [`model`]). [`Vault::to_document`]
//! rebuilds the tree from the model; tests compare it with the input.

#![forbid(unsafe_code)]

pub mod badge;
pub mod generator;
pub mod health;
pub mod import;
pub mod kdf_floor;
pub mod model;
pub mod otp;
pub mod passkey;
pub mod refs;
pub mod search;
pub mod settings;
pub mod snapshot;
pub mod strength;
pub mod time;
pub mod urlmatch;
pub mod uuid;
pub mod vault;
mod xmlutil;

mod dbdata;
mod edit;
mod fingerprint;
mod history;
mod merge;
mod rewind;
mod save;
mod tree;

#[cfg(test)]
mod edit_tests;
#[cfg(test)]
mod merge_tests;
#[cfg(test)]
mod rewind_tests;
#[cfg(test)]
mod save_tests;
#[cfg(test)]
mod tests;

pub use badge::{Badge, badge};
pub use edit::{Deletion, EntryChange, MAX_ICON_ID, NewDatabase};
pub use generator::Profile;
pub use health::{Expiry, HealthItem, HealthReport, Weak};
pub use import::{ImportError, ImportFile, ImportFormat, ImportSummary, LeftOut};
pub use merge::MergeReport;
pub use model::{Attachment, Entry, Field, Group, Meta};
pub use otp::{OtpCode, OtpSettings, OtpTarget};
pub use passkey::{CredentialIdentity, IdentityKind, Passkey, PasskeyError, PasskeyInfo, PasskeyTarget};
pub use save::{SaveError, VaultSaveOptions};
pub use search::{SearchOptions, TagCount};
pub use settings::{CustomIconInfo, DatabaseSettings, GroupChange, MAX_CUSTOM_ICON_BYTES};
pub use snapshot::{EntrySnapshot, GroupSnapshot};
pub use strength::Strength;
pub use time::{Time, Timestamp};
pub use tree::{EditError, FieldValue, MAX_GROUP_DEPTH};
pub use urlmatch::{MatchLevel, MatchOptions, UrlMatch, site_of};
pub use uuid::Uuid;
pub use vault::{Counts, EntryItem, GroupItem, Info, OpenedVault, Vault};
