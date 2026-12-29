//! Free functions: password generator, strength estimate, one-time-code setup links,
//! process hardening.

use kpz_core::generator::{self, CharsetProfile as CoreCharset, PassphraseProfile as CorePassphrase};
use kpz_core::otp::{self, Algorithm, Convention, Encoder, OtpKind, OtpSettings};
use kpz_core::strength;
use kpz_kdbx::secret::{SecretBytes, SecretString};

use crate::command::timestamp;
use crate::error::VaultError;
use crate::records::OtpCode;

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

/// A new password for `profile`, as UTF-8 bytes (Swift `Data`): the caller decides how
/// briefly it lives as a Swift `String`. `InvalidArgument` when the profile leaves no
/// characters or cannot be satisfied.
#[uniffi::export]
pub fn generate_password(profile: PasswordProfile) -> Result<SecretBytes, VaultError> {
    let secret = generator::generate(&profile.into())?;
    Ok(SecretBytes::new(secret.as_str().as_bytes().to_vec()))
}

/// Bits of entropy a password from `profile` carries.
#[uniffi::export]
pub fn profile_entropy(profile: PasswordProfile) -> f64 {
    generator::profile_entropy(&profile.into())
}

/// A new random key file (KeePass's XML version 2.0): 32 random bytes in hex with their
/// check value. The caller writes it to a **new** file, reads it back, and uses the same bytes
/// as `Credentials.keyFile`. Without that file the database can never be opened again.
#[uniffi::export]
pub fn new_key_file() -> Result<SecretBytes, VaultError> {
    use sha2::{Digest, Sha256};
    use zeroize::Zeroizing;
    let mut key = Zeroizing::new([0u8; 32]);
    getrandom::fill(key.as_mut_slice()).map_err(|_| VaultError::Internal)?;
    let check = Sha256::digest(key.as_slice());
    let mut out = SecretBytes::new(Vec::with_capacity(512));
    let text = out.as_mut_vec();
    text.extend_from_slice(
        b"<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n<KeyFile>\n\t<Meta>\n\t\t<Version>2.0</Version>\n\t</Meta>\n\t<Key>\n\t\t<Data Hash=\"",
    );
    let hex = |text: &mut Vec<u8>, bytes: &[u8]| {
        for b in bytes {
            for digit in [b >> 4, b & 15] {
                text.push(if digit < 10 {
                    b'0' + digit
                } else {
                    b'A' + digit - 10
                });
            }
        }
    };
    hex(text, check.get(..4).unwrap_or(&[]));
    text.extend_from_slice(b"\">");
    for (i, word) in key.chunks(4).enumerate() {
        text.extend_from_slice(if i % 4 == 0 { b"\n\t\t\t" } else { b" " });
        hex(text, word);
    }
    text.extend_from_slice(b"\n\t\t</Data>\n\t</Key>\n</KeyFile>\n");
    Ok(out)
}

/// Who an `otpauth://` setup link says its code is for. Names only, never the secret.
#[derive(Clone, PartialEq, Eq, uniffi::Record)]
pub struct OneTimeCodeSetup {
    /// The service, for example a site's name.
    pub issuer: Option<String>,
    /// The account at that service.
    pub account: Option<String>,
}

impl std::fmt::Debug for OneTimeCodeSetup {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("OneTimeCodeSetup").finish_non_exhaustive()
    }
}

/// Check an `otpauth://` link another app handed over, before anything is stored
/// (`Command.setUpOneTimeCode`). `InvalidArgument` when it is not a readable setup link,
/// `Unsupported` for a kind of code we do not make (counter-based ones too).
#[uniffi::export]
pub fn one_time_code_setup(uri: SecretString) -> Result<OneTimeCodeSetup, VaultError> {
    let settings = kpz_core::otp::parse_setup_link(uri.as_str())?;
    Ok(OneTimeCodeSetup {
        issuer: settings.issuer,
        account: settings.account,
    })
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, uniffi::Enum)]
pub enum OneTimeCodeAlgorithm {
    Sha1,
    Sha256,
    Sha512,
}

