//! Composite key: password, key file and further providers, each reduced to 32 bytes and
//! hashed together in that fixed order.

use crate::error::Result;
use crate::secret::Key32;

/// The credentials that open a database. Holds only hashed parts, never the password text.
#[derive(Default)]
pub struct CompositeKey {
    password: Option<Key32>,
    key_file: Option<Key32>,
    extra: Vec<Key32>,
}

impl CompositeKey {
    pub fn new() -> Self {
        Self::default()
    }

    /// Password as entered: UTF-8 bytes, no normalization.
    pub fn with_password(mut self, password: &[u8]) -> Self {
        self.password = Some(password_part(password));
        self
    }

    /// Key file contents in any form other apps accept (see [`key_file_part`]).
    pub fn with_key_file(mut self, bytes: &[u8]) -> Result<Self> {
        self.key_file = Some(key_file_part(bytes)?);
        Ok(self)
    }

    /// A further 32-byte part (e.g. a hardware-key response, M7), appended after the others.
    pub fn with_part(mut self, part: Key32) -> Self {
        self.extra.push(part);
        self
    }

    pub fn is_empty(&self) -> bool {
        self.password.is_none() && self.key_file.is_none() && self.extra.is_empty()
    }

    /// SHA-256 over the parts in order: password, key file, extra.
    pub fn compose(&self) -> Key32 {
        let _ = (&self.password, &self.key_file, &self.extra);
        todo!("worker: crypto")
    }
}

impl std::fmt::Debug for CompositeKey {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("CompositeKey")
            .field("password", &self.password.is_some())
            .field("key_file", &self.key_file.is_some())
            .field("extra", &self.extra.len())
            .finish()
    }
}

/// SHA-256 of the password bytes.
pub fn password_part(password: &[u8]) -> Key32 {
    let _ = password;
    todo!("worker: crypto")
}

/// Key-file forms: XML version 1.0 (base64 key), XML version 2.0 (hex key with check hash),
/// exactly 32 raw bytes, exactly 64 hex characters, anything else hashed with SHA-256.
/// An XML 2.0 file whose hash does not match gives `InvalidKeyFile`.
pub fn key_file_part(bytes: &[u8]) -> Result<Key32> {
    let _ = bytes;
    todo!("worker: crypto")
}
