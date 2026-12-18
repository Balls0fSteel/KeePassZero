//! Composite key: password, key file and further providers, each reduced to 32 bytes and
//! hashed together in that fixed order.

use crate::error::{Error, Result};
use crate::limits::MAX_KEY_FILE;
use crate::secret::Key32;
use base64::Engine as _;
use quick_xml::events::Event;
use quick_xml::reader::Reader;
use sha2::{Digest, Sha256};
use zeroize::{Zeroize, Zeroizing};

/// Hook for further key sources (M7: hardware-key challenge-response). The provider turns
/// a challenge (for KDBX 4 the KDF seed; to be verified black-box before M7) into one
/// 32-byte part, which [`CompositeKey::with_provider`] appends after the other parts.
pub trait KeyPartProvider {
    fn part(&self, challenge: &[u8]) -> Result<Key32>;
}

/// The credentials that open a database. Holds only hashed parts, never the password text.
#[derive(Default, Clone)]
pub struct CompositeKey {
    password: Option<Key32>,
    key_file: Option<Key32>,
    /// Reserved when first used, so pushes do not move key parts and leave copies.
    extra: Vec<Key32>,
    /// The result of [`CompositeKey::compose`] from an earlier key (see
    /// [`CompositeKey::from_composed`]); when set, the parts above are not used.
    composed: Option<Key32>,
}

impl CompositeKey {
    pub fn new() -> Self {
        Self::default()
    }

    /// A key whose [`CompositeKey::compose`] gives `composed`: the value an earlier key
    /// composed to (quick unlock keeps that, never the password). Such a key is complete:
    /// parts added to it later are ignored. It counts as not empty.
    pub fn from_composed(composed: Key32) -> Self {
        CompositeKey {
            composed: Some(composed),
            ..Self::default()
        }
    }

    /// Password as entered: UTF-8 bytes, no normalization.
    pub fn with_password(mut self, password: &[u8]) -> Self {
        self.password = Some(password_part(password));
        self
    }

    /// Key file contents in any form other apps accept (see [`key_file_part`]).
    pub fn with_key_file(mut self, bytes: &[u8]) -> Result<Self> {
        self.key_file = Some(key_file_part(bytes)?);
        Ok(self)
    }

    /// A further 32-byte part (e.g. a hardware-key response, M7), appended after the others.
    pub fn with_part(mut self, part: Key32) -> Self {
        if self.extra.capacity() == self.extra.len() {
            // Grow into a fresh buffer and wipe the old one (a plain push would free it
            // with the parts still in it).
            let mut grown = Vec::with_capacity((self.extra.len() * 2).max(4));
            grown.extend(self.extra.iter().cloned());
            self.extra = grown;
        }
        self.extra.push(part);
        self
    }

    /// Ask a provider for its part and append it (see [`KeyPartProvider`]).
    pub fn with_provider(self, provider: &dyn KeyPartProvider, challenge: &[u8]) -> Result<Self> {
        Ok(self.with_part(provider.part(challenge)?))
    }

    pub fn is_empty(&self) -> bool {
        self.password.is_none() && self.key_file.is_none() && self.extra.is_empty() && self.composed.is_none()
    }

    /// SHA-256 over the parts in order: password, key file, extra (or the value given to
    /// [`CompositeKey::from_composed`]).
    pub fn compose(&self) -> Key32 {
        if let Some(c) = &self.composed {
            return c.clone();
        }
        let mut h = Sha256::new();
        if let Some(p) = &self.password {
            h.update(p.as_slice());
        }
        if let Some(k) = &self.key_file {
            h.update(k.as_slice());
        }
        for e in &self.extra {
            h.update(e.as_slice());
        }
        Zeroizing::new(h.finalize().into())
    }
}

impl std::fmt::Debug for CompositeKey {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let mut d = f.debug_struct("CompositeKey");
        d.field("password", &self.password.is_some())
            .field("key_file", &self.key_file.is_some())
            .field("extra", &self.extra.len());
        if self.composed.is_some() {
            d.field("composed", &true);
        }
        d.finish()
    }
}

/// SHA-256 of the password bytes.
pub fn password_part(password: &[u8]) -> Key32 {
    Zeroizing::new(Sha256::digest(password).into())
}

/// Largest key file parsed as XML (see [`key_file_part`]).
pub const MAX_XML_KEY_FILE: usize = 16 << 20;

