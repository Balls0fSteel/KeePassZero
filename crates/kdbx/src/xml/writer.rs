//! Serializing the element tree back to KDBX XML (D4).
//!
//! Layout: the standard declaration, tab-indented elements (indentation only between child
//! elements, leaf text exactly as stored), `<Name/>` for empty elements, attributes in
//! stored order. Text and attribute values are escaped; characters XML 1.0 forbids are
//! dropped from them. Protected values are XORed with the inner stream in document order
//! and written as base64.

use crate::blocks::SecretSink;
use crate::crypto::inner_stream::InnerStream;
use crate::error::{Error, Result};
use crate::limits::{MAX_XML_DEPTH, MAX_XML_ELEMENTS};
use crate::xml::{Document, Element, Value};
use base64::Engine as _;
use base64::engine::general_purpose::STANDARD;
use zeroize::Zeroizing;

/// Write `doc` as UTF-8 XML with the standard declaration. Protected values are XORed with
/// `stream` in document order and written as base64 with `Protected="True"`.
pub fn write(doc: &Document, stream: &mut InnerStream) -> Result<Zeroizing<Vec<u8>>> {
    let mut out = SecretSink::default();
    write_into(doc, stream, &mut out)?;
    out.finish()
}

/// Like [`write`], appending to `out` (used by a save to put the inner header first).
pub(crate) fn write_into(doc: &Document, stream: &mut InnerStream, out: &mut SecretSink) -> Result<()> {
    if doc.root.name != super::ROOT {
        return Err(bad_name());
    }
    out.push_str("<?xml version=\"1.0\" encoding=\"utf-8\" standalone=\"yes\"?>\n");
    let mut elements = 0usize;
    write_element(&doc.root, 0, out, stream, &mut elements)?;
    if out.overflowed() {
        return Err(Error::LimitExceeded("payload"));
    }
    Ok(())
}

fn bad_name() -> Error {
    Error::damaged("xml: invalid name")
}

use super::valid_name;

fn is_protected_attr(k: &str, v: &str) -> bool {
    k == "Protected" && v.eq_ignore_ascii_case("true")
}

fn write_element(
    el: &Element,
    depth: usize,
    out: &mut SecretSink,
    stream: &mut InnerStream,
    elements: &mut usize,
) -> Result<()> {
    if depth >= MAX_XML_DEPTH {
        return Err(Error::LimitExceeded("xml depth"));
    }
    *elements += 1;
    if *elements > MAX_XML_ELEMENTS {
        return Err(Error::LimitExceeded("xml elements"));
    }
    if out.overflowed() {
        return Err(Error::LimitExceeded("payload"));
    }
    if !valid_name(&el.name) {
        return Err(bad_name());
    }
    let leaf = el.children.is_empty();
    let marked = el.attrs.iter().any(|(k, v)| is_protected_attr(k, v));
    let protected = leaf && (marked || matches!(el.value, Value::Protected(_) | Value::ProtectedBytes(_)));
    // Sealed values are opened one at a time, into buffers wiped on drop (D12).

    indent(out, depth);
    out.push(b'<');
    out.push_str(&el.name);
    write_attrs(el, protected, out)?;

    if !leaf {
        out.push(b'>');
        // Text kept beside the children (see the reader): right after the start tag, so it
        // reads back the same.
        match &el.value {
            Value::Text(t) if !t.is_empty() => escape_text(t, out),
            Value::SealedText(s) if !s.is_empty() => {
                let plain = s.open();
                escape_text(&String::from_utf8_lossy(&plain), out);
            }
            _ => {}
        }
        out.push(b'\n');
        for child in &el.children {
            write_element(child, depth + 1, out, stream, elements)?;
        }
        indent(out, depth);
        close_tag(el, out);
        return Ok(());
    }

    if protected {
        let mut data: Zeroizing<Vec<u8>> = match &el.value {
            Value::Protected(s) | Value::ProtectedBytes(s) | Value::SealedText(s) => s.open(),
            Value::Text(t) => Zeroizing::new(t.as_bytes().to_vec()),
            Value::None => Zeroizing::new(Vec::new()),
        };
        if data.is_empty() {
            out.push_str("/>\n");
            return Ok(());
        }
        stream.apply(&mut data);
        let mut encoded = Zeroizing::new(String::with_capacity(data.len().div_ceil(3) * 4));
        STANDARD.encode_string(&*data, &mut encoded);
        out.push(b'>');
        out.push_str(&encoded);
        close_tag(el, out);
        return Ok(());
    }

    match &el.value {
        Value::Text(t) if !t.is_empty() => {
            out.push(b'>');
            escape_text(t, out);
            close_tag(el, out);
        }
        Value::SealedText(s) if !s.is_empty() => {
            let plain = s.open();
            out.push(b'>');
            // Sealed text is UTF-8 by construction; anything else is written with U+FFFD.
            escape_text(&String::from_utf8_lossy(&plain), out);
            close_tag(el, out);
        }
        _ => out.push_str("/>\n"),
    }
    Ok(())
}

