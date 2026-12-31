//! What turning browser integration on writes and turning it off removes: a copy of the proxy in
//! the user's data folder, and one native-messaging manifest for each browser. The copy keeps
//! its path when the app moves, is updated or runs from an AppImage.
//!
//! The host name is the one the KeePassXC-Browser extension looks for, so KeePassXC's own
//! manifest has the same file name. It is replaced only when the user says so, kept beside
//! ours, and put back when ours is removed.
use super::manifest::{Browser, HOST_NAME, Registration, manifest_json};
use crate::desktop::settings::write;
use gtk4::glib;
use serde_json::Value;
use std::fs;
use std::io;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};

const PROXY: &str = "vaultbadger-proxy";

#[derive(Clone)]
pub struct Places {
    /// The proxy shipped beside the app.
    pub shipped: PathBuf,
    /// The copy the manifests name.
    pub proxy: PathBuf,
    pub config: PathBuf,
    pub home: PathBuf,
    pub socket: Option<PathBuf>,
}

impl Places {
    pub fn of_user() -> Self {
        Self {
            shipped: std::env::current_exe()
                .ok()
                .and_then(|p| Some(p.parent()?.join(PROXY)))
                .unwrap_or_default(),
            // Installed manifests and their saved predecessors refer to this private path.
            proxy: glib::user_data_dir().join("keepasszero/keepasszero-proxy"),
            config: glib::user_config_dir(),
            home: glib::home_dir(),
            socket: kpz_browser::socket::runtime_socket_path().ok(),
        }
    }

    /// The browser's own folder; it exists once the browser has run.
    fn folder(&self, browser: Browser) -> PathBuf {
        match browser {
            Browser::Chrome => self.config.join("google-chrome"),
            Browser::Chromium => self.config.join("chromium"),
            Browser::Edge => self.config.join("microsoft-edge"),
            Browser::Brave => self.config.join("BraveSoftware/Brave-Browser"),
            Browser::Vivaldi => self.config.join("vivaldi"),
            Browser::Firefox => {
                let [old, new] = self.firefox();
                if old.is_dir() { old } else { new }
            }
        }
    }

    /// Every Firefox looks in the first folder, and from version 164 also in the second, which
    /// new profiles use since 147. Never make the first one: with it there, Firefox takes it
    /// for its profile folder and the user's profile seems to be gone.
    fn firefox(&self) -> [PathBuf; 2] {
        [self.home.join(".mozilla"), self.config.join("mozilla")]
    }

    /// The manifest goes into the folder that only newer versions of Firefox read.
    pub fn needs_firefox_164(&self, browser: Browser) -> bool {
        browser.is_firefox() && !self.firefox()[0].is_dir()
    }

    pub fn manifest(&self, browser: Browser) -> PathBuf {
        Self::manifest_in(browser, &self.folder(browser))
    }

    fn manifest_in(browser: Browser, folder: &Path) -> PathBuf {
        let hosts = if browser.is_firefox() {
            "native-messaging-hosts"
        } else {
            "NativeMessagingHosts"
        };
        folder.join(hosts).join(format!("{HOST_NAME}.json"))
    }

    pub fn browsers(&self) -> Vec<Browser> {
        Browser::ALL
            .into_iter()
            .filter(|b| self.folder(*b).is_dir())
            .collect()
    }

    pub fn registration(&self, browser: Browser) -> Registration {
        self.registered(&self.manifest(browser))
    }

    fn registered(&self, file: &Path) -> Registration {
        if fs::symlink_metadata(file).is_err() {
            return Registration::None;
        }
        // Anything that does not name our copy, a damaged file too, is somebody else's.
        let named = kpz_store::load_bounded(file, 1 << 20)
            .ok()
            .and_then(|f| serde_json::from_slice::<Value>(&f.bytes).ok())
            .and_then(|v| Some(PathBuf::from(v.get("path")?.as_str()?)));
        match named {
            Some(path) if path == self.proxy => Registration::Ours,
            other => Registration::Other(other.unwrap_or_default().to_string_lossy().into()),
        }
    }

    /// Bring the copy of the proxy up to date with the one beside the app.
    pub fn install_proxy(&self) -> io::Result<()> {
        let new = fs::read(&self.shipped)?;
        if fs::read(&self.proxy).is_ok_and(|old| old == new) {
            return Ok(());
        }
        write(&self.proxy, &new, 0o700)
    }

    /// Write our manifest. The caller asked first if another program's is there.
    pub fn register(&self, browser: Browser) -> io::Result<()> {
        let file = self.manifest(browser);
        let theirs = matches!(self.registration(browser), Registration::Other(_));
        if theirs {
            fs::rename(&file, kept(&file))?;
        }
        let done = write(&file, manifest_json(browser, &self.proxy).as_bytes(), 0o600);
        if done.is_err() && theirs {
            // `write` leaves no half-written file, so the old one can go back.
            let _ = fs::rename(kept(&file), &file);
        }
        done
    }

