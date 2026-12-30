//! Passkeys: KeePassXC field convention, authenticator data layout, ES256 signatures,
//! hand-checked CBOR, save and reopen, identities without secrets.

#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing
)]

use kpz_core::passkey::{
    ASSERTION_FLAGS, F_CREDENTIAL_ID, F_PRIVATE_KEY, F_RELYING_PARTY, F_USER_HANDLE, F_USER_NAME, FLAG_AT,
    FLAG_BE, FLAG_BS, FLAG_UP, FLAG_UV, attestation_object_none, cose_key, decode_b64, encode_b64url,
    normalize_rp_id,
};
use kpz_core::{
    EntryChange, FieldValue, IdentityKind, NewDatabase, Passkey, PasskeyError, PasskeyTarget, Timestamp,
    Uuid, Vault, VaultSaveOptions,
};
use kpz_kdbx::CompositeKey;
use kpz_kdbx::crypto::cipher::Cipher;
use kpz_kdbx::crypto::kdf::Kdf;
use kpz_kdbx::header::Compression;
use kpz_kdbx::secret::SecretString;
use p256::ecdsa::signature::Verifier as _;
use p256::ecdsa::{DerSignature, VerifyingKey};
use sha2::{Digest as _, Sha256};

const RP: &str = "login.example.com";
const USER: &str = "sentinel-user@example.com";
const HANDLE: &[u8] = b"sentinel-handle-0123456789";

/// A throwaway P-256 key made with `openssl ecparam -genkey -name prime256v1 | openssl
/// pkcs8 -topk8 -nocrypt` for these tests only, and its public key as openssl printed it
/// (`openssl ec -pubout`): an independent check of the PEM reading.
const TEST_PEM: &str = concat!(
    "-----BEGIN PRIVATE KEY-----\n", // throwaway test vector; privacy-check: allow
    "MIGHAgEAMBMGByqGSM49AgEGCCqGSM49AwEHBG0wawIBAQQgoc/yuSL51jNy1sbS\n",
    "/ChyDJ285CzfL58ubc6fXUNStIShRANCAAS0h9uMvY9HOU0Ew1muU1/bUWQ6hX6u\n",
    "1MejkEMfdH0VYvZZ7att4cxMu7kO5LeSsU/JPDtC5RSDUt5oezMRyipG\n",
    "-----END PRIVATE KEY-----\n",
);
const TEST_PUB: &str = "04b487db8cbd8f47394d04c359ae535fdb51643a857eaed4c7a390431f747d1562f659edab6de1cc4cbbb90ee4b792b14fc93c3b42e5148352de687b3311ca2a46";

fn ts(unix: i64) -> Timestamp {
    Timestamp::from_unix(unix).unwrap()
}

fn hex(s: &str) -> Vec<u8> {
    (0..s.len())
        .step_by(2)
        .map(|i| u8::from_str_radix(&s[i..i + 2], 16).unwrap())
        .collect()
}

fn vault() -> Vault {
    Vault::create(
        NewDatabase {
            name: "P".to_owned(),
            cipher: Cipher::ChaCha20,
            kdf: Kdf::new_aes(10).unwrap(),
            compression: Compression::Gzip,
        },
        ts(1_800_000_000),
    )
    .unwrap()
}

fn plain(name: &str, v: &str) -> EntryChange {
    EntryChange::SetField {
        name: name.to_owned(),
        value: FieldValue::Plain(v.into()),
    }
}

/// An entry holding the openssl test key under the KeePassXC field names.
fn imported(v: &mut Vault, pem: &str, cred: &str, handle: &str) -> Uuid {
    let root = v.root().id();
    let e = v.add_entry(&root, ts(1_800_000_000)).unwrap();
    v.edit_entry(
        &e,
        vec![
            plain(F_CREDENTIAL_ID, cred),
            EntryChange::SetField {
                name: F_PRIVATE_KEY.to_owned(),
                value: FieldValue::Protected(SecretString::new(pem.to_owned())),
            },
            plain(F_RELYING_PARTY, RP),
            plain(F_USER_NAME, USER),
            plain(F_USER_HANDLE, handle),
        ],
        ts(1_800_000_001),
    )
    .unwrap();
    e
}

