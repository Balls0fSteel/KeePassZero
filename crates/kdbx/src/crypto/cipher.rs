//! Outer payload ciphers: AES-256-CBC, ChaCha20, Twofish-CBC.

use crate::error::{Error, Result, Unsupported};
use crate::secret::SecretBytes;
use aes::cipher::block_padding::Pkcs7;
use aes::cipher::{BlockModeDecrypt, BlockModeEncrypt, KeyIvInit, StreamCipher};

/// Cipher UUIDs as registered for KDBX headers (KDBX 4 format description).
const UUID_AES256: [u8; 16] = [
    0x31, 0xc1, 0xf2, 0xe6, 0xbf, 0x71, 0x43, 0x50, 0xbe, 0x58, 0x05, 0x21, 0x6a, 0xfc, 0x5a, 0xff,
];
const UUID_CHACHA20: [u8; 16] = [
    0xd6, 0x03, 0x8a, 0x2b, 0x8b, 0x6f, 0x4c, 0xb5, 0xa5, 0x24, 0x33, 0x9a, 0x31, 0xdb, 0xb5, 0x9a,
];
const UUID_TWOFISH: [u8; 16] = [
    0xad, 0x68, 0xf2, 0x9f, 0x57, 0x6f, 0x4b, 0xb9, 0xa3, 0x6a, 0xd4, 0x7a, 0xf9, 0x65, 0x34, 0x6c,
];

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Cipher {
    Aes256Cbc,
    ChaCha20,
    TwofishCbc,
}

impl Cipher {
    /// Map the header's cipher UUID. Unknown ids give `Unsupported::Cipher`.
    pub fn from_uuid(id: &[u8; 16]) -> Result<Self> {
        match *id {
            UUID_AES256 => Ok(Cipher::Aes256Cbc),
            UUID_CHACHA20 => Ok(Cipher::ChaCha20),
            UUID_TWOFISH => Ok(Cipher::TwofishCbc),
            other => Err(Error::Unsupported(Unsupported::Cipher(other))),
        }
    }

    pub fn uuid(self) -> [u8; 16] {
        match self {
            Cipher::Aes256Cbc => UUID_AES256,
            Cipher::ChaCha20 => UUID_CHACHA20,
            Cipher::TwofishCbc => UUID_TWOFISH,
        }
    }

    /// Length of the encryption IV this cipher expects (16 for CBC, 12 for ChaCha20).
    pub fn iv_len(self) -> usize {
        match self {
            Cipher::Aes256Cbc | Cipher::TwofishCbc => 16,
            Cipher::ChaCha20 => 12,
        }
    }

    pub fn name(self) -> &'static str {
        match self {
            Cipher::Aes256Cbc => "AES-256",
            Cipher::ChaCha20 => "ChaCha20",
            Cipher::TwofishCbc => "Twofish",
        }
    }

    /// Decrypt the whole payload. CBC ciphers remove PKCS#7 padding; a bad pad gives
    /// `Damaged("padding")` and the caller decides whether that means a wrong key (KDBX 3.1).
    pub fn decrypt(self, key: &[u8; 32], iv: &[u8], ciphertext: &[u8]) -> Result<SecretBytes> {
        if iv.len() != self.iv_len() {
            return Err(Error::damaged("encryption IV length"));
        }
        let mut out = SecretBytes::new(ciphertext.to_vec());
        match self {
            Cipher::Aes256Cbc => cbc_decrypt::<aes::Aes256>(key, iv, &mut out)?,
            Cipher::TwofishCbc => cbc_decrypt::<twofish::Twofish>(key, iv, &mut out)?,
            Cipher::ChaCha20 => {
                // IETF variant: 32-byte key, 12-byte nonce, counter starts at 0.
                let mut c = chacha20::ChaCha20::new_from_slices(key, iv)
                    .map_err(|_| Error::damaged("encryption IV length"))?;
                c.apply_keystream(out.as_mut_vec());
            }
        }
        Ok(out)
    }

    /// Encrypt the whole payload: PKCS#7 padding for the CBC ciphers (an empty message gives
    /// one padding block), plain stream for ChaCha20. The IV must have [`Cipher::iv_len`]
    /// bytes. The result is ciphertext, not secret.
    pub fn encrypt(self, key: &[u8; 32], iv: &[u8], plaintext: &[u8]) -> Result<Vec<u8>> {
        if iv.len() != self.iv_len() {
            return Err(Error::damaged("encryption IV length"));
        }
        match self {
            Cipher::Aes256Cbc => cbc_encrypt::<aes::Aes256>(key, iv, plaintext),
            Cipher::TwofishCbc => cbc_encrypt::<twofish::Twofish>(key, iv, plaintext),
            Cipher::ChaCha20 => {
                let mut c = chacha20::ChaCha20::new_from_slices(key, iv)
                    .map_err(|_| Error::damaged("encryption IV length"))?;
                let mut out = plaintext.to_vec();
                c.apply_keystream(&mut out);
                Ok(out)
            }
        }
    }
}

