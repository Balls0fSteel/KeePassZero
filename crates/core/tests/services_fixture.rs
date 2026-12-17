//! M3 services on a real file: one-time codes in every convention and field references,
//! in `gen_k41_chacha20_argon2id_pw_otp_refs.kdbx` (see `tests/fixtures/MANIFEST.md`).
//! keepassxc-cli 2.8.0 gives the same codes for this file (`crates/cli/tests/interop.rs`).

#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use kpz_core::otp::Encoder;
use kpz_core::{Timestamp, Vault};
use kpz_kdbx::CompositeKey;

fn open() -> Vault {
    let path = concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../tests/fixtures/gen_k41_chacha20_argon2id_pw_otp_refs.kdbx"
    );
    let bytes = std::fs::read(path).unwrap();
    Vault::open(&bytes, &CompositeKey::new().with_password(b"fixturepass")).unwrap()
}

fn id(v: &Vault, title: &str) -> kpz_core::Uuid {
    v.entries(false)
        .into_iter()
        .find(|i| i.entry.plain("Title") == Some(title))
        .map(|i| i.entry.id())
        .expect("entry")
}

fn code(v: &Vault, title: &str, unix: i64) -> String {
    let now = Timestamp::from_unix(unix).unwrap();
    v.otp(&id(v, title), now)
        .unwrap()
        .expect("has a code")
        .code
        .as_str()
        .to_owned()
}

#[test]
fn every_convention_gives_the_rfc_code() {
    let v = open();
    // RFC 6238 Appendix B, T = 59 and T = 1111111109.
    assert_eq!(code(&v, "RFC 6238 SHA-1", 59), "94287082");
    assert_eq!(code(&v, "RFC 6238 SHA-1", 1_111_111_109), "07081804");
    assert_eq!(code(&v, "KeePass TimeOtp", 59), "94287082");
    assert_eq!(code(&v, "RFC 6238 SHA-256", 59), "46119246");
    assert_eq!(code(&v, "Legacy seed", 59), "287082");
    let otp = v
        .otp(&id(&v, "RFC 6238 SHA-1"), Timestamp::from_unix(59).unwrap())
        .unwrap()
        .unwrap();
    assert_eq!((otp.period, otp.remaining), (30, 1));
}

#[test]
fn steam_without_digits_has_five_characters() {
    // KeePassXC 2.8.0 shows six characters for this URI (no `digits` parameter); we use
    // Steam's own length. See docs/KDBX.md.
    let v = open();
    let s = v.otp_settings(&id(&v, "Steam")).unwrap().unwrap();
    assert_eq!(s.encoder, Encoder::Steam);
    let c = code(&v, "Steam", 59);
    assert_eq!(c.chars().count(), 5);
    assert!(c.chars().all(|ch| "23456789BCDFGHJKMNPQRTVWXY".contains(ch)));
}

#[test]
fn references_resolve_to_the_other_entry() {
    let v = open();
    let r = id(&v, "Reference");
    assert_eq!(v.resolve(&r, "UserName").unwrap().as_str(), "alice@example.com");
    assert_eq!(v.resolve(&r, "Password").unwrap().as_str(), "sentinel-pw-7Q2x");
    // Stored unresolved.
    assert_eq!(
        v.entry(&r).unwrap().plain("UserName"),
        Some("{REF:U@T:RFC 6238 SHA-1}")
    );
}

#[test]
fn search_and_url_matching_on_the_file() {
    let v = open();
    // Values are searched as stored: the reference entry's `{REF:U@T:RFC 6238 SHA-1}`
    // matches too.
    let hits = v.search("rfc -sha-256", &Default::default());
    assert_eq!(hits, vec![id(&v, "Reference"), id(&v, "RFC 6238 SHA-1")]);
    let hits = v.search("title:rfc -sha-256", &Default::default());
    assert_eq!(hits, vec![id(&v, "RFC 6238 SHA-1")]);
    let m = v.match_url("https://login.example.com/x", &Default::default());
    assert_eq!(m.first().map(|m| m.entry), Some(id(&v, "RFC 6238 SHA-1")));
    // The reference entry's URL is on the same registrable domain.
    assert!(m.iter().any(|m| m.entry == id(&v, "Reference")));
}
