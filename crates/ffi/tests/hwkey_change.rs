//! Adding, replacing and removing a hardware key on an open session
//! (`Vault::change_credentials_with_hardware_key`).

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

struct Fake {
    key: SoftwareKey,
    present: AtomicBool,
}

impl Fake {
    fn new(secret: &[u8]) -> Arc<Self> {
        Arc::new(Fake {
            key: SoftwareKey::new(secret),
            present: AtomicBool::new(true),
        })
    }
    fn dev(self: &Arc<Self>) -> Arc<dyn HardwareKey> {
        self.clone()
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
        Ok(r.as_bytes().to_vec())
    }
}

struct Cancelling;
impl HardwareKey for Cancelling {
    fn respond(&self, _: Vec<u8>) -> Result<Vec<u8>, HardwareKeyError> {
        Err(HardwareKeyError::Cancelled)
    }
}

fn creds(p: Option<&str>) -> Credentials {
    Credentials {
        password: p.map(|p| SecretBytes::new(p.as_bytes().to_vec())),
        key_file: None,
    }
}

fn plain() -> Arc<Vault> {
    let settings = NewVaultSettings {
        name: "HW".into(),
        cipher: None,
        kdf: Some(KdfSettings::AesKdf { rounds: 10 }),
        compression: None,
    };
    Vault::create(settings, creds(Some("pw")), NOW).unwrap()
}

fn save(v: &Vault) -> Result<Vec<u8>, VaultError> {
    let bytes = v.save(SaveOptions::default(), None)?;
    v.verify_saved(bytes.clone(), None)?;
    Ok(bytes)
}

fn open_hw(bytes: &[u8], pw: Option<&str>, dev: &Arc<Fake>) -> Result<Arc<Vault>, VaultError> {
    Vault::open_with_hardware_key(bytes.to_vec(), creds(pw), dev.dev(), None)
}

fn open_plain(bytes: &[u8], pw: &str) -> Result<Arc<Vault>, VaultError> {
    Vault::open(bytes.to_vec(), creds(Some(pw)), None)
}

fn change(v: &Vault, pw: Option<&str>, dev: Option<Arc<dyn HardwareKey>>) -> Result<(), VaultError> {
    v.change_credentials_with_hardware_key(creds(pw), dev, NOW)
}

fn add_entry(v: &Vault) {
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
                value: SecretString::new("T".to_owned()),
                protect: None,
            }],
        },
        NOW,
    )
    .unwrap();
}

fn count(v: &Vault) -> usize {
    v.entries(String::new(), SearchOptions::default()).unwrap().len()
}

#[test]
fn adding_a_key_to_a_plain_database() {
    let a = Fake::new(b"secret-a-0123456789");
    let v = plain();
    add_entry(&v);
    let first = save(&v).unwrap();
    let rev = v.revision().unwrap();
    change(&v, Some("pw"), Some(a.dev())).unwrap();
    assert!(v.uses_hardware_key().unwrap());
    assert_eq!(v.revision().unwrap(), rev + 1);
    assert_eq!(a.asked().len(), 1, "asked once, at the change");
    assert_eq!(v.quick_unlock_material().unwrap_err(), VaultError::Unsupported);

    let bytes = save(&v).unwrap();
    // The save asks for the renewed seed only: the change's answer is the open-time proof.
    assert_eq!(a.asked().len(), 2);
    assert_eq!(count(&open_hw(&bytes, Some("pw"), &a).unwrap()), 1);
    // The password alone, or with another key, no longer opens it.
    assert_eq!(open_plain(&bytes, "pw").unwrap_err(), VaultError::WrongKey);
    let b = Fake::new(b"secret-b-0123456789");
    assert_eq!(open_hw(&bytes, Some("pw"), &b).unwrap_err(), VaultError::WrongKey);
    // The earlier file is untouched and still opens with the password.
    assert_eq!(count(&open_plain(&first, "pw").unwrap()), 1);
}

#[test]
fn key_alone_protects_the_database() {
    let a = Fake::new(b"secret-a-0123456789");
    let v = plain();
    change(&v, None, Some(a.dev())).unwrap();
    let bytes = save(&v).unwrap();
    assert!(open_hw(&bytes, None, &a).is_ok());
    assert_eq!(open_hw(&bytes, Some("pw"), &a).unwrap_err(), VaultError::WrongKey);
}

#[test]
fn replacing_the_key() {
    let a = Fake::new(b"secret-a-0123456789");
    let b = Fake::new(b"secret-b-0123456789");
    let v = plain();
    change(&v, Some("pw"), Some(a.dev())).unwrap();
    let on_disk = save(&v).unwrap();
    let v = open_hw(&on_disk, Some("pw"), &a).unwrap();
    add_entry(&v);
    change(&v, Some("pw"), Some(b.dev())).unwrap();
    let asked_a = a.asked().len();
    let bytes = save(&v).unwrap();
    assert_eq!(a.asked().len(), asked_a, "the replaced key is not asked again");
    assert_eq!(count(&open_hw(&bytes, Some("pw"), &b).unwrap()), 1);
    assert_eq!(open_hw(&bytes, Some("pw"), &a).unwrap_err(), VaultError::WrongKey);
}

