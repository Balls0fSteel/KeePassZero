//! Block streams: the HMAC block stream around the ciphertext (KDBX 4) and the hashed block
//! stream inside the plaintext (KDBX 3.1).

use crate::error::Result;
use crate::secret::SecretBytes;
use zeroize::Zeroizing;

/// The per-block HMAC key for block `index` (u64::MAX for the header), from the 64-byte base
/// key SHA-512(master seed || transformed key || 0x01).
pub fn hmac_block_key(base: &[u8; 64], index: u64) -> Zeroizing<[u8; 64]> {
    let _ = (base, index);
    todo!("worker: container")
}

/// Read the KDBX 4 HMAC block stream: verify every block's HMAC before using it, stop at the
/// empty final block, and return the concatenated ciphertext. A bad HMAC gives
/// `Damaged("block hmac")` (the header HMAC has already ruled out a wrong key).
pub fn read_hmac_blocks(data: &[u8], base_key: &[u8; 64]) -> Result<Vec<u8>> {
    let _ = (data, base_key);
    todo!("worker: container")
}

/// Read the KDBX 3.1 hashed block stream from decrypted bytes: check each block's SHA-256
/// and index, stop at the empty final block, return the concatenated data.
pub fn read_hashed_blocks(plain: &[u8]) -> Result<SecretBytes> {
    let _ = plain;
    todo!("worker: container")
}
