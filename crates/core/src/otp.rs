//! One-time codes (M3): HOTP and TOTP (RFC 4226, RFC 6238) and Steam codes, read from
//! every common convention (KDBX.md "Conventions", D14) and written back in the form the
//! entry already uses. The caller passes the time in (D6).
//!
//! Conventions read: the `otp` attribute holding an `otpauth://` URI (KeePassXC);
//! KeePass 2.x `TimeOtp-*` and `HmacOtp-*` attributes (secret as UTF-8, hex, base32 or
//! base64); the older `TOTP Seed` / `TOTP Settings` pair.
//!
//! Precedence when an entry carries several conventions: `otp` (URI) first, then
//! `TimeOtp-*`, then `HmacOtp-*`, then `TOTP Seed` / `TOTP Settings`. A convention counts
//! as present when its secret field is not empty; a present but broken one is an error, the
//! next one is not tried. Writing back uses the convention the settings were read from; a
//! setting that convention cannot express (Steam or SHA-256 in `TimeOtp-*`, more than 8
//! digits, HOTP in a TOTP-only form, and so on) is written as an `otp` URI instead, which
//! wins on the next read.

use base64::Engine as _;
use hmac::{Hmac, KeyInit, Mac};
use kpz_kdbx::secret::{SecretBytes, SecretString, Text, wipe};
use sha1::Sha1;
use sha2::{Sha256, Sha512};
use zeroize::{Zeroize, Zeroizing};

use crate::edit::EntryChange;
use crate::model::Entry;
use crate::time::Timestamp;
use crate::tree::{EditError, FieldValue};
use crate::uuid::Uuid;
use crate::vault::Vault;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Algorithm {
    Sha1,
    Sha256,
    Sha512,
}

/// How the code is written.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Encoder {
    /// Decimal digits (6 to 10).
    Digits(u8),
    /// Steam Guard: 5 characters from Steam's alphabet.
    Steam,
    /// Steam's alphabet with another length (1 to 10), for a URI that asks for one with
    /// `encoder=steam&digits=N` (KeePassXC accepts that; with no `digits` it shows 6).
    /// We default to Steam's real 5 and always write `digits=5` for [`Encoder::Steam`].
    SteamLen(u8),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum OtpKind {
    /// Time-based, with a period in seconds.
    Totp { period: u32 },
    /// Counter-based.
    Hotp { counter: u64 },
}

/// Where the settings were found, and how a change is written back.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Convention {
    /// `otp` attribute with an `otpauth://` URI.
    OtpAuthUri,
    /// KeePass 2.x `TimeOtp-*` attributes.
    KeePassTimeOtp,
    /// KeePass 2.x `HmacOtp-*` attributes.
    KeePassHmacOtp,
    /// `TOTP Seed` and `TOTP Settings`.
    LegacySeedSettings,
}

/// Parsed settings. `Debug` never shows the secret.
#[derive(Clone)]
pub struct OtpSettings {
    pub secret: SecretBytes,
    pub algorithm: Algorithm,
    pub encoder: Encoder,
    pub kind: OtpKind,
    /// Label parts of an `otpauth://` URI, kept for writing back.
    pub issuer: Option<String>,
    pub account: Option<String>,
    pub convention: Convention,
}

impl std::fmt::Debug for OtpSettings {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("OtpSettings")
            .field("algorithm", &self.algorithm)
            .field("encoder", &self.encoder)
            .field("kind", &self.kind)
            .field("convention", &self.convention)
            .finish_non_exhaustive()
    }
}

/// A code ready to show or copy.
pub struct OtpCode {
    pub code: SecretString,
    /// TOTP: the period, and the seconds left in the current one. HOTP: both 0.
    pub period: u32,
    pub remaining: u32,
}

impl std::fmt::Debug for OtpCode {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("OtpCode")
            .field("period", &self.period)
            .field("remaining", &self.remaining)
            .finish_non_exhaustive()
    }
}

/// Errors carry no part of the secret or the URI.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum OtpError {
    /// The settings are present but unreadable (bad URI, bad encoding, unknown algorithm).
    Malformed(&'static str),
    /// Readable but outside what we support (digits, period).
    Unsupported(&'static str),
    /// The time is before 1970 or too far ahead.
    BadTime,
}

impl std::fmt::Display for OtpError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            OtpError::Malformed(why) => write!(f, "one-time code settings are malformed: {why}"),
            OtpError::Unsupported(why) => write!(f, "one-time code settings are unsupported: {why}"),
            OtpError::BadTime => f.write_str("the time is out of range for a one-time code"),
        }
    }
}

impl std::error::Error for OtpError {}

const STEAM_ALPHABET: &[u8; 26] = b"23456789BCDFGHJKMNPQRTVWXY";
const STEAM_LEN: usize = 5;
const MAX_PERIOD: u32 = 3600;

// ------------------------------------------------------------------ encodings

