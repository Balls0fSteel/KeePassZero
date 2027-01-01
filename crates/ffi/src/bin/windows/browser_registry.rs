//! The browser registrations in the registry of the current user; what is in them is in
//! `kpz_ffi::desktop::browser_manifest`.
use kpz_browser::winpipe::{string_from_wide, wide};
use kpz_ffi::desktop::browser_manifest::{Browser, Registration, WindowsConnection as Connection};
use std::io;
use std::path::Path;
use std::ptr::{null, null_mut};
use windows_sys::Win32::Foundation::{ERROR_FILE_NOT_FOUND, ERROR_PATH_NOT_FOUND, ERROR_SUCCESS};
use windows_sys::Win32::System::Registry::{
    HKEY, HKEY_CURRENT_USER, KEY_QUERY_VALUE, KEY_SET_VALUE, REG_OPTION_NON_VOLATILE, REG_SZ, RegCloseKey,
    RegCreateKeyExW, RegDeleteKeyW, RegOpenKeyExW, RegQueryValueExW, RegSetValueExW,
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

/// What `target`'s key under `root` says about our manifest in `manifest_dir`.
pub fn registration(root: &str, target: Connection, manifest_dir: &Path) -> io::Result<Registration> {
    Ok(match read_default(&target.registry_key(root))? {
        None => Registration::None,
        Some(v) if same(&v, &target.manifest_path(manifest_dir)) => Registration::Ours,
        Some(v) => Registration::Other(v),
    })
}

/// Whether our manifest is there and names this helper program.
pub fn is_current(target: Connection, proxy_path: &Path, manifest_dir: &Path) -> bool {
    std::fs::read_to_string(target.manifest_path(manifest_dir))
        .is_ok_and(|text| text == target.manifest_json(proxy_path))
}

fn delete_key(key: &str) -> io::Result<()> {
    let wkey = wide(key);
    // SAFETY: valid key name.
    match unsafe { RegDeleteKeyW(HKEY_CURRENT_USER, wkey.as_ptr()) } {
        ERROR_FILE_NOT_FOUND | ERROR_PATH_NOT_FOUND => Ok(()),
        code => check(code),
    }
}

fn legacy_brave_key(root: &str) -> String {
    format!(
        r"{root}\BraveSoftware\Brave-Browser\NativeMessagingHosts\{}",
        kpz_ffi::desktop::browser_manifest::HOST_NAME
    )
}

/// Retire only our own ineffective Beta 7 entry. Never claim the shared
/// Chromium key at startup or modify another application's registration.
fn remove_legacy_brave(root: &str, target: Connection, dir: &Path) -> io::Result<bool> {
    if !matches!(target, Connection::KeePassXC(Browser::Brave | Browser::Chromium)) {
        return Ok(false);
    }
    let key = legacy_brave_key(root);
    if read_default(&key)?.is_some_and(|value| same(&value, &target.manifest_path(dir))) {
        delete_key(&key)?;
        return Ok(true);
    }
    Ok(false)
}

/// Write the manifest file and register it for `target`, replacing any other
/// registration of the host name (check [`registration`] first and warn).
pub fn install(root: &str, target: Connection, proxy_path: &Path, manifest_dir: &Path) -> io::Result<()> {
    std::fs::create_dir_all(manifest_dir)?;
    let manifest = target.manifest_path(manifest_dir);
    std::fs::write(&manifest, target.manifest_json(proxy_path))?;
    let wkey = wide(&target.registry_key(root));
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
    check(code)?;
    // The new connection already works even if the old key cannot be cleaned up.
    let _ = remove_legacy_brave(root, target, manifest_dir);
    Ok(())
}

/// Remove our registration and manifest file. A registration that points elsewhere
/// (KeePassXC) is left alone. `true` when something of ours was removed.
pub fn remove(root: &str, target: Connection, manifest_dir: &Path) -> io::Result<bool> {
    let mut removed = remove_legacy_brave(root, target, manifest_dir)?;
    if registration(root, target, manifest_dir)? == Registration::Ours {
        delete_key(&target.registry_key(root))?;
        removed = true;
    }
    // Each host shares a file among its Chrome-family registrations.
    let shared = Connection::all().any(|other| {
        other.manifest_file_name() == target.manifest_file_name()
            && !matches!(
                registration(root, other, manifest_dir),
                Ok(Registration::None | Registration::Other(_))
            )
    });
    if removed && !shared {
        match std::fs::remove_file(target.manifest_path(manifest_dir)) {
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

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]

    use super::*;
    use Connection::KeePassXC;
    use std::path::PathBuf;

    fn scratch(tag: &str) -> (String, PathBuf) {
        let root = format!(r"Software\KpzTest\{}-{tag}", std::process::id());
        let dir = std::env::temp_dir().join(format!("kpz-manifest-{}-{tag}", std::process::id()));
        (root, dir)
    }

    #[test]
    fn install_registration_and_remove() {
        let (root, dir) = scratch("a");
        let proxy = Path::new(r"C:\x\vaultbadger-proxy.exe");
        let connections: Vec<_> = Connection::all().collect();
        for &b in &connections {
            assert_eq!(registration(&root, b, &dir).unwrap(), Registration::None);
            install(&root, b, proxy, &dir).unwrap();
            assert_eq!(registration(&root, b, &dir).unwrap(), Registration::Ours);
            let text = std::fs::read_to_string(b.manifest_path(&dir)).unwrap();
            assert_eq!(text, b.manifest_json(proxy));
        }
        // Installing again is fine.
        install(&root, KeePassXC(Browser::Chrome), proxy, &dir).unwrap();
        for (at, &b) in connections.iter().enumerate() {
            assert!(remove(&root, b, &dir).unwrap());
            assert_eq!(registration(&root, b, &dir).unwrap(), Registration::None);
            // The others go on working: the file they share stays for them.
            let rest = connections.get(at + 1..).unwrap();
            for other in rest {
                assert_eq!(registration(&root, *other, &dir).unwrap(), Registration::Ours);
                assert!(other.manifest_path(&dir).exists());
            }
            let used = rest
                .iter()
                .any(|o| o.manifest_file_name() == b.manifest_file_name());
            assert_eq!(b.manifest_path(&dir).exists(), used);
            assert!(!remove(&root, b, &dir).unwrap());
        }
        delete_tree(&root);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn brave_uses_the_chromium_key_and_retires_only_our_old_key() {
        let (root, dir) = scratch("brave");
        let proxy = Path::new(r"C:\test\vaultbadger-proxy.exe");
        let old = legacy_brave_key(&root);
        let manifest = Browser::Brave.manifest_path(&dir);
        set_default(&old, &manifest.to_string_lossy()).unwrap();
        assert_eq!(
            registration(&root, KeePassXC(Browser::Brave), &dir).unwrap(),
            Registration::None
        );
        install(&root, Connection::VaultBadgerBrave, proxy, &dir).unwrap();
        assert!(
            read_default(&old).unwrap().is_some(),
            "our extension leaves compatibility keys alone"
        );
        install(&root, KeePassXC(Browser::Brave), proxy, &dir).unwrap();
        assert_eq!(
            registration(&root, KeePassXC(Browser::Chromium), &dir).unwrap(),
            Registration::Ours
        );
        assert!(read_default(&old).unwrap().is_none());
        let theirs = r"C:\Other\host.json";
        set_default(&old, theirs).unwrap();
        remove(&root, KeePassXC(Browser::Brave), &dir).unwrap();
        assert_eq!(read_default(&old).unwrap().as_deref(), Some(theirs));
        assert_eq!(
            registration(&root, KeePassXC(Browser::Chromium), &dir).unwrap(),
            Registration::None
        );
        delete_tree(&root);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn another_registration_is_reported_replaced_by_install_and_kept_by_remove() {
        let (root, dir) = scratch("b");
        let proxy = Path::new(r"C:\x\vaultbadger-proxy.exe");
        let theirs = r"C:\Program Files\Other\other.json";
        set_default(&Browser::Edge.registry_key(&root), theirs).unwrap();
        assert_eq!(
            registration(&root, KeePassXC(Browser::Edge), &dir).unwrap(),
            Registration::Other(theirs.to_owned())
        );
        // Remove leaves another program's registration alone.
        assert!(!remove(&root, KeePassXC(Browser::Edge), &dir).unwrap());
        assert_eq!(
            registration(&root, KeePassXC(Browser::Edge), &dir).unwrap(),
            Registration::Other(theirs.to_owned())
        );
        // Install takes the name over.
        install(&root, KeePassXC(Browser::Edge), proxy, &dir).unwrap();
        assert_eq!(
            registration(&root, KeePassXC(Browser::Edge), &dir).unwrap(),
            Registration::Ours
        );
        delete_tree(&root);
        let _ = std::fs::remove_dir_all(&dir);
    }
}
