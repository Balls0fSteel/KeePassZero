//! Signatures, version and outer header of KDBX 3.1 and 4.x.

use crate::crypto::cipher::Cipher;
use crate::crypto::inner_stream::InnerStreamKind;
use crate::crypto::kdf::Kdf;
use crate::error::{Error, Result, Unsupported};
use crate::limits::{MAX_HEADER, MAX_HEADER_FIELD};
use crate::secret::SecretBytes;
use crate::variant::VariantDictionary;

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub struct Version {
    pub major: u16,
    pub minor: u16,
}

impl std::fmt::Display for Version {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}.{}", self.major, self.minor)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Compression {
    None,
    Gzip,
}

/// The outer header. Fields that exist only in one major version are `Option`.
#[derive(Debug, Clone)]
pub struct OuterHeader {
    pub version: Version,
    pub cipher: Cipher,
    pub compression: Compression,
    pub master_seed: Vec<u8>,
    pub iv: Vec<u8>,
    /// KDBX 4: from `KdfParameters`. KDBX 3.1: AES-KDF from transform seed and rounds.
    pub kdf: Kdf,
    /// KDBX 4: the `KdfParameters` dictionary as read, so a save keeps items it does not
    /// know (D4). `None` for KDBX 3.1 and for new databases.
    pub kdf_parameters: Option<VariantDictionary>,
    /// KDBX 4 only, kept verbatim.
    pub public_custom_data: Option<VariantDictionary>,
    /// KDBX 3.1 only.
    pub stream_start_bytes: Option<Vec<u8>>,
    /// KDBX 3.1 only: inner stream kind and key (KDBX 4 has them in the inner header).
    pub inner_stream: Option<(InnerStreamKind, SecretBytes)>,
    /// Records with ids we do not know (and the comment record), in file order.
    pub unknown: Vec<(u8, Vec<u8>)>,
    /// Length of the header bytes from the first signature through the end-of-header
    /// record: `bytes[..header_len]` is what the header hash and HMAC cover.
    pub header_len: usize,
}

const SIG1: u32 = 0x9AA2_D903;
const SIG2_KDBX: u32 = 0xB54B_FB67;
const SIG2_KDB: u32 = 0xB54B_FB65;

const ID_END: u8 = 0;
const ID_CIPHER: u8 = 2;
const ID_COMPRESSION: u8 = 3;
const ID_MASTER_SEED: u8 = 4;
const ID_TRANSFORM_SEED: u8 = 5;
const ID_TRANSFORM_ROUNDS: u8 = 6;
const ID_IV: u8 = 7;
const ID_STREAM_KEY: u8 = 8;
const ID_STREAM_START: u8 = 9;
const ID_INNER_STREAM: u8 = 10;
const ID_KDF_PARAMS: u8 = 11;
const ID_PUBLIC_CUSTOM_DATA: u8 = 12;

/// Check the two signatures and read the version. Returns the version and the offset of the
/// first header record (always 12).
pub(crate) fn parse_signature_version(bytes: &[u8]) -> Result<(Version, usize)> {
    let word = |at: usize| -> Option<u32> {
        let b: [u8; 4] = bytes.get(at..at.checked_add(4)?)?.try_into().ok()?;
        Some(u32::from_le_bytes(b))
    };
    let half = |at: usize| -> Option<u16> {
        let b: [u8; 2] = bytes.get(at..at.checked_add(2)?)?.try_into().ok()?;
        Some(u16::from_le_bytes(b))
    };
    // A file too short to hold the signatures cannot be told apart from a foreign file.
    let (sig1, sig2) = match (word(0), word(4)) {
        (Some(a), Some(b)) => (a, b),
        _ => return Err(Error::NotKdbx),
    };
    if sig1 != SIG1 {
        return Err(Error::NotKdbx);
    }
    match sig2 {
        SIG2_KDBX => {}
        SIG2_KDB => return Err(Error::Unsupported(Unsupported::Kdb)),
        _ => return Err(Error::NotKdbx),
    }
    let (Some(minor), Some(major)) = (half(8), half(10)) else {
        return Err(Error::damaged("header: truncated"));
    };
    let supported = match major {
        3 => minor >= 1,
        4 => true,
        _ => false,
    };
    if !supported {
        return Err(Error::Unsupported(Unsupported::Version { major, minor }));
    }
    Ok((Version { major, minor }, 12))
}

