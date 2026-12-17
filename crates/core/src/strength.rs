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
                    offer(n, 7. + extra, CommonPassword);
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
            offer(n, 7. + (n as f64).log2(), Sequence);
        }
    }
    // Straight rows, columns and diagonals, in either direction.
    for row in [
        "1234567890-=",
        "qwertyuiop[]",
        "asdfghjkl;'",
        "zxcvbnm,./",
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
                offer(n, 8. + (n as f64).log2(), KeyboardWalk);
            }
        }
    }
}

/// Estimate log2 guesses by finding a cheapest cover of the password.
/// Each unmatched scalar costs one draw from the combined character classes.
/// Pattern costs approximate a guesser's lists and simple transformation rules.
/// Report detected patterns even when a cheaper overlapping match wins.
pub fn estimate(password: &str) -> Strength {
    // Patterns are searched in the first `MAX_ANALYSED` scalars only (the search grows
    // faster than linearly); each scalar after them costs a brute-force draw.
    let total = password.chars().count();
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
    if total < 8 {
        weaknesses.push(Short);
    }
    if classes.count_ones() < 2 {
        weaknesses.push(FewCharacterClasses);
    }
    // best[i] is the least cost of the first i scalars. Each edge moves forward.
    let mut best = Zeroizing::new(vec![f64::INFINITY; n + 1]);
    if let Some(first) = best.first_mut() {
        *first = 0.;
    }
    for i in 0..n {
        let Some(part) = lower.get(i..) else { break };
        let Some(&base) = best.get(i) else { break };
        let Some(rest) = best.get_mut(i + 1..) else { break };
        if let Some(first) = rest.first_mut() {
            *first = first.min(base + brute);
        }
        let mut offer = |len: usize, cost: f64, kind: Weakness| {
            if let Some(end) = rest.get_mut(len - 1) {
                *end = end.min(base + cost);
                if !weaknesses.contains(&kind) {
                    weaknesses.push(kind);
                }
            }
        };
        dictionary(part, &mut offer);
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
    let bits = best.last().copied().unwrap_or_default() + (total - n) as f64 * brute;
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

    proptest! {
        #[test]
        fn arbitrary_unicode(chars in proptest::collection::vec(any::<char>(),0..128)){
            let s:String=chars.into_iter().collect();
            let result=estimate(&s);
            prop_assert!(result.bits.is_finite() && result.bits>=0.);
        }
    }
}
