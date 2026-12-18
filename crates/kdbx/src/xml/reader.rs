//! Event-driven tree builder on top of `quick-xml`.
//!
//! Choices (also listed in the report of the change that added this file):
//! - Leaf text is kept exactly (only the XML end-of-line normalization of the spec applies:
//!   a literal `\r\n` or `\r` reads as `\n`; `&#13;` stays `\r`).
//! - An element with child elements gets `Value::None`. Whitespace-only text around the
//!   children is dropped. Non-whitespace text mixed with children is not expected in KDBX;
//!   it is kept as the element's `Value::Text` instead of failing: each segment trimmed of
//!   XML whitespace, the segments joined with `\n` in order. The writer puts that text
//!   right after the start tag, so it reads back the same.
//! - Character references to characters that XML 1.0 forbids (`&#x1;`) are decoded to the
//!   character as it is. References to code points that are not Unicode scalar values
//!   (surrogates, beyond U+10FFFF) become U+FFFD. Raw control characters in the input are
//!   passed through by the tokenizer.
//! - `Protected` is recognised case-insensitively (`True`, `true`, `TRUE`).
//! - Duplicate attributes are kept as written.

use crate::budget::MemoryBudget;
use crate::error::{Error, Result};
use crate::limits::{MAX_XML_DEPTH, MAX_XML_ELEMENTS};
use crate::secret::{Sealed, SessionKey, Text};
use crate::xml::{Document, Element, Value};
use base64::Engine as _;
use base64::alphabet;
use base64::engine::{DecodePaddingMode, GeneralPurpose, GeneralPurposeConfig};
use quick_xml::events::{BytesStart, Event};
use quick_xml::reader::Reader;
use std::borrow::Cow;
use zeroize::Zeroizing;

const BASE64: GeneralPurpose = GeneralPurpose::new(
    &alphabet::STANDARD,
    GeneralPurposeConfig::new().with_decode_padding_mode(DecodePaddingMode::Indifferent),
);

use super::{ROOT, valid_name};

fn xml_err() -> Error {
    Error::damaged("xml")
}

fn is_xml_ws(c: char) -> bool {
    matches!(c, ' ' | '\t' | '\n' | '\r')
}

fn only_ws(s: &str) -> bool {
    s.chars().all(is_xml_ws)
}

/// Add one segment of text that stands beside child elements to `mixed`: trimmed of XML
/// whitespace, after a `\n` when `mixed` already holds text. Whitespace-only segments add
/// nothing.
fn push_segment(mixed: &mut Zeroizing<String>, segment: &str) {
    let t = segment.trim_matches(is_xml_ws);
    if t.is_empty() {
        return;
    }
    if !mixed.is_empty() {
        push_wiped(mixed, "\n");
    }
    push_wiped(mixed, t);
}

/// Append `s` to `buf`. When `buf` must grow, the text so far moves into a new, larger
/// buffer and the old one is wiped as it drops; `String::push_str` would free it unwiped.
fn push_wiped(buf: &mut Zeroizing<String>, s: &str) {
    let need = buf.len().saturating_add(s.len());
    if need > buf.capacity() {
        let cap = need.max(buf.capacity().saturating_mul(2)).max(64);
        let mut bigger = Zeroizing::new(String::with_capacity(cap));
        bigger.push_str(buf);
        *buf = bigger; // the old buffer is wiped as it drops
    }
    buf.push_str(s);
}

/// Add the text of a text or CDATA event. `xml10_content()` returns a new string when it
/// normalises line ends; that copy is wiped after use.
fn add_content(stack: &mut [Frame], s: Cow<'_, str>) -> Result<()> {
    match s {
        Cow::Borrowed(b) => add_text(stack, b),
        Cow::Owned(o) => {
            let o = Zeroizing::new(o);
            add_text(stack, &o)
        }
    }
}

