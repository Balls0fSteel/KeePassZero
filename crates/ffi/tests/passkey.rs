//! Passkeys and credential identities through the FFI: create as an undoable command,
//! registration and assertion answers that verify, listing by relying party, save and
//! reopen, and no private key in any record.

#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing
)]

use std::sync::Arc;

use kpz_ffi::{
    Command, CommandKind, CredentialIdentity, CredentialKind, Credentials, EntryEdit, KdfSettings,
    NewVaultSettings, PasskeyAssertion, PasskeyInfo, PasskeyRegistration, SaveOptions, SecretBytes,
    SecretString, Vault, VaultError,
};
use p256::ecdsa::signature::Verifier as _;
use p256::ecdsa::{DerSignature, SigningKey, VerifyingKey};
use p256::pkcs8::DecodePrivateKey as _;
use sha2::{Digest as _, Sha256};

const NOW: i64 = 1_700_000_000;
const RP: &str = "sentinel-rp.example.com";
const USER: &str = "sentinel-user";
const HANDLE: &[u8] = b"sentinel-handle";
const KEY_FIELD: &str = "KPEX_PASSKEY_PRIVATE_KEY_PEM";

fn password(p: &str) -> Credentials {
    Credentials {
        password: Some(SecretBytes::new(p.as_bytes().to_vec())),
        key_file: None,
    }
}

fn new_vault() -> Arc<Vault> {
    Vault::create(
        NewVaultSettings {
            name: "PK".into(),
            cipher: None,
            kdf: Some(KdfSettings::AesKdf { rounds: 10 }),
            compression: None,
        },
        password("pk-master"),
        NOW,
    )
    .unwrap()
}

fn root(v: &Vault) -> String {
    v.info().unwrap().root_group_id
}

fn create(v: &Vault, group: Option<String>, entry: Option<String>) -> Result<String, VaultError> {
    v.apply(
        Command::CreatePasskey {
            group_id: group,
            entry_id: entry,
            rp_id: RP.into(),
            user_name: USER.into(),
            user_handle: HANDLE.to_vec(),
        },
        NOW,
    )
    .map(|r| r.created_id.unwrap())
}

/// The public key in SEC1 form from a registration's COSE key.
fn public_key(reg: &PasskeyRegistration) -> Vec<u8> {
    let ad = &reg.authenticator_data;
    let len = usize::from(u16::from_be_bytes([ad[53], ad[54]]));
    let cose = &ad[55 + len..];
    assert_eq!(cose.len(), 77);
    let mut sec1 = vec![4u8];
    sec1.extend_from_slice(&cose[10..42]);
    sec1.extend_from_slice(&cose[45..77]);
    sec1
}

fn verify(public: &[u8], a: &PasskeyAssertion, cdh: &[u8]) {
    let vk = VerifyingKey::from_sec1_bytes(public).unwrap();
    let mut msg = a.authenticator_data.clone();
    msg.extend_from_slice(cdh);
    vk.verify(&msg, &DerSignature::try_from(a.signature.as_slice()).unwrap())
        .expect("assertion verifies");
}

fn wire<T: uniffi::Lower<kpz_ffi::UniFfiTag, FfiType = uniffi::RustBuffer>>(value: T) -> Vec<u8> {
    T::lower(value).destroy_into_vec()
}

fn contains(haystack: &[u8], needle: &[u8]) -> bool {
    haystack.windows(needle.len()).any(|w| w == needle)
}

