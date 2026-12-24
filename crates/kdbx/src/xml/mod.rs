//! The KDBX XML document as a lossless element tree (D4).
//!
//! Every element and attribute is kept, in order, whether or not the model understands it;
//! the M2 writer serializes this tree back. Protected values are decrypted with the inner
//! stream while parsing, in document order, and at once sealed under a session key
//! ([`Value::Protected`], D12): no protected value is held as plaintext in the tree. Other
//! text is held in [`Text`], wiped on drop.

const ROOT: &str = "KeePassFile";

// XML 1.0 Fifth Edition, productions 4, 4a and 5. Preserve non-ASCII and
// namespace-qualified extension names without normalizing the original text.
fn valid_name(name: &str) -> bool {
    fn start(c: char) -> bool {
        matches!(c as u32, 0x3a | 0x41..=0x5a | 0x5f | 0x61..=0x7a |
            0xc0..=0xd6 | 0xd8..=0xf6 | 0xf8..=0x2ff | 0x370..=0x37d |
            0x37f..=0x1fff | 0x200c..=0x200d | 0x2070..=0x218f |
            0x2c00..=0x2fef | 0x3001..=0xd7ff | 0xf900..=0xfdcf |
            0xfdf0..=0xfffd | 0x10000..=0xeffff)
    }
    let mut chars = name.chars();
    chars.next().is_some_and(start)
        && chars.all(|c| {
            start(c) || matches!(c as u32, 0x2d | 0x2e | 0x30..=0x39 | 0xb7 | 0x300..=0x36f | 0x203f..=0x2040)
        })
}

mod reader;
mod writer;

pub use writer::{write, xml_char};

use crate::budget::MemoryBudget;
use crate::crypto::inner_stream::InnerStream;
use crate::error::Result;
use crate::secret::{Sealed, SessionKey, Text};

/// Equality compares the trees ([`Value`] equality: what would be written).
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
///
/// Equality means "written the same": [`Value::Text`] and [`Value::SealedText`] with the
/// same text are equal; sealed values compare by plaintext whatever key they are under.
#[derive(Clone, Default)]
pub enum Value {
    /// No text (an empty element, or an element with children).
    #[default]
    None,
    /// Plain text, wiped on drop.
    Text(Text),
    /// A value written with `Protected="True"`: base64 in the file, unmasked and sealed
    /// here (UTF-8 text). The `Protected` attribute stays in `attrs` so the writer
    /// re-protects it.
    Protected(Sealed),
    /// A protected value whose decrypted bytes are not UTF-8: a protected binary in
    /// `Meta/Binaries` of KDBX 3.1. Kept as bytes so nothing is lost.
    ProtectedBytes(Sealed),
    /// Text that the file stores unprotected but that is held sealed in memory: the value
    /// of a field named like a secret (a password saved unprotected by another app). The
    /// reader never produces it; the writer writes it as plain text (or protected, when
    /// the element carries `Protected="True"`).
    SealedText(Sealed),
}

impl Value {
    /// Plain text (`None` when empty).
    pub fn text(s: impl Into<String>) -> Value {
        let s = s.into();
        if s.is_empty() {
            Value::None
        } else {
            Value::Text(Text::new(s))
        }
    }

    /// A protected text value sealed under `key`.
    pub fn protected(key: &SessionKey, plain: &str) -> Value {
        Value::Protected(Sealed::text(key, plain))
    }

    /// The sealed value, if this is one of the sealed kinds.
    pub fn sealed(&self) -> Option<&Sealed> {
        match self {
            Value::Protected(s) | Value::ProtectedBytes(s) | Value::SealedText(s) => Some(s),
            Value::None | Value::Text(_) => None,
        }
    }

    /// Byte length of the value (sealed values are not opened).
    pub fn len(&self) -> usize {
        match self {
            Value::None => 0,
            Value::Text(t) => t.len(),
            Value::Protected(s) | Value::ProtectedBytes(s) | Value::SealedText(s) => s.len(),
        }
    }

    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    /// Re-seal a sealed value under `key` (a no-op when it already is).
    pub fn reseal(&mut self, key: &SessionKey) {
        match self {
            Value::Protected(s) | Value::ProtectedBytes(s) | Value::SealedText(s) => {
                if !s.key().same(key) {
                    *s = s.reseal(key);
                }
            }
            Value::None | Value::Text(_) => {}
        }
    }
}

