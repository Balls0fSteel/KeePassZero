//! The signed list of versions, `update.txt` on the website.
//!
//! ```text
//! KeePassZero updates 1
//! signature=<Base64 of a P-256 ECDSA signature, r and s, 64 bytes>
//! stable=1.0.0
//! stable-x64=<SHA-256 in hex> <bytes>
//! stable-arm64=<SHA-256 in hex> <bytes>
//! test=1.1.0-beta.1
//! test-x64=...
//! test-arm64=...
//! ```
//!
//! Everything after the line with the signature is signed, together with the first line. Nothing
//! is read from the rest before the signature is checked. Either version can be missing. Keys that a
//! version does not know are skipped, so later lists can say more.
use crate::version::Version;
use base64::{Engine, engine::general_purpose::STANDARD};
use p256::ecdsa::{
    Signature, SigningKey, VerifyingKey,
    signature::{Signer, Verifier},
};
use sha2::{Digest, Sha256};
use std::fmt::Write;

/// The first line; part of what is signed, so no other text signed with the key can pass as a list.
const HEAD: &str = "KeePassZero updates 1\n";
const SIGNED: &str = "signature=";
/// The largest list and the largest setup program that are taken. The setup has about 3 MB.
pub const LARGEST_LIST: u64 = 16 << 10;
pub const LARGEST_SETUP: u64 = 64 << 20;

/// What a setup program must be.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct File {
    pub sha256: [u8; 32],
    pub size: u64,
}

/// A version with its setup programs, by architecture.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Release {
    pub version: Version,
    pub files: Vec<(String, File)>,
}

/// The newest version for everyone, and the newest test version.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct List {
    pub stable: Option<Release>,
    pub test: Option<Release>,
}

/// Why a list was refused.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Refused {
    /// Not a list: an error page, a cut file.
    Format,
    /// Not signed by a key this build trusts, or changed after it was signed.
    Signature,
}

/// The name of the setup program of a version.
pub fn setup_name(version: &Version, arch: &str) -> String {
    // The pre-rename releases have only the old filename. Later releases also publish
    // a byte-identical alias under that name for clients that construct it themselves.
    let prefix = if matches!(
        version.to_string().as_str(),
        "1.0.0-beta.1" | "1.0.0-beta.2" | "1.0.0-beta.3" | "1.0.0-beta.4" | "1.0.0-beta.5" | "1.0.0-beta.6"
    ) {
        "keepasszero"
    } else {
        "vaultbadger"
    };
    format!("{prefix}-setup-{version}-{arch}.exe")
}

/// The SHA-256 and the size of what `read` gives, at most `limit` bytes.
pub fn measure(mut read: impl std::io::Read, limit: u64) -> std::io::Result<File> {
    let (mut hash, mut size) = (Sha256::new(), 0u64);
    let mut buffer = vec![0u8; 64 << 10];
    loop {
        let got = read.read(&mut buffer)?;
        let Some(piece) = buffer.get(..got).filter(|p| !p.is_empty()) else {
            break;
        };
        size += got as u64;
        if size > limit {
            return Err(std::io::ErrorKind::FileTooLarge.into());
        }
        hash.update(piece);
    }
    Ok(File {
        sha256: hash.finalize().into(),
        size,
    })
}

fn verifying_key(base64: &str) -> Option<VerifyingKey> {
    VerifyingKey::from_sec1_bytes(&STANDARD.decode(base64).ok()?).ok()
}

/// The public half of a key as [`crate::keys::TRUSTED`] has it.
pub fn public_text(key: &SigningKey) -> String {
    STANDARD.encode(key.verifying_key().to_sec1_point(false).as_bytes())
}

impl List {
    /// Check the signature with the `trusted` keys and read the list.
    pub fn open(text: &[u8], trusted: &[String]) -> Result<Self, Refused> {
        let text = std::str::from_utf8(text).map_err(|_| Refused::Format)?;
        let rest = text.strip_prefix(HEAD).ok_or(Refused::Format)?;
        let (line, body) = rest.split_once('\n').ok_or(Refused::Format)?;
        let signature = line.strip_prefix(SIGNED).ok_or(Refused::Format)?;
        let signature = STANDARD.decode(signature).map_err(|_| Refused::Format)?;
        let signature = Signature::from_slice(&signature).map_err(|_| Refused::Format)?;
        let signed = format!("{HEAD}{body}");
        let good = trusted
            .iter()
            .filter_map(|k| verifying_key(k))
            .any(|k| k.verify(signed.as_bytes(), &signature).is_ok());
        if !good {
            return Err(Refused::Signature);
        }
        Self::read(body).ok_or(Refused::Format)
    }

