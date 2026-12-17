//! Containers for secret bytes: zeroized on drop, redacted in `Debug`.

use std::fmt;
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};

use chacha20::cipher::{KeyIvInit, StreamCipher};
use zeroize::{Zeroize, Zeroizing};

use crate::crypto::random;
use crate::error::Result;

/// A 32-byte key, wiped on drop.
pub type Key32 = Zeroizing<[u8; 32]>;

/// A [`Key32`] holding a copy of `bytes`; `None` unless they are exactly 32 bytes.
pub fn key32(bytes: &[u8]) -> Option<Key32> {
    let mut key = Zeroizing::new([0u8; 32]);
    if bytes.len() != 32 {
        return None;
    }
    key.copy_from_slice(bytes);
    Some(key)
}

/// Secret bytes (decrypted payload, binaries, key material). Wiped on drop.
#[derive(Clone, Default, PartialEq, Eq)]
pub struct SecretBytes(Zeroizing<Vec<u8>>);

impl SecretBytes {
    pub fn new(bytes: Vec<u8>) -> Self {
        SecretBytes(Zeroizing::new(bytes))
    }
    pub fn as_bytes(&self) -> &[u8] {
        &self.0
    }
    pub fn as_mut_vec(&mut self) -> &mut Vec<u8> {
        &mut self.0
    }
    pub fn len(&self) -> usize {
        self.0.len()
    }
    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }
}

impl From<Vec<u8>> for SecretBytes {
    fn from(v: Vec<u8>) -> Self {
        SecretBytes::new(v)
    }
}

impl fmt::Debug for SecretBytes {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "SecretBytes(<{} bytes redacted>)", self.0.len())
    }
}

/// A secret UTF-8 string (a protected field value). Wiped on drop.
#[derive(Clone, Default, PartialEq, Eq)]
pub struct SecretString(Zeroizing<String>);

impl SecretString {
    pub fn new(s: String) -> Self {
        SecretString(Zeroizing::new(s))
    }
    pub fn as_str(&self) -> &str {
        &self.0
    }
    pub fn len(&self) -> usize {
        self.0.len()
    }
    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }
}

impl From<String> for SecretString {
    fn from(s: String) -> Self {
        SecretString::new(s)
    }
}

impl fmt::Debug for SecretString {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("SecretString(<redacted>)")
    }
}

/// Wipe a plain buffer in place (for temporaries that are not wrapped).
pub fn wipe(buf: &mut [u8]) {
    buf.zeroize();
}

// ---------------------------------------------------------------- text

/// Ordinary decrypted text (an unprotected field value, custom data, an element of
/// another app): not secret enough to seal, but wiped on drop like the rest of the
/// decrypted document. Derefs to `str`. `Debug` shows only the length.
#[derive(Clone, Default, PartialEq, Eq)]
pub struct Text(Zeroizing<String>);

impl Text {
    pub fn new(s: String) -> Self {
        Text(Zeroizing::new(s))
    }
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl std::ops::Deref for Text {
    type Target = str;
    fn deref(&self) -> &str {
        &self.0
    }
}

impl AsRef<str> for Text {
    fn as_ref(&self) -> &str {
        &self.0
    }
}

impl std::borrow::Borrow<str> for Text {
    fn borrow(&self) -> &str {
        &self.0
    }
}

impl From<String> for Text {
    fn from(s: String) -> Self {
        Text::new(s)
    }
}

impl From<&str> for Text {
    fn from(s: &str) -> Self {
        Text::new(s.to_owned())
    }
}

impl PartialEq<str> for Text {
    fn eq(&self, other: &str) -> bool {
        self.as_str() == other
    }
}

impl PartialEq<&str> for Text {
    fn eq(&self, other: &&str) -> bool {
        self.as_str() == *other
    }
}

impl fmt::Debug for Text {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "Text(<{} bytes redacted>)", self.0.len())
    }
}

// ---------------------------------------------------------------- sealing (D12)

/// The random key that seals secret values in RAM while a vault is open (D12).
///
/// Cloning shares the key (`Arc`); the key bytes are wiped when the last clone is
/// dropped. Every [`Sealed`] value holds a clone, so a sealed value can always be opened,
/// and a vault that drops its model (locking) drops the key with it. Two handles are the
/// same key when [`SessionKey::same`] says so; the bytes are never exposed.
#[derive(Clone)]
pub struct SessionKey(Arc<KeyInner>);

struct KeyInner {
    key: Key32,
    /// Next nonce. Each sealing takes a fresh one, so no nonce repeats under this key.
    next: AtomicU64,
}

impl SessionKey {
    /// A new random key from the OS generator.
    pub fn new() -> Result<Self> {
        Ok(SessionKey(Arc::new(KeyInner {
            key: random::secret::<32>()?,
            next: AtomicU64::new(0),
        })))
    }

    /// The same key (not merely equal bytes: the same handle).
    pub fn same(&self, other: &SessionKey) -> bool {
        Arc::ptr_eq(&self.0, &other.0)
    }

    fn nonce(&self) -> u64 {
        self.0.next.fetch_add(1, Ordering::Relaxed)
    }

    /// XOR the keystream for `nonce` into `buf` (seals and opens alike).
    fn apply(&self, nonce: u64, buf: &mut [u8]) {
        let mut iv = [0u8; 12];
        if let Some(tail) = iv.get_mut(4..) {
            tail.copy_from_slice(&nonce.to_le_bytes());
        }
        let key: &[u8; 32] = &self.0.key;
        let mut c = chacha20::ChaCha20::new(key.into(), (&iv).into());
        c.apply_keystream(buf);
    }
}

impl fmt::Debug for SessionKey {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("SessionKey(<redacted>)")
    }
}

