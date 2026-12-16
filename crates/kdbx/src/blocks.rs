//! Block streams: the HMAC block stream around the ciphertext (KDBX 4) and the hashed block
//! stream inside the plaintext (KDBX 3.1).

use crate::error::{Error, Result};
use crate::limits::{MAX_BLOCK, MAX_PAYLOAD};
use crate::secret::SecretBytes;
use hmac::{Hmac, KeyInit, Mac};
use sha2::{Digest, Sha256, Sha512};
use zeroize::Zeroizing;

/// The per-block HMAC key for block `index` (u64::MAX for the header), from the 64-byte base
/// key SHA-512(master seed || transformed key || 0x01).
pub fn hmac_block_key(base: &[u8; 64], index: u64) -> Zeroizing<[u8; 64]> {
    let mut h = Sha512::new();
    h.update(index.to_le_bytes());
    h.update(base);
    Zeroizing::new(h.finalize().into())
}

/// A growing byte buffer for plaintext: when it must grow, the old buffer is wiped (a plain
/// `Vec` would free it with the secret still inside). Stops taking data beyond
/// [`MAX_PAYLOAD`] and remembers that it did, so a runaway document never allocates more.
pub struct SecretSink {
    buf: Zeroizing<Vec<u8>>,
    overflow: bool,
}

impl Default for SecretSink {
    fn default() -> Self {
        Self::with_capacity(16 * 1024)
    }
}

impl SecretSink {
    pub fn with_capacity(n: usize) -> Self {
        SecretSink {
            buf: Zeroizing::new(Vec::with_capacity(n.min(MAX_PAYLOAD))),
            overflow: false,
        }
    }

    pub fn len(&self) -> usize {
        self.buf.len()
    }

    pub fn is_empty(&self) -> bool {
        self.buf.is_empty()
    }

    pub fn as_bytes(&self) -> &[u8] {
        &self.buf
    }

    /// `true` when data was refused because the payload limit was reached.
    pub fn overflowed(&self) -> bool {
        self.overflow
    }

    pub fn extend_from_slice(&mut self, data: &[u8]) {
        if self.overflow {
            return;
        }
        let Some(total) = self
            .buf
            .len()
            .checked_add(data.len())
            .filter(|t| *t <= MAX_PAYLOAD)
        else {
            self.overflow = true;
            return;
        };
        if total > self.buf.capacity() {
            let wanted = total.max(self.buf.capacity().saturating_mul(2)).min(MAX_PAYLOAD);
            let mut bigger = Zeroizing::new(Vec::with_capacity(wanted));
            bigger.extend_from_slice(&self.buf);
            self.buf = bigger; // the old buffer is wiped as it drops
        }
        self.buf.extend_from_slice(data);
    }

    pub fn push(&mut self, byte: u8) {
        self.extend_from_slice(&[byte]);
    }

    pub fn push_str(&mut self, s: &str) {
        self.extend_from_slice(s.as_bytes());
    }

    /// The bytes, or `LimitExceeded` when the limit was hit on the way.
    pub fn finish(self) -> Result<Zeroizing<Vec<u8>>> {
        if self.overflow {
            return Err(Error::LimitExceeded("payload"));
        }
        Ok(self.buf)
    }
}

impl std::io::Write for SecretSink {
    fn write(&mut self, data: &[u8]) -> std::io::Result<usize> {
        self.extend_from_slice(data);
        if self.overflow {
            return Err(std::io::Error::other("payload limit"));
        }
        Ok(data.len())
    }

    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}

/// Block size the writer uses for the HMAC block stream (1 MiB, as other apps do).
const WRITE_BLOCK: usize = 1 << 20;

/// Write the KDBX 4 HMAC block stream: blocks of up to 1 MiB, each preceded by its HMAC
/// and length, then an empty final block. The mirror of [`read_hmac_blocks`].
pub fn write_hmac_blocks(data: &[u8], base_key: &[u8; 64]) -> Result<Vec<u8>> {
    let blocks = data.len().div_ceil(WRITE_BLOCK) + 1;
    let mut out = Vec::with_capacity(data.len() + blocks * 36);
    for (index, chunk) in (0u64..).zip(data.chunks(WRITE_BLOCK).chain(std::iter::once(&[][..]))) {
        let size = u32::try_from(chunk.len()).map_err(|_| Error::LimitExceeded("block"))?;
        let key = hmac_block_key(base_key, index);
        let mut mac = <Hmac<Sha256> as KeyInit>::new_from_slice(key.as_slice())
            .map_err(|_| Error::damaged("block hmac"))?;
        mac.update(&index.to_le_bytes());
        mac.update(&size.to_le_bytes());
        mac.update(chunk);
        out.extend_from_slice(&mac.finalize().into_bytes());
        out.extend_from_slice(&size.to_le_bytes());
        out.extend_from_slice(chunk);
    }
    Ok(out)
}

