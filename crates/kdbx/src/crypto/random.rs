//! Random bytes from the operating system (seeds, IVs, stream keys, UUIDs, salts).

use crate::error::{Error, Result};
use zeroize::Zeroizing;

/// Fill `buf` with random bytes from the OS generator.
pub fn fill(buf: &mut [u8]) -> Result<()> {
    getrandom::fill(buf).map_err(|_| Error::Rng)
}

/// `N` random bytes.
pub fn bytes<const N: usize>() -> Result<[u8; N]> {
    let mut b = [0u8; N];
    fill(&mut b)?;
    Ok(b)
}

/// `N` random bytes that are wiped on drop (keys).
pub fn secret<const N: usize>() -> Result<Zeroizing<[u8; N]>> {
    let mut b = Zeroizing::new([0u8; N]);
    fill(b.as_mut_slice())?;
    Ok(b)
}
