//! Which edition is running (D25): the portable exe, or the Microsoft Store (MSIX) package.
//!
//! The same binary serves both. A packaged app keeps its app data (settings, backups, Hello
//! files) in the package's private store, and Windows removes it on uninstall; databases live
//! wherever the user keeps them. The Store edition has no browser support. Detection asks
//! Windows whether the process has a package identity; nothing a user could set changes it.

/// Why browser support is not offered in the Store edition.
pub const BROWSER_UNAVAILABLE: &str = "Browser support: not available in the Microsoft Store version; \
     the portable download from GitHub has it.";

/// One line added to the Recover hint and screen in the Store edition.
pub const RECOVERY_NOTE: &str =
    "Backups and drafts are kept inside the app and are removed if you uninstall it.";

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
    fn the_override_is_scoped_and_the_test_program_is_portable() {
        assert!(!packaged(), "a plain test program has no package identity");
        assert!(with_edition(true, packaged));
        assert!(!with_edition(false, packaged));
        assert!(!packaged());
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
