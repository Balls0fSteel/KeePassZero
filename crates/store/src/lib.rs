//! Safe file I/O (D11, SECURITY_DESIGN.md "Saving") for the CLI and later non-Apple
//! frontends. Apple apps use the platform layer instead (D6).
//!
//! Knows nothing about KDBX: the caller passes the bytes to write and a `verify` closure
//! that proves the written bytes decrypt and parse.
//!
//! Errors never contain a path or file content (AGENTS.md, rule 4): they name the step
//! that failed and the `io::ErrorKind`.

#![forbid(unsafe_code)]

use std::path::{Path, PathBuf};
use std::time::SystemTime;

/// What a file looked like when it was read: enough to notice a change by another app.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FileIdentity {
    pub len: u64,
    pub modified: Option<SystemTime>,
    pub sha256: [u8; 32],
}

/// A file's bytes and identity, read together.
pub struct Loaded {
    pub bytes: Vec<u8>,
    pub identity: FileIdentity,
}

/// Rolling backups of the file being replaced.
#[derive(Debug, Clone)]
pub struct Backups {
    /// Folder for the backups (created when missing).
    pub dir: PathBuf,
    /// How many to keep; 0 keeps none.
    pub keep: usize,
}

/// A step of [`save`], named in errors and used for fault injection in tests.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[non_exhaustive]
pub enum Step {
    CheckUnchanged,
    CreateTemp,
    WriteTemp,
    SyncTemp,
    ReadBack,
    Verify,
    Backup,
    Replace,
    SyncDir,
}

#[derive(Debug)]
#[non_exhaustive]
pub enum StoreError {
    /// An I/O operation failed at this step. No path, no content.
    Io { step: Step, kind: std::io::ErrorKind },
    /// The file changed since it was read: merge the newer file first (D11).
    Changed,
    /// The written bytes did not pass `verify`; the original is untouched.
    Verify,
}

impl std::fmt::Display for StoreError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let _ = f;
        unimplemented!("M2 store")
    }
}

impl std::error::Error for StoreError {}

pub type Result<T> = std::result::Result<T, StoreError>;

/// Read a file and its identity.
pub fn load(path: &Path) -> Result<Loaded> {
    let _ = path;
    unimplemented!("M2 store")
}

/// The identity of the file as it is now.
pub fn identity(path: &Path) -> Result<FileIdentity> {
    let _ = path;
    unimplemented!("M2 store")
}

/// Write `bytes` to `path` safely.
///
/// 1. When `expected` is given, the file must still have that identity (else `Changed`).
/// 2. Write a temporary file in the same folder, flush and sync it.
/// 3. Read it back from disk and pass those bytes to `verify` (else `Verify`).
/// 4. Copy the current file into the backups and drop the oldest beyond `keep`.
/// 5. Replace `path` atomically with the temporary file and sync the folder.
///
/// On any failure the original file is untouched and the temporary file is removed.
/// Returns the identity of the new file. `path` need not exist (a new database).
pub fn save(
    path: &Path,
    bytes: &[u8],
    expected: Option<&FileIdentity>,
    backups: Option<&Backups>,
    verify: impl FnOnce(&[u8]) -> bool,
) -> Result<FileIdentity> {
    let _ = (path, bytes, expected, backups, verify);
    unimplemented!("M2 store")
}
