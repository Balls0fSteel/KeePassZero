#![no_main]

use kpz_kdbx::crypto::kdf::Kdf;
use kpz_kdbx::{CompositeKey, open, read_header};
use libfuzzer_sys::fuzz_target;

// Whole-file open with a fixed password.
//
// A random input almost never passes the header hash and HMAC, so this target mostly covers
// the header and the integrity checks; the deeper parsers have their own targets. The KDF
// runs before those checks, so the target only calls `open` when the header asks for a
// cheap KDF: the fuzzer must not spend its time in a huge AES-KDF or Argon2 request
// (those limits are also what `kpz_kdbx::limits` guards against in real use).
const MAX_AES_ROUNDS: u64 = 2_000;
const MAX_ARGON2_MEMORY: u64 = 4 << 20; // 4 MiB
const MAX_ARGON2_ITERATIONS: u64 = 3;
const MAX_ARGON2_LANES: u32 = 4;

fn cheap(kdf: &Kdf) -> bool {
    match kdf {
        Kdf::Aes { rounds, .. } => *rounds <= MAX_AES_ROUNDS,
        Kdf::Argon2 {
            iterations,
            memory,
            parallelism,
            ..
        } => {
            *iterations <= MAX_ARGON2_ITERATIONS
                && *memory <= MAX_ARGON2_MEMORY
                && *parallelism <= MAX_ARGON2_LANES
        }
    }
}

fuzz_target!(|data: &[u8]| {
    let Ok(header) = read_header(data) else {
        return;
    };
    if !cheap(&header.kdf) {
        return;
    }
    let key = CompositeKey::new().with_password(b"fuzz");
    let _ = open(data, &key);
});
