//! Native-messaging manifests on Windows and Linux (M8, D16, D24). A browser on Linux finds
//! the host by a file in its settings folder, a browser on Windows by a
//! registry value under `HKCU\Software\<vendor>\NativeMessagingHosts\<host name>` whose
//! default value is the path of a manifest JSON file; the manifest names the proxy.
//!
//! - In `%LOCALAPPDATA%\KeePassZero\`, VaultBadger has separate Chromium and Firefox manifests.
//!   Optional KeePassXC-Browser support keeps its Chrome-family and Firefox manifests.
//! - Registering the optional host can replace KeePassXC's registration. The UI
//!   asks before replacing either host and only removes our own registrations.
//! - The registry calls are in the Windows app (`browser_registry.rs`).
//! - Only HKCU is written (no administrator rights), nothing outside the current user.
//! - The registry root is a parameter, so tests use their own subkey and never touch the
//!   real browser keys.
//!
//! KeePassXC-Browser's host name and ids were checked on 2026-12-28: the name by running the
//! extension, the ids in the stores of Chrome, Edge and Firefox.

use std::path::{Path, PathBuf};

/// Only VaultBadger's Chrome Web Store ID (also used by Brave) and Firefox add-on ID.
pub const VAULTBADGER_HOST: &str = "org.vaultbadger.browser";
pub const VAULTBADGER_ORIGIN: &str = "chrome-extension://comkdniddfndmdkfkhenophapopaenpp/";
pub const VAULTBADGER_FIREFOX_ID: &str = "{0c3791a1-0e91-4bc4-a1ec-d54ea33f198b}";

/// The host name the KeePassXC-Browser extension connects to.
pub const HOST_NAME: &str = "org.keepassxc.keepassxc_browser";
/// The extension's ids in the Chrome Web Store and among the Edge add-ons.
pub const CHROME_ORIGINS: [&str; 2] = [
    "chrome-extension://oboonakemofpalcgghocfoadofidjkkk/",
    "chrome-extension://pdffhmdngciaglkoonimfcmckehcpafo/",
];
/// The extension's id in Firefox.
pub const FIREFOX_EXTENSIONS: [&str; 1] = ["keepassxc-browser@keepassxc.org"]; // public extension ID; privacy-check: allow
/// The registry root below HKCU for real use.
pub const REGISTRY_ROOT: &str = "Software";
/// Folder of the manifests under `%LOCALAPPDATA%`.
pub const MANIFEST_FOLDER: &str = "KeePassZero";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Browser {
    Chrome,
    Chromium,
    Edge,
    Brave,
    Vivaldi,
    Firefox,
}

impl Browser {
    pub const ALL: [Browser; 6] = [
        Browser::Chrome,
        Browser::Chromium,
        Browser::Edge,
        Browser::Brave,
        Browser::Vivaldi,
        Browser::Firefox,
    ];

    /// One row per Windows host key. Brave 1.101 reads Chromium's key, not
    /// the BraveSoftware key written by Beta 7. Linux uses separate files.
    pub const WINDOWS: [Browser; 5] = [
        Browser::Chrome,
        Browser::Brave,
        Browser::Edge,
        Browser::Vivaldi,
        Browser::Firefox,
    ];

    pub fn title(self) -> &'static str {
        match self {
            Browser::Chrome => "Google Chrome",
            Browser::Chromium => "Chromium",
            Browser::Edge => "Microsoft Edge",
            Browser::Brave => "Brave",
            Browser::Vivaldi => "Vivaldi",
            Browser::Firefox => "Firefox",
        }
    }

    pub fn is_firefox(self) -> bool {
        self == Browser::Firefox
    }

    /// The browser's key below the root, without `NativeMessagingHosts`.
    fn vendor_key(self) -> &'static str {
        match self {
            Browser::Chrome => r"Google\Chrome",
            Browser::Chromium | Browser::Brave => "Chromium",
            Browser::Edge => r"Microsoft\Edge",
            Browser::Vivaldi => "Vivaldi",
            Browser::Firefox => "Mozilla",
        }
    }

    /// The key (below HKCU) whose default value is the manifest path.
    pub fn registry_key(self, root: &str) -> String {
        self.key_for_host(root, HOST_NAME)
    }

    fn key_for_host(self, root: &str, host: &str) -> String {
        format!(r"{root}\{}\NativeMessagingHosts\{host}", self.vendor_key())
    }

    /// File name of the manifest: Chrome-family browsers share one, Firefox has its own.
    pub fn manifest_file_name(self) -> &'static str {
        if self.is_firefox() {
            "org.keepassxc.keepassxc_browser.firefox.json"
        } else {
            "org.keepassxc.keepassxc_browser.chrome.json"
        }
    }

    pub fn manifest_path(self, dir: &Path) -> PathBuf {
        dir.join(self.manifest_file_name())
    }
}

