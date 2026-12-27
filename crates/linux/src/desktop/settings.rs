//! Preferences in one small JSON file in the user's configuration folder. It holds database
//! paths while "remember recent files" is on, never passwords, key files, searches or names
//! from a database. A missing or damaged file gives the defaults. A file written by a newer
//! version is not replaced, and keys this version does not know are kept.
use kpz_ffi::desktop::looks::{BACKUPS_DEFAULT, clamp_backups};
use serde_json::{Map, Value, json};
use std::path::{Path, PathBuf};

const VERSION: u64 = 1;
const RECENT_MAX: usize = 10;
const KEYS_MAX: usize = 50;
const OPEN_MAX: usize = 10;
pub const IDLE_DEFAULT: u32 = 5;
pub const IDLE_MIN: u32 = 1;
pub const IDLE_MAX: u32 = 720;
pub const CLIPBOARD_MIN: u32 = 5;
pub const CLIPBOARD_MAX: u32 = 600;
pub const VIEWS: [(&str, &str); 2] = [("list", "List"), ("table", "Table")];
pub const AT_START: [(&str, &str); 2] = [
    ("recent", "Show recent files"),
    ("reopen", "Reopen the databases that were open (each locked)"),
];
pub const SORTS: [(&str, &str); 4] = [
    ("title", "Title"),
    ("username", "Username"),
    ("website", "Website"),
    ("changed", "Last Changed"),
];
pub const THEMES: [(&str, &str); 3] = [
    ("system", "Same as the desktop"),
    ("light", "Light"),
    ("dark", "Dark"),
];

pub struct Settings {
    file: Option<PathBuf>,
    unsaved: bool,
    /// The file as it was read, with keys of other versions.
    rest: Map<String, Value>,
    /// Minutes without input before locking; `None`: never.
    pub idle: Option<u32>,
    pub clipboard: u32,
    pub sort: &'static str,
    /// The order of the entry list is turned around.
    pub reversed: bool,
    /// List or table.
    pub view: &'static str,
    /// Minimizing the window locks it, where the desktop tells.
    pub lock_on_minimize: bool,
    /// The search looks into protected fields too, passwords among them.
    pub search_hidden: bool,
    /// Backups of each database that a save keeps.
    pub backups: u32,
    pub at_start: &'static str,
    /// The databases of the windows that were open last, kept only for reopening them.
    pub reopen: Vec<PathBuf>,
    pub theme: &'static str,
    pub remember: bool,
    pub recent: Vec<PathBuf>,
    /// Browser integration.
    pub browser: bool,
    /// Databases last unlocked with a hardware key, newest first: the digest of the path and
    /// the slot. Like the recent files, kept only while those are remembered.
    pub keys: Vec<(String, u8)>,
}

