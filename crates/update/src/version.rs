//! Version numbers as the releases have them, in the order of Semantic Versioning.
use std::cmp::Ordering;
use std::fmt;

/// The longest version text: it goes into addresses, file names and messages.
const LONGEST: usize = 40;

/// `MAJOR.MINOR.PATCH`, with a `-beta.4` for a test version.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Version {
    text: String,
    core: [u32; 3],
    pre: Vec<Part>,
}

/// One piece between the dots after the `-`. Numbers come before words.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
enum Part {
    Number(u32),
    Word(String),
}

/// Digits without a sign or a leading zero.
fn number(text: &str) -> Option<u32> {
    let plain = text.bytes().all(|b| b.is_ascii_digit()) && (text == "0" || !text.starts_with('0'));
    if plain { text.parse().ok() } else { None }
}

impl Version {
    /// Only this exact form: no `v`, no spaces, no `+build`. What it lets through can stand in an
    /// address, a file name and a command line as it is.
    pub fn parse(text: &str) -> Option<Self> {
        if text.len() > LONGEST {
            return None;
        }
        let (core, pre) = match text.split_once('-') {
            Some((core, pre)) => (core, Some(pre)),
            None => (text, None),
        };
        let mut numbers = core.split('.').map(number);
        let core = [numbers.next()??, numbers.next()??, numbers.next()??];
        if numbers.next().is_some() {
            return None;
        }
        let pre = match pre {
            None => Vec::new(),
            Some(pre) => pre.split('.').map(part).collect::<Option<_>>()?,
        };
        Some(Self {
            text: text.to_owned(),
            core,
            pre,
        })
    }

    /// A test version, such as a beta.
    pub fn is_test(&self) -> bool {
        !self.pre.is_empty()
    }
}

fn part(text: &str) -> Option<Part> {
    if text.is_empty() || !text.bytes().all(|b| b.is_ascii_alphanumeric()) {
        return None;
    }
    if text.bytes().all(|b| b.is_ascii_digit()) {
        return number(text).map(Part::Number);
    }
    Some(Part::Word(text.to_owned()))
}

impl Ord for Version {
    fn cmp(&self, other: &Self) -> Ordering {
        self.core
            .cmp(&other.core)
            // A test version comes before the version it is a test of.
            .then_with(|| other.is_test().cmp(&self.is_test()))
            .then_with(|| self.pre.cmp(&other.pre))
    }
}

impl PartialOrd for Version {
    fn partial_cmp(&self, other: &Self) -> Option<Ordering> {
        Some(self.cmp(other))
    }
}

impl fmt::Display for Version {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.text)
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;

    #[test]
    fn versions_are_in_order() {
        let order = [
            "0.9.10",
            "1.0.0-alpha",
            "1.0.0-beta",
            "1.0.0-beta.4",
            "1.0.0-beta.5",
            "1.0.0-beta.10",
            "1.0.0-rc.1",
            "1.0.0",
            "1.0.1-beta.1",
            "1.0.1",
            "1.0.10",
            "1.2.0",
            "10.0.0",
        ];
        let versions: Vec<_> = order.iter().map(|t| Version::parse(t).unwrap()).collect();
        for (i, a) in versions.iter().enumerate() {
            for (j, b) in versions.iter().enumerate() {
                assert_eq!(a.cmp(b), i.cmp(&j), "{a} and {b}");
            }
        }
        assert!(versions.iter().any(Version::is_test));
        assert_eq!(
            Version::parse("1.0.0-beta.4").unwrap().to_string(),
            "1.0.0-beta.4"
        );
    }

    #[test]
    fn anything_else_is_no_version() {
        for text in [
            "",
            "1",
            "1.0",
            "1.0.0.0",
            "v1.0.0",
            "1.0.0 ",
            " 1.0.0",
            "1.0.0-",
            "1.0.0-beta..1",
            "1.0.0+5",
            "1.0.0-a/b",
            "1.0.0-..",
            "1.0.0-a b",
            "1.0.0-\"x",
            "01.0.0",
            "1.0.0-01",
            "+1.0.0",
            "-1.0.0",
            "1.0.99999999999",
            "1.0.0-é",
            "1.0.0-a-b",
        ] {
            assert!(Version::parse(text).is_none(), "{text:?}");
        }
        assert!(Version::parse(&format!("1.0.0-{}", "a".repeat(60))).is_none());
        // The version of this very build must be one, or no update is ever offered.
        assert!(Version::parse(env!("CARGO_PKG_VERSION")).is_some());
    }
}
