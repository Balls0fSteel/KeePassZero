//! The weak-KDF floor (owner decision 2026-12-19): settings below it get a warning in the
//! apps, never a refusal. The floor sits below every default this project writes
//! (Argon2id 64 MiB, 2 iterations, 2 lanes) and below what a "one second" setting gives
//! on a current machine, so a warning means the settings are unusual, not just modest.

use kpz_kdbx::crypto::kdf::Kdf;

/// Argon2 memory below which the KDF is weak, in bytes (32 MiB).
pub const MIN_ARGON2_MEMORY: u64 = 32 << 20;
/// Argon2 iterations below which the KDF is weak.
pub const MIN_ARGON2_ITERATIONS: u64 = 2;
/// AES-KDF rounds below which the KDF is weak.
pub const MIN_AES_ROUNDS: u64 = 100_000;

/// Why settings are under the floor. Argon2 settings that fail both checks report the
/// memory first.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum KdfWeakness {
    /// Argon2 memory below [`MIN_ARGON2_MEMORY`].
    LowMemory,
    /// Argon2 iterations below [`MIN_ARGON2_ITERATIONS`].
    FewIterations,
    /// AES-KDF rounds below [`MIN_AES_ROUNDS`].
    FewRounds,
}

/// `None` when the settings reach the floor.
pub fn kdf_weakness(kdf: &Kdf) -> Option<KdfWeakness> {
    match kdf {
        Kdf::Aes { rounds, .. } => aes_weakness(*rounds),
        Kdf::Argon2 {
            memory, iterations, ..
        } => argon2_weakness(*memory, *iterations),
    }
}

/// Argon2 (d or id) with `memory` in bytes.
pub fn argon2_weakness(memory: u64, iterations: u64) -> Option<KdfWeakness> {
    if memory < MIN_ARGON2_MEMORY {
        Some(KdfWeakness::LowMemory)
    } else if iterations < MIN_ARGON2_ITERATIONS {
        Some(KdfWeakness::FewIterations)
    } else {
        None
    }
}

pub fn aes_weakness(rounds: u64) -> Option<KdfWeakness> {
    (rounds < MIN_AES_ROUNDS).then_some(KdfWeakness::FewRounds)
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;

    #[test]
    fn argon2_edges() {
        assert_eq!(
            argon2_weakness(MIN_ARGON2_MEMORY - 1, 2),
            Some(KdfWeakness::LowMemory)
        );
        assert_eq!(argon2_weakness(MIN_ARGON2_MEMORY, 2), None);
        assert_eq!(argon2_weakness(MIN_ARGON2_MEMORY + 1, 2), None);
        assert_eq!(argon2_weakness(64 << 20, 1), Some(KdfWeakness::FewIterations));
        assert_eq!(argon2_weakness(64 << 20, 2), None);
        assert_eq!(argon2_weakness(64 << 20, 3), None);
        assert_eq!(argon2_weakness(8 << 20, 1), Some(KdfWeakness::LowMemory));
        assert_eq!(argon2_weakness(0, 0), Some(KdfWeakness::LowMemory));
    }

    #[test]
    fn aes_edges() {
        assert_eq!(aes_weakness(MIN_AES_ROUNDS - 1), Some(KdfWeakness::FewRounds));
        assert_eq!(aes_weakness(MIN_AES_ROUNDS), None);
        assert_eq!(aes_weakness(MIN_AES_ROUNDS + 1), None);
    }

    #[test]
    fn on_real_kdfs_and_the_defaults() {
        // The defaults of the apps and the CLI (64 MiB, 2 iterations, 2 lanes).
        assert_eq!(kdf_weakness(&Kdf::new_argon2id(64 << 20, 2, 2).unwrap()), None);
        assert_eq!(
            kdf_weakness(&Kdf::new_argon2id(8 << 20, 1, 1).unwrap()),
            Some(KdfWeakness::LowMemory)
        );
        assert_eq!(
            kdf_weakness(&Kdf::new_aes(10).unwrap()),
            Some(KdfWeakness::FewRounds)
        );
        assert_eq!(kdf_weakness(&Kdf::new_aes(6_000_000).unwrap()), None);
    }
}
