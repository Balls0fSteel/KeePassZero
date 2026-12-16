//! KDBX 4 inner header: inner stream kind and key, then binaries (attachments).

use crate::blocks::SecretSink;
use crate::crypto::inner_stream::InnerStreamKind;
use crate::error::{Error, Result};
use crate::limits::{MAX_HEADER_FIELD, MAX_PAYLOAD};
use crate::secret::SecretBytes;

#[derive(Debug, Clone)]
pub struct Binary {
    /// Flags byte as stored; bit 0 means "protect in memory".
    pub flags: u8,
    pub data: SecretBytes,
}

impl Binary {
    pub fn protected(&self) -> bool {
        self.flags & 1 != 0
    }
}

#[derive(Debug, Clone)]
pub struct InnerHeader {
    pub stream: InnerStreamKind,
    pub stream_key: SecretBytes,
    /// In file order; entries refer to them by index.
    pub binaries: Vec<Binary>,
    /// Records with ids we do not know, in file order. Part of the encrypted payload, so
    /// held as secret bytes.
    pub unknown: Vec<(u8, SecretBytes)>,
}

/// Raw `(id, data)` records borrowed from the input.
pub(crate) type RawRecords<'a> = Vec<(u8, &'a [u8])>;

/// Raw inner-header records and the bytes they occupy (including the end record).
pub(crate) fn parse_records(bytes: &[u8]) -> Result<(RawRecords<'_>, usize)> {
    let mut pos = 0usize;
    let mut out = Vec::new();
    loop {
        let head = bytes
            .get(pos..)
            .and_then(|b| b.get(..5))
            .ok_or(Error::damaged("inner header: truncated"))?;
        let (id, len_bytes) = head
            .split_first()
            .ok_or(Error::damaged("inner header: truncated"))?;
        let len_bytes: [u8; 4] = len_bytes
            .try_into()
            .map_err(|_| Error::damaged("inner header: truncated"))?;
        let len = usize::try_from(u32::from_le_bytes(len_bytes))
            .map_err(|_| Error::LimitExceeded("inner header record"))?;
        // Binaries may be large; every other record is small.
        let max = if *id == 3 { MAX_PAYLOAD } else { MAX_HEADER_FIELD };
        if len > max {
            return Err(Error::LimitExceeded("inner header record"));
        }
        let start = pos + 5;
        let end = start
            .checked_add(len)
            .ok_or(Error::damaged("inner header: truncated"))?;
        let data = bytes
            .get(start..end)
            .ok_or(Error::damaged("inner header: truncated"))?;
        pos = end;
        if *id == 0 {
            return Ok((out, pos));
        }
        if out.len() >= crate::limits::MAX_INNER_RECORDS {
            return Err(Error::LimitExceeded("inner header records"));
        }
        out.push((*id, data));
    }
}

fn put(out: &mut SecretSink, id: u8, parts: &[&[u8]]) -> Result<()> {
    let len: usize = parts.iter().map(|p| p.len()).sum();
    let max = if id == 3 { MAX_PAYLOAD } else { MAX_HEADER_FIELD };
    if len > max {
        return Err(Error::LimitExceeded("inner header record"));
    }
    let len = u32::try_from(len).map_err(|_| Error::LimitExceeded("inner header record"))?;
    out.push(id);
    out.extend_from_slice(&len.to_le_bytes());
    for p in parts {
        out.extend_from_slice(p);
    }
    Ok(())
}

impl InnerHeader {
    /// Append the KDBX 4 inner header to `out`: stream id (always 3, ChaCha20) and
    /// `stream_key`, the binaries in order (flags byte, then data), unknown records back
    /// as read, then the end record. The stored `stream` and `stream_key` of `self` are
    /// not used: a save passes its fresh key.
    pub(crate) fn write_into(&self, out: &mut SecretSink, stream_key: &[u8]) -> Result<()> {
        put(out, 1, &[&InnerStreamKind::ChaCha20.id().to_le_bytes()])?;
        put(out, 2, &[stream_key])?;
        for b in &self.binaries {
            put(out, 3, &[&[b.flags], b.data.as_bytes()])?;
        }
        let records = 3 + self.binaries.len() + self.unknown.len();
        if records > crate::limits::MAX_INNER_RECORDS {
            return Err(Error::LimitExceeded("inner header records"));
        }
        // Ids 0-3 are the end, stream kind, stream key and binaries: never from `unknown`.
        for (id, data) in self.unknown.iter().filter(|(id, _)| *id > 3) {
            put(out, *id, &[data.as_bytes()])?;
        }
        put(out, 0, &[])?;
        if out.overflowed() {
            return Err(Error::LimitExceeded("payload"));
        }
        Ok(())
    }

    /// Serialize with ChaCha20 and `self.stream_key` (see [`InnerHeader::write_into`]).
    pub fn to_bytes(&self) -> Result<zeroize::Zeroizing<Vec<u8>>> {
        let mut out = SecretSink::default();
        self.write_into(&mut out, self.stream_key.as_bytes())?;
        out.finish()
    }

