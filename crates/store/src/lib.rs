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

    /// An own temporary file in `dir`. [`sweep`] knows this name.
    fn temp(dir: &Path) -> io::Result<(Self, File)> {
        let suffix = u64::from_be_bytes(random()?);
        Self::create(dir.join(format!(".kpz-{suffix:016x}.tmp")))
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
    // Only a complete, checked copy gets a backup's name: an interruption must not leave
    // half a file that counts as a backup.
    let (pending, mut dest) = Pending::temp(&policy.dir)?;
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
    // A name collision (a coarse clock and the same random suffix) tries a new name.
    let new_path = loop {
        let nanos = SystemTime::now()
            .duration_since(SystemTime::UNIX_EPOCH)
            .map_err(io::Error::other)?
            .as_nanos();
        let suffix = u16::from_be_bytes(random()?);
        let new_path = policy.dir.join(format!("{prefix}{nanos:039}-{suffix:04x}.bak"));
        if fs::symlink_metadata(&new_path).is_err() {
            break new_path;
        }
    };
    rename(plain_rename, &pending.0, &new_path, || Ok(())).map_err(|e| match e {
        StoreError::Io { kind, .. } => io::Error::from(kind),
        _ => io::ErrorKind::Other.into(),
    })?;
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
            // Older versions could leave an empty one; it must not push a real one out.
            && entry.metadata().is_ok_and(|m| m.len() > 0)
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

fn plain_rename(from: &Path, to: &Path) -> io::Result<()> {
    fs::rename(from, to)
}

/// Rename, or the platform's own `step` for it. On Windows a virus scanner, indexer or sync client can hold a file for a
/// moment, so "access denied" and sharing or lock violations are tried again for about 2 s.
/// The one that held it may also have saved: `check` runs before every new try.
#[cfg_attr(not(windows), allow(unused_variables))]
fn rename(step: ReplaceFn, from: &Path, to: &Path, check: impl Fn() -> Result<()>) -> Result<()> {
    let result = step(from, to);
    #[cfg(windows)]
    let result = {
        let mut result = result;
        for pause in [20, 40, 80, 160, 320, 640, 1000] {
            match &result {
                // 1175: `ReplaceFileW` could not remove the old file; both are as they were.
                Err(e) if matches!(e.raw_os_error(), Some(5 | 32 | 33 | 1175)) => {}
                _ => break,
            }
            std::thread::sleep(std::time::Duration::from_millis(pause));
            match check() {
                Ok(()) => result = step(from, to),
                // Not readable at the moment.
                Err(StoreError::Io { .. }) => {}
                Err(e) => return Err(e),
            }
        }
        result
    };
    Step::Replace.check(result)
}

/// Give the verified temporary file its final name, which must be free. Returns the new
/// identity when the bytes had to be written again.
fn place_new(temp: Pending, path: &Path, bytes: &[u8]) -> Result<Option<FileIdentity>> {
    // One step that never replaces, and never leaves the file with two names.
    #[cfg(any(target_os = "linux", target_os = "android", target_vendor = "apple"))]
    {
        use rustix::fs::{CWD, RenameFlags, renameat_with};
        match renameat_with(CWD, &temp.0, CWD, path, RenameFlags::NOREPLACE) {
            Ok(()) => {
                temp.keep();
                return Ok(None);
            }
            Err(rustix::io::Errno::EXIST) => return Err(StoreError::Exists),
            Err(_) => {}
        }
    }
    // A link fails when the name exists; the temporary name then goes on drop.
    match fs::hard_link(&temp.0, path) {
        Ok(()) => Ok(None),
        Err(e) if e.kind() == io::ErrorKind::AlreadyExists => Err(StoreError::Exists),
        // FAT and exFAT have no links.
        Err(_) => write_new(path, bytes).map(Some),
    }
}

/// Write `bytes` straight to a new file at `path`; a failure removes it again.
fn write_new(path: &Path, bytes: &[u8]) -> Result<FileIdentity> {
    let (pending, mut file) = match Pending::create(path.to_owned()) {
        Err(e) if e.kind() == io::ErrorKind::AlreadyExists => return Err(StoreError::Exists),
        r => Step::Replace.check(r)?,
    };
    let written = Step::Replace.check((|| {
        file.write_all(bytes)?;
        file.sync_all()?;
        read_handle(&mut file, bytes.len() as u64)
    })())?;
    if written.bytes != bytes {
        return Err(StoreError::Verify);
    }
    pending.keep();
    Ok(written.identity)
}

/// Keeps other savers of this user out from the last check to the replacement; the one that
/// waited then finds the new file and answers `Changed`. The lock is on a file of its own in
/// the temporary folder: on the database it would get in the way of other programs, and the
/// Linux apps already hold one on their state folder. No lock where the system has none.
fn lock(folder: &Path, path: &Path) -> Result<Option<File>> {
    // By database, so that a save stuck on a dead network drive does not stop all others. Two
    // digits keep the files few and say nothing about the path.
    let digest = path_digest(path).unwrap_or_default();
    let part = digest.get(..2).unwrap_or("00");
    let mut options = OpenOptions::new();
    options.write(true).create(true).truncate(false);
    #[cfg(unix)]
    let name = {
        use std::os::unix::fs::OpenOptionsExt;
        options.mode(0o600);
        // NONBLOCK: opening a pipe that somebody put there would wait for a reader.
        #[cfg(any(target_os = "linux", target_os = "android", target_vendor = "apple"))]
        options.custom_flags((rustix::fs::OFlags::NOFOLLOW | rustix::fs::OFlags::NONBLOCK).bits() as i32);
        format!(
            "keepasszero-save-{}-{part}.lock",
            rustix::process::geteuid().as_raw()
        )
    };
    #[cfg(not(unix))]
    let name = format!("keepasszero-save-{part}.lock");
    let file = options.open(folder.join(name));
    // The folder may be shared: nobody else's file.
    #[cfg(unix)]
    let file = file.and_then(|f| match f.metadata()? {
        m if m.is_file()
            && std::os::unix::fs::MetadataExt::uid(&m) == rustix::process::geteuid().as_raw() =>
        {
            Ok(f)
        }
        _ => Err(io::ErrorKind::PermissionDenied.into()),
    });
    let Ok(file) = file else {
        return Ok(None);
    };
    for _ in 0..1000 {
        match file.try_lock() {
            Ok(()) => return Ok(Some(file)),
            Err(fs::TryLockError::WouldBlock) => std::thread::sleep(std::time::Duration::from_millis(10)),
            Err(fs::TryLockError::Error(_)) => return Ok(None),
        }
    }
    Step::Replace.check(Err(io::ErrorKind::WouldBlock.into()))
}

/// Remove what interrupted saves left in `dir`: regular files of the same owner, named as
/// [`Pending::temp`] names them and untouched for a day (another process or device may be
/// writing a younger one). Best effort: a save never fails here.
fn sweep(dir: &Path, saved: &Path, owner: Option<u32>) {
    const AGE: std::time::Duration = std::time::Duration::from_secs(24 * 60 * 60);
    let ours = |name: &[u8]| {
        name.strip_prefix(b".kpz-")
            .and_then(|n| n.strip_suffix(b".tmp"))
            .is_some_and(|n| n.len() == 16 && n.iter().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f')))
    };
    for entry in fs::read_dir(dir).into_iter().flatten().flatten() {
        if !ours(entry.file_name().as_encoded_bytes())
            || entry.file_name() == saved.file_name().unwrap_or_default()
        {
            continue;
        }
        // Not followed when it is a link.
        let Ok(meta) = entry.metadata() else { continue };
        #[cfg(unix)]
        let owned = owner == Some(std::os::unix::fs::MetadataExt::uid(&meta));
        #[cfg(not(unix))]
        let owned = owner.is_none();
        let old = (meta.modified().ok()).and_then(|t| SystemTime::now().duration_since(t).ok());
        if meta.is_file() && owned && old.is_some_and(|age| age > AGE) {
            let _ = fs::remove_file(entry.path());
        }
    }
}

/// Give the new file what the old one carried: owner and group, extended attributes, the
/// access list (Linux), the creation date (Apple) and the mode. What the system refuses is
/// left out, but rights meant for the old group or list never go to another group.
#[cfg(unix)]
fn carry_over(old: &File, new: &File) -> io::Result<()> {
    use std::os::unix::fs::{MetadataExt, PermissionsExt, fchown};
    let (was, is) = (old.metadata()?, new.metadata()?);
    let mut group_kept = true;
    if (was.uid(), was.gid()) != (is.uid(), is.gid()) {
        group_kept = fchown(new, Some(was.uid()), Some(was.gid()))
            .or_else(|_| fchown(new, None, Some(was.gid())))
            .is_ok()
            || was.gid() == is.gid();
    }
    let list_kept = copy_attributes(old, new, group_kept);
    #[cfg(target_vendor = "apple")]
    if let Ok(created) = was.created() {
        use std::os::darwin::fs::FileTimesExt;
        let _ = new.set_times(fs::FileTimes::new().set_created(created));
    }
    let mut mode = was.permissions().mode();
    if !(group_kept && list_kept) {
        mode &= !0o070;
    }
    new.set_permissions(fs::Permissions::from_mode(mode))
}

/// Copy the extended attributes, best effort. `false` when the old file has an access list and
/// the new one did not get it.
#[cfg(any(target_os = "linux", target_os = "android", target_vendor = "apple"))]
fn copy_attributes(old: &File, new: &File, group_kept: bool) -> bool {
    use rustix::fs::{XattrFlags, fgetxattr, flistxattr, fremovexattr, fsetxattr};
    const LIST: &[u8] = b"system.posix_acl_access";
    // Larger ones are left out.
    let read = |get: &dyn Fn(&mut [u8]) -> rustix::io::Result<usize>| {
        [1 << 12, 1 << 16, 1 << 24].into_iter().find_map(|size| {
            let mut buf = vec![0; size];
            let n = get(&mut buf).ok()?;
            buf.truncate(n);
            Some(buf)
        })
    };
    let names = read(&|b| flistxattr(old, b)).unwrap_or_default();
    let copy = |name: &[u8]| {
        read(&|b| fgetxattr(old, name, b))
            .is_some_and(|value| fsetxattr(new, name, &value, XattrFlags::empty()).is_ok())
    };
    let mut has_list = false;
    for name in names.split(|b| *b == 0).filter(|n| !n.is_empty()) {
        if name == LIST {
            has_list = true;
        } else if cfg!(target_vendor = "apple") || name.starts_with(b"user.") {
            copy(name);
        }
    }
    let list_kept = has_list && group_kept && copy(LIST);
    if !list_kept && cfg!(any(target_os = "linux", target_os = "android")) {
        // One the folder gave the new file; the old file did not have it.
        let _ = fremovexattr(new, LIST);
    }
    list_kept || !has_list
}

#[cfg(all(
    unix,
    not(any(target_os = "linux", target_os = "android", target_vendor = "apple"))
))]
fn copy_attributes(_: &File, _: &File, _: bool) -> bool {
    true
}

