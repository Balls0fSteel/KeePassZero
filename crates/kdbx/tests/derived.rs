//! Derived and cached transformed keys: KDF fingerprints, opens that skip the KDF, saves
//! with a key derived beforehand, and linked cancel tokens.

#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing,
    clippy::print_stdout,
    clippy::print_stderr
)]

use std::path::PathBuf;

use kpz_kdbx::crypto::kdf::{Argon2Kind, Kdf, kdf_runs_on_this_thread};
use kpz_kdbx::secret::{SecretBytes, key32};
use kpz_kdbx::{
    CachedKey, CancelToken, CompositeKey, DerivedKey, Error, SaveOptions, open, open_with_cache, save,
    save_derived,
};

fn fixture(name: &str) -> Vec<u8> {
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../tests/fixtures")
        .join(name);
    std::fs::read(path).unwrap()
}

fn pw(p: &str) -> CompositeKey {
    CompositeKey::new().with_password(p.as_bytes())
}

/// KDBX 4.0 and 3.1 fixtures with cheap AES-KDF, password `demopass`.
const K4: &str = "k40_aeskdf10_aes_pw.kdbx";
const K3: &str = "k3_aeskdf6000_salsa20_pw.kdbx";

fn argon(f: impl FnOnce(&mut Kdf)) -> Kdf {
    let mut k = Kdf::Argon2 {
        kind: Argon2Kind::Id,
        salt: vec![1; 32],
        iterations: 2,
        memory: 64 << 10,
        parallelism: 2,
        version: 0x13,
        secret: None,
        assoc: None,
    };
    f(&mut k);
    k
}

#[test]
fn fingerprint_changes_with_every_parameter() {
    let aes = Kdf::Aes {
        seed: [7; 32],
        rounds: 100,
    };
    assert_eq!(aes.fingerprint(), aes.clone().fingerprint());
    let others = [
        Kdf::Aes {
            seed: [8; 32],
            rounds: 100,
        },
        Kdf::Aes {
            seed: [7; 32],
            rounds: 101,
        },
    ];
    for o in &others {
        assert_ne!(aes.fingerprint(), o.fingerprint());
    }

    let base = argon(|_| {});
    assert_eq!(base.fingerprint(), argon(|_| {}).fingerprint());
    let variants = [
        argon(|k| {
            if let Kdf::Argon2 { kind, .. } = k {
                *kind = Argon2Kind::D;
            }
        }),
        argon(|k| {
            if let Kdf::Argon2 { salt, .. } = k {
                salt[0] = 2;
            }
        }),
        argon(|k| {
            if let Kdf::Argon2 { iterations, .. } = k {
                *iterations = 3;
            }
        }),
        argon(|k| {
            if let Kdf::Argon2 { memory, .. } = k {
                *memory = 128 << 10;
            }
        }),
        argon(|k| {
            if let Kdf::Argon2 { parallelism, .. } = k {
                *parallelism = 1;
            }
        }),
        argon(|k| {
            if let Kdf::Argon2 { version, .. } = k {
                *version = 0x10;
            }
        }),
        argon(|k| {
            if let Kdf::Argon2 { secret, .. } = k {
                *secret = Some(SecretBytes::new(vec![1]));
            }
        }),
        argon(|k| {
            if let Kdf::Argon2 { assoc, .. } = k {
                *assoc = Some(vec![1]);
            }
        }),
    ];
    let mut seen = vec![base.fingerprint(), aes.fingerprint()];
    for v in &variants {
        let f = v.fingerprint();
        assert!(!seen.contains(&f));
        seen.push(f);
    }
    // A renewed seed always changes it.
    let mut renewed = aes.clone();
    renewed.renew_seed().unwrap();
    assert_ne!(renewed.fingerprint(), aes.fingerprint());
}