    /// Parse from the start of the decrypted, decompressed payload. Returns the header and
    /// the number of bytes it occupied; the XML follows.
    pub fn parse(bytes: &[u8]) -> Result<(Self, usize)> {
        let (records, used) = parse_records(bytes)?;
        let mut stream = None;
        let mut stream_key = None;
        let mut binaries = Vec::new();
        let mut unknown = Vec::new();
        for (id, data) in records {
            match id {
                1 => {
                    let b: [u8; 4] = data
                        .try_into()
                        .map_err(|_| Error::damaged("inner header: stream id"))?;
                    stream = Some(InnerStreamKind::from_id(u32::from_le_bytes(b))?);
                }
                2 => stream_key = Some(SecretBytes::new(data.to_vec())),
                3 => {
                    let (flags, content) =
                        data.split_first().ok_or(Error::damaged("inner header: binary"))?;
                    binaries.push(Binary {
                        flags: *flags,
                        data: SecretBytes::new(content.to_vec()),
                    });
                }
                other => unknown.push((other, SecretBytes::new(data.to_vec()))),
            }
        }
        let header = InnerHeader {
            stream: stream.ok_or(Error::damaged("inner header: no stream id"))?,
            stream_key: stream_key.ok_or(Error::damaged("inner header: no stream key"))?,
            binaries,
            unknown,
        };
        Ok((header, used))
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used, clippy::indexing_slicing)]
mod tests {
    use super::*;

    fn rec(id: u8, data: &[u8]) -> Vec<u8> {
        let mut v = vec![id];
        v.extend((data.len() as u32).to_le_bytes());
        v.extend(data);
        v
    }

    fn sample() -> Vec<u8> {
        let mut v = rec(1, &3u32.to_le_bytes());
        v.extend(rec(2, &[7; 64]));
        v.extend(rec(3, &[1, 10, 11]));
        v.extend(rec(9, &[5]));
        v.extend(rec(3, &[0]));
        v.extend(rec(0, &[]));
        v
    }

    #[test]
    fn records_split_in_order() {
        let mut bytes = sample();
        let n = bytes.len();
        bytes.extend(b"<KeePassFile/>");
        let (recs, used) = parse_records(&bytes).unwrap();
        assert_eq!(used, n);
        let ids: Vec<u8> = recs.iter().map(|r| r.0).collect();
        assert_eq!(ids, [1, 2, 3, 9, 3]);
        assert_eq!(recs[2].1, &[1, 10, 11]);
    }

    #[test]
    fn every_truncation_is_an_error() {
        let bytes = sample();
        for n in 0..bytes.len() {
            assert!(parse_records(&bytes[..n]).is_err(), "prefix {n}");
        }
    }

    #[test]
    fn oversize_record_is_a_limit_error() {
        let mut bytes = vec![2];
        bytes.extend(u32::MAX.to_le_bytes());
        assert!(matches!(parse_records(&bytes), Err(Error::LimitExceeded(_))));
        let mut bytes = vec![2];
        bytes.extend(((MAX_HEADER_FIELD + 1) as u32).to_le_bytes());
        assert!(matches!(parse_records(&bytes), Err(Error::LimitExceeded(_))));
    }

    #[test]
    fn length_beyond_data_is_damaged() {
        let mut bytes = vec![2];
        bytes.extend(100u32.to_le_bytes());
        bytes.extend([0; 10]);
        assert!(matches!(parse_records(&bytes), Err(Error::Damaged(_))));
    }

    #[test]
    fn record_count_is_limited() {
        // Millions of tiny unknown records would cost far more memory than their bytes.
        let mut bytes = Vec::new();
        for _ in 0..=crate::limits::MAX_INNER_RECORDS {
            bytes.extend_from_slice(&[9, 0, 0, 0, 0]);
        }
        bytes.extend_from_slice(&[0, 0, 0, 0, 0]);
        assert_eq!(
            parse_records(&bytes).unwrap_err(),
            Error::LimitExceeded("inner header records")
        );
    }

    #[test]
    fn unknown_records_are_secret_in_debug() {
        let mut bytes = vec![1, 4, 0, 0, 0, 3, 0, 0, 0, 2, 1, 0, 0, 0, 7];
        bytes.extend_from_slice(&[9, 3, 0, 0, 0, 0xAB, 0xCD, 0xEF]);
        bytes.extend_from_slice(&[0, 0, 0, 0, 0]);
        let (h, _) = InnerHeader::parse(&bytes).unwrap();
        assert_eq!(h.unknown.len(), 1);
        assert_eq!(h.unknown[0].1.as_bytes(), [0xAB, 0xCD, 0xEF]);
        let s = format!("{h:?}");
        assert!(
            !s.contains("171") && !s.contains("ab"),
            "unknown record bytes in Debug"
        );
    }

    #[test]
    fn to_bytes_round_trips() {
        let h = InnerHeader {
            stream: InnerStreamKind::ChaCha20,
            stream_key: SecretBytes::new(vec![7; 64]),
            binaries: vec![
                Binary {
                    flags: 1,
                    data: SecretBytes::new(vec![10, 11]),
                },
                Binary {
                    flags: 0,
                    data: SecretBytes::new(vec![]),
                },
            ],
            unknown: vec![(9, SecretBytes::new(vec![5])), (200, SecretBytes::new(vec![]))],
        };
        let bytes = h.to_bytes().unwrap();
        let (back, used) = InnerHeader::parse(&bytes).unwrap();
        assert_eq!(used, bytes.len());
        assert_eq!(back.stream, InnerStreamKind::ChaCha20);
        assert!(back.stream_key == h.stream_key);
        assert_eq!(back.binaries.len(), 2);
        assert_eq!(back.binaries[0].flags, 1);
        assert_eq!(back.binaries[0].data.as_bytes(), [10, 11]);
        assert_eq!(back.binaries[1].flags, 0);
        assert!(back.binaries[1].data.is_empty());
        assert_eq!(back.unknown.len(), 2);
        assert_eq!(back.unknown[0].0, 9);
        assert_eq!(back.unknown[1].0, 200);
        // Byte for byte the same layout as the reader's sample.
        let again = back.to_bytes().unwrap();
        assert!(again == bytes);
    }
}
