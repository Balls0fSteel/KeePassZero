//! Decisions behind the attachment commands. No Win32 here, so the rules can
//! be tested without a desktop. Bytes never appear in a message, and neither
//! does a name or a path.
use crate::AttachmentInfo;
use std::{
    fs::{self, File, OpenOptions},
    io::{Read, Write},
    path::{Path, PathBuf},
};

/// Largest file added as an attachment (the same bound as key files).
pub const LIMIT: u64 = 16 << 20;
pub const NAME_LIMIT: usize = 256;

pub const TOO_BIG: &str = "That file is larger than 16 MiB. Attachments are limited to 16 MiB each.";
pub const UNREADABLE: &str = "Cannot read that file.";
pub const UNSAVED: &str = "Cannot write the copy. Check the folder and free space.";
pub const WARNING: &str =
    "The saved copy is not encrypted. Anyone who can read that folder can read the file. Save it anyway?";

/// The attachment name for a file chosen by the user: its file name only.
pub fn name_for(path: &Path) -> Result<String, &'static str> {
    let name = path
        .file_name()
        .map(|n| n.to_string_lossy().trim().to_owned())
        .unwrap_or_default();
    if name.is_empty() {
        Err("That file has no usable name.")
    } else if name.chars().count() > NAME_LIMIT {
        Err("That file name is too long for an attachment.")
    } else if name.chars().any(char::is_control) {
        Err("An attachment name cannot contain control characters.")
    } else {
        Ok(name)
    }
}

/// The core replaces an attachment of the same name. Refuse that here, so one
/// click never overwrites bytes: remove the old one first.
pub fn check_new(existing: &[AttachmentInfo], name: &str) -> Result<(), &'static str> {
    if existing.iter().any(|a| a.name == name) {
        Err("This entry already has an attachment with that name. Remove it first.")
    } else {
        Ok(())
    }
}

/// Read a file of at most `limit` bytes. Reads one byte past it to notice a
/// file that grows or was reported short.
pub fn read_bounded(path: &Path, limit: u64) -> Result<zeroize::Zeroizing<Vec<u8>>, &'static str> {
    let mut file = File::open(path).map_err(|_| UNREADABLE)?;
    let meta = file.metadata().map_err(|_| UNREADABLE)?;
    if !meta.is_file() {
        return Err(UNREADABLE);
    }
    if meta.len() > limit {
        return Err(TOO_BIG);
    }
    let mut bytes = zeroize::Zeroizing::new(Vec::with_capacity(meta.len() as usize));
    (&mut file)
        .take(limit + 1)
        .read_to_end(&mut bytes)
        .map_err(|_| UNREADABLE)?;
    if bytes.len() as u64 > limit {
        return Err(TOO_BIG);
    }
    Ok(bytes)
}

/// One list row: name and size.
pub fn describe(info: &AttachmentInfo) -> String {
    match (info.damaged, info.size) {
        (true, _) | (_, None) => format!("{}  (damaged)", info.name),
        (false, Some(size)) => format!("{}  ({})", info.name, size_text(size)),
    }
}

pub fn size_text(bytes: u64) -> String {
    const KIB: u64 = 1 << 10;
    const MIB: u64 = 1 << 20;
    if bytes < KIB {
        format!("{bytes} B")
    } else if bytes < MIB {
        format!("{:.1} KiB", bytes as f64 / KIB as f64)
    } else {
        format!("{:.1} MiB", bytes as f64 / MIB as f64)
    }
}

pub fn confirm_remove() -> &'static str {
    "Remove this attachment from the entry? The change is saved at once. The previous version stays in Recover, and in the entry history if it fits the size limit there."
}

/// A suggested file name for Save as: the attachment name with path
/// characters replaced.
pub fn suggested_file_name(name: &str) -> String {
    name.chars()
        .map(|c| {
            if "\\/:*?\"<>|".contains(c) || c.is_control() {
                '_'
            } else {
                c
            }
        })
        .collect()
}

const TEMP_PREFIX: &str = ".kpz-attachment-";
const TEMP_SUFFIX: &str = ".tmp";
/// A leftover younger than this may belong to a save in another instance.
const STALE_AFTER: std::time::Duration = std::time::Duration::from_secs(60);

