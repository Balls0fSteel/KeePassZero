//! A new database, and a new master key for the open one. The rules and the
//! file work have no Win32 in them, so they run in tests without a desktop; the
//! two forms at the end are the only parts that need one. New files never
//! replace anything: both the database and a new key file go through the
//! store's create-only write after a read-back check.
use super::session::{self, DB_LIMIT, KEY_LIMIT, Opened};
use kpz_ffi::{CancelToken, Credentials, NewVaultSettings, SaveOptions, SecretBytes, Vault};
use kpz_store::StoreError;
use sha2::{Digest, Sha256};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{SystemTime, UNIX_EPOCH};
use zeroize::Zeroizing;

#[cfg(windows)]
use super::form::{self, Answers, Browse, Item};

pub const NAME_LIMIT: usize = 256;
pub const EXISTS: &str = "That file already exists. Choose a new name.";
const WRITE_FAILED: &str =
    "Cannot write the new file. Choose a new name in a writable folder on a local drive.";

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

fn nonempty_path(text: &str) -> Option<PathBuf> {
    let t = text.trim();
    (!t.is_empty()).then(|| PathBuf::from(t))
}

fn exists(path: &Path) -> bool {
    std::fs::symlink_metadata(path).is_ok()
}

fn folder_ok(path: &Path) -> bool {
    match path.parent() {
        Some(p) if p.as_os_str().is_empty() => false,
        Some(p) => p.is_dir(),
        None => false,
    }
}

/// Check the password pair and the key file choice. `avoid` is a path a new key file must not use.
pub fn check_key(f: &KeyFields, avoid: Option<&Path>) -> Result<KeyRequest, String> {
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
    if f.password.is_empty() && key == KeyChoice::None {
        return Err("Enter a password, use a key file, or both.".into());
    }
    let password = (!f.password.is_empty()).then(|| SecretBytes::new(f.password.as_bytes().to_vec()));
    Ok(KeyRequest { password, key })
}

/// A request to make a new database, already checked.
pub struct Request {
    pub path: PathBuf,
    pub name: String,
    pub key: KeyRequest,
}

pub struct NewFields<'a> {
    pub path: &'a str,
    pub name: &'a str,
    pub keys: KeyFields<'a>,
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

pub fn check_new(f: &NewFields) -> Result<Request, String> {
    let path = nonempty_path(f.path).ok_or("Choose the new database file.")?;
    if !path.extension().is_some_and(|e| e.eq_ignore_ascii_case("kdbx")) {
        return Err("The file name must end in .kdbx.".into());
    }
    if exists(&path) {
        return Err(EXISTS.into());
    }
    if !folder_ok(&path) {
        return Err("The folder does not exist.".into());
    }
    let name = clean_name(f.name, &path)?;
    let key = check_key(&f.keys, Some(&path))?;
    Ok(Request { path, name, key })
}

fn now() -> Result<i64, &'static str> {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs() as i64)
        .map_err(|_| WRITE_FAILED)
}

/// A new random XML 2.0 key file: 32 random bytes in hex with the check hash.
pub fn new_key_file() -> Result<Zeroizing<Vec<u8>>, &'static str> {
    let mut key = Zeroizing::new([0u8; 32]);
    getrandom::fill(key.as_mut_slice()).map_err(|_| WRITE_FAILED)?;
    let check = Sha256::digest(key.as_slice());
    // Every string that holds key material is wiped when it goes: no plain `String` here.
    let hex = |bytes: &[u8]| -> Zeroizing<String> {
        let mut out = Zeroizing::new(String::with_capacity(bytes.len() * 2));
        for b in bytes {
            out.push_str(&format!("{b:02X}"));
        }
        out
    };
    let words: Vec<Zeroizing<String>> = key.chunks(4).map(hex).collect();
    let (first, second) = words.split_at(words.len() / 2);
    let join = |part: &[Zeroizing<String>]| -> Zeroizing<String> {
        let mut out = Zeroizing::new(String::new());
        for (i, word) in part.iter().enumerate() {
            if i > 0 {
                out.push(' ');
            }
            out.push_str(word);
        }
        out
    };
    let (first, second) = (join(first), join(second));
    let text = Zeroizing::new(format!(
        "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n<KeyFile>\n\t<Meta>\n\t\t<Version>2.0</Version>\n\t</Meta>\n\t<Key>\n\t\t<Data Hash=\"{}\">\n\t\t\t{}\n\t\t\t{}\n\t\t</Data>\n\t</Key>\n</KeyFile>\n",
        hex(check.get(..4).unwrap_or(&[])).as_str(),
        first.as_str(),
        second.as_str(),
    ));
    Ok(Zeroizing::new(text.as_bytes().to_vec()))
}