/// Key-file forms: XML version 1.0 (base64 key), XML version 2.0 (hex key with check hash),
/// exactly 32 raw bytes, exactly 64 hex characters, anything else hashed with SHA-256.
/// An XML 2.0 file whose hash does not match gives `InvalidKeyFile`.
///
/// Budgets: a file over [`crate::limits::MAX_KEY_FILE`] is `LimitExceeded`; one over
/// [`MAX_XML_KEY_FILE`], or one that does not start with `<` (after a byte order mark and
/// white space), is never parsed as XML, so no buffer sized by the file is allocated for
/// it. Real XML key files are a few hundred bytes.
pub fn key_file_part(bytes: &[u8]) -> Result<Key32> {
    if bytes.is_empty() {
        return Err(Error::InvalidKeyFile);
    }
    if bytes.len() > MAX_KEY_FILE {
        return Err(Error::LimitExceeded("key file"));
    }
    if let Some(parsed) = parse_xml_key_file(bytes)? {
        return Ok(parsed);
    }
    if let Ok(raw) = <[u8; 32]>::try_from(bytes) {
        return Ok(Zeroizing::new(raw));
    }
    if bytes.len() == 64
        && let Some(decoded) = hex_decode(bytes)
        && let Ok(k) = <[u8; 32]>::try_from(decoded.as_slice())
    {
        return Ok(Zeroizing::new(k));
    }
    Ok(Zeroizing::new(Sha256::digest(bytes).into()))
}

fn hex_decode(s: &[u8]) -> Option<Zeroizing<Vec<u8>>> {
    fn nib(c: u8) -> Option<u8> {
        match c {
            b'0'..=b'9' => Some(c - b'0'),
            b'a'..=b'f' => Some(c - b'a' + 10),
            b'A'..=b'F' => Some(c - b'A' + 10),
            _ => None,
        }
    }
    if !s.len().is_multiple_of(2) {
        return None;
    }
    let mut out = Zeroizing::new(Vec::with_capacity(s.len() / 2));
    for &[h, l] in s.as_chunks::<2>().0 {
        let hi = nib(h)?;
        let lo = nib(l)?;
        out.push(hi << 4 | lo);
    }
    Some(out)
}