/// A time-based one-time code as an editor shows it. Holds the key: a revealed secret.
#[derive(Clone, PartialEq, Eq, uniffi::Record)]
pub struct OneTimeCodeSettings {
    /// The setup key in base32, as sites show it beside the QR code.
    pub key: SecretString,
    pub issuer: Option<String>,
    pub account: Option<String>,
    pub algorithm: OneTimeCodeAlgorithm,
    /// 6 to 10 (with `steam` 1 to 10, normally 5).
    pub digits: u32,
    /// Seconds a code lasts, 1 to 3600.
    pub period: u32,
    /// Steam Guard: letters and digits of Steam's own alphabet.
    pub steam: bool,
}

impl std::fmt::Debug for OneTimeCodeSettings {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("OneTimeCodeSettings").finish_non_exhaustive()
    }
}

impl OneTimeCodeSettings {
    pub(crate) fn of(s: &OtpSettings) -> Result<Self, VaultError> {
        let OtpKind::Totp { period } = s.kind else {
            return Err(VaultError::Unsupported);
        };
        let (digits, steam) = match s.encoder {
            Encoder::Digits(n) => (n, false),
            Encoder::Steam => (5, true),
            Encoder::SteamLen(n) => (n, true),
        };
        Ok(OneTimeCodeSettings {
            key: otp::key_text(s),
            issuer: s.issuer.clone(),
            account: s.account.clone(),
            algorithm: match s.algorithm {
                Algorithm::Sha1 => OneTimeCodeAlgorithm::Sha1,
                Algorithm::Sha256 => OneTimeCodeAlgorithm::Sha256,
                Algorithm::Sha512 => OneTimeCodeAlgorithm::Sha512,
            },
            digits: digits.into(),
            period,
            steam,
        })
    }

    /// The core settings, checked by the same reader as a link from outside.
    fn checked(&self) -> Result<(OtpSettings, SecretString), VaultError> {
        let digits = u8::try_from(self.digits).map_err(|_| VaultError::InvalidArgument)?;
        let link = otp::to_uri(&OtpSettings {
            secret: otp::decode_base32(self.key.as_str()).ok_or(VaultError::InvalidArgument)?,
            algorithm: match self.algorithm {
                OneTimeCodeAlgorithm::Sha1 => Algorithm::Sha1,
                OneTimeCodeAlgorithm::Sha256 => Algorithm::Sha256,
                OneTimeCodeAlgorithm::Sha512 => Algorithm::Sha512,
            },
            encoder: match (self.steam, digits) {
                (true, 5) => Encoder::Steam,
                (true, n) => Encoder::SteamLen(n),
                (false, n) => Encoder::Digits(n),
            },
            kind: OtpKind::Totp { period: self.period },
            issuer: self.issuer.clone(),
            account: self.account.clone(),
            convention: Convention::OtpAuthUri,
        });
        Ok((otp::parse_setup_link(link.as_str())?, link))
    }
}

/// Read what a person typed or scanned to set up a code: an `otpauth://` link or the setup
/// key sites show beside the QR code (spaces, dashes and lower case are fine).
/// `InvalidArgument` when it is neither, `Unsupported` for a kind of code we do not make
/// and for an export of several codes.
#[uniffi::export]
pub fn read_one_time_code(text: SecretString) -> Result<OneTimeCodeSettings, VaultError> {
    OneTimeCodeSettings::of(&otp::parse_setup_text(text.as_str())?)
}

/// The `otpauth://` link of `settings`, for `EntryEdit.setOneTimeCode`. Refuses a bad key
/// (`InvalidArgument`) and lengths or periods out of range (`Unsupported`).
#[uniffi::export]
pub fn one_time_code_link(settings: OneTimeCodeSettings) -> Result<SecretString, VaultError> {
    settings.checked().map(|(_, link)| link)
}

