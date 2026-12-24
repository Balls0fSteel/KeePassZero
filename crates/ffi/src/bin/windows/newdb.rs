//! A new database, and a new master key for the open one. The rules and the
//! file work have no Win32 in them, so they run in tests without a desktop; the
//! two forms at the end are the only parts that need one. New files never
//! replace anything: both the database and a new key file go through the
//! store's create-only write after a read-back check.
use super::hwkey;
use super::session::{DB_LIMIT, Opened};
pub use kpz_ffi::desktop::keys::*;
use kpz_ffi::{CancelToken, NewVaultSettings, SaveOptions, Vault};
use kpz_store::StoreError;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::{SystemTime, UNIX_EPOCH};

#[cfg(windows)]
use super::form::{self, Answers, Browse, Item};

pub const EXISTS: &str = "That file already exists. Choose a new name.";
const WRITE_FAILED: &str =
    "Cannot write the new file. Choose a new name in a writable folder on a local drive.";

/// A request to make a new database, already checked.
pub struct Request {
    pub path: PathBuf,
    pub name: String,
    pub key: KeyRequest,
    /// A hardware key that protects the database as well (opened by the form).
    pub hardware: Option<hwkey::Key>,
}

pub struct NewFields<'a> {
    pub path: &'a str,
    pub name: &'a str,
    pub keys: KeyFields<'a>,
    /// The "use a hardware key" box is ticked.
    pub hardware: bool,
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
    let key = check_key(&f.keys, Some(&path), f.hardware)?;
    Ok(Request {
        path,
        name,
        key,
        hardware: None,
    })
}

fn now() -> Result<i64, &'static str> {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs() as i64)
        .map_err(|_| WRITE_FAILED)
}

/// Make the database and write it to its new file. Runs on a worker: the key
/// derivation takes a moment. The file is checked after it is written and is
/// never written over an existing one. The result is the open, unlocked database.
pub fn create(request: Request, token: Arc<CancelToken>) -> Result<Opened, &'static str> {
    let (credentials, _) = credentials(request.key)?;
    let settings = NewVaultSettings {
        name: request.name,
        cipher: None,
        kdf: None,
        compression: None,
    };
    let vault = match &request.hardware {
        Some(key) => Vault::create_with_hardware_key(settings, credentials, key.device.clone(), now()?),
        None => Vault::create(settings, credentials, now()?),
    }
    .map_err(|_| "Cannot create a database with these credentials.")?;
    // A hardware key is asked here, for the first time (a touch may be awaited).
    let bytes = vault
        .save(SaveOptions::default(), Some(token.clone()))
        .map_err(|e| hwkey::describe(&e).unwrap_or("Cannot encrypt the new database."))?;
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
        hardware: a.check(NEW_HW_CHECK),
    }
}

/// Where the hardware key items sit in the New database form.
#[cfg(windows)]
const NEW_HW_CHECK: usize = 7;
/// Where they sit in the Change master key form (the choice, then the slot).
#[cfg(windows)]
const KEY_HW_CHOICE: usize = 5;

#[cfg(windows)]
thread_local! {
    /// Whether the database the Change master key form is for has a hardware key (the form's
    /// check function cannot capture it).
    static HAS_KEY: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

/// What the Change master key form asks to do about a hardware key.
#[derive(Clone)]
pub enum HwPlan {
    /// The database has no key and gets none.
    Nothing,
    /// A hardware key is added.
    Add(hwkey::Key),
    /// The database keeps the key it has (the one this window unlocked it with).
    Keep,
    /// Another key (or slot) takes its place.
    Replace(hwkey::Key),
    /// The database goes on without a key.
    Remove,
}

/// The choices of the hardware drop-down for a database that has a key or has none.
pub fn hw_choices(has_key: bool) -> Vec<String> {
    if has_key {
        vec![
            "Keep the hardware key".into(),
            "Use another hardware key or slot".into(),
            "Remove the hardware key".into(),
        ]
    } else {
        vec!["No hardware key".into(), "Add a hardware key".into()]
    }
}

/// What a drop-down choice means: `Some(true)` needs a key chosen now, `Some(false)` keeps
/// or drops without one, as the tag says.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Wish {
    Nothing,
    Add,
    Keep,
    Replace,
    Remove,
}

