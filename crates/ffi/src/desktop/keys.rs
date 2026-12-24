//! The master key choices of the desktop clients: a password, an existing key file or a new
//! one, checked before anything is written. A new key file never replaces anything: it goes
//! through the store's create-only write after a read-back check.
use crate::{Credentials, SecretBytes};
use kpz_store::StoreError;
use std::fs::File;
use std::io::Read;
use std::path::{Path, PathBuf};

pub const NAME_LIMIT: usize = 256;
pub const KEY_LIMIT: u64 = 16 << 20;
pub const READ_ERROR: &str = "Cannot read this file. Check access, size and offline availability.";

/// Read a whole file of at most `limit` bytes into a wiped buffer.
pub fn read(path: &Path, limit: u64) -> Result<SecretBytes, &'static str> {
    let file = File::open(path).map_err(|_| READ_ERROR)?;
    let meta = file.metadata().map_err(|_| READ_ERROR)?;
    if !meta.is_file() || meta.len() > limit {
        return Err(READ_ERROR);
    }
    let mut bytes = SecretBytes::new(Vec::with_capacity(meta.len() as usize + 1));
    file.take(meta.len() + 1)
        .read_to_end(bytes.as_mut_vec())
        .map_err(|_| READ_ERROR)?;
    if bytes.len() as u64 != meta.len() {
        return Err(READ_ERROR);
    }
    Ok(bytes)
}

/// What to do about a key file.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum KeyChoice {
    None,
    /// An existing file, read when the key is built.
    Existing(PathBuf),
    /// A new XML 2.0 key file, written to this new path.
    Create(PathBuf),
}

impl KeyChoice {
    /// The path to offer again at the next unlock.
    pub fn path(&self) -> Option<PathBuf> {
        match self {
            KeyChoice::None => None,
            KeyChoice::Existing(p) | KeyChoice::Create(p) => Some(p.clone()),
        }
    }
}

/// The password and key file boxes of a form, as text.
pub struct KeyFields<'a> {
    pub password: &'a str,
    pub repeat: &'a str,
    /// 0 none, 1 use an existing file, 2 create a new file.
    pub mode: usize,
    pub key_path: &'a str,
}

/// A checked master key, not yet built.
pub struct KeyRequest {
    pub password: Option<SecretBytes>,
    pub key: KeyChoice,
}

pub fn nonempty_path(text: &str) -> Option<PathBuf> {
    let t = text.trim();
    (!t.is_empty()).then(|| PathBuf::from(t))
}

pub fn exists(path: &Path) -> bool {
    std::fs::symlink_metadata(path).is_ok()
}

pub fn folder_ok(path: &Path) -> bool {
    match path.parent() {
        Some(p) if p.as_os_str().is_empty() => false,
        Some(p) => p.is_dir(),
        None => false,
    }
}

/// Whether the file starts like a KeePass database (KDB or KDBX).
fn is_database(path: &Path) -> bool {
    let mut start = [0; 4];
    File::open(path)
        .and_then(|mut file| file.read_exact(&mut start))
        .is_ok_and(|()| start == [0x03, 0xD9, 0xA2, 0x9A])
}

/// Check the password pair and the key file choice. `avoid` is a path a new key file must not use.
/// `hardware`: a hardware key protects the database too, so the password and key file may
/// both be left out (the key alone is then the whole protection).
pub fn check_key(f: &KeyFields, avoid: Option<&Path>, hardware: bool) -> Result<KeyRequest, String> {
    if f.password != f.repeat {
        return Err("The two passwords differ.".into());
    }
    let key = match f.mode {
        0 => KeyChoice::None,
        1 => {
            let path = nonempty_path(f.key_path).ok_or("Choose the key file to use.")?;
            let meta = std::fs::metadata(&path).map_err(|_| "Cannot find that key file.")?;
            if !meta.is_file() || meta.len() == 0 || meta.len() > KEY_LIMIT {
                return Err("The key file must be a file of 1 byte to 16 MiB.".into());
            }
            if is_database(&path) {
                return Err("This is a KeePass database, which changes with every save. Choose a file that never changes.".into());
            }
            KeyChoice::Existing(path)
        }
        2 => {
            let path = nonempty_path(f.key_path).ok_or("Choose where to save the new key file.")?;
            if exists(&path) {
                return Err(
                    "The key file already exists. Choose a new name, or use the existing file.".into(),
                );
            }
            if !folder_ok(&path) {
                return Err("The folder for the key file does not exist.".into());
            }
            if avoid.is_some_and(|a| a == path) {
                return Err("The key file needs its own name.".into());
            }
            KeyChoice::Create(path)
        }
        _ => return Err("Choose what to do about the key file.".into()),
    };
    if f.password.is_empty() && key == KeyChoice::None && !hardware {
        return Err("Enter a password, use a key file, or both.".into());
    }
    let password = (!f.password.is_empty()).then(|| SecretBytes::new(f.password.as_bytes().to_vec()));
    Ok(KeyRequest { password, key })
}

/// Trim and check a database name; an empty one becomes the file name.
pub fn clean_name(raw: &str, path: &Path) -> Result<String, &'static str> {
    let name = raw.trim();
    let name = if name.is_empty() {
        path.file_stem()
            .map(|s| s.to_string_lossy().into_owned())
            .unwrap_or_default()
    } else {
        name.to_owned()
    };
    if name.is_empty() {
        Err("Enter a name for the database.")
    } else if name.chars().count() > NAME_LIMIT {
        Err("That database name is too long.")
    } else if name.chars().any(char::is_control) {
        Err("A database name cannot contain control characters.")
    } else {
        Ok(name)
    }
}

/// Write a new key file that did not exist, after reading it back.
fn write_key_file(path: &Path) -> Result<SecretBytes, &'static str> {
    let bytes = crate::new_key_file().map_err(|_| "Cannot make a new key file.")?;
    kpz_store::save_new(path, bytes.as_bytes(), |readback| readback == bytes.as_bytes()).map_err(
        |e| match e {
            StoreError::Exists => "The key file already exists. Choose a new name.",
            _ => "Cannot write the key file. Choose a new name in a writable folder on a local drive.",
        },
    )?;
    Ok(bytes)
}

/// The credentials a checked key stands for. A key file to create is written first
/// (and kept even if a later step fails: it holds nothing yet and was new).
pub fn credentials(key: KeyRequest) -> Result<(Credentials, Option<PathBuf>), &'static str> {
    let key_file = match &key.key {
        KeyChoice::None => None,
        KeyChoice::Existing(path) => Some(read(path, KEY_LIMIT)?),
        KeyChoice::Create(path) => Some(write_key_file(path)?),
    };
    let path = key.key.path();
    Ok((
        Credentials {
            password: key.password,
            key_file,
        },
        path,
    ))
}
