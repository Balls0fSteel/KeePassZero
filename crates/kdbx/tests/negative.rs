//! Wrong keys, damaged files, foreign files: typed errors, never a panic.

#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing,
    clippy::print_stdout,
    clippy::print_stderr
)]

mod common;

use std::panic::{AssertUnwindSafe, catch_unwind};

use common::{FIXTURES, Fixture, build_key, fixture, pseudo_random, read_file};
use kpz_kdbx::{CompositeKey, Error, Unsupported};

/// The errors a damaged or foreign file may give.
fn is_allowed_error(e: &Error) -> bool {
    matches!(
        e,
        Error::Damaged(_)
            | Error::WrongKey
            | Error::NotKdbx
            | Error::Unsupported(_)
            | Error::LimitExceeded(_)
    )
}

/// Open without letting a panic escape; a panic is a test failure naming the case.
fn open_no_panic(bytes: &[u8], key: &CompositeKey, case: &str) -> kpz_kdbx::Result<kpz_kdbx::Kdbx> {
    match catch_unwind(AssertUnwindSafe(|| kpz_kdbx::open(bytes, key))) {
        Ok(r) => r,
        Err(_) => panic!("{case}: open panicked"),
    }
}

fn read_header_no_panic(bytes: &[u8], case: &str) -> kpz_kdbx::Result<kpz_kdbx::header::OuterHeader> {
    match catch_unwind(AssertUnwindSafe(|| kpz_kdbx::read_header(bytes))) {
        Ok(r) => r,
        Err(_) => panic!("{case}: read_header panicked"),
    }
}

#[test]
fn wrong_password_gives_wrong_key_for_every_format() {
    for fx in FIXTURES.iter().filter(|f| !f.slow) {
        let name = fx.file;
        let bytes = fx.bytes();
        // Wrong password, right key file (if any).
        let wrong = build_key(
            Some("definitely-not-the-password"),
            fx.key_file_bytes().as_deref(),
            name,
        );
        match open_no_panic(&bytes, &wrong, name) {
            Err(Error::WrongKey) => {}
            Err(e) => panic!("fixture {name}: wrong password gave {e:?}, expected WrongKey"),
            Ok(_) => panic!("fixture {name}: wrong password opened the database"),
        }
        // Right password, wrong key file (if the fixture has one).
        if fx.key_file.is_some() {
            let other = [0x5au8; 32];
            let wrong = build_key(fx.password, Some(&other), name);
            match open_no_panic(&bytes, &wrong, name) {
                Err(Error::WrongKey) => {}
                Err(e) => panic!("fixture {name}: wrong key file gave {e:?}, expected WrongKey"),
                Ok(_) => panic!("fixture {name}: wrong key file opened the database"),
            }
        }
        // Key file missing.
        if fx.key_file.is_some() {
            let wrong = build_key(fx.password, None, name);
            if fx.password.is_some() {
                match open_no_panic(&bytes, &wrong, name) {
                    Err(Error::WrongKey) => {}
                    Err(e) => panic!("fixture {name}: missing key file gave {e:?}, expected WrongKey"),
                    Ok(_) => panic!("fixture {name}: opened without its key file"),
                }
            }
        }
    }
}

#[test]
fn empty_credentials_give_wrong_key() {
    for name in ["k40_aeskdf10_aes_pw.kdbx", "k3_aeskdf6000_salsa20_pw.kdbx"] {
        let bytes = read_file(name);
        let key = CompositeKey::new().with_password(b"");
        match open_no_panic(&bytes, &key, name) {
            Err(Error::WrongKey) => {}
            Err(e) => panic!("fixture {name}: empty password gave {e:?}, expected WrongKey"),
            Ok(_) => panic!("fixture {name}: empty password opened the database"),
        }
    }
}

/// Byte offsets to damage: every offset of a small file, or a deterministic spread.
fn offsets(len: usize, limit: usize) -> Vec<usize> {
    if len <= limit {
        return (0..len).collect();
    }
    let mut v: Vec<usize> = (0..128.min(len)).collect();
    let stride = (len / (limit - v.len())).max(1);
    let mut o = 128;
    while o < len {
        v.push(o);
        o += stride;
    }
    v.push(len - 1);
    v
}

/// A KDF that costs at most a few milliseconds, so thousands of damaged opens stay fast.
fn cheap_kdf(kdf: &kpz_kdbx::crypto::kdf::Kdf) -> bool {
    use kpz_kdbx::crypto::kdf::Kdf;
    match kdf {
        Kdf::Aes { rounds, .. } => *rounds <= 10_000,
        Kdf::Argon2 {
            memory,
            iterations,
            parallelism,
            ..
        } => *memory <= 4 << 20 && *iterations <= 4 && *parallelism <= 4,
    }
}