#[test]
fn create_register_assert_and_reopen() {
    let v = new_vault();
    let id = create(&v, Some(root(&v)), None).unwrap();
    assert_eq!(
        v.undo_state().unwrap().undo_kind,
        Some(CommandKind::CreatePasskey)
    );

    let reg = v.passkey_registration(id.clone()).unwrap();
    assert_eq!(reg.credential_id.len(), 32);
    assert_eq!(
        &reg.authenticator_data[..32],
        Sha256::digest(RP.as_bytes()).as_slice()
    );
    assert_eq!(reg.authenticator_data[32], 0x5d); // UP UV BE BS AT
    let public = public_key(&reg);

    let listed = v.passkeys(RP.to_uppercase()).unwrap();
    assert_eq!(listed.len(), 1);
    assert_eq!(listed[0].entry_id, id);
    assert_eq!(listed[0].credential_id, reg.credential_id);
    assert_eq!(listed[0].user_handle, HANDLE);
    assert_eq!(listed[0].user_name, USER);
    assert_eq!(listed[0].rp_id, RP);
    assert!(v.passkeys("example.com".into()).unwrap().is_empty());

    let cdh = Sha256::digest(b"client data").to_vec();
    let a = v.passkey_assert(id.clone(), cdh.clone(), NOW).unwrap();
    assert_eq!(a.credential_id, reg.credential_id);
    assert_eq!(a.user_handle, HANDLE);
    assert_eq!(a.authenticator_data.len(), 37);
    assert_eq!(a.authenticator_data[32], 0x1d); // UP UV BE BS
    verify(&public, &a, &cdh);
    assert_eq!(
        v.passkey_assert(id.clone(), vec![0; 16], NOW).unwrap_err(),
        VaultError::InvalidArgument
    );

    // Save, verify, reopen: the same passkey signs.
    let bytes = v.save(SaveOptions::default(), None).unwrap();
    v.verify_saved(bytes.clone(), None).unwrap();
    let back = Vault::open(bytes, password("pk-master"), None).unwrap();
    let a = back.passkey_assert(id.clone(), cdh.clone(), NOW).unwrap();
    verify(&public, &a, &cdh);
    let detail = back.entry(id).unwrap();
    assert!(detail.has_passkey);
    let key = detail.fields.iter().find(|f| f.name == KEY_FIELD).unwrap();
    assert!(key.protected && key.sensitive && key.value.is_none());
}

#[test]
fn create_is_undoable_and_checks_its_target() {
    let v = new_vault();
    let r = root(&v);
    let id = create(&v, Some(r.clone()), None).unwrap();
    let before = v.passkey_registration(id.clone()).unwrap();
    v.undo().unwrap();
    assert_eq!(v.entry(id.clone()).unwrap_err(), VaultError::NotFound);
    assert!(v.passkeys(RP.into()).unwrap().is_empty());
    v.redo().unwrap();
    assert_eq!(v.passkeys(RP.into()).unwrap().len(), 1);
    // The same key and credential id come back (the attestation object holds both), and
    // the key still signs.
    let after = v.passkey_registration(id.clone()).unwrap();
    assert_eq!(after.attestation_object, before.attestation_object);
    assert_eq!(after.credential_id, before.credential_id);
    assert!(v.passkey_assert(id.clone(), vec![7u8; 32], NOW).is_ok());

    // Exactly one of group and entry.
    assert_eq!(create(&v, None, None).unwrap_err(), VaultError::InvalidArgument);
    assert_eq!(
        create(&v, Some(r.clone()), Some(id.clone())).unwrap_err(),
        VaultError::InvalidArgument
    );
    // A second passkey in the same entry is refused, and changes nothing.
    let rev = v.revision().unwrap();
    assert_eq!(
        create(&v, None, Some(id.clone())).unwrap_err(),
        VaultError::InvalidArgument
    );
    assert_eq!(v.revision().unwrap(), rev);
    // Into an existing entry without one.
    let plain = v
        .apply(Command::AddEntry { group_id: r.clone() }, NOW)
        .unwrap()
        .created_id
        .unwrap();
    assert_eq!(create(&v, None, Some(plain.clone())).unwrap(), plain);
    // A bad relying-party id.
    let bad = v.apply(
        Command::CreatePasskey {
            group_id: Some(r),
            entry_id: None,
            rp_id: "https://example.com/".into(),
            user_name: USER.into(),
            user_handle: HANDLE.to_vec(),
        },
        NOW,
    );
    assert_eq!(bad.unwrap_err(), VaultError::InvalidArgument);
    assert_eq!(
        v.passkey_assert("00".repeat(16), vec![0; 32], NOW).unwrap_err(),
        VaultError::NotFound
    );
}

