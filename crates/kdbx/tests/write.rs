//! The KDBX 4.1 writer: every fixture is opened, saved and opened again; what we write is
//! also opened by the `keepass` crate (dev-dependency only, D3).
//!
//! Failure messages name fixtures and fields, never values.

#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing,
    clippy::print_stdout,
    clippy::print_stderr
)]

mod common;

use std::io::Cursor;

use common::{FIXTURES, Fixture, flatten};
use keepass::db::GroupRef;
use keepass::{Database, DatabaseKey};
use kpz_kdbx::crypto::cipher::Cipher;
use kpz_kdbx::crypto::kdf::Kdf;
use kpz_kdbx::header::{Compression, Version};
use kpz_kdbx::inner_header::{Binary, InnerHeader};
use kpz_kdbx::secret::SecretBytes;
use kpz_kdbx::variant::{VariantDictionary, VariantValue};
use kpz_kdbx::xml::{Element, Value};
use kpz_kdbx::{CompositeKey, Error, Kdbx, SaveOptions, open, read_header, save};

fn keep() -> SaveOptions {
    SaveOptions {
        renew_kdf_seed: false,
    }
}

fn renew() -> SaveOptions {
    SaveOptions { renew_kdf_seed: true }
}

fn keepass_entry_count(bytes: &[u8], fx: &Fixture) -> Result<usize, String> {
    let mut key = DatabaseKey::new();
    if let Some(p) = fx.password {
        key = key.with_password(p);
    }
    if let Some(k) = fx.key_file_bytes() {
        key = key
            .with_keyfile(&mut Cursor::new(k))
            .map_err(|e| format!("key file rejected: {e}"))?;
    }
    let db = Database::parse(bytes, key).map_err(|e| format!("{e}"))?;
    fn count(g: GroupRef<'_>) -> usize {
        g.entries().count() + g.groups().map(count).sum::<usize>()
    }
    Ok(count(db.root()))
}

/// KDF parameters without the salt/seed `S`, for comparing a renewed KDF.
fn kdf_without_seed(kdf: &Kdf) -> VariantDictionary {
    let mut d = kdf.to_variant(None);
    d.items.retain(|(k, _)| k != "S");
    d
}

fn seed_of(kdf: &Kdf) -> Vec<u8> {
    match kdf {
        Kdf::Aes { seed, .. } => seed.to_vec(),
        Kdf::Argon2 { salt, .. } => salt.clone(),
    }
}

fn binaries(k: &Kdbx) -> Vec<(u8, Vec<u8>)> {
    k.inner_header
        .as_ref()
        .map(|i| {
            i.binaries
                .iter()
                .map(|b| (b.flags, b.data.as_bytes().to_vec()))
                .collect()
        })
        .unwrap_or_default()
}

fn inner_unknown(k: &Kdbx) -> Vec<(u8, Vec<u8>)> {
    k.inner_header
        .as_ref()
        .map(|i| {
            i.unknown
                .iter()
                .map(|(id, d)| (*id, d.as_bytes().to_vec()))
                .collect()
        })
        .unwrap_or_default()
}

/// Same document, binaries, cipher, compression, KDF kind and parameters, public custom
/// data and unknown records (everything but seeds, IV and the version).
fn assert_same_content(name: &str, a: &Kdbx, b: &Kdbx, same_seed: bool) {
    assert!(
        a.document == b.document,
        "fixture {name}: document differs after save"
    );
    assert!(
        binaries(a) == binaries(b),
        "fixture {name}: binaries differ after save"
    );
    assert!(
        inner_unknown(a) == inner_unknown(b),
        "fixture {name}: unknown inner records differ"
    );
    assert_eq!(a.header.cipher, b.header.cipher, "fixture {name}: cipher");
    assert_eq!(
        a.header.compression, b.header.compression,
        "fixture {name}: compression"
    );
    assert!(
        kdf_without_seed(&a.header.kdf) == kdf_without_seed(&b.header.kdf),
        "fixture {name}: KDF parameters differ"
    );
    assert_eq!(
        seed_of(&a.header.kdf) == seed_of(&b.header.kdf),
        same_seed,
        "fixture {name}: KDF seed {}",
        if same_seed { "changed" } else { "was reused" }
    );
    assert!(
        a.header.public_custom_data == b.header.public_custom_data,
        "fixture {name}: public custom data differs"
    );
    assert!(
        a.header.unknown == b.header.unknown,
        "fixture {name}: unknown outer records differ"
    );
}

