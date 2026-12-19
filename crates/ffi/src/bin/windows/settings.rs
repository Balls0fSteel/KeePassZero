//! App settings: one small JSON file, shared by every window of the process.
//!
//! The file holds numbers, switches and database paths. It never holds a
//! password, a key file or anything from inside a database. The recent list
//! shows where databases live; turning "remember recent files" off clears it.
//! A missing, damaged or newer-format file gives the defaults and never stops
//! the app. A file written by a newer version is never overwritten, and keys
//! this version does not know are kept when it saves.
use serde_json::{Map, Value};
use std::{
    fs,
    io::Write,
    path::{Path, PathBuf},
    sync::Mutex,
};

/// The file format this version reads and writes.
pub const VERSION: u64 = 1;
pub const IDLE_DEFAULT: u32 = 5;
pub const IDLE_MIN: u32 = 1;
pub const IDLE_MAX: u32 = 720;
pub const CLIPBOARD_DEFAULT: u32 = 30;
pub const CLIPBOARD_MIN: u32 = 5;
pub const CLIPBOARD_MAX: u32 = 600;
pub const RECENT_MAX: usize = 10;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Settings {
    /// Minutes without input before locking; `None` is an explicit "never".
    pub idle_minutes: Option<u32>,
    pub clipboard_seconds: u32,
    pub lock_on_minimize: bool,
    /// Browser support (M8, D24): one named-pipe server per process while it is on.
    pub browser_support: bool,
    pub remember_recent: bool,
    /// D23: offer Windows Hello unlock after a password unlock (when Hello is set up).
    pub windows_hello: bool,
    /// Database paths, newest first, at most `RECENT_MAX`.
    pub recent: Vec<String>,
    /// D25: the Store edition's guide was shown once (never set by the portable edition).
    pub store_guide_shown: bool,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            idle_minutes: Some(IDLE_DEFAULT),
            clipboard_seconds: CLIPBOARD_DEFAULT,
            lock_on_minimize: true,
            browser_support: false,
            remember_recent: true,
            windows_hello: true,
            recent: Vec::new(),
            store_guide_shown: false,
        }
    }
}

/// What reading the file found.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Origin {
    /// No file yet (or no place to keep one).
    Missing,
    Read,
    /// Not valid JSON, or not an object. The defaults are in use and the old
    /// file is set aside before the first write.
    Damaged,
    /// Written by a newer version. The defaults are in use and the file is
    /// never overwritten.
    Newer,
    /// The file exists but could not be read (another program held it open, a share went
    /// away). The defaults are in use for now and the file is **never overwritten** in this
    /// session: a good file must not be replaced by defaults because of a hiccup.
    Unreadable,
}

pub fn clamp_idle(minutes: u32) -> u32 {
    minutes.clamp(IDLE_MIN, IDLE_MAX)
}

pub fn clamp_clipboard(seconds: u32) -> u32 {
    seconds.clamp(CLIPBOARD_MIN, CLIPBOARD_MAX)
}

fn whole(text: &str) -> Option<u32> {
    let text = text.trim();
    if text.is_empty() || text.len() > 9 || !text.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    text.parse().ok()
}

/// A typed number of minutes, refused outside 1 to 720.
pub fn parse_idle(text: &str) -> Result<u32, String> {
    whole(text)
        .filter(|n| (IDLE_MIN..=IDLE_MAX).contains(n))
        .ok_or_else(|| format!("Lock time must be a whole number of minutes from {IDLE_MIN} to {IDLE_MAX}."))
}

/// A typed number of seconds, refused outside 5 to 600.
pub fn parse_clipboard(text: &str) -> Result<u32, String> {
    whole(text)
        .filter(|n| (CLIPBOARD_MIN..=CLIPBOARD_MAX).contains(n))
        .ok_or_else(|| {
            format!(
                "Clipboard time must be a whole number of seconds from {CLIPBOARD_MIN} to {CLIPBOARD_MAX}."
            )
        })
}

fn same_text(a: &str, b: &str) -> bool {
    a.to_lowercase() == b.to_lowercase()
}

