//! Which edition is running (D25): the portable exe, or the Microsoft Store (MSIX) package.
//!
//! The same binary serves both. A packaged app keeps its app data (settings, backups, Hello
//! files) in the package's private store, and Windows removes it on uninstall; databases live
//! wherever the user keeps them. The Store edition has no browser support. Detection asks
//! Windows whether the process has a package identity; nothing a user could set changes it.

/// An in-place upgrade retains paths referenced by each Windows user's browser and
/// Run key. Never look for both names: a stray helper must not become trusted.
pub fn installed_helpers(exe: &std::path::Path) -> (&'static str, &'static str) {
    if exe
        .file_name()
        .and_then(|n| n.to_str())
        .is_some_and(|s| s.eq_ignore_ascii_case("KeePassZero.exe"))
    {
        ("keepasszero-proxy.exe", "keepasszero-updater.exe")
    } else {
        ("vaultbadger-proxy.exe", "vaultbadger-updater.exe")
    }
}

/// Why browser support is not offered in the Store edition.
pub const BROWSER_UNAVAILABLE: &str = "Browser support: not available in the Microsoft Store version; \
     the portable download from GitHub has it.";

/// One line added to the Recover hint and screen in the Store edition.
pub const RECOVERY_NOTE: &str =
    "Backups and drafts are kept inside the app and are removed if you uninstall it.";

/// Title of the Store-edition guide (first start and Menu > About the Store version).
pub const GUIDE_TITLE: &str = "About the Microsoft Store version";

/// The Store-edition guide text, shown at the first start and from the menu.
pub const GUIDE_TEXT: &str = "This version works like the portable version, with two differences:\n\n\
\u{2022} Browser: it cannot connect to the KeePassXC-Browser extension. If you want your browser to fill in passwords, use the portable version from the VaultBadger releases page on GitHub instead.\n\n\
\u{2022} Your data inside the app: settings, recent files, Windows Hello, backups and drafts of unsaved changes are kept inside the app. Uninstalling it removes them. Your databases are not affected; they stay wherever you keep them.\n\n\
Keep your database in a folder you back up. Before you uninstall, open Recover\u{2026} to check for drafts.\n\n\
You can install both versions. They keep their settings separately and can open the same database.";

/// Whether the guide is due at start: only the Store edition, and only until it was shown once.
pub fn guide_due(packaged: bool, shown: bool) -> bool {
    packaged && !shown
}

/// Whether this process runs as an installed MSIX package.
pub fn packaged() -> bool {
    #[cfg(test)]
    if let Some(forced) = OVERRIDE.with(std::cell::Cell::get) {
        return forced;
    }
    detected()
}

/// `text`, with the Store-edition recovery line added when `packaged`.
pub fn with_recovery_note(text: &str, packaged: bool) -> String {
    if packaged {
        format!("{text}\n{RECOVERY_NOTE}")
    } else {
        text.to_owned()
    }
}

#[cfg(windows)]
fn detected() -> bool {
    use std::sync::OnceLock;
    use windows_sys::Win32::Foundation::ERROR_INSUFFICIENT_BUFFER;
    use windows_sys::Win32::Storage::Packaging::Appx::GetCurrentPackageFullName;
    static PACKAGED: OnceLock<bool> = OnceLock::new();
    *PACKAGED.get_or_init(|| {
        let mut len = 0u32;
        // SAFETY: a length query with no buffer; `len` is a valid out pointer.
        let status = unsafe { GetCurrentPackageFullName(&mut len, std::ptr::null_mut()) };
        // A packaged process has a name, so the empty buffer is "too small". No package
        // (APPMODEL_ERROR_NO_PACKAGE, 15700) and any unexpected error mean the portable
        // edition: never a crash.
        status == ERROR_INSUFFICIENT_BUFFER
    })
}

#[cfg(not(windows))]
fn detected() -> bool {
    false
}

#[cfg(test)]
thread_local! {
    static OVERRIDE: std::cell::Cell<Option<bool>> = const { std::cell::Cell::new(None) };
}

/// Run `f` as if the edition were `packaged`, on this thread only (tests).
#[cfg(test)]
pub fn with_edition<R>(packaged: bool, f: impl FnOnce() -> R) -> R {
    struct Reset;
    impl Drop for Reset {
        fn drop(&mut self) {
            OVERRIDE.with(|o| o.set(None));
        }
    }
    OVERRIDE.with(|o| o.set(Some(packaged)));
    let _reset = Reset;
    f()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_a_legacy_installation_uses_legacy_helper_names() {
        use std::path::Path;
        assert_eq!(
            installed_helpers(Path::new("KEEPASSZERO.exe")),
            ("keepasszero-proxy.exe", "keepasszero-updater.exe")
        );
        for app in [
            "VaultBadger.exe",
            "vaultbadger-windows-1.0.0-x64.exe",
            "Other.exe",
        ] {
            assert_eq!(
                installed_helpers(Path::new(app)),
                ("vaultbadger-proxy.exe", "vaultbadger-updater.exe")
            );
        }
    }

    #[test]
    fn the_override_is_scoped_and_the_test_program_is_portable() {
        assert!(!packaged(), "a plain test program has no package identity");
        assert!(with_edition(true, packaged));
        assert!(!with_edition(false, packaged));
        assert!(!packaged());
    }

    #[test]
    fn the_guide_is_due_only_in_the_store_edition_until_shown() {
        assert!(guide_due(true, false));
        assert!(!guide_due(true, true));
        assert!(!guide_due(false, false));
        assert!(!guide_due(false, true));
        assert!(GUIDE_TEXT.starts_with("This version works like the portable version"));
        assert!(GUIDE_TEXT.contains("Recover\u{2026}"));
        assert!(GUIDE_TEXT.ends_with("open the same database."));
    }

    #[test]
    fn the_recovery_line_is_only_for_the_store_edition() {
        assert_eq!(with_recovery_note("Hint.", false), "Hint.");
        assert_eq!(
            with_recovery_note("Hint.", true),
            "Hint.\nBackups and drafts are kept inside the app and are removed if you uninstall it."
        );
    }
}
