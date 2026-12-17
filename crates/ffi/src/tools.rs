//! Free functions: password generator, strength estimate, process hardening.

use kpz_core::generator::{self, CharsetProfile as CoreCharset, PassphraseProfile as CorePassphrase};
use kpz_core::strength;

use crate::error::VaultError;

/// A character-based password.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct CharsetProfile {
    #[uniffi(default = 20)]
    pub length: u32,
    #[uniffi(default = true)]
    pub lower: bool,
    #[uniffi(default = true)]
    pub upper: bool,
    #[uniffi(default = true)]
    pub digits: bool,
    /// ASCII punctuation.
    #[uniffi(default = true)]
    pub symbols: bool,
    /// Characters to add to the chosen classes.
    #[uniffi(default = "")]
    pub include: String,
    /// Characters never to use.
    #[uniffi(default = "")]
    pub exclude: String,
    /// Leave out characters that look alike (`0O`, `1lI|`, ...).
    #[uniffi(default = false)]
    pub exclude_lookalikes: bool,
    /// At least one character from every chosen class.
    #[uniffi(default = true)]
    pub each_class: bool,
}

/// A passphrase from the EFF large word list.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct PassphraseProfile {
    #[uniffi(default = 6)]
    pub words: u32,
    #[uniffi(default = "-")]
    pub separator: String,
    #[uniffi(default = false)]
    pub capitalize: bool,
    /// Append one random digit to one random word.
    #[uniffi(default = false)]
    pub add_digit: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, uniffi::Enum)]
pub enum PasswordProfile {
    Charset { profile: CharsetProfile },
    Passphrase { profile: PassphraseProfile },
}

impl From<PasswordProfile> for generator::Profile {
    fn from(p: PasswordProfile) -> Self {
        match p {
            PasswordProfile::Charset { profile: c } => generator::Profile::Charset(CoreCharset {
                length: c.length,
                lower: c.lower,
                upper: c.upper,
                digits: c.digits,
                symbols: c.symbols,
                include: c.include,
                exclude: c.exclude,
                exclude_lookalikes: c.exclude_lookalikes,
                each_class: c.each_class,
            }),
            PasswordProfile::Passphrase { profile: w } => generator::Profile::Passphrase(CorePassphrase {
                words: w.words,
                separator: w.separator,
                capitalize: w.capitalize,
                add_digit: w.add_digit,
            }),
        }
    }
}

/// A new password for `profile`. `InvalidArgument` when the profile leaves no characters
/// or cannot be satisfied.
#[uniffi::export]
pub fn generate_password(profile: PasswordProfile) -> Result<String, VaultError> {
    let secret = generator::generate(&profile.into())?;
    Ok(secret.as_str().to_owned())
}

/// Bits of entropy a password from `profile` carries.
#[uniffi::export]
pub fn profile_entropy(profile: PasswordProfile) -> f64 {
    generator::profile_entropy(&profile.into())
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, uniffi::Enum)]
pub enum StrengthRating {
    VeryWeak,
    Weak,
    Fair,
    Strong,
    VeryStrong,
}

/// Why an estimate is low. Carries no part of the password.
#[derive(Debug, Clone, Copy, PartialEq, Eq, uniffi::Enum)]
pub enum Weakness {
    Short,
    CommonPassword,
    DictionaryWord,
    Repeats,
    Sequence,
    KeyboardWalk,
    Date,
    FewCharacterClasses,
}

#[derive(Debug, Clone, PartialEq, uniffi::Record)]
pub struct StrengthEstimate {
    /// Estimated bits of entropy against a guessing attacker.
    pub bits: f64,
    pub rating: StrengthRating,
    pub weaknesses: Vec<Weakness>,
}

/// Estimate the strength of `password`. We estimate and say so; we do not forbid.
#[uniffi::export]
pub fn estimate_strength(password: String) -> StrengthEstimate {
    let password = kpz_kdbx::secret::SecretString::new(password);
    let s = strength::estimate(password.as_str());
    StrengthEstimate {
        bits: s.bits,
        rating: match s.rating {
            strength::Rating::VeryWeak => StrengthRating::VeryWeak,
            strength::Rating::Weak => StrengthRating::Weak,
            strength::Rating::Fair => StrengthRating::Fair,
            strength::Rating::Strong => StrengthRating::Strong,
            strength::Rating::VeryStrong => StrengthRating::VeryStrong,
        },
        weaknesses: s
            .weaknesses
            .iter()
            .map(|w| match w {
                strength::Weakness::Short => Weakness::Short,
                strength::Weakness::CommonPassword => Weakness::CommonPassword,
                strength::Weakness::DictionaryWord => Weakness::DictionaryWord,
                strength::Weakness::Repeats => Weakness::Repeats,
                strength::Weakness::Sequence => Weakness::Sequence,
                strength::Weakness::KeyboardWalk => Weakness::KeyboardWalk,
                strength::Weakness::Date => Weakness::Date,
                strength::Weakness::FewCharacterClasses => Weakness::FewCharacterClasses,
            })
            .collect(),
    }
}

/// Turn off core dumps for this process (`RLIMIT_CORE` = 0, soft and hard), so a crash
/// does not write decrypted memory to disk (D12). Call once at launch, before any vault
/// is opened. Returns whether the limit was set. Memory locking of key buffers is not
/// done yet (M4).
#[uniffi::export]
pub fn harden_process() -> bool {
    #[cfg(unix)]
    {
        let limit = libc::rlimit {
            rlim_cur: 0,
            rlim_max: 0,
        };
        // SAFETY: `setrlimit` reads one valid, initialized `rlimit` through the pointer
        // for the duration of the call and keeps no reference to it.
        #[allow(unsafe_code)]
        let rc = unsafe { libc::setrlimit(libc::RLIMIT_CORE, &raw const limit) };
        rc == 0
    }
    #[cfg(not(unix))]
    {
        false
    }
}