/// Decode RFC 4648 base32: case-insensitive, padding optional, spaces ignored.
/// `None` for an empty or invalid string.
pub fn decode_base32(text: &str) -> Option<SecretBytes> {
    // Reserved up front so the secret bytes never move to a new buffer.
    let mut out: Zeroizing<Vec<u8>> = Zeroizing::new(Vec::with_capacity(text.len() / 8 * 5 + 5));
    let mut acc: u32 = 0;
    let mut bits = 0u32;
    let mut count = 0usize;
    let mut padding = false;
    for c in text.chars() {
        if c == ' ' || c == '\t' {
            continue;
        }
        if c == '=' {
            padding = true;
            continue;
        }
        if padding {
            return None;
        }
        let v = match c {
            'A'..='Z' => c as u32 - 'A' as u32,
            'a'..='z' => c as u32 - 'a' as u32,
            '2'..='7' => c as u32 - '2' as u32 + 26,
            _ => return None,
        };
        count += 1;
        acc = (acc << 5) | v;
        bits += 5;
        if bits >= 8 {
            bits -= 8;
            out.push(u8::try_from((acc >> bits) & 0xff).ok()?);
            acc &= (1 << bits) - 1;
        }
    }
    if out.is_empty() || matches!(count % 8, 1 | 3 | 6) {
        return None;
    }
    acc.zeroize();
    Some(SecretBytes::new(std::mem::take(&mut *out)))
}

fn encode_base32(bytes: &[u8]) -> Zeroizing<String> {
    const A: &[u8; 32] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZ234567";
    let mut out = Zeroizing::new(String::with_capacity(bytes.len().saturating_mul(8) / 5 + 2));
    let mut acc: u32 = 0;
    let mut bits = 0u32;
    for &b in bytes {
        acc = (acc << 8) | u32::from(b);
        bits += 8;
        while bits >= 5 {
            bits -= 5;
            let i = usize::try_from((acc >> bits) & 31).unwrap_or(0);
            out.push(char::from(A.get(i).copied().unwrap_or(b'A')));
        }
        acc &= (1 << bits) - 1;
    }
    if bits > 0 {
        let i = usize::try_from((acc << (5 - bits)) & 31).unwrap_or(0);
        out.push(char::from(A.get(i).copied().unwrap_or(b'A')));
    }
    acc.zeroize();
    out
}

fn decode_hex(text: &str) -> Option<SecretBytes> {
    let mut out: Zeroizing<Vec<u8>> = Zeroizing::new(Vec::with_capacity(text.len() / 2 + 1));
    let mut high: Option<u8> = None;
    for c in text.chars() {
        if c == ' ' || c == '\t' {
            continue;
        }
        let v = u8::try_from(c.to_digit(16)?).ok()?;
        match high.take() {
            None => high = Some(v),
            Some(h) => out.push(h << 4 | v),
        }
    }
    if high.is_some() || out.is_empty() {
        return None;
    }
    Some(SecretBytes::new(std::mem::take(&mut *out)))
}

fn encode_hex(bytes: &[u8]) -> Zeroizing<String> {
    let mut out = Zeroizing::new(String::with_capacity(bytes.len().saturating_mul(2)));
    for b in bytes {
        out.push(char::from_digit(u32::from(b >> 4), 16).unwrap_or('0'));
        out.push(char::from_digit(u32::from(b & 15), 16).unwrap_or('0'));
    }
    out.make_ascii_uppercase();
    out
}

fn decode_base64(text: &str) -> Option<SecretBytes> {
    use base64::alphabet::STANDARD;
    use base64::engine::{DecodePaddingMode, GeneralPurpose, GeneralPurposeConfig};
    const LENIENT: GeneralPurpose = GeneralPurpose::new(
        &STANDARD,
        GeneralPurposeConfig::new()
            .with_decode_padding_mode(DecodePaddingMode::Indifferent)
            .with_decode_allow_trailing_bits(true),
    );
    let mut clean: Zeroizing<String> = Zeroizing::new(String::with_capacity(text.len()));
    clean.extend(text.chars().filter(|c| *c != ' ' && *c != '\t'));
    let mut v: Zeroizing<Vec<u8>> = Zeroizing::new(Vec::with_capacity(clean.len() / 4 * 3 + 3));
    LENIENT.decode_vec(clean.as_bytes(), &mut v).ok()?;
    if v.is_empty() {
        return None;
    }
    Some(SecretBytes::new(std::mem::take(&mut *v)))
}

fn encode_base64(bytes: &[u8]) -> Zeroizing<String> {
    let mut out = Zeroizing::new(String::with_capacity(bytes.len().saturating_add(2) / 3 * 4 + 4));
    base64::engine::general_purpose::STANDARD.encode_string(bytes, &mut out);
    out
}

fn percent_decode(raw: &str) -> Option<Zeroizing<String>> {
    let b = raw.as_bytes();
    let mut out: Zeroizing<Vec<u8>> = Zeroizing::new(Vec::with_capacity(b.len()));
    let mut i = 0;
    while let Some(&c) = b.get(i) {
        if c == b'%' {
            let h = b.get(i + 1).and_then(|c| char::from(*c).to_digit(16))?;
            let l = b.get(i + 2).and_then(|c| char::from(*c).to_digit(16))?;
            out.push(u8::try_from(h * 16 + l).ok()?);
            i += 3;
        } else {
            out.push(c);
            i += 1;
        }
    }
    String::from_utf8(std::mem::take(&mut *out))
        .ok()
        .map(Zeroizing::new)
}

fn percent_encode(text: &str, out: &mut String) {
    for &b in text.as_bytes() {
        if b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.' | b'~') {
            out.push(char::from(b));
        } else {
            out.push('%');
            out.push(
                char::from_digit(u32::from(b >> 4), 16)
                    .unwrap_or('0')
                    .to_ascii_uppercase(),
            );
            out.push(
                char::from_digit(u32::from(b & 15), 16)
                    .unwrap_or('0')
                    .to_ascii_uppercase(),
            );
        }
    }
}

// ------------------------------------------------------------------ the URI

