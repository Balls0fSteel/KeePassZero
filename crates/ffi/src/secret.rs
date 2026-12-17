//! Secrets that cross the FFI in either direction, as UniFFI custom types over the
//! wiping containers of `kpz_kdbx::secret` (D12).
//!
//! In Swift they are plain `Data` ([`SecretBytes`]) and `String` ([`SecretString`]); on the
//! Rust side the value is in a container wiped on drop from the moment UniFFI lifts it, so
//! every path out of an exported function, an early error included, wipes it. What this
//! cannot wipe: UniFFI's transfer buffer the value was read from, and the copy Swift holds.
//!
//! Used for credentials, field values and attachment bytes of edits, and the generator's
//! output.

use kpz_kdbx::secret::{SecretBytes, SecretString};

uniffi::custom_type!(SecretBytes, Vec<u8>, {
    remote,
    lower: |s| s.as_bytes().to_vec(),
    try_lift: |v| Ok(SecretBytes::new(v)),
});

uniffi::custom_type!(SecretString, String, {
    remote,
    lower: |s| s.as_str().to_owned(),
    try_lift: |v| Ok(SecretString::new(v)),
});
