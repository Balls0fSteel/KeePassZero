//! Composite-key composition with a hardware key, and the unlock and save flows.

use crate::Result;
use crate::device::{ChallengeResponse, HwKeyError, Response};
use kpz_kdbx::crypto::kdf::Kdf;
use kpz_kdbx::header::OuterHeader;
use kpz_kdbx::secret::Key32;
use kpz_kdbx::{CancelToken, CompositeKey, DerivedKey};
use sha2::{Digest, Sha256};
use zeroize::Zeroizing;

/// The challenge for a KDF: its seed (AES-KDF) or salt (Argon2), 32 bytes.
///
/// *To verify black-box against a KeePassXC YubiKey database (M7 hand check):* that the
/// challenge for KDBX 4 is the KDF seed, sent unpadded as the transport's input. Believed
/// from docs/KDBX.md. Because the seed is renewed on every save (D18), a save must ask the
/// device again ([`prepare_save`]).
pub fn challenge_for_kdf(kdf: &Kdf) -> Vec<u8> {
    match kdf {
        Kdf::Aes { seed, .. } => seed.to_vec(),
        Kdf::Argon2 { salt, .. } => salt.clone(),
    }
}

/// Length of every challenge this crate sends: the 32-byte AES-KDF seed or Argon2 salt.
const CHALLENGE_LEN: usize = 32;

/// [`challenge_for_kdf`], refusing a challenge that is not 32 bytes (an Argon2 salt of
/// another length): how a device and KeePassXC treat that is unverified (M7 hand check), so
/// no hardware key is used with it (`UnsupportedChallenge`) before the device is asked.
fn checked_challenge(kdf: &Kdf) -> Result<Vec<u8>> {
    let c = challenge_for_kdf(kdf);
    if c.len() == CHALLENGE_LEN {
        Ok(c)
    } else {
        Err(HwKeyError::UnsupportedChallenge)
    }
}

/// Proof of the device that opened the database: a keyed hash of the open-time challenge
/// and response, kept for the session. Before the first save the device is asked the same
/// challenge again ([`OpenProof::check`]); another device, another slot secret or a
/// non-deterministic one would otherwise re-key the file on that save without a word.
///
/// The key is a random per-session salt; the response itself is not kept.
pub struct OpenProof {
    salt: [u8; 32],
    challenge: Vec<u8>,
    tag: [u8; 32],
}

impl OpenProof {
    fn new(challenge: &[u8], response: &Response) -> Result<Self> {
        let salt = kpz_kdbx::crypto::random::bytes::<32>()?;
        let tag = Self::tag_of(&salt, challenge, response);
        Ok(OpenProof {
            salt,
            challenge: challenge.to_vec(),
            tag,
        })
    }

    fn tag_of(salt: &[u8; 32], challenge: &[u8], response: &Response) -> [u8; 32] {
        let mut h = Sha256::new();
        h.update(salt);
        h.update(challenge);
        h.update(response.as_bytes());
        h.finalize().into()
    }

    /// Ask `device` the open-time challenge again. `Mismatch` when the answer differs;
    /// device errors pass through.
    pub fn check(&self, device: &dyn ChallengeResponse) -> Result<()> {
        let response = device.respond(&self.challenge)?;
        let tag = Self::tag_of(&self.salt, &self.challenge, &response);
        // Constant time, though the tag is no secret worth a timing attack.
        let diff = tag.iter().zip(self.tag.iter()).fold(0u8, |a, (x, y)| a | (x ^ y));
        if diff == 0 {
            Ok(())
        } else {
            Err(HwKeyError::Mismatch)
        }
    }
}

impl std::fmt::Debug for OpenProof {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("OpenProof(..)")
    }
}

