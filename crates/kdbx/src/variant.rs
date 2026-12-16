//! Variant dictionary (KDBX 4): typed key/value records used for KDF parameters and public
//! custom data. Order and unknown types are kept so a save can write them back (D4).

use crate::error::{Error, Result};
use crate::limits::MAX_HEADER_FIELD;

/// `Debug` shows strings and bytes by length only: they can hold a KDF secret (`K`) or
/// an app's data.
#[derive(Clone, PartialEq, Eq)]
pub enum VariantValue {
    U32(u32),
    U64(u64),
    Bool(bool),
    I32(i32),
    I64(i64),
    String(String),
    Bytes(Vec<u8>),
    /// A type id we do not know, kept with its raw data.
    Unknown {
        kind: u8,
        data: Vec<u8>,
    },
}

impl std::fmt::Debug for VariantValue {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            VariantValue::U32(v) => write!(f, "U32({v})"),
            VariantValue::U64(v) => write!(f, "U64({v})"),
            VariantValue::Bool(v) => write!(f, "Bool({v})"),
            VariantValue::I32(v) => write!(f, "I32({v})"),
            VariantValue::I64(v) => write!(f, "I64({v})"),
            VariantValue::String(s) => write!(f, "String(<{} bytes>)", s.len()),
            VariantValue::Bytes(b) => write!(f, "Bytes(<{} bytes>)", b.len()),
            VariantValue::Unknown { kind, data } => write!(f, "Unknown({kind}, <{} bytes>)", data.len()),
        }
    }
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct VariantDictionary {
    /// Format version as stored (the high byte is the major version).
    pub version: u16,
    /// Items in file order.
    pub items: Vec<(String, VariantValue)>,
}

/// A bounds-checked cursor over a byte slice.
struct Reader<'a> {
    bytes: &'a [u8],
    pos: usize,
}

impl<'a> Reader<'a> {
    fn take(&mut self, n: usize) -> Result<&'a [u8]> {
        let end = self
            .pos
            .checked_add(n)
            .ok_or(Error::damaged("variant dictionary: truncated"))?;
        let out = self
            .bytes
            .get(self.pos..end)
            .ok_or(Error::damaged("variant dictionary: truncated"))?;
        self.pos = end;
        Ok(out)
    }

    fn u8(&mut self) -> Result<u8> {
        self.take(1)?
            .first()
            .copied()
            .ok_or(Error::damaged("variant dictionary: truncated"))
    }

    fn u16(&mut self) -> Result<u16> {
        let b: [u8; 2] = self
            .take(2)?
            .try_into()
            .map_err(|_| Error::damaged("variant dictionary: truncated"))?;
        Ok(u16::from_le_bytes(b))
    }

    /// A u32 length, checked against the per-field limit.
    fn len(&mut self) -> Result<usize> {
        let b: [u8; 4] = self
            .take(4)?
            .try_into()
            .map_err(|_| Error::damaged("variant dictionary: truncated"))?;
        let n = usize::try_from(u32::from_le_bytes(b))
            .map_err(|_| Error::LimitExceeded("variant dictionary field"))?;
        if n > MAX_HEADER_FIELD {
            return Err(Error::LimitExceeded("variant dictionary field"));
        }
        Ok(n)
    }
}

fn fixed<const N: usize>(data: &[u8]) -> Result<[u8; N]> {
    data.try_into()
        .map_err(|_| Error::damaged("variant dictionary: value size"))
}

