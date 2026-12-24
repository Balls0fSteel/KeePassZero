//! One member of a ZIP archive, as far as a `.1pux` file needs it: stored or deflated, no
//! encryption, no ZIP64. Offsets and sizes come from the file, so every read is checked.

use std::io::Read;

use flate2::read::DeflateDecoder;
use zeroize::Zeroizing;

use super::ImportError;

/// The most a member may unpack to.
const MAX_UNPACKED: usize = 256 << 20;

fn u16_at(b: &[u8], at: usize) -> Option<usize> {
    let s = b.get(at..at.checked_add(2)?)?;
    Some(usize::from(u16::from_le_bytes(s.try_into().ok()?)))
}

fn u32_at(b: &[u8], at: usize) -> Option<usize> {
    let s = b.get(at..at.checked_add(4)?)?;
    usize::try_from(u32::from_le_bytes(s.try_into().ok()?)).ok()
}

/// The unpacked bytes of the member called `name`. `NotRecognized` when there is none.
pub(super) fn member(zip: &[u8], name: &str) -> Result<Zeroizing<Vec<u8>>, ImportError> {
    let (method, packed, size) = find(zip, name)
        .ok_or(ImportError::Damaged)?
        .ok_or(ImportError::NotRecognized)?;
    if size > MAX_UNPACKED {
        return Err(ImportError::TooLarge);
    }
    let out = match method {
        0 => Zeroizing::new(packed.to_vec()),
        8 => {
            let mut out = Zeroizing::new(Vec::with_capacity(size.saturating_add(1)));
            let limit = size as u64 + 1;
            DeflateDecoder::new(packed)
                .take(limit)
                .read_to_end(&mut out)
                .map_err(|_| ImportError::Damaged)?;
            out
        }
        _ => return Err(ImportError::Damaged),
    };
    if out.len() == size {
        Ok(out)
    } else {
        Err(ImportError::Damaged)
    }
}

/// Compression method, packed bytes and unpacked size. The outer `None`: a broken archive.
#[allow(clippy::type_complexity)]
fn find<'a>(zip: &'a [u8], name: &str) -> Option<Option<(usize, &'a [u8], usize)>> {
    // The end record is the last thing in the file, before a comment of at most 64 KiB.
    let from = zip.len().saturating_sub(22 + 0xFFFF);
    let end = (from..=zip.len().checked_sub(22)?)
        .rev()
        .find(|&i| zip.get(i..i + 4) == Some(b"PK\x05\x06"))?;
    let count = u16_at(zip, end + 10)?;
    let mut at = u32_at(zip, end + 16)?;
    for _ in 0..count {
        if zip.get(at..at.checked_add(4)?)? != b"PK\x01\x02" {
            return None;
        }
        let name_len = u16_at(zip, at + 28)?;
        let found = zip.get(at + 46..(at + 46).checked_add(name_len)?)?;
        if found == name.as_bytes() {
            let packed = u32_at(zip, at + 20)?;
            let size = u32_at(zip, at + 24)?;
            let local = u32_at(zip, at + 42)?;
            if zip.get(local..local.checked_add(4)?)? != b"PK\x03\x04" {
                return None;
            }
            let start = local + 30 + u16_at(zip, local + 26)? + u16_at(zip, local + 28)?;
            let data = zip.get(start..start.checked_add(packed)?)?;
            return Some(Some((u16_at(zip, at + 10)?, data, size)));
        }
        at += 46 + name_len + u16_at(zip, at + 30)? + u16_at(zip, at + 32)?;
    }
    Some(None)
}
