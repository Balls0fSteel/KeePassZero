//! Settings and wording for the password generator and the strength label. No
//! Win32 here, so the rules can be tested without a desktop. The generator and
//! the estimate are the core's; this module only turns the dialog's choices
//! into a profile and a rating into words. A password never enters a message.
use crate::{CharsetProfile, PassphraseProfile, PasswordProfile, StrengthEstimate, StrengthRating, Weakness};

pub const MAX_LENGTH: u32 = 1024;
pub const MAX_WORDS: u32 = 64;

/// What the dialog offers. Kept for the session only; nothing is written to disk.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Settings {
    pub passphrase: bool,
    pub length: u32,
    pub lower: bool,
    pub upper: bool,
    pub digits: bool,
    pub symbols: bool,
    pub lookalikes: bool,
    pub words: u32,
    pub separator: String,
    pub capitalize: bool,
    pub add_digit: bool,
}

impl Default for Settings {
    fn default() -> Self {
        Settings {
            passphrase: false,
            length: 20,
            lower: true,
            upper: true,
            digits: true,
            symbols: true,
            lookalikes: false,
            words: 6,
            separator: "-".into(),
            capitalize: false,
            add_digit: false,
        }
    }
}

impl Settings {
    /// The core profile, or the reason the choices cannot produce a password.
    pub fn profile(&self) -> Result<PasswordProfile, &'static str> {
        if self.passphrase {
            if !(1..=MAX_WORDS).contains(&self.words) {
                return Err("Use 1 to 64 words.");
            }
            if self.separator.chars().count() > 8 || self.separator.chars().any(char::is_control) {
                return Err("The separator can be at most 8 characters.");
            }
            Ok(PasswordProfile::Passphrase {
                profile: PassphraseProfile {
                    words: self.words,
                    separator: self.separator.clone(),
                    capitalize: self.capitalize,
                    add_digit: self.add_digit,
                },
            })
        } else {
            if !(1..=MAX_LENGTH).contains(&self.length) {
                return Err("Use a length from 1 to 1024.");
            }
            if !(self.lower || self.upper || self.digits || self.symbols) {
                return Err("Choose at least one kind of character.");
            }
            Ok(PasswordProfile::Charset {
                profile: CharsetProfile {
                    length: self.length,
                    lower: self.lower,
                    upper: self.upper,
                    digits: self.digits,
                    symbols: self.symbols,
                    include: String::new(),
                    exclude: String::new(),
                    exclude_lookalikes: self.lookalikes,
                    each_class: true,
                },
            })
        }
    }
}

/// Parse a number typed into the length or words box.
pub fn number(text: &str) -> Option<u32> {
    text.trim().parse().ok()
}

fn rating_name(rating: StrengthRating) -> &'static str {
    match rating {
        StrengthRating::VeryWeak => "very weak",
        StrengthRating::Weak => "weak",
        StrengthRating::Fair => "fair",
        StrengthRating::Strong => "strong",
        StrengthRating::VeryStrong => "very strong",
    }
}

pub fn weakness_name(w: Weakness) -> &'static str {
    match w {
        Weakness::Short => "short",
        Weakness::CommonPassword => "a common password",
        Weakness::DictionaryWord => "built on a dictionary word",
        Weakness::Repeats => "repeats itself",
        Weakness::Sequence => "contains a sequence",
        Weakness::KeyboardWalk => "follows the keyboard",
        Weakness::Date => "looks like a date",
        Weakness::FewCharacterClasses => "few kinds of characters",
    }
}

/// The line under the password box for an estimate. It names the rating, the
/// bits and the first weakness, never a part of the password.
pub fn strength_text(e: &StrengthEstimate) -> String {
    let mut text = format!("Strength: {} (about {:.0} bits)", rating_name(e.rating), e.bits);
    if let Some(w) = e.weaknesses.first() {
        text.push_str(" • ");
        // One that is not weak has more in it than that.
        if *w == Weakness::CommonPassword
            && !matches!(e.rating, StrengthRating::VeryWeak | StrengthRating::Weak)
        {
            text.push_str("contains ");
        }
        text.push_str(weakness_name(*w));
    }
    text
}

/// The line when the box is empty.
pub fn empty_text(editing_existing: bool) -> &'static str {
    if editing_existing {
        "Blank keeps the current password."
    } else {
        "No password set."
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn default_settings_make_a_charset_profile() -> Result<(), &'static str> {
        let Ok(PasswordProfile::Charset { profile }) = Settings::default().profile() else {
            return Err("expected a charset profile");
        };
        assert_eq!(profile.length, 20);
        assert!(profile.lower && profile.upper && profile.digits && profile.symbols);
        assert!(profile.each_class && !profile.exclude_lookalikes);
        Ok(())
    }

    #[test]
    fn passphrase_mode_and_limits() -> Result<(), &'static str> {
        let mut s = Settings {
            passphrase: true,
            words: 5,
            separator: " ".into(),
            capitalize: true,
            ..Settings::default()
        };
        let Ok(PasswordProfile::Passphrase { profile }) = s.profile() else {
            return Err("expected a passphrase profile");
        };
        assert_eq!(
            (profile.words, profile.separator.as_str(), profile.capitalize),
            (5, " ", true)
        );
        s.words = 0;
        assert!(s.profile().is_err());
        s.words = MAX_WORDS + 1;
        assert!(s.profile().is_err());
        s.words = 6;
        s.separator = "123456789".into();
        assert!(s.profile().is_err());
        let mut c = Settings {
            length: 0,
            ..Settings::default()
        };
        assert!(c.profile().is_err());
        c.length = MAX_LENGTH + 1;
        assert!(c.profile().is_err());
        c.length = 8;
        (c.lower, c.upper, c.digits, c.symbols) = (false, false, false, false);
        assert!(c.profile().is_err());
        Ok(())
    }

    #[test]
    fn numbers_and_wording() {
        assert_eq!(number(" 24 "), Some(24));
        assert_eq!(number("x"), None);
        assert_eq!(number("-3"), None);
        assert_eq!(number(""), None);
        let weak = StrengthEstimate {
            bits: 12.4,
            rating: StrengthRating::VeryWeak,
            weaknesses: vec![Weakness::CommonPassword, Weakness::Short],
        };
        assert_eq!(
            strength_text(&weak),
            "Strength: very weak (about 12 bits) • a common password"
        );
        let strong = StrengthEstimate {
            bits: 120.0,
            rating: StrengthRating::VeryStrong,
            weaknesses: vec![],
        };
        assert_eq!(strength_text(&strong), "Strength: very strong (about 120 bits)");
        assert_ne!(empty_text(true), empty_text(false));
    }

    #[test]
    fn generated_candidates_follow_the_profile() -> Result<(), &'static str> {
        let s = Settings {
            length: 33,
            symbols: false,
            ..Settings::default()
        };
        let profile = s.profile()?;
        let secret = crate::generate_password(profile).map_err(|_| "generate")?;
        assert_eq!(secret.as_bytes().len(), 33);
        assert!(secret.as_bytes().iter().all(u8::is_ascii_alphanumeric));
        let estimate = crate::estimate_strength(secret);
        assert!(matches!(
            estimate.rating,
            StrengthRating::Strong | StrengthRating::VeryStrong
        ));
        Ok(())
    }
}