/// A path worth keeping in the list: absolute, no NUL, valid text.
fn recordable(path: &Path) -> Option<String> {
    let text = path.to_str()?;
    (path.is_absolute() && !text.contains('\0') && text.len() < 32768).then(|| text.to_owned())
}

impl Settings {
    /// Put `path` first. Does nothing when recent files are switched off.
    /// The same path in another spelling of case is moved, not repeated.
    /// Only database paths belong here, never key files.
    pub fn record_recent(&mut self, path: &Path) {
        if !self.remember_recent {
            return;
        }
        let Some(text) = recordable(path) else { return };
        self.recent.retain(|p| !same_text(p, &text));
        self.recent.insert(0, text);
        self.recent.truncate(RECENT_MAX);
    }

    pub fn forget_recent(&mut self, path: &str) {
        self.recent.retain(|p| !same_text(p, path));
    }

    pub fn clear_recent(&mut self) {
        self.recent.clear();
    }

    /// Switch the list on or off. Off clears it.
    pub fn set_remember_recent(&mut self, on: bool) {
        self.remember_recent = on;
        if !on {
            self.recent.clear();
        }
    }

    fn apply(&mut self, map: &Map<String, Value>) {
        match map.get("idle_lock_minutes") {
            Some(Value::Null) => self.idle_minutes = None,
            Some(v) => {
                if let Some(n) = v.as_u64() {
                    self.idle_minutes = Some(clamp_idle(u32::try_from(n).unwrap_or(IDLE_MAX)));
                }
            }
            None => {}
        }
        if let Some(n) = map.get("clipboard_clear_seconds").and_then(Value::as_u64) {
            self.clipboard_seconds = clamp_clipboard(u32::try_from(n).unwrap_or(CLIPBOARD_MAX));
        }
        if let Some(b) = map.get("lock_on_minimize").and_then(Value::as_bool) {
            self.lock_on_minimize = b;
        }
        if let Some(b) = map.get("browser_support").and_then(Value::as_bool) {
            self.browser_support = b;
        }
        if let Some(b) = map.get("remember_recent").and_then(Value::as_bool) {
            self.remember_recent = b;
        }
        if let Some(b) = map.get("windows_hello").and_then(Value::as_bool) {
            self.windows_hello = b;
        }
        if let Some(b) = map.get("store_guide_shown").and_then(Value::as_bool) {
            self.store_guide_shown = b;
        }
        if let Some(Value::Array(items)) = map.get("recent_files")
            && self.remember_recent
        {
            for text in items.iter().filter_map(Value::as_str) {
                if let Some(text) = recordable(Path::new(text))
                    && self.recent.len() < RECENT_MAX
                    && !self.recent.iter().any(|p| same_text(p, &text))
                {
                    self.recent.push(text);
                }
            }
        }
    }

    fn to_map(&self, mut extra: Map<String, Value>) -> Map<String, Value> {
        extra.insert("version".into(), VERSION.into());
        extra.insert(
            "idle_lock_minutes".into(),
            self.idle_minutes.map_or(Value::Null, Value::from),
        );
        extra.insert("clipboard_clear_seconds".into(), self.clipboard_seconds.into());
        extra.insert("lock_on_minimize".into(), self.lock_on_minimize.into());
        extra.insert("browser_support".into(), self.browser_support.into());
        extra.insert("remember_recent".into(), self.remember_recent.into());
        extra.insert("windows_hello".into(), self.windows_hello.into());
        extra.insert("store_guide_shown".into(), self.store_guide_shown.into());
        extra.insert(
            "recent_files".into(),
            Value::Array(self.recent.iter().cloned().map(Value::from).collect()),
        );
        extra
    }
}

/// The settings plus what is needed to write them back safely.
pub struct Store {
    pub settings: Settings,
    path: Option<PathBuf>,
    origin: Origin,
    /// Keys of the file this version does not know, kept on save.
    extra: Map<String, Value>,
}

const KNOWN: [&str; 8] = [
    "version",
    "idle_lock_minutes",
    "clipboard_clear_seconds",
    "lock_on_minimize",
    "browser_support",
    "remember_recent",
    "windows_hello",
    "recent_files",
];