fn temp_sibling(destination: &Path) -> Result<PathBuf, &'static str> {
    let mut nonce = [0u8; 8];
    getrandom::fill(&mut nonce).map_err(|_| UNSAVED)?;
    let dir = destination.parent().ok_or(UNSAVED)?;
    Ok(dir.join(format!(
        "{TEMP_PREFIX}{:016x}{TEMP_SUFFIX}",
        u64::from_be_bytes(nonce)
    )))
}

/// Remove plaintext temporary files an earlier, interrupted save left in the
/// folder. Only names this module makes (16 hex digits) and only old ones.
fn remove_stale_temps(dir: &Path) {
    let Ok(entries) = fs::read_dir(dir) else { return };
    for entry in entries.flatten() {
        let name = entry.file_name();
        let Some(name) = name.to_str() else { continue };
        let Some(hex) = name
            .strip_prefix(TEMP_PREFIX)
            .and_then(|n| n.strip_suffix(TEMP_SUFFIX))
        else {
            continue;
        };
        if hex.len() != 16 || !hex.bytes().all(|b| b.is_ascii_hexdigit()) {
            continue;
        }
        let old = entry
            .metadata()
            .ok()
            .filter(|m| m.is_file())
            .and_then(|m| m.modified().ok())
            .and_then(|t| t.elapsed().ok())
            .is_some_and(|age| age >= STALE_AFTER);
        if old {
            let _ = fs::remove_file(entry.path());
        }
    }
}

/// Files and the folder a copy must never be written over.
#[derive(Clone, Default)]
pub struct Protected {
    /// The open database and the key file in use.
    pub files: Vec<PathBuf>,
    /// The backups folder: nothing inside it may be replaced.
    pub folder: Option<PathBuf>,
}

pub const PROTECTED: &str = "Choose another file. That one is the open database, its key file or a backup.";

/// Volume serial and 128-bit file id: the same file under any name or link. An id that is all
/// zero means the file system does not say, which is "unknown", never "the same".
pub type FileId = (u64, u128);

pub fn file_id(path: &Path) -> Option<FileId> {
    let id = raw_file_id(path)?;
    (id.1 != 0).then_some(id)
}

fn raw_file_id(path: &Path) -> Option<FileId> {
    #[cfg(windows)]
    {
        use std::os::windows::{fs::OpenOptionsExt, io::AsRawHandle};
        use windows_sys::Win32::Storage::FileSystem::{
            BY_HANDLE_FILE_INFORMATION, FILE_ID_INFO, FileIdInfo, GetFileInformationByHandle,
            GetFileInformationByHandleEx,
        };
        // No access rights: only the identity is asked for. Share everything
        // so an open database or a running sync client cannot block this.
        let file = OpenOptions::new().access_mode(0).share_mode(7).open(path).ok()?;
        let handle = file.as_raw_handle() as _;
        // The 128-bit id (ReFS and network shares may not fit the 64-bit index).
        let mut wide = std::mem::MaybeUninit::<FILE_ID_INFO>::zeroed();
        // SAFETY: the handle is valid for the call and the buffer has the size passed.
        let ok = unsafe {
            GetFileInformationByHandleEx(
                handle,
                FileIdInfo,
                wide.as_mut_ptr().cast(),
                std::mem::size_of::<FILE_ID_INFO>() as u32,
            )
        };
        if ok != 0 {
            // SAFETY: the call succeeded and filled the structure.
            let wide = unsafe { wide.assume_init() };
            return Some((
                wide.VolumeSerialNumber,
                u128::from_le_bytes(wide.FileId.Identifier),
            ));
        }
        // A file system without 128-bit ids: the classic 64-bit index.
        let mut info = std::mem::MaybeUninit::<BY_HANDLE_FILE_INFORMATION>::zeroed();
        // SAFETY: the handle is valid for the call and the buffer is large enough.
        let ok = unsafe { GetFileInformationByHandle(handle, info.as_mut_ptr()) };
        if ok == 0 {
            return None;
        }
        // SAFETY: the call succeeded and filled the structure.
        let info = unsafe { info.assume_init() };
        Some((
            u64::from(info.dwVolumeSerialNumber),
            u128::from((u64::from(info.nFileIndexHigh) << 32) | u64::from(info.nFileIndexLow)),
        ))
    }
    #[cfg(not(windows))]
    {
        use std::os::unix::fs::MetadataExt;
        let meta = fs::metadata(path).ok()?;
        Some((meta.dev(), u128::from(meta.ino())))
    }
}

