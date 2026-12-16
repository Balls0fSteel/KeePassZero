//! Every fixture opens with its listed credentials and matches `MANIFEST.md`.

#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing,
    clippy::print_stdout,
    clippy::print_stderr
)]

mod common;

use common::{FIXTURES, Fixture, flatten, kdf_kind, value_text};
use kpz_kdbx::xml::Value;

fn check_fixture(fx: &Fixture) {
    let name = fx.file;
    let kdbx = fx
        .open()
        .unwrap_or_else(|e| panic!("fixture {name}: open failed with correct credentials: {e}"));

    let h = &kdbx.header;
    assert_eq!(
        (h.version.major, h.version.minor),
        fx.version,
        "fixture {name}: format version"
    );
    assert_eq!(h.cipher, fx.cipher, "fixture {name}: outer cipher");
    assert_eq!(kdf_kind(&h.kdf), fx.kdf, "fixture {name}: KDF kind");
    assert_eq!(h.compression, fx.compression, "fixture {name}: compression");
    assert_eq!(
        kdbx.inner_header.is_some(),
        fx.version.0 == 4,
        "fixture {name}: inner header exists exactly for KDBX 4"
    );
    assert_eq!(
        kdbx.document.root.name, "KeePassFile",
        "fixture {name}: root element"
    );

    let flat = flatten(&kdbx.document, name);
    assert_eq!(flat.groups.len(), fx.groups, "fixture {name}: group count");
    assert_eq!(flat.entries.len(), fx.entries, "fixture {name}: entry count");
    for (title, user) in fx.samples {
        assert!(
            flat.entries.iter().any(|e| e.title == *title && e.user == *user),
            "fixture {name}: no entry with the sample title and user name (title length {}, user length {})",
            title.len(),
            user.len()
        );
    }
}

#[test]
fn fixtures_open_and_match_manifest() {
    for fx in FIXTURES.iter().filter(|f| !f.slow) {
        check_fixture(fx);
    }
}

#[test]
#[ignore = "about a million AES-KDF rounds: slow in a debug build"]
fn fixtures_with_expensive_kdf_open_and_match_manifest() {
    for fx in FIXTURES.iter().filter(|f| f.slow) {
        check_fixture(fx);
    }
}

#[test]
fn headers_parse_without_credentials() {
    // No KDF runs here, so the slow fixtures are included.
    for fx in FIXTURES {
        let name = fx.file;
        let header = kpz_kdbx::read_header(&fx.bytes())
            .unwrap_or_else(|e| panic!("fixture {name}: read_header failed: {e}"));
        assert_eq!(
            (header.version.major, header.version.minor),
            fx.version,
            "fixture {name}: version"
        );
        assert_eq!(header.cipher, fx.cipher, "fixture {name}: cipher");
        assert_eq!(kdf_kind(&header.kdf), fx.kdf, "fixture {name}: KDF kind");
        assert_eq!(header.compression, fx.compression, "fixture {name}: compression");
        assert!(header.header_len > 12, "fixture {name}: header length");
        assert_eq!(
            header.stream_start_bytes.is_some(),
            fx.version.0 == 3,
            "fixture {name}: stream start bytes exist exactly for KDBX 3"
        );
        assert_eq!(
            header.inner_stream.is_some(),
            fx.version.0 == 3,
            "fixture {name}: the inner stream is in the outer header exactly for KDBX 3"
        );
    }
}

#[test]
fn generated_fixture_keeps_protection_unicode_and_attachments() {
    let name = "gen_k41_chacha20_argon2id_nocomp_pw_keyfile_raw32.kdbx";
    let kdbx = common::fixture(name)
        .open()
        .unwrap_or_else(|e| panic!("fixture {name}: {e}"));
    let root = common::root_group(&kdbx.document).unwrap_or_else(|| panic!("fixture {name}: no Root/Group"));
    let entry = root
        .children_named("Entry")
        .next()
        .unwrap_or_else(|| panic!("fixture {name}: no entry in the root group"));

    let string_value = |key: &str| {
        entry
            .children_named("String")
            .find(|s| s.child("Key").map(|k| value_text(&k.value)).as_deref() == Some(key))
            .and_then(|s| s.child("Value"))
            .unwrap_or_else(|| panic!("fixture {name}: no String field {key}"))
    };

    let password = string_value("Password");
    assert!(
        matches!(password.value, Value::Protected(_)),
        "fixture {name}: Password is protected"
    );
    assert_eq!(
        password.attr("Protected"),
        Some("True"),
        "fixture {name}: Protected attribute kept"
    );
    assert_eq!(
        value_text(&password.value),
        "p\u{e4}ssw\u{f6}rd-\u{20ac}",
        "fixture {name}: password text"
    );

    let recovery = string_value("Recovery code");
    assert!(
        matches!(recovery.value, Value::Protected(_)),
        "fixture {name}: custom field is protected"
    );

    let plain = string_value("Plain custom");
    assert!(
        matches!(plain.value, Value::Text(_)),
        "fixture {name}: plain custom field is text"
    );

    assert_eq!(
        value_text(&string_value("Notes").value),
        "line one\nline two\n  indented <tag> & \"quotes\"",
        "fixture {name}: notes keep newlines, indentation and XML-special characters"
    );
    assert_eq!(
        entry.children_named("Binary").count(),
        2,
        "fixture {name}: attachment references"
    );
    assert!(
        entry.child("History").is_some(),
        "fixture {name}: history element kept"
    );

    let inner = kdbx
        .inner_header
        .as_ref()
        .unwrap_or_else(|| panic!("fixture {name}: inner header"));
    assert_eq!(
        inner.binaries.len(),
        2,
        "fixture {name}: binaries in the inner header"
    );
    assert!(
        inner
            .binaries
            .iter()
            .any(|b| b.data.as_bytes() == b"hello attachment"),
        "fixture {name}: attachment payload"
    );
    assert!(
        inner.binaries.iter().any(|b| b.data.is_empty()),
        "fixture {name}: empty attachment"
    );
}

#[test]
#[ignore = "about a million AES-KDF rounds: slow in a debug build"]
fn kdbx3_attachments_are_in_meta_binaries() {
    let name = "k3_aeskdf1m_salsa20_pw_attachments.kdbx";
    let kdbx = common::fixture(name)
        .open()
        .unwrap_or_else(|e| panic!("fixture {name}: {e}"));
    let flat = common::flatten(&kdbx.document, name);
    let counts: Vec<usize> = flat.entries.iter().map(|e| e.attachments).collect();
    assert_eq!(counts, [3, 1], "fixture {name}: attachments per entry");
    assert!(
        kdbx.inner_header.is_none(),
        "fixture {name}: KDBX 3.1 has no inner header"
    );
    let binaries = kdbx
        .document
        .root
        .child("Meta")
        .and_then(|m| m.child("Binaries"))
        .unwrap_or_else(|| panic!("fixture {name}: no Meta/Binaries"));
    assert!(
        binaries.children_named("Binary").count() >= 3,
        "fixture {name}: binaries in Meta"
    );
}