fn close_tag(el: &Element, out: &mut SecretSink) {
    out.push_str("</");
    out.push_str(&el.name);
    out.push_str(">\n");
}

fn indent(out: &mut SecretSink, depth: usize) {
    for _ in 0..depth {
        out.push(b'\t');
    }
}

/// Attributes in stored order. A repeated name is written once (XML forbids repeats). A
/// protected element carries exactly one `Protected="True"`: the stored one, or a new one
/// at the end.
fn write_attrs(el: &Element, protected: bool, out: &mut SecretSink) -> Result<()> {
    let mut seen = std::collections::HashSet::new();
    let mut wrote_protected = false;
    for (i, (k, v)) in el.attrs.iter().enumerate() {
        if !valid_name(k) {
            return Err(bad_name());
        }
        if !seen.insert(k.as_str()) {
            continue;
        }
        let mut value = v.as_str();
        if protected && k == "Protected" {
            // Use the first stored value that says "true", wherever it stands.
            value = el
                .attrs
                .iter()
                .skip(i)
                .find(|(k2, v2)| is_protected_attr(k2, v2))
                .map_or("True", |(_, v2)| v2.as_str());
            wrote_protected = true;
        }
        out.push(b' ');
        out.push_str(k);
        out.push_str("=\"");
        escape_attr(value, out);
        out.push(b'"');
    }
    if protected && !wrote_protected {
        out.push_str(" Protected=\"True\"");
    }
    Ok(())
}

/// Characters XML 1.0 allows. The writer drops the others from plain text; protected values
/// are written encoded and keep them.
pub fn xml_char(c: char) -> bool {
    matches!(c, '\t' | '\n' | '\r') || (c >= ' ' && c != '\u{FFFE}' && c != '\u{FFFF}')
}

fn escape_text(s: &str, out: &mut SecretSink) {
    escape(s, out, false);
}

fn escape_attr(s: &str, out: &mut SecretSink) {
    escape(s, out, true);
}

fn escape(s: &str, out: &mut SecretSink, attr: bool) {
    let mut run_start = 0usize;
    for (i, c) in s.char_indices() {
        let replacement: Option<&str> = match c {
            '&' => Some("&amp;"),
            '<' => Some("&lt;"),
            '>' => Some("&gt;"),
            '"' if attr => Some("&quot;"),
            '\r' => Some("&#13;"),
            '\t' if attr => Some("&#9;"),
            '\n' if attr => Some("&#10;"),
            c if !xml_char(c) => Some(""),
            _ => None,
        };
        if let Some(r) = replacement {
            out.push_str(s.get(run_start..i).unwrap_or_default());
            out.push_str(r);
            run_start = i + c.len_utf8();
        }
    }
    out.push_str(s.get(run_start..).unwrap_or_default());
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used, clippy::indexing_slicing)]
mod tests {
    use super::*;
    use crate::crypto::inner_stream::InnerStreamKind;
    use crate::secret::{Sealed, SessionKey};