struct Frame {
    el: Element,
    /// Text since the last child (or the start). Wiped: with inner stream "none" a protected
    /// value's base64 is its plaintext.
    text: Zeroizing<String>,
    /// Non-whitespace text segments seen between children.
    mixed: Zeroizing<String>,
}

/// Parse `xml`; `decrypt` unmasks one protected value in place and is called in document
/// order; protected values are sealed under `key`.
pub(super) fn parse_with(
    xml: &[u8],
    decrypt: &mut dyn FnMut(&mut [u8]),
    key: &SessionKey,
    budget: &mut MemoryBudget,
) -> Result<Document> {
    parse_limited(xml, decrypt, MAX_XML_ELEMENTS, key, budget)
}

fn parse_limited(
    xml: &[u8],
    decrypt: &mut dyn FnMut(&mut [u8]),
    max_elements: usize,
    key: &SessionKey,
    budget: &mut MemoryBudget,
) -> Result<Document> {
    // A UTF-8 byte order mark before the declaration is allowed by XML.
    let xml = xml.strip_prefix(&[0xEF, 0xBB, 0xBF][..]).unwrap_or(xml);
    let mut reader = Reader::from_reader(xml);
    let mut stack: Vec<Frame> = Vec::new();
    let mut root: Option<Element> = None;
    let mut elements = 0usize;

    loop {
        let ev = reader.read_event().map_err(|_| xml_err())?;
        match ev {
            Event::Start(e) => {
                elements = count_element(elements, max_elements)?;
                let frame = open(&e, &stack, root.is_some())?;
                stack.push(frame);
            }
            Event::Empty(e) => {
                elements = count_element(elements, max_elements)?;
                let frame = open(&e, &stack, root.is_some())?;
                close(frame, &mut stack, &mut root, decrypt, key, budget)?;
            }
            Event::End(_) => {
                let frame = stack.pop().ok_or_else(xml_err)?;
                // quick-xml has already checked that the name matches.
                close(frame, &mut stack, &mut root, decrypt, key, budget)?;
            }
            Event::Text(t) => add_content(&mut stack, t.xml10_content())?,
            Event::CData(c) => add_content(&mut stack, c.xml10_content())?,
            Event::GeneralRef(r) => {
                let name = r.borrow().into_inner();
                // One character: allocated once at its final size, never grown.
                let mut buf = Zeroizing::new(String::with_capacity(4));
                resolve_ref(&name, &mut buf)?;
                add_text(&mut stack, &buf)?;
            }
            Event::Comment(_) | Event::Decl(_) | Event::PI(_) | Event::DocType(_) => {}
            Event::Eof => break,
        }
    }
    if !stack.is_empty() {
        return Err(xml_err());
    }
    root.map(|root| Document { root }).ok_or_else(xml_err)
}

fn count_element(n: usize, max: usize) -> Result<usize> {
    if n >= max {
        return Err(Error::LimitExceeded("xml elements"));
    }
    Ok(n + 1)
}

/// Build the frame for a start tag, checking depth and root rules.
fn open(e: &BytesStart<'_>, stack: &[Frame], root_done: bool) -> Result<Frame> {
    if stack.len() >= MAX_XML_DEPTH {
        return Err(Error::LimitExceeded("xml depth"));
    }
    if root_done && stack.is_empty() {
        return Err(xml_err());
    }
    let name = e.name().as_ref().to_owned();
    if (stack.is_empty() && name != ROOT) || !valid_name(&name) {
        return Err(xml_err());
    }
    let mut attrs = Vec::new();
    let mut it = e.attributes();
    it.with_checks(false);
    for a in it {
        let a = a.map_err(|_| xml_err())?;
        let key = a.key.as_ref().to_owned();
        if !valid_name(&key) {
            return Err(xml_err());
        }
        let value = unescape_attr(&a.value)?;
        attrs.push((key, value));
    }
    Ok(Frame {
        el: Element {
            name,
            attrs,
            value: Value::None,
            children: Vec::new(),
        },
        text: Zeroizing::new(String::new()),
        mixed: Zeroizing::new(String::new()),
    })
}