/// CBC encrypt with PKCS#7 padding into a new buffer.
fn cbc_encrypt<C>(key: &[u8; 32], iv: &[u8], plaintext: &[u8]) -> Result<Vec<u8>>
where
    C: aes::cipher::BlockCipherEncrypt + aes::cipher::KeyInit,
{
    let enc =
        cbc::Encryptor::<C>::new_from_slices(key, iv).map_err(|_| Error::damaged("encryption IV length"))?;
    let padded = plaintext
        .len()
        .checked_add(16)
        .map(|n| n - n % 16)
        .ok_or(Error::LimitExceeded("payload"))?;
    let mut out = vec![0u8; padded];
    let n = enc
        .encrypt_padded_b2b::<Pkcs7>(plaintext, &mut out)
        .map_err(|_| Error::damaged("padding"))?
        .len();
    out.truncate(n);
    Ok(out)
}

/// CBC decrypt in place, then strip PKCS#7 padding.
fn cbc_decrypt<C>(key: &[u8; 32], iv: &[u8], out: &mut SecretBytes) -> Result<()>
where
    C: aes::cipher::BlockCipherDecrypt + aes::cipher::KeyInit,
{
    let dec =
        cbc::Decryptor::<C>::new_from_slices(key, iv).map_err(|_| Error::damaged("encryption IV length"))?;
    let buf = out.as_mut_vec();
    if buf.is_empty() || !buf.len().is_multiple_of(16) {
        return Err(Error::damaged("padding"));
    }
    let n = dec
        .decrypt_padded::<Pkcs7>(buf)
        .map_err(|_| Error::damaged("padding"))?
        .len();
    buf.truncate(n);
    Ok(())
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

    fn key() -> [u8; 32] {
        std::array::from_fn(|i| i as u8)
    }

    #[test]
    fn uuids_round_trip() {
        for c in [Cipher::Aes256Cbc, Cipher::ChaCha20, Cipher::TwofishCbc] {
            assert_eq!(Cipher::from_uuid(&c.uuid()).unwrap(), c);
        }
        assert_eq!(
            Cipher::Aes256Cbc.uuid().to_vec(),
            unhex("31c1f2e6bf714350be5805216afc5aff")
        );
        assert_eq!(
            Cipher::ChaCha20.uuid().to_vec(),
            unhex("d6038a2b8b6f4cb5a524339a31dbb59a")
        );
        assert_eq!(
            Cipher::TwofishCbc.uuid().to_vec(),
            unhex("ad68f29f576f4bb9a36ad47af965346c")
        );
        // AES-128 and unknown ids are refused.
        let aes128: [u8; 16] = unhex("61ab05a1946441c38d743a563df8dd35").try_into().unwrap();
        assert_eq!(
            Cipher::from_uuid(&aes128),
            Err(Error::Unsupported(Unsupported::Cipher(aes128)))
        );
    }

    #[test]
    fn iv_lengths() {
        assert_eq!(Cipher::Aes256Cbc.iv_len(), 16);
        assert_eq!(Cipher::TwofishCbc.iv_len(), 16);
        assert_eq!(Cipher::ChaCha20.iv_len(), 12);
    }

    #[test]
    fn aes_cbc_decrypts_and_unpads() {
        let iv: Vec<u8> = (0..16).collect();
        let ct = unhex("a7a7fad41e5ac2f3e3ef6f35abef231dc8ab73e32cb0a8787a0b7b37fa17ef0c");
        let pt = Cipher::Aes256Cbc.decrypt(&key(), &iv, &ct).unwrap();
        assert_eq!(pt.as_bytes(), &b"hello cbc payload, 31 bytes....."[..31]);
    }

    #[test]
    fn bad_padding_and_lengths_are_damaged() {
        let iv: Vec<u8> = (0..16).collect();
        let mut ct = unhex("a7a7fad41e5ac2f3e3ef6f35abef231dc8ab73e32cb0a8787a0b7b37fa17ef0c");
        ct[31] ^= 1; // flips the last plaintext byte of the pad block's chain
        let r = Cipher::Aes256Cbc.decrypt(&key(), &iv, &ct);
        assert_eq!(r, Err(Error::damaged("padding")));
        let wrong_key = [9u8; 32];
        let ct = unhex("a7a7fad41e5ac2f3e3ef6f35abef231dc8ab73e32cb0a8787a0b7b37fa17ef0c");
        // A wrong key almost always gives bad padding; either way no panic.
        let _ = Cipher::Aes256Cbc.decrypt(&wrong_key, &iv, &ct);
        assert_eq!(
            Cipher::Aes256Cbc.decrypt(&key(), &iv, &ct[..17]),
            Err(Error::damaged("padding"))
        );
        assert_eq!(
            Cipher::Aes256Cbc.decrypt(&key(), &iv, &[]),
            Err(Error::damaged("padding"))
        );
        assert_eq!(
            Cipher::Aes256Cbc.decrypt(&key(), &iv[..12], &ct),
            Err(Error::damaged("encryption IV length"))
        );
        assert_eq!(
            Cipher::ChaCha20.decrypt(&key(), &iv, &ct),
            Err(Error::damaged("encryption IV length"))
        );
    }

    #[test]
    fn twofish_cbc_known_answer() {
        // Twofish-256, all-zero key, all-zero block -> 57FF739D4DC92C1BD7FC01700CC8216F
        // (the Twofish reference known-answer test). With IV = 16 x 0x10 the plaintext
        // block is 16 x 0x10, i.e. an empty message plus a full padding block.
        let iv = [0x10u8; 16];
        let ct = unhex("57ff739d4dc92c1bd7fc01700cc8216f");
        let pt = Cipher::TwofishCbc.decrypt(&[0u8; 32], &iv, &ct).unwrap();
        assert!(pt.is_empty());
    }

    #[test]
    fn chacha20_rfc8439_keystream() {
        // RFC 8439 appendix A.1 test vector 1: zero key, zero nonce, counter 0.
        let ks = unhex(
            "76b8e0ada0f13d90405d6ae55386bd28bdd219b8a08ded1aa836efcc8b770dc7\
             da41597c5157488d7724e03fb8d84a376a43b8f41518a11cc387b669b2ee6586",
        );
        let out = Cipher::ChaCha20
            .decrypt(&[0u8; 32], &[0u8; 12], &[0u8; 64])
            .unwrap();
        assert_eq!(out.as_bytes(), ks.as_slice());
    }

    #[test]
    fn chacha20_outer_matches_independent_implementation() {
        let iv: Vec<u8> = (0..12).collect();
        let ct = unhex("785f9d7daeab37f55847e7d15d0fb7eef0a3fbebb1e29fd1dd50ea3ead16f12ab1");
        let pt = Cipher::ChaCha20.decrypt(&key(), &iv, &ct).unwrap();
        assert_eq!(pt.as_bytes(), b"hello chacha outer cipher payload");
    }

    #[test]
    fn encrypt_decrypt_round_trip() {
        for c in [Cipher::Aes256Cbc, Cipher::TwofishCbc, Cipher::ChaCha20] {
            let iv: Vec<u8> = (0..c.iv_len() as u8).collect();
            for len in [0usize, 1, 15, 16, 17, 31, 32, 1000] {
                let pt: Vec<u8> = (0..len).map(|i| (i * 7) as u8).collect();
                let ct = c.encrypt(&key(), &iv, &pt).unwrap();
                if c == Cipher::ChaCha20 {
                    assert_eq!(ct.len(), len);
                } else {
                    assert_eq!(ct.len(), (len / 16 + 1) * 16);
                }
                assert_eq!(c.decrypt(&key(), &iv, &ct).unwrap().as_bytes(), pt.as_slice());
            }
            assert_eq!(
                c.encrypt(&key(), &iv[..8], b"x"),
                Err(Error::damaged("encryption IV length"))
            );
        }
    }

    #[test]
    fn aes_encrypt_matches_known_answer() {
        let iv: Vec<u8> = (0..16).collect();
        let ct = Cipher::Aes256Cbc
            .encrypt(&key(), &iv, &b"hello cbc payload, 31 bytes....."[..31])
            .unwrap();
        assert_eq!(
            ct,
            unhex("a7a7fad41e5ac2f3e3ef6f35abef231dc8ab73e32cb0a8787a0b7b37fa17ef0c")
        );
    }
}