/// `Ok(None)`: not an XML key file (fall through to the other forms).
/// `Err`: a recognised key file that is invalid (bad version, data or check hash).
fn parse_xml_key_file(bytes: &[u8]) -> Result<Option<Key32>> {
    let bytes = bytes.strip_prefix(&[0xEF, 0xBB, 0xBF][..]).unwrap_or(bytes);
    if bytes.len() > MAX_XML_KEY_FILE || bytes.iter().find(|b| !b.is_ascii_whitespace()) != Some(&b'<') {
        return Ok(None);
    }
    let mut reader = Reader::from_reader(bytes);
    let mut path: Vec<Vec<u8>> = Vec::new();
    let mut version: Option<String> = None;
    let mut data: Option<Zeroizing<String>> = None;
    let mut hash_attr: Option<String> = None;
    let mut seen_root = false;
    // Holds raw key-file bytes (the key data among them): wiped on drop, and reserved to
    // the file's size so it never grows (a grown buffer would be freed unwiped).
    let mut buf = Zeroizing::new(Vec::with_capacity(bytes.len()));
    loop {
        buf.clear();
        let ev = match reader.read_event_into(&mut buf) {
            Ok(ev) => ev,
            // Not well-formed XML: treat as an ordinary binary key file.
            Err(_) => return Ok(None),
        };
        match ev {
            Event::Start(e) => {
                // A key file is three levels deep; anything much deeper is not one.
                if path.len() >= 16 {
                    return Ok(None);
                }
                let name = e.name().as_ref().as_bytes().to_vec();
                if path.is_empty() {
                    if seen_root || name != b"KeyFile" {
                        return Ok(None);
                    }
                    seen_root = true;
                }
                if path.len() == 2
                    && name == b"Data"
                    && path.first().map(Vec::as_slice) == Some(b"KeyFile")
                    && path.get(1).map(Vec::as_slice) == Some(b"Key")
                {
                    for a in e.attributes().flatten() {
                        if a.key.as_ref() == "Hash" {
                            hash_attr = Some(a.value.as_ref().to_owned());
                        }
                    }
                }
                path.push(name);
            }
            Event::End(_) => {
                path.pop();
            }
            Event::Text(t) => {
                let text: &str = &t;
                let at = |names: [&[u8]; 3]| {
                    path.len() == 3 && path.iter().zip(names).all(|(p, n)| p.as_slice() == n)
                };
                if at([b"KeyFile", b"Meta", b"Version"]) {
                    version = Some(text.trim().to_owned());
                } else if at([b"KeyFile", b"Key", b"Data"]) {
                    let d = data.get_or_insert_with(|| Zeroizing::new(String::with_capacity(bytes.len())));
                    d.push_str(text);
                }
            }
            Event::CData(t) => {
                let in_data = path.len() == 3
                    && path
                        .iter()
                        .zip([&b"KeyFile"[..], b"Key", b"Data"])
                        .all(|(p, n)| p.as_slice() == n);
                if in_data {
                    let text = t.into_inner();
                    let d = data.get_or_insert_with(|| Zeroizing::new(String::with_capacity(bytes.len())));
                    d.push_str(&text);
                }
            }
            // An entity reference inside the key data: hex and base64 need none, and
            // dropping it would give a different key without an error.
            Event::GeneralRef(_) if path.len() == 3 => return Err(Error::InvalidKeyFile),
            Event::Eof => break,
            _ => {}
        }
    }
    if !seen_root {
        return Ok(None);
    }
    let (Some(version), Some(data)) = (version, data) else {
        return Ok(None);
    };
    let compact: Zeroizing<Vec<u8>> =
        Zeroizing::new(data.bytes().filter(|b| !b.is_ascii_whitespace()).collect());
    let major = version.split('.').next().unwrap_or("");
    match major {
        "1" => {
            let mut dec = base64::engine::general_purpose::STANDARD
                .decode(compact.as_slice())
                .map_err(|_| Error::InvalidKeyFile)?;
            let key = match <[u8; 32]>::try_from(dec.as_slice()) {
                Ok(k) => k,
                Err(_) if dec.is_empty() => {
                    dec.zeroize();
                    return Err(Error::InvalidKeyFile);
                }
                Err(_) => Sha256::digest(&dec).into(),
            };
            dec.zeroize();
            Ok(Some(Zeroizing::new(key)))
        }
        "2" => {
            let dec = hex_decode(&compact).ok_or(Error::InvalidKeyFile)?;
            let key = <[u8; 32]>::try_from(dec.as_slice()).map_err(|_| Error::InvalidKeyFile)?;
            let key = Zeroizing::new(key);
            let want = hash_attr.ok_or(Error::InvalidKeyFile)?;
            let want = hex_decode(want.trim().as_bytes()).ok_or(Error::InvalidKeyFile)?;
            let got = Sha256::digest(key.as_slice());
            if want.as_slice() != got.get(..4).unwrap_or(&[]) {
                return Err(Error::InvalidKeyFile);
            }
            Ok(Some(key))
        }
        _ => Err(Error::InvalidKeyFile),
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used, clippy::indexing_slicing)]
mod tests {
    use super::*;

    fn unhex(s: &str) -> Vec<u8> {
        (0..s.len() / 2)
            .map(|i| u8::from_str_radix(&s[2 * i..2 * i + 2], 16).unwrap())
            .collect()
    }

    const KEY: &str = "fbb394762f593689e69e58e0dd6a926e79107d6a74da3437fef2d01712cd107b";

    fn xml1(data: &str) -> String {
        format!(
            "<?xml version=\"1.0\" encoding=\"utf-8\"?>\n<KeyFile>\n\t<Meta>\n\t\t<Version>1.00</Version>\n\t</Meta>\n\t<Key>\n\t\t<Data>{data}</Data>\n\t</Key>\n</KeyFile>\n"
        )
    }

    fn xml2(data: &str, hash: &str) -> String {
        format!(
            "<?xml version=\"1.0\" encoding=\"utf-8\"?>\n<KeyFile>\n\t<Meta>\n\t\t<Version>2.0</Version>\n\t</Meta>\n\t<Key>\n\t\t<Data Hash=\"{hash}\">\n\t\t\t{data}\n\t\t</Data>\n\t</Key>\n</KeyFile>\n"
        )
    }