    /// Remove what is ours. `false`: something could not be removed.
    pub fn remove(&self) -> bool {
        let mut done = true;
        let firefox = self
            .firefox()
            .map(|folder| Self::manifest_in(Browser::Firefox, &folder));
        let others = Browser::ALL.into_iter().filter(|b| !b.is_firefox());
        for file in others.map(|b| self.manifest(b)).chain(firefox) {
            let theirs = kept(&file);
            let orphan = theirs.is_file() && !file.exists();
            if orphan || self.registered(&file) == Registration::Ours {
                done &= if theirs.is_file() {
                    fs::rename(theirs, &file).is_ok()
                } else {
                    fs::remove_file(&file).is_ok()
                };
            }
        }
        let gone = match fs::remove_file(&self.proxy) {
            Err(e) => e.kind() == io::ErrorKind::NotFound,
            Ok(()) => true,
        };
        done && gone
    }

    pub fn proxy_ready(&self) -> bool {
        fs::metadata(&self.proxy).is_ok_and(|m| m.is_file() && m.permissions().mode() & 0o100 != 0)
    }
}

/// Where another program's manifest waits while ours is in its place.
fn kept(manifest: &Path) -> PathBuf {
    manifest.with_extension("json.before-keepasszero")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn manifests_are_written_kept_and_removed() -> io::Result<()> {
        let home = std::env::temp_dir().join(format!("kpz-manifests-{}", std::process::id()));
        let _ = fs::remove_dir_all(&home);
        let p = Places {
            shipped: home.join("app/vaultbadger-proxy"),
            proxy: home.join("data/keepasszero/keepasszero-proxy"),
            config: home.join(".config"),
            home: home.clone(),
            socket: None,
        };
        fs::create_dir_all(home.join("app"))?;
        fs::write(&p.shipped, b"one")?;
        assert!(p.browsers().is_empty());
        fs::create_dir_all(home.join(".mozilla"))?;
        fs::create_dir_all(home.join(".config/chromium/NativeMessagingHosts"))?;
        assert!(p.browsers() == [Browser::Chromium, Browser::Firefox]);
        assert!(!p.needs_firefox_164(Browser::Firefox) && !p.needs_firefox_164(Browser::Chromium));
        fs::remove_dir(home.join(".mozilla"))?;
        assert!(p.needs_firefox_164(Browser::Firefox) && !p.needs_firefox_164(Browser::Chromium));
        fs::create_dir(home.join(".mozilla"))?;
        let theirs = br#"{"name":"org.keepassxc.keepassxc_browser","path":"/usr/bin/keepassxc-proxy"}"#;
        fs::write(p.manifest(Browser::Chromium), theirs)?;
        assert!(matches!(
            p.registration(Browser::Chromium),
            Registration::Other(_)
        ));
        assert!(p.registration(Browser::Firefox) == Registration::None);

        p.install_proxy()?;
        assert!(p.proxy_ready() && fs::metadata(&p.proxy)?.permissions().mode() & 0o777 == 0o700);
        fs::write(&p.shipped, b"two")?;
        p.install_proxy()?;
        assert!(fs::read(&p.proxy)? == b"two");
        p.register(Browser::Firefox)?;
        assert!(p.registration(Browser::Firefox) == Registration::Ours);
        let text = fs::read(p.manifest(Browser::Firefox))?;
        let json: Value = serde_json::from_slice(&text)?;
        assert!(json.get("allowed_extensions").is_some() && json.get("allowed_origins").is_none());

        // Without a yes nothing of the other program changes, and removing leaves it alone.
        assert!(p.remove() && !p.proxy_ready());
        assert!(p.registration(Browser::Firefox) == Registration::None);
        assert!(fs::read(p.manifest(Browser::Chromium))? == theirs);

        // With one it comes back when ours goes.
        p.install_proxy()?;
        p.register(Browser::Chromium)?;
        p.register(Browser::Chromium)?;
        assert!(p.registration(Browser::Chromium) == Registration::Ours);
        assert!(p.remove() && fs::read(p.manifest(Browser::Chromium))? == theirs);
        assert!(p.remove() && fs::read(p.manifest(Browser::Chromium))? == theirs);

        // A Firefox without the old folder gets its file in the new one, and no old folder.
        fs::remove_dir_all(home.join(".mozilla"))?;
        assert!(p.browsers() == [Browser::Chromium]);
        fs::create_dir_all(home.join(".config/mozilla"))?;
        p.register(Browser::Firefox)?;
        let new = home.join(".config/mozilla/native-messaging-hosts/org.keepassxc.keepassxc_browser.json");
        assert!(new.is_file() && !home.join(".mozilla").exists());
        // It is removed even when the old folder came since.
        fs::create_dir_all(home.join(".mozilla"))?;
        assert!(p.remove() && !new.exists());

        fs::write(p.manifest(Browser::Chromium), b"damaged")?;
        assert!(matches!(
            p.registration(Browser::Chromium),
            Registration::Other(_)
        ));
        fs::remove_dir_all(&home)
    }
}
