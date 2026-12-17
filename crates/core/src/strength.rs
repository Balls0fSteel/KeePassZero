//! Password strength estimate (M3) for the strength bar and, later, reports. An own
//! estimator (entropy with penalties for common passwords, repeats, sequences, keyboard
//! walks, dates and dictionary words) instead of the heavy `zxcvbn` dependency tree.
//! We estimate and say so; we do not forbid (SECURITY_DESIGN.md).
//!
//! Skeleton from the M3 push; the generator worker fills it in.

/// Coarse rating for the UI.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Rating {
    VeryWeak,
    Weak,
    Fair,
    Strong,
    VeryStrong,
}

/// Why an estimate is low. Carries no part of the password.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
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

/// An estimate. Its `Debug` shows only numbers and kinds, never the password.
#[derive(Clone, Debug, PartialEq)]
pub struct Strength {
    /// Estimated bits of entropy against a guessing attacker.
    pub bits: f64,
    pub rating: Rating,
    pub weaknesses: Vec<Weakness>,
}

/// Estimate the strength of `password`.
pub fn estimate(password: &str) -> Strength {
    let _ = password;
    Strength {
        bits: 0.0,
        rating: Rating::VeryWeak,
        weaknesses: Vec::new(),
    }
}
