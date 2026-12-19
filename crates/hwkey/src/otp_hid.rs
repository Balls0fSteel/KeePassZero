//! YubiKey OTP-interface HMAC-SHA1 challenge-response over 8-byte HID feature reports.
//!
//! The platform supplies only [`FeatureReports`] (IOKit on the Mac, `HidD_SetFeature` and
//! `HidD_GetFeature` on Windows) for the key's OTP interface (the keyboard-class HID
//! interface, see [`YUBICO_VENDOR_ID`], [`OTP_USAGE_PAGE`], [`OTP_USAGE`]); everything
//! above that is here: the 70-byte frame, the CRC-16, the sequence-numbered reports, the
//! wait for the write-ready flag, the response polling with touch wait, timeout and
//! cancel, the response CRC check, and the reset of the device's read state.
//!
//! Constants, frame layout and the write and read loops follow Yubico's BSD-2-Clause
//! `yubikey-personalization` (`ykcore/ykdef.h`, `ykcore/ykcore.c`), checked against those
//! files; the notice is in THIRD-PARTY-NOTICES.md. **No real key has been tested yet**: the
//! items marked `UNVERIFIED` (the OTP interface's HID usage, the pad rule) are not in those
//! files and stay open until the owner's hand check (docs/work/m7-hwkey.md).
//!
//! Challenge and response bytes are secrets: frames and buffers are wiped, and nothing
//! here puts them in `Debug`, errors or logs.

// Every index below is a constant or loop-bounded index into a fixed-size array or a slice
// whose length was just checked.
#![allow(clippy::indexing_slicing)]

use crate::device::{ChallengeResponse, HwKeyError, RESPONSE_LEN, Response};
use std::sync::Arc;
use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};
use zeroize::Zeroizing;

/// USB vendor ID of Yubico (public USB-IF assignment).
pub const YUBICO_VENDOR_ID: u16 = 0x1050;
/// HID usage page of the OTP interface: Generic Desktop. UNVERIFIED on real hardware.
pub const OTP_USAGE_PAGE: u16 = 0x0001;
/// HID usage of the OTP interface: Keyboard (HID class 3, subclass 1, protocol 1; the
/// FIDO interface of the same key uses usage page 0xF1D0 and must not be opened here).
/// UNVERIFIED on real hardware.
pub const OTP_USAGE: u16 = 0x0006;

/// Bytes of one feature report as this module sees it: 7 data bytes and a flag/sequence
/// byte. If a platform's API needs a leading report ID byte (the OTP interface uses none,
/// so on Windows a 0 ID byte then the 8 bytes), adding and removing it is the platform's
/// job, not this module's.
pub const REPORT_LEN: usize = 8;

pub(crate) const DATA_PER_REPORT: usize = 7;
pub(crate) const PAYLOAD_LEN: usize = 64;
pub(crate) const FRAME_LEN: usize = PAYLOAD_LEN + 1 + 2 + 3; // payload, command, CRC, filler
pub(crate) const REPORTS_PER_FRAME: usize = FRAME_LEN / DATA_PER_REPORT; // 10
pub(crate) const FLAGS: usize = 7;

/// Set by the host on every written report; set by the device while it cannot take one.
pub(crate) const SLOT_WRITE_FLAG: u8 = 0x80;
/// The device has response bytes to read (sequence number in the low 5 bits).
pub(crate) const RESP_PENDING_FLAG: u8 = 0x40;
/// The device waits for a touch (seconds left in the low 5 bits).
pub(crate) const RESP_TIMEOUT_WAIT_FLAG: u8 = 0x20;
pub(crate) const SEQUENCE_MASK: u8 = 0x1f;
/// A write with this flag byte resets the device's read state.
pub(crate) const DUMMY_REPORT_WRITE: u8 = 0x8f;

/// Command byte for the HMAC-SHA1 challenge-response in slot 1 (`SLOT_CHAL_HMAC1`).
pub(crate) const CMD_CHAL_HMAC1: u8 = 0x30;
/// Command byte for slot 2 (`SLOT_CHAL_HMAC2`).
pub(crate) const CMD_CHAL_HMAC2: u8 = 0x38;

/// The CRC-16 residual of a message followed by its inverted CRC (little endian).
pub(crate) const CRC_RESIDUAL: u16 = 0xf0b8;
/// A response is the HMAC and its 2-byte CRC.
pub(crate) const RESPONSE_WITH_CRC: usize = RESPONSE_LEN + 2;
/// The device sends 7 data bytes a report: 4 reports hold the 22 bytes.
pub(crate) const MAX_RESPONSE_REPORTS: usize = 4;

/// Which slot of the key holds the HMAC-SHA1 secret.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Slot {
    One,
    Two,
}

impl Slot {
    fn command(self) -> u8 {
        match self {
            Slot::One => CMD_CHAL_HMAC1,
            Slot::Two => CMD_CHAL_HMAC2,
        }
    }
}

