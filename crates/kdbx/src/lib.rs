//! KDBX container format: outer header, key composition, KDFs, ciphers, block streams,
//! compression, inner header, inner random stream and the XML document.
//!
//! Bytes in, bytes out (D6): nothing here touches files, the network or the clock.
//! Errors never carry secret content (AGENTS.md, rule 4).

#![forbid(unsafe_code)]

pub mod blocks;
pub mod budget;
pub mod crypto;
pub mod derived;
pub mod error;
pub mod header;
pub mod inner_header;
pub mod keys;
pub mod limits;
mod read;
pub mod secret;
pub mod variant;
pub mod write;
pub mod xml;

pub use budget::MemoryBudget;
pub use crypto::kdf::{CancelToken, argon2_worker_running};
pub use derived::{CachedKey, DerivedKey};
pub use error::{Damage, Error, Result, Unsupported};
pub use keys::CompositeKey;
pub use read::{Kdbx, Opened, gunzip, gunzip_budgeted, open, open_cancellable, open_with_cache, read_header};
pub use write::{SaveOptions, save, save_cancellable, save_derived};