fn check_truncation_and_flips(fx: &Fixture) {
    let name = fx.file;
    let original = fx.bytes();
    let key = fx.key();
    let baseline = kpz_kdbx::open(&original, &key)
        .unwrap_or_else(|e| panic!("fixture {name}: unmodified file does not open: {e}"));

    // Truncation at every offset below the full length.
    for cut in offsets(original.len(), 3000) {
        let case = format!("fixture {name}: truncated to {cut} of {} bytes", original.len());
        match open_no_panic(&original[..cut], &key, &case) {
            Err(e) => assert!(is_allowed_error(&e), "{case}: unexpected error {e:?}"),
            Ok(_) => panic!("{case}: a truncated file opened"),
        }
        // The header parser alone must not panic either (its result is not constrained).
        let _ = read_header_no_panic(&original[..cut], &case);
    }

    // One bit flipped per byte offset (all 8 bits in the first 128 bytes).
    for off in offsets(original.len(), 3000) {
        let bits: Vec<u8> = if off < 128 {
            (0..8).collect()
        } else {
            vec![((off * 5 + off / 8) % 8) as u8]
        };
        for bit in bits {
            let mut damaged = original.clone();
            damaged[off] ^= 1 << bit;
            let case = format!("fixture {name}: bit {bit} of byte {off} flipped");
            // KDBX 3.1 has no header check before the KDF: a flip in the rounds field can ask
            // for billions of rounds, which is slow rather than wrong (a real file may ask for
            // that too). Such cases only check that the header parser does not panic.
            if let Ok(Ok(h)) = std::panic::catch_unwind(|| kpz_kdbx::read_header(&damaged))
                && !cheap_kdf(&h.kdf)
            {
                continue;
            }
            match open_no_panic(&damaged, &key, &case) {
                Err(e) => assert!(is_allowed_error(&e), "{case}: unexpected error {e:?}"),
                Ok(opened) => {
                    // Acceptable only if the flip changed nothing that matters.
                    assert!(
                        opened.document == baseline.document,
                        "{case}: the damaged file opened with a different document"
                    );
                }
            }
        }
    }
}

#[test]
fn damaged_kdbx4_never_panics_and_never_opens() {
    // Fast KDF (10 AES-KDF rounds), so thousands of attempts stay cheap.
    check_truncation_and_flips(fixture("k40_aeskdf10_aes_pw.kdbx"));
}

#[test]
fn damaged_kdbx4_without_compression_never_panics() {
    check_truncation_and_flips(fixture("gen_k41_aes_aeskdf100_nocomp_pw_empty.kdbx"));
}

#[test]
fn damaged_kdbx31_never_panics_and_never_opens() {
    // 100 AES-KDF rounds, key file only.
    check_truncation_and_flips(fixture("k3_aeskdf100_keyfile_arbitrary.kdbx"));
}

#[test]
fn kdb_1x_signature_is_unsupported() {
    let name = "kdb1_pw.kdb";
    let bytes = read_file(name);
    let key = CompositeKey::new().with_password(b"foobar");
    match open_no_panic(&bytes, &key, name) {
        Err(Error::Unsupported(Unsupported::Kdb)) => {}
        other => panic!(
            "{name}: open gave {:?}, expected Unsupported(Kdb)",
            other.map(|_| "Ok")
        ),
    }
    match read_header_no_panic(&bytes, name) {
        Err(Error::Unsupported(Unsupported::Kdb)) => {}
        other => panic!(
            "{name}: read_header gave {:?}, expected Unsupported(Kdb)",
            other.map(|_| "Ok")
        ),
    }
}

#[test]
fn unknown_major_version_is_unsupported() {
    let name = "bad_version.kdbx";
    let bytes = read_file(name);
    let key = CompositeKey::new().with_password(b"");
    match open_no_panic(&bytes, &key, name) {
        Err(Error::Unsupported(Unsupported::Version { major: 42, minor: 0 })) => {}
        other => panic!(
            "{name}: open gave {:?}, expected Unsupported(Version 42.0)",
            other.map(|_| "Ok")
        ),
    }
}