#[test]
fn changing_only_the_password_keeps_the_device() {
    let a = Fake::new(b"secret-a-0123456789");
    let v = plain();
    change(&v, Some("pw"), Some(a.dev())).unwrap();
    let on_disk = save(&v).unwrap();
    let v = open_hw(&on_disk, Some("pw"), &a).unwrap();
    change(&v, Some("new"), Some(a.dev())).unwrap();
    let bytes = save(&v).unwrap();
    assert!(open_hw(&bytes, Some("new"), &a).is_ok());
    assert_eq!(open_hw(&bytes, Some("pw"), &a).unwrap_err(), VaultError::WrongKey);
}

#[test]
fn removing_the_key() {
    let a = Fake::new(b"secret-a-0123456789");
    let v = plain();
    change(&v, Some("pw"), Some(a.dev())).unwrap();
    let on_disk = save(&v).unwrap();
    let v = open_hw(&on_disk, Some("pw"), &a).unwrap();
    add_entry(&v);
    let asked = a.asked().len();
    change(&v, Some("pw2"), None).unwrap();
    assert!(!v.uses_hardware_key().unwrap());
    let bytes = save(&v).unwrap();
    assert!(v.quick_unlock_material().is_ok());
    assert_eq!(a.asked().len(), asked, "no key is asked after removal");
    assert_eq!(count(&open_plain(&bytes, "pw2").unwrap()), 1);
    assert_eq!(open_plain(&bytes, "pw").unwrap_err(), VaultError::WrongKey);
}

#[test]
fn a_failing_device_leaves_the_session_as_it_was() {
    let a = Fake::new(b"secret-a-0123456789");
    let b = Fake::new(b"secret-b-0123456789");
    // Plain session.
    let v = plain();
    add_entry(&v);
    let rev = v.revision().unwrap();
    b.present.store(false, Ordering::SeqCst);
    assert_eq!(
        change(&v, Some("new"), Some(b.dev())).unwrap_err(),
        VaultError::HardwareKeyMissing
    );
    let cancelling: Arc<dyn HardwareKey> = Arc::new(Cancelling);
    assert_eq!(
        change(&v, Some("new"), Some(cancelling.clone())).unwrap_err(),
        VaultError::Cancelled
    );
    assert!(!v.uses_hardware_key().unwrap());
    assert_eq!(v.revision().unwrap(), rev);
    assert!(v.undo_state().unwrap().can_undo, "undo history kept");
    assert_eq!(count(&open_plain(&save(&v).unwrap(), "pw").unwrap()), 1);

    // Hardware-key session: the old key and password still protect the next save.
    change(&v, Some("pw"), Some(a.dev())).unwrap();
    let on_disk = save(&v).unwrap();
    let v = open_hw(&on_disk, Some("pw"), &a).unwrap();
    assert_eq!(
        change(&v, Some("new"), Some(b.dev())).unwrap_err(),
        VaultError::HardwareKeyMissing
    );
    assert_eq!(
        change(&v, Some("new"), Some(cancelling)).unwrap_err(),
        VaultError::Cancelled
    );
    let bytes = save(&v).unwrap();
    assert!(open_hw(&bytes, Some("pw"), &a).is_ok());
    assert_eq!(
        open_hw(&bytes, Some("new"), &a).unwrap_err(),
        VaultError::WrongKey
    );
}

#[test]
fn empty_credentials_without_a_device_are_refused() {
    let a = Fake::new(b"secret-a-0123456789");
    let v = plain();
    assert_eq!(change(&v, None, None).unwrap_err(), VaultError::NoCredentials);
    change(&v, Some("pw"), Some(a.dev())).unwrap();
    assert_eq!(change(&v, None, None).unwrap_err(), VaultError::NoCredentials);
    assert!(v.uses_hardware_key().unwrap(), "still protected by the key");
    // Without a device on a plain session it is ChangeCredentials.
    let p = plain();
    change(&p, Some("other"), None).unwrap();
    assert!(open_plain(&save(&p).unwrap(), "other").is_ok());
}

#[test]
fn undo_history_is_cleared_like_change_credentials() {
    let a = Fake::new(b"secret-a-0123456789");
    let v = plain();
    add_entry(&v);
    assert!(v.undo_state().unwrap().can_undo);
    change(&v, Some("pw"), Some(a.dev())).unwrap();
    let u = v.undo_state().unwrap();
    assert!(!u.can_undo && !u.can_redo);
    add_entry(&v);
    assert!(v.undo_state().unwrap().can_undo);
    change(&v, Some("pw"), None).unwrap();
    assert!(!v.undo_state().unwrap().can_undo);
}

#[test]
fn kdbx_3_1_sessions_cannot_gain_a_key() {
    let path = concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../tests/fixtures/k3_aeskdf6000_salsa20_pw.kdbx"
    );
    let bytes = std::fs::read(path).unwrap();
    let v = open_plain(&bytes, "demopass").unwrap();
    let a = Fake::new(b"secret-a-0123456789");
    assert_eq!(
        change(&v, Some("demopass"), Some(a.dev())).unwrap_err(),
        VaultError::Unsupported
    );
    assert!(!v.uses_hardware_key().unwrap());
    assert!(
        a.asked().is_empty(),
        "the device is not asked for a refused change"
    );
}
