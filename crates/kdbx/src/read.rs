//! Opening a database: header, key, KDF, checks, decryption, decompression, XML.

use crate::blocks::{hmac_block_key, read_hashed_blocks, read_hmac_blocks};
use crate::budget::MemoryBudget;
use crate::crypto::cipher::Cipher;
use crate::crypto::inner_stream::InnerStream;
use crate::crypto::kdf::CancelToken;
use crate::derived::{CachedKey, DerivedKey};
use crate::error::{Damage, Error, Result};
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
    open_with_cache(bytes, key, &[], None).map(|o| o.kdbx)
}

/// [`open`] whose key derivation stops with [`Error::Cancelled`] once `cancel` is cancelled
/// (see [`crate::crypto::kdf::Kdf::transform_cancellable`]). A token cancelled before the
/// call returns `Cancelled` before any work.
pub fn open_cancellable(bytes: &[u8], key: &CompositeKey, cancel: &CancelToken) -> Result<Kdbx> {
    open_with_cache(bytes, key, &[], Some(cancel)).map(|o| o.kdbx)
}

/// What [`open_with_cache`] read, and the key it read it with.
pub struct Opened {
    pub kdbx: Kdbx,
    /// The file's KDF and the transformed key that opened it.
    pub key: DerivedKey,
    /// The KDF ran (no cached key fitted the file's KDF).
    pub kdf_ran: bool,
}

impl std::fmt::Debug for Opened {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Opened")
            .field("kdf_ran", &self.kdf_ran)
            .finish_non_exhaustive()
    }
}

/// [`open`] that also returns the transformed key, and skips the KDF when one of `cached`
/// has the fingerprint of the file's KDF (its transformed key is then used as it is: a
/// wrong one gives `WrongKey`, never a second try with `key`). Otherwise the KDF runs on
/// `key`, stopping with `Cancelled` once `cancel` is cancelled (a token cancelled before
/// the call returns `Cancelled` before any work).
pub fn open_with_cache(
    bytes: &[u8],
    key: &CompositeKey,
    cached: &[CachedKey<'_>],
    cancel: Option<&CancelToken>,
) -> Result<Opened> {
    if let Some(c) = cancel {
        c.check()?;
    }
    let src = KeySource { key, cached, cancel };
    let header = OuterHeader::parse(bytes)?;
    let (kdbx, key, kdf_ran) = if header.version.major >= 4 {
        open4(bytes, header, &src)?
    } else {
        open3(bytes, header, &src)?
    };
    Ok(Opened { kdbx, key, kdf_ran })
}

struct KeySource<'a> {
    key: &'a CompositeKey,
    cached: &'a [CachedKey<'a>],
    cancel: Option<&'a CancelToken>,
}

fn sha256(parts: &[&[u8]]) -> Zeroizing<[u8; 32]> {
    let mut h = Sha256::new();
    for p in parts {
        h.update(p);
    }
    Zeroizing::new(h.finalize().into())
}

/// The transformed key for the header's KDF: a cached one with the same fingerprint, or
/// the KDF run on the composite key. `true` when the KDF ran.
fn transformed_key(header: &OuterHeader, src: &KeySource<'_>) -> Result<(DerivedKey, bool)> {
    let fingerprint = header.kdf.fingerprint();
    if let Some(c) = src.cached.iter().find(|c| *c.fingerprint == fingerprint) {
        let key = DerivedKey {
            kdf: header.kdf.clone(),
            transformed: c.transformed.clone(),
            from_empty: src.key.is_empty(),
        };
        return Ok((key, false));
    }
    Ok((DerivedKey::derive(header.kdf.clone(), src.key, src.cancel)?, true))
}

type ReadOutcome = (Kdbx, DerivedKey, bool);

fn open4(bytes: &[u8], header: OuterHeader, src: &KeySource<'_>) -> Result<ReadOutcome> {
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

    let (derived, kdf_ran) = transformed_key(&header, src)?;
    let transformed = derived.transformed();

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

    let mut budget = MemoryBudget::default();
    let ciphertext = read_hmac_blocks(body, &base)?;
    budget.charge(ciphertext.len())?;
    let cipher_key = sha256(&[&header.master_seed, transformed.as_slice()]);
    budget.charge(ciphertext.len())?;
    let plain = header.cipher.decrypt(&cipher_key, &header.iv, &ciphertext)?;
    budget.release(ciphertext.len());
    drop(ciphertext);
    drop(cipher_key);

    let plain_len = plain.len();
    let payload = decompress(plain, header.compression, &mut budget)?;
    // `plain` is gone when it was compressed (the payload is a new buffer); else the same.
    if header.compression == Compression::Gzip {
        budget.release(plain_len);
    }
    let (inner, used) = InnerHeader::parse(payload.as_bytes())?;
    let mut stream = InnerStream::new(inner.stream, inner.stream_key.as_bytes())?;
    let xml = payload
        .as_bytes()
        .get(used..)
        .ok_or(Error::damaged("inner header: truncated"))?;
    let key = crate::secret::SessionKey::new()?;
    // The inner header's binaries were copied out of the payload: held next to it while the
    // XML is parsed, so charge them too (the attachments' bytes are most of that header).
    budget.charge(used)?;
    let base = budget.used();
    let document = crate::xml::parse_budgeted(xml, &mut stream, &key, &mut budget)?;
    budget.release(base);
    drop(payload);
    // `budget` now holds the tree alone; `Document::approx_bytes` recomputes that figure for
    // `kpz-core`, which charges the model built from it against the same limit.
    let kdbx = Kdbx {
        header,
        inner_header: Some(inner),
        document,
    };
    Ok((kdbx, derived, kdf_ran))
}

