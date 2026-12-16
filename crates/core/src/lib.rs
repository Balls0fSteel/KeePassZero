//! The KeePassZero model: a [`Vault`] built from an opened KDBX document, edited (M2),
//! merged and saved back losslessly.
//!
//! No I/O (D6): the caller passes bytes in and, where needed, the current time.
//!
//! Losslessness (D4): every element of the document lands either in a typed field or in the
//! `unknown` list of the object that contains it (see [`model`]). [`Vault::to_document`]
//! rebuilds the tree from the model; tests compare it with the input.

#![forbid(unsafe_code)]

pub mod model;
pub mod snapshot;
pub mod time;
pub mod uuid;
pub mod vault;
mod xmlutil;

mod edit;
mod merge;
mod save;
#[allow(dead_code)] // M2 skeleton: used by edit, save and merge as they are filled in
mod tree;

#[cfg(test)]
mod edit_tests;
#[cfg(test)]
mod merge_tests;
#[cfg(test)]
mod save_tests;
#[cfg(test)]
mod tests;

pub use edit::{Deletion, EntryChange, NewDatabase};
pub use merge::MergeReport;
pub use model::{Attachment, Entry, Field, Group, Meta};
pub use save::{SaveError, VaultSaveOptions};
pub use snapshot::{EntrySnapshot, GroupSnapshot};
pub use time::{Time, Timestamp};
pub use tree::{EditError, FieldValue};
pub use uuid::Uuid;
pub use vault::{Counts, EntryItem, GroupItem, Info, Vault};
