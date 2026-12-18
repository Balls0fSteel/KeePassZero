//! Native-messaging registration on Windows (M8, D16, D24). A browser finds the host by a
//! registry value under `HKCU\Software\<vendor>\NativeMessagingHosts\<host name>` whose
//! default value is the path of a manifest JSON file; the manifest names the proxy.
//!
//! - The manifests live in `%LOCALAPPDATA%\KeePassZero\`, one for the Chrome family
//!   (`allowed_origins`) and one for Firefox (`allowed_extensions`).
//! - The host name is the one the unmodified KeePassXC-Browser extension looks for, so
//!   installing **replaces KeePassXC's registration** if it is there (same name, same
//!   key). [`registration`] tells first: [`Registration::Other`] means another program
//!   (KeePassXC) is registered, and the UI should warn before [`install`]. [`remove`]
//!   deletes only a registration that points at our manifest.
//! - Only HKCU is written (no administrator rights), nothing outside the current user.
//! - The registry root is a parameter, so tests use their own subkey and never touch the
//!   real browser keys.
//!
//! The extension ids are from memory of the store listings (as on the Mac) and
//! [`EXTENSION_IDS_VERIFIED`] stays false until the hand check; the UI must say so.
#![cfg_attr(not(windows), allow(dead_code))] // only the Windows build uses the registry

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

#[cfg(all(windows, test))]
pub use registry::{delete_tree, set_default};
#[cfg(windows)]
pub use registry::{install, registration, remove};

#[cfg(windows)]
mod registry {
    use super::*;
    use kpz_browser::winpipe::{string_from_wide, wide};
    use std::io;
    use std::ptr::{null, null_mut};
    use windows_sys::Win32::Foundation::{ERROR_FILE_NOT_FOUND, ERROR_PATH_NOT_FOUND, ERROR_SUCCESS};
    use windows_sys::Win32::System::Registry::{
        HKEY, HKEY_CURRENT_USER, KEY_QUERY_VALUE, KEY_SET_VALUE, REG_OPTION_NON_VOLATILE, REG_SZ,
        RegCloseKey, RegCreateKeyExW, RegDeleteKeyW, RegOpenKeyExW, RegQueryValueExW, RegSetValueExW,
    };

    fn check(code: u32) -> io::Result<()> {
        if code == ERROR_SUCCESS {
            Ok(())
        } else {
            Err(io::Error::from_raw_os_error(code as i32))
        }
    }

    /// The default value of `HKCU\<key>`, `None` when the key or value is not there.
    fn read_default(key: &str) -> io::Result<Option<String>> {
        let wkey = wide(key);
        let mut h: HKEY = null_mut();
        // SAFETY: valid key name and out pointer; closed below.
        let code = unsafe { RegOpenKeyExW(HKEY_CURRENT_USER, wkey.as_ptr(), 0, KEY_QUERY_VALUE, &mut h) };
        if code == ERROR_FILE_NOT_FOUND || code == ERROR_PATH_NOT_FOUND {
            return Ok(None);
        }
        check(code)?;
        let mut size = 0u32;
        // SAFETY: a size query on the default value.
        let code = unsafe { RegQueryValueExW(h, null(), null(), null_mut(), null_mut(), &mut size) };
        let result = if code == ERROR_FILE_NOT_FOUND {
            Ok(None)
        } else if let Err(e) = check(code) {
            Err(e)
        } else {
            let mut buf = vec![0u16; (size as usize).div_ceil(2) + 1];
            let mut size = (buf.len() * 2 - 2) as u32;
            let mut kind = 0u32;
            // SAFETY: the buffer is at least `size` bytes and zero-terminated beyond it.
            let code =
                unsafe { RegQueryValueExW(h, null(), null(), &mut kind, buf.as_mut_ptr().cast(), &mut size) };
            match check(code) {
                Ok(()) if kind == REG_SZ => {
                    // SAFETY: the buffer ends with a zero.
                    Ok(Some(unsafe { string_from_wide(buf.as_ptr()) }))
                }
                Ok(()) => Ok(None),
                Err(e) => Err(e),
            }
        };
        // SAFETY: opened above.
        unsafe { RegCloseKey(h) };
        result
    }

    fn same(a: &str, b: &Path) -> bool {
        a.eq_ignore_ascii_case(&b.to_string_lossy())
    }

    /// What `browser`'s key under `root` says about our manifest in `manifest_dir`.
    pub fn registration(root: &str, browser: Browser, manifest_dir: &Path) -> io::Result<Registration> {
        Ok(match read_default(&browser.registry_key(root))? {
            None => Registration::None,
            Some(v) if same(&v, &browser.manifest_path(manifest_dir)) => Registration::Ours,
            Some(v) => Registration::Other(v),
        })
    }

