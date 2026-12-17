//! Quick-unlock material (D13, D20): what the app wraps with its Secure Enclave key after
//! a full unlock, and what `Vault.openWithQuickUnlock` takes back.
//!
//! Format, version 1, 97 bytes:
//!
//! | Offset | Length | Content |
//! |---|---|---|
//! | 0 | 1 | Version, `0x01` |
//! | 1 | 32 | Composite key: SHA-256 over the key parts (password hash, key-file key, ...) |
//! | 33 | 32 | Transformed key: the KDF's output for that composite key |
//! | 65 | 32 | KDF fingerprint (`kpz_kdbx::crypto::kdf::Kdf::fingerprint`): seed and parameters |
//!
//! The password itself is never part of it. Anything else (another length or version) is
//! refused as `WrongKey`. The bytes are held only in wiping containers on the Rust side;
//! the copy Swift receives is `Data` and should be wrapped and dropped at once.

use kpz_kdbx::secret::{Key32, SecretBytes, key32};

pub(crate) const VERSION: u8 = 1;
pub(crate) const LEN: usize = 1 + 32 * 3;

/// Parsed material. `Debug` shows nothing.
pub(crate) struct Material {
    pub(crate) composite: Key32,
    pub(crate) transformed: Key32,
    pub(crate) fingerprint: [u8; 32],
}

impl std::fmt::Debug for Material {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Material").finish_non_exhaustive()
    }
}

impl Material {
    pub(crate) fn parse(bytes: &[u8]) -> Option<Material> {
        if bytes.len() != LEN || bytes.first() != Some(&VERSION) {
            return None;
        }
        let fingerprint = bytes.get(65..97)?.try_into().ok()?;
        Some(Material {
            composite: key32(bytes.get(1..33)?)?,
            transformed: key32(bytes.get(33..65)?)?,
            fingerprint,
        })
    }

    pub(crate) fn encode(
        composite: &[u8; 32],
        transformed: &[u8; 32],
        fingerprint: &[u8; 32],
    ) -> SecretBytes {
        // Reserved to its final size, so it never moves (a grown buffer would be freed
        // unwiped).
        let mut out = SecretBytes::new(Vec::with_capacity(LEN));
        let v = out.as_mut_vec();
        v.push(VERSION);
        v.extend_from_slice(composite);
        v.extend_from_slice(transformed);
        v.extend_from_slice(fingerprint);
        out
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, clippy::indexing_slicing)]

    use super::*;

    #[test]
    fn round_trip_and_refusals() {
        let m = Material::encode(&[1; 32], &[2; 32], &[3; 32]);
        assert_eq!(m.len(), LEN);
        assert_eq!(m.as_bytes()[0], VERSION);
        let p = Material::parse(m.as_bytes()).unwrap();
        assert_eq!(
            (*p.composite, *p.transformed, p.fingerprint),
            ([1; 32], [2; 32], [3; 32])
        );
        assert_eq!(format!("{p:?}"), "Material { .. }");
        assert!(Material::parse(&m.as_bytes()[..LEN - 1]).is_none());
        let mut other = m.as_bytes().to_vec();
        other[0] = 2;
        assert!(Material::parse(&other).is_none());
        other.push(0);
        assert!(Material::parse(&other).is_none());
        assert!(Material::parse(&[]).is_none());
    }
}