fn parse_algorithm(text: &str) -> Result<Algorithm, OtpError> {
    match text.trim().to_ascii_uppercase().as_str() {
        "SHA1" | "SHA-1" | "HMAC-SHA-1" | "HMAC-SHA1" => Ok(Algorithm::Sha1),
        "SHA256" | "SHA-256" | "HMAC-SHA-256" | "HMAC-SHA256" => Ok(Algorithm::Sha256),
        "SHA512" | "SHA-512" | "HMAC-SHA-512" | "HMAC-SHA512" => Ok(Algorithm::Sha512),
        _ => Err(OtpError::Malformed("unknown algorithm")),
    }
}

fn parse_num<T: std::str::FromStr>(text: &str, what: &'static str) -> Result<T, OtpError> {
    text.trim().parse::<T>().map_err(|_| OtpError::Malformed(what))
}

fn check_digits(d: u8) -> Result<u8, OtpError> {
    if (6..=10).contains(&d) {
        Ok(d)
    } else {
        Err(OtpError::Unsupported("digits must be 6 to 10"))
    }
}

fn check_period(p: u32) -> Result<u32, OtpError> {
    if (1..=MAX_PERIOD).contains(&p) {
        Ok(p)
    } else {
        Err(OtpError::Unsupported("period must be 1 to 3600 seconds"))
    }
}

/// Parse an `otpauth://totp/...` or `otpauth://hotp/...` URI. Also `otpauth://steam/...`
/// and `encoder=steam`. Parameter names are case-insensitive; the first of a repeated
/// name wins. Defaults: SHA-1, 6 digits, 30 seconds, counter 0.
pub fn parse_uri(uri: &str) -> Result<OtpSettings, OtpError> {
    let uri = uri.trim();
    let rest = match uri.get(..10) {
        Some(p) if p.eq_ignore_ascii_case("otpauth://") => uri.get(10..).unwrap_or(""),
        _ => return Err(OtpError::Malformed("not an otpauth URI")),
    };
    let rest = rest.split('#').next().unwrap_or("");
    let (path, query) = match rest.split_once('?') {
        Some((p, q)) => (p, q),
        None => (rest, ""),
    };
    let (kind_text, label_raw) = path.split_once('/').unwrap_or((path, ""));
    let kind_text = kind_text.to_ascii_lowercase();
    if !matches!(kind_text.as_str(), "totp" | "hotp" | "steam") {
        return Err(OtpError::Malformed("unknown type"));
    }

    let mut params: Vec<(String, &str)> = Vec::new();
    for pair in query.split('&') {
        if pair.is_empty() {
            continue;
        }
        // A segment without `=` carries no value; skip it.
        let Some((k, v)) = pair.split_once('=') else {
            continue;
        };
        let k = percent_decode(k).ok_or(OtpError::Malformed("bad escape"))?;
        params.push((k.to_ascii_lowercase(), v));
    }
    let param = |name: &str| -> Result<Option<Zeroizing<String>>, OtpError> {
        match params.iter().find(|(k, _)| k == name) {
            Some((_, v)) => percent_decode(v)
                .map(Some)
                .ok_or(OtpError::Malformed("bad escape")),
            None => Ok(None),
        }
    };

    let secret_text = param("secret")?.ok_or(OtpError::Malformed("no secret"))?;
    let secret = decode_base32(&secret_text).ok_or(OtpError::Malformed("bad secret"))?;

    let algorithm = match param("algorithm")? {
        Some(a) => parse_algorithm(&a)?,
        None => Algorithm::Sha1,
    };
    let steam_encoder = match param("encoder")? {
        Some(e) if e.trim().eq_ignore_ascii_case("steam") => true,
        Some(_) => return Err(OtpError::Unsupported("unknown encoder")),
        None => false,
    };
    let steam = kind_text == "steam" || steam_encoder;
    let encoder = if steam {
        match param("digits")? {
            Some(d) => match parse_num::<u8>(&d, "bad digits")? {
                5 => Encoder::Steam,
                n @ 1..=10 => Encoder::SteamLen(n),
                _ => return Err(OtpError::Unsupported("steam length must be 1 to 10")),
            },
            None => Encoder::Steam,
        }
    } else {
        match param("digits")? {
            Some(d) => Encoder::Digits(check_digits(parse_num::<u8>(&d, "bad digits")?)?),
            None => Encoder::Digits(6),
        }
    };
    let kind = if kind_text == "hotp" {
        let counter = match param("counter")? {
            Some(c) => parse_num::<u64>(&c, "bad counter")?,
            None => 0,
        };
        OtpKind::Hotp { counter }
    } else {
        let period = match param("period")? {
            Some(p) => check_period(parse_num::<u32>(&p, "bad period")?)?,
            None => 30,
        };
        OtpKind::Totp { period }
    };

    // Split at the first literal colon, then decode each part: an escaped colon stays
    // part of its name (`to_uri` escapes the colons it writes inside names).
    let (issuer_raw, account_raw) = match label_raw.split_once(':') {
        Some((i, a)) => (Some(i), a),
        None => (None, label_raw),
    };
    let label_issuer = match issuer_raw {
        Some(i) => Some(
            percent_decode(i)
                .ok_or(OtpError::Malformed("bad escape"))?
                .trim()
                .to_owned(),
        ),
        None => None,
    };
    let account = percent_decode(account_raw)
        .ok_or(OtpError::Malformed("bad escape"))?
        .trim()
        .to_owned();
    let issuer = param("issuer")?
        .map(|i| i.trim().to_owned())
        .or(label_issuer)
        .filter(|i| !i.is_empty());
    let account = Some(account).filter(|a| !a.is_empty());

    Ok(OtpSettings {
        secret,
        algorithm,
        encoder,
        kind,
        issuer,
        account,
        convention: Convention::OtpAuthUri,
    })
}

