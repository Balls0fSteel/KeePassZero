#![no_main]

use kpz_kdbx::inner_header::InnerHeader;
use libfuzzer_sys::fuzz_target;

fuzz_target!(|data: &[u8]| {
    if let Ok((_, used)) = InnerHeader::parse(data) {
        // The reported length must stay inside the input.
        assert!(used <= data.len());
    }
});
