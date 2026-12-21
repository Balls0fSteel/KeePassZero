#![no_main]
//! `otpauth://` URIs and base32 secrets: no panic on any text; a parsed URI writes back
//! and parses to the same settings.

use kpz_core::otp::{code, decode_base32, parse_setup_link, parse_uri, to_uri};
use kpz_core::time::Timestamp;
use libfuzzer_sys::fuzz_target;

fuzz_target!(|data: &[u8]| {
    let Ok(text) = std::str::from_utf8(data) else {
        return;
    };
    let _ = decode_base32(text);
    let _ = parse_setup_link(text);
    if let Ok(s) = parse_uri(text) {
        if let Some(now) = Timestamp::from_unix(1_700_000_000) {
            let _ = code(&s, now);
        }
        if let Ok(again) = parse_uri(to_uri(&s).as_str()) {
            assert_eq!(again.secret.as_bytes(), s.secret.as_bytes());
            assert_eq!(again.kind, s.kind);
            assert_eq!(again.encoder, s.encoder);
        } else {
            panic!("own URI does not parse");
        }
    }
});