/// The `otpauth://` URI for `settings`, as KeePassXC writes it. Holds the secret.
pub fn to_uri(settings: &OtpSettings) -> SecretString {
    // Reserved to the upper bound before the secret goes in, so it never reallocates:
    // fixed text, the label (up to 3 bytes per byte, twice for the issuer), the secret.
    let cap = 128usize
        .saturating_add(settings.secret.len().saturating_mul(8) / 5)
        .saturating_add(settings.issuer.as_ref().map_or(0, |i| i.len().saturating_mul(6)))
        .saturating_add(settings.account.as_ref().map_or(0, |a| a.len().saturating_mul(3)));
    let mut s = Zeroizing::new(String::with_capacity(cap));
    s.push_str("otpauth://");
    s.push_str(match settings.kind {
        OtpKind::Totp { .. } => "totp/",
        OtpKind::Hotp { .. } => "hotp/",
    });
    if let Some(i) = &settings.issuer {
        percent_encode(i, &mut s);
        s.push(':');
    }
    if let Some(a) = &settings.account {
        percent_encode(a, &mut s);
    }
    s.push_str("?secret=");
    s.push_str(&encode_base32(settings.secret.as_bytes()));
    if let Some(i) = &settings.issuer {
        s.push_str("&issuer=");
        percent_encode(i, &mut s);
    }
    s.push_str(match settings.algorithm {
        Algorithm::Sha1 => "&algorithm=SHA1",
        Algorithm::Sha256 => "&algorithm=SHA256",
        Algorithm::Sha512 => "&algorithm=SHA512",
    });
    match settings.encoder {
        Encoder::Digits(d) => s.push_str(&format!("&digits={d}")),
        Encoder::Steam => s.push_str("&digits=5&encoder=steam"),
        Encoder::SteamLen(n) => s.push_str(&format!("&digits={n}&encoder=steam")),
    }
    match settings.kind {
        OtpKind::Totp { period } => s.push_str(&format!("&period={period}")),
        OtpKind::Hotp { counter } => s.push_str(&format!("&counter={counter}")),
    }
    SecretString::new(std::mem::take(&mut *s))
}

// ------------------------------------------------------------------ the codes

fn mac_bytes(alg: Algorithm, key: &[u8], msg: &[u8]) -> Result<Zeroizing<Vec<u8>>, OtpError> {
    const BAD: OtpError = OtpError::Malformed("bad key");
    if key.is_empty() {
        return Err(OtpError::Malformed("empty secret"));
    }
    // The finalised digest is copied into a wiped buffer and the stack copy is wiped.
    macro_rules! mac {
        ($d:ty) => {{
            let mut m = Hmac::<$d>::new_from_slice(key).map_err(|_| BAD)?;
            m.update(msg);
            let mut digest = m.finalize().into_bytes();
            let v = Zeroizing::new(digest.to_vec());
            wipe(&mut digest);
            v
        }};
    }
    Ok(match alg {
        Algorithm::Sha1 => mac!(Sha1),
        Algorithm::Sha256 => mac!(Sha256),
        Algorithm::Sha512 => mac!(Sha512),
    })
}

/// RFC 4226 dynamic truncation: a 31-bit value.
fn truncate(mac: &[u8]) -> Result<u32, OtpError> {
    let offset = usize::from(mac.last().ok_or(OtpError::Malformed("empty mac"))? & 0x0f);
    let w = mac
        .get(offset..offset + 4)
        .ok_or(OtpError::Malformed("short mac"))?;
    let mut b = [0u8; 4];
    b.copy_from_slice(w);
    let v = u32::from_be_bytes(b) & 0x7fff_ffff;
    b.zeroize();
    Ok(v)
}

fn format_code(bin: u32, encoder: Encoder) -> Result<SecretString, OtpError> {
    let mut out = Zeroizing::new(String::with_capacity(16));
    match encoder {
        Encoder::Digits(d) => {
            let d = check_digits(d)?;
            let value = u64::from(bin) % 10u64.pow(u32::from(d));
            let digits = Zeroizing::new(value.to_string());
            for _ in digits.len()..usize::from(d) {
                out.push('0');
            }
            out.push_str(&digits);
        }
        Encoder::Steam | Encoder::SteamLen(_) => {
            let len = match encoder {
                Encoder::SteamLen(n) if (1..=10).contains(&n) => usize::from(n),
                Encoder::SteamLen(_) => return Err(OtpError::Unsupported("steam length")),
                _ => STEAM_LEN,
            };
            let mut v = bin;
            for _ in 0..len {
                let i = usize::try_from(v % 26).unwrap_or(0);
                out.push(char::from(STEAM_ALPHABET.get(i).copied().unwrap_or(b'2')));
                v /= 26;
            }
            v.zeroize();
        }
    }
    Ok(SecretString::new(std::mem::take(&mut *out)))
}

fn hotp_value(settings: &OtpSettings, counter: u64) -> Result<SecretString, OtpError> {
    let mac = mac_bytes(
        settings.algorithm,
        settings.secret.as_bytes(),
        &counter.to_be_bytes(),
    )?;
    let mut bin = truncate(&mac)?;
    let r = format_code(bin, settings.encoder);
    bin.zeroize();
    r
}