#[test]
fn random_bytes_are_not_kdbx() {
    let key = CompositeKey::new().with_password(b"x");
    let file = read_file("bad_random_data.kdbx");
    match open_no_panic(&file, &key, "bad_random_data.kdbx") {
        Err(Error::NotKdbx) => {}
        other => panic!(
            "bad_random_data.kdbx: gave {:?}, expected NotKdbx",
            other.map(|_| "Ok")
        ),
    }
    for (seed, len) in [(1u64, 12usize), (2, 64), (3, 1000), (4, 4096), (5, 100_000)] {
        let bytes = pseudo_random(seed, len);
        let case = format!("pseudo-random buffer seed {seed}, {len} bytes");
        match open_no_panic(&bytes, &key, &case) {
            Err(Error::NotKdbx) => {}
            other => panic!("{case}: open gave {:?}, expected NotKdbx", other.map(|_| "Ok")),
        }
        match read_header_no_panic(&bytes, &case) {
            Err(Error::NotKdbx) => {}
            other => panic!(
                "{case}: read_header gave {:?}, expected NotKdbx",
                other.map(|_| "Ok")
            ),
        }
    }
    // Text and tiny inputs: an error, never a panic. Too short to carry a signature.
    for bytes in [
        &b""[..],
        &b"\x03"[..],
        &b"<?xml version=\"1.0\"?><KeePassFile/>"[..],
        &[0u8; 11][..],
        &[0xffu8; 4096][..],
    ] {
        let case = format!("small or text input of {} bytes", bytes.len());
        match open_no_panic(bytes, &key, &case) {
            Err(Error::NotKdbx | Error::Damaged(_)) => {}
            other => panic!(
                "{case}: open gave {:?}, expected NotKdbx or Damaged",
                other.map(|_| "Ok")
            ),
        }
    }
}

#[test]
fn altered_first_signature_byte_is_not_kdbx() {
    let name = "k40_aeskdf10_aes_pw.kdbx";
    let mut bytes = read_file(name);
    bytes[0] ^= 0xff;
    let key = CompositeKey::new().with_password(b"demopass");
    match open_no_panic(&bytes, &key, name) {
        Err(Error::NotKdbx) => {}
        other => panic!(
            "{name} with a broken signature: gave {:?}, expected NotKdbx",
            other.map(|_| "Ok")
        ),
    }
}

#[test]
fn trailing_garbage_does_not_panic() {
    // Whatever the reader decides (ignore or reject), it must not panic.
    for name in ["k40_aeskdf10_aes_pw.kdbx", "k3_aeskdf100_keyfile_arbitrary.kdbx"] {
        let fx = fixture(name);
        let mut bytes = fx.bytes();
        bytes.extend_from_slice(&pseudo_random(9, 257));
        let case = format!("fixture {name}: with trailing garbage");
        if let Err(e) = open_no_panic(&bytes, &fx.key(), &case) {
            assert!(is_allowed_error(&e), "{case}: unexpected error {e:?}");
        }
    }
}

/// Rebuild a KDBX 3.1 file with one header record replaced (2-byte lengths). The payload is
/// left as it is; the checks under test fire before it is used.
fn patch_v3_record(bytes: &[u8], id: u8, value: &[u8]) -> Vec<u8> {
    let mut out = bytes[..12].to_vec();
    let mut pos = 12;
    loop {
        let rid = bytes[pos];
        let len = u16::from_le_bytes([bytes[pos + 1], bytes[pos + 2]]) as usize;
        let data = &bytes[pos + 3..pos + 3 + len];
        let data = if rid == id { value } else { data };
        out.push(rid);
        out.extend_from_slice(&(data.len() as u16).to_le_bytes());
        out.extend_from_slice(data);
        pos += 3 + len;
        if rid == 0 {
            break;
        }
    }
    out.extend_from_slice(&bytes[pos..]);
    out
}

#[test]
fn kdbx31_header_values_are_checked_before_the_kdf() {
    let fx = fixture("k3_aeskdf100_keyfile_arbitrary.kdbx");
    let bytes = fx.bytes();
    let key = fx.key();
    // Sanity: replacing a record with its own value changes nothing.
    assert!(kpz_kdbx::open(&patch_v3_record(&bytes, 6, &100u64.to_le_bytes()), &key).is_ok());

    let cases: [(u8, Vec<u8>, Error); 5] = [
        (
            6,
            u64::MAX.to_le_bytes().to_vec(),
            Error::LimitExceeded("AES-KDF rounds"),
        ),
        (
            6,
            0u64.to_le_bytes().to_vec(),
            Error::Unsupported(Unsupported::KdfParameter("R")),
        ),
        (7, vec![0; 12], Error::damaged("header: iv size")),
        (9, vec![], Error::damaged("header: stream start bytes size")),
        (9, vec![0; 64], Error::damaged("header: stream start bytes size")),
    ];
    for (id, value, want) in cases {
        let patched = patch_v3_record(&bytes, id, &value);
        let start = std::time::Instant::now();
        assert_eq!(kpz_kdbx::open(&patched, &key).unwrap_err(), want, "record {id}");
        assert!(start.elapsed().as_secs() < 5, "record {id}: took too long");
    }
}

#[test]
fn kdbx31_short_payload_is_damage_not_a_wrong_key() {
    let fx = fixture("k3_aeskdf100_keyfile_arbitrary.kdbx");
    let bytes = fx.bytes();
    let header = kpz_kdbx::read_header(&bytes).unwrap();
    // Just the start-bytes block: whole CBC blocks, but no room for anything after it.
    let cut = &bytes[..header.header_len + 32];
    assert_eq!(
        kpz_kdbx::open(cut, &fx.key()).unwrap_err(),
        Error::damaged("payload: truncated")
    );
}