fn add_text(stack: &mut [Frame], s: &str) -> Result<()> {
    match stack.last_mut() {
        Some(f) => {
            push_wiped(&mut f.text, s);
            Ok(())
        }
        // Outside the root only whitespace may appear.
        None if only_ws(s) => Ok(()),
        None => Err(xml_err()),
    }
}

fn close(
    mut frame: Frame,
    stack: &mut [Frame],
    root: &mut Option<Element>,
    decrypt: &mut dyn FnMut(&mut [u8]),
    key: &SessionKey,
    budget: &mut MemoryBudget,
) -> Result<()> {
    let text = Text::new(std::mem::take(&mut *frame.text));
    let mut el = frame.el;
    if el.children.is_empty() {
        if is_protected(&el) {
            el.value = decode_protected(&text, decrypt, key)?;
        } else if !text.is_empty() {
            el.value = Value::Text(text);
        }
    } else {
        let mut mixed = frame.mixed;
        push_segment(&mut mixed, &text);
        if !mixed.is_empty() {
            el.value = Value::Text(Text::new(std::mem::take(&mut *mixed)));
        }
    }
    // The element is complete: its strings and value are final, so charge them once.
    budget.charge(el.own_bytes())?;
    match stack.last_mut() {
        Some(parent) => {
            // Text before this child: whitespace is dropped, anything else is kept.
            let before = Zeroizing::new(std::mem::take(&mut *parent.text));
            push_segment(&mut parent.mixed, &before);
            parent.el.children.push(el);
        }
        None => *root = Some(el),
    }
    Ok(())
}

fn is_protected(el: &Element) -> bool {
    el.attrs
        .iter()
        .any(|(k, v)| k == "Protected" && v.eq_ignore_ascii_case("true"))
}

/// Decode, unmask, classify and seal one protected value: UTF-8 text becomes `Protected`,
/// other bytes (a protected binary in KDBX 3.1) become `ProtectedBytes`.
fn decode_protected(text: &str, decrypt: &mut dyn FnMut(&mut [u8]), key: &SessionKey) -> Result<Value> {
    // With inner stream "none" the base64 is the plaintext: both buffers are allocated once
    // at a size they cannot outgrow, and wiped.
    let mut compact = Zeroizing::new(String::with_capacity(text.len()));
    compact.extend(text.chars().filter(|c| !is_xml_ws(*c)));
    if compact.is_empty() {
        return Ok(Value::Protected(Sealed::new(key, &[])));
    }
    let mut buf = Zeroizing::new(vec![0u8; base64::decoded_len_estimate(compact.len())]);
    let n = BASE64
        .decode_slice(compact.as_bytes(), buf.as_mut_slice())
        .map_err(|_| Error::damaged("protected value"))?;
    buf.truncate(n);
    decrypt(&mut buf);
    let sealed = Sealed::new(key, &buf);
    Ok(if std::str::from_utf8(&buf).is_ok() {
        Value::Protected(sealed)
    } else {
        Value::ProtectedBytes(sealed)
    })
}

/// Resolve the name inside `&...;` and append the result.
fn resolve_ref(name: &str, out: &mut String) -> Result<()> {
    if let Some(num) = name.strip_prefix('#') {
        let code = match num.strip_prefix(['x', 'X']) {
            Some(h) if !h.is_empty() && h.bytes().all(|b| b.is_ascii_hexdigit()) => {
                u32::from_str_radix(h, 16).ok()
            }
            None if !num.is_empty() && num.bytes().all(|b| b.is_ascii_digit()) => num.parse().ok(),
            _ => return Err(xml_err()),
        };
        out.push(code.and_then(char::from_u32).unwrap_or('\u{FFFD}'));
        return Ok(());
    }
    out.push(match name {
        "lt" => '<',
        "gt" => '>',
        "amp" => '&',
        "quot" => '"',
        "apos" => '\'',
        _ => return Err(xml_err()),
    });
    Ok(())
}