/// The code for `settings` at `now` (TOTP) or at its counter (HOTP).
pub fn code(settings: &OtpSettings, now: Timestamp) -> Result<OtpCode, OtpError> {
    if let Encoder::Digits(d) = settings.encoder {
        check_digits(d)?;
    }
    match settings.kind {
        OtpKind::Hotp { counter } => Ok(OtpCode {
            code: hotp_value(settings, counter)?,
            period: 0,
            remaining: 0,
        }),
        OtpKind::Totp { period } => {
            let period = check_period(period)?;
            let unix = now.to_unix().ok_or(OtpError::BadTime)?;
            let unix = u64::try_from(unix).map_err(|_| OtpError::BadTime)?;
            let p = u64::from(period);
            let remaining = u32::try_from(p - unix % p).map_err(|_| OtpError::BadTime)?;
            Ok(OtpCode {
                code: hotp_value(settings, unix / p)?,
                period,
                remaining,
            })
        }
    }
}

/// The code for `settings`, and the changes that store the advanced counter when it is
/// HOTP (none for TOTP). The caller applies them with `Vault::edit_entry`.
pub fn code_and_advance(
    entry: &Entry,
    settings: &OtpSettings,
    now: Timestamp,
) -> Result<(OtpCode, Vec<EntryChange>), OtpError> {
    let c = code(settings, now)?;
    match settings.kind {
        OtpKind::Totp { .. } => Ok((c, Vec::new())),
        OtpKind::Hotp { counter } => {
            let mut next = settings.clone();
            next.kind = OtpKind::Hotp {
                counter: counter
                    .checked_add(1)
                    .ok_or(OtpError::Unsupported("counter overflow"))?,
            };
            Ok((c, changes_for(entry, &next)))
        }
    }
}

// ------------------------------------------------------------------ reading fields

const F_OTP: &str = "otp";
const F_TIME_PREFIX: &str = "TimeOtp-Secret";
const F_HMAC_PREFIX: &str = "HmacOtp-Secret";
const F_SEED: &str = "TOTP Seed";
const F_SETTINGS: &str = "TOTP Settings";

/// A field's value, `None` when missing or blank.
fn get(entry: &Entry, name: &str) -> Option<SecretString> {
    let v = entry.field(name)?.reveal();
    if v.as_str().trim().is_empty() {
        None
    } else {
        Some(v)
    }
}

/// The one non-empty secret among the four forms of a KeePass 2.x convention.
fn keepass_secret(entry: &Entry, prefix: &str) -> Result<Option<SecretBytes>, OtpError> {
    let utf8 = get(entry, prefix);
    let hex = get(entry, &format!("{prefix}-Hex"));
    let b32 = get(entry, &format!("{prefix}-Base32"));
    let b64 = get(entry, &format!("{prefix}-Base64"));
    let n = [&utf8, &hex, &b32, &b64].iter().filter(|x| x.is_some()).count();
    if n == 0 {
        return Ok(None);
    }
    if n > 1 {
        return Err(OtpError::Malformed("more than one secret field"));
    }
    let bad = OtpError::Malformed("bad secret");
    if let Some(s) = utf8 {
        return Ok(Some(SecretBytes::new(s.as_str().as_bytes().to_vec())));
    }
    if let Some(s) = hex {
        return decode_hex(s.as_str()).map(Some).ok_or(bad);
    }
    if let Some(s) = b32 {
        return decode_base32(s.as_str()).map(Some).ok_or(bad);
    }
    match b64 {
        Some(s) => decode_base64(s.as_str()).map(Some).ok_or(bad),
        None => Ok(None),
    }
}

fn read_time_otp(entry: &Entry) -> Result<Option<OtpSettings>, OtpError> {
    let Some(secret) = keepass_secret(entry, F_TIME_PREFIX)? else {
        return Ok(None);
    };
    let digits = match get(entry, "TimeOtp-Length") {
        Some(v) => check_digits(parse_num::<u8>(v.as_str(), "bad length")?)?,
        None => 6,
    };
    let period = match get(entry, "TimeOtp-Period") {
        Some(v) => check_period(parse_num::<u32>(v.as_str(), "bad period")?)?,
        None => 30,
    };
    let algorithm = match get(entry, "TimeOtp-Algorithm") {
        Some(v) => parse_algorithm(v.as_str())?,
        None => Algorithm::Sha1,
    };
    Ok(Some(OtpSettings {
        secret,
        algorithm,
        encoder: Encoder::Digits(digits),
        kind: OtpKind::Totp { period },
        issuer: None,
        account: None,
        convention: Convention::KeePassTimeOtp,
    }))
}

fn read_hmac_otp(entry: &Entry) -> Result<Option<OtpSettings>, OtpError> {
    let Some(secret) = keepass_secret(entry, F_HMAC_PREFIX)? else {
        return Ok(None);
    };
    let counter = match get(entry, "HmacOtp-Counter") {
        Some(v) => parse_num::<u64>(v.as_str(), "bad counter")?,
        None => 0,
    };
    Ok(Some(OtpSettings {
        secret,
        algorithm: Algorithm::Sha1,
        encoder: Encoder::Digits(6),
        kind: OtpKind::Hotp { counter },
        issuer: None,
        account: None,
        convention: Convention::KeePassHmacOtp,
    }))
}

