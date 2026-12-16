//! The KeePassZero model. M1: a read-only [`Vault`] built from an opened KDBX document.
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

#[cfg(test)]
mod tests;

pub use model::{Attachment, Entry, Field, Group, Meta};
pub use snapshot::{EntrySnapshot, GroupSnapshot};
pub use time::{Time, Timestamp};
pub use uuid::Uuid;
pub use vault::{Counts, EntryItem, GroupItem, Info, Vault};