impl Store {
    pub fn memory() -> Self {
        Self {
            settings: Settings::default(),
            path: None,
            origin: Origin::Missing,
            extra: Map::new(),
        }
    }

    /// Read `path`. Never fails: problems give the defaults.
    pub fn load(path: PathBuf) -> Self {
        let mut store = Self::memory();
        // A scanner or sync client can hold the file for a moment: try a few times.
        store.origin = match super::retry::with("settings", || fs::read(&path)) {
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Origin::Missing,
            Err(_) => Origin::Unreadable,
            Ok(bytes) if bytes.len() > 1 << 20 => Origin::Damaged,
            Ok(bytes) => match serde_json::from_slice::<Value>(&bytes) {
                Ok(Value::Object(map)) => match map.get("version") {
                    None => store.read(map),
                    Some(v) if v.as_u64() == Some(VERSION) => store.read(map),
                    Some(_) => Origin::Newer,
                },
                _ => Origin::Damaged,
            },
        };
        store.path = Some(path);
        store
    }

    fn read(&mut self, map: Map<String, Value>) -> Origin {
        self.settings.apply(&map);
        self.extra = map
            .into_iter()
            .filter(|(k, _)| !KNOWN.contains(&k.as_str()))
            .collect();
        Origin::Read
    }

    pub fn origin(&self) -> Origin {
        self.origin
    }

    /// Write the file: a temporary file in the same folder, flushed, then
    /// renamed over the old one. A newer-format file is left alone.
    pub fn save(&mut self) -> Result<(), &'static str> {
        let Some(path) = self.path.clone() else {
            return Ok(());
        };
        if self.origin == Origin::Newer {
            return Err("Settings were saved by a newer version and are left unchanged.");
        }
        if self.origin == Origin::Unreadable {
            return Err("The settings file could not be read and is left unchanged.");
        }
        let text = serde_json::to_vec_pretty(&Value::Object(self.settings.to_map(self.extra.clone())))
            .map_err(|_| SAVE_FAILED)?;
        write_atomic(&path, &text).map_err(|_| SAVE_FAILED)?;
        self.origin = Origin::Read;
        Ok(())
    }

    /// Keep a damaged file under another name before it is replaced.
    fn set_aside(&self, path: &Path) {
        if self.origin == Origin::Damaged {
            let _ = fs::rename(path, path.with_extension("json.damaged"));
        }
    }
}

const SAVE_FAILED: &str = "Cannot save the settings file.";

fn write_atomic(path: &Path, bytes: &[u8]) -> std::io::Result<()> {
    let dir = path.parent().ok_or(std::io::ErrorKind::InvalidInput)?;
    fs::create_dir_all(dir)?;
    let mut nonce = [0u8; 4];
    let _ = getrandom::fill(&mut nonce);
    let temp = dir.join(format!(
        ".settings-{}-{:08x}.tmp",
        std::process::id(),
        u32::from_be_bytes(nonce)
    ));
    let result = (|| {
        let mut file = fs::File::create_new(&temp)?;
        file.write_all(bytes)?;
        file.sync_all()?;
        drop(file);
        fs::rename(&temp, path)
    })();
    if result.is_err() {
        let _ = fs::remove_file(&temp);
    }
    result
}

/// `%APPDATA%\KeePassZero\settings.json`.
pub fn default_path() -> Option<PathBuf> {
    let base = std::env::var_os("APPDATA").filter(|v| !v.is_empty())?;
    Some(PathBuf::from(base).join("KeePassZero").join("settings.json"))
}

// The process-wide settings. Every window reads the same values.
static STATE: Mutex<Option<Store>> = Mutex::new(None);

fn with<R>(f: impl FnOnce(&mut Store) -> R) -> R {
    let mut guard = STATE.lock().unwrap_or_else(|e| e.into_inner());
    f(guard.get_or_insert_with(Store::memory))
}