fn verify(public_sec1: &[u8], auth_data: &[u8], cdh: &[u8], sig: &[u8]) {
    let vk = VerifyingKey::from_sec1_bytes(public_sec1).unwrap();
    let mut msg = auth_data.to_vec();
    msg.extend_from_slice(cdh);
    let sig = DerSignature::try_from(sig).unwrap();
    vk.verify(&msg, &sig).expect("signature verifies");
}

// ------------------------------------------------------------------ CBOR vectors

#[test]
fn cose_key_matches_hand_computed_bytes() {
    let x: [u8; 32] = core::array::from_fn(|i| i as u8 + 1);
    let y: [u8; 32] = core::array::from_fn(|i| i as u8 + 0x21);
    // map(5) {1: 2, 3: -7, -1: 1, -2: bstr(32) x, -3: bstr(32) y}
    let mut want = hex("a5010203262001215820");
    want.extend_from_slice(&x);
    want.extend_from_slice(&hex("225820"));
    want.extend_from_slice(&y);
    assert_eq!(cose_key(&x, &y), want);
    assert_eq!(want.len(), 77);
}

#[test]
fn attestation_object_matches_hand_computed_bytes() {
    // map(3) {"fmt": "none", "attStmt": {}, "authData": bstr(3)}
    let want = hex("a363666d74646e6f6e656761747453746d74a068617574684461746143aaaaaa");
    assert_eq!(attestation_object_none(&[0xaa; 3]), want);
    // A 164-byte authData takes the one-byte length form, 300 bytes the two-byte form.
    let long = attestation_object_none(&[0; 164]);
    assert_eq!(&long[28..30], &[0x58, 0xa4]);
    let longer = attestation_object_none(&[0; 300]);
    assert_eq!(&longer[28..31], &[0x59, 0x01, 0x2c]);
}

// ------------------------------------------------------------------ convention

#[test]
fn reads_a_key_written_elsewhere_and_signs_verifiably() {
    let mut v = vault();
    let cred = [7u8; 16];
    let e = imported(&mut v, TEST_PEM, &encode_b64url(&cred), &encode_b64url(HANDLE));
    let p = v.passkey(&e).unwrap();
    assert_eq!(p.public_key_sec1(), hex(TEST_PUB));
    assert_eq!(p.info.credential_id, cred);
    assert_eq!(p.info.user_handle, HANDLE);
    assert_eq!(p.info.user_name, USER);

    let cdh = Sha256::digest(b"{\"type\":\"webauthn.get\"}");
    let a = p.assert(&cdh).unwrap();
    assert_eq!(a.credential_id, cred);
    assert_eq!(a.user_handle, HANDLE);
    // authenticatorData: rpIdHash, flags, counter, nothing else.
    assert_eq!(a.authenticator_data.len(), 37);
    assert_eq!(
        &a.authenticator_data[..32],
        Sha256::digest(RP.as_bytes()).as_slice()
    );
    // All four: macOS refuses a provider's answer without BS.
    assert_eq!(a.authenticator_data[32], FLAG_UP | FLAG_UV | FLAG_BE | FLAG_BS);
    assert_eq!(a.authenticator_data[32], ASSERTION_FLAGS);
    assert_eq!(&a.authenticator_data[33..37], &[0, 0, 0, 0]);
    verify(&hex(TEST_PUB), &a.authenticator_data, &cdh, &a.signature);

    // A changed client-data hash does not verify with the same signature.
    let other = Sha256::digest(b"other");
    let vk = VerifyingKey::from_sec1_bytes(&hex(TEST_PUB)).unwrap();
    let mut msg = a.authenticator_data.clone();
    msg.extend_from_slice(&other);
    assert!(
        vk.verify(&msg, &DerSignature::try_from(a.signature.as_slice()).unwrap())
            .is_err()
    );

    // The client-data hash must be 32 bytes.
    assert!(matches!(p.assert(&[0; 31]), Err(PasskeyError::InvalidInput(_))));
}

