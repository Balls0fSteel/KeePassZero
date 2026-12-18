//! Safe file I/O (D11, SECURITY_DESIGN.md "Saving") for the CLI and later non-Apple
//! frontends. Apple apps use the platform layer instead (D6).
//!
//! Knows nothing about KDBX: the caller passes the bytes to write and a `verify` closure
//! that proves the written bytes decrypt and parse.
//!
//! Errors never contain a path or file content (AGENTS.md, rule 4): they name the step
//! that failed and the `io::ErrorKind`.

#![forbid(unsafe_code)]

use sha2::{Digest, Sha256};
use std::fs::{self, File, OpenOptions};
use std::io::{self, Read, Seek, SeekFrom, Write};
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
#[derive(Clone)]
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
    /// Reading a file for `load` or `identity`.
    Load,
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
    /// [`save_new`] found a file at the path; it is untouched.
    Exists,
}

impl std::fmt::Display for StoreError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Io { step, kind } => write!(f, "{step:?} failed ({kind:?})"),
            Self::Changed => f.write_str("file changed since load"),
            Self::Verify => f.write_str("verification failed"),
            Self::Exists => f.write_str("the file exists"),
        }
    }
}

impl std::fmt::Debug for Backups {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Backups")
            .field("keep", &self.keep)
            .finish_non_exhaustive()
    }
}

impl std::error::Error for StoreError {}

pub type Result<T> = std::result::Result<T, StoreError>;

impl Step {
    fn check<T>(self, result: io::Result<T>) -> Result<T> {
        result.map_err(|e| StoreError::Io {
            step: self,
            kind: e.kind(),
        })
    }
}

fn read_file(path: &Path) -> io::Result<Loaded> {
    read_handle(&mut File::open(path)?, u64::MAX)
}

/// Read an open file from its start (the temporary file is read back through the handle
/// that wrote it, so nobody can swap the file in between).
fn read_handle(file: &mut File, limit: u64) -> io::Result<Loaded> {
    let meta = file.metadata()?;
    if !meta.is_file() || meta.len() > limit {
        return Err(io::ErrorKind::InvalidData.into());
    }
    file.seek(SeekFrom::Start(0))?;
    let mut bytes = Vec::new();
    file.take(meta.len().saturating_add(1)).read_to_end(&mut bytes)?;
    if bytes.len() as u64 != meta.len() {
        return Err(io::ErrorKind::InvalidData.into());
    }
    let identity = FileIdentity {
        len: bytes.len() as u64,
        modified: file.metadata()?.modified().ok(),
        sha256: Sha256::digest(&bytes).into(),
    };
    Ok(Loaded { bytes, identity })
}

/// Read a file and its identity.
pub fn load(path: &Path) -> Result<Loaded> {
    Step::Load.check(read_file(path))
}

/// Bound both the initial length and the actual read, including a growing file.
pub fn load_bounded(path: &Path, limit: u64) -> Result<Loaded> {
    let mut file = Step::Load.check(File::open(path))?;
    Step::Load.check(read_handle(&mut file, limit))
}

/// The identity of the file as it is now.
pub fn identity(path: &Path) -> Result<FileIdentity> {
    Ok(load(path)?.identity)
}

fn check_expected(path: &Path, expected: &FileIdentity) -> Result<()> {
    match File::open(path).and_then(|mut file| read_handle(&mut file, expected.len)) {
        Ok(current) if current.identity == *expected => Ok(()),
        Err(e) if !matches!(e.kind(), io::ErrorKind::NotFound | io::ErrorKind::InvalidData) => {
            Step::CheckUnchanged.check(Err(e))
        }
        _ => Err(StoreError::Changed),
    }
}

// Only arm cleanup after exclusive creation. Never unlink someone else's file
// on a name collision, or after the temporary name has been released.
struct Pending(PathBuf);

impl Pending {
    fn create(path: PathBuf) -> io::Result<(Self, File)> {
        let mut options = OpenOptions::new();
        #[cfg(unix)]
        {
            use std::os::unix::fs::OpenOptionsExt;
            options.mode(0o600);
        }
        #[cfg(windows)]
        {
            use std::os::windows::fs::OpenOptionsExt;
            // Keep other handles from modifying the file during verification.
            options.share_mode(0);
        }
        let file = options.read(true).write(true).create_new(true).open(&path)?;
        Ok((Self(path), file))
    }

    fn keep(mut self) {
        self.0.clear();
    }
}

impl Drop for Pending {
    fn drop(&mut self) {
        if !self.0.as_os_str().is_empty() {
            let _ = fs::remove_file(&self.0);
        }
    }
}

fn random<const N: usize>() -> io::Result<[u8; N]> {
    let mut buf = [0; N];
    getrandom::fill(&mut buf).map_err(|_| io::ErrorKind::Other)?;
    Ok(buf)
}

/// Stable opaque identifier for per-file state in a local application directory.
pub fn path_digest(path: &Path) -> io::Result<String> {
    let full = fs::canonicalize(path)?;
    Ok(Sha256::digest(full.as_os_str().as_encoded_bytes())
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect())
}

