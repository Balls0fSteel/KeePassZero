#![no_main]

use kpz_kdbx::crypto::inner_stream::{InnerStream, InnerStreamKind};
use kpz_kdbx::xml;
use libfuzzer_sys::fuzz_target;

// The first input byte picks the inner stream: protected values are decrypted with it in
// document order. A fixed key keeps the run deterministic.
fuzz_target!(|data: &[u8]| {
    let Some((&selector, xml_bytes)) = data.split_first() else {
        return;
    };
    let (kind, key): (InnerStreamKind, &[u8]) = match selector % 3 {
        0 => (InnerStreamKind::None, &[]),
        1 => (InnerStreamKind::ChaCha20, &[0x24; 64]),
        _ => (InnerStreamKind::Salsa20, &[0x24; 32]),
    };
    if let Ok(mut stream) = InnerStream::new(kind, key) {
        let _ = xml::parse(xml_bytes, &mut stream);
    }
});
