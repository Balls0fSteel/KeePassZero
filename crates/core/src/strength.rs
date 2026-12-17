//! Password strength estimate (M3) for the strength bar and, later, reports. An own
//! estimator (entropy with penalties for common passwords, repeats, sequences, keyboard
//! walks, dates and dictionary words) instead of the heavy `zxcvbn` dependency tree.
//! We estimate and say so; we do not forbid (SECURITY_DESIGN.md).

/// Coarse rating for the UI. Bands start at 0, 28, 36, 60 and 80 bits.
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

use crate::generator::WORDS;
use Weakness::*;
use std::sync::LazyLock;
use zeroize::Zeroizing;

/// Longest prefix searched for patterns.
const MAX_ANALYSED: usize = 256;

static COMMON: LazyLock<Vec<&str>> = LazyLock::new(|| {
    let mut list: Vec<_> = include_str!("../data/common.txt")
        .lines()
        .filter(|s| !s.is_empty() && !s.starts_with('#'))
        .collect();
    list.sort_unstable();
    list
});

fn leet(c: u8) -> u8 {
    match c {
        b'@' | b'4' => b'a',
        b'3' => b'e',
        b'1' | b'!' => b'i',
        b'0' => b'o',
        b'$' | b'5' => b's',
        b'7' | b'+' => b't',
        b'8' => b'b',
        _ => c,
    }
}

// One byte per scalar so ASCII matches always line up with the original.
// Non-ASCII scalars are barriers, never dictionary or keyboard characters.
fn dictionary(part: &[u8], mut offer: impl FnMut(usize, f64, Weakness)) {
    let mut normal = Zeroizing::new([0u8; 16]);
    let mut reversed = Zeroizing::new([0u8; 16]);
    for (slot, &c) in normal.iter_mut().zip(part) {
        *slot = leet(c);
    }
    for n in 3..=part.len().min(normal.len()) {
        let (Some(raw), Some(mapped), Some(back)) = (part.get(..n), normal.get(..n), reversed.get_mut(..n))
        else {
            break;
        };
        if !raw.is_ascii() {
            break;
        }
        for (bytes, penalty) in [(raw, 0.), (mapped, 3.)] {
            if penalty > 0. && raw == mapped {
                break;
            }
            back.copy_from_slice(bytes);
            back.reverse();
            for (key, extra) in [(bytes, penalty), (&*back, penalty + 1.)] {
                if COMMON.binary_search_by(|s| s.as_bytes().cmp(key)).is_ok() {
                    offer(n, (COMMON.len() as f64).log2() + extra, CommonPassword);
                }
                if n <= 9 && WORDS.binary_search_by(|s| s.as_bytes().cmp(key)).is_ok() {
                    offer(n, (7776_f64).log2() + extra, DictionaryWord);
                }
            }
        }
    }
}

fn date(s: &[u8]) -> bool {
    let pair = |a: u8, b: u8| (a - b'0') * 10 + (b - b'0');
    let year = |a, b| matches!((a, b), (b'1', b'9') | (b'2', b'0'));
    let day_month = |a, b, c, d| (1..=31).contains(&pair(a, b)) && (1..=12).contains(&pair(c, d));
    s.iter().all(u8::is_ascii_digit)
        && match *s {
            [a, b, _, _] => year(a, b),
            [a, b, c, d, _, _] => day_month(a, b, c, d) || day_month(c, d, a, b),
            [a, b, c, d, e, f, g, h] => {
                year(e, f) && (day_month(a, b, c, d) || day_month(c, d, a, b))
                    || year(a, b) && day_month(g, h, e, f)
            }
            _ => false,
        }
}

