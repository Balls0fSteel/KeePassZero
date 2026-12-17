//! Transformed keys that outlive one open or save: the KDF's output together with the KDF
//! (seed and parameters) it came from.
//!
//! An open returns the [`DerivedKey`] it used, and takes [`CachedKey`]s from earlier
//! derivations: when the file's KDF has the same fingerprint ([`Kdf::fingerprint`]) as a
//! cached key, the open uses that key and skips the KDF. A save can take a derived key
//! made beforehand ([`crate::save_derived`]), so the slow part can run while nothing else
//! waits for it. Quick unlock (D13) stores a transformed key this way.

use crate::crypto::kdf::{CancelToken, Kdf};
use crate::error::Result;
use crate::keys::CompositeKey;
use crate::secret::Key32;

/// A transformed key and the KDF that made it. The key is wiped on drop; `Debug` shows
/// neither the key nor the KDF's seed.
pub struct DerivedKey {
    pub(crate) kdf: Kdf,
    pub(crate) transformed: Key32,
    /// Derived from an empty composite key: never saved with (anyone could open it).
    pub(crate) from_empty: bool,
}

impl DerivedKey {
    /// Run `kdf` on `key`. CPU and memory heavy: off the UI thread. With `cancel`, stops
    /// with `Cancelled` as [`Kdf::transform_cancellable`] does.
    pub fn derive(kdf: Kdf, key: &CompositeKey, cancel: Option<&CancelToken>) -> Result<Self> {
        let composite = key.compose();
        let transformed = match cancel {
            Some(c) => kdf.transform_cancellable(&composite, c)?,
            None => kdf.transform(&composite)?,
        };
        Ok(DerivedKey {
            kdf,
            transformed,
            from_empty: key.is_empty(),
        })
    }

    /// A key derived earlier. The caller vouches that `transformed` is what `kdf` gives
    /// for the composite key it will be used with; a save with a wrong one writes a file
    /// that key does not open.
    pub fn from_parts(kdf: Kdf, transformed: Key32) -> Self {
        DerivedKey {
            kdf,
            transformed,
            from_empty: false,
        }
    }

    pub fn kdf(&self) -> &Kdf {
        &self.kdf
    }

    pub fn transformed(&self) -> &Key32 {
        &self.transformed
    }

    /// The KDF's fingerprint ([`Kdf::fingerprint`]).
    pub fn fingerprint(&self) -> [u8; 32] {
        self.kdf.fingerprint()
    }
}

impl std::fmt::Debug for DerivedKey {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("DerivedKey").finish_non_exhaustive()
    }
}

/// A transformed key from an earlier derivation, offered to an open
/// ([`crate::open_with_cache`]): used instead of the KDF when the file's KDF has this
/// fingerprint.
#[derive(Clone, Copy)]
pub struct CachedKey<'a> {
    pub fingerprint: &'a [u8; 32],
    pub transformed: &'a Key32,
}

impl std::fmt::Debug for CachedKey<'_> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("CachedKey").finish_non_exhaustive()
    }
}
