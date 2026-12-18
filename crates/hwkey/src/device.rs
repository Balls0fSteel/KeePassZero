//! The transport trait, its response and its errors.

use zeroize::Zeroizing;

/// An HMAC-SHA1 response is 20 bytes.
pub const RESPONSE_LEN: usize = 20;

/// A device's answer to a challenge. A secret: wiped on drop, `Debug` shows nothing.
#[derive(Clone, PartialEq, Eq)]
pub struct Response(pub(crate) Zeroizing<[u8; RESPONSE_LEN]>);

impl Response {
    pub fn new(bytes: [u8; RESPONSE_LEN]) -> Self {
        Response(Zeroizing::new(bytes))
    }

    /// From bytes a transport received; anything but 20 bytes is `BadResponse`.
    pub fn from_bytes(bytes: &[u8]) -> Result<Self, HwKeyError> {
        <[u8; RESPONSE_LEN]>::try_from(bytes)
            .map(Self::new)
            .map_err(|_| HwKeyError::BadResponse)
    }

    pub fn as_bytes(&self) -> &[u8; RESPONSE_LEN] {
        &self.0
    }
}

impl std::fmt::Debug for Response {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Response(..)")
    }
}

/// Why a challenge-response step failed. Holds no secret content.
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub enum HwKeyError {
    /// No device found (not plugged in, not in range, no permission).
    NoDevice,
    /// The device did not answer in time.
    Timeout,
    /// The device waited for a touch and none came.
    TouchNotGiven,
    /// The user (or the app) cancelled the wait.
    Cancelled,
    /// The device answered with something that is not a 20-byte response.
    BadResponse,
    /// Hardware keys are used with KDBX 4 only; this database is older.
    UnsupportedFormat,
    /// The KDF parameters give a challenge of a shape this version does not know (an
    /// Argon2 salt that is not 32 bytes): the convention is unverified there, so no
    /// hardware key is used rather than guessing.
    UnsupportedChallenge,
    /// The device answered a repeated challenge differently from when the database was
    /// opened: another device, another slot secret, or a device that is not deterministic.
    /// A save would silently change the database's key, so nothing is written.
    Mismatch,
    /// Another failure reading or deriving keys (wrong KDF parameters, cancelled KDF, ...).
    Kdbx(kpz_kdbx::Error),
}

impl std::fmt::Display for HwKeyError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            HwKeyError::NoDevice => f.write_str("no hardware key found"),
            HwKeyError::Timeout => f.write_str("the hardware key did not answer in time"),
            HwKeyError::TouchNotGiven => f.write_str("the hardware key was not touched"),
            HwKeyError::Cancelled => f.write_str("waiting for the hardware key was cancelled"),
            HwKeyError::BadResponse => f.write_str("the hardware key gave an invalid response"),
            HwKeyError::UnsupportedFormat => {
                f.write_str("hardware keys are supported for KDBX 4 databases only")
            }
            HwKeyError::UnsupportedChallenge => f.write_str(
                "this database's key derivation gives a hardware-key challenge that is not supported",
            ),
            HwKeyError::Mismatch => f.write_str("the hardware key is not the one that opened this database"),
            HwKeyError::Kdbx(e) => e.fmt(f),
        }
    }
}

impl std::error::Error for HwKeyError {}

impl From<kpz_kdbx::Error> for HwKeyError {
    fn from(e: kpz_kdbx::Error) -> Self {
        HwKeyError::Kdbx(e)
    }
}

/// The transport: send a challenge to the device, get its response.
///
/// Implemented by the platform (a USB or smart-card session on the Mac, NFC on iOS) and by
/// [`crate::SoftwareKey`] for tests. May block while the device waits for a touch, so call
/// it off the UI thread. The challenge is what [`crate::challenge_for_kdf`] gives (32
/// bytes); any padding the device protocol needs is the transport's job.
pub trait ChallengeResponse {
    fn respond(&self, challenge: &[u8]) -> Result<Response, HwKeyError>;
}