/// The code `settings` gives at a time, to compare with another device before storing it.
/// Refuses what `oneTimeCodeLink` refuses.
#[uniffi::export]
pub fn one_time_code_preview(settings: OneTimeCodeSettings, now_unix: i64) -> Result<OtpCode, VaultError> {
    let (settings, _) = settings.checked()?;
    let code = otp::code(&settings, timestamp(now_unix)?)?;
    Ok(OtpCode {
        code: code.code.as_str().to_owned(),
        period: code.period,
        remaining: code.remaining,
    })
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

impl From<strength::Rating> for StrengthRating {
    fn from(r: strength::Rating) -> Self {
        match r {
            strength::Rating::VeryWeak => StrengthRating::VeryWeak,
            strength::Rating::Weak => StrengthRating::Weak,
            strength::Rating::Fair => StrengthRating::Fair,
            strength::Rating::Strong => StrengthRating::Strong,
            strength::Rating::VeryStrong => StrengthRating::VeryStrong,
        }
    }
}

impl From<strength::Weakness> for Weakness {
    fn from(w: strength::Weakness) -> Self {
        match w {
            strength::Weakness::Short => Weakness::Short,
            strength::Weakness::CommonPassword => Weakness::CommonPassword,
            strength::Weakness::DictionaryWord => Weakness::DictionaryWord,
            strength::Weakness::Repeats => Weakness::Repeats,
            strength::Weakness::Sequence => Weakness::Sequence,
            strength::Weakness::KeyboardWalk => Weakness::KeyboardWalk,
            strength::Weakness::Date => Weakness::Date,
            strength::Weakness::FewCharacterClasses => Weakness::FewCharacterClasses,
        }
    }
}

/// Estimate the strength of `password` (UTF-8 bytes; anything else is read with U+FFFD
/// for the bad sequences). We estimate and say so; we do not forbid.
#[uniffi::export]
pub fn estimate_strength(password: SecretBytes) -> StrengthEstimate {
    let lossy;
    let text = match std::str::from_utf8(password.as_bytes()) {
        Ok(t) => t,
        Err(_) => {
            // `into_owned` moves the one repaired copy into a wiped container.
            lossy = SecretString::new(String::from_utf8_lossy(password.as_bytes()).into_owned());
            lossy.as_str()
        }
    };
    let s = strength::estimate(text);
    StrengthEstimate {
        bits: s.bits,
        rating: s.rating.into(),
        weaknesses: s.weaknesses.iter().map(|w| (*w).into()).collect(),
    }
}

/// Keep other programs of the same user from reading this process's memory. For the terminal
/// app and `kpz` only: xdg-desktop-portal refuses file dialogs, links and settings to a
/// program it cannot look at, and a browser proxy is recognized the same way.
#[cfg(target_os = "linux")]
pub fn deny_memory_access() -> bool {
    // SAFETY: `PR_SET_DUMPABLE` takes one integer and touches no memory of ours.
    #[allow(unsafe_code)]
    let rc = unsafe { libc::prctl(libc::PR_SET_DUMPABLE, 0, 0, 0, 0) };
    rc == 0
}

/// Set the process crash-reporting policy before opening any database.
/// Unix disables core dumps. Windows requests no heap in Error Reporting.
/// This does not control administrator-configured dumps or debuggers.
#[uniffi::export]
pub fn harden_process() -> bool {
    #[cfg(unix)]
    {
        // Linux ignores 0 when a program receives the dump (apport, systemd-coredump). A limit
        // of 1 byte stops that dump too, and is too small for one written to a file.
        let bytes = if cfg!(target_os = "linux") { 1 } else { 0 };
        let mut old = libc::rlimit {
            rlim_cur: 0,
            rlim_max: 0,
        };
        // SAFETY: `getrlimit` writes one `rlimit` through the pointer, which is valid and
        // exclusive for the duration of the call.
        #[allow(unsafe_code)]
        let read = unsafe { libc::getrlimit(libc::RLIMIT_CORE, &raw mut old) };
        // Only root may go above a hard limit of 0, which some systems and services set.
        let bytes = if read == 0 { old.rlim_max.min(bytes) } else { bytes };
        let limit = libc::rlimit {
            rlim_cur: bytes,
            rlim_max: bytes,
        };
        // SAFETY: `setrlimit` reads one valid, initialized `rlimit` through the pointer
        // for the duration of the call and keeps no reference to it.
        #[allow(unsafe_code)]
        let rc = unsafe { libc::setrlimit(libc::RLIMIT_CORE, &raw const limit) };
        rc == 0
    }
    #[cfg(windows)]
    {
        use windows_sys::Win32::System::{
            ErrorReporting::{WER_FAULT_REPORTING_FLAG_NOHEAP, WerGetFlags, WerSetFlags},
            Threading::GetCurrentProcess,
        };
        let mut flags = 0;
        // SAFETY: the pseudo-handle refers to this process, and the output
        // variable is live for each synchronous call. Preserve existing flags.
        unsafe {
            let process = GetCurrentProcess();
            // Before the first call to WerSetFlags a new process may have
            // no policy record (HRESULT_FROM_WIN32(ERROR_NOT_FOUND)).
            match WerGetFlags(process, &mut flags) as u32 {
                0 => {}
                0x8007_0490 => flags = 0,
                _ => return false,
            }
            if WerSetFlags(flags | WER_FAULT_REPORTING_FLAG_NOHEAP) < 0 {
                return false;
            }
            flags = 0;
            WerGetFlags(process, &mut flags) >= 0 && flags & WER_FAULT_REPORTING_FLAG_NOHEAP != 0
        }
    }
    #[cfg(not(any(unix, windows)))]
    {
        false
    }
}

/// The key-derivation family a database asks for.
#[derive(Debug, Clone, Copy, PartialEq, Eq, uniffi::Enum)]
pub enum KdfFamily {
    AesKdf,
    Argon2d,
    Argon2id,
}

/// What opening a database will cost before the password is checked: read from the
/// outer header alone, no key needed. A hostile file can ask for about an hour or 4 GiB
/// of work before anything is verified (KDBX 3.1 has no header check before the KDF), so
/// the app shows an unusual cost and asks first (M2 review).
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct KdfCost {
    pub family: KdfFamily,
    /// AES-KDF rounds, or Argon2 iterations.
    pub rounds: u64,
    /// Argon2 memory in bytes; 0 for AES-KDF.
    pub memory_bytes: u64,
    /// Argon2 lanes; 0 for AES-KDF.
    pub lanes: u32,
    /// Far above what any app's defaults or "one second" settings produce: more than
    /// [`UNUSUAL_AES_ROUNDS`] AES rounds, more than [`UNUSUAL_ARGON2_MEMORY`] of Argon2
    /// memory, or more than [`UNUSUAL_ARGON2_WORK`] bytes of memory times iterations.
    pub unusual: bool,
}

/// AES-KDF rounds above which the cost is unusual (several seconds on a current Mac).
pub const UNUSUAL_AES_ROUNDS: u64 = 200_000_000;
/// Argon2 memory above which the cost is unusual (1 GiB).
pub const UNUSUAL_ARGON2_MEMORY: u64 = 1 << 30;
/// Argon2 memory times iterations above which the cost is unusual (16 GiB, e.g. 64 MiB
/// with 256 iterations).
pub const UNUSUAL_ARGON2_WORK: u64 = 16 << 30;

/// Reads the KDF a database file asks for, from its outer header only. Errors as `open`
/// gives them for a file that is not KDBX or whose header is damaged or unsupported.
#[uniffi::export]
pub fn kdf_cost(bytes: Vec<u8>) -> Result<KdfCost, VaultError> {
    kdf_cost_slice(&bytes)
}

/// Borrow the encrypted file in native Rust clients.
pub fn kdf_cost_slice(bytes: &[u8]) -> Result<KdfCost, VaultError> {
    use kpz_kdbx::crypto::kdf::{Argon2Kind, Kdf};
    let header = kpz_kdbx::read_header(bytes)?;
    Ok(match header.kdf {
        Kdf::Aes { rounds, .. } => KdfCost {
            family: KdfFamily::AesKdf,
            rounds,
            memory_bytes: 0,
            lanes: 0,
            unusual: rounds > UNUSUAL_AES_ROUNDS,
        },
        Kdf::Argon2 {
            kind,
            iterations,
            memory,
            parallelism,
            ..
        } => KdfCost {
            family: match kind {
                Argon2Kind::D => KdfFamily::Argon2d,
                Argon2Kind::Id => KdfFamily::Argon2id,
            },
            rounds: iterations,
            memory_bytes: memory,
            lanes: parallelism,
            unusual: memory > UNUSUAL_ARGON2_MEMORY
                || memory.saturating_mul(iterations) > UNUSUAL_ARGON2_WORK,
        },
    })
}

/// Whether `material` (from `Vault.quick_unlock_material`) opens `bytes` without running
/// the KDF: true when the file's KDF still has the material's fingerprint (seed and
/// parameters). When false, `Vault.open_with_quick_unlock` would run the full KDF, so a
/// caller with a memory budget (the AutoFill extension) checks `kdf_cost` first. Reads the
/// outer header only; malformed material or a file that is not KDBX gives false.
#[uniffi::export]
pub fn quick_unlock_skips_kdf(bytes: Vec<u8>, material: SecretBytes) -> bool {
    let Some(m) = crate::quick::Material::parse(material.as_bytes()) else {
        return false;
    };
    drop(material);
    kpz_kdbx::read_header(&bytes).is_ok_and(|h| h.kdf.fingerprint() == m.fingerprint)
}

/// Why key-derivation settings are below the floor (`kpz_core::kdf_floor`). The apps warn
/// and let the user go on (owner decision 2026-12-19).
#[derive(Debug, Clone, Copy, PartialEq, Eq, uniffi::Enum)]
pub enum KdfWeakness {
    /// Argon2 memory below 32 MiB.
    LowMemory,
    /// Argon2 iterations below 2.
    FewIterations,
    /// AES-KDF rounds below 100,000.
    FewRounds,
}

impl From<kpz_core::kdf_floor::KdfWeakness> for KdfWeakness {
    fn from(w: kpz_core::kdf_floor::KdfWeakness) -> Self {
        use kpz_core::kdf_floor::KdfWeakness as W;
        match w {
            W::LowMemory => KdfWeakness::LowMemory,
            W::FewIterations => KdfWeakness::FewIterations,
            W::FewRounds => KdfWeakness::FewRounds,
        }
    }
}

/// `nil` when the settings reach the floor; what is too low otherwise. For the settings
/// forms (new database, database settings, change key).
#[uniffi::export]
pub fn kdf_settings_weakness(settings: crate::KdfSettings) -> Option<KdfWeakness> {
    use crate::KdfSettings as S;
    match settings {
        S::Argon2id {
            memory, iterations, ..
        }
        | S::Argon2d {
            memory, iterations, ..
        } => kpz_core::kdf_floor::argon2_weakness(memory, iterations),
        S::AesKdf { rounds } => kpz_core::kdf_floor::aes_weakness(rounds),
    }
    .map(Into::into)
}

/// The same check on a [`KdfCost`] read from a file's header.
#[uniffi::export]
pub fn kdf_cost_weakness(cost: KdfCost) -> Option<KdfWeakness> {
    match cost.family {
        KdfFamily::AesKdf => kpz_core::kdf_floor::aes_weakness(cost.rounds),
        KdfFamily::Argon2d | KdfFamily::Argon2id => {
            kpz_core::kdf_floor::argon2_weakness(cost.memory_bytes, cost.rounds)
        }
    }
    .map(Into::into)
}

/// The letter tile for an entry without an icon of its own. Colours are `0xRRGGBB`.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct EntryBadge {
    /// Empty when the title has no letter or digit: show the key icon in these colours.
    pub letter: String,
    pub background: u32,
    pub text: u32,
}