pub fn wish_of(has_key: bool, choice: usize) -> Wish {
    match (has_key, choice) {
        (false, 1) => Wish::Add,
        (false, _) => Wish::Nothing,
        (true, 1) => Wish::Replace,
        (true, 2) => Wish::Remove,
        (true, _) => Wish::Keep,
    }
}

impl Wish {
    /// Whether a hardware key protects the database afterwards.
    pub fn keyed_after(self) -> bool {
        matches!(self, Wish::Add | Wish::Keep | Wish::Replace)
    }
    /// Whether the user must pick a key now.
    pub fn needs_new_key(self) -> bool {
        matches!(self, Wish::Add | Wish::Replace)
    }
}

/// Open the single attached key for `slot`, after checking that it is still there. The error
/// is shown to the user as it is.
#[cfg(windows)]
fn open_only(slot: u8) -> Result<hwkey::Key, &'static str> {
    let bus = hwkey::bus();
    let info = hwkey::only_attached_key()?;
    hwkey::Key::open(bus.as_ref(), &info.id, slot)
}

#[cfg(windows)]
fn say(owner: windows_sys::Win32::Foundation::HWND, text: &str, title: windows_sys::core::PCWSTR) {
    use windows_sys::Win32::UI::WindowsAndMessaging::{IDOK, MB_ICONWARNING, MB_OK};
    let wide: Vec<u16> = text.encode_utf16().chain([0]).collect();
    super::modal::message_box(owner, wide.as_ptr(), title, MB_OK | MB_ICONWARNING, IDOK);
}

/// Ask whether to go on, defaulting to No.
#[cfg(windows)]
fn ask_yes(
    owner: windows_sys::Win32::Foundation::HWND,
    text: &str,
    title: windows_sys::core::PCWSTR,
) -> bool {
    use windows_sys::Win32::UI::WindowsAndMessaging::{IDNO, IDYES, MB_DEFBUTTON2, MB_ICONWARNING, MB_YESNO};
    let wide: Vec<u16> = text.encode_utf16().chain([0]).collect();
    super::modal::message_box(
        owner,
        wide.as_ptr(),
        title,
        MB_YESNO | MB_DEFBUTTON2 | MB_ICONWARNING,
        IDNO,
    ) == IDYES
}

/// What the user is told before a hardware key becomes part of a database.
pub fn loss_text(key_alone: bool) -> String {
    let lead = if key_alone {
        "The hardware key will be the only protection: no password and no key file."
    } else {
        "The hardware key will be needed in addition to the password and key file."
    };
    format!("{lead} {} Go on?", hwkey::LOSS_WARNING)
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
    items.push(Item::Check {
        label: "Also protect it with a hardware key (YubiKey, HMAC-SHA1 challenge-response)".into(),
        initial: false,
    });
    items.push(Item::Combo {
        label: "Hardware key slot".into(),
        items: hwkey::SLOT_NAMES.map(String::from).to_vec(),
        selected: 0,
    });
    let answers = form::run(owner, "New database", items, "Create", |a| {
        check_new(&new_fields(a))?;
        if a.check(NEW_HW_CHECK) {
            hwkey::only_attached_key()?;
        }
        Ok(())
    })?;
    let mut request = check_new(&new_fields(&answers)).ok()?;
    if answers.check(NEW_HW_CHECK) {
        let alone = request.key.password.is_none() && request.key.key == KeyChoice::None;
        if !ask_yes(owner, &loss_text(alone), windows_sys::core::w!("Hardware key")) {
            return None;
        }
        match open_only(hwkey::slot_of(answers.choice(NEW_HW_CHECK + 1))) {
            Ok(key) => request.hardware = Some(key),
            Err(text) => {
                say(owner, text, windows_sys::core::w!("Hardware key"));
                return None;
            }
        }
    }
    Some(request)
}

/// A checked new master key and what happens to the hardware key.
pub struct KeyAnswer {
    pub request: KeyRequest,
    pub hardware: HwPlan,
}

