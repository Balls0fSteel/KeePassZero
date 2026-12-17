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
//!   revision; a refused command changes nothing.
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
//! Limits: bytes that cross into Swift (`Data`, `String`) are copies the Swift runtime
//! frees without wiping, and UniFFI's transfer buffers are freed unwiped too. Hardware-key credentials (challenge-response) arrive in
//! M7 as a callback interface; best-effort `mlock` of key buffers is left for M4.
//!
//! The only crate allowed `unsafe` (D17): UniFFI's generated scaffolding needs it. Our own
//! is one `setrlimit` call in [`harden_process`].

mod cancel;
mod command;
mod error;
mod records;
mod secret;
mod tools;
mod vault;

pub use cancel::CancelToken;
pub use command::{Command, Credentials, EntryEdit};
pub use error::VaultError;
/// The wiping containers secrets cross the FFI in (see the `secret` module).
pub use kpz_kdbx::secret::{SecretBytes, SecretString};
pub use records::{
    ApplyResult, AttachmentInfo, CipherKind, CompressionKind, DeletionKind, EntryDetail, EntrySummary,
    FieldInfo, GroupInfo, KdfSettings, MatchLevel, MatchOptions, MergeReport, NewVaultSettings, OtpCode,
    SaveOptions, SearchOptions, UrlMatch, VaultInfo,
};
pub use tools::{
    CharsetProfile, PassphraseProfile, PasswordProfile, StrengthEstimate, StrengthRating, Weakness,
    estimate_strength, generate_password, harden_process, profile_entropy,
};
pub use vault::Vault;

uniffi::setup_scaffolding!();
