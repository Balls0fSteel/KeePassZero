//! What the terminal app shares with the GTK app: the settings file, its recent files, and the
//! two times it uses.
use super::{App, Input};
use std::path::{Path, PathBuf};
use std::time::Duration;

/// Where the GTK app keeps its settings, too.
pub(super) fn settings_file() -> Option<PathBuf> {
    let absolute = |name| {
        std::env::var_os(name)
            .map(PathBuf::from)
            .filter(|p| p.is_absolute())
    };
    absolute("XDG_CONFIG_HOME")
        .or_else(|| absolute("HOME").map(|home| home.join(".config")))
        .map(|folder| folder.join("keepasszero/settings.json"))
}

/// How many of the recent files the unlock page offers.
const SHOWN: usize = 5;

impl App {
    /// `None`: never.
    pub(super) fn idle(&self) -> Option<Duration> {
        self.settings.idle.map(|m| Duration::from_secs(60 * u64::from(m)))
    }

    pub(super) fn clear_after(&self) -> Duration {
        Duration::from_secs(u64::from(self.settings.clipboard))
    }

    pub(super) fn recent(&self) -> impl Iterator<Item = &PathBuf> {
        self.settings.recent.iter().take(SHOWN)
    }

    /// Enter or a click on a recent file: its path goes into the form, the password is next.
    pub(super) fn choose_recent(&mut self) {
        let chosen = self.focus.checked_sub(3).and_then(|i| self.recent().nth(i));
        let Some(path) = chosen.and_then(|p| p.to_str()).map(str::to_owned) else {
            return;
        };
        let [database, key, password] = &mut self.login;
        // Another database has another key file.
        if Path::new(database.value.as_str()) != Path::new(&path) {
            *database = Input::from(&path);
            key.clear();
            password.clear();
        }
        self.focus = 2;
    }

    /// Put the open database on the list, when the setting allows it.
    pub(super) fn remember_opened(&mut self) {
        let Some(r) = &self.reader else { return };
        if self.recovery {
            return;
        }
        if let Ok(path) = std::path::absolute(&r.source.requested) {
            self.settings.opened(&path);
        }
    }
}