impl VariantDictionary {
    /// Parse a whole dictionary. Rejects an unknown major version, truncation, a missing
    /// end marker, and lengths beyond [`crate::limits::MAX_HEADER_FIELD`].
    pub fn parse(bytes: &[u8]) -> Result<Self> {
        let mut r = Reader { bytes, pos: 0 };
        let version = r.u16()?;
        if version >> 8 > 1 {
            return Err(Error::damaged("variant dictionary: unsupported version"));
        }
        let mut items = Vec::new();
        loop {
            let kind = r.u8()?;
            if kind == 0 {
                break;
            }
            let key_len = r.len()?;
            let key = std::str::from_utf8(r.take(key_len)?)
                .map_err(|_| Error::damaged("variant dictionary: key encoding"))?
                .to_owned();
            let value_len = r.len()?;
            let data = r.take(value_len)?;
            let value = match kind {
                0x04 => VariantValue::U32(u32::from_le_bytes(fixed(data)?)),
                0x05 => VariantValue::U64(u64::from_le_bytes(fixed(data)?)),
                0x08 => {
                    let [b] = fixed::<1>(data)?;
                    VariantValue::Bool(b != 0)
                }
                0x0C => VariantValue::I32(i32::from_le_bytes(fixed(data)?)),
                0x0D => VariantValue::I64(i64::from_le_bytes(fixed(data)?)),
                0x18 => VariantValue::String(
                    std::str::from_utf8(data)
                        .map_err(|_| Error::damaged("variant dictionary: string encoding"))?
                        .to_owned(),
                ),
                0x42 => VariantValue::Bytes(data.to_vec()),
                other => VariantValue::Unknown {
                    kind: other,
                    data: data.to_vec(),
                },
            };
            items.push((key, value));
        }
        Ok(VariantDictionary { version, items })
    }

    /// Serialize with the stored `version`, items in order and unknown kinds written back
    /// raw, then the end byte. Fields beyond [`crate::limits::MAX_HEADER_FIELD`] (which a
    /// read would refuse) give `LimitExceeded`.
    pub fn to_bytes(&self) -> Result<Vec<u8>> {
        let too_big = || Error::LimitExceeded("variant dictionary field");
        let mut out = self.version.to_le_bytes().to_vec();
        for (key, value) in &self.items {
            let (kind, data): (u8, std::borrow::Cow<'_, [u8]>) = match value {
                VariantValue::U32(v) => (0x04, v.to_le_bytes().to_vec().into()),
                VariantValue::U64(v) => (0x05, v.to_le_bytes().to_vec().into()),
                VariantValue::Bool(v) => (0x08, vec![u8::from(*v)].into()),
                VariantValue::I32(v) => (0x0C, v.to_le_bytes().to_vec().into()),
                VariantValue::I64(v) => (0x0D, v.to_le_bytes().to_vec().into()),
                VariantValue::String(v) => (0x18, v.as_bytes().into()),
                VariantValue::Bytes(v) => (0x42, v.as_slice().into()),
                VariantValue::Unknown { kind, data } => (*kind, data.as_slice().into()),
            };
            if key.len() > MAX_HEADER_FIELD || data.len() > MAX_HEADER_FIELD {
                return Err(too_big());
            }
            out.push(kind);
            out.extend((key.len() as u32).to_le_bytes());
            out.extend(key.as_bytes());
            out.extend((data.len() as u32).to_le_bytes());
            out.extend(data.iter());
        }
        out.push(0);
        Ok(out)
    }

    pub fn get(&self, key: &str) -> Option<&VariantValue> {
        self.items.iter().find(|(k, _)| k == key).map(|(_, v)| v)
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used, clippy::indexing_slicing)]
mod tests {
    use super::*;

    fn rec(kind: u8, key: &str, val: &[u8]) -> Vec<u8> {
        let mut v = vec![kind];
        v.extend((key.len() as u32).to_le_bytes());
        v.extend(key.as_bytes());
        v.extend((val.len() as u32).to_le_bytes());
        v.extend(val);
        v
    }

    fn dict(recs: &[Vec<u8>]) -> Vec<u8> {
        let mut v = vec![0x00, 0x01];
        for r in recs {
            v.extend(r);
        }
        v.push(0);
        v
    }

