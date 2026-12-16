//! Saving a database: always KDBX 4.1 (KDBX.md, compatibility matrix).
//!
//! Every save generates a fresh master seed, encryption IV and inner-stream key (ChaCha20).
//! The KDF seed is renewed unless [`SaveOptions::renew_kdf_seed`] is off. Unknown outer and
//! inner header records, public custom data and unknown `KdfParameters` items are written
//! back (D4).

use crate::error::Result;
use crate::keys::CompositeKey;
use crate::read::Kdbx;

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
    let _ = (kdbx, key, options);
    unimplemented!("M2 writer")
}