/// Write a new key file that did not exist, after reading it back.
fn write_key_file(path: &Path) -> Result<SecretBytes, &'static str> {
    let bytes = new_key_file()?;
    kpz_store::save_new(path, &bytes, |readback| readback == bytes.as_slice()).map_err(|e| match e {
        StoreError::Exists => "The key file already exists. Choose a new name.",
        _ => "Cannot write the key file. Choose a new name in a writable folder on a local drive.",
    })?;
    Ok(SecretBytes::new(bytes.to_vec()))
}

/// The credentials a checked key stands for. A key file to create is written first
/// (and kept even if a later step fails: it holds nothing yet and was new).
pub fn credentials(key: KeyRequest) -> Result<(Credentials, Option<PathBuf>), &'static str> {
    let key_file = match &key.key {
        KeyChoice::None => None,
        KeyChoice::Existing(path) => Some(session::read(path, KEY_LIMIT)?),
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

/// Make the database and write it to its new file. Runs on a worker: the key
/// derivation takes a moment. The file is checked after it is written and is
/// never written over an existing one. The result is the open, unlocked database.
pub fn create(request: Request, token: Arc<CancelToken>) -> Result<Opened, &'static str> {
    let (credentials, _) = credentials(request.key)?;
    let vault = Vault::create(
        NewVaultSettings {
            name: request.name,
            cipher: None,
            kdf: None,
            compression: None,
        },
        credentials,
        now()?,
    )
    .map_err(|_| "Cannot create a database with these credentials.")?;
    let bytes = vault
        .save(SaveOptions::default(), Some(token.clone()))
        .map_err(|_| "Cannot encrypt the new database.")?;
    if bytes.len() as u64 > DB_LIMIT {
        return Err("The new database is too large.");
    }
    if token.is_cancelled() {
        return Err("Cancelled.");
    }
    let identity = kpz_store::save_new(&request.path, &bytes, |readback| {
        vault.verify_saved(readback.to_vec(), Some(token.clone())).is_ok()
    })
    .map_err(|e| match e {
        StoreError::Exists => EXISTS,
        _ => WRITE_FAILED,
    })?;
    Ok(Opened { vault, identity })
}

// ---------------------------------------------------------------- forms

#[cfg(windows)]
const KEY_MODES: [&str; 3] = ["None", "Use an existing key file", "Create a new key file"];

#[cfg(windows)]
fn keys_of(a: &Answers, first: usize) -> KeyFields<'_> {
    KeyFields {
        password: a.text(first),
        repeat: a.text(first + 1),
        mode: a.choice(first + 2),
        key_path: a.text(first + 3),
    }
}

#[cfg(windows)]
fn new_fields(a: &Answers) -> NewFields<'_> {
    NewFields {
        path: a.text(1),
        name: a.text(2),
        keys: keys_of(a, 3),
    }
}

