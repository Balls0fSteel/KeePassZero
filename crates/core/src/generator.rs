//! Password generator (M3): random characters from chosen classes, or passphrases from
//! the EFF large word list. Randomness from the operating system
//! (`kpz_kdbx::crypto::random`), sampled without bias.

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
    /// Leave out characters that look alike (`0Oo1lI|2Z5S8B`).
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

use GeneratorError::Invalid;
use kpz_kdbx::crypto::random;
use std::sync::LazyLock;
use zeroize::Zeroizing;

pub(crate) static WORDS: LazyLock<Vec<&str>> = LazyLock::new(|| {
    include_str!("../data/eff_large_wordlist.txt")
        .lines()
        .filter_map(|line| line.split_once('\t').map(|(_, word)| word))
        .collect()
});

// Reject the incomplete block at the start of the u32 range.
fn index(n: usize) -> Result<usize, GeneratorError> {
    let n = u32::try_from(n)
        .ok()
        .filter(|&n| n > 0)
        .ok_or(Invalid("invalid sample size"))?;
    let threshold = n.wrapping_neg() % n;
    loop {
        let x = u32::from_ne_bytes(random::bytes().map_err(|_| GeneratorError::Random)?);
        if x >= threshold {
            return Ok((x % n) as usize);
        }
    }
}

fn choose<T: Copy>(items: &[T]) -> Result<T, GeneratorError> {
    items
        .get(index(items.len())?)
        .copied()
        .ok_or(Invalid("empty set"))
}

struct Alphabet {
    all: Vec<char>,
    required: Vec<Vec<char>>,
}

impl Alphabet {
    fn new(p: &CharsetProfile) -> Result<Self, GeneratorError> {
        if !(1..=1024).contains(&p.length) {
            return Err(Invalid("length outside 1..=1024"));
        }
        let excluded: std::collections::BTreeSet<_> = p.exclude.chars().collect();
        let allowed =
            |c: &char| !(excluded.contains(c) || p.exclude_lookalikes && "0Oo1lI|2Z5S8B".contains(*c));
        let mut all: Vec<_> = p.include.chars().filter(allowed).collect();
        let mut required = Vec::new();
        for (enabled, test) in [
            (p.lower, char::is_ascii_lowercase as fn(&char) -> bool),
            (p.upper, char::is_ascii_uppercase),
            (p.digits, char::is_ascii_digit),
            (p.symbols, char::is_ascii_punctuation),
        ] {
            if !enabled {
                continue;
            }
            let class: Vec<_> = ('!'..='~').filter(test).filter(allowed).collect();
            all.extend_from_slice(&class);
            if p.each_class {
                if class.is_empty() {
                    return Err(Invalid("required class is empty"));
                }
                required.push(class);
            }
        }
        all.sort_unstable();
        all.dedup();
        if all.is_empty() {
            return Err(Invalid("empty alphabet"));
        }
        if required.len() > p.length as usize {
            return Err(Invalid("too short for required classes"));
        }
        Ok(Self { all, required })
    }
}

/// A new password for `profile`. Includes add choices without requiring a fifth class.
pub fn generate(profile: &Profile) -> Result<SecretString, GeneratorError> {
    let mut out = Zeroizing::new(String::new());
    match profile {
        Profile::Charset(p) => {
            let alphabet = Alphabet::new(p)?;
            let n = p.length as usize;
            let mut chars = Zeroizing::new(Vec::with_capacity(n));
            for class in &alphabet.required {
                chars.push(choose(class)?);
            }
            while chars.len() < n {
                chars.push(choose(&alphabet.all)?);
            }
            // Invert a partial Fisher-Yates shuffle. The forward swaps would
            // sample positions into the prefix. Undo them in reverse order
            // to distribute the mandatory prefix into those positions.
            for i in (0..alphabet.required.len()).rev() {
                chars.swap(i, i + index(n - i)?);
            }
            out.reserve(4 * n);
            out.extend(chars.iter().copied());
        }
        Profile::Passphrase(p) => {
            if !(1..=64).contains(&p.words) {
                return Err(Invalid("word count outside 1..=64"));
            }
            let count = p.words as usize;
            let max = WORDS.iter().map(|w| w.len()).max().unwrap_or_default();
            let capacity = p
                .separator
                .len()
                .checked_mul(count - 1)
                .and_then(|n| n.checked_add(count * max + 1))
                .ok_or(Invalid("separator too long"))?;
            out.try_reserve(capacity)
                .map_err(|_| Invalid("passphrase too large"))?;
            let digit_at = if p.add_digit { index(count)? } else { count };
            for i in 0..count {
                if i != 0 {
                    out.push_str(&p.separator);
                }
                let mut word = choose(&WORDS)?.chars();
                if p.capitalize
                    && let Some(first) = word.next()
                {
                    out.push(first.to_ascii_uppercase());
                }
                out.push_str(word.as_str());
                if i == digit_at {
                    out.push(choose(b"0123456789")? as char);
                }
            }
        }
    }
    Ok(SecretString::new(std::mem::take(&mut out)))
}

