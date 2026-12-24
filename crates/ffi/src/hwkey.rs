//! The hardware-key callback interface (D15, M7): the platform implements [`HardwareKey`]
//! (USB or smart card on the Mac, NFC on iOS); the adapter here checks its answer and
//! plugs it into `kpz_hwkey`. Errors hold no content.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};

use kpz_hwkey::{ChallengeResponse, FeatureReports, HwKeyError, OtpHidKey, REPORT_LEN, Response, Slot};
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
///
/// The flag says that the device was seen to be the right one. Any error clears it: the
/// device may have been unplugged, and another one may answer next.
pub(crate) struct Device(pub(crate) Arc<dyn HardwareKey>, pub(crate) Arc<AtomicBool>);

impl ChallengeResponse for Device {
    fn respond(&self, challenge: &[u8]) -> Result<Response, HwKeyError> {
        let mut bytes = self
            .0
            .respond(challenge.to_vec())
            .inspect_err(|_| self.1.store(false, Ordering::SeqCst))?;
        let response = Response::from_bytes(&bytes);
        wipe(&mut bytes);
        response
    }
}

// ---- YubiKey over HID feature reports (D15, M7) ----------------------------------------

/// Raw access to a YubiKey's OTP HID interface (the keyboard-class interface of vendor
/// `0x1050`; see `kpz_hwkey::YUBICO_VENDOR_ID`): the platform (IOKit on the Mac,
/// `HidD_SetFeature` and `HidD_GetFeature` on Windows) sends and reads 8-byte feature
/// reports; the whole challenge-response protocol is in Rust ([`YubiKeyOtp`]).
///
/// Reports are exactly 8 bytes (7 data bytes and a flag byte) without any report ID: if
/// the platform's API needs a leading ID byte (Windows: a 0 byte), adding and removing it
/// is the platform's job. Calls may block briefly. A vanished device is `NoDevice`, also when
/// a key is attached again by then: only the next call may use that one. The vault then asks
/// once more and checks that it is the same key.
/// Implementations must not keep or log reports (they carry challenge and response).
#[uniffi::export(with_foreign)]
pub trait HidReports: Send + Sync {
    /// Send one 8-byte feature report to the device.
    fn set_feature(&self, report: Vec<u8>) -> Result<(), HardwareKeyError>;
    /// Read the device's current 8-byte feature report; any other length is a failure.
    fn get_feature(&self) -> Result<Vec<u8>, HardwareKeyError>;
}

/// The foreign reports as the protocol sees them.
struct Reports(Arc<dyn HidReports>);

impl FeatureReports for Reports {
    fn set_feature(&self, report: &[u8; REPORT_LEN]) -> Result<(), HwKeyError> {
        self.0.set_feature(report.to_vec()).map_err(HwKeyError::from)
    }

    fn get_feature(&self) -> Result<[u8; REPORT_LEN], HwKeyError> {
        let mut bytes = self.0.get_feature()?;
        let report = <[u8; REPORT_LEN]>::try_from(bytes.as_slice()).map_err(|_| HwKeyError::BadResponse);
        wipe(&mut bytes);
        report
    }
}

fn to_ffi(e: HwKeyError) -> HardwareKeyError {
    match e {
        HwKeyError::NoDevice => HardwareKeyError::NoDevice,
        HwKeyError::Timeout => HardwareKeyError::Timeout,
        HwKeyError::TouchNotGiven => HardwareKeyError::TouchNotGiven,
        HwKeyError::Cancelled => HardwareKeyError::Cancelled,
        _ => HardwareKeyError::Failed,
    }
}

/// A YubiKey slot (HMAC-SHA1 challenge-response) over a platform's [`HidReports`].
///
/// Is itself a [`HardwareKey`]: pass it wherever the vault takes one
/// (`Vault.openWithHardwareKey`, `createWithHardwareKey`, ...). `respond` blocks until the
/// key answers (touch), so call the vault off the main thread; [`YubiKeyOtp::cancel`] may
/// be called from any thread to end a wait with `Cancelled`.
#[derive(uniffi::Object)]
pub struct YubiKeyOtp {
    key: OtpHidKey<Reports>,
    cancel: Arc<AtomicBool>,
    /// How many `respond` calls are running or waiting for the process-wide exchange lock. Guards
    /// `cancel`, so a cancel that arrives with nothing running is dropped (R3) and one that
    /// arrives during a call cannot leak into the next.
    in_flight: Mutex<u32>,
}

#[uniffi::export]
impl YubiKeyOtp {
    /// `slot` is 1 or 2 (the slot that holds the HMAC-SHA1 secret); anything else is
    /// `Failed`.
    #[uniffi::constructor]
    pub fn new(reports: Arc<dyn HidReports>, slot: u8) -> Result<Arc<Self>, HardwareKeyError> {
        let slot = match slot {
            1 => Slot::One,
            2 => Slot::Two,
            _ => return Err(HardwareKeyError::Failed),
        };
        let cancel = Arc::new(AtomicBool::new(false));
        Ok(Arc::new(YubiKeyOtp {
            key: OtpHidKey::new(Reports(reports), slot, cancel.clone()),
            cancel,
            in_flight: Mutex::new(0),
        }))
    }

    /// Ends a `respond` that is running, or waiting for its turn on the key (one exchange
    /// at a time in the whole process), with `Cancelled`. With nothing running the call
    /// is dropped: it does not cancel the next `respond`, so a Cancel that arrives just
    /// after the key answered is harmless. Safe from any thread.
    pub fn cancel(&self) {
        if let Ok(running) = self.in_flight.lock()
            && *running > 0
        {
            self.cancel.store(true, Ordering::SeqCst);
        }
    }

    fn set_in_flight(&self, running: bool) {
        if let Ok(mut g) = self.in_flight.lock() {
            *g = if running {
                g.saturating_add(1)
            } else {
                g.saturating_sub(1)
            };
            // No request is left over: the first call starts clean, the last to finish
            // leaves nothing for the next.
            if (running && *g <= 1) || *g == 0 {
                self.cancel.store(false, Ordering::SeqCst);
            }
        }
    }
}

#[uniffi::export]
impl HardwareKey for YubiKeyOtp {
    fn respond(&self, challenge: Vec<u8>) -> Result<Vec<u8>, HardwareKeyError> {
        let mut challenge = challenge;
        self.set_in_flight(true);
        let result = self.key.respond(&challenge);
        self.set_in_flight(false);
        wipe(&mut challenge);
        result.map(|r| r.as_bytes().to_vec()).map_err(to_ffi)
    }
}