/// Ask for a new master key. `has_key`: the open database has a hardware key. `None` on Cancel.
#[cfg(windows)]
pub fn ask_key(owner: windows_sys::Win32::Foundation::HWND, has_key: bool) -> Option<KeyAnswer> {
    let mut items = vec![Item::Note(
        "The database is saved with the new key at once. The previous version stays in Backups. A new key file is created here and must be kept safe: without it the database cannot be opened. A hardware key is asked for a touch here and again when the database is saved."
            .into(),
    )];
    items.extend(key_items("New master password", "Repeat the new password", 3));
    items.push(Item::Combo {
        label: "Hardware key".into(),
        items: hw_choices(has_key),
        selected: 0,
    });
    items.push(Item::Combo {
        label: "Slot of a new hardware key".into(),
        items: hwkey::SLOT_NAMES.map(String::from).to_vec(),
        selected: 0,
    });
    HAS_KEY.set(has_key);
    let wish = |a: &Answers| wish_of(HAS_KEY.get(), a.choice(KEY_HW_CHOICE));
    let answers = form::run(owner, "Change master key", items, "Change", |a| {
        let wish = wish_of(HAS_KEY.get(), a.choice(KEY_HW_CHOICE));
        check_key(&keys_of(a, 1), None, wish.keyed_after())?;
        if wish.needs_new_key() {
            hwkey::only_attached_key()?;
        }
        Ok(())
    })?;
    let wish = wish(&answers);
    let request = check_key(&keys_of(&answers, 1), None, wish.keyed_after()).ok()?;
    let slot = hwkey::slot_of(answers.choice(KEY_HW_CHOICE + 1));
    let hardware = match wish {
        Wish::Nothing => HwPlan::Nothing,
        Wish::Keep => HwPlan::Keep,
        Wish::Remove => HwPlan::Remove,
        Wish::Add | Wish::Replace => {
            let alone = request.password.is_none() && request.key == KeyChoice::None;
            if !ask_yes(owner, &loss_text(alone), windows_sys::core::w!("Hardware key")) {
                return None;
            }
            match open_only(slot) {
                Ok(key) if wish == Wish::Add => HwPlan::Add(key),
                Ok(key) => HwPlan::Replace(key),
                Err(text) => {
                    say(owner, text, windows_sys::core::w!("Hardware key"));
                    return None;
                }
            }
        }
    };
    Some(KeyAnswer { request, hardware })
}

#[cfg(test)]
mod tests {
    use super::*;
    use kpz_ffi::{Credentials, SecretBytes};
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
        assert!(check_key(&keys("a", "b", 0, ""), None, false).is_err());
        assert!(check_key(&keys("", "", 0, ""), None, false).is_err());
        assert!(check_key(&keys("", "", 1, ""), None, false).is_err());
        // A password alone, a key file alone, both.
        assert!(check_key(&keys("pw", "pw", 0, ""), None, false).is_ok());
        let only_key = check_key(&keys("", "", 1, &existing_text), None, false)?;
        assert!(only_key.password.is_none() && only_key.key == KeyChoice::Existing(existing.clone()));
        assert!(check_key(&keys("pw", "pw", 1, &existing_text), None, false).is_ok());
        // A missing or empty key file is refused.
        assert!(
            check_key(
                &keys("pw", "pw", 1, &d.path("none.key").to_string_lossy()),
                None,
                false
            )
            .is_err()
        );
        std::fs::write(d.path("empty.key"), b"")?;
        assert!(
            check_key(
                &keys("pw", "pw", 1, &d.path("empty.key").to_string_lossy()),
                None,
                false
            )
            .is_err()
        );
        // A new key file needs a new name in a folder that exists.
        assert!(check_key(&keys("", "", 2, &fresh_text), None, false).is_ok());
        assert!(check_key(&keys("", "", 2, &existing_text), None, false).is_err());
        assert!(
            check_key(
                &keys("", "", 2, &d.path("no/dir.keyx").to_string_lossy()),
                None,
                false
            )
            .is_err()
        );
        assert!(check_key(&keys("", "", 2, &fresh_text), Some(&fresh), false).is_err());
        assert!(check_key(&keys("pw", "pw", 9, ""), None, false).is_err());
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
                hardware: false,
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

