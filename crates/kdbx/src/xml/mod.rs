//! The KDBX XML document as a lossless element tree (D4).
//!
//! Every element and attribute is kept, in order, whether or not the model understands it;
//! the M2 writer serializes this tree back. Protected values are decrypted with the inner
//! stream while parsing, in document order, and held as [`Value::Protected`].

mod reader;
mod writer;

pub use writer::write;

use crate::crypto::inner_stream::InnerStream;
use crate::error::Result;
use crate::secret::{SecretBytes, SecretString};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Document {
    /// The `KeePassFile` element.
    pub root: Element,
}

/// `Debug` shows names, attribute names and value kinds, never attribute values or text.
#[derive(Clone, Default, PartialEq, Eq)]
pub struct Element {
    pub name: String,
    /// Attributes in file order, values unescaped.
    pub attrs: Vec<(String, String)>,
    /// Text of a leaf element, exactly as written (whitespace kept). Elements with child
    /// elements have `Value::None`; whitespace between children is not significant.
    pub value: Value,
    pub children: Vec<Element>,
}

/// `Debug` shows only the kind and length: titles, user names and URLs are not logged.
#[derive(Clone, Default, PartialEq, Eq)]
pub enum Value {
    /// No text (an empty element, or an element with children).
    #[default]
    None,
    Text(String),
    /// A value written with `Protected="True"`: base64 in the file, decrypted here. The
    /// `Protected` attribute stays in `attrs` so the writer re-protects it.
    Protected(SecretString),
    /// A protected value whose decrypted bytes are not UTF-8: a protected binary in
    /// `Meta/Binaries` of KDBX 3.1. Kept as bytes so nothing is lost.
    ProtectedBytes(SecretBytes),
}

impl std::fmt::Debug for Element {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let attrs: Vec<&str> = self.attrs.iter().map(|(k, _)| k.as_str()).collect();
        f.debug_struct("Element")
            .field("name", &self.name)
            .field("attrs", &attrs)
            .field("value", &self.value)
            .field("children", &self.children)
            .finish()
    }
}

impl std::fmt::Debug for Value {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Value::None => f.write_str("None"),
            Value::Text(t) => write!(f, "Text(<{} bytes redacted>)", t.len()),
            Value::Protected(_) => f.write_str("Protected(<redacted>)"),
            Value::ProtectedBytes(_) => f.write_str("ProtectedBytes(<redacted>)"),
        }
    }
}

impl Element {
    pub fn attr(&self, name: &str) -> Option<&str> {
        self.attrs
            .iter()
            .find(|(k, _)| k == name)
            .map(|(_, v)| v.as_str())
    }

    /// First child with this name.
    pub fn child(&self, name: &str) -> Option<&Element> {
        self.children.iter().find(|c| c.name == name)
    }

    /// All children with this name, in order.
    pub fn children_named<'a>(&'a self, name: &'a str) -> impl Iterator<Item = &'a Element> + 'a {
        self.children.iter().filter(move |c| c.name == name)
    }

    /// Plain text of a leaf (`None` for protected or empty values).
    pub fn text(&self) -> Option<&str> {
        match &self.value {
            Value::Text(t) => Some(t),
            _ => None,
        }
    }
}

/// Parse the XML of a KDBX payload. Protected values are decrypted with `stream` in
/// document order. Malformed XML, nesting beyond [`crate::limits::MAX_XML_DEPTH`], invalid
/// base64 in a protected value or a root other than `KeePassFile` give `Damaged`.
/// Characters invalid in XML 1.0 are read leniently.
pub fn parse(xml: &[u8], stream: &mut InnerStream) -> Result<Document> {
    reader::parse_with(xml, &mut |buf| stream.apply(buf))
}
