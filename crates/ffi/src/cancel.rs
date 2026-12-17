//! A token that cancels a running key derivation (open, save, verify, merge).

/// Pass one to `Vault.open`, `save`, `verifySaved` or `merge` and call `cancel()` from
/// another thread to stop the key derivation; the call then fails with
/// `VaultError.Cancelled`. AES-KDF stops within milliseconds. Argon2 cannot be interrupted:
/// the call returns within about 50 ms while the abandoned run finishes in the background
/// and its result is wiped. A cancelled token stays cancelled; use a new one per attempt.
#[derive(Debug, Default, uniffi::Object)]
pub struct CancelToken(pub(crate) kpz_kdbx::CancelToken);

#[uniffi::export]
impl CancelToken {
    #[uniffi::constructor]
    pub fn new() -> Self {
        Self::default()
    }

    pub fn cancel(&self) {
        self.0.cancel();
    }

    pub fn is_cancelled(&self) -> bool {
        self.0.is_cancelled()
    }
}