    /// Write the manifest file and register it for `browser`, replacing any other
    /// registration of the host name (check [`registration`] first and warn).
    pub fn install(root: &str, browser: Browser, proxy_path: &Path, manifest_dir: &Path) -> io::Result<()> {
        std::fs::create_dir_all(manifest_dir)?;
        let manifest = browser.manifest_path(manifest_dir);
        std::fs::write(&manifest, manifest_json(browser, proxy_path))?;
        let wkey = wide(&browser.registry_key(root));
        let mut h: HKEY = null_mut();
        // SAFETY: valid names and out pointers; closed below.
        check(unsafe {
            RegCreateKeyExW(
                HKEY_CURRENT_USER,
                wkey.as_ptr(),
                0,
                null(),
                REG_OPTION_NON_VOLATILE,
                KEY_SET_VALUE,
                null(),
                &mut h,
                null_mut(),
            )
        })?;
        let value = wide(&manifest.to_string_lossy());
        // SAFETY: the default value, UTF-16 with its terminator, byte length given.
        let code = unsafe {
            RegSetValueExW(
                h,
                null(),
                0,
                REG_SZ,
                value.as_ptr().cast(),
                (value.len() * 2) as u32,
            )
        };
        // SAFETY: opened above.
        unsafe { RegCloseKey(h) };
        check(code)
    }

    /// Remove our registration and manifest file. A registration that points elsewhere
    /// (KeePassXC) is left alone. `true` when something of ours was removed.
    pub fn remove(root: &str, browser: Browser, manifest_dir: &Path) -> io::Result<bool> {
        let removed = match registration(root, browser, manifest_dir)? {
            Registration::Ours => {
                let wkey = wide(&browser.registry_key(root));
                // SAFETY: valid key name.
                let code = unsafe { RegDeleteKeyW(HKEY_CURRENT_USER, wkey.as_ptr()) };
                if code != ERROR_FILE_NOT_FOUND {
                    check(code)?;
                }
                true
            }
            Registration::None | Registration::Other(_) => false,
        };
        if removed {
            match std::fs::remove_file(browser.manifest_path(manifest_dir)) {
                Err(e) if e.kind() != std::io::ErrorKind::NotFound => return Err(e),
                _ => {}
            }
        }
        Ok(removed)
    }

    #[cfg(test)]
    pub fn delete_tree(root: &str) {
        use windows_sys::Win32::System::Registry::RegDeleteTreeW;
        let w = wide(root);
        // SAFETY: valid key name; a missing key is fine.
        unsafe { RegDeleteTreeW(HKEY_CURRENT_USER, w.as_ptr()) };
    }

    #[cfg(test)]
    pub fn set_default(key: &str, value: &str) -> io::Result<()> {
        let wkey = wide(key);
        let mut h: HKEY = null_mut();
        // SAFETY: as in `install`.
        check(unsafe {
            RegCreateKeyExW(
                HKEY_CURRENT_USER,
                wkey.as_ptr(),
                0,
                null(),
                REG_OPTION_NON_VOLATILE,
                KEY_SET_VALUE,
                null(),
                &mut h,
                null_mut(),
            )
        })?;
        let v = wide(value);
        // SAFETY: as in `install`.
        let code = unsafe { RegSetValueExW(h, null(), 0, REG_SZ, v.as_ptr().cast(), (v.len() * 2) as u32) };
        // SAFETY: opened above.
        unsafe { RegCloseKey(h) };
        check(code)
    }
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

    #[cfg(windows)]
    mod registry {
        use super::*;
        use crate::browser_manifest::registry::{delete_tree, set_default};

        fn scratch(tag: &str) -> (String, PathBuf) {
            let root = format!(r"Software\KpzTest\{}-{tag}", std::process::id());
            let dir = std::env::temp_dir().join(format!("kpz-manifest-{}-{tag}", std::process::id()));
            (root, dir)
        }

        #[test]
        fn install_registration_and_remove() {
            let (root, dir) = scratch("a");
            let proxy = Path::new(r"C:\x\keepasszero-proxy.exe");
            for b in Browser::ALL {
                assert_eq!(registration(&root, b, &dir).unwrap(), Registration::None);
                install(&root, b, proxy, &dir).unwrap();
                assert_eq!(registration(&root, b, &dir).unwrap(), Registration::Ours);
                let text = std::fs::read_to_string(b.manifest_path(&dir)).unwrap();
                assert_eq!(text, manifest_json(b, proxy));
            }
            // Installing again is fine.
            install(&root, Browser::Chrome, proxy, &dir).unwrap();
            for b in Browser::ALL {
                assert!(remove(&root, b, &dir).unwrap());
                assert_eq!(registration(&root, b, &dir).unwrap(), Registration::None);
                assert!(!b.manifest_path(&dir).exists());
                assert!(!remove(&root, b, &dir).unwrap());
            }
            delete_tree(&root);
            let _ = std::fs::remove_dir_all(&dir);
        }

        #[test]
        fn another_registration_is_reported_replaced_by_install_and_kept_by_remove() {
            let (root, dir) = scratch("b");
            let proxy = Path::new(r"C:\x\keepasszero-proxy.exe");
            let theirs = r"C:\Program Files\Other\other.json";
            set_default(&Browser::Edge.registry_key(&root), theirs).unwrap();
            assert_eq!(
                registration(&root, Browser::Edge, &dir).unwrap(),
                Registration::Other(theirs.to_owned())
            );
            // Remove leaves another program's registration alone.
            assert!(!remove(&root, Browser::Edge, &dir).unwrap());
            assert_eq!(
                registration(&root, Browser::Edge, &dir).unwrap(),
                Registration::Other(theirs.to_owned())
            );
            // Install takes the name over.
            install(&root, Browser::Edge, proxy, &dir).unwrap();
            assert_eq!(
                registration(&root, Browser::Edge, &dir).unwrap(),
                Registration::Ours
            );
            delete_tree(&root);
            let _ = std::fs::remove_dir_all(&dir);
        }
    }
}
