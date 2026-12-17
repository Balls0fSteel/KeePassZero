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
    /// Extra characters, excluding controls and combining marks.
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
    /// Up to 32 Unicode scalars.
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
    /// Invalid character choices, length, word count or separator.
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

// Unicode general categories Mn, Mc and Me. Regenerate by coalescing
// consecutive scalars matching \p{M} (Python regex 2026.12.10).
fn is_mark(c: char) -> bool {
    const MARKS: &[(u32, u32)] = &[
        (0x300, 0x36f),
        (0x483, 0x489),
        (0x591, 0x5bd),
        (0x5bf, 0x5bf),
        (0x5c1, 0x5c2),
        (0x5c4, 0x5c5),
        (0x5c7, 0x5c9),
        (0x610, 0x61a),
        (0x64b, 0x65f),
        (0x670, 0x670),
        (0x6d6, 0x6dc),
        (0x6df, 0x6e4),
        (0x6e7, 0x6e8),
        (0x6ea, 0x6ed),
        (0x711, 0x711),
        (0x730, 0x74a),
        (0x7a6, 0x7b0),
        (0x7eb, 0x7f3),
        (0x7fd, 0x7fd),
        (0x816, 0x819),
        (0x81b, 0x823),
        (0x825, 0x827),
        (0x829, 0x82d),
        (0x859, 0x85b),
        (0x897, 0x89f),
        (0x8ca, 0x8e1),
        (0x8e3, 0x903),
        (0x93a, 0x93c),
        (0x93e, 0x94f),
        (0x951, 0x957),
        (0x962, 0x963),
        (0x981, 0x983),
        (0x9bc, 0x9bc),
        (0x9be, 0x9c4),
        (0x9c7, 0x9c8),
        (0x9cb, 0x9cd),
        (0x9d7, 0x9d7),
        (0x9e2, 0x9e3),
        (0x9fe, 0x9fe),
        (0xa01, 0xa03),
        (0xa3c, 0xa3c),
        (0xa3e, 0xa42),
        (0xa47, 0xa48),
        (0xa4b, 0xa4d),
        (0xa51, 0xa51),
        (0xa70, 0xa71),
        (0xa75, 0xa75),
        (0xa81, 0xa83),
        (0xabc, 0xabc),
        (0xabe, 0xac5),
        (0xac7, 0xac9),
        (0xacb, 0xacd),
        (0xae2, 0xae3),
        (0xafa, 0xaff),
        (0xb01, 0xb03),
        (0xb3c, 0xb3c),
        (0xb3e, 0xb44),
        (0xb47, 0xb48),
        (0xb4b, 0xb4d),
        (0xb53, 0xb57),
        (0xb62, 0xb63),
        (0xb82, 0xb82),
        (0xbbe, 0xbc2),
        (0xbc6, 0xbc8),
        (0xbca, 0xbcd),
        (0xbd7, 0xbd7),
        (0xc00, 0xc04),
        (0xc3c, 0xc3c),
        (0xc3e, 0xc44),
        (0xc46, 0xc48),
        (0xc4a, 0xc4d),
        (0xc55, 0xc56),
        (0xc62, 0xc63),
        (0xc81, 0xc83),
        (0xcbc, 0xcbc),
        (0xcbe, 0xcc4),
        (0xcc6, 0xcc8),
        (0xcca, 0xccd),
        (0xcd5, 0xcd6),
        (0xce2, 0xce3),
        (0xcf3, 0xcf3),
        (0xd00, 0xd03),
        (0xd3b, 0xd3c),
        (0xd3e, 0xd44),
        (0xd46, 0xd48),
        (0xd4a, 0xd4d),
        (0xd57, 0xd57),
        (0xd62, 0xd63),
        (0xd81, 0xd83),
        (0xdca, 0xdca),
        (0xdcf, 0xdd4),
        (0xdd6, 0xdd6),
        (0xdd8, 0xddf),
        (0xdf2, 0xdf3),
        (0xe31, 0xe31),
        (0xe34, 0xe3a),
        (0xe47, 0xe4e),
        (0xeb1, 0xeb1),
        (0xeb4, 0xebc),
        (0xec8, 0xece),
        (0xf18, 0xf19),
        (0xf35, 0xf35),
        (0xf37, 0xf37),
        (0xf39, 0xf39),
        (0xf3e, 0xf3f),
        (0xf71, 0xf84),
        (0xf86, 0xf87),
        (0xf8d, 0xf97),
        (0xf99, 0xfbc),
        (0xfc6, 0xfc6),
        (0x102b, 0x103e),
        (0x1056, 0x1059),
        (0x105e, 0x1060),
        (0x1062, 0x1064),
        (0x1067, 0x106d),
        (0x1071, 0x1074),
        (0x1082, 0x108d),
        (0x108f, 0x108f),
        (0x109a, 0x109d),
        (0x135d, 0x135f),
        (0x1712, 0x1715),
        (0x1732, 0x1734),
        (0x1752, 0x1753),
        (0x1772, 0x1773),
        (0x17b4, 0x17d3),
        (0x17dd, 0x17dd),
        (0x180b, 0x180d),
        (0x180f, 0x180f),
        (0x1885, 0x1886),
        (0x18a9, 0x18a9),
        (0x1920, 0x192b),
        (0x1930, 0x193b),
        (0x1a17, 0x1a1b),
        (0x1a55, 0x1a5e),
        (0x1a60, 0x1a7c),
        (0x1a7f, 0x1a7f),
        (0x1ab0, 0x1af0),
        (0x1b00, 0x1b04),
        (0x1b34, 0x1b44),
        (0x1b6b, 0x1b73),
        (0x1b80, 0x1b82),
        (0x1ba1, 0x1bad),
        (0x1be6, 0x1bf3),
        (0x1c24, 0x1c37),
        (0x1cd0, 0x1cd2),
        (0x1cd4, 0x1ce8),
        (0x1ced, 0x1ced),
        (0x1cf4, 0x1cf4),
        (0x1cf7, 0x1cf9),
        (0x1dc0, 0x1dff),
        (0x20d0, 0x20f0),
        (0x2cef, 0x2cf1),
        (0x2d7f, 0x2d7f),
        (0x2de0, 0x2dff),
        (0x302a, 0x302f),
        (0x3099, 0x309a),
        (0xa66f, 0xa672),
        (0xa674, 0xa67d),
        (0xa69e, 0xa69f),
        (0xa6f0, 0xa6f1),
        (0xa802, 0xa802),
        (0xa806, 0xa806),
        (0xa80b, 0xa80b),
        (0xa823, 0xa827),
        (0xa82c, 0xa82c),
        (0xa880, 0xa881),
        (0xa8b4, 0xa8c5),
        (0xa8e0, 0xa8f1),
        (0xa8ff, 0xa8ff),
        (0xa926, 0xa92d),
        (0xa947, 0xa953),
        (0xa980, 0xa983),
        (0xa9b3, 0xa9c0),
        (0xa9e5, 0xa9e5),
        (0xaa29, 0xaa36),
        (0xaa43, 0xaa43),
        (0xaa4c, 0xaa4d),
        (0xaa7b, 0xaa7d),
        (0xaab0, 0xaab0),
        (0xaab2, 0xaab4),
        (0xaab7, 0xaab8),
        (0xaabe, 0xaabf),
        (0xaac1, 0xaac1),
        (0xaaeb, 0xaaef),
        (0xaaf5, 0xaaf6),
        (0xabe3, 0xabea),
        (0xabec, 0xabed),
        (0xfb1e, 0xfb1e),
        (0xfe00, 0xfe0f),
        (0xfe20, 0xfe2f),
        (0x101fd, 0x101fd),
        (0x102e0, 0x102e0),
        (0x10376, 0x1037a),
        (0x10a01, 0x10a03),
        (0x10a05, 0x10a06),
        (0x10a0c, 0x10a0f),
        (0x10a38, 0x10a3a),
        (0x10a3f, 0x10a3f),
        (0x10ae5, 0x10ae6),
        (0x10d24, 0x10d27),
        (0x10d69, 0x10d6d),
        (0x10eab, 0x10eac),
        (0x10ecb, 0x10ecf),
        (0x10ef0, 0x10eff),
        (0x10f46, 0x10f50),
        (0x10f82, 0x10f85),
        (0x11000, 0x11002),
        (0x11038, 0x11046),
        (0x11070, 0x11070),
        (0x11073, 0x11074),
        (0x1107f, 0x11082),
        (0x110b0, 0x110ba),
        (0x110c2, 0x110c2),
        (0x11100, 0x11102),
        (0x11127, 0x11134),
        (0x11145, 0x11146),
        (0x11173, 0x11173),
        (0x11180, 0x11182),
        (0x111b3, 0x111c0),
        (0x111c9, 0x111cc),
        (0x111ce, 0x111cf),
        (0x1122c, 0x11237),
        (0x1123e, 0x1123e),
        (0x11241, 0x11241),
        (0x112df, 0x112ea),
        (0x11300, 0x11303),
        (0x1133b, 0x1133c),
        (0x1133e, 0x11344),
        (0x11347, 0x11348),
        (0x1134b, 0x1134d),
        (0x11357, 0x11357),
        (0x11362, 0x11363),
        (0x11366, 0x1136c),
        (0x11370, 0x11374),
        (0x113b8, 0x113c0),
        (0x113c2, 0x113c2),
        (0x113c5, 0x113c5),
        (0x113c7, 0x113ca),
        (0x113cc, 0x113d0),
        (0x113d2, 0x113d2),
        (0x113e1, 0x113e2),
        (0x11435, 0x11446),
        (0x1145e, 0x1145e),
        (0x114b0, 0x114c3),
        (0x115af, 0x115b5),
        (0x115b8, 0x115c0),
        (0x115dc, 0x115dd),
        (0x11630, 0x11640),
        (0x116ab, 0x116b7),
        (0x1171d, 0x1172b),
        (0x1182c, 0x1183a),
        (0x11930, 0x11935),
        (0x11937, 0x11938),
        (0x1193b, 0x1193e),
        (0x11940, 0x11940),
        (0x11942, 0x11943),
        (0x119d1, 0x119d7),
        (0x119da, 0x119e0),
        (0x119e4, 0x119e4),
        (0x11a01, 0x11a0a),
        (0x11a33, 0x11a39),
        (0x11a3b, 0x11a3e),
        (0x11a47, 0x11a47),
        (0x11a51, 0x11a5b),
        (0x11a8a, 0x11a99),
        (0x11b60, 0x11b67),
        (0x11c2f, 0x11c36),
        (0x11c38, 0x11c3f),
        (0x11c92, 0x11ca7),
        (0x11ca9, 0x11cb6),
        (0x11d31, 0x11d36),
        (0x11d3a, 0x11d3a),
        (0x11d3c, 0x11d3d),
        (0x11d3f, 0x11d45),
        (0x11d47, 0x11d47),
        (0x11d8a, 0x11d8e),
        (0x11d90, 0x11d91),
        (0x11d93, 0x11d97),
        (0x11df0, 0x11df0),
        (0x11ef3, 0x11ef6),
        (0x11f00, 0x11f01),
        (0x11f03, 0x11f03),
        (0x11f34, 0x11f3a),
        (0x11f3e, 0x11f42),
        (0x11f5a, 0x11f5a),
        (0x13440, 0x13440),
        (0x13447, 0x13455),
        (0x1611e, 0x1612f),
        (0x16af0, 0x16af4),
        (0x16b30, 0x16b36),
        (0x16f4f, 0x16f4f),
        (0x16f51, 0x16f87),
        (0x16f8f, 0x16f92),
        (0x16fe4, 0x16fe4),
        (0x16ff0, 0x16ff1),
        (0x1bc9d, 0x1bc9e),
        (0x1cf00, 0x1cf2d),
        (0x1cf30, 0x1cf46),
        (0x1d127, 0x1d128),
        (0x1d165, 0x1d169),
        (0x1d16d, 0x1d172),
        (0x1d17b, 0x1d182),
        (0x1d185, 0x1d18b),
        (0x1d1aa, 0x1d1ad),
        (0x1d242, 0x1d244),
        (0x1d250, 0x1d252),
        (0x1d25b, 0x1d25c),
        (0x1d25f, 0x1d25f),
        (0x1d280, 0x1d281),
        (0x1da00, 0x1da36),
        (0x1da3b, 0x1da6c),
        (0x1da75, 0x1da75),
        (0x1da84, 0x1da84),
        (0x1da9b, 0x1da9f),
        (0x1daa1, 0x1daaf),
        (0x1e000, 0x1e006),
        (0x1e008, 0x1e018),
        (0x1e01b, 0x1e021),
        (0x1e023, 0x1e024),
        (0x1e026, 0x1e02a),
        (0x1e08f, 0x1e08f),
        (0x1e130, 0x1e136),
        (0x1e2ae, 0x1e2ae),
        (0x1e2ec, 0x1e2ef),
        (0x1e4ec, 0x1e4ef),
        (0x1e5ee, 0x1e5ef),
        (0x1e6e3, 0x1e6e3),
        (0x1e6e6, 0x1e6e6),
        (0x1e6ee, 0x1e6ef),
        (0x1e6f5, 0x1e6f5),
        (0x1e8d0, 0x1e8d6),
        (0x1e944, 0x1e94a),
        (0xe0100, 0xe01ef),
    ];
    let code = c as u32;
    let i = MARKS.partition_point(|&(_, end)| end < code);
    MARKS.get(i).is_some_and(|&(start, _)| start <= code)
}

