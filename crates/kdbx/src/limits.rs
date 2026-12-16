//! Upper bounds checked before any allocation sized by the file (SECURITY_DESIGN.md).
//! Every length in a KDBX file is attacker-controlled.

/// Largest single outer-header or inner-header record we accept.
pub const MAX_HEADER_FIELD: usize = 1 << 20; // 1 MiB
/// Largest whole outer header.
pub const MAX_HEADER: usize = 16 << 20;
/// Largest single HMAC or hashed block.
pub const MAX_BLOCK: usize = 256 << 20;
/// Largest payload after decryption and decompression (XML plus inner header).
pub const MAX_PAYLOAD: usize = 1 << 30;
/// Largest Argon2 memory we will allocate, in bytes.
pub const MAX_ARGON2_MEMORY: u64 = 4 << 30;
/// Largest Argon2 parallelism (lanes).
pub const MAX_ARGON2_LANES: u32 = 256;
/// Deepest XML nesting.
pub const MAX_XML_DEPTH: usize = 256;
