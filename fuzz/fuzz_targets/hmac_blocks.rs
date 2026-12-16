#![no_main]

use kpz_kdbx::blocks::read_hmac_blocks;
use libfuzzer_sys::fuzz_target;

// KDBX 4 HMAC block stream with a fixed base key: arbitrary bytes almost never carry a
// valid HMAC, so this mainly exercises the length and framing checks. To reach the
// block-data path, seed the corpus with streams MACed under this key.
const BASE_KEY: [u8; 64] = [0x42; 64];

fuzz_target!(|data: &[u8]| {
    let _ = read_hmac_blocks(data, &BASE_KEY);
});