fn choice(value: Option<&Value>, list: &[(&'static str, &str)]) -> &'static str {
    let first = list.first().map_or("", |c| c.0);
    let Some(text) = value.and_then(Value::as_str) else {
        return first;
    };
    list.iter().find(|c| c.0 == text).map_or(first, |c| c.0)
}

fn read(p: &Path) -> Option<Map<String, Value>> {
    let data = kpz_store::load_bounded(p, 1 << 20).ok()?;
    serde_json::from_slice(&data.bytes).ok()
}

impl Settings {
    pub fn load(file: Option<PathBuf>) -> Self {
        let rest = file.as_deref().and_then(read).unwrap_or_default();
        let number = |key: &str| {
            rest.get(key)
                .and_then(Value::as_u64)
                .and_then(|n| u32::try_from(n).ok())
        };
        let flag = |key: &str, default: bool| rest.get(key).and_then(Value::as_bool).unwrap_or(default);
        let mut s = Self {
            idle: match number("idle_minutes") {
                Some(0) => None,
                n => Some(n.filter(|n| *n <= IDLE_MAX).unwrap_or(IDLE_DEFAULT)),
            },
            clipboard: number("clipboard_seconds")
                .filter(|n| (CLIPBOARD_MIN..=CLIPBOARD_MAX).contains(n))
                .unwrap_or(30),
            sort: choice(rest.get("sort"), &SORTS),
            reversed: flag("sort_reversed", false),
            view: choice(rest.get("view"), &VIEWS),
            lock_on_minimize: flag("lock_on_minimize", true),
            search_hidden: flag("search_hidden_fields", false),
            backups: number("backups_to_keep").map_or(BACKUPS_DEFAULT, clamp_backups),
            at_start: choice(rest.get("at_start"), &AT_START),
            reopen: Vec::new(),
            theme: choice(rest.get("theme"), &THEMES),
            remember: rest
                .get("remember_recent")
                .and_then(Value::as_bool)
                .unwrap_or(true),
            unsaved: false,
            recent: Vec::new(),
            keys: Vec::new(),
            browser: rest.get("browser").and_then(Value::as_bool).unwrap_or(false),
            file: file.filter(|_| rest.get("version").and_then(Value::as_u64).unwrap_or(VERSION) <= VERSION),
            rest,
        };
        if s.remember
            && let Some(Value::Array(paths)) = s.rest.get("recent")
        {
            s.recent = paths
                .iter()
                .filter_map(|p| p.as_str().map(PathBuf::from))
                .filter(|p| p.is_absolute())
                .take(RECENT_MAX)
                .collect();
        }
        if !s.remember {
            s.at_start = "recent";
        }
        if s.at_start == "reopen"
            && let Some(Value::Array(paths)) = s.rest.get("reopen")
        {
            s.reopen = paths
                .iter()
                .filter_map(|p| p.as_str().map(PathBuf::from))
                .filter(|p| p.is_absolute())
                .take(OPEN_MAX)
                .collect();
        }
        if s.remember
            && let Some(Value::Array(keys)) = s.rest.get("hardware_keys")
        {
            let one = |v: &Value| {
                let digest = v.get(0)?.as_str().filter(|d| d.len() == 64)?;
                let slot = v.get(1)?.as_u64().filter(|n| (1..=2).contains(n))?;
                Some((digest.to_owned(), slot as u8))
            };
            s.keys = keys.iter().filter_map(one).take(KEYS_MAX).collect();
        }
        s
    }

    /// Take over what other windows and processes saved.
    pub fn refresh(&mut self) {
        // What could not be saved counts until the end.
        if !self.unsaved
            && let Some(file) = &self.file
            && read(file).is_some()
        {
            *self = Self::load(Some(file.clone()));
        }
    }

    /// Change something in the file as it is now, so that a window opened earlier does not put
    /// its old values back. Whether the choice will be there at the next start.
    pub fn change(&mut self, change: impl FnOnce(&mut Self)) -> bool {
        self.refresh();
        change(self);
        let saved = self.store();
        self.unsaved = !saved;
        saved
    }

    fn store(&mut self) -> bool {
        if !self.remember {
            self.recent.clear();
            self.keys.clear();
            self.at_start = "recent";
        }
        if self.at_start != "reopen" {
            self.reopen.clear();
        }
        self.reopen.truncate(OPEN_MAX);
        let reopen: Vec<_> = self.reopen.iter().filter_map(|p| p.to_str()).collect();
        let recent: Vec<_> = self.recent.iter().filter_map(|p| p.to_str()).collect();
        for (key, value) in [
            ("version", json!(VERSION)),
            ("idle_minutes", json!(self.idle.unwrap_or(0))),
            ("clipboard_seconds", json!(self.clipboard)),
            ("sort", json!(self.sort)),
            ("sort_reversed", json!(self.reversed)),
            ("view", json!(self.view)),
            ("lock_on_minimize", json!(self.lock_on_minimize)),
            ("search_hidden_fields", json!(self.search_hidden)),
            ("backups_to_keep", json!(self.backups)),
            ("at_start", json!(self.at_start)),
            ("reopen", json!(reopen)),
            ("theme", json!(self.theme)),
            ("remember_recent", json!(self.remember)),
            ("recent", json!(recent)),
            ("browser", json!(self.browser)),
            ("hardware_keys", json!(self.keys)),
        ] {
            self.rest.insert(key.into(), value);
        }
        let Some(file) = &self.file else { return false };
        let Ok(bytes) = serde_json::to_vec_pretty(&self.rest) else {
            return false;
        };
        write(file, &bytes, 0o600).is_ok()
    }

    /// The slot of the hardware key this database was last unlocked with.
    pub fn key_slot(&self, path: &Path) -> Option<u8> {
        let digest = kpz_store::path_digest(path).ok()?;
        self.keys.iter().find(|k| k.0 == digest).map(|k| k.1)
    }

    pub fn set_key_slot(&mut self, path: &Path, slot: Option<u8>) {
        let Ok(digest) = kpz_store::path_digest(path) else {
            return;
        };
        self.refresh();
        if !self.remember || self.keys.iter().find(|k| k.0 == digest).map(|k| k.1) == slot {
            return;
        }
        self.change(|s| {
            s.keys.retain(|k| k.0 != digest);
            s.keys.splice(0..0, slot.map(|slot| (digest, slot)));
            s.keys.truncate(KEYS_MAX);
        });
    }

    /// Put a database at the top of the recent files.
    pub fn opened(&mut self, path: &Path) {
        self.refresh();
        if self.remember {
            self.change(|s| {
                s.recent.retain(|p| p != path);
                s.recent.insert(0, path.into());
                s.recent.truncate(RECENT_MAX);
            });
        }
    }
}

/// Write a whole file in place of an old one, in a private folder.
pub(super) fn write(file: &Path, bytes: &[u8], mode: u32) -> std::io::Result<()> {
    use std::io::Write;
    use std::os::unix::fs::{DirBuilderExt, OpenOptionsExt};
    if let Some(folder) = file.parent() {
        std::fs::DirBuilder::new()
            .recursive(true)
            .mode(0o700)
            .create(folder)?;
    }
    let part = file.with_extension(format!("{}.part", std::process::id()));
    let _ = std::fs::remove_file(&part);
    let done = std::fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .mode(mode)
        .open(&part)
        .and_then(|mut f| f.write_all(bytes).and_then(|()| f.sync_all()))
        .and_then(|()| std::fs::rename(&part, file));
    if done.is_err() {
        let _ = std::fs::remove_file(&part);
    }
    done
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn new_settings_have_defaults_limits_and_need_the_recent_files() -> std::io::Result<()> {
        let dir = std::env::temp_dir().join(format!("kpz-settings-new-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let file = dir.join("settings.json");
        let load = || Settings::load(Some(file.clone()));
        // An older file has none of the new keys.
        std::fs::create_dir_all(&dir)?;
        std::fs::write(&file, br#"{"version":1,"idle_minutes":15,"sort":"website"}"#)?;
        let mut s = load();
        assert!(s.idle == Some(15) && s.sort == "website" && !s.reversed && s.view == "list");
        assert!(s.lock_on_minimize && !s.search_hidden && s.backups == 10);
        assert!(s.at_start == "recent" && s.reopen.is_empty());
        assert!(s.change(|s| {
            s.idle = Some(500);
            s.clipboard = 601;
            s.view = "table";
            s.reversed = true;
            s.lock_on_minimize = false;
            s.search_hidden = true;
            s.backups = 3;
            s.at_start = "reopen";
            s.reopen = vec!["/a/1.kdbx".into(), "relative".into()];
        }));
        let s = load();
        assert!(s.idle == Some(500) && s.clipboard == 30 && s.view == "table" && s.reversed);
        assert!(!s.lock_on_minimize && s.search_hidden && s.backups == 3);
        assert!(s.at_start == "reopen" && s.reopen == [PathBuf::from("/a/1.kdbx")]);
        // Backups cannot be turned off, whatever a file says.
        std::fs::write(&file, br#"{"version":1,"backups_to_keep":0}"#)?;
        assert!(load().backups == 1);
        std::fs::write(&file, br#"{"version":1,"backups_to_keep":5000}"#)?;
        assert!(load().backups == 100);
        // Without the recent files there is nothing to reopen.
        std::fs::write(
            &file,
            br#"{"version":1,"at_start":"reopen","reopen":["/a/1.kdbx"]}"#,
        )?;
        let mut s = load();
        assert!(s.reopen.len() == 1 && s.change(|s| s.remember = false));
        let s = load();
        assert!(s.at_start == "recent" && s.reopen.is_empty());
        std::fs::remove_dir_all(&dir)
    }

    #[test]
    fn settings_come_back_and_foreign_files_survive() -> std::io::Result<()> {
        let dir = std::env::temp_dir().join(format!("kpz-settings-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let file = dir.join("app/settings.json");
        let load = || Settings::load(Some(file.clone()));
        let mut s = load();
        assert!(s.idle == Some(5) && s.clipboard == 30 && s.sort == "title" && s.remember);
        assert!(s.change(|s| {
            s.idle = None;
            s.clipboard = 60;
            s.sort = "changed";
        }));
        for i in 0..12 {
            s.opened(Path::new(&format!("/a/{i}.kdbx")));
        }
        s.opened(Path::new("/a/5.kdbx"));
        let mut s = load();
        assert!(s.idle.is_none() && s.clipboard == 60 && s.sort == "changed");
        assert!(s.recent.len() == RECENT_MAX && s.recent.first().is_some_and(|p| p.ends_with("5.kdbx")));
        // Turning the list off forgets it, and unknown keys stay.
        assert!(s.change(|s| {
            s.rest.insert("later".into(), json!(1));
            s.remember = false;
        }));
        let mut s = load();
        assert!(s.recent.is_empty() && !s.remember && s.rest.contains_key("later"));
        s.change(|s| s.remember = true);
        s.set_key_slot(&dir, Some(1));
        assert!(load().key_slot(&dir) == Some(1) && load().key_slot(&file).is_none());
        s.set_key_slot(&dir, None);
        assert!(load().keys.is_empty());
        s.set_key_slot(&dir, Some(2));
        assert!(s.change(|s| s.remember = false) && load().keys.is_empty());
        // Another window changed something after this one read the file.
        assert!(!s.browser && load().change(|s| s.browser = true) && load().change(|s| s.idle = Some(1)));
        assert!(s.change(|s| s.sort = "title") && s.browser && s.idle == Some(1));
        assert!(load().browser && load().idle == Some(1) && load().sort == "title");
        std::fs::write(&file, br#"{"version":2,"clipboard_seconds":9999}"#)?;
        let mut s = load();
        assert!(s.clipboard == 30 && !s.change(|_| {}));
        assert!(std::fs::read(&file)?.starts_with(br#"{"version":2"#));
        std::fs::write(&file, b"not json")?;
        assert!(load().idle == Some(5));
        std::fs::remove_dir_all(&dir)
    }
}
