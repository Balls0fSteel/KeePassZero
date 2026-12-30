//! `kpz-ffi`: the one surface frontends see, UniFFI bindings over `kpz-core` (D7).
//!
//! Shape:
//!
//! - **Synchronous.** No async runtime; Swift wraps each [`Vault`] in an actor and calls it
//!   off the main thread. Opening and saving run the KDF and can take a second or more.
//! - **Cancellable KDF.** `open`, `save`, `verify_saved` and `merge` take an optional
//!   [`CancelToken`] (`nil` by default in Swift); cancelling it from another thread ends the
//!   call with `Cancelled`.
//! - **Bytes in, bytes out (D6).** `Vault::open` takes the file's bytes, `Vault::save`
//!   returns new ones; the platform does the I/O and the safe-save steps, calling
//!   `Vault::verify_saved` on the bytes it read back before replacing the file (D11).
//! - **No clock.** Every call that changes something or depends on the time takes
//!   `now_unix` (seconds), so tests are deterministic.
//! - **Snapshots without secrets.** [`Vault::groups`], [`Vault::entries`] and
//!   [`Vault::entry`] return plain records the UI can keep; sensitive fields show their
//!   name and flags only, attachments their size. A secret comes only from an explicit
//!   call: [`Vault::reveal`], [`Vault::resolve`], [`Vault::attachment`], [`Vault::totp`],
//!   [`generate_password`].
//! - **Edits are commands.** [`Vault::apply`] performs one [`Command`] and returns the new
//!   revision; a refused command changes nothing. [`Vault::undo`] and [`Vault::redo`] step
//!   through whole-model snapshots (the `undo` module); key and header changes, a merge
//!   that changed something, and lock clear them.
//! - **Ids** cross as 32 lower-case hex digits (`kpz_core::Uuid`'s `Display`), times as
//!   `i64` Unix seconds.
//! - **Errors** are [`VaultError`], variants without data, so no message can carry a
//!   value, title or path.
//! - **Locking** ([`Vault::lock`]) drops the decrypted model and the key; later calls give
//!   `Locked`.
//!
//! - **Secrets in** (credentials, field values and attachment bytes of edits) and the
//!   generator's output are UniFFI custom types over wiping containers (`SecretBytes` is
//!   `Data` in Swift, `SecretString` is `String`): Rust holds them wiped on drop from the
//!   moment they are lifted, whatever path the call takes.
//!
//! - **Quick unlock (D20).** [`Vault::quick_unlock_material`] gives the bytes the app
//!   wraps with its Secure Enclave key (composite key, transformed key, KDF fingerprint;
//!   format in the `quick` module); [`Vault::open_with_quick_unlock`] opens with them,
//!   without a KDF run while the file's KDF is unchanged. [`Vault::unlock_path`] says which.
//! - **KDF outside the lock.** `save`, `verify_saved` and `merge` run their KDF without
//!   holding the vault, so [`Vault::lock`] returns at once (and cancels that KDF).
//!
//! Limits: bytes that cross into Swift (`Data`, `String`) are copies the Swift runtime
//! frees without wiping, and UniFFI's transfer buffers are freed unwiped too (that includes
//! a hardware key's 20-byte response, which crosses as `Data`).
//!
//! - **Hardware keys (D15, M7).** [`Vault::open_with_hardware_key`] and
//!   [`Vault::create_with_hardware_key`] take a [`HardwareKey`] callback interface the
//!   platform implements (`respond(challenge) -> 20 bytes`). The device may block while it
//!   waits for a touch, and `save` asks it again for every new KDF seed (D18): call every API
//!   of such a vault off the main thread, as for the KDF. `lock` cannot interrupt a wait
//!   inside the device. Such a vault refuses quick unlock (`Unsupported`) and
//!   `ChangeCredentials`; [`Vault::change_credentials_with_hardware_key`] adds, keeps,
//!   replaces or removes the key (and changes the credentials) instead.
//!
//! - **Browser support (D16, M8).** [`BrowserConnection`] answers the raw messages of one
//!   browser connection from the open [`Vault`]; the app implements [`BrowserHost`] to ask the
//!   user (pairing, per-request consent) and to save. See the `browser` module.
//!
//! The only crate allowed `unsafe` (D17): UniFFI's generated scaffolding needs it. Native
//! calls cover crash policy in [`harden_process`], best-effort key memory locking
//! in `locked`, the feature reports of a hardware key in `hidraw` (Linux) and the optional
//! Windows desktop executable.

mod browser;
mod cancel;
mod command;
#[cfg(feature = "desktop-edit")]
pub mod desktop;
mod error;
mod health;
#[cfg(all(target_os = "linux", feature = "desktop-edit"))]
pub mod hidraw;
mod hwkey;
mod locked;
mod quick;
mod records;
mod secret;
mod tools;
mod transfer;
mod undo;
mod vault;

pub use browser::{
    BrowserConnection, BrowserConsent, BrowserConsentKind, BrowserHost, BrowserHostError,
    BrowserPasskeyChoice, BrowserPasskeyRequest, BrowserPasskeySave, BrowserVerification,
    browser_socket_path,
};
pub use cancel::CancelToken;
pub use command::{Command, CommandKind, Credentials, EntryEdit, GroupEdit};
pub use error::VaultError;
pub use health::{HealthItem, HealthReport, PasswordExpiry};
pub use hwkey::{HardwareKey, HardwareKeyError, HidReports, YubiKeyOtp};
/// The wiping containers secrets cross the FFI in (see the `secret` module).
pub use kpz_kdbx::secret::{SecretBytes, SecretString};
pub use records::{
    ApplyResult, AttachmentInfo, CipherKind, CompressionKind, CredentialIdentity, CredentialKind,
    CustomIconInfo, DatabaseSettings, DeletionKind, EntryDetail, EntrySummary, FieldInfo, GroupInfo,
    HistoryComparison, HistoryVersion, KdfSettings, MatchLevel, MatchOptions, MergeReport, NewVaultSettings,
    OtpCode, PasskeyAssertion, PasskeyInfo, PasskeyRegistration, SaveOptions, SearchOptions, TagInfo,
    UndoState, UnlockPath, UrlMatch, VaultInfo,
};
#[cfg(target_os = "linux")]
pub use tools::deny_memory_access;
pub use tools::{
    CharsetProfile, EntryBadge, KdfCost, KdfFamily, KdfWeakness, OneTimeCodeAlgorithm, OneTimeCodeSettings,
    OneTimeCodeSetup, PassphraseProfile, PasswordProfile, StrengthEstimate, StrengthRating,
    UNUSUAL_AES_ROUNDS, UNUSUAL_ARGON2_MEMORY, UNUSUAL_ARGON2_WORK, Weakness, entry_badge, estimate_strength,
    generate_password, harden_process, kdf_cost, kdf_cost_slice, kdf_cost_weakness, kdf_settings_weakness,
    new_key_file, one_time_code_link, one_time_code_preview, one_time_code_setup, profile_entropy,
    quick_unlock_skips_kdf, read_one_time_code,
};
pub use transfer::{ImportError, ImportFile, ImportFormat, ImportSummary};
pub use vault::Vault;

uniffi::setup_scaffolding!();