/// Unescape an attribute value; literal tab/CR/LF become a space (XML attribute
/// normalization), references to them stay.
fn unescape_attr(raw: &str) -> Result<String> {
    let mut out = String::with_capacity(raw.len());
    let mut rest = raw;
    while let Some(pos) = rest.find(['&', '\t', '\r', '\n']) {
        let (head, tail) = rest.split_at(pos);
        out.push_str(head);
        let mut chars = tail.chars();
        match chars.next() {
            Some('&') => {
                let after = chars.as_str();
                let end = after.find(';').ok_or_else(xml_err)?;
                let (name, tail2) = after.split_at(end);
                resolve_ref(name, &mut out)?;
                rest = tail2.get(1..).unwrap_or("");
            }
            Some('\r') => {
                out.push(' ');
                let r = chars.as_str();
                rest = r.strip_prefix('\n').unwrap_or(r);
            }
            _ => {
                out.push(' ');
                rest = chars.as_str();
            }
        }
    }
    out.push_str(rest);
    Ok(out)
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used, clippy::indexing_slicing)]
mod tests {
    use super::*;

    /// Fake keystream: byte i of the whole document is XORed with a running counter.
    struct Counter(u8);
    impl Counter {
        fn apply(&mut self, buf: &mut [u8]) {
            for b in buf {
                *b ^= self.0;
                self.0 = self.0.wrapping_add(1);
            }
        }
    }

    fn parse_with_budget(
        xml: &[u8],
        decrypt: &mut dyn FnMut(&mut [u8]),
        key: &SessionKey,
        budget: &mut MemoryBudget,
    ) -> Result<Document> {
        super::parse_with(xml, decrypt, key, budget)
    }

    fn parse_with(xml: &[u8], decrypt: &mut dyn FnMut(&mut [u8]), key: &SessionKey) -> Result<Document> {
        super::parse_with(xml, decrypt, key, &mut MemoryBudget::default())
    }

    fn key() -> SessionKey {
        SessionKey::new().unwrap()
    }

    fn p(xml: &str) -> Result<Document> {
        parse_with(xml.as_bytes(), &mut |_| {}, &key())
    }

    fn ok(xml: &str) -> Document {
        p(xml).unwrap()
    }

    fn enc(plain: &str, ks: &mut Counter) -> String {
        let mut b = plain.as_bytes().to_vec();
        ks.apply(&mut b);
        BASE64.encode(&b)
    }

    #[test]
    fn extension_names_follow_xml_rules() {
        assert!(p("<KeePassFile><1bad/></KeePassFile>").is_err());
        assert!(p("<KeePassFile .bad='x'/>").is_err());
        assert!(p("<KeePassFile><ext:東京 _résumé-1='x'/></KeePassFile>").is_ok());
    }

    #[test]
    fn order_attrs_and_whitespace() {
        let d = ok(
            "<?xml version=\"1.0\" encoding=\"utf-8\"?>\n<!-- c --><KeePassFile z=\"1\" a='2 &amp; &#65;'>\n  <B/>\n  <A x=\"&lt;\">  a \n</A>\n<B></B></KeePassFile>\n",
        );
        let r = &d.root;
        assert_eq!(
            r.attrs,
            vec![("z".into(), "1".into()), ("a".into(), "2 & A".into())]
        );
        assert_eq!(r.value, Value::None);
        let names: Vec<_> = r.children.iter().map(|c| c.name.as_str()).collect();
        assert_eq!(names, ["B", "A", "B"]);
        assert_eq!(r.children[0].value, Value::None);
        assert_eq!(r.children[1].text(), Some("  a \n"));
        assert_eq!(r.children[1].attr("x"), Some("<"));
        assert_eq!(r.children[2].value, Value::None);
    }

    #[test]
    fn prefixed_names_kept() {
        let d = ok("<KeePassFile><p:X q:a=\"1\"/></KeePassFile>");
        assert_eq!(d.root.children[0].name, "p:X");
        assert_eq!(d.root.children[0].attrs[0].0, "q:a");
    }