    #[test]
    fn parses_all_types_in_order() {
        let bytes = dict(&[
            rec(0x04, "a", &7u32.to_le_bytes()),
            rec(0x05, "b", &8u64.to_le_bytes()),
            rec(0x08, "c", &[1]),
            rec(0x0C, "d", &(-3i32).to_le_bytes()),
            rec(0x0D, "e", &(-4i64).to_le_bytes()),
            rec(0x18, "f", "héllo".as_bytes()),
            rec(0x42, "g", &[1, 2, 3]),
            rec(0x99, "h", &[9, 9]),
        ]);
        let d = VariantDictionary::parse(&bytes).unwrap();
        assert_eq!(d.version, 0x0100);
        let keys: Vec<&str> = d.items.iter().map(|(k, _)| k.as_str()).collect();
        assert_eq!(keys, ["a", "b", "c", "d", "e", "f", "g", "h"]);
        assert_eq!(d.get("a"), Some(&VariantValue::U32(7)));
        assert_eq!(d.get("b"), Some(&VariantValue::U64(8)));
        assert_eq!(d.get("c"), Some(&VariantValue::Bool(true)));
        assert_eq!(d.get("d"), Some(&VariantValue::I32(-3)));
        assert_eq!(d.get("e"), Some(&VariantValue::I64(-4)));
        assert_eq!(d.get("f"), Some(&VariantValue::String("héllo".into())));
        assert_eq!(d.get("g"), Some(&VariantValue::Bytes(vec![1, 2, 3])));
        assert_eq!(
            d.get("h"),
            Some(&VariantValue::Unknown {
                kind: 0x99,
                data: vec![9, 9]
            })
        );
        assert_eq!(d.get("zz"), None);
    }

    #[test]
    fn to_bytes_round_trips_including_unknown_kinds() {
        let d = VariantDictionary {
            version: 0x0123,
            items: vec![
                ("a".into(), VariantValue::U32(7)),
                ("b".into(), VariantValue::U64(u64::MAX)),
                ("c".into(), VariantValue::Bool(true)),
                ("d".into(), VariantValue::I32(-3)),
                ("e".into(), VariantValue::I64(-4)),
                ("f".into(), VariantValue::String("h\u{e9}llo".into())),
                ("g".into(), VariantValue::Bytes(vec![1, 2, 3])),
                (
                    "h".into(),
                    VariantValue::Unknown {
                        kind: 0x99,
                        data: vec![9, 9],
                    },
                ),
                ("a".into(), VariantValue::Bool(false)),
            ],
        };
        let bytes = d.to_bytes().unwrap();
        assert_eq!(VariantDictionary::parse(&bytes).unwrap(), d);
        // And the other way: parse then write gives the same bytes.
        let src = dict(&[rec(0x04, "a", &7u32.to_le_bytes()), rec(0x77, "z", &[1])]);
        assert_eq!(VariantDictionary::parse(&src).unwrap().to_bytes().unwrap(), src);
        let empty = VariantDictionary::default();
        assert_eq!(empty.to_bytes().unwrap(), [0, 0, 0]);
    }

    #[test]
    fn empty_dictionary_and_minor_version_bits() {
        let d = VariantDictionary::parse(&[0x23, 0x01, 0]).unwrap();
        assert_eq!(d.version, 0x0123);
        assert!(d.items.is_empty());
    }

    #[test]
    fn rejects_new_major_version() {
        assert!(VariantDictionary::parse(&[0x00, 0x02, 0]).is_err());
    }

    #[test]
    fn every_truncation_is_an_error() {
        let bytes = dict(&[rec(0x04, "abc", &7u32.to_le_bytes()), rec(0x42, "k", &[1, 2])]);
        for n in 0..bytes.len() {
            assert!(VariantDictionary::parse(&bytes[..n]).is_err(), "prefix {n}");
        }
        assert!(VariantDictionary::parse(&bytes).is_ok());
    }

    #[test]
    fn rejects_wrong_fixed_sizes() {
        for (kind, len) in [(0x04, 3), (0x05, 4), (0x08, 2), (0x0C, 8), (0x0D, 4)] {
            let bytes = dict(&[rec(kind, "k", &vec![0; len])]);
            assert!(VariantDictionary::parse(&bytes).is_err(), "kind {kind:#x}");
        }
    }

    #[test]
    fn rejects_bad_utf8_and_oversize() {
        assert!(VariantDictionary::parse(&dict(&[rec(0x18, "k", &[0xFF, 0xFE])])).is_err());
        let mut bytes = vec![0x00, 0x01, 0x42];
        bytes.extend(1u32.to_le_bytes());
        bytes.push(b'k');
        bytes.extend(u32::MAX.to_le_bytes());
        assert_eq!(
            VariantDictionary::parse(&bytes),
            Err(Error::LimitExceeded("variant dictionary field"))
        );
    }
}