#[test]
fn identities_list_each_kind_without_secrets() {
    let v = new_vault();
    let r = root(&v);
    let pk = create(&v, Some(r.clone()), None).unwrap();
    let login = v
        .apply(Command::AddEntry { group_id: r }, NOW)
        .unwrap()
        .created_id
        .unwrap();
    let set = |name: &str, value: &str| EntryEdit::SetField {
        name: name.into(),
        value: SecretString::new(value.to_owned()),
        protect: None,
    };
    v.apply(
        Command::EditEntry {
            entry_id: login.clone(),
            changes: vec![
                set("UserName", "bob"),
                set("Password", "SENTINEL-PASSWORD"),
                set("URL", "https://bob:SENTINEL-URLPW@shop.example.net/"),
                set("otp", "otpauth://totp/x?secret=JBSWY3DPEHPK3PXP"),
            ],
        },
        NOW + 1,
    )
    .unwrap();
    let ids = v.credential_identities().unwrap();
    let kinds: Vec<(String, CredentialKind, String)> = ids
        .iter()
        .map(|i| (i.entry_id.clone(), i.kind, i.service.clone()))
        .collect();
    assert_eq!(
        kinds,
        vec![
            (pk.clone(), CredentialKind::Passkey, RP.to_owned()),
            (
                login.clone(),
                CredentialKind::Password,
                "shop.example.net".to_owned()
            ),
            (login, CredentialKind::OneTimeCode, "shop.example.net".to_owned()),
        ]
    );
    assert_eq!(ids[0].user_handle.as_deref(), Some(HANDLE));
    assert_eq!(ids[0].credential_id.as_ref().map(Vec::len), Some(32));
    assert!(ids[1].credential_id.is_none() && ids[1].user_handle.is_none());
    assert_eq!(ids[1].user_name, "bob");
    for i in &ids {
        let w = wire(i.clone());
        assert!(!contains(&w, b"SENTINEL-PASSWORD") && !contains(&w, b"SENTINEL-URLPW"));
        assert!(!contains(&w, b"JBSWY3DPEHPK3PXP"));
    }
}

#[test]
fn no_private_key_in_any_record_and_debug_redacts() {
    let v = new_vault();
    let id = create(&v, Some(root(&v)), None).unwrap();
    let pem = String::from_utf8(v.reveal(id.clone(), KEY_FIELD.into()).unwrap()).unwrap();
    let scalar = SigningKey::from_pkcs8_pem(&pem).unwrap().to_bytes().to_vec();
    let body: Vec<&str> = pem.lines().filter(|l| !l.starts_with("-----")).collect();

    let listed: Vec<PasskeyInfo> = v.passkeys(RP.into()).unwrap();
    let assertion = v.passkey_assert(id.clone(), vec![3; 32], NOW).unwrap();
    let registration = v.passkey_registration(id.clone()).unwrap();
    let identities: Vec<CredentialIdentity> = v.credential_identities().unwrap();
    let mut wires = vec![
        wire(listed.clone()),
        wire(assertion.clone()),
        wire(registration.clone()),
        wire(identities.clone()),
        wire(v.entry(id.clone()).unwrap()),
        wire(
            v.entries(String::new(), kpz_ffi::SearchOptions::default())
                .unwrap(),
        ),
    ];
    wires.push(wire(v.entry_history(id).unwrap()));
    for w in &wires {
        assert!(!contains(w, &scalar), "raw private key in a record");
        for line in &body {
            assert!(!contains(w, line.as_bytes()), "PEM in a record");
        }
    }
    let debugs = [
        format!("{listed:?}"),
        format!("{assertion:?}"),
        format!("{registration:?}"),
        format!("{identities:?}"),
        format!(
            "{:?}",
            Command::CreatePasskey {
                group_id: None,
                entry_id: None,
                rp_id: RP.into(),
                user_name: USER.into(),
                user_handle: HANDLE.to_vec(),
            }
        ),
    ];
    for d in &debugs {
        for needle in [RP, USER, "sentinel-handle", body[0]] {
            assert!(!d.contains(needle), "{d}");
        }
    }
}

#[test]
fn removing_a_passkey_takes_every_field_of_it_and_nothing_else() {
    let v = new_vault();
    let id = create(&v, Some(root(&v)), None).unwrap();
    let edit = |changes| {
        v.apply(
            Command::EditEntry {
                entry_id: id.clone(),
                changes,
            },
            NOW,
        )
        .unwrap()
    };
    let set = |name: &str, value: &str| EntryEdit::SetField {
        name: name.into(),
        value: SecretString::new(value.into()),
        protect: None,
    };
    edit(vec![set("KPEX_PASSKEY_FROM_ANOTHER_APP", "1"), set("PIN", "2")]);
    edit(vec![EntryEdit::RemovePasskey]);
    let entry = v.entry(id.clone()).unwrap();
    assert!(!entry.has_passkey);
    assert!(entry.fields.iter().all(|f| !f.name.starts_with("KPEX_PASSKEY_")));
    assert!(entry.fields.iter().any(|f| f.name == "PIN"));
    assert_eq!(entry.title.as_deref(), Some(RP));
    assert!(v.passkeys(RP.into()).unwrap().is_empty());
    // The entry can take a new one, and undo brings the old one back.
    v.undo().unwrap();
    assert_eq!(v.passkeys(RP.into()).unwrap().len(), 1);
    v.redo().unwrap();
    create(&v, None, Some(id.clone())).unwrap();
}