fn read_legacy(entry: &Entry) -> Result<Option<OtpSettings>, OtpError> {
    let Some(seed) = get(entry, F_SEED) else {
        return Ok(None);
    };
    let seed_text = seed.as_str().trim();
    if seed_is_uri(entry) {
        let mut s = parse_uri(seed_text)?;
        s.convention = Convention::LegacySeedSettings;
        return Ok(Some(s));
    }
    let secret = decode_base32(seed_text).ok_or(OtpError::Malformed("bad secret"))?;
    let (mut period, mut encoder) = (30, Encoder::Digits(6));
    if let Some(cfg) = get(entry, F_SETTINGS) {
        let mut parts = cfg.as_str().split(';');
        if let Some(p) = parts.next().filter(|p| !p.trim().is_empty()) {
            period = check_period(parse_num::<u32>(p, "bad period")?)?;
        }
        if let Some(d) = parts.next().map(str::trim).filter(|d| !d.is_empty()) {
            encoder = if d.eq_ignore_ascii_case("s") || d.eq_ignore_ascii_case("steam") {
                Encoder::Steam
            } else {
                Encoder::Digits(check_digits(parse_num::<u8>(d, "bad digits")?)?)
            };
        }
    }
    Ok(Some(OtpSettings {
        secret,
        algorithm: Algorithm::Sha1,
        encoder,
        kind: OtpKind::Totp { period },
        issuer: None,
        account: None,
        convention: Convention::LegacySeedSettings,
    }))
}

/// Whether `entry` carries one-time-code settings in any convention: a field `otp`,
/// `TimeOtp-Secret*`, `HmacOtp-Secret*` or `TOTP Seed` with a value. Looks at names and
/// emptiness only, never at a value (for lists); settings that turn out broken show up
/// as an error of [`Vault::otp`].
pub fn has_otp(entry: &Entry) -> bool {
    entry.fields.iter().any(|f| {
        let n = f.name();
        (n == F_OTP || n == F_SEED || n.starts_with(F_TIME_PREFIX) || n.starts_with(F_HMAC_PREFIX))
            && !f.is_empty()
    })
}

/// Read the settings of `entry` (see the module notes for the order).
pub fn settings_of(entry: &Entry) -> Result<Option<OtpSettings>, OtpError> {
    if let Some(u) = get(entry, F_OTP) {
        return parse_uri(u.as_str()).map(Some);
    }
    if let Some(s) = read_time_otp(entry)? {
        return Ok(Some(s));
    }
    if let Some(s) = read_hmac_otp(entry)? {
        return Ok(Some(s));
    }
    read_legacy(entry)
}

// ------------------------------------------------------------------ writing back

fn plain(name: &str, v: impl Into<String>) -> EntryChange {
    EntryChange::SetField {
        name: name.to_owned(),
        value: FieldValue::Plain(Text::new(v.into())),
    }
}

fn protected(name: &str, v: SecretString) -> EntryChange {
    EntryChange::SetField {
        name: name.to_owned(),
        value: FieldValue::Protected(v),
    }
}

/// Upper bound of the text forms (UTF-8, hex, base32, base64) of the secret.
fn secret_text_cap(settings: &OtpSettings) -> usize {
    settings.secret.len().saturating_mul(2).saturating_add(8)
}

/// The secret as a raw `TimeOtp-Secret` / `HmacOtp-Secret` text, only when that is safe
/// to store: valid UTF-8, not blank (a blank field reads as absent), no control
/// characters (XML 1.0 cannot hold them).
fn raw_text(secret: &SecretBytes) -> Option<&str> {
    let t = std::str::from_utf8(secret.as_bytes()).ok()?;
    (!t.trim().is_empty() && !t.chars().any(char::is_control)).then_some(t)
}

fn seed_is_uri(entry: &Entry) -> bool {
    get(entry, F_SEED).is_some_and(|s| {
        s.as_str()
            .trim()
            .get(..10)
            .is_some_and(|p| p.eq_ignore_ascii_case("otpauth://"))
    })
}

fn uri_change(settings: &OtpSettings) -> Vec<EntryChange> {
    vec![protected(F_OTP, to_uri(settings))]
}