#[test]
fn reading_is_lenient_about_line_ends_and_base64_forms() {
    let mut v = vault();
    let crlf = TEST_PEM.replace('\n', "\r\n");
    let cred = [0xfb_u8, 0xff, 0x01, 0x02, 0x03];
    // Standard alphabet with padding for the id, base64url with padding for the handle.
    let std_padded = "+/8BAgM=";
    assert_eq!(decode_b64(std_padded).unwrap(), cred);
    let handle_padded = format!("{}==", encode_b64url(b"abcd"));
    let e = imported(&mut v, &crlf, std_padded, &handle_padded);
    let p = v.passkey(&e).unwrap();
    assert_eq!(p.public_key_sec1(), hex(TEST_PUB));
    assert_eq!(p.info.credential_id, cred);
    assert_eq!(p.info.user_handle, b"abcd");
}

#[test]
fn malformed_and_missing_passkeys_are_errors_without_content() {
    let mut v = vault();
    let root = v.root().id();
    let none = v.add_entry(&root, ts(1_800_000_000)).unwrap();
    assert!(matches!(v.passkey(&none), Err(PasskeyError::Missing)));
    let bad = imported(
        &mut v,
        "-----BEGIN PRIVATE KEY-----\nnot a key\n-----END PRIVATE KEY-----\n", // malformed on purpose; privacy-check: allow
        "AAAA",
        "",
    );
    let err = v.passkey(&bad).unwrap_err();
    assert_eq!(err, PasskeyError::Malformed("private key"));
    assert!(!format!("{err} {err:?}").contains("not a key"));
    let bad_id = imported(&mut v, TEST_PEM, "!!!", "");
    assert_eq!(
        v.passkey(&bad_id).unwrap_err(),
        PasskeyError::Malformed("credential id")
    );
    // Unreadable passkeys are left out of listings rather than failing them.
    assert_eq!(v.passkeys(RP).len(), 0);
}

#[test]
fn rp_ids_are_hosts() {
    assert_eq!(normalize_rp_id("Example.COM").as_deref(), Some("example.com"));
    for bad in [
        "",
        "https://example.com",
        "example.com/path",
        "example.com:443",
        "192.0.2.1",
        "[::1]",
        "a b",
    ] {
        assert_eq!(normalize_rp_id(bad), None, "{bad}");
    }
    assert!(matches!(
        Passkey::generate("https://example.com", USER, HANDLE),
        Err(PasskeyError::InvalidInput(_))
    ));
    assert!(matches!(
        Passkey::generate(RP, USER, &[]),
        Err(PasskeyError::InvalidInput(_))
    ));
    assert!(matches!(
        Passkey::generate(RP, USER, &[0; 65]),
        Err(PasskeyError::InvalidInput(_))
    ));
}

// ------------------------------------------------------------------ create, store, reopen

