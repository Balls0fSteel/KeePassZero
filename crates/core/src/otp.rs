//! One-time codes (M3): HOTP and TOTP (RFC 4226, RFC 6238) and Steam codes, read from
//! every common convention (KDBX.md "Conventions", D14) and written back in the form the
//! entry already uses. The caller passes the time in (D6).
//!
//! Conventions read: the `otp` attribute holding an `otpauth://` URI (KeePassXC);
//! KeePass 2.x `TimeOtp-*` and `HmacOtp-*` attributes (secret as UTF-8, hex, base32 or
//! base64); the older `TOTP Seed` / `TOTP Settings` pair.
//!
//! Skeleton from the M3 push; the OTP worker fills it in.

use kpz_kdbx::secret::{SecretBytes, SecretString};

use crate::time::Timestamp;
use crate::uuid::Uuid;
use crate::vault::Vault;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Algorithm {
    Sha1,
    Sha256,
    Sha512,
}

/// How the code is written.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Encoder {
    /// Decimal digits (6 to 10).
    Digits(u8),
    /// Steam Guard: 5 characters from Steam's alphabet.
    Steam,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum OtpKind {
    /// Time-based, with a period in seconds.
    Totp { period: u32 },
    /// Counter-based.
    Hotp { counter: u64 },
}

/// Where the settings were found, and how a change is written back.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Convention {
    /// `otp` attribute with an `otpauth://` URI.
    OtpAuthUri,
    /// KeePass 2.x `TimeOtp-*` attributes.
    KeePassTimeOtp,
    /// KeePass 2.x `HmacOtp-*` attributes.
    KeePassHmacOtp,
    /// `TOTP Seed` and `TOTP Settings`.
    LegacySeedSettings,
}

/// Parsed settings. `Debug` never shows the secret.
#[derive(Clone)]
pub struct OtpSettings {
    pub secret: SecretBytes,
    pub algorithm: Algorithm,
    pub encoder: Encoder,
    pub kind: OtpKind,
    /// Label parts of an `otpauth://` URI, kept for writing back.
    pub issuer: Option<String>,
    pub account: Option<String>,
    pub convention: Convention,
}

impl std::fmt::Debug for OtpSettings {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("OtpSettings")
            .field("algorithm", &self.algorithm)
            .field("encoder", &self.encoder)
            .field("kind", &self.kind)
            .field("convention", &self.convention)
            .finish_non_exhaustive()
    }
}

/// A code ready to show or copy.
pub struct OtpCode {
    pub code: SecretString,
    /// TOTP: the period, and the seconds left in the current one. HOTP: both 0.
    pub period: u32,
    pub remaining: u32,
}

impl std::fmt::Debug for OtpCode {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("OtpCode")
            .field("period", &self.period)
            .field("remaining", &self.remaining)
            .finish_non_exhaustive()
    }
}

/// Errors carry no part of the secret or the URI.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum OtpError {
    /// The settings are present but unreadable (bad URI, bad encoding, unknown algorithm).
    Malformed(&'static str),
    /// Readable but outside what we support (digits, period).
    Unsupported(&'static str),
    /// The time is before 1970 or too far ahead.
    BadTime,
}

impl std::fmt::Display for OtpError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            OtpError::Malformed(why) => write!(f, "one-time code settings are malformed: {why}"),
            OtpError::Unsupported(why) => write!(f, "one-time code settings are unsupported: {why}"),
            OtpError::BadTime => f.write_str("the time is out of range for a one-time code"),
        }
    }
}

impl std::error::Error for OtpError {}

/// Parse an `otpauth://totp/...` or `otpauth://hotp/...` URI.
pub fn parse_uri(uri: &str) -> Result<OtpSettings, OtpError> {
    let _ = uri;
    Err(OtpError::Malformed("not built yet"))
}

/// The code for `settings` at `now` (TOTP) or at its counter (HOTP).
pub fn code(settings: &OtpSettings, now: Timestamp) -> Result<OtpCode, OtpError> {
    let _ = (settings, now);
    Err(OtpError::Malformed("not built yet"))
}

impl Vault {
    /// The one-time-code settings of `entry`, from whichever convention it uses.
    /// `Ok(None)` when it has none.
    pub fn otp_settings(&self, entry: &Uuid) -> Result<Option<OtpSettings>, OtpError> {
        let _ = entry;
        Ok(None)
    }

    /// The current code of `entry` at `now`. `Ok(None)` when it has no OTP settings.
    pub fn otp(&self, entry: &Uuid, now: Timestamp) -> Result<Option<OtpCode>, OtpError> {
        match self.otp_settings(entry)? {
            Some(s) => code(&s, now).map(Some),
            None => Ok(None),
        }
    }
}