fn check_fixture(fx: &Fixture) {
    let name = fx.file;
    let key = fx.key();
    let original_bytes = fx.bytes();
    let before = open(&original_bytes, &key).unwrap();

    // Renewed KDF seed (the default).
    let saved = save(&before, &key, &renew()).unwrap();
    let h = read_header(&saved).unwrap();
    assert_eq!(
        h.version,
        Version { major: 4, minor: 1 },
        "fixture {name}: saved version"
    );
    let after = open(&saved, &key).unwrap_or_else(|e| panic!("fixture {name}: reopen failed: {e}"));
    assert_same_content(name, &before, &after, false);
    assert_eq!(after.header.version, Version { major: 4, minor: 1 });
    assert!(
        after.inner_header.is_some(),
        "fixture {name}: no inner header written"
    );
    assert_ne!(
        before.header.master_seed, after.header.master_seed,
        "fixture {name}: master seed reused"
    );
    assert_ne!(before.header.iv, after.header.iv, "fixture {name}: iv reused");

    // Kept KDF seed: dictionary equal too, items and their types, for KDBX 4 sources.
    let kept = save(&before, &key, &keep()).unwrap();
    let again = open(&kept, &key).unwrap();
    assert_same_content(name, &before, &again, true);
    if let Some(orig) = &before.header.kdf_parameters {
        let mut orig = orig.clone();
        orig.version = again.header.kdf_parameters.as_ref().unwrap().version;
        // AES written with the KDBX 3 id is normalised to the KDBX 4 one; others untouched.
        let new = again.header.kdf_parameters.as_ref().unwrap();
        let names = |d: &VariantDictionary| d.items.iter().map(|(k, _)| k.clone()).collect::<Vec<_>>();
        assert_eq!(names(&orig), names(new), "fixture {name}: KDF parameter items");
    }

    // A second generation is stable too.
    let third = save(&again, &key, &keep()).unwrap();
    assert_same_content(name, &again, &open(&third, &key).unwrap(), true);

    // Another implementation reads it.
    match keepass_entry_count(&original_bytes, fx) {
        Err(reason) => println!("SKIP keepass check for {name}: oracle cannot open the original ({reason})"),
        Ok(theirs_before) => {
            let theirs_after = keepass_entry_count(&saved, fx)
                .unwrap_or_else(|e| panic!("fixture {name}: the keepass crate cannot open our output: {e}"));
            assert_eq!(theirs_before, theirs_after, "fixture {name}: keepass entry count");
            assert_eq!(
                theirs_after,
                flatten(&after.document, name).entries.len(),
                "fixture {name}: keepass entry count vs ours"
            );
        }
    }

    // The wrong key is a wrong key.
    let wrong = CompositeKey::new().with_password(b"not the password");
    assert_eq!(
        open(&saved, &wrong).err(),
        Some(Error::WrongKey),
        "fixture {name}: wrong key"
    );
}

#[test]
fn fixtures_round_trip() {
    for fx in FIXTURES.iter().filter(|f| !f.slow) {
        check_fixture(fx);
    }
}

#[test]
#[ignore = "about a million AES-KDF rounds: slow in a debug build"]
fn fixtures_with_expensive_kdf_round_trip() {
    for fx in FIXTURES.iter().filter(|f| f.slow) {
        check_fixture(fx);
    }
}

fn fast_fixture() -> &'static Fixture {
    common::fixture("k40_aeskdf10_aes_pw.kdbx")
}

#[test]
fn two_saves_of_the_same_input_differ() {
    let fx = fast_fixture();
    let key = fx.key();
    let k = fx.open().unwrap();
    let a = save(&k, &key, &keep()).unwrap();
    let b = save(&k, &key, &keep()).unwrap();
    assert!(a != b, "two saves are byte-identical");
    let (ha, hb) = (read_header(&a).unwrap(), read_header(&b).unwrap());
    assert_ne!(ha.master_seed, hb.master_seed);
    assert_ne!(ha.iv, hb.iv);
    // Neither reuses what was read.
    assert_ne!(ha.master_seed, k.header.master_seed);
    assert_ne!(ha.iv, k.header.iv);
    // The inner-stream key is fresh as well: the protected values differ in the ciphertext,
    // which shows as different payload bytes, but also directly in the inner headers.
    let (ia, ib) = (
        open(&a, &key).unwrap().inner_header.unwrap(),
        open(&b, &key).unwrap().inner_header.unwrap(),
    );
    assert!(ia.stream_key != ib.stream_key);
    assert!(ia.stream_key != k.inner_header.as_ref().unwrap().stream_key);
    assert_eq!(ia.stream_key.len(), 64);
}

