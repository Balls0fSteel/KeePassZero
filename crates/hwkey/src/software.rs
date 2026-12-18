//! A software stand-in for a device, for tests and the headless CLI.

use crate::device::{ChallengeResponse, HwKeyError, Response};
use hmac::{Hmac, KeyInit, Mac};
use sha1::Sha1;
use std::sync::Mutex;
use zeroize::Zeroizing;

/// Computes HMAC-SHA1 over the challenge with a secret it holds, as a device slot does.
/// Remembers the challenges it was asked (they are KDF seeds, not secrets) so tests can
/// check what a save asked.
pub struct SoftwareKey {
    secret: Option<Zeroizing<Vec<u8>>>,
    failure: Option<HwKeyError>,
    asked: Mutex<Vec<Vec<u8>>>,
}

impl SoftwareKey {
    /// A device with this slot secret (a real slot holds 20 bytes; any length works here).
    pub fn new(secret: &[u8]) -> Self {
        SoftwareKey {
            secret: Some(Zeroizing::new(secret.to_vec())),
            failure: None,
            asked: Mutex::new(Vec::new()),
        }
    }

    /// No device plugged in: every ask fails with `NoDevice`.
    pub fn absent() -> Self {
        SoftwareKey {
            secret: None,
            failure: None,
            asked: Mutex::new(Vec::new()),
        }
    }

    /// A device whose every ask fails with `error` (timeout, no touch, cancelled).
    pub fn failing(error: HwKeyError) -> Self {
        SoftwareKey {
            secret: None,
            failure: Some(error),
            asked: Mutex::new(Vec::new()),
        }
    }

    /// The challenges asked so far, oldest first.
    pub fn challenges_asked(&self) -> Vec<Vec<u8>> {
        self.asked.lock().map(|g| g.clone()).unwrap_or_default()
    }
}

impl std::fmt::Debug for SoftwareKey {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("SoftwareKey").finish_non_exhaustive()
    }
}

impl ChallengeResponse for SoftwareKey {
    fn respond(&self, challenge: &[u8]) -> Result<Response, HwKeyError> {
        if let Ok(mut g) = self.asked.lock() {
            g.push(challenge.to_vec());
        }
        if let Some(e) = &self.failure {
            return Err(e.clone());
        }
        let secret = self.secret.as_ref().ok_or(HwKeyError::NoDevice)?;
        // HMAC accepts a key of any length, so this does not fail; mapped anyway.
        let mut mac = <Hmac<Sha1> as KeyInit>::new_from_slice(secret).map_err(|_| HwKeyError::BadResponse)?;
        mac.update(challenge);
        Response::from_bytes(&mac.finalize().into_bytes())
    }
}
