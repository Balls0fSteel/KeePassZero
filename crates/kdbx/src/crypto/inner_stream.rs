//! Inner random stream that protects field values inside the XML (KDBX 3.1: Salsa20 or
//! ChaCha20 per header; KDBX 4: per inner header). Values are XORed in document order.

use crate::error::{Error, Result, Unsupported};
use aes::cipher::{KeyIvInit, StreamCipher};
use sha2::{Digest, Sha256, Sha512};
use zeroize::Zeroizing;

/// Fixed Salsa20 nonce for the KeePass inner stream.
const SALSA20_IV: [u8; 8] = [0xE8, 0x30, 0x09, 0x4B, 0x97, 0x20, 0x5D, 0x2A];

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum InnerStreamKind {
    /// Id 0: values are stored unprotected.
    None,
    /// Id 2.
    Salsa20,
    /// Id 3.
    ChaCha20,
}

impl InnerStreamKind {
    /// Id 1 (ArcFour) and unknown ids give `Unsupported::InnerStream`.
    pub fn from_id(id: u32) -> Result<Self> {
        match id {
            0 => Ok(InnerStreamKind::None),
            2 => Ok(InnerStreamKind::Salsa20),
            3 => Ok(InnerStreamKind::ChaCha20),
            other => Err(Error::Unsupported(Unsupported::InnerStream(other))),
        }
    }

    pub fn id(self) -> u32 {
        match self {
            InnerStreamKind::None => 0,
            InnerStreamKind::Salsa20 => 2,
            InnerStreamKind::ChaCha20 => 3,
        }
    }
}

/// Keystream state. Each call to [`InnerStream::apply`] continues where the last one ended.
pub struct InnerStream {
    state: State,
}

enum State {
    None,
    Salsa(Box<salsa20::Salsa20>),
    ChaCha(Box<chacha20::ChaCha20>),
}

impl InnerStream {
    /// `key` is the protected stream key from the header (3.1) or inner header (4.x).
    pub fn new(kind: InnerStreamKind, key: &[u8]) -> Result<Self> {
        let state = match kind {
            InnerStreamKind::None => State::None,
            InnerStreamKind::Salsa20 => {
                let k = Zeroizing::new(Sha256::digest(key));
                let c = salsa20::Salsa20::new_from_slices(k.as_slice(), &SALSA20_IV)
                    .map_err(|_| Error::damaged("inner stream key"))?;
                State::Salsa(Box::new(c))
            }
            InnerStreamKind::ChaCha20 => {
                let h = Zeroizing::new(Sha512::digest(key));
                let (k, n) = h.split_at_checked(32).ok_or(Error::damaged("inner stream key"))?;
                let n = n.get(..12).ok_or(Error::damaged("inner stream key"))?;
                let c = chacha20::ChaCha20::new_from_slices(k, n)
                    .map_err(|_| Error::damaged("inner stream key"))?;
                State::ChaCha(Box::new(c))
            }
        };
        Ok(InnerStream { state })
    }

    /// XOR the next `buf.len()` keystream bytes into `buf` (decrypts and encrypts alike).
    pub fn apply(&mut self, buf: &mut [u8]) {
        match &mut self.state {
            State::None => {}
            State::Salsa(c) => c.apply_keystream(buf),
            State::ChaCha(c) => c.apply_keystream(buf),
        }
    }
}

impl std::fmt::Debug for InnerStream {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("InnerStream(<redacted>)")
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used, clippy::indexing_slicing)]
mod tests {
    use super::*;

    fn unhex(s: &str) -> Vec<u8> {
        (0..s.len() / 2)
            .map(|i| u8::from_str_radix(&s[2 * i..2 * i + 2], 16).unwrap())
            .collect()
    }

    const KEY: &[u8] = b"streamkey-0123456789";

    #[test]
    fn ids() {
        assert_eq!(InnerStreamKind::from_id(0), Ok(InnerStreamKind::None));
        assert_eq!(InnerStreamKind::from_id(2), Ok(InnerStreamKind::Salsa20));
        assert_eq!(InnerStreamKind::from_id(3), Ok(InnerStreamKind::ChaCha20));
        for bad in [1u32, 4, 99] {
            assert_eq!(
                InnerStreamKind::from_id(bad),
                Err(Error::Unsupported(Unsupported::InnerStream(bad)))
            );
        }
        for k in [
            InnerStreamKind::None,
            InnerStreamKind::Salsa20,
            InnerStreamKind::ChaCha20,
        ] {
            assert_eq!(InnerStreamKind::from_id(k.id()), Ok(k));
        }
    }

    #[test]
    fn none_leaves_data() {
        let mut s = InnerStream::new(InnerStreamKind::None, KEY).unwrap();
        let mut b = *b"plain";
        s.apply(&mut b);
        assert_eq!(&b, b"plain");
    }

    #[test]
    fn salsa20_keystream_continues_across_calls() {
        let want = unhex(
            "a95ff486b68809692bea420310b0a35b5f0066fa03114a3d01e7cb61e7f435dc\
             75f866bd61e883bc421c57b7d09b46a66ae7a2782e1af847ec972e0a7121fac2\
             b81273bc5fe8192c6d9f09282a033ce2",
        );
        let mut s = InnerStream::new(InnerStreamKind::Salsa20, KEY).unwrap();
        let mut a = [0u8; 30];
        let mut b = [0u8; 50];
        s.apply(&mut a);
        s.apply(&mut b);
        let mut got = a.to_vec();
        got.extend_from_slice(&b);
        assert_eq!(got, want);
    }

    #[test]
    fn chacha20_keystream_continues_across_calls() {
        let want = unhex(
            "47897f2cfe417d2d723e5d9c2f9d35e2f402e184b4e5140c9ff263d0a8e92b04\
             b241b3282e126461757ea1f93711e0fe89aff0f4e009bc53d2a2b59a93299c01\
             de09185d71f1f091fa07f9a29a180ada",
        );
        let mut s = InnerStream::new(InnerStreamKind::ChaCha20, KEY).unwrap();
        let mut a = [0u8; 7];
        let mut b = [0u8; 73];
        s.apply(&mut a);
        s.apply(&mut b);
        let mut got = a.to_vec();
        got.extend_from_slice(&b);
        assert_eq!(got, want);
    }

    #[test]
    fn apply_is_its_own_inverse() {
        let mut e = InnerStream::new(InnerStreamKind::ChaCha20, KEY).unwrap();
        let mut d = InnerStream::new(InnerStreamKind::ChaCha20, KEY).unwrap();
        let mut v = *b"secret value";
        e.apply(&mut v);
        assert_ne!(&v, b"secret value");
        d.apply(&mut v);
        assert_eq!(&v, b"secret value");
    }

    #[test]
    fn debug_is_redacted() {
        let s = InnerStream::new(InnerStreamKind::Salsa20, KEY).unwrap();
        assert_eq!(format!("{s:?}"), "InnerStream(<redacted>)");
    }
}
