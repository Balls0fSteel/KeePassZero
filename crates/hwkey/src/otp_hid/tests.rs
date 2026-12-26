//! A simulated YubiKey runs the device side of the protocol over `FeatureReports`.

#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing
)]

use super::*;
use crate::SoftwareKey;
use crate::simulator::{Sim, Touch};
use std::sync::Arc;

pub(super) const SECRET1: &[u8] = b"slot-one-secret-0123";
const SECRET2: &[u8] = b"slot-two-secret-4567";

fn key(sim: &Arc<Sim>, slot: Slot) -> OtpHidKey<Arc<Sim>> {
    OtpHidKey::new(sim.clone(), slot, Arc::new(AtomicBool::new(false)))
        .with_poll_interval(Duration::from_millis(1))
        .with_timeout(Duration::from_millis(300))
}

fn rnd(seed: u64, len: usize) -> Vec<u8> {
    let mut x = seed
        .wrapping_mul(6364136223846793005)
        .wrapping_add(1442695040888963407);
    (0..len)
        .map(|_| {
            x = x
                .wrapping_mul(6364136223846793005)
                .wrapping_add(1442695040888963407);
            (x >> 33) as u8
        })
        .collect()
}

#[test]
fn crc16_known_values() {
    // The residual property the response check relies on, and the frame's inversion.
    let msg = b"123456789";
    let c = !crc16(msg);
    let mut with = msg.to_vec();
    with.extend_from_slice(&c.to_le_bytes());
    assert_eq!(crc16(&with), CRC_RESIDUAL);
    assert_eq!(crc16(b"123456789"), 0x6f91); // CRC-16/MCRF4XX check value
}

#[test]
fn frame_layout() {
    let f = build_frame(&[1, 2, 3], Slot::Two);
    assert_eq!(f.len(), 70);
    assert_eq!(&f[..4], &[1, 2, 3, 0]);
    assert_eq!(f[63], 0);
    assert_eq!(f[64], 0x38);
    assert_eq!(&f[67..], &[0, 0, 0]);
    let f = build_frame(&[1, 0], Slot::One);
    assert_eq!(f[63], 0xff); // the pad differs from the last byte
    assert_eq!(f[64], 0x30);
}

#[test]
fn matches_software_key_for_random_challenges() {
    for (slot, secret) in [(Slot::One, SECRET1), (Slot::Two, SECRET2)] {
        let soft = SoftwareKey::new(secret);
        for n in 0..40u64 {
            let len = [1usize, 2, 31, 32, 33, 62, 63][n as usize % 7];
            let mut ch = rnd(n, len);
            if n % 5 == 0 {
                *ch.last_mut().unwrap() = 0; // pad becomes 0xff
            }
            if n % 7 == 3 {
                *ch.last_mut().unwrap() = 0xff;
            }
            let sim = Sim::raw().arc();
            let got = key(&sim, slot).respond(&ch).unwrap();
            let want = soft.respond(&ch).unwrap();
            assert_eq!(
                got,
                want,
                "slot {slot:?} len {len} n {n} tail {:?}",
                &ch[ch.len().saturating_sub(3)..]
            );
            assert_eq!(sim.violations(), 0);
            assert_eq!(sim.frames_ok(), 1);
            assert!(sim.resets() >= 1);
        }
    }
}

#[test]
fn zero_reports_are_skipped_and_writes_wait_for_ready() {
    let sim = Sim::raw().arc();
    let ch = rnd(1, 32);
    let mut ch = ch;
    ch[31] = 7;
    key(&sim, Slot::Two).respond(&ch).unwrap();
    let w = sim.written();
    // 32 bytes of challenge: reports 0..=4 carry it, 5..=8 are zeros and skipped, 9 has the command.
    let seqs: Vec<u8> = w.iter().map(|r| r[7]).collect();
    assert_eq!(&seqs[..6], &[0x80, 0x81, 0x82, 0x83, 0x84, 0x89]);
    assert_eq!(seqs[6], DUMMY_REPORT_WRITE);
    assert_eq!(sim.violations(), 0);
}

#[test]
fn waits_for_a_touch_then_succeeds() {
    let mut s = Sim::raw();
    s.touch = Touch::Polls(5);
    let sim = Arc::new(s);
    let ch = rnd(2, 32);
    let got = key(&sim, Slot::One).respond(&ch).unwrap();
    assert_eq!(got, SoftwareKey::new(SECRET1).respond(&ch).unwrap());
}

#[test]
fn no_touch_is_touch_not_given() {
    let mut s = Sim::raw();
    s.touch = Touch::Forever;
    let sim = Arc::new(s);
    let t = Instant::now();
    let r = key(&sim, Slot::One).respond(&rnd(3, 32));
    assert_eq!(r.unwrap_err(), HwKeyError::TouchNotGiven);
    assert!(t.elapsed() < Duration::from_secs(5));
    assert!(sim.resets() >= 1);
}

#[test]
fn silent_device_times_out() {
    let mut s = Sim::raw();
    s.silent = true;
    let sim = Arc::new(s);
    assert_eq!(
        key(&sim, Slot::One).respond(&rnd(4, 32)).unwrap_err(),
        HwKeyError::Timeout
    );
}