fn open3(bytes: &[u8], header: OuterHeader, src: &KeySource<'_>) -> Result<ReadOutcome> {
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

    // Too short to hold the start bytes (and, for CBC, a padding block), or not whole CBC
    // blocks: truncation, found before the KDF and never reported as a wrong key.
    let is_cbc = !matches!(header.cipher, Cipher::ChaCha20);
    let min = if is_cbc {
        start_bytes.len() + 16
    } else {
        start_bytes.len()
    };
    if ciphertext.len() < min || (is_cbc && ciphertext.len() % 16 != 0) {
        return Err(Error::damaged("payload: truncated"));
    }

    let (derived, kdf_ran) = transformed_key(&header, src)?;
    let mut budget = MemoryBudget::default();
    budget.charge(ciphertext.len())?;
    let cipher_key = sha256(&[&header.master_seed, derived.transformed().as_slice()]);
    // Without a MAC, a bad padding is how a wrong key shows up.
    let plain = match header.cipher.decrypt(&cipher_key, &header.iv, ciphertext) {
        Ok(p) => p,
        Err(Error::Damaged(Damage("padding"))) => return Err(Error::WrongKey),
        Err(e) => return Err(e),
    };
    drop(cipher_key);

    let plain = plain.as_bytes();
    let (check, blocks) = plain.split_at_checked(start_bytes.len()).ok_or(Error::WrongKey)?;
    if check != start_bytes {
        return Err(Error::WrongKey);
    }
    budget.charge(blocks.len())?;
    let unhashed = read_hashed_blocks(blocks)?;
    let payload = decompress(unhashed, header.compression, &mut budget)?;

    let mut stream = InnerStream::new(*stream_kind, stream_key.as_bytes())?;
    let key = crate::secret::SessionKey::new()?;
    // What the buffers above hold is freed when this function returns; only the tree stays.
    let base = budget.used();
    let document = crate::xml::parse_budgeted(payload.as_bytes(), &mut stream, &key, &mut budget)?;
    budget.release(base);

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

    let kdbx = Kdbx {
        header,
        inner_header: None,
        document,
    };
    Ok((kdbx, derived, kdf_ran))
}

/// Gunzip when the header says so. Sizes stored in the stream are never trusted: output
/// grows by doubling, never beyond [`MAX_PAYLOAD`] or the `budget`, and every outgrown
/// buffer is wiped before it is freed, so no copy of the plaintext is left behind. The
/// caller releases the input's charge when it drops the input.
fn decompress(data: SecretBytes, compression: Compression, budget: &mut MemoryBudget) -> Result<SecretBytes> {
    match compression {
        Compression::None => Ok(data),
        Compression::Gzip => gunzip_budgeted(data.as_bytes(), MAX_PAYLOAD, budget),
    }
}

/// Decompress gzip into a buffer that is wiped when it grows or drops; more than `limit`
/// bytes is [`Error::LimitExceeded`], a bad stream [`Error::Damaged`].
pub fn gunzip(data: &[u8], limit: usize) -> Result<SecretBytes> {
    gunzip_budgeted(data, limit, &mut MemoryBudget::new(usize::MAX))
}

/// [`gunzip`] charging every byte of output to `budget` (`LimitExceeded("memory")` when it
/// runs out, with the output so far released again).
pub fn gunzip_budgeted(data: &[u8], limit: usize, budget: &mut MemoryBudget) -> Result<SecretBytes> {
    let before = budget.used();
    let r = gunzip_inner(data, limit, budget);
    if r.is_err() {
        budget.release(budget.used().saturating_sub(before));
    }
    r
}

