//! The one error type of the FFI. Variants carry no data: nothing a caller can print holds a
//! password, key, field value, title, user name, URL or path (AGENTS.md, rule 4).

use kpz_core::generator::GeneratorError;
use kpz_core::otp::OtpError;
use kpz_core::passkey::PasskeyError;
use kpz_core::{EditError, SaveError};

/// Why a call failed. Swift sees `VaultError` with one case per variant.
#[derive(Debug, Clone, Copy, PartialEq, Eq, uniffi::Error)]
pub enum VaultError {
    /// The credentials do not open this database.
    WrongKey,
    /// The bytes are not a KeePass database.
    NotKdbx,
    /// The file is truncated, altered or internally inconsistent.
    Damaged,
    /// A format, cipher, KDF or setting this build does not handle.
    Unsupported,
    /// A length or parameter is larger than this build allows.
    TooLarge,
    /// The key file is empty or in no known form.
    InvalidKeyFile,
    /// No password, key file or other key part was given where one is needed.
    NoCredentials,
    /// The vault was locked; open it again.
    Locked,
    /// No entry, group, field or attachment with that id or name.
    NotFound,
    /// A malformed id, an out-of-range time, or a change the model refuses (moving the
    /// root group, removing a standard field, ...).
    InvalidArgument,
    /// The key derivation was cancelled through a `CancelToken`.
    Cancelled,
    /// The database was read from KDBX 3.1; saving converts it to 4.1 and needs
    /// `SaveOptions.allowUpgrade`.
    UpgradeRequired,
    /// The saved bytes did not read back as the vault: nothing may be written.
    SaveFailed,
    /// A merge would skip objects, lose extensions or expose deleted entries. Nothing was
    /// merged, so nothing of the other copy can be lost by writing over it.
    MergeConflict,
    /// A hardware key is needed and none answered (not plugged in, no permission).
    HardwareKeyMissing,
    /// The hardware key did not answer in time.
    HardwareKeyTimeout,
    /// The hardware key waited for a touch and none came.
    HardwareKeyNotTouched,
    /// The hardware key gave an unusable answer, or failed in another way.
    HardwareKeyFailed,
    /// The hardware key answered the open-time challenge differently now (another device or
    /// slot secret, or a device that is not deterministic). Nothing was saved: a save would
    /// have changed the database's key.
    HardwareKeyMismatch,
    /// A failure of the system (random generator) or a bug.
    Internal,
}

impl std::fmt::Display for VaultError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(match self {
            VaultError::WrongKey => "the credentials do not open this database",
            VaultError::NotKdbx => "not a KeePass database",
            VaultError::Damaged => "the database is damaged",
            VaultError::Unsupported => "the database uses something this version does not support",
            VaultError::TooLarge => "the database is larger than this version allows",
            VaultError::InvalidKeyFile => "the key file cannot be read",
            VaultError::NoCredentials => "no password, key file or other key part given",
            VaultError::Locked => "the database is locked",
            VaultError::NotFound => "no such entry, group, field or attachment",
            VaultError::InvalidArgument => "invalid argument",
            VaultError::Cancelled => "cancelled",
            VaultError::UpgradeRequired => "saving converts this KDBX 3.1 database to KDBX 4.1",
            VaultError::SaveFailed => "the saved database did not read back the same",
            VaultError::MergeConflict => "merge conflict",
            VaultError::HardwareKeyMissing => "no hardware key found",
            VaultError::HardwareKeyTimeout => "the hardware key did not answer in time",
            VaultError::HardwareKeyNotTouched => "the hardware key was not touched",
            VaultError::HardwareKeyFailed => "the hardware key failed",
            VaultError::HardwareKeyMismatch => "the hardware key is not the one that opened this database",
            VaultError::Internal => "internal error",
        })
    }
}

impl std::error::Error for VaultError {}