/// Read the settings file once at start. Without it, settings stay in memory.
pub fn init(path: Option<PathBuf>) {
    let store = path.map_or_else(Store::memory, Store::load);
    *STATE.lock().unwrap_or_else(|e| e.into_inner()) = Some(store);
}

pub fn current() -> Settings {
    with(|s| s.settings.clone())
}

pub fn origin() -> Origin {
    with(|s| s.origin())
}

/// Change the shared settings and write them. The change stays in memory
/// even when the write fails, and the error says so.
pub fn update(change: impl FnOnce(&mut Settings)) -> Result<(), &'static str> {
    with(|store| {
        change(&mut store.settings);
        if store.origin == Origin::Damaged
            && let Some(path) = store.path.clone()
        {
            store.set_aside(&path);
        }
        store.save()
    })
}

#[cfg(all(windows, test))]
pub(crate) use dialog::browser_item;
#[cfg(windows)]
pub use dialog::edit;

#[cfg(windows)]
mod dialog {
    use super::{Settings, parse_clipboard, parse_idle};
    use crate::form::{self, Answers, Item};
    use windows_sys::Win32::Foundation::HWND;

    /// The Browser support switch; in the Store edition a greyed-out line that says why.
    pub(crate) fn browser_item(packaged: bool, initial: bool) -> Item {
        if packaged {
            Item::Unavailable(crate::edition::BROWSER_UNAVAILABLE.into())
        } else {
            Item::Check {
                label: "Browser support (lets the KeePassXC-Browser extension use the open database; see File > Browser integration)"
                    .into(),
                initial,
            }
        }
    }

    fn check(a: &Answers) -> Result<(), String> {
        if !a.check(2) {
            parse_idle(a.text(1))?;
        }
        parse_clipboard(a.text(3)).map(|_| ())
    }

    /// The Settings form. `Some` is the new values (the recent list is kept
    /// or cleared by the caller's rules); `None` on Cancel.
    pub fn edit(owner: HWND, now: &Settings) -> Option<Settings> {
        let note = if super::origin() == super::Origin::Newer {
            "The settings file was written by a newer version. Changes apply to the open windows only \
             and are not saved."
        } else if super::origin() == super::Origin::Unreadable {
            "The settings file could not be read. Changes apply to the open windows only and are not \
             saved. Restart to try again."
        } else {
            "Changes apply to every open window. Locking when the Windows session locks, \
             disconnects or suspends is always on."
        };
        let items = vec![
            Item::Note(note.into()),
            Item::Edit {
                label: "Lock after this many minutes without input (1 to 720)".into(),
                initial: now.idle_minutes.unwrap_or(super::IDLE_DEFAULT).to_string(),
                masked: false,
                browse: None,
            },
            Item::Check {
                label: "Never lock because of inactivity (not recommended)".into(),
                initial: now.idle_minutes.is_none(),
            },
            Item::Edit {
                label: "Clear a copied value after this many seconds (5 to 600)".into(),
                initial: now.clipboard_seconds.to_string(),
                masked: false,
                browse: None,
            },
            Item::Check {
                label: "Lock when the window is minimized".into(),
                initial: now.lock_on_minimize,
            },
            Item::Check {
                label: "Remember recent database files (their locations are kept in settings.json)".into(),
                initial: now.remember_recent,
            },
            browser_item(crate::edition::packaged(), now.browser_support),
            Item::Check {
                label: "Unlock with Windows Hello after a password unlock (kept on this PC for 7 days)"
                    .into(),
                initial: now.windows_hello,
            },
        ];
        let answers = form::run(owner, "Settings", items, "Save", check)?;
        let mut next = now.clone();
        next.idle_minutes = if answers.check(2) {
            None
        } else {
            parse_idle(answers.text(1)).ok()
        };
        next.clipboard_seconds = parse_clipboard(answers.text(3)).ok()?;
        next.lock_on_minimize = answers.check(4);
        next.set_remember_recent(answers.check(5));
        next.browser_support = !crate::edition::packaged() && answers.check(6);
        next.windows_hello = answers.check(7);
        Some(next)
    }
}

#[cfg(test)]
#[allow(clippy::indexing_slicing)]
mod tests {
    use super::*;