    fn request(d: &Scratch, name: &str, password: &str, key: KeyChoice) -> Request {
        Request {
            path: d.path(name),
            name: "Created Café".into(),
            key: KeyRequest {
                password: (!password.is_empty()).then(|| SecretBytes::new(password.as_bytes().to_vec())),
                key,
            },
            hardware: None,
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
        // The form offers no key derivation numbers, and the defaults are above the floor (D27).
        assert!(kpz_ffi::kdf_settings_weakness(opened.vault.info()?.kdf).is_none());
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

    #[test]
    fn a_hardware_key_makes_the_password_and_key_file_optional_but_not_removing_them_all() -> Test {
        // Without a key a blank master key is refused; with one the key alone is enough.
        assert!(check_key(&keys("", "", 0, ""), None, false).is_err());
        let alone = check_key(&keys("", "", 0, ""), None, true)?;
        assert!(alone.password.is_none() && alone.key == KeyChoice::None);
        // Everything else is still checked with a key.
        assert!(check_key(&keys("a", "b", 0, ""), None, true).is_err());
        assert!(check_key(&keys("", "", 1, ""), None, true).is_err());
        // A new database form with the box ticked needs no password.
        let d = Scratch::new()?;
        let path = d.path("K.kdbx").to_string_lossy().into_owned();
        let fields = |hardware| NewFields {
            path: &path,
            name: "",
            keys: keys("", "", 0, ""),
            hardware,
        };
        assert!(check_new(&fields(false)).is_err());
        assert!(check_new(&fields(true)).is_ok());
        Ok(())
    }

    #[test]
    fn the_hardware_choice_of_the_key_form_means_what_it_says() {
        assert_eq!(wish_of(false, 0), Wish::Nothing);
        assert_eq!(wish_of(false, 1), Wish::Add);
        assert_eq!(wish_of(true, 0), Wish::Keep);
        assert_eq!(wish_of(true, 1), Wish::Replace);
        assert_eq!(wish_of(true, 2), Wish::Remove);
        assert_eq!(hw_choices(false).len(), 2);
        assert_eq!(hw_choices(true).len(), 3);
        for (wish, keyed, new_key) in [
            (Wish::Nothing, false, false),
            (Wish::Add, true, true),
            (Wish::Keep, true, false),
            (Wish::Replace, true, true),
            (Wish::Remove, false, false),
        ] {
            assert_eq!((wish.keyed_after(), wish.needs_new_key()), (keyed, new_key));
        }
    }

    #[test]
    fn the_loss_warning_is_always_said_and_says_more_for_a_key_alone() {
        let alone = loss_text(true);
        let both = loss_text(false);
        for text in [&alone, &both] {
            assert!(text.contains("nobody, including KeePassZero, can open"));
            assert!(text.ends_with("Go on?"));
        }
        assert!(alone.contains("only protection") && !both.contains("only protection"));
    }

    #[test]
    fn a_key_only_database_is_created_with_the_key_and_opens_only_with_it() -> Test {
        use super::super::hwkey::{Key, fake::Fake};
        let d = Scratch::new()?;
        let bus = Fake::one();
        let key = Key::open(bus.as_ref(), "fake-0", 2)?;
        let opened = create(
            Request {
                path: d.path("alone.kdbx"),
                name: "Alone".into(),
                key: KeyRequest {
                    password: None,
                    key: KeyChoice::None,
                },
                hardware: Some(key.clone()),
            },
            Arc::new(CancelToken::new()),
        )?;
        assert!(opened.vault.uses_hardware_key()?);
        let loaded = kpz_store::load_bounded(&d.path("alone.kdbx"), DB_LIMIT)?;
        let none = Credentials {
            password: None,
            key_file: None,
        };
        assert!(Vault::open_with_hardware_key(loaded.bytes.clone(), none, key.device.clone(), None).is_ok());
        // Without the key: nothing opens it, not even with an empty password.
        assert!(
            Vault::open(
                loaded.bytes.clone(),
                Credentials {
                    password: Some(SecretBytes::new(Vec::new())),
                    key_file: None
                },
                None
            )
            .is_err()
        );
        // Creating without the key present fails with the key's own message and writes no file.
        bus.unplug_all();
        let failed = create(
            Request {
                path: d.path("never.kdbx"),
                name: "Never".into(),
                key: KeyRequest {
                    password: None,
                    key: KeyChoice::None,
                },
                hardware: Some(key),
            },
            Arc::new(CancelToken::new()),
        );
        assert!(
            failed
                .err()
                .is_some_and(|t| t.contains("No hardware key answered"))
        );
        assert!(!d.path("never.kdbx").exists());
        Ok(())
    }
}
