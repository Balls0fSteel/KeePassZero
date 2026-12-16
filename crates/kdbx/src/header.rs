//! Signatures, version and outer header of KDBX 3.1 and 4.x.

use crate::crypto::cipher::Cipher;
use crate::crypto::inner_stream::InnerStreamKind;
use crate::crypto::kdf::Kdf;
use crate::error::Result;
use crate::secret::SecretBytes;
use crate::variant::VariantDictionary;

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub struct Version {
    pub major: u16,
    pub minor: u16,
}

impl std::fmt::Display for Version {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}.{}", self.major, self.minor)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Compression {
    None,
    Gzip,
}

/// The outer header. Fields that exist only in one major version are `Option`.
#[derive(Debug, Clone)]
pub struct OuterHeader {
    pub version: Version,
    pub cipher: Cipher,
    pub compression: Compression,
    pub master_seed: Vec<u8>,
    pub iv: Vec<u8>,
    /// KDBX 4: from `KdfParameters`. KDBX 3.1: AES-KDF from transform seed and rounds.
    pub kdf: Kdf,
    /// KDBX 4 only, kept verbatim.
    pub public_custom_data: Option<VariantDictionary>,
    /// KDBX 3.1 only.
    pub stream_start_bytes: Option<Vec<u8>>,
    /// KDBX 3.1 only: inner stream kind and key (KDBX 4 has them in the inner header).
    pub inner_stream: Option<(InnerStreamKind, SecretBytes)>,
    /// Records with ids we do not know (and the comment record), in file order.
    pub unknown: Vec<(u8, Vec<u8>)>,
    /// Length of the header bytes from the first signature through the end-of-header
    /// record: `bytes[..header_len]` is what the header hash and HMAC cover.
    pub header_len: usize,
}

impl OuterHeader {
    /// Parse signatures, version and header records. Gives `NotKdbx` for a foreign file,
    /// `Unsupported::Kdb` for KeePass 1.x, `Unsupported::Version` for KDBX < 3.1 or > 4.x,
    /// `Damaged` for truncation or a missing required record.
    pub fn parse(bytes: &[u8]) -> Result<Self> {
        let _ = bytes;
        todo!("worker: container")
    }
}
