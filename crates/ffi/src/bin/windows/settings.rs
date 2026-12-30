//! App settings: one small JSON file, shared by every window of the process.
//!
//! The file holds preferences, database paths and opaque view IDs. It never
//! holds passwords, key files, searches, group names or entry fields. The recent list
//! shows where databases live; turning "remember recent files" off clears it.
//! A missing, damaged or newer-format file gives the defaults and never stops
//! the app. A file written by a newer version is never overwritten, and keys
//! this version does not know are kept when it saves.
use super::listing::Sort;
use kpz_ffi::desktop::looks::{BACKUPS_DEFAULT, BACKUPS_MAX, BACKUPS_MIN, clamp_backups};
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
/// Most databases the "reopen" list keeps.
pub const OPEN_MAX: usize = 10;
/// Most databases whose hardware-key choice is remembered.
pub const KEYED_MAX: usize = 50;

/// What the app does at start (the "At start" setting).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum AtStart {
    /// One window with the recent files list (today's behaviour).
    #[default]
    Recent,
    /// One locked window per database that was open when the app last closed.
    Reopen,
}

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
    /// Path, group ID and entry ID. Empty IDs mean all entries or no selection.
    positions: Vec<(String, String, String)>,
    /// D25: the Store edition's guide was shown once (never set by the portable edition).
    pub store_guide_shown: bool,
    /// What happens at start. `Reopen` needs `remember_recent`.
    pub at_start: AtStart,
    /// Database paths (never key files) of the windows open at the last close,
    /// kept only while `at_start` is `Reopen`.
    pub reopen: Vec<String>,
    /// Databases the user unlocked with a hardware key, newest first, with the slot (1 or 2)
    /// that held the secret. Only a path and a number: never a response, a challenge or a
    /// device name. Kept only while `remember_recent` is on.
    pub hardware_keys: Vec<(String, u8)>,
    /// The order of the entry list, and whether it is turned around.
    pub sort: Sort,
    pub sort_reversed: bool,
    /// The entries as a table with columns, not as a list.
    pub table: bool,
    /// How many earlier versions of a database a save keeps.
    pub backups: u32,
    /// Whether the search box also looks in protected fields.
    pub search_hidden: bool,
    /// Closing the last window hides it behind an icon beside the clock, and whether the user was
    /// told so. The start with Windows is not here: the registry has it.
    pub keep_running: bool,
    pub keep_running_told: bool,
    /// D46: an installed copy may ask the website once a day for a newer version, and whether
    /// the user was asked for that.
    pub update_check: bool,
    pub update_asked: bool,
    /// When it last looked, in seconds since 1970, and the version the user was last told about.
    pub update_last: u64,
    pub update_seen: Option<String>,
    /// The version whose setup program was started when the app last closed.
    pub update_installing: Option<String>,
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
            positions: Vec::new(),
            store_guide_shown: false,
            at_start: AtStart::Recent,
            reopen: Vec::new(),
            hardware_keys: Vec::new(),
            sort: Sort::default(),
            sort_reversed: false,
            table: false,
            backups: BACKUPS_DEFAULT,
            search_hidden: false,
            keep_running: false,
            keep_running_told: false,
            update_check: false,
            update_asked: false,
            update_last: 0,
            update_seen: None,
            update_installing: None,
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

/// A typed number of backups, refused outside 1 to 100.
pub fn parse_backups(text: &str) -> Result<u32, String> {
    whole(text)
        .filter(|n| (BACKUPS_MIN..=BACKUPS_MAX).contains(n))
        .ok_or_else(|| format!("Backups to keep must be a whole number from {BACKUPS_MIN} to {BACKUPS_MAX}."))
}

fn same_text(a: &str, b: &str) -> bool {
    a.to_lowercase() == b.to_lowercase()
}

/// A path worth keeping in the list: absolute, no NUL, valid text.
fn recordable(path: &Path) -> Option<String> {
    let text = path.to_str()?;
    (path.is_absolute() && !text.contains('\0') && text.len() < 32768).then(|| text.to_owned())
}

/// Whether `path` names a network location (UNC, `\\?\UNC\`, `\\.\` devices, WebDAV). The app
/// never probes such a path on its own at start: even a "does it exist" test connects to the
/// host (D1) and can wait for a network time-out (R16). Local drive paths, `\\?\C:\...`
/// included, are not remote.
pub fn is_remote(path: &Path) -> bool {
    let Some(text) = path.to_str() else {
        return true;
    };
    let lower = text.to_ascii_lowercase();
    if lower.contains("@ssl") || lower.contains("davwwwroot") {
        return true;
    }
    let slashes = |t: &str| t.starts_with("\\\\") || t.starts_with("//");
    if let Some(rest) = lower.strip_prefix("\\\\?\\") {
        let mut chars = rest.chars();
        let drive = chars.next().is_some_and(|c| c.is_ascii_alphabetic()) && chars.next() == Some(':');
        return !drive;
    }
    slashes(&lower)
}

