//! `YubiKeyOtp` over a foreign `HidReports` (here the Rust-side simulated key): the vault
//! takes it as a `HardwareKey`, the whole protocol runs in Rust.

#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing
)]

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

use kpz_ffi::{
    Credentials, HardwareKey, HardwareKeyError, HidReports, KdfSettings, NewVaultSettings, SaveOptions,
    SecretBytes, Vault, VaultError, YubiKeyOtp,
};
use kpz_hwkey::simulator::{Sim, Touch};
use kpz_hwkey::{ChallengeResponse, FeatureReports, HwKeyError, SoftwareKey};

const NOW: i64 = 1_700_000_000;

/// The platform side: raw reports to and from the simulated key.
struct Hid {
    sim: Arc<Sim>,
    unplugged: AtomicBool,
    short: AtomicBool,
}

impl Hid {
    fn new(sim: Sim) -> Arc<Hid> {
        Arc::new(Hid {
            sim: sim.arc(),
            unplugged: AtomicBool::new(false),
            short: AtomicBool::new(false),
        })
    }
}

fn ffi_err(e: HwKeyError) -> HardwareKeyError {
    match e {
        HwKeyError::NoDevice => HardwareKeyError::NoDevice,
        _ => HardwareKeyError::Failed,
    }
}

impl HidReports for Hid {
    fn set_feature(&self, report: Vec<u8>) -> Result<(), HardwareKeyError> {
        if self.unplugged.load(Ordering::SeqCst) {
            return Err(HardwareKeyError::NoDevice);
        }
        let r: [u8; 8] = report.try_into().map_err(|_| HardwareKeyError::Failed)?;
        self.sim.set_feature(&r).map_err(ffi_err)
    }
    fn get_feature(&self) -> Result<Vec<u8>, HardwareKeyError> {
        if self.unplugged.load(Ordering::SeqCst) {
            return Err(HardwareKeyError::NoDevice);
        }
        let mut r = self.sim.get_feature().map_err(ffi_err)?.to_vec();
        if self.short.load(Ordering::SeqCst) {
            r.truncate(7);
        }
        Ok(r)
    }
}

fn creds() -> Credentials {
    Credentials {
        password: Some(SecretBytes::new(b"pw".to_vec())),
        key_file: None,
    }
}

fn settings() -> NewVaultSettings {
    NewVaultSettings {
        name: "HW".into(),
        cipher: None,
        kdf: Some(KdfSettings::AesKdf { rounds: 10 }),
        compression: None,
    }
}

#[test]
fn respond_equals_the_software_key_per_slot() {
    for (slot, secret) in [
        (1u8, b"slot-one-secret-0123".as_slice()),
        (2, b"slot-two-secret-4567"),
    ] {
        let key = YubiKeyOtp::new(Hid::new(Sim::raw()), slot).unwrap();
        let challenge = vec![9u8; 32];
        let got = key.respond(challenge.clone()).unwrap();
        let want = SoftwareKey::new(secret).respond(&challenge).unwrap();
        assert_eq!(got, want.as_bytes().to_vec());
    }
    assert_eq!(
        YubiKeyOtp::new(Hid::new(Sim::raw()), 3).err(),
        Some(HardwareKeyError::Failed)
    );
    assert_eq!(
        YubiKeyOtp::new(Hid::new(Sim::raw()), 0).err(),
        Some(HardwareKeyError::Failed)
    );
}

#[test]
fn a_vault_round_trips_through_the_key() {
    let hid = Hid::new(Sim::raw());
    let key = YubiKeyOtp::new(hid.clone(), 2).unwrap();
    let dev: Arc<dyn HardwareKey> = key.clone();
    let v = Vault::create_with_hardware_key(settings(), creds(), dev.clone(), NOW).unwrap();
    assert!(v.uses_hardware_key().unwrap());
    let bytes = v.save(SaveOptions::default(), None).unwrap();
    v.verify_saved(bytes.clone(), None).unwrap();

    let again = Vault::open_with_hardware_key(bytes.clone(), creds(), dev, None).unwrap();
    assert!(again.uses_hardware_key().unwrap());

    // The other slot holds another secret: a different key, so the open fails.
    let other: Arc<dyn HardwareKey> = YubiKeyOtp::new(hid, 1).unwrap();
    assert!(Vault::open_with_hardware_key(bytes, creds(), other, None).is_err());
}

#[test]
fn errors_map_onto_hardware_key_errors() {
    let hid = Hid::new(Sim::raw());
    let key = YubiKeyOtp::new(hid.clone(), 1).unwrap();

    hid.unplugged.store(true, Ordering::SeqCst);
    assert_eq!(key.respond(vec![1; 32]).unwrap_err(), HardwareKeyError::NoDevice);
    hid.unplugged.store(false, Ordering::SeqCst);

    // A report that is not 8 bytes is a failure.
    hid.short.store(true, Ordering::SeqCst);
    assert_eq!(key.respond(vec![1; 32]).unwrap_err(), HardwareKeyError::Failed);
    hid.short.store(false, Ordering::SeqCst);

    // A challenge the protocol cannot carry is a failure, and the key still works after.
    assert_eq!(key.respond(vec![]).unwrap_err(), HardwareKeyError::Failed);
    assert_eq!(key.respond(vec![1; 32]).unwrap().len(), 20);
}

