//! Hardware-key vaults through `edit_snapshot` and `merged_for_save` (the Windows client's
//! private-copy saves). Run with `--features windows-ui`.

#![cfg(feature = "windows-ui")]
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

/// A device whose slot secret can be exchanged: another key plugged into the same port.
struct Swappable(std::sync::Mutex<Option<SoftwareKey>>);

impl Swappable {
    fn new(secret: &[u8]) -> Arc<Self> {
        Arc::new(Swappable(std::sync::Mutex::new(Some(SoftwareKey::new(secret)))))
    }
    fn swap_to(&self, secret: &[u8]) {
        *self.0.lock().unwrap() = Some(SoftwareKey::new(secret));
    }
    fn unplug(&self) {
        *self.0.lock().unwrap() = None;
    }
}

impl HardwareKey for Swappable {
    fn respond(&self, challenge: Vec<u8>) -> Result<Vec<u8>, HardwareKeyError> {
        let r = self
            .0
            .lock()
            .unwrap()
            .as_ref()
            .ok_or(HardwareKeyError::NoDevice)?
            .respond(&challenge)
            .map_err(|_| HardwareKeyError::Failed)?;
        Ok(r.as_bytes().to_vec())
    }
}

fn no_renew() -> SaveOptions {
    SaveOptions {
        renew_kdf_seed: false,
        ..SaveOptions::default()
    }
}

fn opened_with_edit(dev: &Arc<Fake>) -> (Vec<u8>, Arc<Vault>) {
    let base = save(&new_vault(dev)).unwrap();
    let v = open(&base, "pw", dev).unwrap();
    (base, v)
}

#[test]
fn a_snapshot_of_a_keyed_vault_saves_and_reopens_with_the_key() {
    let dev = Fake::new(SECRET);
    let (base, v) = opened_with_edit(&dev);
    let snap = v.edit_snapshot().unwrap();
    assert!(snap.uses_hardware_key().unwrap());
    add_titled(&snap);
    let revision = v.revision().unwrap();
    let bytes = save(&snap).unwrap();
    // A renewing save asks the device for the new seed, like the source would.
    assert_ne!(seed_of(&bytes), seed_of(&base));
    assert_eq!(dev.asked().last().unwrap(), &seed_of(&bytes));
    assert_eq!(titles(&open(&bytes, "pw", &dev).unwrap()), 1);
    assert_eq!(open(&bytes, "wrong", &dev).unwrap_err(), VaultError::WrongKey);
    // The source is untouched.
    assert_eq!(titles(&v), 0);
    assert_eq!(v.revision().unwrap(), revision);
    // The snapshot goes on as the live vault.
    add_titled(&snap);
    assert_eq!(titles(&open(&save(&snap).unwrap(), "pw", &dev).unwrap()), 2);
}

#[test]
fn a_snapshot_of_a_vault_never_saved_saves_and_reopens() {
    let dev = Fake::new(SECRET);
    let v = new_vault(&dev);
    let snap = v.edit_snapshot().unwrap();
    add_titled(&snap);
    let bytes = save(&snap).unwrap();
    assert_eq!(titles(&open(&bytes, "pw", &dev).unwrap()), 1);
}

#[test]
fn a_snapshot_save_with_the_device_gone_fails_without_touching_the_source() {
    let dev = Fake::new(SECRET);
    let (_, v) = opened_with_edit(&dev);
    let snap = v.edit_snapshot().unwrap();
    add_titled(&snap);
    let revision = v.revision().unwrap();
    dev.unplug();
    assert_eq!(
        snap.save(SaveOptions::default(), None).unwrap_err(),
        VaultError::HardwareKeyMissing
    );
    assert_eq!(titles(&snap), 1, "the edit is still in the snapshot");
    assert_eq!((titles(&v), v.revision().unwrap()), (0, revision));
    // The source still saves once the key is back.
    dev.plug();
    save(&v).unwrap();
    // A failed credential change on a snapshot leaves the source as it was.
    dev.unplug();
    let snap2 = v.edit_snapshot().unwrap();
    let d: Arc<dyn HardwareKey> = dev.clone();
    assert_eq!(
        snap2
            .change_credentials_with_hardware_key(password("new"), Some(d), NOW)
            .unwrap_err(),
        VaultError::HardwareKeyMissing
    );
    dev.plug();
    let bytes = save(&v).unwrap();
    assert!(open(&bytes, "pw", &dev).is_ok());
}

