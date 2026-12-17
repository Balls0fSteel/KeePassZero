//! Saving a database: always KDBX 4.1 (KDBX.md, compatibility matrix).
//!
//! Every save generates a fresh master seed, encryption IV and inner-stream key (ChaCha20).
//! The KDF seed is renewed unless [`SaveOptions::renew_kdf_seed`] is off. Unknown outer and
//! inner header records, public custom data and unknown `KdfParameters` items are written
//! back (D4).

use crate::blocks::{SecretSink, hmac_block_key, write_hmac_blocks};
use crate::crypto::inner_stream::{InnerStream, InnerStreamKind};
use crate::crypto::kdf::CancelToken;
use crate::crypto::random;
use crate::derived::DerivedKey;
use crate::error::{Error, Result};
use crate::header::Compression;
use crate::inner_header::InnerHeader;
use crate::keys::CompositeKey;
use crate::read::Kdbx;
use crate::secret::SecretBytes;
use hmac::{Hmac, KeyInit, Mac};
use sha2::{Digest, Sha256, Sha512};
use std::io::Write as _;
use zeroize::Zeroizing;

/// Choices a save makes.
#[derive(Debug, Clone)]
pub struct SaveOptions {
    /// Generate a new KDF seed (salt) on this save. Default on; see BACKLOG.md "Renewing
    /// the KDF seed on save".
    pub renew_kdf_seed: bool,
}

impl Default for SaveOptions {
    fn default() -> Self {
        SaveOptions { renew_kdf_seed: true }
    }
}

/// Serialize `kdbx` as KDBX 4.1 encrypted with `key`.
///
/// `kdbx.header` gives cipher, compression, KDF (and its `kdf_parameters` dictionary when
/// read from a KDBX 4 file), public custom data and unknown records; its version, seeds
/// and IV are ignored (always 4.1, always fresh). `kdbx.inner_header` gives the binaries
/// and unknown inner records (its stream kind and key are ignored: always a fresh ChaCha20
/// key); `None` means no binaries. `kdbx.document` must already be in KDBX 4 form (times,
/// binary references); values held as `Value::Protected`/`ProtectedBytes` are written
/// protected.
pub fn save(kdbx: &Kdbx, key: &CompositeKey, options: &SaveOptions) -> Result<Vec<u8>> {
    save_with(kdbx, key, options, None)
}

/// [`save`] whose key derivation stops with [`Error::Cancelled`] once `cancel` is cancelled
/// (see [`crate::crypto::kdf::Kdf::transform_cancellable`]).
pub fn save_cancellable(
    kdbx: &Kdbx,
    key: &CompositeKey,
    options: &SaveOptions,
    cancel: &CancelToken,
) -> Result<Vec<u8>> {
    cancel.check()?;
    save_with(kdbx, key, options, Some(cancel))
}

fn save_with(
    kdbx: &Kdbx,
    key: &CompositeKey,
    options: &SaveOptions,
    cancel: Option<&CancelToken>,
) -> Result<Vec<u8>> {
    // An empty composite key is SHA-256 of nothing: anyone could open the file.
    if key.is_empty() {
        return Err(Error::NoCredentials);
    }
    let mut kdf = kdbx.header.kdf.clone();
    if options.renew_kdf_seed {
        kdf.renew_seed()?;
    }
    kdf.check()?;
    let derived = DerivedKey::derive(kdf, key, cancel)?;
    save_derived(kdbx, &derived)
}

/// [`save`] with a key derived beforehand ([`DerivedKey::derive`]): the file gets that
/// key's KDF (seed included, as it is) instead of `kdbx.header.kdf`, and no KDF runs. So
/// the slow part can run first, without holding anything the save needs. A key derived
/// from an empty composite key gives `NoCredentials`.
pub fn save_derived(kdbx: &Kdbx, key: &DerivedKey) -> Result<Vec<u8>> {
    if key.from_empty {
        return Err(Error::NoCredentials);
    }
    let header = &kdbx.header;

    // Fresh randomness on every save; nothing is taken over from the file that was read.
    let master_seed = random::bytes::<32>()?;
    let iv = {
        let mut iv = vec![0u8; header.cipher.iv_len()];
        random::fill(&mut iv)?;
        iv
    };
    let stream_key = random::secret::<64>()?;

    let kdf = key.kdf();
    kdf.check()?;
    let kdf_dict = kdf.to_variant(header.kdf_parameters.as_ref());

    let header_bytes = header.to_bytes_kdbx41(&master_seed, &iv, &kdf_dict)?;

    // Payload: inner header, then the XML with its protected values.
    let mut stream = InnerStream::new(InnerStreamKind::ChaCha20, stream_key.as_slice())?;
    let mut payload = SecretSink::default();
    if let Some(inner) = &kdbx.inner_header {
        inner.write_into(&mut payload, stream_key.as_slice())?;
    } else {
        InnerHeader {
            stream: InnerStreamKind::ChaCha20,
            stream_key: SecretBytes::default(),
            binaries: Vec::new(),
            unknown: Vec::new(),
        }
        .write_into(&mut payload, stream_key.as_slice())?;
    }
    drop(stream_key);
    // The XML writer returns its own buffer (wiped on drop), copied in once.
    let xml = crate::xml::write(&kdbx.document, &mut stream)?;
    payload.extend_from_slice(&xml);
    drop(xml);
    if payload.overflowed() {
        return Err(Error::LimitExceeded("payload"));
    }
    let payload = payload.finish()?;

    let body: Zeroizing<Vec<u8>> = match header.compression {
        Compression::None => payload,
        Compression::Gzip => {
            let mut enc = flate2::write::GzEncoder::new(
                SecretSink::with_capacity(payload.len() / 2 + 1024),
                flate2::Compression::default(),
            );
            enc.write_all(&payload)
                .map_err(|_| Error::LimitExceeded("payload"))?;
            drop(payload);
            enc.finish()
                .map_err(|_| Error::LimitExceeded("payload"))?
                .finish()?
        }
    };

    // Keys: HMAC base key and cipher key from the transformed key (as the reader derives
    // them).
    let transformed = key.transformed();
    let mut h = Sha512::new();
    h.update(master_seed);
    h.update(transformed.as_slice());
    h.update([1u8]);
    let base: Zeroizing<[u8; 64]> = Zeroizing::new(h.finalize().into());
    let mut h = Sha256::new();
    h.update(master_seed);
    h.update(transformed.as_slice());
    let cipher_key: Zeroizing<[u8; 32]> = Zeroizing::new(h.finalize().into());

    let ciphertext = header.cipher.encrypt(&cipher_key, &iv, &body)?;
    drop(body);
    drop(cipher_key);
    let blocks = write_hmac_blocks(&ciphertext, &base)?;
    drop(ciphertext);

    let header_key = hmac_block_key(&base, u64::MAX);
    let mut mac = <Hmac<Sha256> as KeyInit>::new_from_slice(header_key.as_slice())
        .map_err(|_| Error::damaged("header hmac"))?;
    mac.update(&header_bytes);

    let mut out = Vec::with_capacity(header_bytes.len() + 64 + blocks.len());
    out.extend_from_slice(&header_bytes);
    out.extend_from_slice(&Sha256::digest(&header_bytes));
    out.extend_from_slice(&mac.finalize().into_bytes());
    out.extend_from_slice(&blocks);
    Ok(out)
}