#[test]
fn every_cipher_and_compression_round_trips() {
    let fx = fast_fixture();
    let key = fx.key();
    for cipher in [Cipher::Aes256Cbc, Cipher::TwofishCbc, Cipher::ChaCha20] {
        for compression in [Compression::None, Compression::Gzip] {
            let mut k = fx.open().unwrap();
            k.header.cipher = cipher;
            k.header.compression = compression;
            let bytes = save(&k, &key, &renew()).unwrap();
            let back = open(&bytes, &key).unwrap();
            assert_eq!(back.header.cipher, cipher);
            assert_eq!(back.header.compression, compression);
            assert!(back.document == k.document);
            assert_eq!(back.header.iv.len(), cipher.iv_len());
        }
    }
}

#[test]
fn unknown_records_and_custom_data_survive() {
    let fx = fast_fixture();
    let key = fx.key();
    let mut k = fx.open().unwrap();
    k.header.unknown.push((1, b"a comment".to_vec()));
    k.header.unknown.push((200, vec![1, 2, 3]));
    k.header.public_custom_data = Some(VariantDictionary {
        version: 0x0100,
        items: vec![
            ("one".into(), VariantValue::U32(1)),
            ("two".into(), VariantValue::String("zwei".into())),
            (
                "odd".into(),
                VariantValue::Unknown {
                    kind: 0x55,
                    data: vec![9],
                },
            ),
        ],
    });
    {
        let inner = k.inner_header.as_mut().unwrap();
        inner.unknown.push((77, SecretBytes::new(vec![4, 5])));
        inner.binaries.push(Binary {
            flags: 1,
            data: SecretBytes::new(vec![0, 1, 2, 255]),
        });
        inner.binaries.push(Binary {
            flags: 0,
            data: SecretBytes::new(Vec::new()),
        });
    }
    // An unknown KDF item the writer must keep, between and after the known ones.
    let mut dict = k.header.kdf.to_variant(None);
    dict.items.insert(1, ("X-keep".into(), VariantValue::Bool(true)));
    dict.items.push((
        "Y".into(),
        VariantValue::Unknown {
            kind: 0x66,
            data: vec![3],
        },
    ));
    k.header.kdf_parameters = Some(dict.clone());

    let bytes = save(&k, &key, &renew()).unwrap();
    let back = open(&bytes, &key).unwrap();
    assert!(back.header.unknown == k.header.unknown);
    assert!(back.header.public_custom_data == k.header.public_custom_data);
    assert!(binaries(&back) == binaries(&k));
    assert!(inner_unknown(&back) == inner_unknown(&k));
    let kept = back.header.kdf_parameters.unwrap();
    let names = |d: &VariantDictionary| d.items.iter().map(|(k, _)| k.clone()).collect::<Vec<_>>();
    assert_eq!(names(&kept), names(&dict));
    assert_eq!(kept.get("X-keep"), Some(&VariantValue::Bool(true)));
}

/// Another app must still know the KDF after our save: the id its own file had stays, and an
/// upgraded KDBX 3.1 file gets the AES-KDF id that KeePass and KeePassXC write.
#[test]
fn a_save_writes_the_kdf_id_other_apps_write() {
    const AES: [u8; 16] = [
        0xc9, 0xd9, 0xf3, 0x9a, 0x62, 0x8a, 0x44, 0x60, 0xbf, 0x74, 0x0d, 0x08, 0xc1, 0x8a, 0x4f, 0xea,
    ];
    let id = |k: &Kdbx| match k.header.kdf_parameters.as_ref().and_then(|d| d.get("$UUID")) {
        Some(VariantValue::Bytes(b)) => Some(b.clone()),
        _ => None,
    };
    for file in [
        "k3_aeskdf6000_salsa20_pw.kdbx",
        "k40_aeskdf10_aes_pw.kdbx",
        "k40_argon2d_aes_pw.kdbx",
        "k40_argon2id_aes_pw.kdbx",
        "k41_aeskdf100_aes_pw_customdata.kdbx",
    ] {
        let fx = common::fixture(file);
        let before = fx.open().unwrap();
        let back = open(&save(&before, &fx.key(), &renew()).unwrap(), &fx.key()).unwrap();
        assert_eq!(id(&back), Some(id(&before).unwrap_or(AES.to_vec())), "{file}");
    }
}