#[test]
fn created_passkey_uses_the_keepassxc_fields_and_survives_save() {
    let mut v = vault();
    let root = v.root().id();
    let (id, made) = v
        .create_passkey(
            PasskeyTarget::NewEntryIn(root),
            "Login.Example.com",
            USER,
            HANDLE,
            ts(1_800_000_010),
        )
        .unwrap();
    assert_eq!(made.info.entry, id);
    assert_eq!(made.info.credential_id.len(), 32);
    assert_eq!(made.info.rp_id, RP);

    let e = v.entry(&id).unwrap();
    // Exactly the five fields, the key protected and nothing else of them.
    for name in [F_CREDENTIAL_ID, F_RELYING_PARTY, F_USER_NAME, F_USER_HANDLE] {
        assert!(!e.field(name).unwrap().is_protected(), "{name}");
    }
    assert!(e.field(F_PRIVATE_KEY).unwrap().is_protected());
    let kpex: Vec<&str> = e
        .fields
        .iter()
        .map(|f| f.name())
        .filter(|n| n.starts_with("KPEX_"))
        .collect();
    assert_eq!(kpex.len(), 5);
    assert_eq!(
        e.plain(F_CREDENTIAL_ID).unwrap(),
        encode_b64url(&made.info.credential_id)
    );
    assert!(!e.plain(F_CREDENTIAL_ID).unwrap().contains('='));
    assert_eq!(e.plain(F_USER_HANDLE).unwrap(), encode_b64url(HANDLE));
    assert_eq!(e.plain(F_RELYING_PARTY).unwrap(), RP);
    assert_eq!(e.plain(F_USER_NAME).unwrap(), USER);
    assert_eq!(e.plain("Title").unwrap(), RP);
    assert_eq!(e.plain("UserName").unwrap(), USER);
    assert_eq!(e.plain("URL").unwrap(), format!("https://{RP}"));
    let pem = e.field(F_PRIVATE_KEY).unwrap().reveal();
    assert!(pem.as_str().starts_with("-----BEGIN PRIVATE KEY-----\n")); // header only; privacy-check: allow
    assert!(!pem.as_str().contains('\r'));

    // Registration: attested credential data holds the same key the assertion uses.
    let reg = made.registration();
    let ad = &reg.authenticator_data;
    assert_eq!(&ad[..32], Sha256::digest(RP.as_bytes()).as_slice());
    assert_eq!(ad[32], ASSERTION_FLAGS | FLAG_AT);
    assert_eq!(ad[32], 0x5d); // UP UV BE BS AT
    assert_eq!(&ad[33..37], &[0, 0, 0, 0]);
    assert_eq!(&ad[37..53], &[0; 16]);
    assert_eq!(&ad[53..55], &[0, 32]);
    assert_eq!(&ad[55..87], made.info.credential_id.as_slice());
    let cose = &ad[87..];
    assert_eq!(cose.len(), 77);
    assert_eq!(&cose[..10], &hex("a5010203262001215820")[..]);
    let mut sec1 = vec![4u8];
    sec1.extend_from_slice(&cose[10..42]);
    sec1.extend_from_slice(&cose[45..77]);
    assert_eq!(sec1, made.public_key_sec1());
    assert_eq!(reg.attestation_object, attestation_object_none(ad));
    assert_eq!(reg.credential_id, made.info.credential_id);

    // Save, reopen, sign: verifies with the public key from the registration.
    let key = CompositeKey::new().with_password(b"passkey-test");
    let bytes = v.save(&key, &VaultSaveOptions::default()).unwrap();
    let back = Vault::open(&bytes, &key).unwrap();
    let e = back.entry(&id).unwrap();
    assert!(e.field(F_PRIVATE_KEY).unwrap().is_protected());
    let p = back.passkey(&id).unwrap();
    let cdh = [0x5a_u8; 32];
    let a = p.assert(&cdh).unwrap();
    verify(&sec1, &a.authenticator_data, &cdh, &a.signature);
    assert_eq!(back.passkeys("LOGIN.example.com").len(), 1);
    assert!(back.passkeys("example.com").is_empty());
    assert!(back.passkeys("other.example.com").is_empty());
}

