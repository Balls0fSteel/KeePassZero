//! The hardware-key callback interface (D15, M7): the platform implements [`HardwareKey`]
//! (USB or smart card on the Mac, NFC on iOS); the adapter here checks its answer and
//! plugs it into `kpz_hwkey`. Errors hold no content.

use std::sync::Arc;

use kpz_hwkey::{ChallengeResponse, HwKeyError, Response};
use kpz_kdbx::secret::wipe;

/// Why the device could not answer. No data: nothing here can hold a secret.
#[derive(Debug, Clone, Copy, PartialEq, Eq, uniffi::Error)]
pub enum HardwareKeyError {
    /// No device found (not plugged in, out of range, no permission).
    NoDevice,
    /// The device did not answer in time.
    Timeout,
    /// The device waited for a touch and none came.
    TouchNotGiven,
    /// The user cancelled the wait.
    Cancelled,
    /// Any other failure of the transport.
    Failed,
}

impl std::fmt::Display for HardwareKeyError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(match self {
            HardwareKeyError::NoDevice => "no hardware key found",
            HardwareKeyError::Timeout => "the hardware key did not answer in time",
            HardwareKeyError::TouchNotGiven => "the hardware key was not touched",
            HardwareKeyError::Cancelled => "waiting for the hardware key was cancelled",
            HardwareKeyError::Failed => "the hardware key failed",
        })
    }
}

impl std::error::Error for HardwareKeyError {}

/// A Swift (or other foreign) callback that throws something that is not a
/// `HardwareKeyError` counts as a failure of the device.
impl From<uniffi::UnexpectedUniFFICallbackError> for HardwareKeyError {
    fn from(_: uniffi::UnexpectedUniFFICallbackError) -> Self {
        HardwareKeyError::Failed
    }
}

impl From<HardwareKeyError> for HwKeyError {
    fn from(e: HardwareKeyError) -> Self {
        match e {
            HardwareKeyError::NoDevice => HwKeyError::NoDevice,
            HardwareKeyError::Timeout => HwKeyError::Timeout,
            HardwareKeyError::TouchNotGiven => HwKeyError::TouchNotGiven,
            HardwareKeyError::Cancelled => HwKeyError::Cancelled,
            HardwareKeyError::Failed => HwKeyError::BadResponse,
        }
    }
}

/// A challenge-response device the platform provides (HMAC-SHA1, as a YubiKey slot).
///
/// `respond` gets the 32-byte KDF seed and returns the device's 20-byte response; any
/// padding the device protocol needs is the implementation's job. It may block while the
/// device waits for a touch: the vault calls it from the thread that called the vault, so
/// frontends call those APIs off the main thread. A response that is not 20 bytes is a
/// failed device. Implementations must not keep or log challenges' responses.
#[uniffi::export(with_foreign)]
pub trait HardwareKey: Send + Sync {
    fn respond(&self, challenge: Vec<u8>) -> Result<Vec<u8>, HardwareKeyError>;
}

/// The device as `kpz_hwkey` sees it.
pub(crate) struct Device(pub(crate) Arc<dyn HardwareKey>);

impl ChallengeResponse for Device {
    fn respond(&self, challenge: &[u8]) -> Result<Response, HwKeyError> {
        let mut bytes = self.0.respond(challenge.to_vec())?;
        let response = Response::from_bytes(&bytes);
        wipe(&mut bytes);
        response
    }
}