/// Take `n` bytes at `*pos`, advancing it.
fn take<'a>(data: &'a [u8], pos: &mut usize, n: usize) -> Result<&'a [u8]> {
    let end = pos
        .checked_add(n)
        .ok_or(Error::damaged("block stream: truncated"))?;
    let out = data
        .get(*pos..end)
        .ok_or(Error::damaged("block stream: truncated"))?;
    *pos = end;
    Ok(out)
}

fn take_u32(data: &[u8], pos: &mut usize) -> Result<u32> {
    let b: [u8; 4] = take(data, pos, 4)?
        .try_into()
        .map_err(|_| Error::damaged("block stream: truncated"))?;
    Ok(u32::from_le_bytes(b))
}

fn block_len(raw: u32) -> Result<usize> {
    let n = usize::try_from(raw).map_err(|_| Error::LimitExceeded("block"))?;
    if n > MAX_BLOCK {
        return Err(Error::LimitExceeded("block"));
    }
    Ok(n)
}

/// Read the KDBX 4 HMAC block stream: verify every block's HMAC before using it, stop at the
/// empty final block, and return the concatenated ciphertext. A bad HMAC gives
/// `Damaged("block hmac")` (the header HMAC has already ruled out a wrong key).
pub fn read_hmac_blocks(data: &[u8], base_key: &[u8; 64]) -> Result<Vec<u8>> {
    let mut pos = 0usize;
    let mut out: Vec<u8> = Vec::new();
    let mut index: u64 = 0;
    loop {
        let tag = take(data, &mut pos, 32)?;
        let size_raw = take_u32(data, &mut pos)?;
        let size = block_len(size_raw)?;
        let block = take(data, &mut pos, size)?;

        let key = hmac_block_key(base_key, index);
        let mut mac = <Hmac<Sha256> as KeyInit>::new_from_slice(key.as_slice())
            .map_err(|_| Error::damaged("block hmac"))?;
        mac.update(&index.to_le_bytes());
        mac.update(&size_raw.to_le_bytes());
        mac.update(block);
        // Constant-time comparison, before the data is used.
        mac.verify_slice(tag).map_err(|_| Error::damaged("block hmac"))?;

        if size == 0 {
            return Ok(out);
        }
        out.len()
            .checked_add(size)
            .filter(|t| *t <= MAX_PAYLOAD)
            .ok_or(Error::LimitExceeded("payload"))?;
        out.extend_from_slice(block);
        index = index
            .checked_add(1)
            .ok_or(Error::damaged("block stream: too many blocks"))?;
    }
}

/// Read the KDBX 3.1 hashed block stream from decrypted bytes: check each block's SHA-256
/// and index, stop at the empty final block, return the concatenated data.
pub fn read_hashed_blocks(plain: &[u8]) -> Result<SecretBytes> {
    let mut pos = 0usize;
    // The output is never longer than the input: reserve it once, so no grown buffer is
    // freed with plaintext in it.
    let mut out = SecretBytes::new(Vec::with_capacity(plain.len().min(MAX_PAYLOAD)));
    let mut index: u32 = 0;
    loop {
        let got_index = take_u32(plain, &mut pos)?;
        if got_index != index {
            return Err(Error::damaged("hashed block index"));
        }
        let hash = take(plain, &mut pos, 32)?;
        let size = block_len(take_u32(plain, &mut pos)?)?;
        let block = take(plain, &mut pos, size)?;

        if size == 0 {
            if hash.iter().any(|b| *b != 0) {
                return Err(Error::damaged("hashed block end"));
            }
            return Ok(out);
        }
        if Sha256::digest(block).as_slice() != hash {
            return Err(Error::damaged("hashed block hash"));
        }
        out.len()
            .checked_add(size)
            .filter(|t| *t <= MAX_PAYLOAD)
            .ok_or(Error::LimitExceeded("payload"))?;
        out.as_mut_vec().extend_from_slice(block);
        index = index
            .checked_add(1)
            .ok_or(Error::damaged("block stream: too many blocks"))?;
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used, clippy::indexing_slicing)]
mod tests {
    use super::*;

    const BASE: [u8; 64] = [0x5A; 64];

    fn hmac_block(index: u64, data: &[u8]) -> Vec<u8> {
        let key = hmac_block_key(&BASE, index);
        let mut mac = <Hmac<Sha256> as KeyInit>::new_from_slice(key.as_slice()).unwrap();
        mac.update(&index.to_le_bytes());
        mac.update(&(data.len() as u32).to_le_bytes());
        mac.update(data);
        let mut v = mac.finalize().into_bytes().to_vec();
        v.extend((data.len() as u32).to_le_bytes());
        v.extend(data);
        v
    }

    fn hmac_stream(blocks: &[&[u8]]) -> Vec<u8> {
        let mut v = Vec::new();
        for (i, b) in blocks.iter().enumerate() {
            v.extend(hmac_block(i as u64, b));
        }
        v.extend(hmac_block(blocks.len() as u64, &[]));
        v
    }

    fn hashed_block(index: u32, data: &[u8]) -> Vec<u8> {
        let mut v = index.to_le_bytes().to_vec();
        if data.is_empty() {
            v.extend([0u8; 32]);
        } else {
            v.extend(Sha256::digest(data));
        }
        v.extend((data.len() as u32).to_le_bytes());
        v.extend(data);
        v
    }

