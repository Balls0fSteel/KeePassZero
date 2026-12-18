//! Decisions behind the attachment commands. No Win32 here, so the rules can
//! be tested without a desktop. Bytes never appear in a message, and neither
//! does a name or a path.
use kpz_ffi::AttachmentInfo;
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
    "Remove this attachment from the entry? The change is saved at once. The previous version stays in the entry history and in Recover."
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

fn temp_sibling(destination: &Path) -> Result<PathBuf, &'static str> {
    let mut nonce = [0u8; 8];
    getrandom::fill(&mut nonce).map_err(|_| UNSAVED)?;
    let dir = destination.parent().ok_or(UNSAVED)?;
    Ok(dir.join(format!(".kpz-attachment-{:016x}.tmp", u64::from_be_bytes(nonce))))
}

/// Write `bytes` to `destination` through a new temporary file in the same
/// folder, flushed to disk, then renamed over the destination. A failure
/// removes the temporary file and leaves an existing destination untouched.
pub fn save_copy(destination: &Path, bytes: &[u8]) -> Result<(), &'static str> {
    let temp = temp_sibling(destination)?;
    let written = (|| -> std::io::Result<()> {
        let mut file = OpenOptions::new().write(true).create_new(true).open(&temp)?;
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
        let names: Vec<_> = fs::read_dir(&d.0)?.flatten().collect();
        assert_eq!(names.len(), 1);
        // An impossible destination fails and keeps nothing behind.
        assert!(save_copy(&d.0.join("no-folder").join("x"), b"x").is_err());
        assert_eq!(fs::read_dir(&d.0)?.flatten().count(), 1);
        Ok(())
    }
}