#[test]
fn cancel_from_another_thread_ends_a_touch_wait_and_is_used_up() {
    let mut sim = Sim::raw();
    sim.touch = Touch::Forever;
    let key = YubiKeyOtp::new(Hid::new(sim), 1).unwrap();
    let k2 = key.clone();
    let h = std::thread::spawn(move || {
        std::thread::sleep(Duration::from_millis(100));
        k2.cancel();
    });
    let t = Instant::now();
    assert_eq!(key.respond(vec![1; 32]).unwrap_err(), HardwareKeyError::Cancelled);
    h.join().unwrap();
    assert!(t.elapsed() < Duration::from_secs(5));

    // The next call is not cancelled (it waits for a touch that never comes; cancel again).
    let k3 = key.clone();
    let h = std::thread::spawn(move || {
        std::thread::sleep(Duration::from_millis(100));
        k3.cancel();
    });
    assert_eq!(key.respond(vec![1; 32]).unwrap_err(), HardwareKeyError::Cancelled);
    h.join().unwrap();
}

#[test]
fn a_missing_device_fails_vault_open_with_the_typed_error() {
    let hid = Hid::new(Sim::raw());
    let key: Arc<dyn HardwareKey> = YubiKeyOtp::new(hid.clone(), 2).unwrap();
    let v = Vault::create_with_hardware_key(settings(), creds(), key.clone(), NOW).unwrap();
    let bytes = v.save(SaveOptions::default(), None).unwrap();
    hid.unplugged.store(true, Ordering::SeqCst);
    assert!(matches!(
        Vault::open_with_hardware_key(bytes, creds(), key, None).err(),
        Some(VaultError::HardwareKeyMissing)
    ));
}

/// R3: a cancel with nothing running is dropped.
#[test]
fn cancel_with_nothing_running_is_dropped() {
    let key = YubiKeyOtp::new(Hid::new(Sim::raw()), 1).unwrap();
    key.cancel();
    key.cancel();
    assert_eq!(key.respond(vec![1; 32]).unwrap().len(), 20);
    // Also right after an answer (the Cancel button clicked just late).
    key.cancel();
    assert_eq!(key.respond(vec![2; 32]).unwrap().len(), 20);
}

/// R3: a cancel during a touch wait still ends it.
#[test]
fn cancel_during_a_touch_wait_is_cancelled() {
    let mut sim = Sim::raw();
    sim.touch = Touch::Forever;
    let key = YubiKeyOtp::new(Hid::new(sim), 1).unwrap();
    let k2 = key.clone();
    let h = std::thread::spawn(move || {
        std::thread::sleep(Duration::from_millis(100));
        k2.cancel();
    });
    assert_eq!(key.respond(vec![1; 32]).unwrap_err(), HardwareKeyError::Cancelled);
    h.join().unwrap();
}

/// R2: two key objects on one physical key (one simulator) never interleave reports.
#[test]
fn two_objects_on_one_key_do_not_interleave() {
    let hid = Hid::new(Sim::raw());
    let a = YubiKeyOtp::new(hid.clone(), 1).unwrap();
    let b = YubiKeyOtp::new(hid.clone(), 1).unwrap();
    let want = SoftwareKey::new(b"slot-one-secret-0123");
    let mut handles = Vec::new();
    for (n, key) in [(1u8, a), (2u8, b)] {
        let want = want.respond(&[n; 32]).unwrap();
        handles.push(std::thread::spawn(move || {
            for _ in 0..15 {
                assert_eq!(key.respond(vec![n; 32]).unwrap(), want.as_bytes().to_vec());
            }
        }));
    }
    for h in handles {
        h.join().unwrap();
    }
    assert_eq!(hid.sim.violations(), 0);
    assert_eq!(hid.sim.frames_ok(), 30);
}

/// R2: a caller waiting for another exchange can be cancelled, and sends nothing.
#[test]
fn a_waiter_for_the_exchange_lock_can_be_cancelled() {
    let mut busy = Sim::raw();
    busy.touch = Touch::Forever;
    let busy = Hid::new(busy);
    let holder = YubiKeyOtp::new(busy.clone(), 1).unwrap();
    let hid = Hid::new(Sim::raw());
    let waiter = YubiKeyOtp::new(hid.clone(), 1).unwrap();

    let h2 = holder.clone();
    let holding = std::thread::spawn(move || h2.respond(vec![1; 32]));
    // It has the lock once it has sent something; then it waits for a touch.
    let t = Instant::now();
    while busy.sim.written().is_empty() {
        assert!(t.elapsed() < Duration::from_secs(60));
        std::thread::sleep(Duration::from_millis(5));
    }
    let w2 = waiter.clone();
    let waiting = std::thread::spawn(move || w2.respond(vec![2; 32]));
    std::thread::sleep(Duration::from_millis(150));
    let t = Instant::now();
    // A cancel before the call has begun does not count.
    while !waiting.is_finished() && t.elapsed() < Duration::from_secs(10) {
        waiter.cancel();
        std::thread::sleep(Duration::from_millis(5));
    }
    assert_eq!(waiting.join().unwrap().unwrap_err(), HardwareKeyError::Cancelled);
    assert!(t.elapsed() < Duration::from_secs(10));
    assert!(
        hid.sim.written().is_empty(),
        "the cancelled waiter never touched the key"
    );

    holder.cancel();
    assert_eq!(holding.join().unwrap().unwrap_err(), HardwareKeyError::Cancelled);
}