/// A secret value held encrypted under a [`SessionKey`] (D12): ChaCha20 with a nonce that
/// is unique under that key. Only [`Sealed::open`] and the helpers built on it produce
/// plaintext, always in a buffer that is wiped on drop.
///
/// No authentication tag: the threat is disclosure (a memory dump, swap, a crash report),
/// not tampering; a process that can write our memory needs no forged ciphertext.
///
/// Cloning is cheap (two reference counts) and never decrypts. Equality compares the
/// plaintexts (decrypting into wiped buffers when the values were sealed apart). `Debug`
/// shows nothing but the length.
#[derive(Clone)]
pub struct Sealed {
    key: SessionKey,
    nonce: u64,
    data: Arc<[u8]>,
}

impl Sealed {
    /// Seal `plain` under `key`.
    pub fn new(key: &SessionKey, plain: &[u8]) -> Sealed {
        let nonce = key.nonce();
        let mut buf = plain.to_vec();
        key.apply(nonce, &mut buf);
        // `buf` now holds ciphertext only; it need not be wiped.
        Sealed {
            key: key.clone(),
            nonce,
            data: Arc::from(buf),
        }
    }

    /// Seal a string under `key`.
    pub fn text(key: &SessionKey, plain: &str) -> Sealed {
        Sealed::new(key, plain.as_bytes())
    }

    /// The plaintext, in a buffer wiped on drop.
    pub fn open(&self) -> Zeroizing<Vec<u8>> {
        let mut buf = Zeroizing::new(Vec::with_capacity(self.data.len()));
        buf.extend_from_slice(&self.data);
        self.key.apply(self.nonce, &mut buf);
        buf
    }

    /// The plaintext as a string; bytes that are not UTF-8 become U+FFFD.
    pub fn open_string(&self) -> SecretString {
        let mut bytes = self.open();
        match String::from_utf8(std::mem::take(&mut *bytes)) {
            Ok(s) => SecretString::new(s),
            Err(e) => {
                let raw = Zeroizing::new(e.into_bytes());
                SecretString::new(String::from_utf8_lossy(&raw).into_owned())
            }
        }
    }

    /// The same plaintext sealed under `key`: a clone when it already is, else decrypted
    /// into a wiped buffer and sealed again.
    pub fn reseal(&self, key: &SessionKey) -> Sealed {
        if self.key.same(key) {
            self.clone()
        } else {
            Sealed::new(key, &self.open())
        }
    }

    /// The key this value is sealed under.
    pub fn key(&self) -> &SessionKey {
        &self.key
    }

    /// The ciphertext (not secret while the key is; for tests that check no plaintext
    /// stays in the model).
    pub fn ciphertext(&self) -> &[u8] {
        &self.data
    }

    /// Byte length of the plaintext.
    pub fn len(&self) -> usize {
        self.data.len()
    }

    pub fn is_empty(&self) -> bool {
        self.data.is_empty()
    }
}

impl PartialEq for Sealed {
    fn eq(&self, other: &Sealed) -> bool {
        if self.data.len() != other.data.len() {
            return false;
        }
        if self.key.same(&other.key) && self.nonce == other.nonce {
            // Same keystream: equal ciphertexts mean equal plaintexts.
            return self.data == other.data;
        }
        *self.open() == *other.open()
    }
}

impl Eq for Sealed {}

impl fmt::Debug for Sealed {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "Sealed(<{} bytes redacted>)", self.data.len())
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used, clippy::indexing_slicing)]
mod tests {
    use super::*;

    #[test]
    fn seal_open_round_trip_and_no_plaintext() {
        let k = SessionKey::new().unwrap();
        let s = Sealed::text(&k, "SENTINEL-hunter2");
        assert_eq!(s.len(), 16);
        assert_eq!(&*s.open(), b"SENTINEL-hunter2");
        assert_eq!(s.open_string().as_str(), "SENTINEL-hunter2");
        assert!(!s.ciphertext().windows(8).any(|w| w == b"SENTINEL"));
        let dbg = format!("{s:?} {k:?}");
        assert!(!dbg.contains("SENTINEL") && dbg.contains("redacted"));
    }

    #[test]
    fn nonces_differ_and_equality_is_by_plaintext() {
        let k = SessionKey::new().unwrap();
        let a = Sealed::text(&k, "same");
        let b = Sealed::text(&k, "same");
        assert_ne!(a.ciphertext(), b.ciphertext());
        assert_eq!(a, b);
        assert_eq!(a, a.clone());
        assert_ne!(a, Sealed::text(&k, "diff"));
        assert_ne!(a, Sealed::text(&k, "longer"));
        assert_eq!(Sealed::new(&k, b""), Sealed::new(&k, b""));
    }

    #[test]
    fn reseal_moves_between_keys() {
        let k1 = SessionKey::new().unwrap();
        let k2 = SessionKey::new().unwrap();
        assert!(!k1.same(&k2) && k1.same(&k1.clone()));
        let a = Sealed::text(&k1, "value");
        let b = a.reseal(&k2);
        assert!(b.key().same(&k2));
        assert_eq!(&*b.open(), b"value");
        assert_eq!(a, b);
        let c = b.reseal(&k2);
        assert_eq!(c.ciphertext(), b.ciphertext());
    }

    #[test]
    fn invalid_utf8_opens_lossy() {
        let k = SessionKey::new().unwrap();
        let s = Sealed::new(&k, &[0xFF, b'a']);
        assert_eq!(s.open_string().as_str(), "\u{FFFD}a");
    }

    #[test]
    fn text_derefs_and_redacts() {
        let t = Text::from("TitleSentinel");
        assert_eq!(&*t, "TitleSentinel");
        assert!(t.starts_with("Title"));
        assert!(!format!("{t:?}").contains("Sentinel"));
    }
}