    /// The list as a file, signed.
    pub fn sign(&self, key: &SigningKey) -> String {
        let mut body = String::new();
        for (name, release) in [("stable", &self.stable), ("test", &self.test)] {
            let Some(release) = release else { continue };
            let _ = writeln!(body, "{name}={}", release.version);
            for (arch, file) in &release.files {
                let _ = write!(body, "{name}-{arch}=");
                for byte in file.sha256 {
                    let _ = write!(body, "{byte:02x}");
                }
                let _ = writeln!(body, " {}", file.size);
            }
        }
        let signature: Signature = key.sign(format!("{HEAD}{body}").as_bytes());
        format!("{HEAD}{SIGNED}{}\n{body}", STANDARD.encode(signature.to_bytes()))
    }

    fn read(body: &str) -> Option<Self> {
        let pairs: Vec<_> = body.lines().filter_map(|l| l.split_once('=')).collect();
        // One value for a key: which of two would count is not left to chance.
        for (i, (key, _)) in pairs.iter().enumerate() {
            if pairs.iter().skip(i + 1).any(|(other, _)| other == key) {
                return None;
            }
        }
        let release = |name: &str| -> Option<Option<Release>> {
            let Some((_, version)) = pairs.iter().find(|(k, _)| *k == name) else {
                return Some(None);
            };
            let version = Version::parse(version)?;
            if version.is_test() != (name == "test") {
                return None;
            }
            let mut files = Vec::new();
            for (key, value) in &pairs {
                if let Some(arch) = key.strip_prefix(name).and_then(|k| k.strip_prefix('-')) {
                    files.push((arch.to_owned(), file(value)?));
                }
            }
            Some(Some(Release { version, files }))
        };
        Some(Self {
            stable: release("stable")?,
            test: release("test")?,
        })
    }

    /// What to offer to someone who has `current` on `arch`: the newest version above it that has
    /// a setup program for them. Test versions are offered only to those who run one.
    pub fn newer(&self, current: &Version, arch: &str) -> Option<(&Version, &File)> {
        [&self.stable, &self.test]
            .into_iter()
            .flatten()
            .filter(|r| r.version > *current && (current.is_test() || !r.version.is_test()))
            .filter_map(|r| {
                let file = r.files.iter().find(|(a, _)| a == arch)?;
                Some((&r.version, &file.1))
            })
            .max_by(|a, b| a.0.cmp(b.0))
    }
}

/// `<64 hex digits> <bytes>`.
fn file(text: &str) -> Option<File> {
    let (hex, size) = text.split_once(' ')?;
    if hex.len() != 64 || !hex.bytes().all(|b| b.is_ascii_hexdigit()) {
        return None;
    }
    let mut sha256 = [0u8; 32];
    for (i, byte) in sha256.iter_mut().enumerate() {
        *byte = u8::from_str_radix(hex.get(2 * i..2 * i + 2)?, 16).ok()?;
    }
    let size = size.parse().ok().filter(|n| (1..=LARGEST_SETUP).contains(n))?;
    Some(File { sha256, size })
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::indexing_slicing)]
mod tests {
    use super::*;

    fn key(seed: u8) -> SigningKey {
        SigningKey::from_slice(&[seed; 32]).unwrap()
    }
    fn version(text: &str) -> Version {
        Version::parse(text).unwrap()
    }
    fn release(text: &str, archs: &[&str]) -> Release {
        let file = |n: usize| File {
            sha256: [n as u8 + 1; 32],
            size: 1000 + n as u64,
        };
        Release {
            version: version(text),
            files: archs
                .iter()
                .enumerate()
                .map(|(n, a)| ((*a).to_owned(), file(n)))
                .collect(),
        }
    }
    fn both() -> List {
        List {
            stable: Some(release("1.0.0", &["x64", "arm64"])),
            test: Some(release("1.1.0-beta.2", &["x64", "arm64"])),
        }
    }

