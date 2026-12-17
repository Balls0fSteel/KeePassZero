//! Saving at model level on the whole fixture corpus: `Vault::to_kdbx4` read back with
//! `Vault::from_kdbx` (no encryption), and full save -> open round trips (these need the M2
//! writer and are ignored until it lands).
//!
//! Failure messages name the fixture and what differs, never a value.

#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing
)]

#[path = "../../kdbx/tests/common/mod.rs"]
mod common;

use common::{FIXTURES, Fixture, flatten};
use kpz_core::model::{Entry, Group, Times};
use kpz_core::time::TimeEncoding;
use kpz_core::{EntryChange, FieldValue, NewDatabase, Time, Timestamp, Vault, VaultSaveOptions};
use kpz_kdbx::crypto::cipher::Cipher;
use kpz_kdbx::crypto::kdf::Kdf;
use kpz_kdbx::header::Compression;
use kpz_kdbx::secret::{SecretBytes, SecretString};
use kpz_kdbx::xml::{Element, Value};

// ------------------------------------------------------------------ comparing trees

/// Order among differently named siblings is not significant; booleans compare
/// case-insensitively (as in `real_files.rs`). `Meta/Generator` is dropped: a save names
/// this app there.
fn normalize(e: &Element) -> Element {
    let mut children: Vec<Element> = e
        .children
        .iter()
        .filter(|c| !(e.name == "Meta" && c.name == "Generator"))
        .map(normalize)
        .collect();
    children.sort_by(|a, b| a.name.cmp(&b.name));
    Element {
        name: e.name.clone(),
        attrs: e.attrs.clone(),
        value: match &e.value {
            Value::Text(t) if t.is_empty() => Value::None,
            Value::Text(t)
                if ["true", "false", "null"]
                    .iter()
                    .any(|b| t.eq_ignore_ascii_case(b)) =>
            {
                Value::text(t.to_ascii_lowercase())
            }
            v => v.clone(),
        },
        children,
    }
}

/// Path and kind of the first difference, without any value.
fn first_difference(a: &Element, b: &Element, path: &str) -> Option<String> {
    let here = format!("{path}/{}", a.name);
    if a.name != b.name {
        return Some(format!("{here}: name differs ({})", b.name));
    }
    if a.attrs != b.attrs {
        return Some(format!("{here}: attributes differ"));
    }
    if a.value != b.value {
        return Some(format!("{here}: value differs"));
    }
    if a.children.len() != b.children.len() {
        return Some(format!(
            "{here}: {} vs {} children",
            a.children.len(),
            b.children.len()
        ));
    }
    a.children
        .iter()
        .zip(&b.children)
        .find_map(|(x, y)| first_difference(x, y, &here))
}

// ------------------------------------------------------------------ comparing models

fn same_instants(a: Option<&Time>, b: Option<&Time>, what: &str) {
    match (a, b) {
        (None, None) => {}
        (Some(x), Some(y)) => {
            assert_eq!(x.value(), y.value(), "{what}: a time changed");
            match x.value() {
                Some(_) => assert_eq!(y.encoding(), TimeEncoding::Binary, "{what}: not KDBX 4 form"),
                None => assert!(x.raw() == y.raw(), "{what}: an unparsed time changed"),
            }
        }
        _ => panic!("{what}: a time appeared or vanished"),
    }
}

fn same_times(a: Option<&Times>, b: Option<&Times>, what: &str) {
    match (a, b) {
        (None, None) => {}
        (Some(x), Some(y)) => {
            same_instants(x.creation_time.as_ref(), y.creation_time.as_ref(), what);
            same_instants(
                x.last_modification_time.as_ref(),
                y.last_modification_time.as_ref(),
                what,
            );
            same_instants(x.last_access_time.as_ref(), y.last_access_time.as_ref(), what);
            same_instants(x.expiry_time.as_ref(), y.expiry_time.as_ref(), what);
            same_instants(x.location_changed.as_ref(), y.location_changed.as_ref(), what);
            assert_eq!(x.expires, y.expires, "{what}: expires");
            assert_eq!(x.usage_count, y.usage_count, "{what}: usage count");
        }
        _ => panic!("{what}: times appeared or vanished"),
    }
}

