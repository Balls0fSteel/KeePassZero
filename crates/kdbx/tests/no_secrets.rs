//! No secret in `Debug` output (AGENTS.md, rule 4): not of the opened database, not of the
//! header, not of any error. The checked strings come from fixtures with distinctive
//! content (titles, user names, URLs, notes, passwords).

#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing,
    clippy::print_stdout,
    clippy::print_stderr
)]

mod common;

use common::{build_key, fixture, pseudo_random, read_file};
use kpz_kdbx::{CompositeKey, Error};

/// (fixture, strings that must never appear in Debug output)
const CASES: &[(&str, &[&str])] = &[
    (
        "gen_k41_chacha20_argon2id_nocomp_pw_keyfile_raw32.kdbx",
        &[
            "fixturepass",
            "Nested entry",
            "second-user",
            "n\u{e4}me@example.invalid", // synthetic test value; privacy-check: allow
            "p\u{e4}ssw\u{f6}rd",
            "nested-pw",
            "example.invalid",
            "line one",
            "abcd-1234",
            "visible value",
            "hello attachment",
            "Caf\u{e9}",
        ],
    ),
    (
        "k3_aeskdf6000_salsa20_pw.kdbx",
        &[
            "demopass",
            "Sample Entry",
            "User Name",
            "Michael321",
            "keepass.info",
            "nWuu5AtqsxqNhnYgLwoB",
            "K8JexrYVUD6Av1OsWguo",
            "data for custom attribute",
            "This entry has an empty title",
        ],
    ),
    (
        "k40_argon2d_aes_pw_pykeepass_history.kdbx",
        &[
            "demopass",
            "Changed entry",
            "Other entry",
            "other user",
            "second password",
            "abcd-efgh",
            "other password",
        ],
    ),
];

fn assert_clean(text: &str, forbidden: &[&str], what: &str) {
    for s in forbidden {
        assert!(
            !text.contains(s),
            "{what}: Debug output contains a secret string (length {})",
            s.len()
        );
    }
}

#[test]
fn debug_of_opened_database_header_and_key_hides_content() {
    for (name, forbidden) in CASES {
        let fx = fixture(name);
        let kdbx = fx.open().unwrap_or_else(|e| panic!("fixture {name}: {e}"));

        assert_clean(
            &format!("{kdbx:?}"),
            forbidden,
            &format!("fixture {name}: Kdbx {{:?}}"),
        );
        assert_clean(
            &format!("{kdbx:#?}"),
            forbidden,
            &format!("fixture {name}: Kdbx {{:#?}}"),
        );
        assert_clean(
            &format!("{:?}", kdbx.header),
            forbidden,
            &format!("fixture {name}: header {{:?}}"),
        );
        assert_clean(
            &format!("{:#?}", kdbx.header),
            forbidden,
            &format!("fixture {name}: header {{:#?}}"),
        );
        assert_clean(
            &format!("{:?}", kdbx.document),
            forbidden,
            &format!("fixture {name}: document {{:?}}"),
        );
        if let Some(inner) = &kdbx.inner_header {
            assert_clean(
                &format!("{inner:?}"),
                forbidden,
                &format!("fixture {name}: inner header {{:?}}"),
            );
            assert_clean(
                &format!("{inner:#?}"),
                forbidden,
                &format!("fixture {name}: inner header {{:#?}}"),
            );
        }
        let header_only =
            kpz_kdbx::read_header(&fx.bytes()).unwrap_or_else(|e| panic!("fixture {name}: {e}"));
        assert_clean(
            &format!("{header_only:#?}"),
            forbidden,
            &format!("fixture {name}: read_header {{:#?}}"),
        );

        let key = fx.key();
        assert_clean(
            &format!("{key:?}"),
            forbidden,
            &format!("fixture {name}: CompositeKey {{:?}}"),
        );
        assert_clean(
            &format!("{key:#?}"),
            forbidden,
            &format!("fixture {name}: CompositeKey {{:#?}}"),
        );
    }
}

