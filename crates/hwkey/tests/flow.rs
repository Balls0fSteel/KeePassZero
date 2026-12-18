//! Unlock and save flows with the software fake device.

#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing
)]

use hmac::{Hmac, KeyInit, Mac};
use kpz_core::{NewDatabase, Timestamp, Vault, VaultSaveOptions};
use kpz_hwkey::{HwKeyError, SoftwareKey, challenge_for_kdf, key_part, prepare_save, unlock_key};
use kpz_kdbx::crypto::cipher::Cipher;
use kpz_kdbx::crypto::kdf::Kdf;
use kpz_kdbx::header::Compression;
use kpz_kdbx::{CompositeKey, Error};
use sha1::Sha1;

const SECRET: &[u8] = b"slot-secret-0123456789";

fn base() -> CompositeKey {
    CompositeKey::new().with_password(b"hunter2")
}

fn new_vault(kdf: Kdf) -> Vault {
    let db = NewDatabase {
        name: "T".to_owned(),
        cipher: Cipher::ChaCha20,
        kdf,
        compression: Compression::Gzip,
    };
    Vault::create(db, Timestamp::from_unix(1_700_000_000).unwrap()).unwrap()
}

fn kdfs() -> Vec<Kdf> {
    vec![
        Kdf::new_aes(10).unwrap(),
        Kdf::new_argon2id(8 << 20, 1, 1).unwrap(),
    ]
}

/// Save `vault` with the device the way a frontend does; returns the bytes and full key.
fn save(vault: &Vault, dev: &SoftwareKey) -> Result<(Vec<u8>, CompositeKey), HwKeyError> {
    vault.check_savable(true).unwrap();
    let keys = prepare_save(&base(), &vault.header().kdf, true, dev, None)?;
    let bytes = vault.save_derived(&keys.derived, true).unwrap();
    vault.verify_saved(&bytes, &keys.composite).unwrap();
    Ok((bytes, keys.composite))
}

#[test]
fn the_fake_is_hmac_sha1() {
    let dev = SoftwareKey::new(b"key");
    let r =
        kpz_hwkey::ChallengeResponse::respond(&dev, b"The quick brown fox jumps over the lazy dog").unwrap();
    // RFC 2202-style known value for HMAC-SHA1("key", "The quick brown fox ...").
    let want = "de7c9b85b8b78aa6bc8a7a36f70a90701c9db4d9";
    let got: String = r.as_bytes().iter().map(|b| format!("{b:02x}")).collect();
    assert_eq!(got, want);
    assert_eq!(format!("{r:?}"), "Response(..)");
}

#[test]
fn round_trip_create_save_reopen() {
    for kdf in kdfs() {
        let vault = new_vault(kdf);
        let dev = SoftwareKey::new(SECRET);
        let (bytes, _) = save(&vault, &dev).unwrap();
        let key = unlock_key(&base(), &bytes, &dev).unwrap();
        let reopened = Vault::open(&bytes, &key).unwrap();
        assert_eq!(reopened.counts(), vault.counts());
        // Password alone, or password with the wrong composition, does not open it.
        assert_eq!(Vault::open(&bytes, &base()).unwrap_err(), Error::WrongKey);
    }
}

#[test]
fn the_response_is_hmac_sha1_of_the_seed_and_enters_after_the_password() {
    let vault = new_vault(Kdf::new_aes(10).unwrap());
    let dev = SoftwareKey::new(SECRET);
    let (bytes, _) = save(&vault, &dev).unwrap();
    let header = kpz_kdbx::read_header(&bytes).unwrap();
    let seed = challenge_for_kdf(&header.kdf);
    assert_eq!(seed.len(), 32);
    let mut mac = <Hmac<Sha1> as KeyInit>::new_from_slice(SECRET).unwrap();
    mac.update(&seed);
    let response = kpz_hwkey::Response::from_bytes(&mac.finalize().into_bytes()).unwrap();
    let by_hand = base().with_part(key_part(&response));
    assert!(Vault::open(&bytes, &by_hand).is_ok());
}

#[test]
fn wrong_secret_is_a_wrong_key() {
    let vault = new_vault(Kdf::new_aes(10).unwrap());
    let (bytes, _) = save(&vault, &SoftwareKey::new(SECRET)).unwrap();
    let wrong = SoftwareKey::new(b"another secret");
    let key = unlock_key(&base(), &bytes, &wrong).unwrap();
    assert_eq!(Vault::open(&bytes, &key).unwrap_err(), Error::WrongKey);
}