#[cfg(windows)]
fn key_items(masked_label: &str, repeat_label: &str, mode_item: usize) -> Vec<Item> {
    vec![
        Item::Edit {
            label: masked_label.into(),
            initial: String::new(),
            masked: true,
            browse: None,
        },
        Item::Edit {
            label: repeat_label.into(),
            initial: String::new(),
            masked: true,
            browse: None,
        },
        Item::Combo {
            label: "Key file".into(),
            items: KEY_MODES.map(String::from).to_vec(),
            selected: 0,
        },
        Item::Edit {
            label: "Key file path".into(),
            initial: String::new(),
            masked: false,
            browse: Some(Browse::KeyFile(mode_item)),
        },
    ]
}

/// Ask for a new database: where, its name and its master key. `None` on Cancel.
#[cfg(windows)]
pub fn ask_new(owner: windows_sys::Win32::Foundation::HWND) -> Option<Request> {
    let mut items = vec![
        Item::Note(
            "Creates a new KDBX 4.1 database. Nobody, including KeePassZero, can open it if the master key is lost."
                .into(),
        ),
        Item::Edit {
            label: "Database file (a new .kdbx name)".into(),
            initial: String::new(),
            masked: false,
            browse: Some(Browse::NewDatabase),
        },
        Item::Edit {
            label: "Database name (blank: the file name)".into(),
            initial: String::new(),
            masked: false,
            browse: None,
        },
    ];
    items.extend(key_items("Master password", "Repeat the password", 5));
    let answers = form::run(owner, "New database", items, "Create", |a| {
        check_new(&new_fields(a)).map(|_| ())
    })?;
    check_new(&new_fields(&answers)).ok()
}

/// Ask for a new master key. `None` on Cancel.
#[cfg(windows)]
pub fn ask_key(owner: windows_sys::Win32::Foundation::HWND) -> Option<KeyRequest> {
    let mut items = vec![Item::Note(
        "The database is saved with the new key at once. The previous version stays in Backups. A new key file is created here and must be kept safe: without it the database cannot be opened."
            .into(),
    )];
    items.extend(key_items("New master password", "Repeat the new password", 3));
    let answers = form::run(owner, "Change master key", items, "Change", |a| {
        check_key(&keys_of(a, 1), None).map(|_| ())
    })?;
    check_key(&keys_of(&answers, 1), None).ok()
}

#[cfg(test)]
mod tests {
    use super::*;
    type Test = std::result::Result<(), Box<dyn std::error::Error>>;