/// Bits of independent random choices, or zero for an invalid profile.
/// For required classes this lower bound conditions on the shuffle, ignoring
/// the extra uncertainty in positions. Valid strings need not be equiprobable.
/// Word boundaries are assumed recoverable when counting passphrase choices.
pub fn profile_entropy(profile: &Profile) -> f64 {
    match profile {
        Profile::Charset(p) => {
            let Ok(a) = Alphabet::new(p) else { return 0.0 };
            (p.length as usize - a.required.len()) as f64 * (a.all.len() as f64).log2()
                + a.required.iter().map(|c| (c.len() as f64).log2()).sum::<f64>()
        }
        Profile::Passphrase(p) if (1..=64).contains(&p.words) => {
            let n = f64::from(p.words);
            n * (WORDS.len() as f64).log2() + if p.add_digit { (10.0 * n).log2() } else { 0.0 }
        }
        _ => 0.0,
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;
    use crate::strength::{Rating, estimate};

    fn charset(length: u32) -> CharsetProfile {
        CharsetProfile {
            length,
            lower: true,
            upper: true,
            digits: true,
            symbols: true,
            include: String::new(),
            exclude: "xy".into(),
            exclude_lookalikes: true,
            each_class: true,
        }
    }

    fn phrase(words: u32) -> Profile {
        Profile::Passphrase(PassphraseProfile {
            words,
            separator: "🐝:".into(),
            capitalize: true,
            add_digit: true,
        })
    }

    #[test]
    fn coverage() {
        let mut positions = [false; 4];
        for _ in 0..256 {
            let s = generate(&Profile::Charset(charset(4))).unwrap();
            let s = s.as_str();
            assert_eq!(s.len(), 4);
            assert!(s.chars().any(|c| c.is_ascii_lowercase()));
            assert!(s.chars().any(|c| c.is_ascii_uppercase()));
            assert!(s.chars().any(|c| c.is_ascii_punctuation()));
            assert!(!s.contains(|c| "xy0Oo1lI|2Z5S8B".contains(c)));
            for (seen, c) in positions.iter_mut().zip(s.chars()) {
                *seen |= c.is_ascii_digit();
            }
            assert!(s.chars().any(|c| c.is_ascii_digit()));
        }
        assert!(positions.into_iter().all(|seen| seen));
    }

    #[test]
    fn required_positions_with_optional_characters() {
        let mut p = charset(8);
        p.symbols = false;
        p.digits = false;
        p.include = ('一'..='鿿').take(128).collect();
        p.exclude = ('b'..='z').chain('B'..='Z').collect();
        let profile = Profile::Charset(p);
        let mut counts = [0; 8];
        for _ in 0..1024 {
            let s = generate(&profile).unwrap();
            for (count, c) in counts.iter_mut().zip(s.as_str().chars()) {
                *count += usize::from(c == 'A');
            }
        }
        assert!(counts.into_iter().all(|n| (70..210).contains(&n)));
    }

    #[test]
    fn sampling() {
        let mut p = charset(1000);
        p.lower = false;
        p.upper = false;
        p.digits = false;
        p.symbols = false;
        p.include = "🦊🐱🐱🐶xy0".into();
        let profile = Profile::Charset(p);
        assert!((profile_entropy(&profile) - 1000. * 3_f64.log2()).abs() < 1e-8);
        let mut counts = [0u32; 3];
        for _ in 0..100 {
            let s = generate(&profile).unwrap();
            assert_eq!(s.as_str().chars().count(), 1000);
            for (count, c) in counts.iter_mut().zip("🦊🐱🐶".chars()) {
                *count += s.as_str().matches(c).count() as u32;
            }
        }
        assert_eq!(counts.iter().sum::<u32>(), 100000);
        let mean = 100000. / 3.;
        assert!(
            counts
                .iter()
                .map(|&x| (f64::from(x) - mean).powi(2) / mean)
                .sum::<f64>()
                < 40.
        );
    }

    #[test]
    fn invalid() {
        let mut empty = charset(10);
        empty.exclude = "0123456789".into();
        let mut none = empty.clone();
        none.upper = false;
        none.lower = false;
        none.symbols = false;
        none.each_class = false;
        for p in [charset(0), charset(3), charset(1025), empty, none]
            .map(Profile::Charset)
            .into_iter()
            .chain([phrase(0), phrase(65)])
        {
            assert!(matches!(generate(&p), Err(Invalid(_))));
            assert_eq!(profile_entropy(&p), 0.);
        }
    }

    #[test]
    fn words() {
        assert_eq!(WORDS.len(), 7776);
        assert!(WORDS.windows(2).all(|w| w.first() < w.last()));
        assert!(WORDS.iter().all(|w| (3..=9).contains(&w.len())));
        for n in [1, 6, 64] {
            let p = phrase(n);
            let s = generate(&p).unwrap();
            let words = s.as_str().split("🐝:");
            assert_eq!(words.clone().count(), n as usize);
            assert!(
                words
                    .clone()
                    .all(|w| w.starts_with(|c: char| c.is_ascii_uppercase()))
            );
            assert_eq!(
                words
                    .filter(|w| w.ends_with(|c: char| c.is_ascii_digit()))
                    .count(),
                1
            );
            let expected = f64::from(n) * 7776_f64.log2() + f64::from(n * 10).log2();
            assert!((profile_entropy(&p) - expected).abs() < 1e-8);
        }
    }

    #[test]
    fn strong() {
        for profile in [
            Profile::Charset(charset(20)),
            Profile::Passphrase(PassphraseProfile {
                words: 6,
                separator: " ".into(),
                capitalize: false,
                add_digit: false,
            }),
        ] {
            // An occasional random phrase can itself contain a weak pattern.
            let strong = (0..8)
                .filter(|_| estimate(generate(&profile).unwrap().as_str()).rating >= Rating::Strong)
                .count();
            assert!(strong >= 6);
        }
    }
}