impl From<kpz_kdbx::Error> for VaultError {
    fn from(e: kpz_kdbx::Error) -> Self {
        use kpz_kdbx::Error as E;
        match e {
            E::WrongKey => VaultError::WrongKey,
            E::NotKdbx => VaultError::NotKdbx,
            E::Damaged(_) => VaultError::Damaged,
            E::Unsupported(_) => VaultError::Unsupported,
            E::LimitExceeded(_) => VaultError::TooLarge,
            E::InvalidKeyFile => VaultError::InvalidKeyFile,
            E::NoCredentials => VaultError::NoCredentials,
            E::Cancelled => VaultError::Cancelled,
            // `Rng` and any variant added later.
            _ => VaultError::Internal,
        }
    }
}

impl From<EditError> for VaultError {
    fn from(e: EditError) -> Self {
        match e {
            EditError::NoSuchEntry
            | EditError::NoSuchGroup
            | EditError::NoSuchField
            | EditError::NoSuchIcon
            | EditError::NoSuchVersion => VaultError::NotFound,
            EditError::Ambiguous
            | EditError::RootGroup
            | EditError::IntoOwnSubgroup
            | EditError::StandardField
            | EditError::AmbiguousName
            | EditError::TooDeep
            | EditError::InvalidValue => VaultError::InvalidArgument,
            EditError::CannotConvertPool => VaultError::Unsupported,
            EditError::ConflictingRecycleBins | EditError::UnmergeableExtensions => VaultError::MergeConflict,
            EditError::Kdbx(k) => k.into(),
            // Variants added later: a refusal of the model.
            _ => VaultError::InvalidArgument,
        }
    }
}

impl From<SaveError> for VaultError {
    fn from(e: SaveError) -> Self {
        match e {
            SaveError::UpgradeNotAllowed => VaultError::UpgradeRequired,
            SaveError::VerifyFailed => VaultError::SaveFailed,
            SaveError::CannotConvertPool => VaultError::Unsupported,
            SaveError::Kdbx(k) => k.into(),
            // Variants added later.
            _ => VaultError::SaveFailed,
        }
    }
}

impl From<OtpError> for VaultError {
    fn from(e: OtpError) -> Self {
        match e {
            OtpError::Unsupported(_) => VaultError::Unsupported,
            OtpError::Malformed(_) | OtpError::BadTime => VaultError::InvalidArgument,
        }
    }
}

impl From<GeneratorError> for VaultError {
    fn from(e: GeneratorError) -> Self {
        match e {
            GeneratorError::Invalid(_) => VaultError::InvalidArgument,
            GeneratorError::Random => VaultError::Internal,
        }
    }
}

impl From<PasskeyError> for VaultError {
    fn from(e: PasskeyError) -> Self {
        match e {
            PasskeyError::Missing => VaultError::NotFound,
            PasskeyError::Malformed(_) | PasskeyError::InvalidInput(_) | PasskeyError::AlreadyPresent => {
                VaultError::InvalidArgument
            }
            PasskeyError::Random => VaultError::Internal,
            PasskeyError::Edit(e) => e.into(),
        }
    }
}

impl From<kpz_hwkey::HwKeyError> for VaultError {
    fn from(e: kpz_hwkey::HwKeyError) -> Self {
        use kpz_hwkey::HwKeyError as H;
        match e {
            H::NoDevice => VaultError::HardwareKeyMissing,
            H::Timeout => VaultError::HardwareKeyTimeout,
            H::TouchNotGiven => VaultError::HardwareKeyNotTouched,
            H::Cancelled => VaultError::Cancelled,
            H::BadResponse => VaultError::HardwareKeyFailed,
            H::UnsupportedFormat | H::UnsupportedChallenge => VaultError::Unsupported,
            H::Mismatch => VaultError::HardwareKeyMismatch,
            H::Kdbx(k) => k.into(),
            // Variants added later.
            _ => VaultError::Internal,
        }
    }
}