    #[test]
    fn escapes_and_cdata() {
        let d = ok(
            "<KeePassFile><V>a &lt;b&gt; &amp; &quot;&apos; &#x41;&#66;<![CDATA[ <raw> & ]]>z</V></KeePassFile>",
        );
        assert_eq!(d.root.children[0].text(), Some("a <b> & \"' AB <raw> & z"));
        let d = ok("<KeePassFile><V>x&#13;y\r\nz</V></KeePassFile>");
        assert_eq!(d.root.children[0].text(), Some("x\ry\nz"));
    }

    #[test]
    fn long_values_with_references_and_crlf_read_correctly() {
        // Many events per value (each reference is one) make the text buffers grow often.
        let unit = "ab&amp;c\r\nd&#x41;<![CDATA[e\r\nf]]>&lt;g\rh ";
        let want_unit = "ab&c\ndAe\nf<g\nh ";
        let xml = format!(
            "<KeePassFile><V>{}</V>\r\n<W Protected=\"False\">x&amp;\r\ny</W>mixed&amp;\r\n<X/>{}</KeePassFile>",
            unit.repeat(500),
            unit.repeat(3),
        );
        let d = ok(&xml);
        assert_eq!(d.root.children[0].text(), Some(want_unit.repeat(500).as_str()));
        assert_eq!(d.root.children[1].text(), Some("x&\ny"));
        assert_eq!(
            d.root.text(),
            Some(format!("mixed&\n{}", want_unit.repeat(3).trim_end()).as_str())
        );
    }

    #[test]
    fn mixed_content_kept_as_value() {
        let d = ok("<KeePassFile>  hi <A/> there\n <B/>\n</KeePassFile>");
        assert_eq!(d.root.text(), Some("hi\nthere"));
        assert_eq!(d.root.children.len(), 2);
    }

    #[test]
    fn protected_values_in_document_order() {
        let mut ks = Counter(7);
        let p1 = enc("first", &mut ks);
        let p2 = enc("second", &mut ks);
        let p3 = enc("third", &mut ks);
        let p4 = enc("fourth", &mut ks);
        let xml = format!(
            "<KeePassFile><Root><Entry><String><Value Protected=\"True\">{p1}</Value></String>\
             <String><Value Protected=\"true\">\n {p2}\n </Value></String>\
             <History><Entry><String><Value Protected=\"TRUE\">{p3}</Value></String></Entry></History>\
             </Entry><Entry><Value Protected=\"True\"/><Value Protected=\"True\"></Value>\
             <Value Protected=\"True\">{p4}</Value></Entry></Root></KeePassFile>"
        );
        let mut dec = Counter(7);
        let d = parse_with(xml.as_bytes(), &mut |b| dec.apply(b), &key()).unwrap();
        let mut got = Vec::new();
        fn walk(e: &Element, out: &mut Vec<String>) {
            if let Value::Protected(s) = &e.value {
                out.push(s.open_string().as_str().to_owned());
            }
            e.children.iter().for_each(|c| walk(c, out));
        }
        walk(&d.root, &mut got);
        assert_eq!(got, ["first", "second", "third", "", "", "fourth"]);
        let first = &d.root.children[0].children[0].children[0].children[0];
        assert_eq!(first.attr("Protected"), Some("True"));
    }

    #[test]
    fn protected_values_are_sealed_under_the_key() {
        let k = key();
        let mut ks = Counter(3);
        let p1 = enc("SENTINEL-sealed-value", &mut ks);
        let xml = format!("<KeePassFile><V Protected=\"True\">{p1}</V><W>plain</W></KeePassFile>");
        let mut dec = Counter(3);
        let d = parse_with(xml.as_bytes(), &mut |b| dec.apply(b), &k).unwrap();
        let s = match &d.root.children[0].value {
            Value::Protected(s) => s,
            v => unreachable!("not sealed: {v:?}"),
        };
        assert!(s.key().same(&k));
        assert!(!s.ciphertext().windows(8).any(|w| w == b"SENTINEL"));
        assert_eq!(&*s.open(), b"SENTINEL-sealed-value");
        assert!(matches!(&d.root.children[1].value, Value::Text(t) if &**t == "plain"));
    }