#[test]
fn a_cached_key_skips_the_kdf_in_both_versions() {
    for name in [K4, K3] {
        let bytes = fixture(name);
        let key = pw("demopass");
        let before = kdf_runs_on_this_thread();
        let first = open_with_cache(&bytes, &key, &[], None).unwrap();
        assert!(first.kdf_ran, "{name}");
        assert_eq!(kdf_runs_on_this_thread(), before + 1, "{name}");
        assert_eq!(first.key.fingerprint(), first.kdbx.header.kdf.fingerprint());

        let fp = first.key.fingerprint();
        let cached = [CachedKey {
            fingerprint: &fp,
            transformed: first.key.transformed(),
        }];
        // The composite key is not even looked at on the fast path.
        let second = open_with_cache(&bytes, &CompositeKey::new(), &cached, None).unwrap();
        assert!(!second.kdf_ran, "{name}");
        assert_eq!(kdf_runs_on_this_thread(), before + 1, "{name}");
        assert_eq!(second.kdbx.document, first.kdbx.document, "{name}");

        // A wrong transformed key under the right fingerprint: WrongKey, no second try.
        let wrong = key32(&[9; 32]).unwrap();
        let bad = [CachedKey {
            fingerprint: &fp,
            transformed: &wrong,
        }];
        assert_eq!(
            open_with_cache(&bytes, &key, &bad, None).unwrap_err(),
            Error::WrongKey,
            "{name}"
        );
        assert_eq!(kdf_runs_on_this_thread(), before + 1, "{name}");

        // Another fingerprint: the KDF runs on the composite key.
        let other = [0u8; 32];
        let stale = [CachedKey {
            fingerprint: &other,
            transformed: &wrong,
        }];
        let third = open_with_cache(&bytes, &key, &stale, None).unwrap();
        assert!(third.kdf_ran, "{name}");
        assert_eq!(
            open_with_cache(&bytes, &pw("nope"), &stale, None).unwrap_err(),
            Error::WrongKey
        );
    }
}

#[test]
fn save_with_a_derived_key_runs_no_kdf_and_opens_with_the_password() {
    let kdbx = open(&fixture(K4), &pw("demopass")).unwrap();
    let mut kdf = kdbx.header.kdf.clone();
    kdf.renew_seed().unwrap();
    let derived = DerivedKey::derive(kdf, &pw("demopass"), None).unwrap();
    let before = kdf_runs_on_this_thread();
    let saved = save_derived(&kdbx, &derived).unwrap();
    assert_eq!(kdf_runs_on_this_thread(), before);

    let fp = derived.fingerprint();
    let cached = [CachedKey {
        fingerprint: &fp,
        transformed: derived.transformed(),
    }];
    let fast = open_with_cache(&saved, &CompositeKey::new(), &cached, None).unwrap();
    assert!(!fast.kdf_ran);
    assert_eq!(fast.kdbx.header.kdf.fingerprint(), fp);
    let slow = open(&saved, &pw("demopass")).unwrap();
    assert_eq!(slow.document, fast.kdbx.document);

    // A plain save renews the seed: the old cached key no longer fits.
    let renewed = save(&kdbx, &pw("demopass"), &SaveOptions::default()).unwrap();
    let again = open_with_cache(&renewed, &pw("demopass"), &cached, None).unwrap();
    assert!(again.kdf_ran);

    // Never with an empty key.
    let empty = DerivedKey::derive(kdbx.header.kdf.clone(), &CompositeKey::new(), None).unwrap();
    assert_eq!(save_derived(&kdbx, &empty).unwrap_err(), Error::NoCredentials);
    assert_eq!(format!("{derived:?}"), "DerivedKey { .. }");
}

#[test]
fn linked_tokens() {
    let own = CancelToken::new();
    let other = CancelToken::new();
    let both = own.or(&other);
    assert!(!both.is_cancelled());
    other.cancel();
    assert!(both.is_cancelled() && !own.is_cancelled());
    let own2 = CancelToken::new();
    let both2 = own2.or(&CancelToken::new());
    both2.cancel();
    assert!(
        own2.is_cancelled(),
        "cancelling a linked token cancels the flag it shares"
    );
    assert_eq!(
        open_with_cache(&fixture(K4), &pw("demopass"), &[], Some(&both)).unwrap_err(),
        Error::Cancelled
    );
}