/// Raw `(id, data)` records borrowed from the input.
pub(crate) type RawRecords<'a> = Vec<(u8, &'a [u8])>;

/// Split header records from `start` through the end-of-header record. Returns the raw
/// records (without the end record) and the offset just past the end record.
pub(crate) fn parse_records(bytes: &[u8], start: usize, major: u16) -> Result<(RawRecords<'_>, usize)> {
    let len_width = if major >= 4 { 4 } else { 2 };
    let truncated = Error::damaged("header: truncated");
    let mut pos = start;
    let mut out = Vec::new();
    loop {
        if pos > MAX_HEADER {
            return Err(Error::LimitExceeded("header"));
        }
        let id = *bytes.get(pos).ok_or_else(|| truncated.clone())?;
        let len_at = pos + 1;
        let len_bytes = bytes
            .get(len_at..len_at + len_width)
            .ok_or_else(|| truncated.clone())?;
        let len = if len_width == 4 {
            let b: [u8; 4] = len_bytes.try_into().map_err(|_| truncated.clone())?;
            usize::try_from(u32::from_le_bytes(b)).map_err(|_| Error::LimitExceeded("header field"))?
        } else {
            let b: [u8; 2] = len_bytes.try_into().map_err(|_| truncated.clone())?;
            usize::from(u16::from_le_bytes(b))
        };
        if len > MAX_HEADER_FIELD {
            return Err(Error::LimitExceeded("header field"));
        }
        let data_at = len_at + len_width;
        let end = data_at.checked_add(len).ok_or_else(|| truncated.clone())?;
        let data = bytes.get(data_at..end).ok_or_else(|| truncated.clone())?;
        pos = end;
        if id == ID_END {
            return Ok((out, pos));
        }
        out.push((id, data));
    }
}

fn find<'a>(records: &[(u8, &'a [u8])], id: u8) -> Option<&'a [u8]> {
    records.iter().find(|(i, _)| *i == id).map(|(_, d)| *d)
}

fn require<'a>(records: &[(u8, &'a [u8])], id: u8, what: &'static str) -> Result<&'a [u8]> {
    find(records, id).ok_or(Error::damaged(what))
}

fn le_u32(data: &[u8], what: &'static str) -> Result<u32> {
    let b: [u8; 4] = data.try_into().map_err(|_| Error::damaged(what))?;
    Ok(u32::from_le_bytes(b))
}

fn le_u64(data: &[u8], what: &'static str) -> Result<u64> {
    let b: [u8; 8] = data.try_into().map_err(|_| Error::damaged(what))?;
    Ok(u64::from_le_bytes(b))
}

impl OuterHeader {
    /// Header for a new KDBX 4.1 database. Seeds and the IV are left empty: every save
    /// generates fresh ones.
    pub fn new_kdbx41(cipher: Cipher, compression: Compression, kdf: Kdf) -> Self {
        OuterHeader {
            version: Version { major: 4, minor: 1 },
            cipher,
            compression,
            master_seed: Vec::new(),
            iv: Vec::new(),
            kdf,
            kdf_parameters: None,
            public_custom_data: None,
            stream_start_bytes: None,
            inner_stream: None,
            unknown: Vec::new(),
            header_len: 0,
        }
    }

