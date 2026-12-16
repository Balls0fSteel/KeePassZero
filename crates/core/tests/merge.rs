//! `Vault::merge` on the real fixture corpus: a copy of the same file changes nothing, and
//! two unrelated databases (KDBX 3.1 into 4.1, attachments included) unite without loss.

#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing
)]

#[path = "../../kdbx/tests/common/mod.rs"]
mod common;

use std::collections::HashSet;

use common::{FIXTURES, fixture};
use kpz_core::{Timestamp, Uuid, Vault};

fn open(file: &str) -> Vault {
    Vault::from_kdbx(fixture(file).open().unwrap()).unwrap()
}

fn now() -> Timestamp {
    Timestamp::from_unix(1_800_000_000).unwrap()
}

#[test]
fn merging_a_fixture_with_itself_changes_nothing() {
    for f in FIXTURES.iter().filter(|f| !f.slow && f.file.ends_with(".kdbx")) {
        let Ok(kdbx) = f.open() else {
            continue; // the negative fixtures do not open
        };
        let mut a = Vault::from_kdbx(kdbx).unwrap();
        let b = open(f.file);
        let before = a.to_document();
        let r = a.merge(&b, now()).unwrap();
        assert!(!r.changed(), "{}: {r:?}", f.file);
        assert!(a.to_document() == before, "{}: document changed", f.file);
    }
}

#[test]
fn unrelated_databases_unite_and_attachments_follow() {
    let mut a = open("k3_aeskdf6000_salsa20_pw.kdbx");
    let b = open("gen_k41_chacha20_argon2id_nocomp_pw_keyfile_raw32.kdbx");
    let ids = |v: &Vault| -> HashSet<Uuid> { v.entries(true).iter().map(|i| i.entry.id()).collect() };
    let expected: HashSet<Uuid> = ids(&a).union(&ids(&b)).copied().collect();
    assert!(a.inner_header().is_none(), "fixture is KDBX 3.1");

    let r = a.merge(&b, now()).unwrap();
    assert!(r.changed());
    assert!(ids(&a) == expected);
    assert!(a.inner_header().is_some(), "the pool moved to KDBX 4 form");
    for item in b.entries(true) {
        for att in &item.entry.attachments {
            let theirs = b.binary_data(att).map(|d| d.as_bytes().to_vec());
            let ours = a
                .attachment_data(&item.entry.id(), &att.name)
                .map(|d| d.as_bytes().to_vec());
            assert!(theirs.is_some() && theirs == ours, "attachment bytes differ");
        }
        let merged = a.entry(&item.entry.id()).unwrap();
        assert_eq!(merged.history().len(), item.entry.history().len());
    }

    // And once more: nothing left to do.
    let r = a.merge(&b, now()).unwrap();
    assert!(!r.changed(), "{r:?}");
}