/// The changes that store `settings` in `entry`, in the convention they came from (a new
/// entry gets the `otp` URI). Secrets are stored protected. When the convention cannot
/// hold the settings, the `otp` URI is written instead. The caller applies the changes
/// with `Vault::edit_entry`.
pub fn changes_for(entry: &Entry, settings: &OtpSettings) -> Vec<EntryChange> {
    let enc_digits = match settings.encoder {
        Encoder::Digits(d) => Some(d),
        Encoder::Steam | Encoder::SteamLen(_) => None,
    };
    match (settings.convention, settings.kind) {
        (Convention::KeePassTimeOtp, OtpKind::Totp { period })
            if enc_digits.is_some_and(|d| (6..=8).contains(&d)) =>
        {
            let digits = enc_digits.unwrap_or(6);
            let mut out = Vec::new();
            // Keep the secret in the form it already has; UTF-8 only when it still is.
            let mut name = F_TIME_PREFIX.to_owned();
            let mut value: Zeroizing<String> =
                Zeroizing::new(String::with_capacity(secret_text_cap(settings)));
            let existing = [
                (F_TIME_PREFIX, 0u8),
                ("TimeOtp-Secret-Hex", 1),
                ("TimeOtp-Secret-Base32", 2),
                ("TimeOtp-Secret-Base64", 3),
            ]
            .into_iter()
            .find(|(n, _)| get(entry, n).is_some());
            let form = existing.map_or(2, |(_, f)| f);
            match form {
                0 => match raw_text(&settings.secret) {
                    Some(t) => value.push_str(t),
                    None => {
                        out.push(EntryChange::RemoveField(F_TIME_PREFIX.to_owned()));
                        name = format!("{F_TIME_PREFIX}-Base32");
                        value = encode_base32(settings.secret.as_bytes());
                    }
                },
                1 => {
                    name = format!("{F_TIME_PREFIX}-Hex");
                    value = encode_hex(settings.secret.as_bytes());
                }
                3 => {
                    name = format!("{F_TIME_PREFIX}-Base64");
                    value = encode_base64(settings.secret.as_bytes());
                }
                _ => {
                    name = format!("{F_TIME_PREFIX}-Base32");
                    value = encode_base32(settings.secret.as_bytes());
                }
            }
            out.push(protected(&name, SecretString::new(std::mem::take(&mut *value))));
            out.push(plain("TimeOtp-Length", digits.to_string()));
            out.push(plain("TimeOtp-Period", period.to_string()));
            out.push(plain(
                "TimeOtp-Algorithm",
                match settings.algorithm {
                    Algorithm::Sha1 => "HMAC-SHA-1",
                    Algorithm::Sha256 => "HMAC-SHA-256",
                    Algorithm::Sha512 => "HMAC-SHA-512",
                },
            ));
            out
        }
        (Convention::KeePassHmacOtp, OtpKind::Hotp { counter })
            if settings.algorithm == Algorithm::Sha1 && enc_digits == Some(6) =>
        {
            let mut out = Vec::new();
            let mut name = F_HMAC_PREFIX.to_owned();
            let mut value: Zeroizing<String> =
                Zeroizing::new(String::with_capacity(secret_text_cap(settings)));
            let existing = [
                (F_HMAC_PREFIX, 0u8),
                ("HmacOtp-Secret-Hex", 1),
                ("HmacOtp-Secret-Base32", 2),
                ("HmacOtp-Secret-Base64", 3),
            ]
            .into_iter()
            .find(|(n, _)| get(entry, n).is_some());
            match existing.map_or(2, |(_, f)| f) {
                0 => match raw_text(&settings.secret) {
                    Some(t) => value.push_str(t),
                    None => {
                        out.push(EntryChange::RemoveField(F_HMAC_PREFIX.to_owned()));
                        name = format!("{F_HMAC_PREFIX}-Base32");
                        value = encode_base32(settings.secret.as_bytes());
                    }
                },
                1 => {
                    name = format!("{F_HMAC_PREFIX}-Hex");
                    value = encode_hex(settings.secret.as_bytes());
                }
                3 => {
                    name = format!("{F_HMAC_PREFIX}-Base64");
                    value = encode_base64(settings.secret.as_bytes());
                }
                _ => {
                    name = format!("{F_HMAC_PREFIX}-Base32");
                    value = encode_base32(settings.secret.as_bytes());
                }
            }
            out.push(protected(&name, SecretString::new(std::mem::take(&mut *value))));
            out.push(plain("HmacOtp-Counter", counter.to_string()));
            out
        }
        // A URI kept in `TOTP Seed` is updated in place, whatever it holds.
        (Convention::LegacySeedSettings, _) if seed_is_uri(entry) => {
            vec![protected(F_SEED, to_uri(settings))]
        }
        (Convention::LegacySeedSettings, OtpKind::Totp { period })
            if settings.algorithm == Algorithm::Sha1 && !matches!(settings.encoder, Encoder::SteamLen(_)) =>
        {
            let digits = match settings.encoder {
                Encoder::Steam | Encoder::SteamLen(_) => "S".to_owned(),
                Encoder::Digits(d) => d.to_string(),
            };
            vec![
                protected(
                    F_SEED,
                    SecretString::new(std::mem::take(&mut *encode_base32(settings.secret.as_bytes()))),
                ),
                plain(F_SETTINGS, format!("{period};{digits}")),
            ]
        }
        _ => uri_change(settings),
    }
}

// ------------------------------------------------------------------ setup links

/// Longest `otpauth://` link accepted from outside the app.
const MAX_SETUP_LINK: usize = 4096;
/// Longest issuer or account name taken from such a link, in characters.
const MAX_SETUP_NAME: usize = 200;

/// A name from a setup link, fit to show and to store: one line, no control or
/// text-direction characters (they could make it read as another name), bounded.
fn setup_name(name: Option<String>) -> Option<String> {
    let hidden = |c: char| {
        c.is_control()
            || matches!(c, '\u{200B}'..='\u{200F}' | '\u{2028}'..='\u{202E}' | '\u{2060}'..='\u{2069}' | '\u{FEFF}')
    };
    let clean: String = name?
        .chars()
        .filter(|c| !hidden(*c))
        .take(MAX_SETUP_NAME)
        .collect();
    let clean = clean.trim();
    (!clean.is_empty()).then(|| clean.to_owned())
}

/// Read an `otpauth://` link another app handed over (a web page or a QR code: untrusted).
/// Stricter than [`parse_uri`]: bounded, names cleaned, and time-based codes only, because
/// nothing in the apps advances a counter yet.
pub fn parse_setup_link(uri: &str) -> Result<OtpSettings, OtpError> {
    if uri.len() > MAX_SETUP_LINK {
        return Err(OtpError::Malformed("link too long"));
    }
    let mut settings = parse_uri(uri)?;
    if matches!(settings.kind, OtpKind::Hotp { .. }) {
        return Err(OtpError::Unsupported("counter-based codes"));
    }
    settings.issuer = setup_name(settings.issuer);
    settings.account = setup_name(settings.account);
    Ok(settings)
}

