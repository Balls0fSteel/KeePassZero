//! Key derivation: AES-KDF (KDBX 3.1 and 4), Argon2d and Argon2id (KDBX 4).

use crate::error::Result;
use crate::secret::{Key32, SecretBytes};
use crate::variant::VariantDictionary;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Argon2Kind {
    D,
    Id,
}

#[derive(Debug, Clone)]
pub enum Kdf {
    Aes {
        seed: [u8; 32],
        rounds: u64,
    },
    Argon2 {
        kind: Argon2Kind,
        salt: Vec<u8>,
        iterations: u64,
        /// Bytes, as stored in the file.
        memory: u64,
        parallelism: u32,
        version: u32,
        secret: Option<SecretBytes>,
        assoc: Option<Vec<u8>>,
    },
}

impl Kdf {
    /// Read the KDBX 4 `KdfParameters` dictionary. Unknown `$UUID` gives `Unsupported::Kdf`;
    /// parameters beyond [`crate::limits`] give `LimitExceeded` or `Unsupported::KdfParameter`.
    pub fn from_variant(dict: &VariantDictionary) -> Result<Self> {
        let _ = dict;
        todo!("worker: crypto")
    }

    /// Short human description for `kpz info`, e.g. "Argon2id, 64 MiB, 2 iterations, 2 lanes".
    pub fn describe(&self) -> String {
        todo!("worker: crypto")
    }

    /// Composite key -> transformed key. CPU and memory heavy; callers run it off the UI thread.
    pub fn transform(&self, composite: &Key32) -> Result<Key32> {
        let _ = composite;
        todo!("worker: crypto")
    }
}
