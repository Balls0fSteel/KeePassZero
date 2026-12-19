//! Hardware-key challenge-response for KDBX (D15, M7): HMAC-SHA1 as a YubiKey slot
//! computes it. The key's response is one more part of the composite key.
//!
//! This crate holds the protocol side: the [`ChallengeResponse`] transport trait (the
//! platform implements it: USB or smart card on the Mac, NFC or USB-C on iOS), where the
//! response enters the composite key ([`key_part`], the one place), and the unlock and
//! save flows ([`unlock_key`], [`prepare_save`]). [`SoftwareKey`] is a fake device for
//! tests and the headless CLI.
//!
//! Responses are secrets: wiped on drop, never in `Debug`, errors or logs.
//!
//! **Not verified yet** (M7 hand check, docs/work/m7-hwkey.md): that KeePassXC composes
//! its YubiKey databases the way [`key_part`] and [`challenge_for_kdf`] do.

#![forbid(unsafe_code)]

mod device;
mod flow;
mod otp_hid;
#[cfg(any(test, feature = "simulator"))]
pub mod simulator;
mod software;

pub use device::{ChallengeResponse, HwKeyError, RESPONSE_LEN, Response};
pub use flow::{
    OpenProof, SaveKeys, challenge_for_kdf, key_part, prepare_save, unlock_key, unlock_key_for_header,
    unlock_key_with_proof,
};
pub use otp_hid::{FeatureReports, OTP_USAGE, OTP_USAGE_PAGE, OtpHidKey, REPORT_LEN, Slot, YUBICO_VENDOR_ID};
pub use software::SoftwareKey;

pub type Result<T> = std::result::Result<T, HwKeyError>;