    type Test = Result<(), Box<dyn std::error::Error>>;

    struct Dir(PathBuf);
    impl Drop for Dir {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }
    fn dir() -> Result<Dir, Box<dyn std::error::Error>> {
        let mut nonce = [0u8; 8];
        getrandom::fill(&mut nonce).map_err(|_| "randomness")?;
        let path = std::env::temp_dir().join(format!("kpz-settings-{:016x}", u64::from_be_bytes(nonce)));
        fs::create_dir(&path)?;
        Ok(Dir(path))
    }

    fn abs(name: &str) -> PathBuf {
        std::env::temp_dir().join(name)
    }

    #[test]
    fn defaults_are_the_documented_ones() {
        let s = Settings::default();
        assert_eq!(s.idle_minutes, Some(5));
        assert_eq!(s.clipboard_seconds, 30);
        assert!(s.lock_on_minimize && s.remember_recent && !s.browser_support);
        assert!(s.windows_hello);
        assert!(s.recent.is_empty());
    }

    #[test]
    fn an_unreadable_file_is_never_replaced_by_defaults() -> Test {
        let d = dir()?;
        let path = d.0.join("settings.json");
        let mut good = Store::memory();
        good.settings.clipboard_seconds = 45;
        good.path = Some(path.clone());
        good.save()?;
        // A file that exists but cannot be read as a file: a folder stands in for a share
        // that fails (a reading error that is not "not found" and lasts).
        let blocked = d.0.join("blocked.json");
        fs::create_dir(&blocked)?;
        let mut store = Store::load(blocked.clone());
        assert_eq!(store.origin(), Origin::Unreadable);
        assert_eq!(store.settings, Settings::default());
        store.settings.lock_on_minimize = false;
        assert!(store.save().is_err(), "the first save must not overwrite it");
        assert!(blocked.is_dir(), "left untouched");
        // The good file still loads, and a missing one is still just missing.
        assert_eq!(Store::load(path).settings.clipboard_seconds, 45);
        assert_eq!(Store::load(d.0.join("none.json")).origin(), Origin::Missing);
        Ok(())
    }

    #[test]
    fn missing_damaged_and_empty_files_give_defaults() -> Test {
        let d = dir()?;
        let path = d.0.join("settings.json");
        let store = Store::load(path.clone());
        assert_eq!(store.origin(), Origin::Missing);
        assert_eq!(store.settings, Settings::default());
        for bad in [&b"{ not json"[..], b"", b"[1,2]", b"\"text\"", b"\xff\xfe\x00"] {
            fs::write(&path, bad)?;
            let store = Store::load(path.clone());
            assert_eq!(store.origin(), Origin::Damaged);
            assert_eq!(store.settings, Settings::default());
        }
        Ok(())
    }

    #[test]
    fn save_and_load_round_trip() -> Test {
        let d = dir()?;
        let path = d.0.join("sub").join("settings.json");
        let mut store = Store::load(path.clone());
        store.settings.idle_minutes = None;
        store.settings.clipboard_seconds = 12;
        store.settings.lock_on_minimize = false;
        store.settings.browser_support = true;
        store.settings.windows_hello = false;
        store.settings.record_recent(&abs("a.kdbx"));
        store.save()?;
        let back = Store::load(path);
        assert_eq!(back.origin(), Origin::Read);
        assert_eq!(back.settings, store.settings);
        assert_eq!(back.settings.idle_minutes, None);
        assert!(!back.settings.windows_hello);
        Ok(())
    }