#[test]
fn create_in_an_existing_entry_keeps_its_fields_and_refuses_a_second_key() {
    let mut v = vault();
    let root = v.root().id();
    let e = v.add_entry(&root, ts(1_800_000_000)).unwrap();
    v.edit_entry(
        &e,
        vec![plain("Title", "Mine"), plain("URL", "https://example.org")],
        ts(1_800_000_001),
    )
    .unwrap();
    // Registration is an independent edit, even in the same second.
    let before = v.entry_snapshot(&e).unwrap();
    let (id, _) = v
        .create_passkey(PasskeyTarget::Entry(e), RP, USER, HANDLE, ts(1_800_000_001))
        .unwrap();
    let after = v.entry_snapshot(&id).unwrap();
    assert!(after.history_count > before.history_count && after.modified > before.modified);
    assert_eq!(id, e);
    let entry = v.entry(&e).unwrap();
    assert_eq!(entry.plain("Title").unwrap(), "Mine");
    assert_eq!(entry.plain("URL").unwrap(), "https://example.org");
    assert_eq!(entry.plain("UserName").unwrap(), USER);
    assert_eq!(
        v.create_passkey(PasskeyTarget::Entry(e), RP, USER, HANDLE, ts(1_800_000_003))
            .unwrap_err(),
        PasskeyError::AlreadyPresent
    );
    assert!(
        v.create_passkey(
            PasskeyTarget::NewEntryIn(Uuid::default()),
            RP,
            USER,
            HANDLE,
            ts(1_800_000_003)
        )
        .is_err()
    );
}

#[test]
fn two_passkeys_differ() {
    let a = Passkey::generate(RP, USER, HANDLE).unwrap();
    let b = Passkey::generate(RP, USER, HANDLE).unwrap();
    assert_ne!(a.info.credential_id, b.info.credential_id);
    assert_ne!(a.public_key_sec1(), b.public_key_sec1());
}

#[test]
fn debug_shows_no_passkey_content() {
    let mut v = vault();
    let root = v.root().id();
    let (_, p) = v
        .create_passkey(
            PasskeyTarget::NewEntryIn(root),
            RP,
            USER,
            HANDLE,
            ts(1_800_000_010),
        )
        .unwrap();
    let pem = v
        .entry(&p.info.entry)
        .unwrap()
        .field(F_PRIVATE_KEY)
        .unwrap()
        .reveal();
    let body: String = pem.as_str().lines().nth(1).unwrap().to_owned();
    let cred = encode_b64url(&p.info.credential_id);
    let texts = [
        format!("{p:?}"),
        format!("{:?}", p.info),
        format!("{:?}", p.assert(&[1; 32]).unwrap()),
        format!("{:?}", p.registration()),
        format!("{:?}", p.changes().unwrap()),
        format!("{:?}", v.credential_identities()),
    ];
    for t in &texts {
        for needle in [RP, USER, "sentinel-handle", body.as_str(), cred.as_str()] {
            assert!(!t.contains(needle), "{t}");
        }
    }
}

// ------------------------------------------------------------------ identities