fn assert_error_clean(e: &Error, forbidden: &[&str], what: &str) {
    assert_clean(&format!("{e:?}"), forbidden, &format!("{what}: error {{:?}}"));
    assert_clean(&format!("{e:#?}"), forbidden, &format!("{what}: error {{:#?}}"));
    assert_clean(&format!("{e}"), forbidden, &format!("{what}: error Display"));
}

#[test]
fn errors_hide_credentials_content_and_paths() {
    for (name, forbidden) in CASES {
        let fx = fixture(name);
        let bytes = fx.bytes();
        let mut forbidden: Vec<&str> = forbidden.to_vec();
        forbidden.push("definitely-not-the-password");
        forbidden.push("tests/fixtures");
        forbidden.push(name);

        // Wrong key.
        let wrong = build_key(
            Some("definitely-not-the-password"),
            fx.key_file_bytes().as_deref(),
            name,
        );
        match kpz_kdbx::open(&bytes, &wrong) {
            Err(e) => assert_error_clean(&e, &forbidden, &format!("fixture {name}: wrong key")),
            Ok(_) => panic!("fixture {name}: wrong password opened the database"),
        }

        // Damaged copies: errors from several places in the file, with the right key.
        let key = fx.key();
        let len = bytes.len();
        for (i, off) in [0usize, 5, 12, 40, 100, len / 4, len / 2, len - 40, len - 1]
            .into_iter()
            .enumerate()
        {
            let mut damaged = bytes.clone();
            damaged[off.min(len - 1)] ^= 0x10;
            if let Err(e) = kpz_kdbx::open(&damaged, &key) {
                assert_error_clean(&e, &forbidden, &format!("fixture {name}: damaged copy {i}"));
            }
            if let Err(e) = kpz_kdbx::open(&bytes[..off.min(len - 1)], &key) {
                assert_error_clean(&e, &forbidden, &format!("fixture {name}: truncated copy {i}"));
            }
        }
    }
}

#[test]
fn errors_for_foreign_files_are_clean() {
    let key = CompositeKey::new().with_password(b"fixturepass");
    let inputs: Vec<(&str, Vec<u8>)> = vec![
        ("random", pseudo_random(7, 2048)),
        ("kdb1", read_file("kdb1_pw.kdb")),
        ("bad version", read_file("bad_version.kdbx")),
        ("empty", Vec::new()),
    ];
    for (what, bytes) in inputs {
        if let Err(e) = kpz_kdbx::open(&bytes, &key) {
            assert_error_clean(
                &e,
                &["fixturepass", "tests/fixtures", "bad_version", "kdb1_pw"],
                what,
            );
        }
    }
}

#[test]
fn key_file_errors_do_not_echo_the_key_file() {
    // An empty key file is rejected; the error must not carry any bytes of it.
    match CompositeKey::new().with_key_file(b"") {
        Err(e) => assert!(
            matches!(e, Error::InvalidKeyFile),
            "an empty key file must be InvalidKeyFile"
        ),
        Ok(_) => panic!("an empty key file was accepted"),
    }
    // An XML 2.0 key file whose check hash does not match.
    let bad = b"<?xml version=\"1.0\"?><KeyFile><Meta><Version>2.0</Version></Meta><Key><Data Hash=\"00000000\">AAAAAAAA BBBBBBBB CCCCCCCC DDDDDDDD EEEEEEEE FFFFFFFF 00000000 11111111</Data></Key></KeyFile>";
    match CompositeKey::new().with_key_file(bad) {
        Err(e) => {
            assert!(
                matches!(e, Error::InvalidKeyFile),
                "a key file with a wrong check hash must be InvalidKeyFile"
            );
            assert_error_clean(&e, &["AAAAAAAA", "FFFFFFFF", "11111111"], "bad XML 2.0 key file");
        }
        Ok(_) => panic!("an XML 2.0 key file with a wrong check hash was accepted"),
    }
}
