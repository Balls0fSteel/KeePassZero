//! The public keys that may sign the list of versions.

/// P-256 public keys as Base64 of their 65-byte uncompressed form, as `kpz-release keygen` prints
/// them. A list signed by any of them is accepted, so a second key can take over from the first:
/// ship it here first, sign with it later. Empty means this build cannot update itself; the
/// packaging script refuses to make a setup program then.
pub const TRUSTED: &[&str] =
    &["BOvcv7e2wAWckYzmUuvP/Gz9c+G5FiZbnzG8a1BibLK9ZaOrcLgjjz9MuAVRLexDU+DLN+lW3FgrgNQa++i3vEI="];

/// The keys this program goes by.
pub fn trusted() -> Vec<String> {
    #[cfg(feature = "test-channel")]
    if let Ok(key) = std::env::var("KPZ_UPDATE_TEST_KEY") {
        return vec![key];
    }
    TRUSTED.iter().map(|k| (*k).to_owned()).collect()
}