    #[test]
    fn unprotected_value_not_decrypted() {
        let mut n = 0;
        let d = parse_with(
            b"<KeePassFile><V Protected=\"False\">QUJD</V></KeePassFile>",
            &mut |_| n += 1,
            &key(),
        )
        .unwrap();
        assert_eq!(n, 0);
        assert_eq!(d.root.children[0].text(), Some("QUJD"));
    }

    #[test]
    fn unpadded_base64_ok() {
        let d = ok("<KeePassFile><V Protected=\"True\">YWJjZA</V></KeePassFile>");
        assert!(matches!(&d.root.children[0].value, Value::Protected(s) if *s.open() == *b"abcd"));
    }

    #[test]
    fn bad_base64_and_utf8() {
        assert_eq!(
            p("<KeePassFile><V Protected=\"True\">!!!</V></KeePassFile>").unwrap_err(),
            Error::damaged("protected value")
        );
        // 0xFF 0xFE is not UTF-8: kept as bytes (a protected KDBX 3.1 binary).
        let d = p("<KeePassFile><V Protected=\"True\">//4=</V></KeePassFile>").unwrap();
        assert!(matches!(&d.root.children[0].value, Value::ProtectedBytes(b) if *b.open() == [0xFF, 0xFE]));
    }

    #[test]
    fn root_and_truncation() {
        assert_eq!(p("<Other/>").unwrap_err(), Error::damaged("xml"));
        assert_eq!(p("").unwrap_err(), Error::damaged("xml"));
        assert_eq!(p("<KeePassFile><A>").unwrap_err(), Error::damaged("xml"));
        assert_eq!(
            p("<KeePassFile><A></B></KeePassFile>").unwrap_err(),
            Error::damaged("xml")
        );
        assert_eq!(p("<KeePassFile/>junk").unwrap_err(), Error::damaged("xml"));
        assert_eq!(
            p("<KeePassFile/><KeePassFile/>").unwrap_err(),
            Error::damaged("xml")
        );
        assert_eq!(
            p("<KeePassFile>&bogus;</KeePassFile>").unwrap_err(),
            Error::damaged("xml")
        );
        assert!(p("<KeePassFile/>\n<!-- end -->\n").is_ok());
        assert!(parse_with(&[0xff, 0xfe, 0x3c], &mut |_| {}, &key()).is_err());
    }

    #[test]
    fn the_tree_is_charged_to_the_budget() {
        let xml = format!("<KeePassFile>{}</KeePassFile>", "<a>text</a>".repeat(1000));
        let run = |limit: usize| {
            let mut b = MemoryBudget::new(limit);
            let r = parse_with_budget(xml.as_bytes(), &mut |_| {}, &key(), &mut b);
            (r.map(|_| ()), b.used())
        };
        let (ok, used) = run(usize::MAX);
        ok.unwrap();
        assert!(used > 1000 * 256, "{used}");
        let (err, _) = run(used - 1);
        assert_eq!(err.unwrap_err(), Error::LimitExceeded("memory"));
        run(used).0.unwrap();
    }

    #[test]
    fn depth_limit() {
        let nest = |n: usize| {
            let mut s = String::from("<KeePassFile>");
            for _ in 0..n - 1 {
                s.push_str("<a>");
            }
            for _ in 0..n - 1 {
                s.push_str("</a>");
            }
            s.push_str("</KeePassFile>");
            s
        };
        assert!(p(&nest(MAX_XML_DEPTH)).is_ok());
        assert_eq!(
            p(&nest(MAX_XML_DEPTH + 1)).unwrap_err(),
            Error::LimitExceeded("xml depth")
        );
        // Deep input must not overflow the stack, here also in Drop of the tree
        assert!(p(&nest(100_000)).is_err());
    }

