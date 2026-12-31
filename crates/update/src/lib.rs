//! Updates of the installed Windows app (D46).
//!
//! The project website has one small text file, the **list**, that names the newest versions and,
//! for each, the size and SHA-256 of its setup programs. It is signed with a key that is not on
//! GitHub, so neither the website, nor the release page, nor whoever controls them can make an
//! installed VaultBadger run something the owner did not sign.
//!
//! - [`version`]: version numbers and their order.
//! - [`list`]: the list, its signature and what it offers to a version.
//! - [`keys`]: the public keys this build trusts.
//! - `windows`: the updater program `vaultbadger-updater.exe`, the only part of the Windows
//!   app that opens a connection. The app starts it, reads its words and never links it.
//!
//! `kpz-release` (feature `release-tool`) is the owner's side: it makes the key and signs the list.
pub mod keys;
pub mod list;
pub mod version;
#[cfg(windows)]
#[allow(unsafe_code)]
pub mod windows;

/// Where the list is.
pub const LIST_URL: &str = "https://balls0fsteel.github.io/VaultBadger/update.txt";
/// Where a version's files are, followed by `/v<version>/<file>`.
pub const FILES_URL: &str = "https://github.com/Balls0fSteel/VaultBadger/releases/download";

/// The architecture in the names of the release files.
pub const ARCH: &str = if cfg!(target_arch = "aarch64") {
    "arm64"
} else {
    "x64"
};