    fn stream() -> InnerStream {
        InnerStream::new(InnerStreamKind::ChaCha20, &[7u8; 64]).unwrap()
    }

    fn el(name: &str, attrs: &[(&str, &str)], value: Value, children: Vec<Element>) -> Element {
        Element {
            name: name.into(),
            attrs: attrs.iter().map(|(k, v)| ((*k).into(), (*v).into())).collect(),
            value,
            children,
        }
    }

    fn text(name: &str, t: &str) -> Element {
        el(name, &[], Value::Text(t.into()), vec![])
    }

    fn round_trip(doc: &Document) -> Document {
        let bytes = write(doc, &mut stream()).unwrap();
        crate::xml::parse(&bytes, &mut stream()).unwrap()
    }

    #[test]
    fn declaration_layout_and_empty_elements() {
        let doc = Document {
            root: el(
                "KeePassFile",
                &[],
                Value::None,
                vec![
                    el(
                        "Meta",
                        &[],
                        Value::None,
                        vec![text("A", "x"), el("B", &[], Value::None, vec![])],
                    ),
                    el("C", &[("k", "v")], Value::None, vec![]),
                ],
            ),
        };
        let bytes = write(&doc, &mut stream()).unwrap();
        let s = std::str::from_utf8(&bytes).unwrap();
        assert_eq!(
            s,
            "<?xml version=\"1.0\" encoding=\"utf-8\" standalone=\"yes\"?>\n<KeePassFile>\n\t<Meta>\n\t\t<A>x</A>\n\t\t<B/>\n\t</Meta>\n\t<C k=\"v\"/>\n</KeePassFile>\n"
        );
        assert!(round_trip(&doc) == doc);
    }

    #[test]
    fn escaping_and_whitespace_round_trip() {
        let tricky = "  a & b < c > d \" ' \t tab \n newline \r CR \u{e9}\u{1F600} \n";
        let doc = Document {
            root: el(
                "KeePassFile",
                &[("a", "q\"<>&'\t\n\r end"), ("z", "1")],
                Value::None,
                vec![
                    text("T", tricky),
                    text("W", "   "),
                    el("E", &[], Value::None, vec![]),
                ],
            ),
        };
        assert!(round_trip(&doc) == doc);
    }

    #[test]
    fn text_beside_children_round_trips() {
        // As the reader keeps it: trimmed segments joined with a newline.
        let doc = Document {
            root: el(
                "KeePassFile",
                &[],
                Value::Text("stray & odd\nsecond".into()),
                vec![text("A", "x"), el("B", &[], Value::None, vec![])],
            ),
        };
        let once = write(&doc, &mut stream()).unwrap();
        let back = crate::xml::parse(&once, &mut stream()).unwrap();
        assert!(back == doc);
        assert_eq!(write(&back, &mut stream()).unwrap(), once);
        // What another writer might produce reads to the same value.
        let other = b"<KeePassFile>\n  stray &amp; odd  <A>x</A>\n second \n<B/></KeePassFile>";
        assert!(crate::xml::parse(other, &mut stream()).unwrap() == doc);
    }

    #[test]
    fn invalid_characters_are_dropped() {
        let doc = Document {
            root: el(
                "KeePassFile",
                &[("a", "x\u{1}y")],
                Value::None,
                vec![text("T", "a\u{0}b\u{8}c\u{b}d\u{c}e\u{1f}f\u{FFFE}g\u{FFFF}h\ti")],
            ),
        };
        let back = round_trip(&doc);
        assert_eq!(back.root.attr("a"), Some("xy"));
        assert_eq!(
            back.root.children[0].text(),
            Some("abcdefg".to_owned() + "h\ti").as_deref()
        );
    }

