#![no_main]

use kpz_kdbx::crypto::inner_stream::{InnerStream, InnerStreamKind};
use kpz_kdbx::xml;
use libfuzzer_sys::fuzz_target;

// The XML writer (M2) against the reader: whatever the reader accepts, the writer must
// write without panicking, its output must read back, and a second write of that must
// give the same bytes (the first write may drop what XML forbids; after that, nothing
// changes). Protected values go through a ChaCha20 stream with a fixed key.
fn stream() -> InnerStream {
    match InnerStream::new(InnerStreamKind::ChaCha20, &[0x24; 64]) {
        Ok(s) => s,
        Err(_) => unreachable!("a 64-byte key is valid"),
    }
}

fuzz_target!(|data: &[u8]| {
    let Ok(doc) = xml::parse(data, &mut stream()) else {
        return;
    };
    let Ok(first) = xml::write(&doc, &mut stream()) else {
        return; // refused (a limit or an invalid name): fine, as long as it does not panic
    };
    let again = match xml::parse(&first, &mut stream()) {
        Ok(d) => d,
        Err(_) => panic!("the writer's output does not read back"),
    };
    let second = match xml::write(&again, &mut stream()) {
        Ok(b) => b,
        Err(_) => panic!("the writer refused its own output"),
    };
    assert!(*first == *second, "a second write changed the document");
});