/// Write, sync and verify a sibling file before replacing the destination.
/// An expected identity enables optimistic change detection, and savers that use this
/// crate wait for each other from the last check to the replacement.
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
/// and that file is untouched.
pub fn save_new(path: &Path, bytes: &[u8], verify: impl FnOnce(&[u8]) -> bool) -> Result<FileIdentity> {
    save_inner(path, bytes, None, None, verify, &mut |_| Ok(()), Put::New)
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
    save_inner(path, bytes, expected, backups, verify, hook, Put::Rename)
}

type ReplaceFn = fn(&Path, &Path) -> io::Result<()>;

/// How the verified file gets its final name.
enum Put {
    /// Never over an existing file.
    New,
    Rename,
    With(ReplaceFn),
}

/// Platform replacement (e.g. Windows ReplaceFileW). The callback receives the
/// verified temporary path and existing destination, in that order. It must
/// consume the temporary file on success, without a delete-and-copy fallback, and try only
/// once: another try has to look first whether whoever held the file has saved, which is done here.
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
        Put::With(replace),
    )
}

fn save_inner(
    path: &Path,
    bytes: &[u8],
    expected: Option<&FileIdentity>,
    backups: Option<&Backups>,
    verify: impl FnOnce(&[u8]) -> bool,
    hook: &mut dyn FnMut(Step) -> io::Result<()>,
    put: Put,
) -> Result<FileIdentity> {
    use Step::*;
    if matches!(put, Put::New) && fs::symlink_metadata(path).is_ok() {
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
    let (temp, mut file) = CreateTemp.check(Pending::temp(dir))?;
    #[cfg(unix)]
    let owner = file
        .metadata()
        .ok()
        .map(|m| std::os::unix::fs::MetadataExt::uid(&m));
    #[cfg(not(unix))]
    let owner = None;
    start(WriteTemp)?;
    WriteTemp.check(file.write_all(bytes))?;
    start(SyncTemp)?;
    SyncTemp.check(file.sync_all())?;

    start(ReadBack)?;
    let mut written = ReadBack.check(read_handle(&mut file, bytes.len() as u64))?;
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
    let guard = match put {
        Put::New => None,
        _ => lock(&std::env::temp_dir(), path)?,
    };
    // Verification may take long enough for another app to save.
    if let Some(id) = expected {
        check_expected(path, id)?;
    }
    // The original's mode goes on only now: the temporary file stays readable to us
    // through read-back and verify.
    if let Some(mode) = permissions {
        #[cfg(unix)]
        let old = File::open(path).ok();
        #[cfg(not(unix))]
        let old: Option<File> = None;
        match old {
            #[cfg(unix)]
            Some(old) => Replace.check(carry_over(&old, &file))?,
            _ => Replace.check(file.set_permissions(mode))?,
        }
        // Attributes can touch the time on some network file systems.
        written.identity.modified = file.metadata().and_then(|m| m.modified()).ok();
    }
    drop(file);
    match put {
        Put::New => {
            if let Some(id) = place_new(temp, path, bytes)? {
                written.identity = id;
            }
        }
        Put::Rename | Put::With(_) => {
            let step = match put {
                Put::With(replace) => replace,
                _ => plain_rename,
            };
            rename(step, &temp.0, path, || {
                expected.map_or(Ok(()), |id| check_expected(path, id))
            })?;
            temp.keep();
        }
    }
    drop(guard);
    #[cfg(unix)]
    {
        start(SyncDir)?;
        SyncDir.check(File::open(dir).and_then(|folder| folder.sync_all()))?;
    }
    // A failed replace must never rotate a good backup out of the store.
    if let Some((policy, (prefix, new_path))) = rotation {
        let _ = prune(policy, &prefix, &new_path);
        sweep(&policy.dir, path, owner);
    }
    sweep(dir, path, owner);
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

#[cfg(all(test, unix))]
mod tests {
    use super::*;

    /// What another user can put into a shared temporary folder must not hold a save up.
    #[test]
    fn a_strange_lock_file_is_left_alone() -> std::result::Result<(), Box<dyn std::error::Error>> {
        let suffix = u64::from_be_bytes(random()?);
        let dir = std::env::temp_dir().join(format!("kpz-lock-test-{suffix:016x}"));
        fs::create_dir(&dir)?;
        let database = dir.join("target");
        fs::write(&database, b"x")?;
        let held = lock(&dir, &database)?.ok_or("no lock")?;
        let file = fs::read_dir(&dir)?
            .flatten()
            .map(|e| e.path())
            .find(|p| p.extension().is_some_and(|e| e == "lock"))
            .ok_or("no lock file")?;
        assert!(File::open(&file)?.try_lock().is_err());
        drop(held);
        fs::remove_file(&file)?;
        assert!(
            std::process::Command::new("mkfifo")
                .arg(&file)
                .status()?
                .success()
        );
        let start = std::time::Instant::now();
        assert!(lock(&dir, &database)?.is_none());
        fs::remove_file(&file)?;
        std::os::unix::fs::symlink(&database, &file)?;
        assert!(lock(&dir, &database)?.is_none());
        assert!(start.elapsed() < std::time::Duration::from_secs(5));
        fs::remove_dir_all(&dir)?;
        Ok(())
    }
}
