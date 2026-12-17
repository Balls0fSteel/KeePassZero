//! Password generator (M3): random characters from chosen classes, or passphrases from
//! the EFF large word list. Randomness from the operating system
//! (`kpz_kdbx::crypto::random`), sampled without bias.
//!
//! Skeleton from the M3 push; the generator worker fills it in.

use kpz_kdbx::secret::SecretString;

/// A character-based password.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CharsetProfile {
    pub length: u32,
    pub lower: bool,
    pub upper: bool,
    pub digits: bool,
    /// ASCII punctuation.
    pub symbols: bool,
    /// Characters to add to the chosen classes.
    pub include: String,
    /// Characters never to use.
    pub exclude: String,
    /// Leave out characters that look alike (`0O`, `1lI|`, ...).
    pub exclude_lookalikes: bool,
    /// At least one character from every chosen class.
    pub each_class: bool,
}

/// A passphrase of whole words.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PassphraseProfile {
    pub words: u32,
    pub separator: String,
    pub capitalize: bool,
    /// Append one random digit to one random word.
    pub add_digit: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Profile {
    Charset(CharsetProfile),
    Passphrase(PassphraseProfile),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum GeneratorError {
    /// The profile leaves no characters, asks for length 0, or cannot satisfy `each_class`.
    Invalid(&'static str),
    /// The operating system's random generator failed.
    Random,
}

impl std::fmt::Display for GeneratorError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            GeneratorError::Invalid(why) => write!(f, "invalid generator profile: {why}"),
            GeneratorError::Random => f.write_str("the system random generator failed"),
        }
    }
}

impl std::error::Error for GeneratorError {}

/// A new password for `profile`.
pub fn generate(profile: &Profile) -> Result<SecretString, GeneratorError> {
    let _ = profile;
    Err(GeneratorError::Invalid("not built yet"))
}

/// Bits of entropy a password from `profile` carries (what the generator UI shows).
pub fn profile_entropy(profile: &Profile) -> f64 {
    let _ = profile;
    0.0
}