/// Fields, attachment bytes, times and history of one entry in two vaults.
fn same_entry(va: &Vault, a: &Entry, vb: &Vault, b: &Entry, what: &str) {
    assert_eq!(a.uuid, b.uuid, "{what}: uuid");
    assert_eq!(a.fields.len(), b.fields.len(), "{what}: field count");
    for (fa, fb) in a.fields.iter().zip(&b.fields) {
        assert!(fa.name() == fb.name(), "{what}: field names differ");
        assert!(
            fa.reveal().as_str() == fb.reveal().as_str(),
            "{what}: a field value differs"
        );
        assert_eq!(fa.is_protected(), fb.is_protected(), "{what}: protection");
    }
    assert_eq!(a.attachments.len(), b.attachments.len(), "{what}: attachments");
    for (xa, xb) in a.attachments.iter().zip(&b.attachments) {
        assert!(xa.name == xb.name, "{what}: attachment names differ");
        let da = va.binary_data(xa).map(SecretBytes::as_bytes);
        let db = vb.binary_data(xb).map(SecretBytes::as_bytes);
        assert!(da.is_some(), "{what}: attachment did not resolve before");
        assert!(da == db, "{what}: attachment bytes differ");
    }
    same_times(a.times.as_ref(), b.times.as_ref(), what);
    assert_eq!(a.history().len(), b.history().len(), "{what}: history length");
    for (ha, hb) in a.history().iter().zip(b.history()) {
        same_entry(va, ha, vb, hb, &format!("{what} (history)"));
    }
}

fn same_group(va: &Vault, a: &Group, vb: &Vault, b: &Group, what: &str) {
    assert_eq!(a.uuid, b.uuid, "{what}: group uuid");
    same_times(a.times.as_ref(), b.times.as_ref(), what);
    assert_eq!(a.entries.len(), b.entries.len(), "{what}: entry count");
    for (i, (ea, eb)) in a.entries.iter().zip(&b.entries).enumerate() {
        same_entry(va, ea, vb, eb, &format!("{what}: entry {i}"));
    }
    assert_eq!(a.groups.len(), b.groups.len(), "{what}: group count");
    for (i, (ga, gb)) in a.groups.iter().zip(&b.groups).enumerate() {
        same_group(va, ga, vb, gb, &format!("{what}/{i}"));
    }
}

fn check_model_round_trip(fx: &Fixture) {
    let name = fx.file;
    let kdbx = fx.open().unwrap_or_else(|e| panic!("{name}: {e}"));
    let original = kdbx.document.clone();
    let vault = Vault::from_kdbx(kdbx).unwrap_or_else(|e| panic!("{name}: model: {e}"));

    let k = vault.to_kdbx4();
    assert_eq!(
        (k.header.version.major, k.header.version.minor),
        (4, 1),
        "{name}: version"
    );
    assert!(k.inner_header.is_some(), "{name}: inner header");
    let doc = k.document.clone();
    let back = Vault::from_kdbx(k).unwrap_or_else(|e| panic!("{name}: converted model: {e}"));

    assert_eq!(back.counts(), vault.counts(), "{name}: counts");
    assert!(back.meta().header_hash.is_none(), "{name}: header hash");
    assert_eq!(
        back.meta().generator.as_deref(),
        Some("KeePassZero"),
        "{name}: generator"
    );

    // Entries, fields and attachment bytes, by the flat view of both documents.
    let fa = flatten(&original, name);
    let fb = flatten(&doc, name);
    assert!(fa.groups == fb.groups, "{name}: group names differ");
    assert_eq!(fa.entries.len(), fb.entries.len(), "{name}: entry count");
    for (i, (a, b)) in fa.entries.iter().zip(&fb.entries).enumerate() {
        if let Some(d) = a.first_difference(b) {
            panic!("{name}: entry {i}: {d} differs");
        }
    }
    same_group(&vault, vault.root(), &back, back.root(), name);

    if fx.version.0 >= 4 {
        // KDBX 4: the same document apart from Meta/Generator.
        if let Some(d) = first_difference(&normalize(&original.root), &normalize(&doc.root), "") {
            panic!("{name}: converted document differs at {d}");
        }
    } else {
        // KDBX 3.1: Meta/Binaries and Meta/HeaderHash are gone, the rest is the same
        // document apart from the time encoding (instants compared above).
        assert!(back.meta().binaries.is_none(), "{name}: Meta/Binaries");
        assert_eq!(back.binary_count(), vault.binary_count(), "{name}: pool size");
    }
}

#[test]
fn every_fixture_converts_to_kdbx41_without_loss() {
    for fx in FIXTURES.iter().filter(|f| !f.slow) {
        check_model_round_trip(fx);
    }
}

#[test]
#[ignore = "about a million AES-KDF rounds; run in release (CI does)"]
fn slow_fixtures_convert_to_kdbx41_without_loss() {
    for fx in FIXTURES.iter().filter(|f| f.slow) {
        check_model_round_trip(fx);
    }
}

// ------------------------------------------------------------------ full save -> open

fn options() -> VaultSaveOptions {
    VaultSaveOptions {
        allow_upgrade: true,
        ..VaultSaveOptions::default()
    }
}

