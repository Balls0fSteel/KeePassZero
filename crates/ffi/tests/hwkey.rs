//! Hardware keys through the FFI: unlock and save a database protected by a challenge-response
//! key, with a Rust-side fake device behind the `HardwareKey` callback interface.

#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing,
    clippy::print_stdout,
    clippy::print_stderr
)]

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use kpz_ffi::{
    Command, Credentials, EntryEdit, HardwareKey, HardwareKeyError, KdfSettings, NewVaultSettings,
    SaveOptions, SearchOptions, SecretBytes, SecretString, Vault, VaultError,
};
use kpz_hwkey::{ChallengeResponse, SoftwareKey};

const NOW: i64 = 1_700_000_000;
const SECRET: &[u8] = b"slot-secret-0123456789";
const TITLE: &str = "SENTINEL-TITLE-hwffi";

/// A device behind the callback interface: a software slot that can be unplugged or made to
/// answer with the wrong length.
struct Fake {
    key: SoftwareKey,
    present: AtomicBool,
    short: AtomicBool,
}

impl Fake {
    fn new(secret: &[u8]) -> Arc<Self> {
        Arc::new(Fake {
            key: SoftwareKey::new(secret),
            present: AtomicBool::new(true),
            short: AtomicBool::new(false),
        })
    }
    fn unplug(&self) {
        self.present.store(false, Ordering::SeqCst);
    }
    fn plug(&self) {
        self.present.store(true, Ordering::SeqCst);
    }
    fn asked(&self) -> Vec<Vec<u8>> {
        self.key.challenges_asked()
    }
}

impl HardwareKey for Fake {
    fn respond(&self, challenge: Vec<u8>) -> Result<Vec<u8>, HardwareKeyError> {
        if !self.present.load(Ordering::SeqCst) {
            return Err(HardwareKeyError::NoDevice);
        }
        let r = self
            .key
            .respond(&challenge)
            .map_err(|_| HardwareKeyError::Failed)?;
        let mut bytes = r.as_bytes().to_vec();
        if self.short.load(Ordering::SeqCst) {
            bytes.truncate(19);
        }
        Ok(bytes)
    }
}

