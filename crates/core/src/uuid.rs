//! UUIDs as KDBX stores them: base64 of 16 bytes. The all-zero UUID means "none".

use base64::Engine as _;
use base64::engine::general_purpose::STANDARD as B64;

#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Default)]
pub struct Uuid(pub [u8; 16]);

impl Uuid {
    pub const NIL: Uuid = Uuid([0; 16]);

    pub fn is_nil(&self) -> bool {
        self.0 == [0; 16]
    }

    /// `None` unless the text is canonical base64 of exactly 16 bytes.
    pub fn from_base64(text: &str) -> Option<Uuid> {
        let bytes = B64.decode(text.trim()).ok()?;
        bytes.as_slice().try_into().ok().map(Uuid)
    }

    pub fn to_base64(&self) -> String {
        B64.encode(self.0)
    }

    /// 32 hex digits, with or without the usual hyphens, either case.
    pub fn from_hex(text: &str) -> Option<Uuid> {
        let digits: Vec<u8> = text.bytes().filter(|&b| b != b'-').collect();
        if digits.len() != 32 || !digits.iter().all(u8::is_ascii_hexdigit) {
            return None;
        }
        let mut out = [0u8; 16];
        for (slot, pair) in out.iter_mut().zip(digits.as_chunks::<2>().0) {
            let s = std::str::from_utf8(pair).ok()?;
            *slot = u8::from_str_radix(s, 16).ok()?;
        }
        Some(Uuid(out))
    }

    /// `Some(self)` unless nil.
    pub fn non_nil(self) -> Option<Uuid> {
        (!self.is_nil()).then_some(self)
    }
}

/// 32 lowercase hex digits without hyphens.
impl std::fmt::Display for Uuid {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        for b in self.0 {
            write!(f, "{b:02x}")?;
        }
        Ok(())
    }
}

impl std::fmt::Debug for Uuid {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "Uuid({self})")
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;

    #[test]
    fn base64_and_hex() {
        let u = Uuid([0xab; 16]);
        assert_eq!(Uuid::from_base64(&u.to_base64()), Some(u));
        assert_eq!(u.to_string(), "ab".repeat(16));
        assert_eq!(Uuid::from_hex(&u.to_string()), Some(u));
        assert_eq!(Uuid::from_hex("abababab-abab-abab-ABAB-abababababab"), Some(u));
        assert_eq!(Uuid::from_hex("zz"), None);
        assert_eq!(Uuid::from_hex(&"+f".repeat(16)), None);
        assert_eq!(Uuid::from_base64("AAAA"), None);
        assert_eq!(Uuid::from_base64("not base64!"), None);
        assert!(Uuid::from_base64("AAAAAAAAAAAAAAAAAAAAAA==").unwrap().is_nil());
        assert_eq!(Uuid::NIL.non_nil(), None);
        assert_eq!(u.non_nil(), Some(u));
    }
}