/// Backup names start with `kpz-backup-` and 8 hex digits of a hash of the database's
/// full path, so databases sharing a backup folder never prune each other's backups and
/// no name of a database appears.
fn backup_prefix(path: &Path) -> io::Result<String> {
    let hex: String = path_digest(path)?.chars().take(8).collect();
    Ok(format!("kpz-backup-{hex}-"))
}

fn backup(path: &Path, policy: &Backups, expected: Option<&FileIdentity>) -> io::Result<(String, PathBuf)> {
    // A new backup folder is private to the user (the backups are encrypted, but their
    // names and times are nobody else's business).
    let mut builder = fs::DirBuilder::new();
    builder.recursive(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::DirBuilderExt;
        builder.mode(0o700);
    }
    builder.create(&policy.dir)?;
    let prefix = backup_prefix(path)?;
    // A name collision (a coarse clock and the same random suffix) tries a new name.
    let mut attempt = 0;
    let (pending, mut dest, new_path) = loop {
        let nanos = SystemTime::now()
            .duration_since(SystemTime::UNIX_EPOCH)
            .map_err(io::Error::other)?
            .as_nanos();
        let suffix = u16::from_be_bytes(random()?);
        let new_path = policy.dir.join(format!("{prefix}{nanos:039}-{suffix:04x}.bak"));
        match Pending::create(new_path.clone()) {
            Ok((p, f)) => break (p, f, new_path),
            Err(e) if e.kind() == io::ErrorKind::AlreadyExists && attempt < 3 => attempt += 1,
            Err(e) => return Err(e),
        }
    };
    let mut source = File::open(path)?;
    let len = source.metadata()?.len();
    if expected.is_some_and(|id| id.len != len) {
        return Err(io::ErrorKind::InvalidData.into());
    }
    let mut digest = Sha256::new();
    let mut input = (&mut source).take(len.saturating_add(1));
    let mut buffer = vec![0; 65536];
    let mut copied = 0;
    loop {
        let n = input.read(&mut buffer)?;
        if n == 0 {
            break;
        }
        let chunk = buffer.get(..n).ok_or(io::ErrorKind::InvalidData)?;
        digest.update(chunk);
        dest.write_all(chunk)?;
        copied += n as u64;
    }
    dest.sync_all()?;
    let hash: [u8; 32] = digest.finalize().into();
    if copied != len
        || expected.is_some_and(|id| id.sha256 != hash)
        || read_handle(&mut dest, len)?.identity.sha256 != hash
    {
        return Err(io::ErrorKind::InvalidData.into());
    }
    drop(dest);
    pending.keep();
    #[cfg(unix)]
    File::open(&policy.dir)?.sync_all()?;
    Ok((prefix, new_path))
}

fn prune(policy: &Backups, prefix: &str, new_path: &Path) -> io::Result<()> {
    let mut files = Vec::new();
    for entry in fs::read_dir(&policy.dir)? {
        let entry = entry?;
        let fname = entry.file_name();
        let n = fname.as_encoded_bytes();
        if n.starts_with(prefix.as_bytes())
            && n.ends_with(b".bak")
            && entry.path() != new_path
            && entry.file_type().is_ok_and(|t| t.is_file())
        {
            files.push(entry.path());
        }
    }
    files.sort_unstable();
    // The new backup always stays (a clock stepping back must not make it the oldest).
    let excess = files.len().saturating_sub(policy.keep.saturating_sub(1));
    for old in files.into_iter().take(excess) {
        match fs::remove_file(old) {
            Err(e) if e.kind() != io::ErrorKind::NotFound => return Err(e),
            _ => {}
        }
    }
    #[cfg(unix)]
    File::open(&policy.dir)?.sync_all()?;
    Ok(())
}

/// Write, sync and verify a sibling file before replacing the destination.
/// An expected identity enables optimistic change detection. Callers must
/// coordinate concurrent writers for exclusion across the final check and rename.
///
/// Until rename succeeds, failures leave the original in place and cleanup
/// is best effort. A SyncDir error means replacement succeeded but durability
/// of the directory update is uncertain.
pub fn save(
    path: &Path,
    bytes: &[u8],
    expected: Option<&FileIdentity>,
    backups: Option<&Backups>,
    verify: impl FnOnce(&[u8]) -> bool,
) -> Result<FileIdentity> {
    save_with_hook(path, bytes, expected, backups, verify, &mut |_| Ok(()))
}

/// Save a new file: as [`save`], but the final step never replaces anything. When a file
/// appears at `path` meanwhile (or a dangling link points there), [`StoreError::Exists`]
/// and that file is untouched. Needs a file system with hard links.
pub fn save_new(path: &Path, bytes: &[u8], verify: impl FnOnce(&[u8]) -> bool) -> Result<FileIdentity> {
    save_inner(path, bytes, None, None, verify, &mut |_| Ok(()), None)
}