impl PassphraseProfile {
    fn validate(&self) -> Result<(), GeneratorError> {
        if !(1..=64).contains(&self.words) {
            return Err(Invalid("word count outside 1..=64"));
        }
        if self.separator.chars().nth(32).is_some() {
            return Err(Invalid("separator too long"));
        }
        Ok(())
    }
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
        if p.include.chars().any(|c| c.is_control() || is_mark(c)) {
            return Err(Invalid("control character or combining mark in include"));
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
            p.validate()?;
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
        Profile::Passphrase(p) if p.validate().is_ok() => {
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
    fn profile_limits() {
        for c in [
            '\0',
            '\n',
            '\u{85}',
            '\u{301}',
            '\u{93e}',
            '\u{20dd}',
            '\u{1d165}',
        ] {
            let mut p = charset(20);
            p.include.push(c);
            let profile = Profile::Charset(p);
            assert!(matches!(generate(&profile), Err(Invalid(_))));
            assert_eq!(profile_entropy(&profile), 0.);
        }
        for n in [32, 33] {
            let mut profile = phrase(2);
            if let Profile::Passphrase(p) = &mut profile {
                p.separator = "🐝".repeat(n);
            }
            assert_eq!(matches!(generate(&profile), Err(Invalid(_))), n == 33);
            assert_eq!(profile_entropy(&profile) == 0., n == 33);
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
            let strong = (0..32)
                .filter(|_| estimate(generate(&profile).unwrap().as_str()).rating == Rating::VeryStrong)
                .count();
            assert!(strong >= 20);
        }
    }
}