fn gunzip_inner(data: &[u8], limit: usize, budget: &mut MemoryBudget) -> Result<SecretBytes> {
    let mut decoder = flate2::read::GzDecoder::new(data);
    // Nothing is allocated before it is charged: the buffer grows by doubling (never beyond
    // `limit`), and each growth charges the NEW capacity first. `reserved` is what the budget
    // holds for the buffer; the unused part is given back at the end.
    let mut out = SecretBytes::new(Vec::new());
    let mut reserved = 0usize;
    let mut chunk = Zeroizing::new([0u8; 64 * 1024]);
    loop {
        let n = decoder
            .read(chunk.as_mut_slice())
            .map_err(|_| Error::damaged("gzip"))?;
        let len = out.len();
        if n == 0 {
            budget.release(reserved.saturating_sub(len));
            return Ok(out);
        }
        if len.saturating_add(n) > limit {
            budget.release(reserved);
            return Err(Error::LimitExceeded("payload"));
        }
        if len + n > reserved {
            let wanted = (len + n)
                .max(len.saturating_mul(2))
                .max(4096)
                .min(limit)
                .max(len + n);
            if let Err(e) = budget.charge(wanted - reserved) {
                budget.release(reserved);
                return Err(e);
            }
            // Grow by hand: copy into a larger buffer and let the old one be wiped on drop.
            let mut bigger = Vec::with_capacity(wanted);
            bigger.extend_from_slice(out.as_bytes());
            out = SecretBytes::new(bigger);
            reserved = wanted;
        }
        out.as_mut_vec()
            .extend_from_slice(chunk.get(..n).unwrap_or_default());
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used, clippy::indexing_slicing)]
mod tests {
    use super::*;
    use std::io::Write;

    fn gzip(data: &[u8]) -> Vec<u8> {
        let mut e = flate2::write::GzEncoder::new(Vec::new(), flate2::Compression::default());
        e.write_all(data).unwrap();
        e.finish().unwrap()
    }

    #[test]
    fn gunzip_round_trip_and_empty() {
        let data: Vec<u8> = (0..300_000u32).map(|i| (i % 251) as u8).collect();
        assert_eq!(
            gunzip(&gzip(&data), MAX_PAYLOAD).unwrap().as_bytes(),
            data.as_slice()
        );
        assert!(gunzip(&gzip(b""), MAX_PAYLOAD).unwrap().is_empty());
    }

    #[test]
    fn gunzip_stops_at_the_limit() {
        // A small stream that expands far past the limit: refused, without growing past it.
        let bomb = gzip(&vec![0u8; 4 << 20]);
        assert_eq!(
            gunzip(&bomb, 1 << 20).unwrap_err(),
            Error::LimitExceeded("payload")
        );
        assert_eq!(gunzip(&bomb, 4 << 20).unwrap().len(), 4 << 20);
    }

    #[test]
    fn gunzip_bomb_past_the_budget_is_refused() {
        // 32 MiB of zeros in a few KiB, against an 8 MiB budget.
        let bomb = gzip(&vec![0u8; 32 << 20]);
        assert!(bomb.len() < 1 << 16);
        let mut budget = MemoryBudget::new(8 << 20);
        assert_eq!(
            gunzip_budgeted(&bomb, MAX_PAYLOAD, &mut budget).unwrap_err(),
            Error::LimitExceeded("memory")
        );
        assert_eq!(budget.used(), 0, "a refused stream releases its charge");
        // The same stream fits a budget that holds it, and is charged for what it made.
        let mut roomy = MemoryBudget::new(64 << 20);
        assert_eq!(
            gunzip_budgeted(&bomb, MAX_PAYLOAD, &mut roomy).unwrap().len(),
            32 << 20
        );
        assert_eq!(roomy.used(), 32 << 20);
    }

    #[test]
    fn gunzip_charges_before_it_allocates() {
        // Incompressible input is about as large as its output; a budget below the output
        // refuses it at the first growth, and what the stream held is given back.
        let mut x = 0x2545_f491u32;
        let data: Vec<u8> = (0..200_000)
            .map(|_| {
                x ^= x << 13;
                x ^= x >> 17;
                x ^= x << 5;
                x.to_le_bytes()[0]
            })
            .collect();
        let gz = gzip(&data);
        let mut tight = MemoryBudget::new(1000);
        assert_eq!(
            gunzip_budgeted(&gz, MAX_PAYLOAD, &mut tight).unwrap_err(),
            Error::LimitExceeded("memory")
        );
        assert_eq!(tight.used(), 0);
        // A budget that holds the output succeeds and ends charged for exactly the output.
        let mut roomy = MemoryBudget::new(1 << 20);
        assert_eq!(
            gunzip_budgeted(&gz, MAX_PAYLOAD, &mut roomy).unwrap().len(),
            data.len()
        );
        assert_eq!(roomy.used(), data.len());
    }

    #[test]
    fn gunzip_takes_a_small_limit() {
        let mut e = flate2::write::GzEncoder::new(Vec::new(), flate2::Compression::default());
        std::io::Write::write_all(&mut e, &[7u8; 100]).unwrap();
        let gz = e.finish().unwrap();
        assert_eq!(gunzip(&gz, 100).unwrap().len(), 100);
        assert!(matches!(gunzip(&gz, 99), Err(Error::LimitExceeded(_))));
    }

    #[test]
    fn gunzip_rejects_garbage() {
        assert_eq!(
            gunzip(b"not gzip", MAX_PAYLOAD).unwrap_err(),
            Error::damaged("gzip")
        );
    }
}