/// A separate registration per browser and extension, even when both share one proxy.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WindowsConnection {
    VaultBadgerBrave,
    VaultBadgerChrome,
    VaultBadgerFirefox,
    KeePassXC(Browser),
}

impl WindowsConnection {
    pub const VAULTBADGER: [Self; 3] = [
        Self::VaultBadgerBrave,
        Self::VaultBadgerChrome,
        Self::VaultBadgerFirefox,
    ];

    pub fn all() -> impl Iterator<Item = Self> {
        Self::VAULTBADGER
            .into_iter()
            .chain(Browser::WINDOWS.map(Self::KeePassXC))
    }

    pub fn browser(self) -> Browser {
        match self {
            Self::VaultBadgerBrave => Browser::Brave,
            Self::VaultBadgerChrome => Browser::Chrome,
            Self::VaultBadgerFirefox => Browser::Firefox,
            Self::KeePassXC(browser) => browser,
        }
    }

    pub fn registry_key(self, root: &str) -> String {
        match self {
            Self::KeePassXC(browser) => browser.registry_key(root),
            _ => self.browser().key_for_host(root, VAULTBADGER_HOST),
        }
    }

    pub fn manifest_file_name(self) -> &'static str {
        match self {
            Self::KeePassXC(browser) => browser.manifest_file_name(),
            Self::VaultBadgerFirefox => "org.vaultbadger.browser.firefox.json",
            _ => "org.vaultbadger.browser.json",
        }
    }

    pub fn manifest_path(self, dir: &Path) -> PathBuf {
        dir.join(self.manifest_file_name())
    }

    pub fn manifest_json(self, proxy: &Path) -> String {
        match self {
            Self::KeePassXC(browser) => manifest_json(browser, proxy),
            Self::VaultBadgerFirefox => host_json(
                VAULTBADGER_HOST,
                proxy,
                "allowed_extensions",
                &[VAULTBADGER_FIREFOX_ID],
            ),
            _ => host_json(VAULTBADGER_HOST, proxy, "allowed_origins", &[VAULTBADGER_ORIGIN]),
        }
    }
}

/// `%LOCALAPPDATA%\KeePassZero`.
pub fn default_manifest_dir() -> Option<PathBuf> {
    let base = std::env::var_os("LOCALAPPDATA").filter(|v| !v.is_empty())?;
    Some(Path::new(&base).join(MANIFEST_FOLDER))
}

fn json_string(s: &str) -> String {
    let mut out = String::from("\"");
    for c in s.chars() {
        match c {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            c if (c as u32) < 0x20 => out.push_str(&format!("\\u{:04x}", c as u32)),
            c => out.push(c),
        }
    }
    out.push('"');
    out
}

/// KeePassXC-Browser's manifest, also used by Linux.
pub fn manifest_json(browser: Browser, proxy_path: &Path) -> String {
    if browser.is_firefox() {
        host_json(HOST_NAME, proxy_path, "allowed_extensions", &FIREFOX_EXTENSIONS)
    } else {
        host_json(HOST_NAME, proxy_path, "allowed_origins", &CHROME_ORIGINS)
    }
}

fn host_json(name: &str, proxy_path: &Path, permission: &str, ids: &[&str]) -> String {
    let list = ids
        .iter()
        .map(|id| json_string(id))
        .collect::<Vec<_>>()
        .join(", ");
    format!(
        "{{\n  \"name\": {},\n  \"description\": \"VaultBadger browser support\",\n  \"path\": {},\n  \"type\": \"stdio\",\n  \"{permission}\": [{list}]\n}}\n",
        json_string(name),
        json_string(&proxy_path.to_string_lossy()),
    )
}

/// What a browser's registry key says.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Registration {
    /// Nothing registered for this browser.
    None,
    /// Registered, and it points at our manifest.
    Ours,
    /// Registered for something else: most likely KeePassXC. Installing replaces it. The
    /// value is the manifest path found there.
    Other(String),
}