/// Which of `paths` exist as files, found on a worker the caller waits for at most `cap`.
/// A drive that does not answer cannot freeze the window: what was not confirmed in time is
/// not in the answer (R16). No path is probed on the calling thread.
pub fn files_within(paths: Vec<PathBuf>, cap: std::time::Duration) -> Vec<PathBuf> {
    let (tx, rx) = std::sync::mpsc::channel();
    let started = std::thread::Builder::new().name("exists".into()).spawn(move || {
        for path in paths {
            if path.is_file() && tx.send(path).is_err() {
                return;
            }
        }
    });
    let mut found = Vec::new();
    if started.is_err() {
        return found;
    }
    let end = std::time::Instant::now() + cap;
    while let Some(left) = end.checked_duration_since(std::time::Instant::now()) {
        match rx.recv_timeout(left) {
            Ok(path) => found.push(path),
            Err(_) => break,
        }
    }
    found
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
        self.prune_recent_state();
    }

    /// The hardware-key memory lives and dies with the recent list: a path that is not in it
    /// is forgotten (R19).
    fn prune_recent_state(&mut self) {
        let recent = &self.recent;
        self.positions
            .retain(|(p, _, _)| recent.iter().any(|r| same_text(r, p)));
        self.hardware_keys
            .retain(|(p, _)| recent.iter().any(|r| same_text(r, p)));
    }

    pub fn position(&self, path: &Path) -> Option<(&str, &str)> {
        let path = path.to_str()?;
        self.positions
            .iter()
            .find(|(p, _, _)| same_text(p, path))
            .map(|(_, g, e)| (g.as_str(), e.as_str()))
    }

    pub fn record_position(&mut self, path: &Path, group: &str, entry: &str) {
        let Some(text) = path.to_str() else { return };
        if !self.remember_recent || !self.recent.iter().any(|r| same_text(r, text)) {
            return;
        }
        self.positions.retain(|(p, _, _)| !same_text(p, text));
        self.positions
            .push((text.to_owned(), group.to_owned(), entry.to_owned()));
    }

    pub fn forget_recent(&mut self, path: &str) {
        self.recent.retain(|p| !same_text(p, path));
        self.positions.retain(|(p, _, _)| !same_text(p, path));
        self.hardware_keys.retain(|(p, _)| !same_text(p, path));
    }

    pub fn clear_recent(&mut self) {
        self.recent.clear();
        self.positions.clear();
        self.hardware_keys.clear();
    }

    /// Remember that `path` is unlocked with the key in `slot` (1 or 2), or, with `None`,
    /// that it no longer is. Does nothing when recent files are switched off.
    pub fn record_hardware_key(&mut self, path: &Path, slot: Option<u8>) {
        if !self.remember_recent {
            return;
        }
        let Some(text) = recordable(path) else { return };
        self.hardware_keys.retain(|(p, _)| !same_text(p, &text));
        // Only a database that is in the recent list (a recovery copy never is).
        if !self.recent.iter().any(|r| same_text(r, &text)) {
            return;
        }
        if let Some(slot) = slot.filter(|s| matches!(s, 1 | 2)) {
            self.hardware_keys.insert(0, (text, slot));
            self.hardware_keys.truncate(KEYED_MAX);
        }
    }

    /// The slot remembered for `path`, when it was last unlocked with a hardware key.
    pub fn hardware_key_slot(&self, path: &Path) -> Option<u8> {
        let text = path.to_str()?;
        self.hardware_keys
            .iter()
            .find(|(p, _)| same_text(p, text))
            .map(|(_, slot)| *slot)
    }

    /// Switch the list on or off. Off clears it, and with it the reopen choice and list.
    pub fn set_remember_recent(&mut self, on: bool) {
        self.remember_recent = on;
        if !on {
            self.clear_recent();
            self.set_at_start(AtStart::Recent);
        }
    }

    /// Choose the start-up behaviour. `Reopen` is refused while recent files are off.
    /// Leaving `Reopen` forgets the list.
    pub fn set_at_start(&mut self, choice: AtStart) {
        self.at_start = if self.remember_recent {
            choice
        } else {
            AtStart::Recent
        };
        if self.at_start != AtStart::Reopen {
            self.reopen.clear();
        }
    }

    /// Whether the reopen choice can be used at all.
    pub fn can_reopen(&self) -> bool {
        self.remember_recent
    }

    /// Record the database paths of the windows now open, in window order. Does nothing
    /// (and keeps nothing) unless the choice is `Reopen`. Returns whether the list changed.
    #[cfg(test)]
    pub fn record_open(&mut self, paths: &[PathBuf]) -> bool {
        self.record_open_except(paths, None)
    }

    /// As [`Self::record_open`], without the recovery copies under `recovery` (the backups
    /// folder): a pending copy is not a database to reopen as if it were one (R17).
    pub fn record_open_except(&mut self, paths: &[PathBuf], recovery: Option<&Path>) -> bool {
        let mut list: Vec<String> = Vec::new();
        if self.at_start == AtStart::Reopen && self.remember_recent {
            for text in paths
                .iter()
                .filter(|p| !recovery.is_some_and(|r| p.starts_with(r)))
                .filter_map(|p| recordable(p))
            {
                if list.len() < OPEN_MAX && !list.iter().any(|p| same_text(p, &text)) {
                    list.push(text);
                }
            }
        }
        let changed = list != self.reopen;
        self.reopen = list;
        changed
    }

    /// The saved reopen paths that are local (the only ones `exists` should be asked about,
    /// and at start only off the UI thread: see [`files_within`]).
    pub fn reopen_candidates(&self) -> Vec<PathBuf> {
        if self.at_start != AtStart::Reopen || !self.remember_recent {
            return Vec::new();
        }
        self.reopen
            .iter()
            .map(PathBuf::from)
            .filter(|p| !is_remote(p))
            .collect()
    }

    /// How many saved reopen paths are network locations, which start-up never connects to.
    pub fn remote_reopen_count(&self) -> usize {
        if self.at_start != AtStart::Reopen || !self.remember_recent {
            return 0;
        }
        self.reopen.iter().filter(|p| is_remote(Path::new(p))).count()
    }

    /// The databases to reopen at start: the saved list without the files `exists` denies and
    /// without network locations (shown as missing, never contacted: D1). Missing ones are
    /// dropped from the list quietly. Empty unless the choice is `Reopen`.
    pub fn take_reopen(&mut self, exists: impl Fn(&Path) -> bool) -> Vec<PathBuf> {
        if self.at_start != AtStart::Reopen || !self.remember_recent {
            self.reopen.clear();
            return Vec::new();
        }
        self.reopen
            .retain(|p| !is_remote(Path::new(p)) && exists(Path::new(p)));
        self.reopen.iter().map(PathBuf::from).collect()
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
        if let Some(sort) = map
            .get("entry_sort")
            .and_then(Value::as_str)
            .and_then(Sort::from_key)
        {
            self.sort = sort;
        }
        if let Some(b) = map.get("entry_sort_reversed").and_then(Value::as_bool) {
            self.sort_reversed = b;
        }
        if let Some(b) = map.get("entry_table").and_then(Value::as_bool) {
            self.table = b;
        }
        // Anything but a number keeps the default; no number turns backups off.
        if let Some(n) = map.get("backups_to_keep").and_then(Value::as_u64) {
            self.backups = clamp_backups(u32::try_from(n).unwrap_or(BACKUPS_MAX));
        }
        if let Some(b) = map.get("search_protected_fields").and_then(Value::as_bool) {
            self.search_hidden = b;
        }
        if let Some(b) = map.get("keep_running").and_then(Value::as_bool) {
            self.keep_running = b;
        }
        if let Some(b) = map.get("keep_running_told").and_then(Value::as_bool) {
            self.keep_running_told = b;
        }
        if let Some(b) = map.get("update_check").and_then(Value::as_bool) {
            self.update_check = b;
        }
        if let Some(b) = map.get("update_asked").and_then(Value::as_bool) {
            self.update_asked = b;
        }
        if let Some(n) = map.get("update_last").and_then(Value::as_u64) {
            self.update_last = n;
        }
        let version = |key| {
            let text = map.get(key).and_then(Value::as_str);
            text.filter(|t| t.len() <= 32).map(str::to_owned)
        };
        self.update_seen = version("update_seen");
        self.update_installing = version("update_installing");
        if self.remember_recent && map.get("at_start").and_then(Value::as_str) == Some("reopen") {
            self.at_start = AtStart::Reopen;
            if let Some(Value::Array(items)) = map.get("open_databases") {
                for text in items.iter().filter_map(Value::as_str) {
                    if let Some(text) = recordable(Path::new(text))
                        && self.reopen.len() < OPEN_MAX
                        && !self.reopen.iter().any(|p| same_text(p, &text))
                    {
                        self.reopen.push(text);
                    }
                }
            }
        }
        if let Some(Value::Array(items)) = map.get("hardware_keys")
            && self.remember_recent
        {
            for item in items {
                let slot = item
                    .get("slot")
                    .and_then(Value::as_u64)
                    .filter(|s| matches!(s, 1 | 2));
                if let (Some(text), Some(slot)) = (item.get("path").and_then(Value::as_str), slot)
                    && let Some(text) = recordable(Path::new(text))
                    && self.hardware_keys.len() < KEYED_MAX
                    && !self.hardware_keys.iter().any(|(p, _)| same_text(p, &text))
                {
                    self.hardware_keys.push((text, slot as u8));
                }
            }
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
        if let Some(Value::Array(items)) = map.get("positions") {
            for item in items.iter().take(RECENT_MAX) {
                if let Ok((path, group, entry)) =
                    serde_json::from_value::<(String, String, String)>(item.clone())
                    && group.len() <= 64
                    && entry.len() <= 64
                {
                    self.record_position(Path::new(&path), &group, &entry);
                }
            }
        }
        self.prune_recent_state();
    }

    fn to_map(&self, mut extra: Map<String, Value>) -> Map<String, Value> {
        extra.insert("version".into(), VERSION.into());
        extra.insert(
            "idle_lock_minutes".into(),
            self.idle_minutes.map_or(Value::Null, Value::from),
        );
        extra.insert("clipboard_clear_seconds".into(), self.clipboard_seconds.into());
        extra.insert("positions".into(), serde_json::json!(self.positions));
        extra.insert("lock_on_minimize".into(), self.lock_on_minimize.into());
        extra.insert("browser_support".into(), self.browser_support.into());
        extra.insert("remember_recent".into(), self.remember_recent.into());
        extra.insert("windows_hello".into(), self.windows_hello.into());
        extra.insert("store_guide_shown".into(), self.store_guide_shown.into());
        extra.insert("backups_to_keep".into(), self.backups.into());
        extra.insert("search_protected_fields".into(), self.search_hidden.into());
        extra.insert("keep_running".into(), self.keep_running.into());
        extra.insert("keep_running_told".into(), self.keep_running_told.into());
        extra.insert("update_check".into(), self.update_check.into());
        extra.insert("update_asked".into(), self.update_asked.into());
        extra.insert("update_last".into(), self.update_last.into());
        extra.insert("update_seen".into(), serde_json::json!(self.update_seen));
        extra.insert(
            "update_installing".into(),
            serde_json::json!(self.update_installing),
        );
        extra.insert("entry_sort".into(), self.sort.key().into());
        extra.insert("entry_sort_reversed".into(), self.sort_reversed.into());
        extra.insert("entry_table".into(), self.table.into());
        extra.insert(
            "at_start".into(),
            match self.at_start {
                AtStart::Recent => "recent",
                AtStart::Reopen => "reopen",
            }
            .into(),
        );
        extra.insert(
            "open_databases".into(),
            Value::Array(self.reopen.iter().cloned().map(Value::from).collect()),
        );
        extra.insert(
            "hardware_keys".into(),
            Value::Array(
                self.hardware_keys
                    .iter()
                    .map(|(path, slot)| serde_json::json!({ "path": path, "slot": slot }))
                    .collect(),
            ),
        );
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

const KNOWN: [&str; 22] = [
    "keep_running",
    "keep_running_told",
    "update_check",
    "update_asked",
    "update_last",
    "update_seen",
    "update_installing",
    "entry_sort",
    "entry_sort_reversed",
    "entry_table",
    "backups_to_keep",
    "search_protected_fields",
    "at_start",
    "open_databases",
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

/// Create `path` with `bytes` only if it does not exist: a temporary file, flushed, then a hard
/// link to the final name (which fails if the name is taken, unlike a rename), so two processes
/// starting together cannot overwrite each other (R20c). Where hard links are not available the
/// file is created exclusively instead. `AlreadyExists` means someone else's file is there.
fn write_new(path: &Path, bytes: &[u8]) -> std::io::Result<()> {
    let dir = path.parent().ok_or(std::io::ErrorKind::InvalidInput)?;
    fs::create_dir_all(dir)?;
    let mut nonce = [0u8; 4];
    let _ = getrandom::fill(&mut nonce);
    let temp = dir.join(format!(
        ".settings-{}-{:08x}.tmp",
        std::process::id(),
        u32::from_be_bytes(nonce)
    ));
    let mut file = fs::File::create_new(&temp)?;
    let written = file.write_all(bytes).and_then(|()| file.sync_all());
    drop(file);
    let result = written.and_then(|()| match fs::hard_link(&temp, path) {
        Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => Err(e),
        Err(_) => {
            // No hard links here: create the final name exclusively and write into it.
            let mut file = fs::File::create_new(path)?;
            let result = file.write_all(bytes).and_then(|()| file.sync_all());
            if result.is_err() {
                drop(file);
                let _ = fs::remove_file(path);
            }
            result
        }
        Ok(()) => Ok(()),
    });
    let _ = fs::remove_file(&temp);
    result
}

fn file_in(base: &Path) -> PathBuf {
    base.join("KeePassZero").join("settings.json")
}

/// `%LOCALAPPDATA%\KeePassZero\settings.json`: the settings hold database paths, which must
/// not roam to a domain server (owner decision, 2026-12-19). The Store edition (D25) runs the
/// same code: Windows redirects both folders into the package, so nothing differs here.
pub fn default_path() -> Option<PathBuf> {
    let base = std::env::var_os("LOCALAPPDATA").filter(|v| !v.is_empty())?;
    Some(file_in(Path::new(&base)))
}

/// The roaming location older versions used: `%APPDATA%\KeePassZero\settings.json`.
pub fn legacy_path() -> Option<PathBuf> {
    let base = std::env::var_os("APPDATA").filter(|v| !v.is_empty())?;
    Some(file_in(Path::new(&base)))
}

/// What the one-time move from the roaming file found.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Migration {
    /// No old file (or no old place): nothing to do.
    Nothing,
    /// The new file already exists. It wins; an old file that differs is left alone, not
    /// deleted, in case the user wants it. One that holds exactly the same settings is a
    /// leftover of a move whose delete failed: it is deleted now (R20a).
    NewWins,
    /// Copied, read back and found equal; the old file is deleted.
    Moved,
    /// The old file is not a readable settings file. It is left alone and not copied.
    OldUnusable,
    /// The copy failed or did not read back equal. No new file is left; keep using the old.
    Failed,
}

/// Move `old` to `new` once: copy (written like `save` writes), read the copy back, check it
/// holds the same settings and unknown keys, and only then delete `old`.
pub fn migrate(old: &Path, new: &Path) -> Migration {
    if fs::symlink_metadata(new).is_ok() {
        retire_copy(old, new);
        return Migration::NewWins;
    }
    if fs::symlink_metadata(old).is_err() {
        return Migration::Nothing;
    }
    let source = Store::load(old.to_path_buf());
    if source.origin() != Origin::Read {
        return if source.origin() == Origin::Missing {
            Migration::Nothing
        } else {
            Migration::OldUnusable
        };
    }
    let Ok(bytes) = fs::read(old) else {
        return Migration::Failed;
    };
    match write_new(new, &bytes) {
        Ok(()) => {}
        // Another process started at the same time and made the new file first: it wins, and
        // nothing of it is touched.
        // Windows also reports AlreadyExists when a file blocks an ancestor
        // directory. Only an actual destination can win a migration race.
        Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists && new.is_file() => {
            return Migration::NewWins;
        }
        Err(_) => return Migration::Failed,
    }
    let copy = Store::load(new.to_path_buf());
    if copy.origin() != Origin::Read || copy.settings != source.settings || copy.extra != source.extra {
        let _ = fs::remove_file(new);
        return Migration::Failed;
    }
    // A delete that fails (an antivirus scanner or a sync client holds the file) is tried
    // again at a later start, see `retire_copy`.
    let _ = fs::remove_file(old);
    Migration::Moved
}

/// Delete the roaming file when it only repeats the new file (an earlier delete failed), so
/// database paths do not stay in the roaming profile for good. Silent: nothing is logged.
fn retire_copy(old: &Path, new: &Path) {
    if fs::symlink_metadata(old).is_err() {
        return;
    }
    let (a, b) = (Store::load(old.to_path_buf()), Store::load(new.to_path_buf()));
    if a.origin() == Origin::Read
        && b.origin() == Origin::Read
        && a.settings == b.settings
        && a.extra == b.extra
    {
        let _ = fs::remove_file(old);
    }
}

/// The settings file to use at start, after the one-time move. `local` and `roaming` are the
/// two `settings.json` locations. A failed move keeps the old file in use.
pub fn startup_path(local: Option<PathBuf>, roaming: Option<PathBuf>) -> Option<PathBuf> {
    match (local, roaming) {
        (Some(new), Some(old)) if new != old => match migrate(&old, &new) {
            Migration::Failed => Some(old),
            Migration::OldUnusable => {
                // The user is told once that the recent list could not be carried over.
                *NOTE.lock().unwrap_or_else(|e| e.into_inner()) = Some(OLD_UNUSABLE);
                Some(new)
            }
            _ => Some(new),
        },
        (Some(new), _) => Some(new),
        (None, old) => old,
    }
}

/// Said once at start when an old settings file exists but could not be used (R20b).
pub const OLD_UNUSABLE: &str = "The old settings file could not be read, so the recent list was not carried over. Open your databases again.";
static NOTE: Mutex<Option<&'static str>> = Mutex::new(None);

/// What start-up wants said once in the first window (taken: it is returned only once).
pub fn take_startup_note() -> Option<&'static str> {
    NOTE.lock().unwrap_or_else(|e| e.into_inner()).take()
}

// The process-wide settings. Every window reads the same values.
#[cfg(not(test))]
static STATE: Mutex<Option<Store>> = Mutex::new(None);
// Each test has its own: tests that run side by side would push each other's files off the
// short recent list, and with it the remembered key slot.
#[cfg(test)]
thread_local!(static STATE: std::cell::RefCell<Option<Store>> = const { std::cell::RefCell::new(None) });

#[cfg(not(test))]
fn with_state<R>(f: impl FnOnce(&mut Option<Store>) -> R) -> R {
    f(&mut STATE.lock().unwrap_or_else(|e| e.into_inner()))
}

#[cfg(test)]
fn with_state<R>(f: impl FnOnce(&mut Option<Store>) -> R) -> R {
    STATE.with_borrow_mut(f)
}

fn with<R>(f: impl FnOnce(&mut Store) -> R) -> R {
    with_state(|state| f(state.get_or_insert_with(Store::memory)))
}

/// Read the settings file once at start. Without it, settings stay in memory.
pub fn init(path: Option<PathBuf>) {
    let store = path.map_or_else(Store::memory, Store::load);
    with_state(|state| *state = Some(store));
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

#[cfg(windows)]
pub use dialog::edit;
#[cfg(all(windows, test))]
pub(crate) use dialog::{PLACES, items};
#[cfg(all(windows, test))]
pub(crate) use dialog::{browser_item, start_item, update_item};

#[cfg(windows)]
mod dialog {
    use super::{AtStart, Settings, parse_backups, parse_clipboard, parse_idle};
    use crate::autostart::{self, State};
    use crate::form::{self, Answers, Item};
    use crate::update::{Way, way};
    use windows_sys::Win32::Foundation::HWND;

    /// Where each setting is among the items of the form.
    const IDLE: usize = 1;
    const NEVER: usize = 3;
    const MINIMIZE: usize = 5;
    const CLEAR: usize = 7;
    const BACKUPS: usize = 10;
    const HIDDEN: usize = 13;
    const HELLO: usize = 16;
    const RECENT: usize = 18;
    const AT_START: usize = 20;
    const KEEP: usize = 22;
    const START: usize = 24;
    const BROWSER: usize = 27;
    const UPDATES: usize = 30;
    #[cfg(test)]
    pub const PLACES: [usize; 12] = [
        IDLE, NEVER, MINIMIZE, CLEAR, BACKUPS, HIDDEN, HELLO, RECENT, AT_START, BROWSER, KEEP, START,
    ];

    /// The Browser support switch; in the Store edition a greyed-out line that says why.
    pub(crate) fn browser_item(packaged: bool, initial: bool) -> Item {
        if packaged {
            Item::Unavailable(crate::edition::BROWSER_UNAVAILABLE.into())
        } else {
            Item::Check {
                label: "Browser support".into(),
                initial,
            }
        }
    }

    /// The daily check of an installed copy; the others get a line that says how they are updated.
    pub(crate) fn update_item(way: Way, initial: bool) -> Item {
        match way {
            Way::Own => Item::Check {
                label: "Look for a new version once a day".into(),
                initial,
            },
            Way::ByHand => Item::Unavailable(
                "This portable version never looks for updates. The version from the setup program can."
                    .into(),
            ),
            Way::Store => Item::Unavailable("The Microsoft Store keeps this version up to date.".into()),
        }
    }

    /// "Start with Windows", as the registry has it.
    pub(crate) fn start_item(found: State) -> Item {
        match found {
            State::Store => Item::Unavailable(autostart::NOT_IN_STORE.into()),
            State::Disabled => Item::Unavailable(autostart::TURNED_OFF.into()),
            State::On | State::Off | State::Other => Item::Check {
                label: "Start with Windows".into(),
                initial: found == State::On,
            },
        }
    }

    /// The start with Windows shows only the icon, so it needs it: a click on either switch
    /// moves the other one along.
    pub(crate) fn follow(a: &Answers, clicked: usize) -> Option<(usize, bool)> {
        match clicked {
            START if a.check(START) => Some((KEEP, true)),
            KEEP if !a.check(KEEP) => Some((START, false)),
            _ => None,
        }
    }

    /// "At start": two choices, or a greyed-out line that says why one is missing.
    fn at_start_item(now: &Settings) -> Item {
        if now.can_reopen() {
            Item::Combo {
                label: "At start".into(),
                items: vec![
                    "Show recent files".into(),
                    "Reopen the databases that were open (each locked)".into(),
                ],
                selected: usize::from(now.at_start == AtStart::Reopen),
            }
        } else {
            Item::Unavailable(
                "Reopening the databases at start needs \"Remember recent database files\" \
                 (switch it on and save first)."
                    .into(),
            )
        }
    }

    /// The settings in cards, one for each heading. The places above count in this list.
    pub fn items(now: &Settings, start: State, note: &str) -> Vec<Item> {
        vec![
            Item::Heading("Locking"),
            Item::Number {
                label: "Lock after this long without input".into(),
                initial: now.idle_minutes.unwrap_or(super::IDLE_DEFAULT).to_string(),
                unit: "minutes",
            },
            Item::Hint("1 to 720 minutes."),
            Item::Check {
                label: "Never lock because of inactivity".into(),
                initial: now.idle_minutes.is_none(),
            },
            Item::Hint("Not recommended."),
            Item::Check {
                label: "Lock when the window is minimized".into(),
                initial: now.lock_on_minimize,
            },
            Item::Heading("Copied values"),
            Item::Number {
                label: "Clear a copied value after".into(),
                initial: now.clipboard_seconds.to_string(),
                unit: "seconds",
            },
            Item::Hint("5 to 600 seconds."),
            Item::Heading("Saving"),
            Item::Number {
                label: "Backups to keep".into(),
                initial: now.backups.to_string(),
                unit: "",
            },
            Item::Hint("Each save keeps the file as it was before, still encrypted. 1 to 100."),
            Item::Heading("Search"),
            Item::Check {
                label: "Search also looks in hidden fields".into(),
                initial: now.search_hidden,
            },
            Item::Hint("Finds text in protected values too. The list never shows them."),
            Item::Heading("Opening"),
            Item::Check {
                label: "Unlock with Windows Hello after a password unlock".into(),
                initial: now.windows_hello,
            },
            Item::Hint("Kept on this PC for 7 days."),
            Item::Check {
                label: "Remember recent database files".into(),
                initial: now.remember_recent,
            },
            Item::Hint("Their locations are kept in settings.json."),
            at_start_item(now),
            Item::Heading("Beside the clock"),
            Item::Check {
                label: "Keep running beside the clock when the window is closed".into(),
                initial: now.keep_running,
            },
            Item::Hint(
                "The browser can go on filling. A database that is open stays open until it locks as usual.",
            ),
            start_item(start),
            Item::Hint(if start == State::Other {
                "Another copy of KeePassZero starts with Windows now. This one would take its place."
            } else {
                "Shows only the icon. Nothing is unlocked or asked."
            }),
            Item::Heading("Browser"),
            browser_item(crate::edition::packaged(), now.browser_support),
            Item::Hint(if crate::edition::packaged() {
                ""
            } else {
                "Use saved logins and passkeys with KeePassXC-Browser. See Menu > Browser integration."
            }),
            Item::Heading("Updates"),
            update_item(way(), now.update_check),
            Item::Hint(match way() {
                Way::Own => {
                    "Asks the KeePassZero website. Nothing about you or your databases is sent, and nothing is installed without asking you."
                }
                Way::ByHand => "Menu > Check for updates opens the download page.",
                Way::Store => "",
            }),
            Item::Note(note.into()),
        ]
    }

    fn check(a: &Answers) -> Result<(), String> {
        if !a.check(NEVER) {
            parse_idle(a.text(IDLE))?;
        }
        parse_clipboard(a.text(CLEAR))?;
        parse_backups(a.text(BACKUPS)).map(|_| ())
    }

    /// The Settings form. `Some` is the new values (the recent list is kept
    /// or cleared by the caller's rules) and what to do about the start with Windows; `None` on
    /// Cancel.
    pub fn edit(owner: HWND, now: &Settings) -> Option<(Settings, Option<bool>)> {
        let note = if super::origin() == super::Origin::Newer {
            "The settings file was written by a newer version. Changes apply to the open windows only \
             and are not saved."
        } else if super::origin() == super::Origin::Unreadable {
            "The settings file could not be read. Changes apply to the open windows only and are not \
             saved. Restart to try again."
        } else {
            "Settings apply to every open window. Windows locking, disconnecting or going to sleep \
             always locks every database."
        };
        let start = autostart::state();
        let items = items(now, start, note);
        let rules = form::Rules {
            check,
            confirm: |_, _| true,
            shown: |_, _| true,
            follow,
        };
        let answers = form::run_with(owner, "Settings", items, "Save", rules)?;
        let mut next = now.clone();
        next.idle_minutes = if answers.check(NEVER) {
            None
        } else {
            parse_idle(answers.text(IDLE)).ok()
        };
        next.clipboard_seconds = parse_clipboard(answers.text(CLEAR)).ok()?;
        next.backups = parse_backups(answers.text(BACKUPS)).ok()?;
        next.search_hidden = answers.check(HIDDEN);
        next.lock_on_minimize = answers.check(MINIMIZE);
        next.set_remember_recent(answers.check(RECENT));
        next.browser_support = !crate::edition::packaged() && answers.check(BROWSER);
        next.windows_hello = answers.check(HELLO);
        next.keep_running = answers.check(KEEP);
        let start = autostart::wanted(start, next.keep_running, answers.check(START));
        if way() == Way::Own {
            next.update_check = answers.check(UPDATES);
        }
        next.set_at_start(if now.can_reopen() && answers.choice(AT_START) == 1 {
            AtStart::Reopen
        } else {
            AtStart::Recent
        });
        Some((next, start))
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
        assert!(!s.keep_running && !s.keep_running_told);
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
        store.settings.keep_running = true;
        store.settings.keep_running_told = true;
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

    // ---- start-up behaviour ----

    fn reopen_on() -> Settings {
        let mut s = Settings::default();
        s.set_at_start(AtStart::Reopen);
        s
    }

    #[test]
    fn backups_and_hidden_search_default_and_load_old_files() -> Test {
        let d = dir()?;
        let path = d.0.join("settings.json");
        fs::write(&path, br#"{"version":1,"clipboard_clear_seconds":40}"#)?;
        let s = Store::load(path.clone()).settings;
        assert_eq!(s.backups, 10);
        assert!(!s.search_hidden);
        // Nothing in the file turns backups off.
        for (text, want) in [
            ("0", 1),
            ("7", 7),
            ("5000", 100),
            ("99999999999", 100),
            ("-3", 10),
            ("2.5", 10),
            (r#""0""#, 10),
            ("null", 10),
        ] {
            fs::write(&path, format!(r#"{{"version":1,"backups_to_keep":{text}}}"#))?;
            assert_eq!(Store::load(path.clone()).settings.backups, want, "{text}");
        }
        let mut store = Store::load(path.clone());
        store.settings.backups = 3;
        store.settings.search_hidden = true;
        store.save()?;
        let back = Store::load(path).settings;
        assert_eq!((back.backups, back.search_hidden), (3, true));
        assert!(parse_backups("0").is_err() && parse_backups("101").is_err() && parse_backups("").is_err());
        assert_eq!(parse_backups("100"), Ok(100));
        Ok(())
    }

    #[cfg(windows)]
    #[test]
    fn each_place_of_the_form_holds_its_setting() {
        use crate::form::Item;
        let items = super::items(&Settings::default(), crate::autostart::State::Off, "note");
        for (n, place) in super::PLACES.iter().enumerate() {
            let found = items.get(*place);
            let fits = match n {
                0 | 3 | 4 => matches!(found, Some(Item::Number { .. })),
                8 => matches!(found, Some(Item::Combo { .. })),
                _ => matches!(found, Some(Item::Check { .. })),
            };
            assert!(fits, "setting {n}");
        }
    }

    #[test]
    fn at_start_defaults_to_recent_and_old_files_load_with_defaults() -> Test {
        assert_eq!(Settings::default().at_start, AtStart::Recent);
        assert!(Settings::default().reopen.is_empty());
        let d = dir()?;
        let path = d.0.join("settings.json");
        fs::write(
            &path,
            br#"{"version":1,"clipboard_clear_seconds":40,"recent_files":[]}"#,
        )?;
        let store = Store::load(path);
        assert_eq!(store.origin(), Origin::Read);
        assert_eq!(store.settings.at_start, AtStart::Recent);
        assert!(store.settings.reopen.is_empty());
        assert_eq!(store.settings.clipboard_seconds, 40);
        Ok(())
    }

    #[test]
    fn the_open_list_is_recorded_cleared_and_round_trips() -> Test {
        let mut s = reopen_on();
        let (a, b) = (abs("a.kdbx"), abs("b.kdbx"));
        assert!(s.record_open(&[a.clone(), b.clone(), a.clone()]));
        assert_eq!(s.reopen.len(), 2, "no repeats");
        assert!(!s.record_open(&[a.clone(), b.clone()]), "unchanged");
        assert!(s.record_open(std::slice::from_ref(&b)));
        assert_eq!(s.reopen.len(), 1);
        assert!(s.record_open(&[]));
        assert!(s.reopen.is_empty());
        // Relative paths and key-file-like junk are not kept.
        assert!(!s.record_open(&[PathBuf::from("rel.kdbx")]));
        // Round trip through the file.
        let d = dir()?;
        let mut store = Store::memory();
        store.path = Some(d.0.join("settings.json"));
        store.settings = reopen_on();
        store.settings.record_open(&[a.clone(), b.clone()]);
        store.save()?;
        let back = Store::load(d.0.join("settings.json"));
        assert_eq!(back.settings.at_start, AtStart::Reopen);
        assert_eq!(back.settings.reopen.len(), 2);
        // Leaving the choice forgets the list, in memory and on disk.
        store.settings.set_at_start(AtStart::Recent);
        assert!(store.settings.reopen.is_empty());
        store.save()?;
        assert!(Store::load(d.0.join("settings.json")).settings.reopen.is_empty());
        Ok(())
    }

    #[test]
    fn nothing_is_recorded_unless_the_choice_is_reopen() {
        let mut s = Settings::default();
        assert!(!s.record_open(&[abs("a.kdbx")]));
        assert!(s.reopen.is_empty());
    }

    #[test]
    fn reopen_is_off_when_recent_files_are_off() -> Test {
        let mut s = reopen_on();
        s.record_open(&[abs("a.kdbx")]);
        s.set_remember_recent(false);
        assert_eq!(s.at_start, AtStart::Recent);
        assert!(s.reopen.is_empty() && !s.can_reopen());
        s.set_at_start(AtStart::Reopen);
        assert_eq!(s.at_start, AtStart::Recent, "refused");
        assert!(!s.record_open(&[abs("a.kdbx")]));
        // A hand-edited file cannot turn it on against the rule.
        let d = dir()?;
        let path = d.0.join("settings.json");
        fs::write(
            &path,
            format!(
                r#"{{"version":1,"remember_recent":false,"at_start":"reopen","open_databases":[{:?}]}}"#,
                abs("a.kdbx").to_string_lossy()
            ),
        )?;
        let s = Store::load(path).settings;
        assert_eq!(s.at_start, AtStart::Recent);
        assert!(s.reopen.is_empty());
        Ok(())
    }

    #[test]
    fn missing_files_are_skipped_and_dropped_from_the_list() {
        let mut s = reopen_on();
        let (a, b, c) = (abs("a.kdbx"), abs("b.kdbx"), abs("c.kdbx"));
        s.record_open(&[a.clone(), b.clone(), c.clone()]);
        let found = s.take_reopen(|p| p != b);
        assert_eq!(found, [a, c]);
        assert_eq!(s.reopen.len(), 2);
        // With the default choice nothing is returned and nothing is kept.
        let mut plain = Settings::default();
        plain.reopen.push("x".into());
        assert!(plain.take_reopen(|_| true).is_empty());
        assert!(plain.reopen.is_empty());
    }

    // ---- move from roaming to local ----

    const SAMPLE: &str =
        r#"{"version":1,"clipboard_clear_seconds":45,"lock_on_minimize":false,"future_key":[1,2]}"#;

    fn pair(d: &Dir) -> (PathBuf, PathBuf) {
        (
            d.0.join("roaming").join("settings.json"),
            d.0.join("local").join("settings.json"),
        )
    }

    fn put(path: &Path, text: &str) -> Test {
        fs::create_dir_all(path.parent().ok_or("no parent")?)?;
        fs::write(path, text)?;
        Ok(())
    }

    #[test]
    fn migration_copies_then_removes_the_old_file() -> Test {
        let d = dir()?;
        let (old, new) = pair(&d);
        put(&old, SAMPLE)?;
        assert_eq!(migrate(&old, &new), Migration::Moved);
        assert!(!old.exists());
        let moved = Store::load(new.clone());
        assert_eq!(moved.settings.clipboard_seconds, 45);
        assert!(!moved.settings.lock_on_minimize);
        assert!(
            moved.extra.contains_key("future_key"),
            "unknown keys travel along"
        );
        // Nothing is left behind next to either file, and nothing was written to the old folder.
        let leftovers = |p: &Path| fs::read_dir(p.parent().unwrap_or(p)).map(Iterator::count);
        assert_eq!(leftovers(&new)?, 1);
        assert_eq!(leftovers(&old)?, 0, "nothing roams any more");
        // Later saves go to the new place only.
        let mut store = Store::load(new);
        store.settings.clipboard_seconds = 50;
        store.save()?;
        assert_eq!(leftovers(&old)?, 0);
        Ok(())
    }

    #[test]
    fn a_new_file_wins_and_the_old_one_is_left_alone() -> Test {
        let d = dir()?;
        let (old, new) = pair(&d);
        put(&old, SAMPLE)?;
        put(&new, r#"{"version":1,"clipboard_clear_seconds":99}"#)?;
        assert_eq!(migrate(&old, &new), Migration::NewWins);
        assert_eq!(fs::read_to_string(&old)?, SAMPLE, "not deleted, not changed");
        assert_eq!(Store::load(new).settings.clipboard_seconds, 99);
        Ok(())
    }

    #[test]
    fn an_unusable_old_file_is_left_alone_and_never_copied() -> Test {
        let d = dir()?;
        for text in ["not json", r#"{"version":2}"#] {
            let (old, new) = pair(&d);
            put(&old, text)?;
            assert_eq!(migrate(&old, &new), Migration::OldUnusable);
            assert_eq!(fs::read_to_string(&old)?, text);
            assert!(!new.exists());
        }
        // A good new file is never replaced by a bad old one.
        let (old, new) = pair(&d);
        put(&new, r#"{"version":1,"clipboard_clear_seconds":77}"#)?;
        assert_eq!(migrate(&old, &new), Migration::NewWins);
        assert_eq!(Store::load(new).settings.clipboard_seconds, 77);
        Ok(())
    }

    #[test]
    fn nothing_to_move_is_not_an_error() -> Test {
        let d = dir()?;
        let (old, new) = pair(&d);
        assert_eq!(migrate(&old, &new), Migration::Nothing);
        assert!(!new.exists() && !new.parent().is_some_and(Path::exists));
        Ok(())
    }

    #[test]
    fn a_failed_copy_keeps_the_old_file_in_use() -> Test {
        let d = dir()?;
        let (old, _) = pair(&d);
        put(&old, SAMPLE)?;
        // The new folder cannot be made: a file stands where its parent folder should be.
        let blocker = d.0.join("blocker");
        fs::write(&blocker, b"x")?;
        let new = blocker.join("KeePassZero").join("settings.json");
        assert_eq!(migrate(&old, &new), Migration::Failed);
        assert_eq!(fs::read_to_string(&old)?, SAMPLE, "old intact");
        assert!(!new.exists());
        assert_eq!(startup_path(Some(new), Some(old.clone())), Some(old));
        Ok(())
    }

    #[test]
    fn the_start_path_is_local_and_only_falls_back_without_it() -> Test {
        let d = dir()?;
        let (old, new) = pair(&d);
        put(&old, SAMPLE)?;
        assert_eq!(
            startup_path(Some(new.clone()), Some(old.clone())),
            Some(new.clone())
        );
        assert!(!old.exists() && new.exists());
        assert_eq!(startup_path(Some(new.clone()), None), Some(new.clone()));
        assert_eq!(startup_path(None, Some(old.clone())), Some(old));
        assert_eq!(startup_path(None, None), None);
        Ok(())
    }

    #[test]
    fn a_hardware_key_is_remembered_per_database_as_a_slot_only() {
        let mut s = Settings::default();
        for name in ["a.kdbx", "b.kdbx", "d.kdbx"] {
            s.record_recent(&abs(name));
        }
        s.record_hardware_key(&abs("a.kdbx"), Some(2));
        s.record_hardware_key(&abs("b.kdbx"), Some(1));
        assert_eq!(s.hardware_key_slot(&abs("a.kdbx")), Some(2));
        assert_eq!(s.hardware_key_slot(&abs("b.kdbx")), Some(1));
        assert_eq!(s.hardware_key_slot(&abs("c.kdbx")), None);
        // Newest first, a changed slot replaces the old line, and a spelling of case counts.
        s.record_hardware_key(&abs("A.KDBX"), Some(1));
        assert_eq!(s.hardware_keys.len(), 2);
        assert_eq!(s.hardware_key_slot(&abs("a.kdbx")), Some(1));
        // A slot that is not 1 or 2 is not kept; None forgets.
        s.record_hardware_key(&abs("d.kdbx"), Some(3));
        assert_eq!(s.hardware_key_slot(&abs("d.kdbx")), None);
        s.record_hardware_key(&abs("a.kdbx"), None);
        assert_eq!(s.hardware_key_slot(&abs("a.kdbx")), None);
        assert_eq!(s.hardware_keys.len(), 1);
    }

    #[test]
    fn positions_round_trip_and_follow_recent_files() {
        let path = abs("a.kdbx");
        let mut s = Settings::default();
        s.record_recent(&path);
        s.record_position(&path, "group", "entry");
        let mut restored = Settings::default();
        restored.apply(&s.to_map(Map::new()));
        assert_eq!(restored.position(&path), Some(("group", "entry")));
        assert!(restored.position(&abs("b.kdbx")).is_none());
        restored.forget_recent(path.to_str().unwrap_or_default());
        assert!(restored.position(&path).is_none());
        s.set_remember_recent(false);
        assert!(s.position(&path).is_none());
    }

    #[test]
    fn the_remembered_keys_follow_the_recent_files_switch_and_list() {
        let mut s = Settings::default();
        s.record_recent(&abs("b.kdbx"));
        s.record_recent(&abs("a.kdbx"));
        s.record_hardware_key(&abs("a.kdbx"), Some(2));
        s.record_hardware_key(&abs("b.kdbx"), Some(2));
        let a = s.recent.first().cloned().unwrap_or_default();
        s.forget_recent(&a);
        assert_eq!(s.hardware_key_slot(&abs("a.kdbx")), None);
        assert_eq!(s.hardware_key_slot(&abs("b.kdbx")), Some(2));
        s.clear_recent();
        assert!(s.hardware_keys.is_empty());
        s.record_recent(&abs("a.kdbx"));
        s.record_hardware_key(&abs("a.kdbx"), Some(2));
        s.set_remember_recent(false);
        assert!(s.hardware_keys.is_empty());
        // Off: nothing is recorded.
        s.record_hardware_key(&abs("a.kdbx"), Some(2));
        assert!(s.hardware_keys.is_empty());
    }

    #[test]
    fn remembered_keys_round_trip_hold_nothing_else_and_bad_lines_are_dropped() -> Test {
        let d = dir()?;
        let path = d.0.join("settings.json");
        let mut store = Store::load(path.clone());
        store.settings.record_recent(&abs("a.kdbx"));
        store.settings.record_recent(&abs("b.kdbx"));
        store.settings.record_hardware_key(&abs("a.kdbx"), Some(1));
        store.settings.record_hardware_key(&abs("b.kdbx"), Some(2));
        store.save()?;
        let text = fs::read_to_string(&path)?;
        // Only a path and a number per database.
        let value: Value = serde_json::from_str(&text)?;
        let list = value
            .get("hardware_keys")
            .and_then(Value::as_array)
            .ok_or("list")?;
        assert_eq!(list.len(), 2);
        for item in list {
            let keys: Vec<&String> = item.as_object().ok_or("object")?.keys().collect();
            assert_eq!(keys, ["path", "slot"]);
        }
        let back = Store::load(path.clone());
        assert_eq!(back.settings.hardware_keys, store.settings.hardware_keys);
        // Wrong slots, wrong types and relative paths are dropped when reading.
        fs::write(
            &path,
            format!(
                r#"{{"version":1,"recent_files":[{:?},{:?}],"hardware_keys":[{{"path":{:?},"slot":9}},{{"path":"rel.kdbx","slot":1}},{{"path":5,"slot":1}},{{"path":{:?},"slot":2}}]}}"#,
                abs("x.kdbx").to_string_lossy(),
                abs("y.kdbx").to_string_lossy(),
                abs("x.kdbx").to_string_lossy(),
                abs("y.kdbx").to_string_lossy()
            ),
        )?;
        let loaded = Store::load(path);
        assert_eq!(loaded.settings.hardware_keys.len(), 1);
        assert_eq!(loaded.settings.hardware_key_slot(&abs("y.kdbx")), Some(2));
        Ok(())
    }

    #[test]
    fn the_key_memory_is_pruned_with_the_recent_list() -> Test {
        let mut s = Settings::default();
        for i in 0..=RECENT_MAX {
            let p = abs(&format!("db{i}.kdbx"));
            s.record_recent(&p);
            s.record_hardware_key(&p, Some(2));
        }
        // The oldest path fell off the recent list; its slot went with it (R19a).
        assert_eq!(s.recent.len(), RECENT_MAX);
        assert_eq!(s.hardware_keys.len(), RECENT_MAX);
        assert_eq!(s.hardware_key_slot(&abs("db0.kdbx")), None);
        // A path that was never recent (a recovery copy) is not remembered at all.
        s.record_hardware_key(&abs("pending.bak"), Some(1));
        assert_eq!(s.hardware_key_slot(&abs("pending.bak")), None);
        // An old file that lists keys for paths not in its recent list loses them on load.
        let d = dir()?;
        let path = d.0.join("settings.json");
        fs::write(
            &path,
            format!(
                r#"{{"version":1,"recent_files":[],"hardware_keys":[{{"path":{:?},"slot":2}}]}}"#,
                abs("x.kdbx").to_string_lossy()
            ),
        )?;
        assert!(Store::load(path).settings.hardware_keys.is_empty());
        Ok(())
    }

    #[test]
    fn network_paths_are_never_probed_or_reopened() {
        for remote in [
            r"\\server\share\a.kdbx",
            r"\\?\UNC\server\share\a.kdbx",
            r"\\.\pipe\x",
            r"\\host@SSL\share\a.kdbx",
            r"\\host\DavWWWRoot\a.kdbx",
            "//server/share/a.kdbx",
        ] {
            assert!(is_remote(Path::new(remote)), "{remote}");
        }
        for local in [r"C:\data\a.kdbx", r"\\?\C:\data\a.kdbx", "/tmp/a.kdbx"] {
            assert!(!is_remote(Path::new(local)), "{local}");
        }
        let mut s = reopen_on();
        s.reopen = vec![
            r"\\server\share\a.kdbx".into(),
            abs("b.kdbx").to_string_lossy().into_owned(),
        ];
        assert_eq!(s.remote_reopen_count(), 1);
        assert_eq!(s.reopen_candidates(), [abs("b.kdbx")]);
        let asked = std::cell::RefCell::new(Vec::new());
        let found = s.take_reopen(|p| {
            asked.borrow_mut().push(p.to_path_buf());
            true
        });
        assert_eq!(found, [abs("b.kdbx")]);
        assert_eq!(
            *asked.borrow(),
            [abs("b.kdbx")],
            "the network path was not asked about"
        );
    }

    #[test]
    fn existence_is_checked_off_the_calling_thread_and_bounded() -> Test {
        let d = dir()?;
        let here = d.0.join("a.kdbx");
        fs::write(&here, b"x")?;
        let found = files_within(
            vec![here.clone(), d.0.join("missing.kdbx")],
            std::time::Duration::from_secs(5),
        );
        assert_eq!(found, [here]);
        assert!(files_within(Vec::new(), std::time::Duration::from_millis(50)).is_empty());
        Ok(())
    }

    #[test]
    fn recovery_copies_are_not_reopened() {
        let mut s = reopen_on();
        let backups = abs("Backups");
        let copy = backups.join("pending-1.bak");
        assert!(s.record_open_except(&[abs("a.kdbx"), copy], Some(&backups)));
        assert_eq!(s.reopen.len(), 1);
        assert!(
            !s.record_open_except(&[abs("a.kdbx")], Some(&backups)),
            "unchanged"
        );
    }

    #[test]
    fn a_leftover_roaming_file_that_repeats_the_new_one_is_deleted_at_a_later_start() -> Test {
        let d = dir()?;
        let (old, new) = pair(&d);
        put(&old, SAMPLE)?;
        put(&new, SAMPLE)?;
        assert_eq!(migrate(&old, &new), Migration::NewWins);
        assert!(!old.exists(), "same settings: the roaming copy goes (R20a)");
        // One that differs stays.
        put(&old, r#"{"version":1,"clipboard_clear_seconds":11}"#)?;
        assert_eq!(migrate(&old, &new), Migration::NewWins);
        assert!(old.exists());
        Ok(())
    }

    #[test]
    fn an_unusable_old_file_is_reported_once_and_two_starts_cannot_overwrite() -> Test {
        let d = dir()?;
        let (old, new) = pair(&d);
        put(&old, "not json")?;
        assert_eq!(take_startup_note(), None);
        assert_eq!(startup_path(Some(new.clone()), Some(old)), Some(new.clone()));
        assert_eq!(take_startup_note(), Some(OLD_UNUSABLE));
        assert_eq!(take_startup_note(), None, "once");
        // The new file made by another process in between is never replaced.
        let (old2, new2) = (
            d.0.join("r2").join("settings.json"),
            d.0.join("l2").join("settings.json"),
        );
        put(&old2, SAMPLE)?;
        put(&new2, r#"{"version":1,"clipboard_clear_seconds":99}"#)?;
        assert!(matches!(write_new(&new2, b"{}"), Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists));
        assert_eq!(Store::load(new2.clone()).settings.clipboard_seconds, 99);
        // And a fresh name is created whole, leaving no temporary file.
        let fresh = d.0.join("l3").join("settings.json");
        write_new(&fresh, SAMPLE.as_bytes())?;
        assert_eq!(fs::read_to_string(&fresh)?, SAMPLE);
        assert_eq!(fs::read_dir(fresh.parent().ok_or("parent")?)?.count(), 1);
        Ok(())
    }
}