fn check_save_open(fx: &Fixture) {
    let name = fx.file;
    let key = fx.key();
    let vault = Vault::from_kdbx(fx.open().unwrap()).unwrap();
    let bytes = vault
        .save(&key, &options())
        .unwrap_or_else(|e| panic!("{name}: save: {e}"));
    vault
        .verify_saved(&bytes, &key)
        .unwrap_or_else(|e| panic!("{name}: verify: {e}"));
    let reopened = kpz_kdbx::open(&bytes, &key).unwrap_or_else(|e| panic!("{name}: reopen: {e}"));
    assert_eq!(
        (reopened.header.version.major, reopened.header.version.minor),
        (4, 1),
        "{name}: version"
    );
    let expected = vault.to_kdbx4().document;
    if let Some(d) = first_difference(
        &normalize(&expected.root),
        &normalize(&reopened.document.root),
        "",
    ) {
        panic!("{name}: saved document differs at {d}");
    }
    let back = Vault::from_kdbx(reopened).unwrap();
    same_group(&vault, vault.root(), &back, back.root(), name);
}

#[test]
fn every_fixture_saves_and_opens_the_same() {
    for fx in FIXTURES.iter().filter(|f| !f.slow) {
        check_save_open(fx);
    }
}

#[test]
fn kdbx3_save_is_refused_without_the_upgrade() {
    for fx in FIXTURES.iter().filter(|f| !f.slow && f.version.0 < 4) {
        let vault = Vault::from_kdbx(fx.open().unwrap()).unwrap();
        assert!(vault.needs_upgrade());
        assert!(
            matches!(
                vault.save(&fx.key(), &VaultSaveOptions::default()),
                Err(kpz_core::SaveError::UpgradeNotAllowed)
            ),
            "{}: saved without the upgrade allowed",
            fx.file
        );
    }
}

#[test]
fn created_and_edited_vault_saves_and_opens() {
    let now = Timestamp::from_unix(1_800_000_000).unwrap();
    let mut v = Vault::create(
        NewDatabase {
            name: "Created".to_owned(),
            cipher: Cipher::ChaCha20,
            kdf: Kdf::new_aes(100).unwrap(),
            compression: Compression::Gzip,
        },
        now,
    )
    .unwrap();
    let root = v.root().id();
    let g = v.add_group(&root, "Group", now).unwrap();
    let e = v.add_entry(&g, now).unwrap();
    v.edit_entry(
        &e,
        vec![
            EntryChange::SetField {
                name: "Title".to_owned(),
                value: FieldValue::Plain("Title text".into()),
            },
            EntryChange::SetField {
                name: "Password".to_owned(),
                value: FieldValue::Protected(SecretString::new("pw value".to_owned())),
            },
            EntryChange::SetAttachment {
                name: "file.bin".to_owned(),
                data: SecretBytes::new(vec![0, 1, 2, 3]),
                protected: true,
            },
        ],
        now,
    )
    .unwrap();
    let gone = v.add_entry(&root, now).unwrap();
    v.delete_entry(&gone, now).unwrap();

    let key = common::build_key(Some("test password"), None, "created");
    let bytes = v.save(&key, &VaultSaveOptions::default()).unwrap();
    v.verify_saved(&bytes, &key).unwrap();
    let back = Vault::open(&bytes, &key).unwrap();
    assert_eq!(back.counts(), v.counts());
    assert!(back.reveal(&e, "Password").unwrap().as_str() == "pw value");
    assert_eq!(
        back.attachment_data(&e, "file.bin").unwrap().as_bytes(),
        [0, 1, 2, 3]
    );
    assert_eq!(back.recycle_bin(), v.recycle_bin());
    same_group(&v, v.root(), &back, back.root(), "created");
}

// ------------------------------------------------------------------ derived keys (M4)

/// Save with a key derived beforehand, open the result with that key cached (no KDF), and
/// verify it against the vault.
#[test]
fn save_derived_then_verify_opened() {
    use kpz_kdbx::crypto::kdf::kdf_runs_on_this_thread;
    use kpz_kdbx::{CachedKey, CompositeKey, DerivedKey};

    let key = CompositeKey::new().with_password(b"demopass");
    let bytes = std::fs::read(
        std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("../../tests/fixtures/k40_aeskdf10_aes_pw.kdbx"),
    )
    .unwrap();
    let opened = Vault::open_with_cache(&bytes, &key, &[], None).unwrap();
    assert!(opened.kdf_ran);
    let v = opened.vault;
    v.check_savable(false).unwrap();

    let mut kdf = v.header().kdf.clone();
    kdf.renew_seed().unwrap();
    let derived = DerivedKey::derive(kdf, &key, None).unwrap();
    let runs = kdf_runs_on_this_thread();
    let saved = v.save_derived(&derived, false).unwrap();
    let fp = derived.fingerprint();
    let cached = [CachedKey {
        fingerprint: &fp,
        transformed: derived.transformed(),
    }];
    let back = Vault::open_with_cache(&saved, &key, &cached, None).unwrap();
    assert!(!back.kdf_ran);
    assert_eq!(kdf_runs_on_this_thread(), runs);
    v.verify_opened(&back.vault).unwrap();
    v.verify_saved(&saved, &key).unwrap();
    assert!(format!("{back:?}").starts_with("OpenedVault { kdf_ran: false"));
}