    #[test]
    fn values_are_clamped_and_wrong_types_keep_defaults() -> Test {
        let d = dir()?;
        let path = d.0.join("s.json");
        fs::write(
            &path,
            br#"{"version":1,"idle_lock_minutes":99999,"clipboard_clear_seconds":1,
               "lock_on_minimize":"yes","browser_support":3,"remember_recent":null,"windows_hello":"on"}"#,
        )?;
        let s = Store::load(path.clone()).settings;
        assert_eq!(s.idle_minutes, Some(IDLE_MAX));
        assert_eq!(s.clipboard_seconds, CLIPBOARD_MIN);
        assert!(s.lock_on_minimize && !s.browser_support && s.remember_recent && s.windows_hello);
        fs::write(
            &path,
            br#"{"idle_lock_minutes":0,"clipboard_clear_seconds":4000000000000}"#,
        )?;
        let s = Store::load(path.clone()).settings;
        assert_eq!(s.idle_minutes, Some(IDLE_MIN));
        assert_eq!(s.clipboard_seconds, CLIPBOARD_MAX);
        // A string where a number belongs keeps the default, "never" is only an explicit null.
        fs::write(&path, br#"{"idle_lock_minutes":"never"}"#)?;
        assert_eq!(Store::load(path).settings.idle_minutes, Some(IDLE_DEFAULT));
        Ok(())
    }

    #[test]
    fn newer_version_gives_defaults_and_is_never_overwritten() -> Test {
        let d = dir()?;
        let path = d.0.join("settings.json");
        let text = br#"{"version":2,"idle_lock_minutes":9,"future":{"a":1}}"#;
        fs::write(&path, text)?;
        let mut store = Store::load(path.clone());
        assert_eq!(store.origin(), Origin::Newer);
        assert_eq!(store.settings, Settings::default());
        store.settings.lock_on_minimize = false;
        assert!(store.save().is_err());
        assert_eq!(fs::read(&path)?, text);
        for odd in [
            &br#"{"version":"1"}"#[..],
            br#"{"version":0}"#,
            br#"{"version":-1}"#,
        ] {
            fs::write(&path, odd)?;
            assert_eq!(Store::load(path.clone()).origin(), Origin::Newer);
        }
        Ok(())
    }

    #[test]
    fn unknown_keys_survive_a_save() -> Test {
        let d = dir()?;
        let path = d.0.join("settings.json");
        fs::write(
            &path,
            br#"{"version":1,"lock_on_minimize":false,"later_feature":{"x":[1,2]},"zzz":"keep"}"#,
        )?;
        let mut store = Store::load(path.clone());
        assert!(!store.settings.lock_on_minimize);
        store.settings.clipboard_seconds = 45;
        store.save()?;
        let value: Value = serde_json::from_slice(&fs::read(&path)?)?;
        assert_eq!(value["later_feature"]["x"][1], 2);
        assert_eq!(value["zzz"], "keep");
        assert_eq!(value["clipboard_clear_seconds"], 45);
        assert_eq!(value["version"], 1);
        Ok(())
    }