    #[test]
    fn password_and_composition_match_independent_values() {
        assert_eq!(
            password_part(b"password").to_vec(),
            unhex("5e884898da28047151d0e56f8dc6292773603d0d6aabbdd62a11ef721d1542d8")
        );
        let k = CompositeKey::new().with_password(b"password");
        assert_eq!(
            k.compose().to_vec(),
            unhex("73641c99f7719f57d8f4beb11a303afcd190243a51ced8782ca6d3dbe014d146")
        );
        let k = k.with_key_file(&unhex(KEY)).unwrap();
        assert_eq!(
            k.compose().to_vec(),
            unhex("4a9a7317c2d20c9ea5285e2439a8fe49c24d87517cc824f05cab001f1f59cbe4")
        );
        let k = k.with_part(Zeroizing::new([7u8; 32]));
        assert_eq!(
            k.compose().to_vec(),
            unhex("b6b393ed5c2dcb0af0b03f6067aeb9183bbd32fb1a3fa1f377aff1cd464506a2")
        );
        assert!(!k.is_empty());
        assert!(CompositeKey::new().is_empty());
    }

    #[test]
    fn xml_v1_base64() {
        let b64 = "+7OUdi9ZNonmnljg3WqSbnkQfWp02jQ3/vLQFxLNEHs=";
        assert_eq!(key_file_part(xml1(b64).as_bytes()).unwrap().to_vec(), unhex(KEY));
        // Whitespace around and inside the data is ignored.
        let spaced = format!("\n  {}\n  {}\n", &b64[..20], &b64[20..]);
        assert_eq!(
            key_file_part(xml1(&spaced).as_bytes()).unwrap().to_vec(),
            unhex(KEY)
        );
        // Not 32 bytes after decoding: SHA-256 of the decoded bytes.
        let short = xml1("c2hvcnQga2V5");
        assert_eq!(
            key_file_part(short.as_bytes()).unwrap().to_vec(),
            unhex("5b201555fcc6ce5c9c9d1fcb98b6caf910ffa50c8dc23cce633ab6a1d76f9e98")
        );
        assert_eq!(key_file_part(xml1("!!!").as_bytes()), Err(Error::InvalidKeyFile));
    }

    #[test]
    fn xml_key_data_in_cdata_or_with_references() {
        let b64 = "+7OUdi9ZNonmnljg3WqSbnkQfWp02jQ3/vLQFxLNEHs=";
        let cdata = xml1(&format!("<![CDATA[{b64}]]>"));
        assert_eq!(key_file_part(cdata.as_bytes()).unwrap().to_vec(), unhex(KEY));
        // An entity reference in the data is refused, not dropped (a different key).
        let with_ref = xml1(&format!("&#43;{}", &b64[1..]));
        assert_eq!(key_file_part(with_ref.as_bytes()), Err(Error::InvalidKeyFile));
    }

    #[test]
    fn many_parts_compose_in_order() {
        let mut k = CompositeKey::new().with_password(b"p");
        for i in 0..9u8 {
            k = k.with_part(Zeroizing::new([i; 32]));
        }
        let mut h = Sha256::new();
        h.update(password_part(b"p").as_slice());
        for i in 0..9u8 {
            h.update([i; 32]);
        }
        assert_eq!(k.compose().to_vec(), h.finalize().to_vec());
    }

    #[test]
    fn xml_v2_hex_with_hash() {
        let hex = KEY.to_uppercase();
        let spaced = format!(
            "{} {}\n {} {}",
            &hex[..16],
            &hex[16..32],
            &hex[32..48],
            &hex[48..]
        );
        let f = xml2(&spaced, "5FC11E22");
        assert_eq!(key_file_part(f.as_bytes()).unwrap().to_vec(), unhex(KEY));
        // Lower-case hash and a UTF-8 BOM are fine too.
        let mut bom = vec![0xEF, 0xBB, 0xBF];
        bom.extend_from_slice(xml2(KEY, "5fc11e22").as_bytes());
        assert_eq!(key_file_part(&bom).unwrap().to_vec(), unhex(KEY));
    }

    #[test]
    fn xml_v2_hash_mismatch_and_malformed() {
        assert_eq!(
            key_file_part(xml2(KEY, "00000000").as_bytes()),
            Err(Error::InvalidKeyFile)
        );
        assert_eq!(
            key_file_part(xml2(&KEY[..62], "5FC11E22").as_bytes()),
            Err(Error::InvalidKeyFile)
        );
        assert_eq!(
            key_file_part(xml2("zz", "5FC11E22").as_bytes()),
            Err(Error::InvalidKeyFile)
        );
        let no_hash = xml1(KEY).replace("1.00", "2.0");
        assert_eq!(key_file_part(no_hash.as_bytes()), Err(Error::InvalidKeyFile));
        let v3 = xml1(KEY).replace("1.00", "3.0");
        assert_eq!(key_file_part(v3.as_bytes()), Err(Error::InvalidKeyFile));
    }