#[test]
fn identities_carry_no_secrets() {
    let mut v = vault();
    let root = v.root().id();
    let (pk, _) = v
        .create_passkey(
            PasskeyTarget::NewEntryIn(root),
            RP,
            USER,
            HANDLE,
            ts(1_800_000_010),
        )
        .unwrap();
    let login = v.add_entry(&root, ts(1_800_000_000)).unwrap();
    v.edit_entry(
        &login,
        vec![
            plain("UserName", "alice"),
            EntryChange::SetField {
                name: "Password".to_owned(),
                value: FieldValue::Protected(SecretString::new("SENTINEL-PW".to_owned())),
            },
            plain("URL", "https://alice:SENTINEL-URLPW@shop.example.net/login"),
            plain("KP2A_URL_1", "https://m.shop.example.net"),
            plain("KP2A_URL_2", "shop.example.net"),
            plain("otp", "otpauth://totp/x?secret=JBSWY3DPEHPK3PXP"),
        ],
        ts(1_800_000_001),
    )
    .unwrap();
    // A protected URL and a protected user name are not shared.
    let hidden = v.add_entry(&root, ts(1_800_000_000)).unwrap();
    v.edit_entry(
        &hidden,
        vec![
            EntryChange::SetField {
                name: "URL".to_owned(),
                value: FieldValue::Protected(SecretString::new("https://secret.example".to_owned())),
            },
            plain("Password", "pw"),
        ],
        ts(1_800_000_001),
    )
    .unwrap();

    let ids = v.credential_identities();
    let pass: Vec<_> = ids.iter().filter(|i| i.kind == IdentityKind::Passkey).collect();
    assert_eq!(pass.len(), 1);
    assert_eq!(pass[0].entry, pk);
    assert_eq!(pass[0].service, RP);
    assert_eq!(pass[0].user_name, USER);
    assert_eq!(pass[0].user_handle, HANDLE);
    assert_eq!(pass[0].credential_id.len(), 32);

    let services = |k: IdentityKind| -> Vec<String> {
        ids.iter()
            .filter(|i| i.kind == k && i.entry == login)
            .map(|i| i.service.clone())
            .collect()
    };
    assert_eq!(
        services(IdentityKind::Password),
        vec!["shop.example.net", "m.shop.example.net"]
    );
    assert_eq!(
        services(IdentityKind::OneTimeCode),
        vec!["shop.example.net", "m.shop.example.net"]
    );
    assert!(ids.iter().all(|i| i.entry != hidden));
    for i in &ids {
        for s in [&i.service, &i.user_name] {
            assert!(!s.contains("SENTINEL"), "secret in an identity");
        }
    }
    // The passkey entry has an empty password: no password identity for it.
    assert!(
        ids.iter()
            .filter(|i| i.entry == pk)
            .all(|i| i.kind == IdentityKind::Passkey)
    );
}

#[test]
fn imported_handles_over_64_bytes_are_refused() {
    let mut v = vault();
    let long = encode_b64url(&[7u8; 65]);
    let e = imported(&mut v, TEST_PEM, "AAAA", &long);
    assert_eq!(
        v.passkey(&e).unwrap_err(),
        PasskeyError::Malformed("user handle length")
    );
    let ok = imported(&mut v, TEST_PEM, "AAAB", &encode_b64url(&[7u8; 64]));
    assert!(v.passkey(&ok).is_ok());
}

#[test]
fn imported_rp_ids_compare_and_hash_in_one_form() {
    let mut v = vault();
    let e = imported(&mut v, TEST_PEM, "AAAA", "");
    v.edit_entry(
        &e,
        vec![plain(F_RELYING_PARTY, " Example.COM. ")],
        ts(1_800_000_002),
    )
    .unwrap();
    let pk = v.passkey(&e).unwrap();
    assert_eq!(pk.info.rp_id, "example.com");
    assert!(pk.info.matches_rp("EXAMPLE.com."));
    assert!(!pk.info.matches_rp("evil-example.com"));
    assert!(!pk.info.matches_rp("sub.example.com"));
    assert_eq!(v.passkeys("example.com").len(), 1);
    let rp_hash = Sha256::digest(b"example.com");
    assert_eq!(&pk.authenticator_data(false)[..32], rp_hash.as_slice());
}

#[test]
fn a_protected_passkey_user_name_stays_out_of_identities() {
    let mut v = vault();
    let root = v.root().id();
    let (pk, _) = v
        .create_passkey(
            PasskeyTarget::NewEntryIn(root),
            RP,
            USER,
            HANDLE,
            ts(1_800_000_010),
        )
        .unwrap();
    v.edit_entry(
        &pk,
        vec![EntryChange::SetField {
            name: F_USER_NAME.to_owned(),
            value: FieldValue::Protected(SecretString::new("SENTINEL-HIDDEN".to_owned())),
        }],
        ts(1_800_000_011),
    )
    .unwrap();
    let ids = v.credential_identities();
    let p = ids
        .iter()
        .find(|i| i.entry == pk && i.kind == IdentityKind::Passkey)
        .unwrap();
    assert_eq!(p.user_name, "");
    assert!(!p.credential_id.is_empty());
    assert!(!format!("{ids:?}").contains("SENTINEL-HIDDEN"));
}