fn password(p: &str) -> Credentials {
    Credentials {
        password: Some(SecretBytes::new(p.as_bytes().to_vec())),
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

fn new_vault(dev: &Arc<Fake>) -> Arc<Vault> {
    let d: Arc<dyn HardwareKey> = dev.clone();
    Vault::create_with_hardware_key(settings(), password("pw"), d, NOW).unwrap()
}

#[cfg(feature = "desktop-edit")]
#[test]
fn passkey_verification_checks_the_password_without_requesting_another_hardware_touch() {
    use kpz_ffi::desktop::browser_gate::verify_passkey_user;
    let dev = Fake::new(SECRET);
    let v = new_vault(&dev);
    let before = dev.asked().len();
    assert!(!verify_passkey_user(&v, "wrong", None));
    assert!(!verify_passkey_user(&v, "", None));
    assert!(verify_passkey_user(&v, "pw", None));
    assert_eq!(dev.asked().len(), before);
}

fn open(bytes: &[u8], pw: &str, dev: &Arc<Fake>) -> Result<Arc<Vault>, VaultError> {
    let d: Arc<dyn HardwareKey> = dev.clone();
    Vault::open_with_hardware_key(bytes.to_vec(), password(pw), d, None)
}

/// Save and verify as the platform does.
fn save(v: &Vault) -> Result<Vec<u8>, VaultError> {
    let bytes = v.save(SaveOptions::default(), None)?;
    v.verify_saved(bytes.clone(), None)?;
    Ok(bytes)
}

fn seed_of(bytes: &[u8]) -> Vec<u8> {
    kpz_hwkey::challenge_for_kdf(&kpz_kdbx::read_header(bytes).unwrap().kdf)
}

fn add_titled(v: &Vault) {
    let root = v.info().unwrap().root_group_id;
    let id = v
        .apply(Command::AddEntry { group_id: root }, NOW)
        .unwrap()
        .created_id
        .unwrap();
    v.apply(
        Command::EditEntry {
            entry_id: id,
            changes: vec![EntryEdit::SetField {
                name: "Title".into(),
                value: SecretString::new(TITLE.to_owned()),
                protect: None,
            }],
        },
        NOW,
    )
    .unwrap();
}

fn titles(v: &Vault) -> usize {
    v.entries(String::new(), SearchOptions::default()).unwrap().len()
}

#[test]
fn create_save_and_unlock_round_trip() {
    let dev = Fake::new(SECRET);
    let v = new_vault(&dev);
    assert!(v.uses_hardware_key().unwrap());
    add_titled(&v);
    let bytes = save(&v).unwrap();
    // The device was asked for the seed the save wrote, once (verify reuses the key).
    assert_eq!(dev.asked(), vec![seed_of(&bytes)]);

    let again = open(&bytes, "pw", &dev).unwrap();
    assert!(again.uses_hardware_key().unwrap());
    assert_eq!(titles(&again), 1);
    assert_eq!(dev.asked().last().unwrap(), &seed_of(&bytes));
}

#[test]
fn every_save_asks_again_with_the_renewed_seed() {
    let dev = Fake::new(SECRET);
    let v = new_vault(&dev);
    let first = save(&v).unwrap();
    add_titled(&v);
    let second = save(&v).unwrap();
    assert_ne!(seed_of(&first), seed_of(&second));
    assert_eq!(dev.asked(), vec![seed_of(&first), seed_of(&second)]);
    assert_eq!(titles(&open(&second, "pw", &dev).unwrap()), 1);
    // The older file still opens: its seed's response is asked for.
    assert_eq!(titles(&open(&first, "pw", &dev).unwrap()), 0);
}

#[test]
fn missing_device_on_save_writes_nothing_and_keeps_edits() {
    let dev = Fake::new(SECRET);
    let v = new_vault(&dev);
    let on_disk = save(&v).unwrap();
    let before = on_disk.clone();
    add_titled(&v);
    let revision = v.revision().unwrap();
    dev.unplug();
    assert_eq!(
        v.save(SaveOptions::default(), None).unwrap_err(),
        VaultError::HardwareKeyMissing
    );
    assert_eq!(on_disk, before);
    assert_eq!(v.revision().unwrap(), revision);
    assert_eq!(titles(&v), 1, "the edit is still in memory");
    // Plugged in again, the same session saves it.
    dev.plug();
    let bytes = save(&v).unwrap();
    assert_eq!(titles(&open(&bytes, "pw", &dev).unwrap()), 1);
}

#[test]
fn wrong_response_is_a_wrong_key() {
    let dev = Fake::new(SECRET);
    let bytes = {
        let v = new_vault(&dev);
        save(&v).unwrap()
    };
    let other = Fake::new(b"another-slot-secret");
    assert_eq!(open(&bytes, "pw", &other).unwrap_err(), VaultError::WrongKey);
    assert_eq!(open(&bytes, "bad", &dev).unwrap_err(), VaultError::WrongKey);
    // Without the device at all, the password alone is not the key.
    assert_eq!(
        Vault::open(bytes.clone(), password("pw"), None).unwrap_err(),
        VaultError::WrongKey
    );
}

#[test]
fn device_failures_are_typed() {
    let dev = Fake::new(SECRET);
    let bytes = {
        let v = new_vault(&dev);
        save(&v).unwrap()
    };
    dev.unplug();
    assert_eq!(
        open(&bytes, "pw", &dev).unwrap_err(),
        VaultError::HardwareKeyMissing
    );
    dev.plug();
    dev.short.store(true, Ordering::SeqCst);
    assert_eq!(
        open(&bytes, "pw", &dev).unwrap_err(),
        VaultError::HardwareKeyFailed
    );
    // A fake that fails on a touch, or is cancelled.
    struct Failing(HardwareKeyError);
    impl HardwareKey for Failing {
        fn respond(&self, _: Vec<u8>) -> Result<Vec<u8>, HardwareKeyError> {
            Err(self.0)
        }
    }
    for (e, want) in [
        (HardwareKeyError::Timeout, VaultError::HardwareKeyTimeout),
        (HardwareKeyError::TouchNotGiven, VaultError::HardwareKeyNotTouched),
        (HardwareKeyError::Cancelled, VaultError::Cancelled),
        (HardwareKeyError::Failed, VaultError::HardwareKeyFailed),
    ] {
        let d: Arc<dyn HardwareKey> = Arc::new(Failing(e));
        assert_eq!(
            Vault::open_with_hardware_key(bytes.clone(), password("pw"), d, None).unwrap_err(),
            want
        );
    }
}

#[test]
fn quick_unlock_and_credential_changes_are_refused() {
    let dev = Fake::new(SECRET);
    let v = new_vault(&dev);
    let bytes = save(&v).unwrap();
    let v = open(&bytes, "pw", &dev).unwrap();
    assert_eq!(v.quick_unlock_material().unwrap_err(), VaultError::Unsupported);
    assert_eq!(
        v.apply(
            Command::ChangeCredentials {
                credentials: password("new")
            },
            NOW
        )
        .unwrap_err(),
        VaultError::Unsupported
    );
    // A normal vault is unaffected.
    let plain = Vault::create(settings(), password("pw"), NOW).unwrap();
    assert!(!plain.uses_hardware_key().unwrap());
    let plain_bytes = save(&plain).unwrap();
    let plain = Vault::open(plain_bytes, password("pw"), None).unwrap();
    assert!(plain.quick_unlock_material().is_ok());
}

#[test]
fn merge_of_a_copy_with_another_seed_asks_the_device_for_that_seed() {
    let dev = Fake::new(SECRET);
    let v = new_vault(&dev);
    let base = save(&v).unwrap();
    let a = open(&base, "pw", &dev).unwrap();
    let b = open(&base, "pw", &dev).unwrap();
    add_titled(&b);
    let theirs = save(&b).unwrap();
    assert_ne!(seed_of(&base), seed_of(&theirs));
    let asked = dev.asked().len();
    let report = a.merge(theirs.clone(), None, NOW, None).unwrap();
    assert_eq!(report.entries_added, 1);
    assert_eq!(titles(&a), 1);
    assert_eq!(dev.asked().len(), asked + 1);
    assert_eq!(dev.asked().last().unwrap(), &seed_of(&theirs));
    // Other credentials would skip the device: refused for these vaults.
    assert_eq!(
        a.merge(theirs, Some(password("pw")), NOW, None).unwrap_err(),
        VaultError::InvalidArgument
    );
    // The merged session saves with a fresh response.
    assert_eq!(titles(&open(&save(&a).unwrap(), "pw", &dev).unwrap()), 1);
}

// ---------------------------------------------------------------- review fixes

/// A device whose slot secret can be exchanged: another key plugged into the same port.
struct Swappable(std::sync::Mutex<SoftwareKey>);

impl Swappable {
    fn new(secret: &[u8]) -> Arc<Self> {
        Arc::new(Swappable(std::sync::Mutex::new(SoftwareKey::new(secret))))
    }
    fn swap_to(&self, secret: &[u8]) {
        *self.0.lock().unwrap() = SoftwareKey::new(secret);
    }
}

impl HardwareKey for Swappable {
    fn respond(&self, challenge: Vec<u8>) -> Result<Vec<u8>, HardwareKeyError> {
        let r = self
            .0
            .lock()
            .unwrap()
            .respond(&challenge)
            .map_err(|_| HardwareKeyError::Failed)?;
        Ok(r.as_bytes().to_vec())
    }
}

#[test]
fn another_device_cannot_save_into_an_opened_database() {
    let dev = Fake::new(SECRET);
    let bytes = save(&new_vault(&dev)).unwrap();
    let swap = Swappable::new(SECRET);
    let d: Arc<dyn HardwareKey> = swap.clone();
    let v = Vault::open_with_hardware_key(bytes.clone(), password("pw"), d, None).unwrap();
    add_titled(&v);
    let revision = v.revision().unwrap();

    // The user plugs in another key (or the device is not deterministic): the save is
    // refused and nothing is produced, instead of re-keying the file to the other secret.
    swap.swap_to(b"another-slot-secret");
    assert_eq!(
        v.save(SaveOptions::default(), None).unwrap_err(),
        VaultError::HardwareKeyMismatch
    );
    assert_eq!(v.revision().unwrap(), revision);
    assert_eq!(titles(&v), 1, "the edit is still in memory");

    // The right key again: the save goes through and opens with the original secret.
    swap.swap_to(SECRET);
    let saved = save(&v).unwrap();
    assert_eq!(titles(&open(&saved, "pw", &dev).unwrap()), 1);
}

#[test]
fn a_device_error_makes_the_next_save_check_again() {
    let dev = Fake::new(SECRET);
    let d: Arc<dyn HardwareKey> = dev.clone();
    let v = Vault::create_with_hardware_key(settings(), password("pw"), d, NOW).unwrap();
    save(&v).unwrap();
    dev.unplug();
    assert_eq!(
        v.save(SaveOptions::default(), None).unwrap_err(),
        VaultError::HardwareKeyMissing
    );
    // After the error the open-time answer is asked again; the same key passes.
    dev.plug();
    save(&v).unwrap();
}

fn no_renew() -> SaveOptions {
    SaveOptions {
        renew_kdf_seed: false,
        ..SaveOptions::default()
    }
}

/// R1: the recovery copy of unsaved edits is written without the device.
#[test]
fn a_no_renew_save_needs_no_device_after_open() {
    let dev = Fake::new(SECRET);
    let first = {
        let v = new_vault(&dev);
        save(&v).unwrap()
    };
    let v = open(&first, "pw", &dev).unwrap();
    add_titled(&v);
    let asked = dev.asked().len();
    dev.unplug();

    // A normal save still asks the device and fails without it.
    assert_eq!(
        v.save(SaveOptions::default(), None).unwrap_err(),
        VaultError::HardwareKeyMissing
    );
    let copy = v.save(no_renew(), None).unwrap();
    v.verify_saved(copy.clone(), None).unwrap();
    assert_eq!(
        dev.asked().len(),
        asked,
        "the no-renew save did not ask the device"
    );
    assert_eq!(
        seed_of(&copy),
        seed_of(&first),
        "same seed: same key as the file on disk"
    );

    dev.plug();
    assert_eq!(titles(&open(&copy, "pw", &dev).unwrap()), 1);
    // Another edit, again without the device, still works (the copy was verified).
    dev.unplug();
    let again = v.save(no_renew(), None).unwrap();
    assert_eq!(seed_of(&again), seed_of(&first));
    dev.plug();
    assert_eq!(titles(&open(&again, "pw", &dev).unwrap()), 1);
    // And the plugged-in normal save renews the seed as before.
    let renewed = save(&v).unwrap();
    assert_ne!(seed_of(&renewed), seed_of(&first));
}

#[test]
fn a_no_renew_save_after_a_renewing_save_needs_no_device() {
    let dev = Fake::new(SECRET);
    let v = new_vault(&dev);
    let first = save(&v).unwrap();
    add_titled(&v);
    dev.unplug();
    // Saved once this session (verified): the key is cached, so no device is needed.
    let copy = v.save(no_renew(), None).unwrap();
    assert_eq!(seed_of(&copy), seed_of(&first));
    dev.plug();
    assert_eq!(titles(&open(&copy, "pw", &dev).unwrap()), 1);
}

#[test]
fn a_no_renew_save_without_a_cached_key_still_needs_the_device() {
    let dev = Fake::new(SECRET);
    // Created this session and never saved: no key for any KDF yet.
    let v = new_vault(&dev);
    add_titled(&v);
    dev.unplug();
    assert_eq!(
        v.save(no_renew(), None).unwrap_err(),
        VaultError::HardwareKeyMissing
    );
    dev.plug();
    let bytes = v.save(no_renew(), None).unwrap();
    v.verify_saved(bytes.clone(), None).unwrap();
    assert_eq!(titles(&open(&bytes, "pw", &dev).unwrap()), 1);
}