    #[test]
    fn raw_hex_and_other_forms() {
        let raw = unhex(KEY);
        assert_eq!(key_file_part(&raw).unwrap().to_vec(), raw);
        assert_eq!(key_file_part(KEY.as_bytes()).unwrap().to_vec(), raw);
        assert_eq!(
            key_file_part(KEY.to_uppercase().as_bytes()).unwrap().to_vec(),
            raw
        );
        // 64 bytes that are not all hex are hashed, as is 63 hex chars.
        let mut not_hex = KEY.to_owned();
        not_hex.replace_range(0..1, "g");
        assert_eq!(
            key_file_part(not_hex.as_bytes()).unwrap().to_vec(),
            Sha256::digest(not_hex.as_bytes()).to_vec()
        );
        assert_eq!(
            key_file_part(b"just some other file content").unwrap().to_vec(),
            unhex("3374590370ebf97254c920cc33b28205996ffbd9b5755a768dd017be07b9b997")
        );
        // Looks like XML but is not a key file: hashed whole.
        let odd = b"<html><body>hi</body></html>";
        assert_eq!(key_file_part(odd).unwrap().to_vec(), Sha256::digest(odd).to_vec());
        let broken = b"<KeyFile><Meta>";
        assert_eq!(
            key_file_part(broken).unwrap().to_vec(),
            Sha256::digest(broken).to_vec()
        );
    }

    #[test]
    fn empty_key_file_is_invalid() {
        assert_eq!(key_file_part(b""), Err(Error::InvalidKeyFile));
        assert!(CompositeKey::new().with_key_file(b"").is_err());
    }

    #[test]
    fn provider_part_goes_last_and_debug_has_no_bytes() {
        struct P;
        impl KeyPartProvider for P {
            fn part(&self, challenge: &[u8]) -> Result<Key32> {
                Ok(Zeroizing::new(Sha256::digest(challenge).into()))
            }
        }
        let k = CompositeKey::new()
            .with_password(b"password")
            .with_provider(&P, b"seed")
            .unwrap();
        let mut h = Sha256::new();
        h.update(password_part(b"password").as_slice());
        h.update(Sha256::digest(b"seed"));
        assert_eq!(k.compose().to_vec(), h.finalize().to_vec());
        let dbg = format!("{k:?}");
        assert_eq!(dbg, "CompositeKey { password: true, key_file: false, extra: 1 }");
    }

    #[test]
    fn from_composed_gives_the_same_key_and_hides_it() {
        let k = CompositeKey::new().with_password(b"password");
        let c = CompositeKey::from_composed(k.compose());
        assert_eq!(c.compose().to_vec(), k.compose().to_vec());
        assert!(!c.is_empty());
        let dbg = format!("{c:?}");
        assert_eq!(
            dbg,
            "CompositeKey { password: false, key_file: false, extra: 0, composed: true }"
        );
    }

    #[test]
    fn key_file_budgets() {
        // Over the cap: refused. Exactly at it: hashed whole (zeroed memory, cheap to make).
        let big = vec![0u8; MAX_KEY_FILE + 1];
        assert_eq!(key_file_part(&big), Err(Error::LimitExceeded("key file")));
        // Over the XML parse cap but under the file cap: never parsed as XML, hashed whole.
        let mut f = b"<KeyFile>".to_vec();
        f.resize(MAX_XML_KEY_FILE + 1, b' ');
        assert_eq!(
            key_file_part(&f).unwrap().as_slice(),
            Sha256::digest(&f).as_slice()
        );
        // Does not start with `<`: no XML parse at all.
        let mut g = b"plain".to_vec();
        g.resize(1 << 20, b'x');
        assert_eq!(
            key_file_part(&g).unwrap().as_slice(),
            Sha256::digest(&g).as_slice()
        );
    }

    #[test]
    fn deeply_nested_xml_is_an_ordinary_key_file() {
        // Not a key file of the XML form: hashed as a whole, and quickly.
        let mut f = b"<KeyFile>".to_vec();
        for _ in 0..200_000 {
            f.extend_from_slice(b"<a>x");
        }
        let start = std::time::Instant::now();
        let k = key_file_part(&f).unwrap();
        assert_eq!(k.as_slice(), Sha256::digest(&f).as_slice());
        assert!(start.elapsed().as_secs() < 5);
    }
}
