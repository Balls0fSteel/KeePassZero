//! One-time-code setup links through the FFI: checked before use, stored as one undoable
//! edit, and refused without leaving anything behind.

#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing
)]

use std::sync::Arc;

use kpz_ffi::{
    ApplyResult, Command, CommandKind, Credentials, KdfSettings, NewVaultSettings, SearchOptions,
    SecretBytes, SecretString, Vault, VaultError, one_time_code_setup,
};

const NOW: i64 = 1_700_000_000;
const SEED: &str = "JBSWY3DPEHPK3PXP";

fn link(kind: &str) -> SecretString {
    SecretString::new(format!(
        "otpauth://{kind}/Example:demo?secret={SEED}&issuer=Example"
    ))
}

fn new_vault() -> Arc<Vault> {
    Vault::create(
        NewVaultSettings {
            name: "OTP".into(),
            cipher: None,
            kdf: Some(KdfSettings::AesKdf { rounds: 10 }),
            compression: None,
        },
        Credentials {
            password: Some(SecretBytes::new(b"otp-master".to_vec())),
            key_file: None,
        },
        NOW,
    )
    .unwrap()
}

fn store(
    v: &Vault,
    group: Option<String>,
    entry: Option<String>,
    uri: SecretString,
) -> Result<ApplyResult, VaultError> {
    v.apply(
        Command::SetUpOneTimeCode {
            group_id: group,
            entry_id: entry,
            uri,
        },
        NOW,
    )
}

fn count(v: &Vault) -> usize {
    v.entries(String::new(), SearchOptions::default()).unwrap().len()
}

#[test]
fn a_link_names_its_account_but_never_prints() {
    let setup = one_time_code_setup(link("totp")).unwrap();
    assert_eq!(setup.issuer.as_deref(), Some("Example"));
    assert_eq!(setup.account.as_deref(), Some("demo"));
    assert!(!format!("{setup:?}").contains("Example"));
    let command = Command::SetUpOneTimeCode {
        group_id: None,
        entry_id: None,
        uri: link("totp"),
    };
    assert!(!format!("{command:?}").contains(SEED));
    assert_eq!(
        one_time_code_setup(link("hotp")).unwrap_err(),
        VaultError::Unsupported
    );
    assert_eq!(
        one_time_code_setup(SecretString::new("otpauth://totp/x".into())).unwrap_err(),
        VaultError::InvalidArgument
    );
}

#[test]
fn a_new_entry_is_one_undo_step() {
    let v = new_vault();
    let root = v.info().unwrap().root_group_id;
    let id = store(&v, Some(root), None, link("totp"))
        .unwrap()
        .created_id
        .unwrap();
    assert!(v.totp(id.clone(), NOW).unwrap().is_some());
    assert!(v.entry(id.clone()).unwrap().has_otp);
    assert_eq!(
        v.undo_state().unwrap().undo_kind,
        Some(CommandKind::SetUpOneTimeCode)
    );
    v.undo().unwrap();
    assert_eq!(count(&v), 0);
    v.redo().unwrap();
    assert!(v.totp(id.clone(), NOW).unwrap().is_some());

    // Into the entry that exists: nothing is created.
    assert_eq!(store(&v, None, Some(id), link("totp")).unwrap().created_id, None);
    assert_eq!(count(&v), 1);
}

#[test]
fn refusals_change_nothing() {
    let v = new_vault();
    let root = v.info().unwrap().root_group_id;
    let before = v.revision().unwrap();
    assert!(store(&v, Some(root.clone()), None, link("hotp")).is_err());
    assert!(store(&v, None, None, link("totp")).is_err());
    assert!(store(&v, Some(root.clone()), Some(root), link("totp")).is_err());
    assert!(store(&v, None, Some("00".repeat(16)), link("totp")).is_err());
    assert_eq!(count(&v), 0);
    assert_eq!(v.revision().unwrap(), before);
}
