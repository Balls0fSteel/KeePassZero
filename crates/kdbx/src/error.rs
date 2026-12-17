//! Typed errors. Every variant is safe to show and log: none holds a password, key, field
//! value, title, user name, URL or path. Reasons are static strings chosen by this crate.

use std::fmt;

pub type Result<T> = std::result::Result<T, Error>;

#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub enum Error {
    /// The bytes are not a KDBX file (wrong signature).
    NotKdbx,
    /// The credentials do not open this database (header HMAC, stream start bytes, or a
    /// padding failure in KDBX 3.1 where no MAC exists).
    WrongKey,
    /// The file is truncated, altered or internally inconsistent.
    Damaged(Damage),
    /// A version, cipher, KDF, compression or stream this build does not read.
    Unsupported(Unsupported),
    /// A key file that is empty or cannot be read in any known form.
    InvalidKeyFile,
    /// A length or parameter is larger than [`crate::limits`] allows.
    LimitExceeded(&'static str),
    /// The operating system's random generator failed (only when saving or creating).
    Rng,
    /// A save with no password, key file or other key part: the file would open for anyone.
    NoCredentials,
    /// The caller cancelled the key derivation (see [`crate::CancelToken`]).
    Cancelled,
}

/// What was found damaged. The string names the place, never the content.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Damage(pub &'static str);

#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub enum Unsupported {
    /// A KeePass 1.x (KDB) file.
    Kdb,
    Version {
        major: u16,
        minor: u16,
    },
    Cipher([u8; 16]),
    Kdf([u8; 16]),
    Compression(u32),
    InnerStream(u32),
    /// A KDF parameter value outside what we accept (named, without the value if secret).
    KdfParameter(&'static str),
}

impl Error {
    pub fn damaged(what: &'static str) -> Self {
        Error::Damaged(Damage(what))
    }
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Error::NotKdbx => f.write_str("not a KeePass database"),
            Error::WrongKey => f.write_str("wrong key: the credentials do not open this database"),
            Error::Damaged(Damage(what)) => write!(f, "damaged database: {what}"),
            Error::Unsupported(u) => write!(f, "unsupported: {u}"),
            Error::InvalidKeyFile => f.write_str("the key file cannot be read"),
            Error::LimitExceeded(what) => write!(f, "too large: {what}"),
            Error::Rng => f.write_str("the system random generator failed"),
            Error::NoCredentials => f.write_str("no password, key file or other key part given"),
            Error::Cancelled => f.write_str("cancelled"),
        }
    }
}

impl fmt::Display for Unsupported {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Unsupported::Kdb => f.write_str("KeePass 1.x database (KDB)"),
            Unsupported::Version { major, minor } => write!(f, "KDBX version {major}.{minor}"),
            Unsupported::Cipher(id) => write!(f, "cipher {}", hex16(id)),
            Unsupported::Kdf(id) => write!(f, "key derivation {}", hex16(id)),
            Unsupported::Compression(c) => write!(f, "compression {c}"),
            Unsupported::InnerStream(s) => write!(f, "inner stream {s}"),
            Unsupported::KdfParameter(p) => write!(f, "key derivation parameter {p}"),
        }
    }
}

impl std::error::Error for Error {}

fn hex16(id: &[u8; 16]) -> String {
    id.iter().map(|b| format!("{b:02x}")).collect()
}