/// The tile of an entry with this title, the same in every app.
#[uniffi::export]
pub fn entry_badge(title: String, dark: bool) -> EntryBadge {
    let badge = kpz_core::badge(&title, dark);
    EntryBadge {
        letter: badge.letter,
        background: badge.background,
        text: badge.text,
    }
}

#[cfg(test)]
mod floor_tests {
    use super::*;
    use crate::KdfSettings as S;

    #[test]
    fn settings_and_costs_agree_with_the_floor() {
        let id = |memory, iterations| S::Argon2id {
            memory,
            iterations,
            parallelism: 2,
        };
        assert_eq!(kdf_settings_weakness(id(64 << 20, 2)), None);
        assert_eq!(kdf_settings_weakness(id(32 << 20, 2)), None);
        assert_eq!(
            kdf_settings_weakness(id((32 << 20) - 1, 2)),
            Some(KdfWeakness::LowMemory)
        );
        assert_eq!(
            kdf_settings_weakness(id(64 << 20, 1)),
            Some(KdfWeakness::FewIterations)
        );
        assert_eq!(
            kdf_settings_weakness(S::Argon2d {
                memory: 8 << 20,
                iterations: 1,
                parallelism: 1
            }),
            Some(KdfWeakness::LowMemory)
        );
        assert_eq!(kdf_settings_weakness(S::AesKdf { rounds: 100_000 }), None);
        assert_eq!(
            kdf_settings_weakness(S::AesKdf { rounds: 99_999 }),
            Some(KdfWeakness::FewRounds)
        );
        let cost = |family, rounds, memory_bytes| KdfCost {
            family,
            rounds,
            memory_bytes,
            lanes: 1,
            unusual: false,
        };
        assert_eq!(kdf_cost_weakness(cost(KdfFamily::Argon2id, 2, 64 << 20)), None);
        assert_eq!(
            kdf_cost_weakness(cost(KdfFamily::Argon2d, 1, 64 << 20)),
            Some(KdfWeakness::FewIterations)
        );
        assert_eq!(
            kdf_cost_weakness(cost(KdfFamily::AesKdf, 10, 0)),
            Some(KdfWeakness::FewRounds)
        );
    }
}