#[test]
fn missing_device_fails_before_anything_is_written() {
    let vault = new_vault(Kdf::new_aes(10).unwrap());
    let (bytes, _) = save(&vault, &SoftwareKey::new(SECRET)).unwrap();
    assert_eq!(
        unlock_key(&base(), &bytes, &SoftwareKey::absent()).unwrap_err(),
        HwKeyError::NoDevice
    );
    let opened = Vault::open(
        &bytes,
        &unlock_key(&base(), &bytes, &SoftwareKey::new(SECRET)).unwrap(),
    )
    .unwrap();
    for e in [
        HwKeyError::NoDevice,
        HwKeyError::Timeout,
        HwKeyError::TouchNotGiven,
        HwKeyError::Cancelled,
    ] {
        let dev = if e == HwKeyError::NoDevice {
            SoftwareKey::absent()
        } else {
            SoftwareKey::failing(e.clone())
        };
        // No bytes exist to write: prepare_save is the only step before the save and fails.
        assert_eq!(
            prepare_save(&base(), &opened.header().kdf, true, &dev, None).unwrap_err(),
            e
        );
    }
}

#[test]
fn a_save_renews_the_seed_and_asks_the_device_again() {
    let vault = new_vault(Kdf::new_argon2id(8 << 20, 1, 1).unwrap());
    let dev = SoftwareKey::new(SECRET);
    let (first, _) = save(&vault, &dev).unwrap();
    let key = unlock_key(&base(), &first, &dev).unwrap();
    let opened = Vault::open(&first, &key).unwrap();
    let seed1 = challenge_for_kdf(&opened.header().kdf);
    let (second, _) = save(&opened, &dev).unwrap();
    let seed2 = challenge_for_kdf(&kpz_kdbx::read_header(&second).unwrap().kdf);
    assert_ne!(seed1, seed2);
    let asked = dev.challenges_asked();
    // first save, unlock, second save: the second save asked for the NEW seed, not the
    // one it read.
    assert_eq!(asked, vec![seed1.clone(), seed1, seed2.clone()]);
    // And the result opens with a fresh response.
    let key2 = unlock_key(&base(), &second, &dev).unwrap();
    assert!(Vault::open(&second, &key2).is_ok());
}

#[test]
fn kdbx_3_is_refused_before_the_device_is_asked() {
    let fixture = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../tests/fixtures");
    let f = std::fs::read_dir(&fixture)
        .unwrap()
        .map(|e| e.unwrap().path())
        .find(|p| p.file_name().unwrap().to_string_lossy().starts_with("k3_"))
        .expect("a KDBX 3.1 fixture");
    let bytes = std::fs::read(f).unwrap();
    let dev = SoftwareKey::new(SECRET);
    assert_eq!(
        unlock_key(&base(), &bytes, &dev).unwrap_err(),
        HwKeyError::UnsupportedFormat
    );
    assert!(dev.challenges_asked().is_empty());
}

#[test]
fn without_a_hardware_key_the_composite_key_is_unchanged() {
    let vault = new_vault(Kdf::new_aes(10).unwrap());
    let bytes = vault.save(&base(), &VaultSaveOptions::default()).unwrap();
    assert!(Vault::open(&bytes, &base()).is_ok());
}

#[test]
fn an_argon2_salt_that_is_not_32_bytes_is_refused_before_the_device_is_asked() {
    let mut kdf = Kdf::new_argon2id(8 << 20, 1, 1).unwrap();
    if let Kdf::Argon2 { salt, .. } = &mut kdf {
        salt.truncate(16);
    }
    let dev = SoftwareKey::new(SECRET);
    let err = prepare_save(&base(), &kdf, false, &dev, None).unwrap_err();
    assert!(matches!(err, HwKeyError::UnsupportedChallenge));
    assert!(dev.challenges_asked().is_empty());
}

#[test]
fn the_open_proof_accepts_the_same_device_and_refuses_another() {
    use kpz_hwkey::unlock_key_with_proof;
    let dev = SoftwareKey::new(SECRET);
    let vault = new_vault(Kdf::new_aes(10).unwrap());
    let (bytes, _) = save(&vault, &dev).unwrap();
    let header = kpz_kdbx::read_header(&bytes).unwrap();
    let (_, proof) = unlock_key_with_proof(&base(), &header, &dev).unwrap();
    proof.check(&dev).unwrap();
    let other = SoftwareKey::new(b"another-slot-secret");
    assert!(matches!(proof.check(&other), Err(HwKeyError::Mismatch)));
}