#[test]
fn a_credential_change_on_a_snapshot_is_dropped_with_it() {
    let dev = Fake::new(SECRET);
    let (_, v) = opened_with_edit(&dev);
    let snap = v.edit_snapshot().unwrap();
    let d: Arc<dyn HardwareKey> = dev.clone();
    snap.change_credentials_with_hardware_key(password("new"), Some(d), NOW)
        .unwrap();
    let changed = save(&snap).unwrap();
    assert!(open(&changed, "new", &dev).is_ok());
    drop(snap);
    let bytes = save(&v).unwrap();
    assert!(
        open(&bytes, "pw", &dev).is_ok(),
        "the source kept its old password"
    );
    assert_eq!(open(&bytes, "new", &dev).unwrap_err(), VaultError::WrongKey);
}

#[test]
fn a_no_renew_snapshot_save_needs_no_device() {
    let dev = Fake::new(SECRET);
    let (base, v) = opened_with_edit(&dev);
    let snap = v.edit_snapshot().unwrap();
    add_titled(&snap);
    let asked = dev.asked().len();
    dev.unplug();
    let copy = snap.save(no_renew(), None).unwrap();
    snap.verify_saved(copy.clone(), None).unwrap();
    assert_eq!(dev.asked().len(), asked);
    assert_eq!(seed_of(&copy), seed_of(&base));
    dev.plug();
    assert_eq!(titles(&open(&copy, "pw", &dev).unwrap()), 1);
    // After a renewing snapshot save (verified), the next snapshot of it also needs none.
    let saved = save(&snap).unwrap();
    let next = snap.edit_snapshot().unwrap();
    add_titled(&next);
    dev.unplug();
    let copy2 = next.save(no_renew(), None).unwrap();
    assert_eq!(seed_of(&copy2), seed_of(&saved));
    dev.plug();
    assert_eq!(titles(&open(&copy2, "pw", &dev).unwrap()), 2);
}

#[test]
fn a_mismatching_device_is_refused_on_a_snapshot_like_on_the_source() {
    let dev = Fake::new(SECRET);
    let bytes = save(&new_vault(&dev)).unwrap();
    let swap = Swappable::new(SECRET);
    let d: Arc<dyn HardwareKey> = swap.clone();
    let v = Vault::open_with_hardware_key(bytes, password("pw"), d, None).unwrap();
    let snap = v.edit_snapshot().unwrap();
    add_titled(&snap);
    swap.swap_to(b"another-slot-secret");
    assert_eq!(
        snap.save(SaveOptions::default(), None).unwrap_err(),
        VaultError::HardwareKeyMismatch
    );
    swap.swap_to(SECRET);
    assert_eq!(titles(&open(&save(&snap).unwrap(), "pw", &dev).unwrap()), 1);
}

/// A desktop save asks through a snapshot and drops it when it fails. The error must still
/// count for the next try, else that one re-keys the file to the other device.
#[test]
fn a_device_swapped_after_a_save_is_refused_on_every_try() {
    let bytes = save(&new_vault(&Fake::new(SECRET))).unwrap();
    let swap = Swappable::new(SECRET);
    let d: Arc<dyn HardwareKey> = swap.clone();
    let v = Vault::open_with_hardware_key(bytes, password("pw"), d.clone(), None).unwrap();
    let saved = v.edit_snapshot().unwrap();
    save(&saved).unwrap();
    let theirs = save(&saved.edit_snapshot().unwrap()).unwrap();

    // Whatever call meets the unplugged device: a save, a merge, a key change.
    let save_once = |v: &Vault| v.save(SaveOptions::default(), None).map(|_| ());
    type Call<'a> = &'a dyn Fn(&Vault) -> Result<(), VaultError>;
    let calls: [Call; 3] = [
        &|v| save_once(v),
        &|v| v.merged_for_save(&theirs, NOW).map(|_| ()),
        &|v| v.change_credentials_with_hardware_key(password("new"), Some(d.clone()), NOW),
    ];
    for call in calls {
        save_once(&saved.edit_snapshot().unwrap()).unwrap();
        swap.unplug();
        assert!(call(&saved.edit_snapshot().unwrap()).is_err());
        swap.swap_to(b"another-slot-secret");
        for _ in 0..2 {
            let tried = save_once(&saved.edit_snapshot().unwrap());
            assert_eq!(tried, Err(VaultError::HardwareKeyMismatch));
        }
        swap.swap_to(SECRET);
    }
}

