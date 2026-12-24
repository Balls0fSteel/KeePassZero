//! Keyed fingerprints: compare secret values for equality without keeping them.

use hmac::{Hmac, KeyInit, Mac};
use kpz_kdbx::crypto::random;
use sha2::Sha256;
use zeroize::Zeroizing;

/// Makes fingerprints under a random key that lives as long as this value. Equal inputs give
/// equal fingerprints; a fingerprint says nothing about its input without the key.
pub(crate) struct Fingerprints {
    key: Zeroizing<[u8; 32]>,
}

impl Fingerprints {
    pub(crate) fn new() -> kpz_kdbx::Result<Self> {
        Ok(Fingerprints {
            key: Zeroizing::new(random::bytes::<32>()?),
        })
    }

    /// The fingerprint of a list of parts. Each part's length goes in, so moving a byte from
    /// one part to the next changes the result.
    pub(crate) fn of<'a>(&self, parts: impl IntoIterator<Item = &'a [u8]>) -> [u8; 32] {
        // HMAC takes a key of any length; the empty result of an impossible error is unused.
        let Ok(mut mac) = Hmac::<Sha256>::new_from_slice(self.key.as_ref()) else {
            return [0; 32];
        };
        for p in parts {
            mac.update(&(p.len() as u64).to_le_bytes());
            mac.update(p);
        }
        mac.finalize().into_bytes().into()
    }
}