/// The 32-byte composite-key part a response becomes. THE one place that decides how a
/// response enters the key: SHA-256 of the 20 response bytes, appended to the composite
/// key after the password and key-file parts ([`CompositeKey::with_part`]).
///
/// *To verify black-box against a KeePassXC YubiKey database (M7 hand check):* the hash
/// (SHA-256 of the response) and the position (after password and key file). Until then a
/// database made here with a hardware key is not known to open in KeePassXC.
pub fn key_part(response: &Response) -> Key32 {
    Zeroizing::new(Sha256::digest(response.as_bytes()).into())
}

/// `base` plus the response part for `challenge`, and the proof of that answer.
fn with_response(
    base: &CompositeKey,
    challenge: &[u8],
    device: &dyn ChallengeResponse,
) -> Result<(CompositeKey, OpenProof)> {
    let response = device.respond(challenge)?;
    let proof = OpenProof::new(challenge, &response)?;
    Ok((base.clone().with_part(key_part(&response)), proof))
}

/// The key that opens the database whose header is `header`: `base` (password, key file)
/// plus the device's response to the header's KDF seed. KDBX 4 only (`UnsupportedFormat`
/// otherwise, before the device is asked: the KDBX 3.1 convention is unknown).
pub fn unlock_key_for_header(
    base: &CompositeKey,
    header: &OuterHeader,
    device: &dyn ChallengeResponse,
) -> Result<CompositeKey> {
    unlock_key_with_proof(base, header, device).map(|(key, _)| key)
}

/// [`unlock_key_for_header`] plus the [`OpenProof`] to keep for the session.
pub fn unlock_key_with_proof(
    base: &CompositeKey,
    header: &OuterHeader,
    device: &dyn ChallengeResponse,
) -> Result<(CompositeKey, OpenProof)> {
    if header.version.major < 4 {
        return Err(HwKeyError::UnsupportedFormat);
    }
    with_response(base, &checked_challenge(&header.kdf)?, device)
}

/// [`unlock_key_for_header`] reading the header from the database bytes.
pub fn unlock_key(base: &CompositeKey, bytes: &[u8], device: &dyn ChallengeResponse) -> Result<CompositeKey> {
    unlock_key_for_header(base, &kpz_kdbx::read_header(bytes)?, device)
}

/// What a save with a hardware key needs: the key derived for the new seed, and the full
/// composite key (to verify the saved bytes with, or to keep for the session).
pub struct SaveKeys {
    /// For `Vault::save_derived`: carries the renewed KDF; no KDF runs in the save.
    pub derived: DerivedKey,
    /// `base` plus the response for the renewed seed: opens the file the save writes.
    pub composite: CompositeKey,
    /// Proof of the device's answer to the NEW seed: the session keeps it when it has none
    /// yet (a database created in this session).
    pub proof: OpenProof,
}

impl std::fmt::Debug for SaveKeys {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("SaveKeys").finish_non_exhaustive()
    }
}

/// Prepare a save: renew the seed of `kdf` (the vault's `header().kdf`; D18), ask the
/// device for the response to the NEW seed, and run the KDF. Write nothing before this
/// returns: a missing or refusing device is an `Err` here and the file stays as it was.
/// Then `Vault::save_derived(&keys.derived, ..)` and verify with `keys.composite`.
///
/// Check what does not need the device first (`Vault::check_savable`), so nobody touches a
/// key for a save that is refused anyway. `renew_seed: false` keeps the seed (and so the
/// challenge); it exists for tests.
pub fn prepare_save(
    base: &CompositeKey,
    kdf: &Kdf,
    renew_seed: bool,
    device: &dyn ChallengeResponse,
    cancel: Option<&CancelToken>,
) -> Result<SaveKeys> {
    let mut kdf = kdf.clone();
    if renew_seed {
        kdf.renew_seed()?;
    }
    kdf.check()?;
    let (composite, proof) = with_response(base, &checked_challenge(&kdf)?, device)?;
    let derived = DerivedKey::derive(kdf, &composite, cancel)?;
    Ok(SaveKeys {
        derived,
        composite,
        proof,
    })
}