    /// Serialize a KDBX 4.1 outer header: signatures, version 4.1, then cipher,
    /// compression, `master_seed`, `iv`, `kdf_parameters`, public custom data (when set)
    /// and the unknown records in order, except the ids only KDBX 3.x uses (5, 6, 8, 9,
    /// 10), then the end record. Everything but cipher, compression, public custom data
    /// and unknown records comes from the arguments, not from `self`.
    pub(crate) fn to_bytes_kdbx41(
        &self,
        master_seed: &[u8; 32],
        iv: &[u8],
        kdf_parameters: &VariantDictionary,
    ) -> Result<Vec<u8>> {
        fn put(out: &mut Vec<u8>, id: u8, data: &[u8]) -> Result<()> {
            if data.len() > MAX_HEADER_FIELD {
                return Err(Error::LimitExceeded("header field"));
            }
            out.push(id);
            out.extend((data.len() as u32).to_le_bytes());
            out.extend(data);
            Ok(())
        }
        let mut out = Vec::with_capacity(256);
        out.extend(SIG1.to_le_bytes());
        out.extend(SIG2_KDBX.to_le_bytes());
        out.extend(1u16.to_le_bytes());
        out.extend(4u16.to_le_bytes());
        put(&mut out, ID_CIPHER, &self.cipher.uuid())?;
        let compression: u32 = match self.compression {
            Compression::None => 0,
            Compression::Gzip => 1,
        };
        put(&mut out, ID_COMPRESSION, &compression.to_le_bytes())?;
        put(&mut out, ID_MASTER_SEED, master_seed)?;
        put(&mut out, ID_IV, iv)?;
        put(&mut out, ID_KDF_PARAMS, &kdf_parameters.to_bytes()?)?;
        if let Some(d) = &self.public_custom_data {
            put(&mut out, ID_PUBLIC_CUSTOM_DATA, &d.to_bytes()?)?;
        }
        const KDBX3_ONLY: [u8; 5] = [
            ID_TRANSFORM_SEED,
            ID_TRANSFORM_ROUNDS,
            ID_STREAM_KEY,
            ID_STREAM_START,
            ID_INNER_STREAM,
        ];
        const OWN: [u8; 7] = [
            ID_END,
            ID_CIPHER,
            ID_COMPRESSION,
            ID_MASTER_SEED,
            ID_IV,
            ID_KDF_PARAMS,
            ID_PUBLIC_CUSTOM_DATA,
        ];
        for (id, data) in &self.unknown {
            if KDBX3_ONLY.contains(id) || OWN.contains(id) {
                continue;
            }
            put(&mut out, *id, data)?;
        }
        put(&mut out, ID_END, &[0x0D, 0x0A, 0x0D, 0x0A])?;
        if out.len() > crate::limits::MAX_HEADER {
            return Err(Error::LimitExceeded("header"));
        }
        Ok(out)
    }

    /// Parse signatures, version and header records. Gives `NotKdbx` for a foreign file,
    /// `Unsupported::Kdb` for KeePass 1.x, `Unsupported::Version` for KDBX < 3.1 or > 4.x,
    /// `Damaged` for truncation or a missing required record.
    pub fn parse(bytes: &[u8]) -> Result<Self> {
        let (version, start) = parse_signature_version(bytes)?;
        let (records, header_len) = parse_records(bytes, start, version.major)?;

        let cipher_id: [u8; 16] = require(&records, ID_CIPHER, "header: no cipher")?
            .try_into()
            .map_err(|_| Error::damaged("header: cipher id"))?;
        let cipher = Cipher::from_uuid(&cipher_id)?;

        let compression = match le_u32(
            require(&records, ID_COMPRESSION, "header: no compression")?,
            "header: compression",
        )? {
            0 => Compression::None,
            1 => Compression::Gzip,
            other => return Err(Error::Unsupported(Unsupported::Compression(other))),
        };

        let master_seed = require(&records, ID_MASTER_SEED, "header: no master seed")?;
        if master_seed.len() != 32 {
            return Err(Error::damaged("header: master seed size"));
        }
        let iv = require(&records, ID_IV, "header: no iv")?.to_vec();
        if iv.len() != cipher.iv_len() {
            return Err(Error::damaged("header: iv size"));
        }

        let mut public_custom_data = None;
        let mut stream_start_bytes = None;
        let mut inner_stream = None;
        let mut kdf_parameters = None;
        let kdf;
        if version.major >= 4 {
            let dict =
                VariantDictionary::parse(require(&records, ID_KDF_PARAMS, "header: no kdf parameters")?)?;
            kdf = Kdf::from_variant(&dict)?;
            kdf_parameters = Some(dict);
            if let Some(d) = find(&records, ID_PUBLIC_CUSTOM_DATA) {
                public_custom_data = Some(VariantDictionary::parse(d)?);
            }
        } else {
            let seed: [u8; 32] = require(&records, ID_TRANSFORM_SEED, "header: no transform seed")?
                .try_into()
                .map_err(|_| Error::damaged("header: transform seed size"))?;
            let rounds = le_u64(
                require(&records, ID_TRANSFORM_ROUNDS, "header: no transform rounds")?,
                "header: transform rounds",
            )?;
            crate::crypto::kdf::check_aes_rounds(rounds)?;
            kdf = Kdf::Aes { seed, rounds };
            let start = require(&records, ID_STREAM_START, "header: no stream start bytes")?;
            if start.len() != 32 {
                return Err(Error::damaged("header: stream start bytes size"));
            }
            stream_start_bytes = Some(start.to_vec());
            let key = require(&records, ID_STREAM_KEY, "header: no stream key")?;
            let kind = InnerStreamKind::from_id(le_u32(
                require(&records, ID_INNER_STREAM, "header: no inner stream id")?,
                "header: inner stream id",
            )?)?;
            inner_stream = Some((kind, SecretBytes::new(key.to_vec())));
        }

        // Everything else, including the comment (id 1), stays verbatim in file order.
        let known: &[u8] = &[
            ID_CIPHER,
            ID_COMPRESSION,
            ID_MASTER_SEED,
            ID_TRANSFORM_SEED,
            ID_TRANSFORM_ROUNDS,
            ID_IV,
            ID_STREAM_KEY,
            ID_STREAM_START,
            ID_INNER_STREAM,
            ID_KDF_PARAMS,
            ID_PUBLIC_CUSTOM_DATA,
        ];
        let unknown = records
            .iter()
            .filter(|(id, _)| !known.contains(id))
            .map(|(id, d)| (*id, d.to_vec()))
            .collect();

        Ok(OuterHeader {
            version,
            cipher,
            compression,
            master_seed: master_seed.to_vec(),
            iv,
            kdf,
            kdf_parameters,
            public_custom_data,
            stream_start_bytes,
            inner_stream,
            unknown,
            header_len,
        })
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used, clippy::indexing_slicing)]
mod tests {
    use super::*;