    #[test]
    fn a_signed_list_reads_back_and_a_changed_one_is_refused() {
        let (key, other) = (key(7), key(8));
        let trusted = [public_text(&key)];
        let list = both();
        let text = list.sign(&key);
        assert_eq!(List::open(text.as_bytes(), &trusted), Ok(list.clone()));
        // A second key can take over, and an unreadable one is no obstacle.
        let more = ["nonsense".to_owned(), public_text(&other), public_text(&key)];
        assert_eq!(List::open(text.as_bytes(), &more), Ok(list.clone()));
        assert_eq!(List::open(text.as_bytes(), &[]), Err(Refused::Signature));
        assert_eq!(
            List::open(list.sign(&other).as_bytes(), &trusted),
            Err(Refused::Signature)
        );
        // Every single changed byte, wherever it is.
        for at in 0..text.len() {
            let mut bad = text.clone().into_bytes();
            bad[at] ^= 1;
            assert!(List::open(&bad, &trusted).is_err(), "byte {at}");
        }
        for cut in 0..text.len() {
            assert!(
                List::open(&text.as_bytes()[..cut], &trusted).is_err(),
                "cut at {cut}"
            );
        }
        let longer = format!("{text}test-x64=1\n");
        assert_eq!(List::open(longer.as_bytes(), &trusted), Err(Refused::Signature));
        assert_eq!(
            List::open(b"<!DOCTYPE html>\n<p>Not found\n", &trusted),
            Err(Refused::Format)
        );
    }

    #[test]
    fn what_is_offered_depends_on_what_runs() {
        let list = both();
        let newer =
            |current: &str, arch: &str| list.newer(&version(current), arch).map(|(v, _)| v.to_string());
        assert_eq!(newer("0.9.0", "x64").as_deref(), Some("1.0.0"));
        assert_eq!(newer("1.0.0", "x64"), None, "no test version unasked");
        assert_eq!(newer("1.0.0-beta.4", "arm64").as_deref(), Some("1.1.0-beta.2"));
        assert_eq!(newer("1.1.0-beta.2", "x64"), None);
        assert_eq!(newer("1.1.0-beta.10", "x64"), None, "never an older one");
        assert_eq!(newer("2.0.0", "x64"), None);
        assert_eq!(newer("0.9.0", "riscv"), None);
        // The test version that has no setup for this PC does not hide the one that has.
        let list = List {
            test: Some(release("1.1.0-beta.2", &["x64"])),
            ..both()
        };
        let offer = list.newer(&version("1.0.0-beta.4"), "arm64").unwrap();
        assert_eq!(offer.0.to_string(), "1.0.0");
        assert_eq!(offer.1.size, 1001);
        assert!(List::default().newer(&version("1.0.0"), "x64").is_none());
    }

    #[test]
    fn a_list_that_makes_no_sense_is_refused_even_when_signed() {
        let sum = "ab".repeat(32);
        let good = format!("stable=1.0.0\nstable-x64={sum} 5\nlater-key=anything\nno value\n");
        let list = List::read(&good).unwrap();
        assert_eq!(
            list.stable.unwrap().files,
            [("x64".to_owned(), file(&format!("{sum} 5")).unwrap())]
        );
        assert!(list.test.is_none());
        for bad in [
            "stable=1.0.0-beta.1\n".to_owned(),
            "test=1.0.0\n".to_owned(),
            "stable=latest\n".to_owned(),
            "stable=1.0.0\nstable=1.0.1\n".to_owned(),
            format!("stable=1.0.0\nstable-x64={sum}\n"),
            format!("stable=1.0.0\nstable-x64={sum} 0\n"),
            format!("stable=1.0.0\nstable-x64={sum} {}\n", LARGEST_SETUP + 1),
            format!("stable=1.0.0\nstable-x64={} 5\n", "zz".repeat(32)),
            format!("stable=1.0.0\nstable-x64={} 5\n", "é".repeat(32)),
        ] {
            assert!(List::read(&bad).is_none(), "{bad}");
        }
    }

    #[test]
    fn a_file_is_measured_up_to_its_limit() {
        let file = measure(&b"abc"[..], 3).unwrap();
        assert_eq!(file.size, 3);
        assert_eq!(file.sha256[..4], [0xba, 0x78, 0x16, 0xbf]);
        assert!(measure(&b"abcd"[..], 3).is_err());
        assert_eq!(
            setup_name(&version("1.0.0-beta.5"), "x64"),
            "keepasszero-setup-1.0.0-beta.5-x64.exe"
        );
        assert_eq!(
            setup_name(&version("1.0.0-beta.6"), "arm64"),
            "keepasszero-setup-1.0.0-beta.6-arm64.exe"
        );
        assert_eq!(
            setup_name(&version("1.0.0-beta.7"), "x64"),
            "vaultbadger-setup-1.0.0-beta.7-x64.exe"
        );
    }
}