/// Refuse a destination that is a protected file (by file identity, so links
/// and spellings do not matter) or lies inside the protected folder (by
/// canonical parent, so a not yet existing name is covered too). A parent that
/// cannot be resolved is refused as well.
pub fn check_destination(destination: &Path, protected: &Protected) -> Result<(), &'static str> {
    if destination.exists()
        && let Some(id) = file_id(destination)
        && protected.files.iter().any(|p| file_id(p) == Some(id))
    {
        return Err(PROTECTED);
    }
    let parent = destination.parent().ok_or(UNSAVED)?;
    let parent = if parent.as_os_str().is_empty() {
        Path::new(".")
    } else {
        parent
    };
    let parent = fs::canonicalize(parent).map_err(|_| UNSAVED)?;
    if let Some(folder) = &protected.folder
        && let Ok(folder) = fs::canonicalize(folder)
        && parent.starts_with(&folder)
    {
        return Err(PROTECTED);
    }
    Ok(())
}

/// `save_copy` after `check_destination`.
pub fn save_checked(destination: &Path, bytes: &[u8], protected: &Protected) -> Result<(), &'static str> {
    check_destination(destination, protected)?;
    save_copy(destination, bytes)
}

/// Write `bytes` to `destination` through a new temporary file in the same
/// folder, flushed to disk, then renamed over the destination. A failure
/// removes the temporary file and leaves an existing destination untouched.
/// The temporary file is not shared while it is written.
pub fn save_copy(destination: &Path, bytes: &[u8]) -> Result<(), &'static str> {
    let temp = temp_sibling(destination)?;
    if let Some(dir) = temp.parent() {
        remove_stale_temps(dir);
    }
    let written = (|| -> std::io::Result<()> {
        let mut options = OpenOptions::new();
        options.write(true).create_new(true);
        #[cfg(windows)]
        std::os::windows::fs::OpenOptionsExt::share_mode(&mut options, 0);
        // The copy is not encrypted: only the user may read it.
        #[cfg(unix)]
        std::os::unix::fs::OpenOptionsExt::mode(&mut options, 0o600);
        let mut file = options.open(&temp)?;
        file.write_all(bytes)?;
        file.sync_all()?;
        drop(file);
        fs::rename(&temp, destination)
    })();
    if written.is_err() {
        let _ = fs::remove_file(&temp);
        return Err(UNSAVED);
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn info(name: &str, size: Option<u64>, damaged: bool) -> AttachmentInfo {
        AttachmentInfo {
            name: name.into(),
            size,
            damaged,
        }
    }

    struct Dir(PathBuf);
    impl Dir {
        fn new() -> Result<Self, Box<dyn std::error::Error>> {
            let mut nonce = [0u8; 8];
            getrandom::fill(&mut nonce).map_err(|_| "no random source")?;
            let dir = std::env::temp_dir().join(format!("kpz-att-{:016x}", u64::from_be_bytes(nonce)));
            fs::create_dir(&dir)?;
            Ok(Dir(dir))
        }
    }
    impl Drop for Dir {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    #[test]
    fn names_come_from_the_file_name_only() {
        assert_eq!(
            name_for(Path::new("C:/x/y/Café 測試.txt")),
            Ok("Café 測試.txt".into())
        );
        assert!(name_for(Path::new("")).is_err());
        assert!(name_for(Path::new("a\nb")).is_err());
        let long = "x".repeat(NAME_LIMIT + 1);
        assert!(name_for(Path::new(&long)).is_err());
        assert!(name_for(Path::new(&"x".repeat(NAME_LIMIT))).is_ok());
    }

    #[test]
    fn duplicates_are_refused_and_rows_describe_size() {
        let list = [
            info("a.txt", Some(10), false),
            info("b.bin", Some(3 << 20), false),
        ];
        assert!(check_new(&list, "c.txt").is_ok());
        assert!(check_new(&list, "a.txt").is_err());
        assert_eq!(describe(&list[0]), "a.txt  (10 B)");
        assert_eq!(describe(&list[1]), "b.bin  (3.0 MiB)");
        assert!(describe(&info("x", None, true)).contains("damaged"));
        assert_eq!(size_text(1536), "1.5 KiB");
        assert_eq!(suggested_file_name("a/b:c.txt"), "a_b_c.txt");
    }

    #[test]
    fn reads_are_bounded() -> Result<(), Box<dyn std::error::Error>> {
        let d = Dir::new()?;
        let file = d.0.join("f.bin");
        fs::write(&file, [7u8; 100])?;
        assert_eq!(read_bounded(&file, 100)?.len(), 100);
        assert_eq!(read_bounded(&file, 99).err(), Some(TOO_BIG));
        assert_eq!(read_bounded(&d.0.join("missing"), 100).err(), Some(UNREADABLE));
        assert_eq!(read_bounded(&d.0, 100).err(), Some(UNREADABLE));
        Ok(())
    }

    #[test]
    fn save_copy_replaces_atomically_and_leaves_no_temp() -> Result<(), Box<dyn std::error::Error>> {
        let d = Dir::new()?;
        let dest = d.0.join("out.bin");
        save_copy(&dest, b"first")?;
        save_copy(&dest, b"second")?;
        assert_eq!(fs::read(&dest)?, b"second");
        #[cfg(unix)]
        assert_eq!(
            std::os::unix::fs::PermissionsExt::mode(&fs::metadata(&dest)?.permissions()) & 0o777,
            0o600
        );
        let names: Vec<_> = fs::read_dir(&d.0)?.flatten().collect();
        assert_eq!(names.len(), 1);
        // An impossible destination fails and keeps nothing behind.
        assert!(save_copy(&d.0.join("no-folder").join("x"), b"x").is_err());
        assert_eq!(fs::read_dir(&d.0)?.flatten().count(), 1);
        Ok(())
    }

    #[test]
    fn destination_checks_refuse_database_key_and_backups() -> Result<(), Box<dyn std::error::Error>> {
        let d = Dir::new()?;
        let db = d.0.join("vault.kdbx");
        let key = d.0.join("vault.key");
        let backups = d.0.join("Backups");
        fs::create_dir(&backups)?;
        fs::write(&db, b"database")?;
        fs::write(&key, b"key")?;
        fs::write(backups.join("old.bak"), b"backup")?;
        let protected = Protected {
            files: vec![db.clone(), key.clone()],
            folder: Some(backups.clone()),
        };
        for target in [
            db.clone(),
            key.clone(),
            backups.join("old.bak"),
            backups.join("new-name.bin"),
            // The same file under another spelling.
            d.0.join("sub").join("..").join("vault.kdbx"),
        ] {
            if target.components().any(|c| c.as_os_str() == "sub") {
                fs::create_dir_all(d.0.join("sub"))?;
            }
            assert_eq!(save_checked(&target, b"x", &protected), Err(PROTECTED));
        }
        assert_eq!(fs::read(&db)?, b"database");
        assert_eq!(fs::read(&key)?, b"key");
        assert_eq!(fs::read(backups.join("old.bak"))?, b"backup");
        assert!(!backups.join("new-name.bin").exists());
        // A hard link to the database is the same file.
        let link = d.0.join("link.bin");
        if fs::hard_link(&db, &link).is_ok() {
            assert_eq!(save_checked(&link, b"x", &protected), Err(PROTECTED));
            assert_eq!(fs::read(&db)?, b"database");
        }
        // Other files, new and existing, are fine.
        let other = d.0.join("other.bin");
        fs::write(&other, b"old")?;
        save_checked(&other, b"new", &protected)?;
        save_checked(&d.0.join("fresh.bin"), b"fresh", &protected)?;
        assert_eq!(fs::read(&other)?, b"new");
        Ok(())
    }

    #[test]
    fn stale_temp_files_are_removed_on_a_later_save() -> Result<(), Box<dyn std::error::Error>> {
        let d = Dir::new()?;
        let stale = d.0.join(".kpz-attachment-0123456789abcdef.tmp");
        let young = d.0.join(".kpz-attachment-fedcba9876543210.tmp");
        let foreign = d.0.join(".kpz-attachment-notmine.tmp");
        for f in [&stale, &young, &foreign] {
            fs::write(f, b"leftover")?;
        }
        let old = std::time::SystemTime::now() - std::time::Duration::from_secs(3600);
        fs::File::options().write(true).open(&stale)?.set_modified(old)?;
        fs::File::options()
            .write(true)
            .open(&foreign)?
            .set_modified(old)?;
        save_copy(&d.0.join("out.bin"), b"data")?;
        assert!(!stale.exists());
        assert!(young.exists(), "a fresh temp may belong to another save");
        assert!(foreign.exists(), "only files this module names");
        Ok(())
    }
}
