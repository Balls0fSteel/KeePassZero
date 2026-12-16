#![no_main]

use kpz_kdbx::variant::VariantDictionary;
use libfuzzer_sys::fuzz_target;

fuzz_target!(|data: &[u8]| {
    let _ = VariantDictionary::parse(data);
});