    #[test]
    fn protected_values_use_the_stream_in_document_order() {
        let key = SessionKey::new().unwrap();
        let secret = |s: &str| Value::protected(&key, s);
        let bin = || Value::ProtectedBytes(Sealed::new(&key, &[0xFF, 0x00, 0xFE]));
        let doc = Document {
            root: el(
                "KeePassFile",
                &[],
                Value::None,
                vec![
                    el("A", &[("Protected", "True")], secret("first"), vec![]),
                    text("Plain", "not protected"),
                    // Protected by value only: the attribute is added.
                    el("B", &[("x", "1")], secret("second"), vec![]),
                    el("Empty", &[("Protected", "True")], secret(""), vec![]),
                    // Protected by attribute only: the text is protected too.
                    el("C", &[("Protected", "true")], Value::Text("third".into()), vec![]),
                    el("Bin", &[("Protected", "True")], bin(), vec![]),
                ],
            ),
        };
        let bytes = write(&doc, &mut stream()).unwrap();
        let s = std::str::from_utf8(&bytes).unwrap();
        for plain in ["first", "second", "third"] {
            assert!(!s.contains(plain));
        }
        assert!(s.contains("not protected"));
        assert!(s.contains("<B x=\"1\" Protected=\"True\">"));
        assert_eq!(s.matches("Protected=").count(), 5);
        let back = crate::xml::parse(&bytes, &mut stream()).unwrap();
        let kids = &back.root.children;
        assert_eq!(kids[0].value, secret("first"));
        assert_eq!(kids[1].text(), Some("not protected"));
        assert_eq!(kids[2].value, secret("second"));
        assert_eq!(kids[2].attrs.last().unwrap().0, "Protected");
        assert_eq!(kids[3].value, secret(""));
        assert_eq!(kids[4].value, secret("third"));
        assert_eq!(kids[5].value, bin());
    }

    #[test]
    fn sealed_text_is_written_plain_unless_marked() {
        let key = SessionKey::new().unwrap();
        let sealed = || Value::SealedText(Sealed::text(&key, "a<b"));
        let doc = Document {
            root: el(
                "KeePassFile",
                &[],
                Value::None,
                vec![
                    el("P", &[], sealed(), vec![]),
                    el("Q", &[("Protected", "True")], sealed(), vec![]),
                    el("E", &[], Value::SealedText(Sealed::text(&key, "")), vec![]),
                ],
            ),
        };
        let bytes = write(&doc, &mut stream()).unwrap();
        let s = std::str::from_utf8(&bytes).unwrap();
        assert!(s.contains("<P>a&lt;b</P>"));
        assert!(s.contains("<E/>"));
        assert_eq!(s.matches("a&lt;b").count(), 1);
        let back = crate::xml::parse(&bytes, &mut stream()).unwrap();
        // Written as text, it reads back as text and compares equal to the sealed form.
        assert!(matches!(back.root.children[0].value, Value::Text(_)));
        assert_eq!(back.root.children[0].value, sealed());
        assert_eq!(back.root.children[1].value, Value::protected(&key, "a<b"));
    }

    #[test]
    fn bad_names_and_depth_are_refused() {
        let doc = Document {
            root: el("KeePassFile", &[], Value::None, vec![text("a b", "x")]),
        };
        assert!(write(&doc, &mut stream()).is_err());
        let doc = Document {
            root: el("KeePassFile", &[("a=b", "x")], Value::None, vec![]),
        };
        assert!(write(&doc, &mut stream()).is_err());
        let mut e = el("L", &[], Value::None, vec![]);
        for _ in 0..MAX_XML_DEPTH {
            e = el("L", &[], Value::None, vec![e]);
        }
        assert!(
            write(
                &Document {
                    root: text("WrongRoot", "")
                },
                &mut stream()
            )
            .is_err()
        );
        e.name = super::super::ROOT.into();
        let doc = Document { root: e };
        assert_eq!(
            write(&doc, &mut stream()).unwrap_err(),
            Error::LimitExceeded("xml depth")
        );
    }
}