#[cfg(test)]
mod tests {
    #![allow(
        clippy::unwrap_used,
        clippy::expect_used,
        clippy::indexing_slicing,
        clippy::panic
    )]

    use super::*;
    use serde_json::Value;

    #[test]
    fn vaultbadger_uses_separate_keys_and_an_exclusive_origin() {
        let proxy = Path::new(r"C:\Apps\VaultBadger\vaultbadger-proxy.exe");
        let keys = [
            r"Software\Chromium\NativeMessagingHosts\org.vaultbadger.browser",
            r"Software\Google\Chrome\NativeMessagingHosts\org.vaultbadger.browser",
            r"Software\Mozilla\NativeMessagingHosts\org.vaultbadger.browser",
        ];
        assert_eq!(keys.len(), WindowsConnection::VAULTBADGER.len());
        for (target, key) in WindowsConnection::VAULTBADGER.into_iter().zip(keys) {
            assert_eq!(target.registry_key("Software"), key);
            assert_ne!(target.manifest_file_name(), target.browser().manifest_file_name());
            let v: Value = serde_json::from_str(&target.manifest_json(proxy)).unwrap();
            assert_eq!(v["name"], "org.vaultbadger.browser");
            assert_eq!(v["path"], proxy.to_string_lossy().as_ref());
            assert_eq!(v["type"], "stdio");
            if target.browser().is_firefox() {
                assert_ne!(
                    target.manifest_file_name(),
                    WindowsConnection::VaultBadgerChrome.manifest_file_name()
                );
                assert_eq!(
                    v["allowed_extensions"],
                    serde_json::json!([VAULTBADGER_FIREFOX_ID])
                );
                assert!(v.get("allowed_origins").is_none());
                assert!(!FIREFOX_EXTENSIONS.contains(&VAULTBADGER_FIREFOX_ID));
            } else {
                assert_eq!(v["allowed_origins"], serde_json::json!([VAULTBADGER_ORIGIN]));
                assert!(v.get("allowed_extensions").is_none());
                assert!(!CHROME_ORIGINS.contains(&VAULTBADGER_ORIGIN));
            }
        }
    }

    #[test]
    fn chrome_family_manifest_lists_origins() {
        let json = manifest_json(
            Browser::Chrome,
            Path::new(r"C:\Apps\VaultBadger\vaultbadger-proxy.exe"),
        );
        let v: Value = serde_json::from_str(&json).unwrap();
        assert_eq!(v["name"], HOST_NAME);
        assert_eq!(v["type"], "stdio");
        assert_eq!(v["path"], r"C:\Apps\VaultBadger\vaultbadger-proxy.exe");
        assert_eq!(
            v["allowed_origins"].as_array().unwrap().len(),
            CHROME_ORIGINS.len()
        );
        assert!(v["allowed_origins"][0].as_str().unwrap().ends_with('/'));
        assert!(v.get("allowed_extensions").is_none());
    }

    #[test]
    fn firefox_manifest_lists_extensions() {
        let path = "C:\\a b\\\"quoted\".exe";
        let json = manifest_json(Browser::Firefox, Path::new(path));
        let v: Value = serde_json::from_str(&json).unwrap();
        assert_eq!(v["path"], path);
        assert_eq!(v["allowed_extensions"][0], FIREFOX_EXTENSIONS[0]);
        assert!(v.get("allowed_origins").is_none());
    }

    #[test]
    fn keys_files_and_ids() {
        assert_eq!(
            Browser::Chrome.registry_key("Software"),
            r"Software\Google\Chrome\NativeMessagingHosts\org.keepassxc.keepassxc_browser"
        );
        assert_eq!(
            Browser::Firefox.registry_key("Software"),
            r"Software\Mozilla\NativeMessagingHosts\org.keepassxc.keepassxc_browser"
        );
        assert_eq!(
            Browser::Edge.registry_key(r"Software\T"),
            r"Software\T\Microsoft\Edge\NativeMessagingHosts\org.keepassxc.keepassxc_browser"
        );
        assert_eq!(
            Browser::Brave.registry_key("S"),
            Browser::Chromium.registry_key("S")
        );
        let mut keys: Vec<_> = Browser::WINDOWS.iter().map(|b| b.registry_key("S")).collect();
        keys.sort();
        keys.dedup();
        assert_eq!(keys.len(), Browser::WINDOWS.len());
        assert_ne!(
            Browser::Chrome.manifest_file_name(),
            Browser::Firefox.manifest_file_name()
        );
        assert_eq!(
            Browser::Brave.manifest_file_name(),
            Browser::Chrome.manifest_file_name()
        );
    }
}
