//! `kdf_cost`: the KDF a file asks for, read from the outer header without a key, and
//! whether it is unusual (a hostile file asking for an hour or 4 GiB).

#![allow(clippy::unwrap_used, clippy::expect_used, clippy::indexing_slicing)]

use std::path::PathBuf;

use kpz_ffi::{
    KdfFamily, UNUSUAL_AES_ROUNDS, UNUSUAL_ARGON2_MEMORY, UNUSUAL_ARGON2_WORK, VaultError, kdf_cost,
};

fn fixture(name: &str) -> Vec<u8> {
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../tests/fixtures")
        .join(name);
    std::fs::read(path).expect("fixture")
}

/// Overwrites the u64 value of variant-dictionary item `name` (KDBX 4 KDF parameters).
fn patch_u64(bytes: &mut [u8], name: &[u8], value: u64) {
    let mut key = vec![0x05u8];
    key.extend_from_slice(&(name.len() as u32).to_le_bytes());
    key.extend_from_slice(name);
    key.extend_from_slice(&8u32.to_le_bytes());
    let at = bytes
        .windows(key.len())
        .position(|w| w == key.as_slice())
        .expect("item")
        + key.len();
    bytes[at..at + 8].copy_from_slice(&value.to_le_bytes());
}

#[test]
fn ordinary_aes_kdf_is_usual() {
    let cost = kdf_cost(fixture("k40_aeskdf10_aes_pw.kdbx")).unwrap();
    assert_eq!(cost.family, KdfFamily::AesKdf);
    assert_eq!(cost.memory_bytes, 0);
    assert!(cost.rounds > 0);
    assert!(!cost.unusual);
}

#[test]
fn kdbx3_aes_kdf_is_read() {
    let cost = kdf_cost(fixture("k3_aeskdf6000_salsa20_pw.kdbx")).unwrap();
    assert_eq!(cost.family, KdfFamily::AesKdf);
    assert_eq!(cost.rounds, 6000);
    assert!(!cost.unusual);
}

#[test]
fn ordinary_argon2_is_usual() {
    let cost = kdf_cost(fixture("gen_k41_chacha20_argon2id_pw_otp_refs.kdbx")).unwrap();
    assert_eq!(cost.family, KdfFamily::Argon2id);
    assert!(cost.memory_bytes > 0 && cost.lanes > 0 && cost.rounds > 0);
    assert!(!cost.unusual);
}

#[test]
fn hostile_costs_are_unusual() {
    let mut aes = fixture("k40_aeskdf10_aes_pw.kdbx");
    patch_u64(&mut aes, b"R", UNUSUAL_AES_ROUNDS + 1);
    let cost = kdf_cost(aes).unwrap();
    assert_eq!(cost.rounds, UNUSUAL_AES_ROUNDS + 1);
    assert!(cost.unusual);

    let mut memory = fixture("gen_k41_chacha20_argon2id_pw_otp_refs.kdbx");
    patch_u64(&mut memory, b"M", UNUSUAL_ARGON2_MEMORY * 2);
    assert!(kdf_cost(memory).unwrap().unusual);

    // Ordinary memory, many passes: memory times passes above UNUSUAL_ARGON2_WORK.
    let mut work = fixture("gen_k41_chacha20_argon2id_pw_otp_refs.kdbx");
    patch_u64(&mut work, b"M", 64 << 20);
    patch_u64(&mut work, b"I", (UNUSUAL_ARGON2_WORK >> 26) + 1);
    let cost = kdf_cost(work).unwrap();
    assert!(cost.memory_bytes <= UNUSUAL_ARGON2_MEMORY);
    assert!(cost.unusual);
}

#[test]
fn not_kdbx_is_an_error() {
    assert!(matches!(
        kdf_cost(b"not a database".to_vec()),
        Err(VaultError::NotKdbx)
    ));
    assert!(kdf_cost(Vec::new()).is_err());
}