    fn prefix(sig2: u32, minor: u16, major: u16) -> Vec<u8> {
        let mut v = SIG1.to_le_bytes().to_vec();
        v.extend(sig2.to_le_bytes());
        v.extend(minor.to_le_bytes());
        v.extend(major.to_le_bytes());
        v
    }

    fn rec4(id: u8, data: &[u8]) -> Vec<u8> {
        let mut v = vec![id];
        v.extend((data.len() as u32).to_le_bytes());
        v.extend(data);
        v
    }

    fn rec3(id: u8, data: &[u8]) -> Vec<u8> {
        let mut v = vec![id];
        v.extend((data.len() as u16).to_le_bytes());
        v.extend(data);
        v
    }

    #[test]
    fn signatures_and_versions() {
        let (v, at) = parse_signature_version(&prefix(SIG2_KDBX, 1, 4)).unwrap();
        assert_eq!((v, at), (Version { major: 4, minor: 1 }, 12));
        assert!(parse_signature_version(&prefix(SIG2_KDBX, 1, 3)).is_ok());
        assert!(parse_signature_version(&prefix(SIG2_KDBX, 0, 4)).is_ok());
        assert!(parse_signature_version(&prefix(SIG2_KDBX, 9, 4)).is_ok());
        for (minor, major) in [(0, 3), (0, 2), (0, 5), (1, 0)] {
            assert_eq!(
                parse_signature_version(&prefix(SIG2_KDBX, minor, major)),
                Err(Error::Unsupported(Unsupported::Version { major, minor }))
            );
        }
        assert_eq!(
            parse_signature_version(&prefix(SIG2_KDB, 1, 3)),
            Err(Error::Unsupported(Unsupported::Kdb))
        );
        assert_eq!(
            parse_signature_version(&prefix(0x1234_5678, 1, 4)),
            Err(Error::NotKdbx)
        );
        assert_eq!(parse_signature_version(b"PK\x03\x04 not it"), Err(Error::NotKdbx));
        assert_eq!(parse_signature_version(&[]), Err(Error::NotKdbx));
        assert_eq!(parse_signature_version(&[3, 0xD9]), Err(Error::NotKdbx));
        // Signatures fine, version cut short.
        let p = prefix(SIG2_KDBX, 1, 4);
        assert!(matches!(
            parse_signature_version(&p[..10]),
            Err(Error::Damaged(_))
        ));
    }

