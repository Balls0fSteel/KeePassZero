//! Opening a database: header, key, KDF, checks, decryption, decompression, XML.

use crate::error::Result;
use crate::header::OuterHeader;
use crate::inner_header::InnerHeader;
use crate::keys::CompositeKey;
use crate::xml::Document;

/// An opened database: everything a save will need to write it back (D4).
#[derive(Debug)]
pub struct Kdbx {
    pub header: OuterHeader,
    /// KDBX 4 only. KDBX 3.1 keeps binaries in `Meta/Binaries` of the XML.
    pub inner_header: Option<InnerHeader>,
    pub document: Document,
}

/// Parse only the outer header, without credentials (for `kpz info`).
pub fn read_header(bytes: &[u8]) -> Result<OuterHeader> {
    OuterHeader::parse(bytes)
}

/// Open a KDBX 3.1 or 4.x database.
///
/// KDBX 4: header SHA-256 (`Damaged`), then header HMAC (`WrongKey`), then HMAC blocks,
/// decrypt, gunzip, inner header, XML. KDBX 3.1: decrypt (padding failure is `WrongKey`),
/// stream start bytes (`WrongKey`), hashed blocks, gunzip, XML; the header hash stored in
/// `Meta/HeaderHash` is checked when present (`Damaged`).
pub fn open(bytes: &[u8], key: &CompositeKey) -> Result<Kdbx> {
    let _ = (bytes, key);
    todo!("worker: container")
}
