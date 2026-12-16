//! Opening a database: header, key, KDF, checks, decryption, decompression, XML.

use crate::blocks::{hmac_block_key, read_hashed_blocks, read_hmac_blocks};
use crate::crypto::cipher::Cipher;
use crate::crypto::inner_stream::InnerStream;
use crate::error::{Error, Result};
use crate::header::{Compression, OuterHeader};
use crate::inner_header::InnerHeader;
use crate::keys::CompositeKey;
use crate::limits::MAX_PAYLOAD;
use crate::secret::SecretBytes;
use crate::xml::Document;
use base64::Engine as _;
use base64::engine::general_purpose::STANDARD;
use hmac::{Hmac, KeyInit, Mac};
use sha2::{Digest, Sha256, Sha512};
use std::io::Read;
use zeroize::Zeroizing;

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
    let header = OuterHeader::parse(bytes)?;
    if header.version.major >= 4 {
        open4(bytes, key, header)
    } else {
        open3(bytes, key, header)
    }
}

fn sha256(parts: &[&[u8]]) -> Zeroizing<[u8; 32]> {
    let mut h = Sha256::new();
    for p in parts {
        h.update(p);
    }
    Zeroizing::new(h.finalize().into())
}

/// Composite key -> transformed key through the header's KDF.
fn transformed_key(header: &OuterHeader, key: &CompositeKey) -> Result<Zeroizing<[u8; 32]>> {
    let composite = key.compose();
    header.kdf.transform(&composite)
}

fn open4(bytes: &[u8], key: &CompositeKey, header: OuterHeader) -> Result<Kdbx> {
    let header_bytes = bytes
        .get(..header.header_len)
        .ok_or(Error::damaged("header: truncated"))?;
    let stored_hash = bytes
        .get(header.header_len..header.header_len + 32)
        .ok_or(Error::damaged("header hash: truncated"))?;
    let stored_hmac = bytes
        .get(header.header_len + 32..header.header_len + 64)
        .ok_or(Error::damaged("header hmac: truncated"))?;
    let body = bytes
        .get(header.header_len + 64..)
        .ok_or(Error::damaged("payload: truncated"))?;

    // The plain hash only detects damage, so it is checked first.
    if sha256(&[header_bytes]).as_slice() != stored_hash {
        return Err(Error::damaged("header hash"));
    }

    let transformed = transformed_key(&header, key)?;

    // Base HMAC key: SHA-512(master seed || transformed key || 0x01).
    let mut h = Sha512::new();
    h.update(&header.master_seed);
    h.update(transformed.as_slice());
    h.update([1u8]);
    let base: Zeroizing<[u8; 64]> = Zeroizing::new(h.finalize().into());

    // The header HMAC proves the credentials; a mismatch means a wrong key.
    let header_key = hmac_block_key(&base, u64::MAX);
    let mut mac = <Hmac<Sha256> as KeyInit>::new_from_slice(header_key.as_slice())
        .map_err(|_| Error::damaged("header hmac"))?;
    mac.update(header_bytes);
    mac.verify_slice(stored_hmac).map_err(|_| Error::WrongKey)?;

    let ciphertext = read_hmac_blocks(body, &base)?;
    let cipher_key = sha256(&[&header.master_seed, transformed.as_slice()]);
    drop(transformed);
    let plain = header.cipher.decrypt(&cipher_key, &header.iv, &ciphertext)?;
    drop(ciphertext);
    drop(cipher_key);

    let payload = decompress(plain, header.compression)?;
    let (inner, used) = InnerHeader::parse(payload.as_bytes())?;
    let mut stream = InnerStream::new(inner.stream, inner.stream_key.as_bytes())?;
    let xml = payload
        .as_bytes()
        .get(used..)
        .ok_or(Error::damaged("inner header: truncated"))?;
    let document = crate::xml::parse(xml, &mut stream)?;
    Ok(Kdbx {
        header,
        inner_header: Some(inner),
        document,
    })
}

fn open3(bytes: &[u8], key: &CompositeKey, header: OuterHeader) -> Result<Kdbx> {
    let header_bytes = bytes
        .get(..header.header_len)
        .ok_or(Error::damaged("header: truncated"))?;
    let ciphertext = bytes
        .get(header.header_len..)
        .ok_or(Error::damaged("payload: truncated"))?;
    let start_bytes = header
        .stream_start_bytes
        .as_deref()
        .ok_or(Error::damaged("header: no stream start bytes"))?;
    let (stream_kind, stream_key) = header
        .inner_stream
        .as_ref()
        .ok_or(Error::damaged("header: no inner stream"))?;

    // CBC needs whole 16-byte blocks; anything else is truncation, not a wrong key.
    let is_cbc = !matches!(header.cipher, Cipher::ChaCha20);
    if ciphertext.is_empty() || (is_cbc && ciphertext.len() % 16 != 0) {
        return Err(Error::damaged("payload: truncated"));
    }

    let transformed = transformed_key(&header, key)?;
    let cipher_key = sha256(&[&header.master_seed, transformed.as_slice()]);
    drop(transformed);
    // Without a MAC, a bad padding is how a wrong key shows up.
    let plain = match header.cipher.decrypt(&cipher_key, &header.iv, ciphertext) {
        Ok(p) => p,
        Err(Error::Damaged(_)) => return Err(Error::WrongKey),
        Err(e) => return Err(e),
    };
    drop(cipher_key);

    let plain = plain.as_bytes();
    let (check, blocks) = plain.split_at_checked(start_bytes.len()).ok_or(Error::WrongKey)?;
    if check != start_bytes {
        return Err(Error::WrongKey);
    }
    let unhashed = read_hashed_blocks(blocks)?;
    let payload = decompress(unhashed, header.compression)?;

    let mut stream = InnerStream::new(*stream_kind, stream_key.as_bytes())?;
    let document = crate::xml::parse(payload.as_bytes(), &mut stream)?;

    // KDBX 3.1 repeats the header hash inside the XML.
    let stored = document
        .root
        .child("Meta")
        .and_then(|m| m.child("HeaderHash"))
        .and_then(|e| e.text())
        .filter(|t| !t.trim().is_empty());
    if let Some(text) = stored {
        let stored = STANDARD
            .decode(text.trim())
            .map_err(|_| Error::damaged("header hash"))?;
        if stored.as_slice() != sha256(&[header_bytes]).as_slice() {
            return Err(Error::damaged("header hash"));
        }
    }

    Ok(Kdbx {
        header,
        inner_header: None,
        document,
    })
}

/// Gunzip when the header says so. Output is capped at [`MAX_PAYLOAD`]; sizes stored in the
/// stream are never trusted. The result is held in wiped memory (a growing buffer may leave
/// freed, unwiped copies of earlier, smaller allocations: see SECURITY_DESIGN.md).
fn decompress(data: SecretBytes, compression: Compression) -> Result<SecretBytes> {
    match compression {
        Compression::None => Ok(data),
        Compression::Gzip => {
            let mut out = SecretBytes::default();
            let cap = u64::try_from(MAX_PAYLOAD)
                .map_err(|_| Error::LimitExceeded("payload"))?
                .saturating_add(1);
            flate2::read::GzDecoder::new(data.as_bytes())
                .take(cap)
                .read_to_end(out.as_mut_vec())
                .map_err(|_| Error::damaged("gzip"))?;
            if out.len() > MAX_PAYLOAD {
                return Err(Error::LimitExceeded("payload"));
            }
            Ok(out)
        }
    }
}
