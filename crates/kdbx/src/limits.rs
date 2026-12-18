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
/// Most Argon2 passes.
pub const MAX_ARGON2_ITERATIONS: u64 = 1 << 16;
/// Most Argon2 work: memory in KiB times passes. 2^32 is about ten times the heaviest
/// setting other apps offer (4 GiB with 100 passes is about 2^28.6). At the limit a
/// single-threaded run takes on the order of an hour and 4 GiB, so a hostile header cannot
/// ask for days of work, but it can ask for a lot: apps show the KDF cost and ask before
/// running an unusually expensive one, and the AutoFill extension has its own lower cap
/// (SECURITY_DESIGN.md, M4/M6).
pub const MAX_ARGON2_WORK: u64 = 1 << 32;
/// Most AES-KDF rounds: several seconds of "1 second" settings made on fast machines, and
/// about a minute of work at most.
pub const MAX_AES_KDF_ROUNDS: u64 = 1 << 32;
/// Deepest XML nesting.
pub const MAX_XML_DEPTH: usize = 256;
/// Most XML elements in one document: 100 000 entries of about 30 elements with ten history
/// copies each. Bounds memory, since a tiny compressed payload can hold millions of `<a/>`.
pub const MAX_XML_ELEMENTS: usize = 1 << 25;
/// Most inner-header records (binaries included).
pub const MAX_INNER_RECORDS: usize = 1 << 20;
/// Most bytes an open holds at once, summed over the decrypted blocks, the decompressed
/// payload, the element tree and the model (see [`crate::budget::MemoryBudget`]). Twice
/// [`MAX_PAYLOAD`]: a 10 000-entry vault with attachments is a few MiB, and the largest
/// vaults other apps handle are tens of MiB. Past this, a file is refused, not swapped.
pub const MAX_OPEN_MEMORY: usize = 2 << 30;
/// Largest key file read. The arbitrary-file form hashes the whole file (a photo is a
/// legitimate key file), so the cap is generous; it only stops a pathological input.
pub const MAX_KEY_FILE: usize = 256 << 20;
