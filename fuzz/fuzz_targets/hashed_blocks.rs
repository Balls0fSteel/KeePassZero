#![no_main]

use kpz_kdbx::blocks::read_hashed_blocks;
use libfuzzer_sys::fuzz_target;

// KDBX 3.1 hashed block stream (decrypted payload).
fuzz_target!(|data: &[u8]| {
    let _ = read_hashed_blocks(data);
});