    #[test]
    fn control_character_references_are_lenient() {
        let d = ok("<KeePassFile><V a=\"&#x1;\">a&#x1;b&#xD800;c&#0;</V></KeePassFile>");
        assert_eq!(d.root.children[0].text(), Some("a\u{1}b\u{FFFD}c\u{0}"));
        assert_eq!(d.root.children[0].attr("a"), Some("\u{1}"));
        // raw control character in the input
        let d = ok("<KeePassFile><V>a\u{1}b</V></KeePassFile>");
        assert_eq!(d.root.children[0].text(), Some("a\u{1}b"));
    }

    #[test]
    fn debug_is_redacted() {
        let mut ks = Counter(0);
        let secret = enc("hunter2", &mut ks);
        let xml = format!(
            "<KeePassFile><Title>MyBankTitle</Title><P Protected=\"True\">{secret}</P></KeePassFile>"
        );
        let mut dec = Counter(0);
        let d = parse_with(xml.as_bytes(), &mut |b| dec.apply(b), &key()).unwrap();
        let dbg = format!("{d:?}");
        assert!(!dbg.contains("MyBankTitle"));
        assert!(!dbg.contains("hunter2"));
        assert!(dbg.contains("redacted"));
    }

    #[test]
    fn errors_hold_no_input() {
        let e = p("<KeePassFile><SecretTitle>x</Other></KeePassFile>").unwrap_err();
        assert!(!format!("{e} {e:?}").contains("SecretTitle"));
    }

    #[test]
    fn large_document() {
        let mut ks = Counter(1);
        let mut xml = String::from("<KeePassFile><Root>");
        for i in 0..20_000 {
            let pw = enc(&format!("pw{i}"), &mut ks);
            xml.push_str(&format!(
                "<Entry><UUID>u{i}</UUID><String><Key>Title</Key><Value>t{i}</Value></String>\
                 <String><Key>Password</Key><Value Protected=\"True\">{pw}</Value></String></Entry>\n"
            ));
        }
        xml.push_str("</Root></KeePassFile>");
        let mut dec = Counter(1);
        let d = parse_with(xml.as_bytes(), &mut |b| dec.apply(b), &key()).unwrap();
        let entries = &d.root.children[0].children;
        assert_eq!(entries.len(), 20_000);
        let last = &entries[19_999].children[2].children[1];
        assert!(matches!(&last.value, Value::Protected(s) if *s.open() == *b"pw19999"));
        assert_eq!(entries[5].children[1].children[1].text(), Some("t5"));
    }

    #[test]
    fn element_count_is_limited() {
        let xml = format!("<KeePassFile>{}</KeePassFile>", "<a/>".repeat(9));
        assert!(
            parse_limited(
                xml.as_bytes(),
                &mut |_| {},
                10,
                &key(),
                &mut MemoryBudget::default()
            )
            .is_ok()
        );
        let xml = format!("<KeePassFile>{}</KeePassFile>", "<a/>".repeat(10));
        assert_eq!(
            parse_limited(
                xml.as_bytes(),
                &mut |_| {},
                10,
                &key(),
                &mut MemoryBudget::default()
            )
            .unwrap_err(),
            Error::LimitExceeded("xml elements")
        );
    }

    #[test]
    fn byte_order_mark_is_accepted() {
        let d = parse_with(
            b"\xEF\xBB\xBF<?xml version=\"1.0\"?><KeePassFile><A>x</A></KeePassFile>",
            &mut |_| {},
            &key(),
        )
        .unwrap();
        assert_eq!(d.root.children[0].text(), Some("x"));
    }

    #[test]
    fn debug_hides_attribute_values() {
        let d = ok("<KeePassFile><A Plugin=\"attr-secret\">x</A></KeePassFile>");
        let s = format!("{d:?} {d:#?}");
        assert!(s.contains("Plugin"));
        assert!(!s.contains("attr-secret"));
    }
}