/// The shortest setup key taken without a link: 80 bits, the least that sites hand out. A
/// shorter text is more likely a code or a password pasted by mistake.
const MIN_BARE_KEY: usize = 16;

/// Read what a person typed or pasted to set up a code: an `otpauth://` link (as
/// [`parse_setup_link`]), or the base32 key sites show beside the QR code. Groups, dashes
/// and lower case are fine in a key.
pub fn parse_setup_text(text: &str) -> Result<OtpSettings, OtpError> {
    let text = text.trim();
    if let Some((scheme, _)) = text.split_once(':') {
        if scheme.eq_ignore_ascii_case("otpauth-migration") {
            return Err(OtpError::Unsupported("an export of several codes"));
        }
        return parse_setup_link(text);
    }
    if text.len() > MAX_SETUP_LINK {
        return Err(OtpError::Malformed("key too long"));
    }
    let mut key = Zeroizing::new(String::with_capacity(text.len()));
    key.extend(text.chars().filter(|c| !c.is_whitespace() && *c != '-'));
    if key.trim_end_matches('=').len() < MIN_BARE_KEY {
        return Err(OtpError::Malformed("key too short"));
    }
    Ok(OtpSettings {
        secret: decode_base32(&key).ok_or(OtpError::Malformed("bad secret"))?,
        algorithm: Algorithm::Sha1,
        encoder: Encoder::Digits(6),
        kind: OtpKind::Totp { period: 30 },
        issuer: None,
        account: None,
        convention: Convention::OtpAuthUri,
    })
}

/// The secret as the base32 key people type into an app.
pub fn key_text(settings: &OtpSettings) -> SecretString {
    SecretString::new(std::mem::take(&mut *encode_base32(settings.secret.as_bytes())))
}

/// Any field of any one-time-code convention, settings included.
pub(crate) fn is_otp_field(name: &str) -> bool {
    name == F_OTP
        || name == F_SEED
        || name == F_SETTINGS
        || name.starts_with("TimeOtp-")
        || name.starts_with("HmacOtp-")
}

/// The changes that make `settings` the only one-time code of `entry`. An entry that has a
/// code keeps its convention (so the app that wrote it still reads the new one); what is
/// left of the old code in any other field goes, or another app would show stale codes.
pub fn setup_changes(entry: &Entry, settings: &OtpSettings) -> Vec<EntryChange> {
    let mut settings = settings.clone();
    if let Ok(Some(current)) = settings_of(entry) {
        settings.convention = current.convention;
    }
    let mut changes = changes_for(entry, &settings);
    let stale: Vec<String> = entry
        .fields
        .iter()
        .map(|f| f.name())
        .filter(|name| {
            is_otp_field(name)
                && !changes.iter().any(|c| match c {
                    EntryChange::SetField { name: n, .. } | EntryChange::RemoveField(n) => n == name,
                    _ => false,
                })
        })
        .map(str::to_owned)
        .collect();
    changes.extend(stale.into_iter().map(EntryChange::RemoveField));
    changes
}

/// The changes that take the one-time code out of `entry`, whatever convention holds it and
/// also when it is unreadable. Empty when there is none.
pub fn removal_changes(entry: &Entry) -> Vec<EntryChange> {
    entry
        .fields
        .iter()
        .map(|f| f.name())
        .filter(|name| is_otp_field(name))
        .map(|name| EntryChange::RemoveField(name.to_owned()))
        .collect()
}

/// Where a setup link's code goes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum OtpTarget {
    /// A new entry in this group, named after the link's issuer and account.
    NewEntryIn(Uuid),
    /// This entry; a code it has is replaced (the old one stays in its history).
    Entry(Uuid),
}

// ------------------------------------------------------------------ the vault

impl Vault {
    /// Store the code of a link read with [`parse_setup_link`], as one edit. Returns the
    /// entry that holds it.
    pub fn set_up_otp(
        &mut self,
        target: OtpTarget,
        settings: &OtpSettings,
        now: Timestamp,
    ) -> Result<Uuid, EditError> {
        let (id, named) = match target {
            OtpTarget::Entry(id) => (id, false),
            OtpTarget::NewEntryIn(group) => {
                self.group(&group).ok_or(EditError::NoSuchGroup)?;
                (self.add_entry(&group, now)?, true)
            }
        };
        let entry = self.entry(&id).ok_or(EditError::NoSuchEntry)?;
        let mut changes = setup_changes(entry, settings);
        if named {
            if let Some(title) = settings.issuer.as_ref().or(settings.account.as_ref()) {
                changes.push(plain("Title", title.as_str()));
            }
            if let Some(account) = &settings.account {
                changes.push(plain("UserName", account.as_str()));
            }
        }
        self.edit_entry(&id, changes, now)?;
        Ok(id)
    }

    /// The one-time-code settings of `entry`, from whichever convention it uses.
    /// `Ok(None)` when it has none (or the entry does not exist).
    pub fn otp_settings(&self, entry: &Uuid) -> Result<Option<OtpSettings>, OtpError> {
        match self.entry(entry) {
            Some(e) => settings_of(e),
            None => Ok(None),
        }
    }

    /// The current code of `entry` at `now`. `Ok(None)` when it has no OTP settings.
    pub fn otp(&self, entry: &Uuid, now: Timestamp) -> Result<Option<OtpCode>, OtpError> {
        match self.otp_settings(entry)? {
            Some(s) => code(&s, now).map(Some),
            None => Ok(None),
        }
    }
}