impl PartialEq for Value {
    fn eq(&self, other: &Value) -> bool {
        match (self, other) {
            (Value::None, Value::None) => true,
            (Value::Text(a), Value::Text(b)) => a == b,
            (Value::Protected(a), Value::Protected(b))
            | (Value::ProtectedBytes(a), Value::ProtectedBytes(b))
            | (Value::SealedText(a), Value::SealedText(b)) => a == b,
            (Value::Text(t), Value::SealedText(s)) | (Value::SealedText(s), Value::Text(t)) => {
                t.len() == s.len() && *s.open() == *t.as_bytes()
            }
            _ => false,
        }
    }
}

impl Eq for Value {}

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
            Value::SealedText(_) => f.write_str("SealedText(<redacted>)"),
        }
    }
}

/// Fixed cost charged per element beyond its strings: the struct, the vectors' headers and
/// allocator overhead.
const ELEMENT_OVERHEAD: usize = 256;

impl Document {
    /// Estimated bytes the tree holds ([`Element::own_bytes`] summed, visited without
    /// recursion).
    pub fn approx_bytes(&self) -> usize {
        let mut total = 0usize;
        let mut todo = vec![&self.root];
        while let Some(e) = todo.pop() {
            total = total.saturating_add(e.own_bytes());
            todo.extend(e.children.iter());
        }
        total
    }
}

impl Element {
    /// Estimated bytes this element holds, children not counted: a fixed overhead, the
    /// name, the attributes and the value.
    pub fn own_bytes(&self) -> usize {
        let attrs: usize = self.attrs.iter().map(|(k, v)| k.len() + v.len() + 48).sum();
        ELEMENT_OVERHEAD + self.name.len() + attrs + self.value.len()
    }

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

    /// Plain text of a leaf (`None` for protected, sealed or empty values).
    pub fn text(&self) -> Option<&str> {
        match &self.value {
            Value::Text(t) => Some(t),
            _ => None,
        }
    }

    /// Re-seal every sealed value in this element and below under `key`.
    pub fn reseal(&mut self, key: &SessionKey) {
        let mut todo = vec![self];
        while let Some(e) = todo.pop() {
            e.value.reseal(key);
            todo.extend(e.children.iter_mut());
        }
    }

    /// Call `f` for every value in this element and below, depth-first.
    pub fn for_each_value(&self, f: &mut dyn FnMut(&Value)) {
        let mut todo = vec![self];
        while let Some(e) = todo.pop() {
            f(&e.value);
            // Reversed, so the pops come in document order.
            todo.extend(e.children.iter().rev());
        }
    }
}

/// Parse the XML of a KDBX payload. Protected values are decrypted with `stream` in
/// document order and sealed under a new [`SessionKey`] (the same one for the whole
/// document). Malformed XML, nesting beyond [`crate::limits::MAX_XML_DEPTH`], invalid
/// base64 in a protected value or a root other than `KeePassFile` give `Damaged`.
/// Characters invalid in XML 1.0 are read leniently.
pub fn parse(xml: &[u8], stream: &mut InnerStream) -> Result<Document> {
    let key = SessionKey::new()?;
    parse_sealed(xml, stream, &key)
}

/// [`parse`], sealing protected values under `key`.
pub fn parse_sealed(xml: &[u8], stream: &mut InnerStream, key: &SessionKey) -> Result<Document> {
    parse_budgeted(xml, stream, key, &mut MemoryBudget::default())
}

/// [`parse_sealed`] charging the tree it builds (names, attributes, text and a fixed cost
/// per element) to `budget`: `LimitExceeded("memory")` once it runs out.
pub fn parse_budgeted(
    xml: &[u8],
    stream: &mut InnerStream,
    key: &SessionKey,
    budget: &mut MemoryBudget,
) -> Result<Document> {
    reader::parse_with(xml, &mut |buf| stream.apply(buf), key, budget)
}