    fn hashed_stream(blocks: &[&[u8]]) -> Vec<u8> {
        let mut v = Vec::new();
        for (i, b) in blocks.iter().enumerate() {
            v.extend(hashed_block(i as u32, b));
        }
        v.extend(hashed_block(blocks.len() as u32, &[]));
        v
    }

    #[test]
    fn block_key_matches_definition() {
        let mut h = Sha512::new();
        h.update(7u64.to_le_bytes());
        h.update(BASE);
        let want: [u8; 64] = h.finalize().into();
        assert_eq!(*hmac_block_key(&BASE, 7), want);
        assert_ne!(*hmac_block_key(&BASE, 7), *hmac_block_key(&BASE, 8));
    }

    #[test]
    fn hmac_blocks_roundtrip() {
        let s = hmac_stream(&[b"hello ", b"world"]);
        assert_eq!(read_hmac_blocks(&s, &BASE).unwrap(), b"hello world");
        assert_eq!(read_hmac_blocks(&hmac_stream(&[]), &BASE).unwrap(), b"");
    }

    #[test]
    fn hmac_blocks_reject_tampering() {
        let s = hmac_stream(&[b"hello ", b"world"]);
        for i in 0..s.len() {
            let mut t = s.clone();
            t[i] ^= 1;
            assert!(read_hmac_blocks(&t, &BASE).is_err(), "byte {i}");
        }
        assert!(read_hmac_blocks(&s, &[0u8; 64]).is_err());
    }

    #[test]
    fn hmac_blocks_reject_truncation_and_reordering() {
        let s = hmac_stream(&[b"aa", b"bb"]);
        for n in 0..s.len() {
            assert!(read_hmac_blocks(&s[..n], &BASE).is_err(), "prefix {n}");
        }
        // Swap the two data blocks: indices no longer match.
        let a = hmac_block(0, b"aa");
        let b = hmac_block(1, b"bb");
        let mut swapped = b.clone();
        swapped.extend(&a);
        swapped.extend(hmac_block(2, &[]));
        assert!(read_hmac_blocks(&swapped, &BASE).is_err());
    }

    #[test]
    fn hmac_block_size_limit_checked_before_allocation() {
        let mut v = vec![0u8; 32];
        v.extend(u32::MAX.to_le_bytes());
        assert_eq!(read_hmac_blocks(&v, &BASE), Err(Error::LimitExceeded("block")));
    }

    #[test]
    fn hashed_blocks_roundtrip() {
        let s = hashed_stream(&[b"one", b"two", b"three"]);
        assert_eq!(read_hashed_blocks(&s).unwrap().as_bytes(), b"onetwothree");
        assert!(read_hashed_blocks(&hashed_stream(&[])).unwrap().is_empty());
    }

    #[test]
    fn hashed_blocks_reject_damage() {
        let s = hashed_stream(&[b"one", b"two"]);
        for n in 0..s.len() {
            assert!(read_hashed_blocks(&s[..n]).is_err(), "prefix {n}");
        }
        for i in 0..s.len() {
            let mut t = s.clone();
            t[i] ^= 1;
            assert!(read_hashed_blocks(&t).is_err(), "byte {i}");
        }
        // Index must start at 0.
        let mut v = hashed_block(1, b"x");
        v.extend(hashed_block(2, &[]));
        assert!(read_hashed_blocks(&v).is_err());
        // Final block with a non-zero hash.
        let mut v = hashed_block(0, &[]);
        v[4] = 1;
        assert!(read_hashed_blocks(&v).is_err());
    }

    #[test]
    fn written_blocks_read_back() {
        for len in [
            0usize,
            1,
            WRITE_BLOCK - 1,
            WRITE_BLOCK,
            WRITE_BLOCK + 1,
            2 * WRITE_BLOCK + 5,
        ] {
            let data: Vec<u8> = (0..len).map(|i| (i % 251) as u8).collect();
            let blocks = write_hmac_blocks(&data, &BASE).unwrap();
            assert_eq!(read_hmac_blocks(&blocks, &BASE).unwrap(), data, "len {len}");
            // The stream ends with an empty block.
            assert_eq!(&blocks[blocks.len() - 4..], [0, 0, 0, 0]);
        }
        let mut blocks = write_hmac_blocks(b"hello", &BASE).unwrap();
        blocks[40] ^= 1;
        assert!(read_hmac_blocks(&blocks, &BASE).is_err());
    }

    #[test]
    fn sink_stops_at_the_limit() {
        let mut s = SecretSink::with_capacity(8);
        s.extend_from_slice(b"abc");
        s.extend_from_slice(b"defghijkl");
        assert_eq!(s.as_bytes(), b"abcdefghijkl");
        assert!(!s.overflowed());
        s.extend_from_slice(&vec![0u8; MAX_PAYLOAD]);
        assert!(s.overflowed());
        assert_eq!(s.finish().unwrap_err(), Error::LimitExceeded("payload"));
    }
}
