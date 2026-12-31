//! One-time codes in the client: what someone may paste to set one up, and the line that shows
//! the running code. No Win32 here. The pasted text is a secret: it is checked by the core,
//! stays in wiping containers and never appears in a message.
use crate::{OtpCode, SecretString, VaultError, one_time_code_setup};
use zeroize::Zeroizing;

pub const EMPTY: &str = "Paste a setup link or a setup key first.";
pub const UNREADABLE: &str =
    "That is not a setup link (it starts with otpauth://) or a setup key. Nothing was changed.";
pub const UNSUPPORTED: &str = "This kind of code or one of its settings is not supported. VaultBadger makes time-based codes only. Nothing was changed.";
pub const EXPORT: &str = "That is an export of several codes from another app. VaultBadger reads setup links for one code. Nothing was changed.";
/// The shortest setup key taken without a link: 80 bits, the least that sites hand out. A
/// shorter text is more likely a code or a password pasted by mistake.
const KEY_MIN: usize = 16;

/// A checked setup, ready to store.
pub struct Setup {
    pub uri: SecretString,
    /// The service or account the link names; a bare key names nothing.
    pub name: Option<String>,
}

/// Read what was pasted: an `otpauth://` link, or the Base32 key that sites show beside the QR
/// code (groups, dashes and lower case are fine).
pub fn read(pasted: &str) -> Result<Setup, &'static str> {
    let text = pasted.trim();
    if text.is_empty() {
        return Err(EMPTY);
    }
    let scheme = text.split(':').next().unwrap_or_default();
    if scheme.eq_ignore_ascii_case("otpauth-migration") {
        return Err(EXPORT);
    }
    let link = if text.contains(':') {
        Zeroizing::new(text.to_owned())
    } else {
        let mut key = Zeroizing::new(String::with_capacity(text.len()));
        key.extend(
            text.chars()
                .filter(|c| !c.is_whitespace() && !matches!(c, '-' | '='))
                .map(|c| c.to_ascii_uppercase()),
        );
        if key.len() < KEY_MIN || !key.bytes().all(|b| matches!(b, b'A'..=b'Z' | b'2'..=b'7')) {
            return Err(UNREADABLE);
        }
        Zeroizing::new(format!("otpauth://totp/?secret={}", key.as_str()))
    };
    let uri = SecretString::new(link.as_str().to_owned());
    match one_time_code_setup(uri.clone()) {
        Ok(found) => Ok(Setup {
            uri,
            name: found.issuer.or(found.account),
        }),
        Err(VaultError::Unsupported) => Err(UNSUPPORTED),
        Err(_) => Err(UNREADABLE),
    }
}

/// The line under the details: the code in two groups and the seconds it has left.
pub fn line(code: Option<&OtpCode>) -> Zeroizing<String> {
    let Some(code) = code else {
        return Zeroizing::new("One-time code: cannot be read".to_owned());
    };
    if code.period == 0 {
        return Zeroizing::new("One-time code: counter-based, not supported here".to_owned());
    }
    let digits = code.code.as_str();
    let half = digits.len().div_ceil(2);
    let (a, b) = digits.split_at_checked(half).unwrap_or((digits, ""));
    Zeroizing::new(format!("One-time code: {a} {b}   ({} s left)", code.remaining))
}

/// `123456` as `123 456`: people read and type codes in groups.
pub fn grouped(code: &str) -> String {
    let count = code.chars().count();
    if count < 6 || !code.chars().all(|c| c.is_ascii_digit()) {
        return code.to_owned();
    }
    let part = if count.is_multiple_of(4) { 4 } else { 3 };
    let mut text = String::with_capacity(count + 3);
    for (i, c) in code.chars().enumerate() {
        // What does not divide goes to the last group.
        if i > 0 && i % part == 0 && count - i >= part {
            text.push(' ');
        }
        text.push(c);
    }
    text
}

#[cfg(test)]
mod tests {
    use super::*;

    const KEY: &str = "JBSWY3DPEHPK3PXP";

    #[test]
    fn links_and_keys_are_read_and_everything_else_is_refused_in_words() {
        let named = read(&format!(
            "  otpauth://totp/Example:demo?secret={KEY}&issuer=Example \r\n"
        ));
        assert_eq!(named.ok().and_then(|s| s.name).as_deref(), Some("Example"));
        for key in [
            KEY,
            "jbsw y3dp ehpk 3pxp",
            "JBSW-Y3DP-EHPK-3PXP",
            "JBSWY3DPEHPK3PXP====",
        ] {
            let setup = read(key);
            assert!(
                setup.is_ok_and(|s| s.name.is_none() && s.uri.as_str().ends_with(KEY)),
                "a setup key"
            );
        }
        let refused = |text: &str| read(text).err();
        assert_eq!(refused("  "), Some(EMPTY));
        for bad in [
            "123456",
            "JBSWY3DP",
            "JBSWY3DPEHPK3PX1",
            "https://example.org/",
            "otpauth://totp/x",
        ] {
            assert_eq!(refused(bad), Some(UNREADABLE), "{bad}");
        }
        assert_eq!(
            refused(&format!("otpauth://hotp/x?secret={KEY}&counter=1")),
            Some(UNSUPPORTED)
        );
        assert_eq!(refused("otpauth-migration://offline?data=AAAA"), Some(EXPORT));
    }

    #[test]
    fn the_line_groups_the_digits_and_counts_down() {
        let code = |text: &str, period, remaining| OtpCode {
            code: text.into(),
            period,
            remaining,
        };
        assert_eq!(
            line(Some(&code("123456", 30, 7))).as_str(),
            "One-time code: 123 456   (7 s left)"
        );
        assert_eq!(
            line(Some(&code("12345678", 60, 59))).as_str(),
            "One-time code: 1234 5678   (59 s left)"
        );
        assert!(line(Some(&code("123456", 0, 0))).contains("not supported"));
        assert!(line(None).contains("cannot be read"));
    }
}