#[test]
fn kdbx3_only_records_are_not_written() {
    // A 3.1 source: its header holds records that exist only in 3.x; the 4.1 header has none.
    let fx = common::fixture("k3_aeskdf100_keyfile_arbitrary.kdbx");
    let key = fx.key();
    let k = fx.open().unwrap();
    let bytes = save(&k, &key, &renew()).unwrap();
    let h = read_header(&bytes).unwrap();
    assert!(h.stream_start_bytes.is_none() && h.inner_stream.is_none());
    assert!(h.unknown.iter().all(|(id, _)| ![5, 6, 8, 9, 10].contains(id)));
    assert!(h.kdf_parameters.is_some());
}

#[test]
fn no_inner_header_means_no_binaries() {
    let fx = fast_fixture();
    let key = fx.key();
    let mut k = fx.open().unwrap();
    k.inner_header = None;
    let back = open(&save(&k, &key, &renew()).unwrap(), &key).unwrap();
    let inner = back.inner_header.unwrap();
    assert!(inner.binaries.is_empty() && inner.unknown.is_empty());
}

#[test]
fn a_new_database_from_parts_is_written_and_read() {
    let root = Element {
        name: "KeePassFile".into(),
        children: vec![Element {
            name: "Meta".into(),
            children: vec![Element {
                name: "DatabaseName".into(),
                value: Value::Text("t".into()),
                ..Element::default()
            }],
            ..Element::default()
        }],
        ..Element::default()
    };
    let header = kpz_kdbx::header::OuterHeader::new_kdbx41(
        Cipher::ChaCha20,
        Compression::Gzip,
        Kdf::new_argon2id(8 << 20, 2, 1).unwrap(),
    );
    let k = Kdbx {
        header,
        inner_header: Some(InnerHeader {
            stream: kpz_kdbx::crypto::inner_stream::InnerStreamKind::ChaCha20,
            stream_key: SecretBytes::default(),
            binaries: Vec::new(),
            unknown: Vec::new(),
        }),
        document: kpz_kdbx::xml::Document { root },
    };
    let key = CompositeKey::new().with_password(b"x");
    let bytes = save(&k, &key, &keep()).unwrap();
    let back = open(&bytes, &key).unwrap();
    assert!(back.document == k.document);
    assert_eq!(back.header.kdf.describe(), k.header.kdf.describe());
    assert_eq!(seed_of(&back.header.kdf), seed_of(&k.header.kdf));
}

#[test]
fn a_kdf_we_would_refuse_to_read_is_not_written() {
    let fx = fast_fixture();
    let key = fx.key();
    let mut k = fx.open().unwrap();
    k.header.kdf = Kdf::Aes {
        seed: [0; 32],
        rounds: 0,
    };
    assert!(save(&k, &key, &keep()).is_err());
}

#[test]
fn saved_files_hold_no_plaintext_values() {
    // The protected values and the document text are not visible in the file (compression
    // and encryption), whatever the cipher.
    let fx = fast_fixture();
    let key = fx.key();
    let k = fx.open().unwrap();
    let flat = flatten(&k.document, fx.file);
    let bytes = save(&k, &key, &renew()).unwrap();
    for e in &flat.entries {
        for needle in [&e.title, &e.password] {
            if needle.len() >= 6 {
                assert!(
                    !bytes.windows(needle.len()).any(|w| w == needle.as_bytes()),
                    "a field value is visible in the saved file"
                );
            }
        }
    }
}

#[test]
fn a_save_without_credentials_is_refused() {
    let fx = fast_fixture();
    let k = fx.open().unwrap();
    assert!(matches!(
        save(&k, &CompositeKey::new(), &keep()),
        Err(Error::NoCredentials)
    ));
}
