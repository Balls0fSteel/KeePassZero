#![no_main]

use kpz_kdbx::header::OuterHeader;
use libfuzzer_sys::fuzz_target;

// The outer header parser must return Ok or a typed error for any bytes, without panic,
// hang or an allocation driven by an unchecked length.
fuzz_target!(|data: &[u8]| {
    let _ = OuterHeader::parse(data);
});
