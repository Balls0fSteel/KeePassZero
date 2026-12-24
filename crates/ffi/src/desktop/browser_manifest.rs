//! Native-messaging manifests on Windows and Linux (M8, D16, D24). A browser on Linux finds
//! the host by a file in its settings folder, a browser on Windows by a
//! registry value under `HKCU\Software\<vendor>\NativeMessagingHosts\<host name>` whose
//! default value is the path of a manifest JSON file; the manifest names the proxy.
//!
//! - The manifests live in `%LOCALAPPDATA%\KeePassZero\`, one for the Chrome family
//!   (`allowed_origins`) and one for Firefox (`allowed_extensions`).
//! - The host name is the one the unmodified KeePassXC-Browser extension looks for, so
//!   installing **replaces KeePassXC's registration** if it is there (same name, same
//!   key). [`Registration::Other`] means another program (KeePassXC) is registered, and the
//!   UI should warn before it replaces that. Only our own registration is ever removed.
//! - The registry calls are in the Windows app (`browser_registry.rs`).
//! - Only HKCU is written (no administrator rights), nothing outside the current user.
//! - The registry root is a parameter, so tests use their own subkey and never touch the
//!   real browser keys.
//!
//! The extension ids are from memory of the store listings (as on the Mac) and
//! [`EXTENSION_IDS_VERIFIED`] stays false until the hand check; the UI must say so.

use std::path::{Path, PathBuf};

/// The host name the KeePassXC-Browser extension connects to. TODO-verify at the hand check.
pub const HOST_NAME: &str = "org.keepassxc.keepassxc_browser";
/// False until the ids below and the host name are checked against the real extension.
pub const EXTENSION_IDS_VERIFIED: bool = false;
/// Chrome Web Store ids of the extension. TODO-verify.
pub const CHROME_ORIGINS: [&str; 2] = [
    "chrome-extension://oboonakemofpalcgghocfoadofidjkkk/",
    "chrome-extension://pdffhmdngciaglkoonimfcmckehcpafo/",
];
/// The extension's id in Firefox. TODO-verify.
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
            Browser::Chromium => "Chromium",
            Browser::Edge => r"Microsoft\Edge",
            Browser::Brave => r"BraveSoftware\Brave-Browser",
            Browser::Vivaldi => "Vivaldi",
            Browser::Firefox => "Mozilla",
        }
    }

    /// The key (below HKCU) whose default value is the manifest path.
    pub fn registry_key(self, root: &str) -> String {
        format!(r"{root}\{}\NativeMessagingHosts\{HOST_NAME}", self.vendor_key())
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

/// The manifest JSON for `browser`, pointing at `proxy_path` (an absolute path).
pub fn manifest_json(browser: Browser, proxy_path: &Path) -> String {
    let list = |items: &[&str]| {
        items
            .iter()
            .map(|i| json_string(i))
            .collect::<Vec<_>>()
            .join(", ")
    };
    let allowed = if browser.is_firefox() {
        format!("\"allowed_extensions\": [{}]", list(&FIREFOX_EXTENSIONS))
    } else {
        format!("\"allowed_origins\": [{}]", list(&CHROME_ORIGINS))
    };
    format!(
        "{{\n  \"name\": {},\n  \"description\": \"KeePassZero browser support\",\n  \"path\": {},\n  \"type\": \"stdio\",\n  {}\n}}\n",
        json_string(HOST_NAME),
        json_string(&proxy_path.to_string_lossy()),
        allowed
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
    fn chrome_family_manifest_lists_origins() {
        let json = manifest_json(
            Browser::Chrome,
            Path::new(r"C:\Apps\KeePassZero\keepasszero-proxy.exe"),
        );
        let v: Value = serde_json::from_str(&json).unwrap();
        assert_eq!(v["name"], HOST_NAME);
        assert_eq!(v["type"], "stdio");
        assert_eq!(v["path"], r"C:\Apps\KeePassZero\keepasszero-proxy.exe");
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
        let mut keys: Vec<_> = Browser::ALL.iter().map(|b| b.registry_key("S")).collect();
        keys.sort();
        keys.dedup();
        assert_eq!(keys.len(), Browser::ALL.len());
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