#[cfg(test)]
mod key_file_tests {
    use super::*;
    use crate::{Credentials, KdfSettings, NewVaultSettings, Vault};

    #[test]
    fn a_new_key_file_is_the_whole_key_and_every_one_differs() -> Result<(), VaultError> {
        let (a, b) = (new_key_file()?, new_key_file()?);
        assert!(a.as_bytes() != b.as_bytes() && a.as_bytes().starts_with(b"<?xml"));
        let key = |k: &SecretBytes| Credentials {
            password: None,
            key_file: Some(k.clone()),
        };
        let settings = NewVaultSettings {
            name: "T".into(),
            cipher: None,
            kdf: Some(KdfSettings::AesKdf { rounds: 10 }),
            compression: None,
        };
        let file = Vault::create(settings, key(&a), 1_760_000_000)?.save(Default::default(), None)?;
        assert!(Vault::open(file.clone(), key(&a), None).is_ok());
        assert!(Vault::open(file, key(&b), None).is_err());
        // The check value is read: one changed digit of the key is refused, not taken as another key.
        let mut text = a.as_bytes().to_vec();
        let at = text
            .windows(4)
            .position(|w| w == b"\n\t\t\t")
            .map_or(0, |i| i + 4);
        if let Some(digit) = text.get_mut(at) {
            *digit = if *digit == b'0' { b'1' } else { b'0' };
        }
        assert!(
            Vault::create(
                NewVaultSettings {
                    name: "T".into(),
                    cipher: None,
                    kdf: None,
                    compression: None
                },
                Credentials {
                    password: None,
                    key_file: Some(SecretBytes::new(text))
                },
                1_760_000_000,
            )
            .is_err()
        );
        Ok(())
    }
}
