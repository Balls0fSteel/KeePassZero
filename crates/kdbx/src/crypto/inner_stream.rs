//! Inner random stream that protects field values inside the XML (KDBX 3.1: Salsa20 or
//! ChaCha20 per header; KDBX 4: per inner header). Values are XORed in document order.

use crate::error::Result;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum InnerStreamKind {
    /// Id 0: values are stored unprotected.
    None,
    /// Id 2.
    Salsa20,
    /// Id 3.
    ChaCha20,
}

impl InnerStreamKind {
    /// Id 1 (ArcFour) and unknown ids give `Unsupported::InnerStream`.
    pub fn from_id(id: u32) -> Result<Self> {
        let _ = id;
        todo!("worker: crypto")
    }

    pub fn id(self) -> u32 {
        match self {
            InnerStreamKind::None => 0,
            InnerStreamKind::Salsa20 => 2,
            InnerStreamKind::ChaCha20 => 3,
        }
    }
}

/// Keystream state. Each call to [`InnerStream::apply`] continues where the last one ended.
pub struct InnerStream {
    _private: (),
}

impl InnerStream {
    /// `key` is the protected stream key from the header (3.1) or inner header (4.x).
    pub fn new(kind: InnerStreamKind, key: &[u8]) -> Result<Self> {
        let _ = (kind, key);
        todo!("worker: crypto")
    }

    /// XOR the next `buf.len()` keystream bytes into `buf` (decrypts and encrypts alike).
    pub fn apply(&mut self, buf: &mut [u8]) {
        let _ = buf;
        todo!("worker: crypto")
    }
}

impl std::fmt::Debug for InnerStream {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("InnerStream(<redacted>)")
    }
}