#[test]
fn cancel_during_a_touch_wait_is_quick() {
    let mut s = Sim::raw();
    s.touch = Touch::Forever;
    let sim = Arc::new(s);
    let cancel = Arc::new(AtomicBool::new(false));
    let k = OtpHidKey::new(sim.clone(), Slot::One, cancel.clone())
        .with_poll_interval(Duration::from_millis(1))
        .with_timeout(Duration::from_secs(30));
    let (c2, s2) = (cancel.clone(), sim.clone());
    let h = std::thread::spawn(move || {
        // Only now is the device asked: until then another test may hold the exchange lock.
        while s2.frames_ok() == 0 {
            std::thread::sleep(Duration::from_millis(1));
        }
        c2.store(true, Ordering::SeqCst);
        Instant::now()
    });
    let r = k.respond(&rnd(5, 32));
    let cancelled_at = h.join().unwrap();
    assert_eq!(r.unwrap_err(), HwKeyError::Cancelled);
    assert!(cancelled_at.elapsed() < Duration::from_secs(3));
    assert!(sim.resets() >= 1, "the device is reset after a cancel");
}

#[test]
fn cancelled_before_start_sends_nothing() {
    let sim = Sim::raw().arc();
    let cancel = Arc::new(AtomicBool::new(true));
    let k = OtpHidKey::new(sim.clone(), Slot::One, cancel);
    assert_eq!(k.respond(&rnd(6, 32)).unwrap_err(), HwKeyError::Cancelled);
    assert!(sim.written().iter().all(|r| r[7] == DUMMY_REPORT_WRITE));
}

#[test]
fn bad_crc_is_bad_response() {
    let mut s = Sim::raw();
    s.corrupt_crc = true;
    let sim = Arc::new(s);
    assert_eq!(
        key(&sim, Slot::One).respond(&rnd(7, 32)).unwrap_err(),
        HwKeyError::BadResponse
    );
}

#[test]
fn short_or_garbled_report_sequences_fail_cleanly() {
    let mut s = Sim::raw();
    s.truncate_reports = Some(2);
    let sim = Arc::new(s);
    assert_eq!(
        key(&sim, Slot::One).respond(&rnd(8, 32)).unwrap_err(),
        HwKeyError::BadResponse
    );
    assert!(sim.resets() >= 1);

    let mut s = Sim::raw();
    s.wrong_seq = true;
    let sim = Arc::new(s);
    assert_eq!(
        key(&sim, Slot::One).respond(&rnd(9, 32)).unwrap_err(),
        HwKeyError::BadResponse
    );
}

#[test]
fn bad_challenge_lengths_are_refused_before_the_device_is_written() {
    let sim = Sim::raw().arc();
    let k = key(&sim, Slot::One);
    assert_eq!(k.respond(&[]).unwrap_err(), HwKeyError::UnsupportedChallenge);
    assert_eq!(k.respond(&[1; 65]).unwrap_err(), HwKeyError::UnsupportedChallenge);
    assert!(sim.written().iter().all(|r| r[7] == DUMMY_REPORT_WRITE));
}

#[test]
fn transport_errors_pass_through() {
    struct Gone;
    impl FeatureReports for Gone {
        fn set_feature(&self, _: &[u8; 8]) -> Result<(), HwKeyError> {
            Err(HwKeyError::NoDevice)
        }
        fn get_feature(&self) -> Result<[u8; 8], HwKeyError> {
            Err(HwKeyError::NoDevice)
        }
    }
    let k = OtpHidKey::new(Gone, Slot::One, Arc::new(AtomicBool::new(false)));
    assert_eq!(k.respond(&[1; 32]).unwrap_err(), HwKeyError::NoDevice);
}

#[test]
fn debug_shows_no_secrets() {
    let sim = Sim::raw().arc();
    let s = format!("{:?}", key(&sim, Slot::One));
    assert_eq!(s, "OtpHidKey { slot: One, .. }");
}

#[test]
fn unlock_and_save_end_to_end_over_the_simulator() {
    use crate::{prepare_save, unlock_key};
    use kpz_core::{NewDatabase, Timestamp, Vault};
    use kpz_kdbx::CompositeKey;
    use kpz_kdbx::crypto::cipher::Cipher;
    use kpz_kdbx::crypto::kdf::Kdf;
    use kpz_kdbx::header::Compression;

    let base = || CompositeKey::new().with_password(b"hunter2");
    let sim = Sim::raw().arc();
    let dev = key(&sim, Slot::Two);
    let db = NewDatabase {
        name: "T".to_owned(),
        cipher: Cipher::ChaCha20,
        kdf: Kdf::new_aes(10).unwrap(),
        compression: Compression::Gzip,
    };
    let vault = Vault::create(db, Timestamp::from_unix(1_700_000_000).unwrap()).unwrap();
    vault.check_savable(true).unwrap();
    let keys = prepare_save(&base(), &vault.header().kdf, true, &dev, None).unwrap();
    let bytes = vault.save_derived(&keys.derived, true).unwrap();
    vault.verify_saved(&bytes, &keys.composite).unwrap();

    // Unlock again with the same simulated key, and with one holding the other slot's secret.
    let again = unlock_key(&base(), &bytes, &dev).unwrap();
    assert!(Vault::open(&bytes, &again).is_ok());
    let wrong = key(&sim, Slot::One);
    let k1 = unlock_key(&base(), &bytes, &wrong).unwrap();
    assert!(Vault::open(&bytes, &k1).is_err());
}
