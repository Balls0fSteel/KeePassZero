//! Outer payload ciphers: AES-256-CBC, ChaCha20, Twofish-CBC.

use crate::error::Result;
use crate::secret::SecretBytes;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Cipher {
    Aes256Cbc,
    ChaCha20,
    TwofishCbc,
}

impl Cipher {
    /// Map the header's cipher UUID. Unknown ids give `Unsupported::Cipher`.
    pub fn from_uuid(id: &[u8; 16]) -> Result<Self> {
        let _ = id;
        todo!("worker: crypto")
    }

    pub fn uuid(self) -> [u8; 16] {
        todo!("worker: crypto")
    }

    /// Length of the encryption IV this cipher expects (16 for CBC, 12 for ChaCha20).
    pub fn iv_len(self) -> usize {
        todo!("worker: crypto")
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
        let _ = (key, iv, ciphertext);
        todo!("worker: crypto")
    }
}