    struct Scratch(PathBuf);
    impl Scratch {
        fn new() -> std::io::Result<Self> {
            let mut random = [0u8; 8];
            getrandom::fill(&mut random).map_err(std::io::Error::other)?;
            let dir = std::env::temp_dir().join(format!("kpz-newdb-{:016x}", u64::from_be_bytes(random)));
            std::fs::create_dir(&dir)?;
            Ok(Self(dir))
        }
        fn path(&self, name: &str) -> PathBuf {
            self.0.join(name)
        }
    }
    impl Drop for Scratch {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    fn keys<'a>(password: &'a str, repeat: &'a str, mode: usize, key_path: &'a str) -> KeyFields<'a> {
        KeyFields {
            password,
            repeat,
            mode,
            key_path,
        }
    }

    #[test]
    fn password_pair_and_key_choices_are_checked() -> Test {
        let d = Scratch::new()?;
        let existing = d.path("have.key");
        std::fs::write(&existing, b"some key file")?;
        let existing_text = existing.to_string_lossy().into_owned();
        let fresh = d.path("fresh.keyx");
        let fresh_text = fresh.to_string_lossy().into_owned();
        // Mismatch, blank and both-blank are refused.
        assert!(check_key(&keys("a", "b", 0, ""), None).is_err());
        assert!(check_key(&keys("", "", 0, ""), None).is_err());
        assert!(check_key(&keys("", "", 1, ""), None).is_err());
        // A password alone, a key file alone, both.
        assert!(check_key(&keys("pw", "pw", 0, ""), None).is_ok());
        let only_key = check_key(&keys("", "", 1, &existing_text), None)?;
        assert!(only_key.password.is_none() && only_key.key == KeyChoice::Existing(existing.clone()));
        assert!(check_key(&keys("pw", "pw", 1, &existing_text), None).is_ok());
        // A missing or empty key file is refused.
        assert!(check_key(&keys("pw", "pw", 1, &d.path("none.key").to_string_lossy()), None).is_err());
        std::fs::write(d.path("empty.key"), b"")?;
        assert!(check_key(&keys("pw", "pw", 1, &d.path("empty.key").to_string_lossy()), None).is_err());
        // A new key file needs a new name in a folder that exists.
        assert!(check_key(&keys("", "", 2, &fresh_text), None).is_ok());
        assert!(check_key(&keys("", "", 2, &existing_text), None).is_err());
        assert!(check_key(&keys("", "", 2, &d.path("no/dir.keyx").to_string_lossy()), None).is_err());
        assert!(check_key(&keys("", "", 2, &fresh_text), Some(&fresh)).is_err());
        assert!(check_key(&keys("pw", "pw", 9, ""), None).is_err());
        Ok(())
    }

    #[test]
    fn new_database_request_is_checked() -> Test {
        let d = Scratch::new()?;
        let ok = d.path("New.kdbx");
        let ok_text = ok.to_string_lossy().into_owned();
        fn fields<'a>(path: &'a str, name: &'a str, pw: &'a str, repeat: &'a str) -> NewFields<'a> {
            NewFields {
                path,
                name,
                keys: keys(pw, repeat, 0, ""),
            }
        }
        let request = check_new(&fields(&ok_text, "  My vault ", "pw", "pw"))?;
        assert_eq!(request.name, "My vault");
        // A blank name becomes the file name.
        assert_eq!(check_new(&fields(&ok_text, " ", "pw", "pw"))?.name, "New");
        assert!(check_new(&fields("", "n", "pw", "pw")).is_err());
        assert!(check_new(&fields(&d.path("x.txt").to_string_lossy(), "n", "pw", "pw")).is_err());
        assert!(check_new(&fields(&d.path("no/dir.kdbx").to_string_lossy(), "n", "pw", "pw")).is_err());
        assert!(check_new(&fields(&ok_text, "n", "pw", "pq")).is_err());
        assert!(check_new(&fields(&ok_text, "n", "", "")).is_err());
        assert!(check_new(&fields(&ok_text, "a\nb", "pw", "pw")).is_err());
        assert!(check_new(&fields(&ok_text, &"x".repeat(NAME_LIMIT + 1), "pw", "pw")).is_err());
        // An existing file is refused with the dedicated message and left alone.
        std::fs::write(&ok, b"keep me")?;
        assert_eq!(
            check_new(&fields(&ok_text, "n", "pw", "pw")).err().as_deref(),
            Some(EXISTS)
        );
        assert_eq!(std::fs::read(&ok)?, b"keep me");
        Ok(())
    }

    #[test]
    fn generated_key_files_are_valid_distinct_and_checked() -> Test {
        let a = new_key_file()?;
        let b = new_key_file()?;
        assert_ne!(a.as_slice(), b.as_slice());
        let text = String::from_utf8(a.to_vec())?;
        assert!(text.contains("<Version>2.0</Version>") && text.contains("Hash=\""));
        // The core reads it as a key file, and a damaged one is refused.
        let creds = |bytes: &[u8]| Credentials {
            password: Some(SecretBytes::new(b"pw".to_vec())),
            key_file: Some(SecretBytes::new(bytes.to_vec())),
        };
        let vault = Vault::create(
            NewVaultSettings {
                name: "k".into(),
                cipher: None,
                kdf: Some(kpz_ffi::KdfSettings::AesKdf { rounds: 100 }),
                compression: None,
            },
            creds(&a),
            1_800_000_000,
        )?;
        let saved = vault.save(SaveOptions::default(), None)?;
        assert!(Vault::open(saved.clone(), creds(&a), None).is_ok());
        assert!(Vault::open(saved.clone(), creds(&b), None).is_err());
        let at = text.find("Hash=\"").ok_or("no hash")? + 6;
        let damaged = format!(
            "{}00000000{}",
            text.get(..at).ok_or("cut")?,
            text.get(at + 8..).ok_or("cut")?
        );
        assert!(Vault::open(saved, creds(damaged.as_bytes()), None).is_err());
        Ok(())
    }

    fn request(d: &Scratch, name: &str, password: &str, key: KeyChoice) -> Request {
        Request {
            path: d.path(name),
            name: "Created Café".into(),
            key: KeyRequest {
                password: (!password.is_empty()).then(|| SecretBytes::new(password.as_bytes().to_vec())),
                key,
            },
        }
    }

    #[test]
    fn a_created_database_reopens_with_its_credentials_only() -> Test {
        let d = Scratch::new()?;
        let token = Arc::new(CancelToken::new());
        let opened = create(request(&d, "a.kdbx", "pa55 測試", KeyChoice::None), token.clone())?;
        assert_eq!(opened.vault.info()?.name.as_deref(), Some("Created Café"));
        assert_eq!(opened.vault.info()?.version_major, 4);
        let loaded = kpz_store::load_bounded(&d.path("a.kdbx"), DB_LIMIT)?;
        assert!(loaded.identity == opened.identity);
        let open = |password: &str| {
            Vault::open(
                loaded.bytes.clone(),
                Credentials {
                    password: Some(SecretBytes::new(password.as_bytes().to_vec())),
                    key_file: None,
                },
                None,
            )
        };
        assert!(open("pa55 測試").is_ok());
        assert!(open("pa55").is_err());
        // The default KDF for new databases applies, and the open vault edits and saves.
        assert!(matches!(
            opened.vault.info()?.kdf,
            kpz_ffi::KdfSettings::Argon2id { .. }
        ));
        assert!(opened.vault.edit_snapshot().is_ok());
        // A second create at the same path never replaces the file.
        let before = std::fs::read(d.path("a.kdbx"))?;
        assert_eq!(
            create(request(&d, "a.kdbx", "other", KeyChoice::None), token).err(),
            Some(EXISTS)
        );
        assert_eq!(std::fs::read(d.path("a.kdbx"))?, before);
        Ok(())
    }

    #[test]
    fn a_created_database_with_a_new_key_file_needs_both() -> Test {
        let d = Scratch::new()?;
        let token = Arc::new(CancelToken::new());
        let key_path = d.path("new.keyx");
        let opened = create(
            request(&d, "k.kdbx", "pw", KeyChoice::Create(key_path.clone())),
            token.clone(),
        )?;
        drop(opened);
        let key_bytes = std::fs::read(&key_path)?;
        let loaded = kpz_store::load_bounded(&d.path("k.kdbx"), DB_LIMIT)?;
        let open = |password: Option<&str>, key: Option<&[u8]>| {
            Vault::open(
                loaded.bytes.clone(),
                Credentials {
                    password: password.map(|p| SecretBytes::new(p.as_bytes().to_vec())),
                    key_file: key.map(|k| SecretBytes::new(k.to_vec())),
                },
                None,
            )
        };
        assert!(open(Some("pw"), Some(&key_bytes)).is_ok());
        assert!(open(Some("pw"), None).is_err());
        assert!(open(None, Some(&key_bytes)).is_err());
        // A key file only database, using the file just made.
        let only = create(
            request(&d, "only.kdbx", "", KeyChoice::Existing(key_path.clone())),
            token.clone(),
        )?;
        assert!(only.vault.info().is_ok());
        // Creating again over the key file is refused and the file stays as it was.
        assert!(
            create(
                request(&d, "again.kdbx", "pw", KeyChoice::Create(key_path.clone())),
                token
            )
            .is_err()
        );
        assert_eq!(std::fs::read(&key_path)?, key_bytes);
        assert!(!d.path("again.kdbx").exists());
        Ok(())
    }
}