#[test]
fn merged_for_save_with_another_seed_asks_the_device_once() {
    let dev = Fake::new(SECRET);
    let (base, a) = opened_with_edit(&dev);
    let b = open(&base, "pw", &dev).unwrap();
    add_titled(&b);
    let theirs = save(&b).unwrap();
    assert_ne!(seed_of(&base), seed_of(&theirs));
    let snap = a.edit_snapshot().unwrap();
    add_titled(&snap);
    let asked = dev.asked().len();
    let (merged, changed) = snap.merged_for_save(&theirs, NOW).unwrap();
    assert!(changed || titles(&merged) == 2);
    assert_eq!(titles(&merged), 2);
    assert_eq!(dev.asked().len(), asked + 1);
    assert_eq!(dev.asked().last().unwrap(), &seed_of(&theirs));
    assert!(merged.uses_hardware_key().unwrap());
    // Neither input changed.
    assert_eq!((titles(&snap), titles(&a)), (1, 0));
    // The merged vault saves and reopens with the key; a no-renew save needs no device.
    let asked = dev.asked().len();
    dev.unplug();
    let copy = merged.save(no_renew(), None).unwrap();
    assert_eq!(dev.asked().len(), asked);
    assert_eq!(seed_of(&copy), seed_of(&theirs));
    dev.plug();
    assert_eq!(titles(&open(&copy, "pw", &dev).unwrap()), 2);
    assert_eq!(titles(&open(&save(&merged).unwrap(), "pw", &dev).unwrap()), 2);
}

#[test]
fn merged_for_save_with_the_same_kdf_needs_no_device() {
    let dev = Fake::new(SECRET);
    let (base, a) = opened_with_edit(&dev);
    let snap = a.edit_snapshot().unwrap();
    add_titled(&snap);
    let asked = dev.asked().len();
    dev.unplug();
    // The incoming file has the KDF the vault read: the stored composite key opens it.
    let (merged, _) = snap.merged_for_save(&base, NOW).unwrap();
    assert_eq!(titles(&merged), 1);
    assert_eq!(dev.asked().len(), asked);
    // With the device gone and another seed, the merge reports the device error.
    let b = open(&base, "pw", &dev_plugged(&dev)).unwrap();
    add_titled(&b);
    let theirs = save(&b).unwrap();
    dev.unplug();
    assert_eq!(
        snap.merged_for_save(&theirs, NOW).map(|_| ()).unwrap_err(),
        VaultError::HardwareKeyMissing
    );
}

fn dev_plugged(dev: &Arc<Fake>) -> Arc<Fake> {
    dev.plug();
    dev.clone()
}

#[test]
fn a_merged_snapshot_keeps_the_open_proof() {
    let dev = Fake::new(SECRET);
    let swap = Swappable::new(SECRET);
    let bytes = save(&new_vault(&dev)).unwrap();
    let d: Arc<dyn HardwareKey> = swap.clone();
    let v = Vault::open_with_hardware_key(bytes.clone(), password("pw"), d, None).unwrap();
    let snap = v.edit_snapshot().unwrap();
    add_titled(&snap);
    let (merged, _) = snap.merged_for_save(&bytes, NOW).unwrap();
    swap.swap_to(b"another-slot-secret");
    assert_eq!(
        merged.save(SaveOptions::default(), None).unwrap_err(),
        VaultError::HardwareKeyMismatch
    );
}

#[test]
fn a_plain_vault_snapshot_and_merge_are_unchanged() {
    let plain = Vault::create(settings(), password("pw"), NOW).unwrap();
    let base = plain.save(SaveOptions::default(), None).unwrap();
    plain.verify_saved(base.clone(), None).unwrap();
    let snap = plain.edit_snapshot().unwrap();
    assert!(!snap.uses_hardware_key().unwrap());
    add_titled(&snap);
    let (merged, _) = snap.merged_for_save(&base, NOW).unwrap();
    assert_eq!(titles(&merged), 1);
}