#[doc(hidden)]
pub fn save_with_hook(
    path: &Path,
    bytes: &[u8],
    expected: Option<&FileIdentity>,
    backups: Option<&Backups>,
    verify: impl FnOnce(&[u8]) -> bool,
    hook: &mut dyn FnMut(Step) -> io::Result<()>,
) -> Result<FileIdentity> {
    save_inner(
        path,
        bytes,
        expected,
        backups,
        verify,
        hook,
        Some(|from, to| fs::rename(from, to)),
    )
}

type ReplaceFn = fn(&Path, &Path) -> io::Result<()>;

/// Platform replacement (e.g. Windows ReplaceFileW). The callback receives the
/// verified temporary path and existing destination, in that order. It must
/// consume the temporary file on success, without a delete-and-copy fallback.
pub fn replace_verified(
    path: &Path,
    bytes: &[u8],
    expected: &FileIdentity,
    backups: &Backups,
    verify: impl FnOnce(&[u8]) -> bool,
    replace: ReplaceFn,
) -> Result<FileIdentity> {
    save_inner(
        path,
        bytes,
        Some(expected),
        Some(backups),
        verify,
        &mut |_| Ok(()),
        Some(replace),
    )
}

fn save_inner(
    path: &Path,
    bytes: &[u8],
    expected: Option<&FileIdentity>,
    backups: Option<&Backups>,
    verify: impl FnOnce(&[u8]) -> bool,
    hook: &mut dyn FnMut(Step) -> io::Result<()>,
    replace: Option<ReplaceFn>,
) -> Result<FileIdentity> {
    use Step::*;
    if replace.is_none() && fs::symlink_metadata(path).is_ok() {
        return Err(StoreError::Exists);
    }
    // A symlinked database is saved where the link points; the link itself stays.
    let resolved;
    let path = match fs::symlink_metadata(path) {
        Ok(m) if m.file_type().is_symlink() => {
            resolved = CheckUnchanged.check(fs::canonicalize(path))?;
            resolved.as_path()
        }
        _ => path,
    };
    let mut start = |step: Step| step.check(hook(step));
    start(CheckUnchanged)?;
    if let Some(id) = expected {
        check_expected(path, id)?;
    }
    let permissions = match fs::metadata(path) {
        Ok(meta) => Some(meta.permissions()),
        Err(e) if e.kind() == io::ErrorKind::NotFound && expected.is_some() => {
            return Err(StoreError::Changed);
        }
        Err(e) if e.kind() == io::ErrorKind::NotFound => None,
        Err(e) => return CheckUnchanged.check(Err(e)),
    };
    let dir = path
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
        .unwrap_or(Path::new("."));
    start(CreateTemp)?;
    let suffix = u64::from_be_bytes(CreateTemp.check(random())?);
    let (temp, mut file) = CreateTemp.check(Pending::create(dir.join(format!(".kpz-{suffix:016x}.tmp"))))?;
    start(WriteTemp)?;
    WriteTemp.check(file.write_all(bytes))?;
    start(SyncTemp)?;
    SyncTemp.check(file.sync_all())?;

    start(ReadBack)?;
    let written = ReadBack.check(read_handle(&mut file, bytes.len() as u64))?;
    start(Verify)?;
    if !verify(&written.bytes) || written.bytes != bytes {
        return Err(StoreError::Verify);
    }
    // Check again before the backup step touches the backup folder.
    if let Some(id) = expected {
        check_expected(path, id)?;
    }
    let rotation = if let Some(policy) = backups.filter(|p| p.keep > 0 && permissions.is_some()) {
        start(Backup)?;
        Some((policy, Backup.check(backup(path, policy, expected))?))
    } else {
        None
    };

    start(Replace)?;
    // Verification may take long enough for another app to save.
    if let Some(id) = expected {
        check_expected(path, id)?;
    }
    // The original's mode goes on only now: the temporary file stays readable to us
    // through read-back and verify.
    if let Some(mode) = &permissions {
        Replace.check(file.set_permissions(mode.clone()))?;
    }
    drop(file);
    if let Some(replace) = replace {
        Replace.check(replace(&temp.0, path))?;
        temp.keep();
    } else {
        // A link fails when the name exists; the temporary name then goes on drop.
        match fs::hard_link(&temp.0, path) {
            Err(e) if e.kind() == io::ErrorKind::AlreadyExists => return Err(StoreError::Exists),
            r => Replace.check(r)?,
        }
    }
    #[cfg(unix)]
    {
        start(SyncDir)?;
        SyncDir.check(File::open(dir).and_then(|folder| folder.sync_all()))?;
    }
    // A failed replace must never rotate a good backup out of the store.
    if let Some((policy, (prefix, new_path))) = rotation {
        let _ = prune(policy, &prefix, &new_path);
    }
    // On Windows last-write time can settle only when the writer closes.
    #[cfg(windows)]
    {
        let mut id = written.identity;
        id.modified = fs::metadata(path).and_then(|m| m.modified()).ok();
        Ok(id)
    }
    #[cfg(not(windows))]
    Ok(written.identity)
}