/// The raw transport: one 8-byte feature report at a time.
///
/// Implemented by the platform. Errors are returned as they are: a vanished device should
/// be `NoDevice`, anything else the platform cannot map `BadResponse`.
pub trait FeatureReports {
    /// Send one report (7 data bytes then the flag/sequence byte).
    fn set_feature(&self, report: &[u8; REPORT_LEN]) -> Result<(), HwKeyError>;
    /// Read the device's current report.
    fn get_feature(&self) -> Result<[u8; REPORT_LEN], HwKeyError>;
}

/// A YubiKey (or compatible) slot driven over its OTP HID interface.
pub struct OtpHidKey<R: FeatureReports> {
    reports: R,
    slot: Slot,
    cancel: Arc<AtomicBool>,
    timeout: Duration,
    poll: Duration,
}

/// One exchange at a time in the whole process (R2): every `OtpHidKey`, whatever its
/// transport object, may talk to the same physical key (one per unlock attempt, one per
/// open database, and the OS shares the HID handle), and two exchanges would interleave
/// their reports. A person has one touch at a time anyway. Waiting for it polls the
/// instance's cancel flag, so a cancelled waiter returns `Cancelled` and never starts.
static EXCHANGE: Mutex<()> = Mutex::new(());

impl<R: FeatureReports> std::fmt::Debug for OtpHidKey<R> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("OtpHidKey")
            .field("slot", &self.slot)
            .finish_non_exhaustive()
    }
}

impl<R: FeatureReports> OtpHidKey<R> {
    /// `cancel` set to true (from any thread) ends a running exchange with `Cancelled`.
    /// Default timeout 15 s (the wait for a touch); poll interval 20 ms.
    pub fn new(reports: R, slot: Slot, cancel: Arc<AtomicBool>) -> Self {
        OtpHidKey {
            reports,
            slot,
            cancel,
            timeout: Duration::from_secs(15),
            poll: Duration::from_millis(20),
        }
    }

    /// How long to wait for the response (including the touch) after the challenge went in.
    #[must_use]
    pub fn with_timeout(mut self, timeout: Duration) -> Self {
        self.timeout = timeout;
        self
    }

    /// Pause between polls of the device.
    #[must_use]
    pub fn with_poll_interval(mut self, poll: Duration) -> Self {
        self.poll = poll;
        self
    }

    fn check_cancel(&self) -> Result<(), HwKeyError> {
        if self.cancel.load(Ordering::SeqCst) {
            Err(HwKeyError::Cancelled)
        } else {
            Ok(())
        }
    }

    fn pause(&self) {
        std::thread::sleep(self.poll);
    }

    fn get(&self) -> Result<Zeroizing<[u8; REPORT_LEN]>, HwKeyError> {
        self.reports.get_feature().map(Zeroizing::new)
    }

    /// Reset the device's read state; failures are ignored (the exchange's result stands).
    fn reset(&self) {
        let mut r = [0u8; REPORT_LEN];
        r[FLAGS] = DUMMY_REPORT_WRITE;
        let _ = self.reports.set_feature(&r);
    }

    /// Wait until the device takes the next report (write flag clear), or `deadline`.
    fn wait_write_ready(&self, deadline: Instant) -> Result<(), HwKeyError> {
        loop {
            self.check_cancel()?;
            let r = self.get()?;
            if r[FLAGS] & SLOT_WRITE_FLAG == 0 {
                return Ok(());
            }
            if Instant::now() >= deadline {
                return Err(HwKeyError::Timeout);
            }
            self.pause();
        }
    }

    fn write_frame(&self, frame: &[u8; FRAME_LEN]) -> Result<(), HwKeyError> {
        // One budget for all 10 reports (R12), not one per report.
        let deadline = Instant::now() + self.timeout.min(Duration::from_secs(2));
        for seq in 0..REPORTS_PER_FRAME {
            let mut report = Zeroizing::new([0u8; REPORT_LEN]);
            let chunk = frame
                .get(seq * DATA_PER_REPORT..(seq + 1) * DATA_PER_REPORT)
                .ok_or(HwKeyError::BadResponse)?;
            report[..DATA_PER_REPORT].copy_from_slice(chunk);
            // All-zero reports after the first are left out (the device zero-fills); the
            // last always goes, it carries the command.
            if seq > 0 && seq < REPORTS_PER_FRAME - 1 && chunk.iter().all(|&b| b == 0) {
                continue;
            }
            report[FLAGS] = SLOT_WRITE_FLAG | (seq as u8 & SEQUENCE_MASK);
            self.wait_write_ready(deadline)?;
            self.reports.set_feature(&report)?;
        }
        Ok(())
    }