fn runs(part: &[u8], mut offer: impl FnMut(usize, f64, Weakness)) {
    let [a, b, ..] = part else { return };
    if a.is_ascii_alphanumeric() && a.abs_diff(*b) == 1 {
        let step = b.wrapping_sub(*a);
        let len = 1 + part
            .windows(2)
            .take_while(|w| matches!(w,[x,y] if y.is_ascii_alphanumeric() && y.wrapping_sub(*x)==step))
            .count();
        for n in 3..=len {
            offer(n, 6. + (n as f64).log2(), Sequence);
        }
    }
    // Rows, columns, diagonals and alternating rows, in either direction.
    for row in [
        "1234567890-=",
        "qwertyuiop[]",
        "asdfghjkl;'",
        "zxcvbnm,./",
        "!@#$%^&*()_+",
        "1q2w3e4r5t6y7u8i9o0p",
        "q1w2e3r4t5y6u7i8o9p0",
        "qawsedrftgyhujikolp;",
        "aqswdefrgthyjukilo;p",
        "azsxdcfvgbhnjm",
        "zaxscdvfbnghmj",
        "1qaz2wsx3edc4rfv5tgb6yhn7ujm",
        "qwerty123",
        "1qaz",
        "2wsx",
        "3edc",
        "4rfv",
        "5tgb",
        "6yhn",
        "7ujm",
        "8ik,",
        "9ol.",
        "0p;/",
        "2q",
        "3wa",
        "4esz",
        "5rdx",
        "6tfc",
        "7ygv",
        "8uhb",
        "9ijn",
        "0okm",
        "-pl,",
    ] {
        let Some(i) = row.as_bytes().iter().position(|x| x == a) else {
            continue;
        };
        for direction in [-1, 1] {
            let len = part
                .iter()
                .enumerate()
                .take_while(|(j, c)| {
                    i.checked_add_signed(*j as isize * direction)
                        .and_then(|k| row.as_bytes().get(k))
                        == Some(*c)
                })
                .count();
            for n in 3..=len {
                offer(n, 6. + (n as f64).log2(), KeyboardWalk);
            }
        }
    }
}

// A period in bytes is also a scalar boundary for an exact UTF-8 repetition.
// The prefix function tracks the longest proper prefix ending at each byte.
fn repeated_unit(s: &str) -> Option<(&str, usize)> {
    let bytes = s.as_bytes();
    let mut prefix = Zeroizing::new(Vec::with_capacity(bytes.len()));
    prefix.push(0usize);
    let mut matched = 0;
    for byte in bytes.iter().skip(1) {
        while matched > 0 && bytes.get(matched) != Some(byte) {
            matched = *prefix.get(matched - 1)?;
        }
        matched += usize::from(bytes.get(matched) == Some(byte));
        prefix.push(matched);
    }
    let period = bytes.len() - matched;
    if matched == 0 || !bytes.len().is_multiple_of(period) {
        return None;
    }
    Some((s.get(..period)?, bytes.len() / period))
}

fn flag(kind: Weakness) -> u8 {
    1 << kind as u8
}

// Each word edge records its end, cost and warning bit.
type Word = (usize, f64, u8);

// Try separators after each possible first word. Follow only word edges
// separated by the exact same scalars, including case. This also handles
// hyphens inside words and separators made of letters.
fn phrase(chars: &[char], words: &[Vec<Word>]) -> Option<(f64, u8)> {
    let mut result = None;
    for &(start, first, kind) in words.first()? {
        let tail = chars.get(start..)?;
        for len in 1..=32.min(tail.len().saturating_sub(6) / 2) {
            let sep = tail.get(..len)?;
            if words.get(start + len)?.is_empty() {
                continue;
            }
            let cost = sep
                .iter()
                .map(|c| match c {
                    '0'..='9' => 10_f64.log2(),
                    'a'..='z' | 'A'..='Z' => 26_f64.log2(),
                    _ if c.is_ascii() => 33_f64.log2(),
                    _ => 100_f64.log2(),
                })
                .sum::<f64>();
            let mut best = Zeroizing::new(vec![(f64::INFINITY, 0u8); chars.len() + 1]);
            *best.get_mut(start)? = (first + cost, kind);
            for i in start..chars.len() - len {
                let (base, used) = *best.get(i)?;
                if !base.is_finite() || chars.get(i..i + len) != Some(sep) {
                    continue;
                }
                for &(end, bits, flag) in words.get(i + len)? {
                    let slot = best.get_mut(end)?;
                    if base + bits < slot.0 {
                        *slot = (base + bits, used | flag);
                    }
                }
            }
            let &(bits, used) = best.last()?;
            if bits.is_finite() && result.is_none_or(|(old, _)| bits < old) {
                result = Some((bits, used));
            }
        }
    }
    result
}

// Common decorations such as a year, a digit or a final exclamation mark.
fn decorated(input: &[u8], mut offer: impl FnMut(f64)) {
    for size in 1..=4.min(input.len()) {
        for (word, extra) in [input.split_at(input.len() - size), {
            let (prefix, rest) = input.split_at(size);
            (rest, prefix)
        }] {
            if extra
                .iter()
                .all(|c| c.is_ascii_digit() || c.is_ascii_punctuation())
            {
                dictionary(word, |n, cost, kind| {
                    if n == word.len() && kind == CommonPassword {
                        offer(cost + 2. + 2. * size as f64);
                    }
                });
            }
        }
    }
}