    #[test]
    fn the_store_guide_flag_round_trips_and_keeps_other_keys() -> Test {
        let d = dir()?;
        let path = d.0.join("settings.json");
        fs::write(&path, br#"{"version":1,"zzz":"keep"}"#)?;
        let mut store = Store::load(path.clone());
        assert!(!store.settings.store_guide_shown);
        store.settings.store_guide_shown = true;
        store.save()?;
        let value: Value = serde_json::from_slice(&fs::read(&path)?)?;
        assert_eq!(value["store_guide_shown"], true);
        assert_eq!(value["zzz"], "keep");
        assert!(Store::load(path).settings.store_guide_shown);
        Ok(())
    }

    #[test]
    fn write_is_atomic_and_leaves_no_temporary_file() -> Test {
        let d = dir()?;
        let path = d.0.join("settings.json");
        let mut store = Store::load(path.clone());
        store.save()?;
        store.settings.clipboard_seconds = 60;
        store.save()?;
        let names: Vec<_> = fs::read_dir(&d.0)?
            .flatten()
            .map(|e| e.file_name().to_string_lossy().into_owned())
            .collect();
        assert_eq!(names, vec!["settings.json".to_owned()]);
        // A target that is a folder cannot be replaced: the old state stays, no temp file is left.
        let blocked = d.0.join("blocked");
        fs::create_dir(&blocked)?;
        assert!(write_atomic(&blocked, b"{}").is_err());
        assert_eq!(fs::read_dir(&d.0)?.flatten().count(), 2);
        Ok(())
    }

    #[test]
    fn a_damaged_file_is_set_aside_by_the_shared_update() -> Test {
        let d = dir()?;
        let path = d.0.join("settings.json");
        fs::write(&path, b"{broken")?;
        let mut store = Store::load(path.clone());
        store.set_aside(&path);
        store.settings.lock_on_minimize = false;
        store.save()?;
        assert_eq!(fs::read(path.with_extension("json.damaged"))?, b"{broken");
        assert!(!Store::load(path).settings.lock_on_minimize);
        Ok(())
    }

    #[test]
    fn recent_list_rules() {
        let mut s = Settings::default();
        s.record_recent(&abs("one.kdbx"));
        s.record_recent(&abs("two.kdbx"));
        s.record_recent(&abs("ONE.kdbx"));
        assert_eq!(s.recent.len(), 2);
        assert!(s.recent.first().is_some_and(|p| p.ends_with("ONE.kdbx")));
        // Relative paths and NUL are never recorded.
        s.record_recent(Path::new("relative.kdbx"));
        s.record_recent(Path::new("/tmp/a\0b.kdbx"));
        assert_eq!(s.recent.len(), 2);
        for i in 0..20 {
            s.record_recent(&abs(&format!("db{i}.kdbx")));
        }
        assert_eq!(s.recent.len(), RECENT_MAX);
        assert!(s.recent.first().is_some_and(|p| p.ends_with("db19.kdbx")));
        let gone = s.recent.get(3).cloned().unwrap_or_default();
        s.forget_recent(&gone);
        assert_eq!(s.recent.len(), RECENT_MAX - 1);
        s.clear_recent();
        assert!(s.recent.is_empty());
    }

    #[test]
    fn switching_recent_off_clears_and_stops_recording() {
        let mut s = Settings::default();
        s.record_recent(&abs("a.kdbx"));
        s.set_remember_recent(false);
        assert!(s.recent.is_empty());
        s.record_recent(&abs("b.kdbx"));
        assert!(s.recent.is_empty());
        s.set_remember_recent(true);
        s.record_recent(&abs("b.kdbx"));
        assert_eq!(s.recent.len(), 1);
    }

    #[test]
    fn loaded_recent_list_is_cleaned() -> Test {
        let d = dir()?;
        let path = d.0.join("s.json");
        let a = abs("a.kdbx").to_string_lossy().into_owned();
        let b = abs("b.kdbx").to_string_lossy().into_owned();
        let many: Vec<String> = (0..30)
            .map(|i| abs(&format!("m{i}.kdbx")).to_string_lossy().into_owned())
            .collect();
        let mut list = vec![
            serde_json::json!(a),
            serde_json::json!("relative.kdbx"),
            serde_json::json!(5),
            serde_json::json!(a.to_uppercase()),
            serde_json::json!(b),
        ];
        list.extend(many.iter().map(|m| serde_json::json!(m)));
        let value = serde_json::json!({"version": 1, "recent_files": list});
        fs::write(&path, serde_json::to_vec(&value)?)?;
        let s = Store::load(path.clone()).settings;
        assert_eq!(s.recent.len(), RECENT_MAX);
        assert_eq!(s.recent.first(), Some(&a));
        assert_eq!(s.recent.get(1), Some(&b));
        assert!(s.recent.iter().all(|p| Path::new(p).is_absolute()));
        // Off in the file: whatever list it holds is dropped.
        let value = serde_json::json!({"remember_recent": false, "recent_files": [a]});
        fs::write(&path, serde_json::to_vec(&value)?)?;
        assert!(Store::load(path).settings.recent.is_empty());
        Ok(())
    }

    #[test]
    fn typed_numbers_are_checked() {
        assert_eq!(parse_idle(" 15 "), Ok(15));
        assert!(parse_idle("0").is_err() && parse_idle("721").is_err());
        assert!(parse_idle("").is_err() && parse_idle("-3").is_err() && parse_idle("1.5").is_err());
        assert!(parse_idle("99999999999999").is_err());
        assert_eq!(parse_clipboard("5"), Ok(5));
        assert!(parse_clipboard("4").is_err() && parse_clipboard("601").is_err());
    }
}