    fn read_response(
        &self,
        out: &mut [u8; MAX_RESPONSE_REPORTS * DATA_PER_REPORT],
    ) -> Result<(), HwKeyError> {
        let deadline = Instant::now() + self.timeout;
        let mut touch_seen = false;
        let mut have = 0usize; // reports taken
        loop {
            self.check_cancel()?;
            let r = self.get()?;
            let flags = r[FLAGS];
            if flags & RESP_PENDING_FLAG != 0 {
                let seq = (flags & SEQUENCE_MASK) as usize;
                if seq != have {
                    return Err(HwKeyError::BadResponse);
                }
                let dst = out
                    .get_mut(have * DATA_PER_REPORT..(have + 1) * DATA_PER_REPORT)
                    .ok_or(HwKeyError::BadResponse)?;
                dst.copy_from_slice(&r[..DATA_PER_REPORT]);
                have += 1;
                if have * DATA_PER_REPORT >= RESPONSE_WITH_CRC {
                    return Ok(());
                }
                continue; // the next report is ready now
            }
            if have > 0 {
                // The response ended before it held the 20 bytes and the CRC.
                return Err(HwKeyError::BadResponse);
            }
            if flags & RESP_TIMEOUT_WAIT_FLAG != 0 {
                touch_seen = true;
            }
            if Instant::now() >= deadline {
                return Err(if touch_seen {
                    HwKeyError::TouchNotGiven
                } else {
                    HwKeyError::Timeout
                });
            }
            self.pause();
        }
    }

    /// Take the process-wide exchange lock, polling the cancel flag while another exchange
    /// runs. The wait is not part of this exchange's own time budget; it is at most the
    /// others' (each is bounded, see [`ChallengeResponse::respond`] below) and cancel ends
    /// it within one poll.
    fn lock_exchange(&self) -> Result<std::sync::MutexGuard<'static, ()>, HwKeyError> {
        loop {
            self.check_cancel()?;
            match EXCHANGE.try_lock() {
                Ok(g) => return Ok(g),
                // A panic in another exchange cannot have left the device in a state this
                // exchange depends on: it resets first.
                Err(std::sync::TryLockError::Poisoned(p)) => return Ok(p.into_inner()),
                Err(std::sync::TryLockError::WouldBlock) => self.pause(),
            }
        }
    }

    fn exchange(&self, challenge: &[u8]) -> Result<Response, HwKeyError> {
        if challenge.is_empty() || challenge.len() > PAYLOAD_LEN {
            return Err(HwKeyError::UnsupportedChallenge);
        }
        self.check_cancel()?;
        // A response left over from an earlier exchange would be read as ours.
        let first = self.get()?;
        if first[FLAGS] & RESP_PENDING_FLAG != 0 {
            self.reset();
        }
        drop(first);

        let frame = build_frame(challenge, self.slot);
        self.write_frame(&frame)?;
        let mut raw = Zeroizing::new([0u8; MAX_RESPONSE_REPORTS * DATA_PER_REPORT]);
        self.read_response(&mut raw)?;
        let msg = raw.get(..RESPONSE_WITH_CRC).ok_or(HwKeyError::BadResponse)?;
        if crc16(msg) != CRC_RESIDUAL {
            return Err(HwKeyError::BadResponse);
        }
        Response::from_bytes(msg.get(..RESPONSE_LEN).ok_or(HwKeyError::BadResponse)?)
    }
}

impl<R: FeatureReports> ChallengeResponse for OtpHidKey<R> {
    /// One whole exchange under the process-wide lock. Time once the lock is held: at most
    /// 2 s for writing the 10 reports (one budget) plus `timeout` (15 s by default) for the
    /// response including the touch, so about 17 s; cancel is checked every poll (20 ms).
    /// A waiter for the lock adds the others' time, but a cancel ends the wait.
    fn respond(&self, challenge: &[u8]) -> Result<Response, HwKeyError> {
        let _guard = self.lock_exchange()?;
        let result = self.exchange(challenge);
        // Done or failed: the device must not keep a half-read response or half a frame.
        self.reset();
        result
    }
}

/// The 70-byte frame: payload (the challenge padded to 64 bytes with a byte that differs
/// from the challenge's last byte, so the key can tell where it ends), command, the
/// CRC-16 of the payload as computed (little endian), three filler bytes.
fn build_frame(challenge: &[u8], slot: Slot) -> Zeroizing<[u8; FRAME_LEN]> {
    let mut frame = Zeroizing::new([0u8; FRAME_LEN]);
    let pad = match challenge.last() {
        Some(0) => 0xff,
        _ => 0x00,
    };
    frame[..PAYLOAD_LEN].fill(pad);
    frame[..challenge.len()].copy_from_slice(challenge);
    frame[PAYLOAD_LEN] = slot.command();
    // Written as computed (ykcore `yk_write_to_key`); only the device's response carries
    // the inverted CRC that gives the residual.
    let crc = crc16(&frame[..PAYLOAD_LEN]);
    frame[PAYLOAD_LEN + 1..PAYLOAD_LEN + 3].copy_from_slice(&crc.to_le_bytes());
    frame
}

/// The protocol's CRC-16 (reflected, polynomial 0x8408, initial value 0xffff).
pub(crate) fn crc16(data: &[u8]) -> u16 {
    let mut crc = 0xffffu16;
    for &b in data {
        crc ^= u16::from(b);
        for _ in 0..8 {
            let lsb = crc & 1;
            crc >>= 1;
            if lsb != 0 {
                crc ^= 0x8408;
            }
        }
    }
    crc
}

#[cfg(test)]
mod tests;
