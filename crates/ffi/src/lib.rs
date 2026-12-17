//! `kpz-ffi`: the UniFFI surface over `kpz-core` (D7). Synchronous calls, snapshots without
//! secret values, secrets only through explicit `reveal`. Shell from the M3 skeleton; the
//! FFI worker fills it in.

uniffi::setup_scaffolding!();