    #[test]
    fn kdbx4_records() {
        let mut v = prefix(SIG2_KDBX, 1, 4);
        v.extend(rec4(1, b"a comment"));
        v.extend(rec4(2, &[7; 16]));
        v.extend(rec4(99, &[1, 2]));
        v.extend(rec4(0, &[0x0D, 0x0A, 0x0D, 0x0A]));
        let n = v.len();
        v.extend(b"trailing hash bytes");
        let (recs, end) = parse_records(&v, 12, 4).unwrap();
        assert_eq!(end, n);
        let ids: Vec<u8> = recs.iter().map(|r| r.0).collect();
        assert_eq!(ids, [1, 2, 99]);
        assert_eq!(recs[0].1, b"a comment");
        // Every prefix that stops before the end record is damaged.
        for cut in 12..n {
            assert!(
                matches!(parse_records(&v[..cut], 12, 4), Err(Error::Damaged(_))),
                "cut {cut}"
            );
        }
    }

    #[test]
    fn kdbx3_records_use_two_byte_lengths() {
        let mut v = prefix(SIG2_KDBX, 1, 3);
        v.extend(rec3(4, &[9; 32]));
        v.extend(rec3(6, &6000u64.to_le_bytes()));
        v.extend(rec3(0, &[0x0D, 0x0A, 0x0D, 0x0A]));
        let (recs, end) = parse_records(&v, 12, 3).unwrap();
        assert_eq!(end, v.len());
        assert_eq!(recs.len(), 2);
        assert_eq!(recs[0], (4, &[9u8; 32][..]));
    }

    #[test]
    fn oversize_field_is_limited_before_reading_it() {
        let mut v = prefix(SIG2_KDBX, 1, 4);
        v.push(2);
        v.extend(u32::MAX.to_le_bytes());
        assert!(matches!(parse_records(&v, 12, 4), Err(Error::LimitExceeded(_))));
        let mut v = prefix(SIG2_KDBX, 1, 4);
        v.push(2);
        v.extend(1000u32.to_le_bytes());
        assert!(matches!(parse_records(&v, 12, 4), Err(Error::Damaged(_))));
    }

    #[test]
    fn helpers_check_sizes() {
        assert_eq!(le_u32(&[1, 0, 0, 0], "x").unwrap(), 1);
        assert!(le_u32(&[1, 0, 0], "x").is_err());
        assert_eq!(le_u64(&6000u64.to_le_bytes(), "x").unwrap(), 6000);
        assert!(le_u64(&[0; 4], "x").is_err());
    }

    #[test]
    fn writes_a_header_the_parser_reads_back() {
        use crate::crypto::kdf::Kdf;
        let kdf = Kdf::Aes {
            seed: [3; 32],
            rounds: 77,
        };
        let mut h = OuterHeader::new_kdbx41(Cipher::TwofishCbc, Compression::None, kdf.clone());
        h.public_custom_data = Some(VariantDictionary {
            version: 0x0100,
            items: vec![("k".into(), crate::variant::VariantValue::U32(1))],
        });
        h.unknown = vec![
            (1, b"comment".to_vec()),
            (5, vec![1; 32]),
            (99, vec![8, 9]),
            (9, vec![2; 32]),
        ];
        let bytes = h
            .to_bytes_kdbx41(&[9; 32], &[4; 16], &kdf.to_variant(None))
            .unwrap();
        let back = OuterHeader::parse(&bytes).unwrap();
        assert_eq!(back.version, Version { major: 4, minor: 1 });
        assert_eq!(back.cipher, Cipher::TwofishCbc);
        assert_eq!(back.compression, Compression::None);
        assert_eq!(back.master_seed, vec![9; 32]);
        assert_eq!(back.iv, vec![4; 16]);
        assert_eq!(back.header_len, bytes.len());
        assert_eq!(back.public_custom_data, h.public_custom_data);
        assert_eq!(back.unknown, vec![(1, b"comment".to_vec()), (99, vec![8, 9])]);
        assert!(matches!(back.kdf, Kdf::Aes { rounds: 77, .. }));
    }
}
