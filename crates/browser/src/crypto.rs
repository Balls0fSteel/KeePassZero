//! The NaCl `box` envelope: X25519 + XSalsa20-Poly1305 from `crypto_box` (D3). Nothing
//! home-made except the nonce arithmetic and the base64 plumbing.

use crypto_box::{Nonce, PublicKey, SalsaBox, SecretKey, aead::Aead};
use zeroize::Zeroizing;

pub const NONCE_LEN: usize = 24;
pub const KEY_LEN: usize = 32;

pub type NonceBytes = [u8; NONCE_LEN];

/// Decryption failed (wrong key, wrong nonce or damaged data). Carries nothing.
#[derive(Debug, PartialEq, Eq)]
pub struct CryptoError;

/// A fresh random nonce.
pub fn random_nonce() -> Result<NonceBytes, CryptoError> {
    let mut n = [0u8; NONCE_LEN];
    getrandom::fill(&mut n).map_err(|_| CryptoError)?;
    Ok(n)
}

/// The nonce plus one, as a little-endian number with carry (like libsodium's
/// `sodium_increment`). Wraps to zero after 2^192 - 1.
pub fn increment_nonce(n: &NonceBytes) -> NonceBytes {
    let mut out = *n;
    for b in &mut out {
        let (v, carry) = b.overflowing_add(1);
        *b = v;
        if !carry {
            break;
        }
    }
    out
}

/// A key pair for one session.
pub struct KeyPair {
    secret: SecretKey,
    public: PublicKey,
}

impl KeyPair {
    pub fn generate() -> Result<Self, CryptoError> {
        let mut s = Zeroizing::new([0u8; KEY_LEN]);
        getrandom::fill(s.as_mut()).map_err(|_| CryptoError)?;
        Ok(Self::from_secret_bytes(*s))
    }

    pub fn from_secret_bytes(bytes: [u8; KEY_LEN]) -> Self {
        let secret = SecretKey::from(bytes);
        let public = secret.public_key();
        KeyPair { secret, public }
    }

    pub fn public_bytes(&self) -> [u8; KEY_LEN] {
        *self.public.as_bytes()
    }

    pub fn seal(
        &self,
        peer: &[u8; KEY_LEN],
        nonce: &NonceBytes,
        plain: &[u8],
    ) -> Result<Vec<u8>, CryptoError> {
        SalsaBox::new(&PublicKey::from(*peer), &self.secret)
            .encrypt(&Nonce::from(*nonce), plain)
            .map_err(|_| CryptoError)
    }

    pub fn open(
        &self,
        peer: &[u8; KEY_LEN],
        nonce: &NonceBytes,
        sealed: &[u8],
    ) -> Result<Zeroizing<Vec<u8>>, CryptoError> {
        SalsaBox::new(&PublicKey::from(*peer), &self.secret)
            .decrypt(&Nonce::from(*nonce), sealed)
            .map(Zeroizing::new)
            .map_err(|_| CryptoError)
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::indexing_slicing)]
mod tests {
    use super::*;

    #[test]
    fn increment_carries() {
        let mut n = [0u8; NONCE_LEN];
        n[0] = 255;
        let m = increment_nonce(&n);
        assert_eq!((m[0], m[1]), (0, 1));
        assert_eq!(increment_nonce(&[255u8; NONCE_LEN]), [0u8; NONCE_LEN]);
        assert_eq!(increment_nonce(&[0u8; NONCE_LEN])[0], 1);
    }

    #[test]
    fn seal_open_round_trip_and_tamper() {
        let a = KeyPair::generate().unwrap();
        let b = KeyPair::generate().unwrap();
        let n = random_nonce().unwrap();
        let mut c = a.seal(&b.public_bytes(), &n, b"hello").unwrap();
        assert_eq!(&**b.open(&a.public_bytes(), &n, &c).unwrap(), b"hello");
        assert!(b.open(&a.public_bytes(), &increment_nonce(&n), &c).is_err());
        c[0] ^= 1;
        assert!(b.open(&a.public_bytes(), &n, &c).is_err());
    }
}
