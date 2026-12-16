//! Variant dictionary (KDBX 4): typed key/value records used for KDF parameters and public
//! custom data. Order and unknown types are kept so a save can write them back (D4).

use crate::error::Result;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum VariantValue {
    U32(u32),
    U64(u64),
    Bool(bool),
    I32(i32),
    I64(i64),
    String(String),
    Bytes(Vec<u8>),
    /// A type id we do not know, kept with its raw data.
    Unknown {
        kind: u8,
        data: Vec<u8>,
    },
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct VariantDictionary {
    /// Format version as stored (the high byte is the major version).
    pub version: u16,
    /// Items in file order.
    pub items: Vec<(String, VariantValue)>,
}

impl VariantDictionary {
    /// Parse a whole dictionary. Rejects an unknown major version, truncation, a missing
    /// end marker, and lengths beyond [`crate::limits::MAX_HEADER_FIELD`].
    pub fn parse(bytes: &[u8]) -> Result<Self> {
        let _ = bytes;
        todo!("worker: container")
    }

    pub fn get(&self, key: &str) -> Option<&VariantValue> {
        self.items.iter().find(|(k, _)| k == key).map(|(_, v)| v)
    }
}
