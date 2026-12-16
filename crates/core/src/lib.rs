//! The KeePassZero model. M1: a read-only `Vault` built from an opened KDBX document.
//!
//! No I/O (D6): the caller passes bytes in and, where needed, the current time.

#![forbid(unsafe_code)]

pub mod vault;

pub use vault::Vault;
