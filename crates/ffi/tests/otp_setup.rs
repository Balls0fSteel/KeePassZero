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
    ApplyResult, Command, CommandKind, Credentials, EntryEdit, KdfSettings, NewVaultSettings,
    OneTimeCodeAlgorithm, OneTimeCodeSettings, SearchOptions, SecretBytes, SecretString, Vault, VaultError,
    one_time_code_link, one_time_code_preview, one_time_code_setup, read_one_time_code,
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

fn edit(v: &Vault, id: &str, changes: Vec<EntryEdit>) -> Result<ApplyResult, VaultError> {
    v.apply(
        Command::EditEntry {
            entry_id: id.to_owned(),
            changes,
        },
        NOW + 60,
    )
}

fn names(v: &Vault, id: &str) -> Vec<String> {
    v.entry(id.to_owned())
        .unwrap()
        .fields
        .into_iter()
        .map(|f| f.name)
        .collect()
}

#[test]
fn a_typed_key_or_link_is_read_and_everything_else_refused() {
    let read = |text: &str| read_one_time_code(SecretString::new(text.into()));
    for text in [SEED, "jbsw y3dp-ehpk 3pxp", " JBSWY3DPEHPK3PXP==\n"] {
        let s = read(text).unwrap();
        assert_eq!(
            (s.key.as_str(), s.digits, s.period, s.steam),
            (SEED, 6, 30, false)
        );
        assert!(!format!("{s:?}").contains(SEED));
    }
    let named = read_one_time_code(link("totp")).unwrap();
    assert_eq!(named.issuer.as_deref(), Some("Example"));
    for bad in [
        "",
        "123456",
        "JBSWY3DP",
        "JBSWY3DPEHPK3PX1",
        "https://example.org/",
        "otpauth://totp/x",
    ] {
        assert_eq!(read(bad).unwrap_err(), VaultError::InvalidArgument, "{bad}");
    }
    assert_eq!(
        read("otpauth-migration://offline?data=AA").unwrap_err(),
        VaultError::Unsupported
    );
    assert_eq!(
        read_one_time_code(link("hotp")).unwrap_err(),
        VaultError::Unsupported
    );
}

#[test]
fn settings_are_edited_and_removed_as_one_edit() {
    let v = new_vault();
    let root = v.info().unwrap().root_group_id;
    let id = store(&v, Some(root), None, link("totp"))
        .unwrap()
        .created_id
        .unwrap();
    let mut s = v.one_time_code_settings(id.clone()).unwrap().unwrap();
    s.digits = 8;
    s.period = 60;
    s.algorithm = OneTimeCodeAlgorithm::Sha256;
    let uri = one_time_code_link(s.clone()).unwrap();
    let title = EntryEdit::SetField {
        name: "Title".into(),
        value: SecretString::new("Both".into()),
        protect: None,
    };
    let history = v.entry_history(id.clone()).unwrap().len();
    edit(&v, &id, vec![title, EntryEdit::SetOneTimeCode { uri }]).unwrap();
    assert_eq!(v.entry_history(id.clone()).unwrap().len(), history + 1);
    assert_eq!(v.one_time_code_settings(id.clone()).unwrap(), Some(s.clone()));
    let shown = v.totp(id.clone(), NOW).unwrap().unwrap();
    assert_eq!((shown.code.len(), shown.period), (8, 60));
    assert_eq!(one_time_code_preview(s.clone(), NOW).unwrap().code, shown.code);

    edit(&v, &id, vec![EntryEdit::RemoveOneTimeCode]).unwrap();
    assert!(!v.entry(id.clone()).unwrap().has_otp);
    assert_eq!(v.one_time_code_settings(id.clone()).unwrap(), None);
    v.undo().unwrap();
    assert!(v.totp(id.clone(), NOW).unwrap().is_some());

    // Out of range or no key: refused, nothing changed.
    for (digits, period) in [(3, 30), (300, 30), (6, 0), (6, 9999)] {
        let bad = OneTimeCodeSettings {
            digits,
            period,
            ..s.clone()
        };
        assert!(one_time_code_link(bad.clone()).is_err());
        assert!(one_time_code_preview(bad, NOW).is_err());
    }
    let no_key = OneTimeCodeSettings {
        key: SecretString::new("!".into()),
        ..s
    };
    assert_eq!(
        one_time_code_link(no_key).unwrap_err(),
        VaultError::InvalidArgument
    );
}

#[test]
fn other_conventions_are_edited_in_place_and_removed_whole_even_when_broken() {
    let v = new_vault();
    let root = v.info().unwrap().root_group_id;
    let set = |name: &str, value: &str| EntryEdit::SetField {
        name: name.into(),
        value: SecretString::new(value.into()),
        protect: None,
    };
    let add = |fields: &[(&str, &str)]| {
        let id = v
            .apply(
                Command::AddEntry {
                    group_id: root.clone(),
                },
                NOW,
            )
            .unwrap()
            .created_id
            .unwrap();
        edit(&v, &id, fields.iter().map(|(n, x)| set(n, x)).collect()).unwrap();
        id
    };
    let plain = names(&v, &add(&[("PIN", "1")]));

    let keepass = add(&[
        ("PIN", "1"),
        ("TimeOtp-Secret-Base32", SEED),
        ("TimeOtp-Period", "60"),
    ]);
    let mut s = v.one_time_code_settings(keepass.clone()).unwrap().unwrap();
    assert_eq!(s.period, 60);
    s.digits = 8;
    let uri = one_time_code_link(s).unwrap();
    edit(&v, &keepass, vec![EntryEdit::SetOneTimeCode { uri }]).unwrap();
    assert!(!names(&v, &keepass).contains(&"otp".to_owned()));
    assert_eq!(v.totp(keepass.clone(), NOW).unwrap().unwrap().code.len(), 8);
    edit(&v, &keepass, vec![EntryEdit::RemoveOneTimeCode]).unwrap();
    assert_eq!(names(&v, &keepass), plain);

    let counter = add(&[
        ("PIN", "1"),
        ("HmacOtp-Secret-Base32", SEED),
        ("HmacOtp-Counter", "3"),
    ]);
    assert_eq!(
        v.one_time_code_settings(counter.clone()).unwrap_err(),
        VaultError::Unsupported
    );
    let broken = add(&[("PIN", "1"), ("TOTP Seed", "???"), ("TOTP Settings", "30;6")]);
    assert_eq!(
        v.one_time_code_settings(broken.clone()).unwrap_err(),
        VaultError::InvalidArgument
    );
    for id in [counter, broken] {
        edit(&v, &id, vec![EntryEdit::RemoveOneTimeCode]).unwrap();
        assert_eq!(names(&v, &id), plain);
    }
}
