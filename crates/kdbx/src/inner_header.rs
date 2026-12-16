//! KDBX 4 inner header: inner stream kind and key, then binaries (attachments).

use crate::crypto::inner_stream::InnerStreamKind;
use crate::error::Result;
use crate::secret::SecretBytes;

#[derive(Debug, Clone)]
pub struct Binary {
    /// Flags byte as stored; bit 0 means "protect in memory".
    pub flags: u8,
    pub data: SecretBytes,
}

impl Binary {
    pub fn protected(&self) -> bool {
        self.flags & 1 != 0
    }
}

#[derive(Debug, Clone)]
pub struct InnerHeader {
    pub stream: InnerStreamKind,
    pub stream_key: SecretBytes,
    /// In file order; entries refer to them by index.
    pub binaries: Vec<Binary>,
    /// Records with ids we do not know, in file order.
    pub unknown: Vec<(u8, Vec<u8>)>,
}

impl InnerHeader {
    /// Parse from the start of the decrypted, decompressed payload. Returns the header and
    /// the number of bytes it occupied; the XML follows.
    pub fn parse(bytes: &[u8]) -> Result<(Self, usize)> {
        let _ = bytes;
        todo!("worker: container")
    }
}