/// Estimate log2 guesses by finding a cheapest cover of the password.
/// Each unmatched scalar costs one draw from the combined character classes.
/// Pattern costs approximate a guesser's lists and simple transformation rules.
/// Only the cheapest cover contributes pattern warnings.
pub fn estimate(password: &str) -> Strength {
    // Before capping the pattern search, reduce long exact repetitions.
    let original = password.chars().count();
    let (password, copies) = if original > MAX_ANALYSED {
        repeated_unit(password).unwrap_or((password, 1))
    } else {
        (password, 1)
    };
    let total = if copies == 1 {
        original
    } else {
        password.chars().count()
    };
    let n = total.min(MAX_ANALYSED);
    let mut chars = Zeroizing::new(Vec::with_capacity(n));
    let mut lower = Zeroizing::new(Vec::with_capacity(n));
    let mut classes = 0u8;
    for (k, c) in password.chars().enumerate() {
        if k < n {
            chars.push(c);
            lower.push(if c.is_ascii() {
                c.to_ascii_lowercase() as u8
            } else {
                255
            });
        }
        classes |= match c {
            'a'..='z' => 1,
            'A'..='Z' => 2,
            '0'..='9' => 4,
            _ if c.is_ascii() => 8,
            _ => 16,
        };
    }
    let pool: u32 = [26, 26, 10, 33, 100]
        .iter()
        .enumerate()
        .filter(|(i, _)| classes & (1 << i) != 0)
        .map(|(_, size)| size)
        .sum();
    let brute = f64::from(pool.max(1)).log2();
    let mut weaknesses = Vec::new();
    if original < 8 {
        weaknesses.push(Short);
    }
    if classes.count_ones() < 2 {
        weaknesses.push(FewCharacterClasses);
    }
    // best[i] is the least cost of the first i scalars. Each edge moves forward.
    let mut best = Zeroizing::new(vec![(f64::INFINITY, 0u8); n + 1]);
    if let Some(first) = best.first_mut() {
        first.0 = 0.;
    }
    let mut words = Zeroizing::new(vec![Vec::new(); n]);
    for (i, tokens) in words.iter_mut().enumerate() {
        let Some(part) = lower.get(i..) else { break };
        let Some(&(base, used)) = best.get(i) else { break };
        let Some(rest) = best.get_mut(i + 1..) else { break };
        if let Some(first) = rest.first_mut()
            && base + brute < first.0
        {
            *first = (base + brute, used);
        }
        let mut offer = |len: usize, cost: f64, kind: Weakness| {
            if let Some(end) = rest.get_mut(len - 1)
                && base + cost < end.0
            {
                *end = (base + cost, used | flag(kind));
            }
        };
        if i == 0 {
            decorated(part, |cost| offer(n, cost, CommonPassword));
        }
        dictionary(part, |len, cost, kind| {
            tokens.push((i + len, cost, flag(kind)));
            offer(len, cost, kind);
        });
        runs(part, &mut offer);
        for len in [4, 6, 8] {
            if part.get(..len).is_some_and(date) {
                offer(len, if len == 4 { 8. } else { 16. }, Date);
            }
        }
        // Pay for the first copy via the cover, then encode period and count.
        for period in 1..=i.min(n - i).min(128) {
            let Some(unit) = chars.get(i - period..i) else {
                continue;
            };
            if i >= 2 * period && chars.get(i - 2 * period..i - period) == Some(unit) {
                continue;
            }
            for copies in 1..=(n - i) / period {
                let len = copies * period;
                if chars.get(i + len - period..i + len) != Some(unit) {
                    break;
                }
                offer(
                    len,
                    2. + (period as f64).log2() + ((copies + 1) as f64).log2(),
                    Repeats,
                );
            }
        }
    }
    let (mut bits, mut used) = best.last().copied().unwrap_or_default();
    if let Some((cost, patterns)) = phrase(&chars, &words)
        && cost < bits
    {
        bits = cost;
        used = patterns;
    }
    bits += (total - n) as f64 * brute;
    if copies > 1 {
        bits += 2. + (total as f64).log2() + (copies as f64).log2();
        used |= flag(Repeats);
    }
    for kind in [
        CommonPassword,
        DictionaryWord,
        Repeats,
        Sequence,
        KeyboardWalk,
        Date,
    ] {
        if used & flag(kind) != 0 {
            weaknesses.push(kind);
        }
    }
    let rating = if bits < 28. {
        Rating::VeryWeak
    } else if bits < 36. {
        Rating::Weak
    } else if bits < 60. {
        Rating::Fair
    } else if bits < 80. {
        Rating::Strong
    } else {
        Rating::VeryStrong
    };
    Strength {
        bits,
        rating,
        weaknesses,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use proptest::prelude::*;

    #[test]
    fn patterns() {
        for (input, kind) in [
            ("password", CommonPassword),
            ("P@ssw0rd", CommonPassword),
            ("qwerty123", KeyboardWalk),
            ("19871987", Date),
            ("aaaaaaaa", Repeats),
            ("abcabc", Repeats),
            ("4321", Sequence),
            ("abcd", Sequence),
            ("1qaz", KeyboardWalk),
            ("asdf", KeyboardWalk),
            ("zxcv", KeyboardWalk),
            ("310599", Date),
            ("abacus", DictionaryWord),
            ("suc@b4", DictionaryWord),
            ("🦊🐱🦊🐱", Repeats),
        ] {
            let result = estimate(input);
            assert_eq!(result.rating, Rating::VeryWeak);
            assert!(result.weaknesses.contains(&kind), "missing {kind:?}");
        }
        assert_eq!(estimate("").bits, 0.);
        // Long input stays fast and is not rated lower for its tail.
        let long = "a".repeat(1_000_000);
        let start = std::time::Instant::now();
        assert!(estimate(&long).bits > estimate(&"a".repeat(300)).bits);
        assert!(start.elapsed() < std::time::Duration::from_secs(2));
        assert!(!format!("{:?}", estimate("sentinel")).contains("sentinel"));
    }

    #[test]
    fn common_patterns() {
        for input in [
            "1q2w3e4r",
            "q1w2e3r4",
            "1qaz2wsx",
            "!@#$%^&*",
            "!@#$%^&*()",
            "zaXSCDvf",
        ] {
            let result = estimate(input);
            assert!(result.rating <= Rating::Weak);
            assert!(result.weaknesses.contains(&KeyboardWalk));
        }
        for input in ["pokemon1", "starwars", "starwars!", "2023password", "p0k3m0n!"] {
            let result = estimate(input);
            assert!(result.rating <= Rating::Weak);
            assert!(result.weaknesses.contains(&CommonPassword));
        }
    }

    #[test]
    fn shared_separator() {
        let words = ["correct", "horse", "battery", "staple"];
        let cost: f64 = words.iter().map(|w| estimate(w).bits).sum();
        for separator in ["-", " ", "::", "🐝"] {
            let result = estimate(&words.join(separator));
            assert!(result.rating <= Rating::Fair);
            let separator_cost = if separator == "::" {
                2. * 33_f64.log2()
            } else {
                estimate(separator).bits
            };
            assert!((result.bits - cost - separator_cost).abs() < 0.001);
            assert!(result.weaknesses.contains(&DictionaryWord));
        }
    }

    #[test]
    fn hyphenated_tokens() {
        let result = estimate("drop-down-yo-yo-felt-tip");
        assert!((result.bits - (3. * 7776_f64.log2() + 33_f64.log2())).abs() < 0.001);
    }

    #[test]
    fn long_repetitions() {
        for text in ["a".repeat(275), "🦊🐱".repeat(140)] {
            let result = estimate(&text);
            assert_eq!(result.rating, Rating::VeryWeak);
            assert!(result.weaknesses.contains(&Repeats));
        }
        assert!(repeated_unit("abcab").is_none());
    }

    #[test]
    fn only_winning_patterns() {
        let result = estimate("password");
        assert!(!result.weaknesses.contains(&Repeats));
        assert!(result.weaknesses.contains(&CommonPassword));
    }

    proptest! {
        #[test]
        fn arbitrary_unicode(chars in proptest::collection::vec(any::<char>(),0..128)){
            let s:String=chars.into_iter().collect();
            let result=estimate(&s);
            prop_assert!(result.bits.is_finite() && result.bits>=0.);
        }
    }
}
