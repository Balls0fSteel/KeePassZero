//! Helpers that move XML elements into typed slots without losing any.
//!
//! The rule that makes the model lossless (D4): a child element is taken into a typed field
//! only when it has exactly the shape the field expects (a plain leaf with no attributes and
//! a value that parses, or a composite with no text) and the field is still empty. Anything
//! else, including a second copy of a known element, goes to the owner's `unknown` list
//! whole, in document order.
//!
//! Each unknown element remembers how many modelled siblings of the same name came before
//! it ([`Unknown::after`]), so the rebuild puts it back in the same place among them: the
//! order of same-named siblings (fields, entries, history versions, groups) is kept.

use std::collections::{HashMap, VecDeque};

use kpz_kdbx::secret::Text;
use kpz_kdbx::xml::{Element, Value};

use crate::time::Time;
use crate::uuid::Uuid;

pub(crate) type Attrs = Vec<(String, String)>;

/// Text of a plain leaf: no attributes, no children, not protected. `<X/>` reads as "".
pub(crate) fn plain_text(e: &Element) -> Option<&str> {
    if !e.attrs.is_empty() || !e.children.is_empty() {
        return None;
    }
    match &e.value {
        Value::None => Some(""),
        Value::Text(t) => Some(t),
        Value::Protected(_) | Value::ProtectedBytes(_) | Value::SealedText(_) => None,
    }
}

/// A composite element may hold children but no meaningful text.
pub(crate) fn is_composite(e: &Element) -> bool {
    match &e.value {
        Value::None => true,
        Value::Text(t) => t.trim().is_empty(),
        Value::Protected(_) | Value::ProtectedBytes(_) | Value::SealedText(_) => false,
    }
}

/// An element the model does not take, kept whole for the writer.
#[derive(Clone, PartialEq, Eq)]
pub struct Unknown {
    pub element: Element,
    /// How many modelled siblings with the same name came before it in the file.
    pub after: usize,
}

impl std::fmt::Debug for Unknown {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Unknown { <redacted> }")
    }
}

/// Collects the outcome of each child while an object is read: modelled (`known`) or kept
/// (`push`). Every child must go through exactly one of the two.
#[derive(Default)]
pub(crate) struct Sink {
    seen: HashMap<String, usize>,
    unknown: Vec<Unknown>,
}

impl Sink {
    pub fn known(&mut self, name: &str) {
        match self.seen.get_mut(name) {
            Some(n) => *n += 1,
            None => {
                self.seen.insert(name.to_owned(), 1);
            }
        }
    }

    pub fn push(&mut self, element: Element) {
        let after = self.seen.get(element.name.as_str()).copied().unwrap_or(0);
        self.unknown.push(Unknown { element, after });
    }

    pub fn finish(self) -> Vec<Unknown> {
        self.unknown
    }
}

/// Take `child` into `slot` if the slot is empty and the leaf parses; else keep it unknown.
pub(crate) fn put<T>(
    slot: &mut Option<T>,
    child: Element,
    sink: &mut Sink,
    parse: impl FnOnce(&str) -> Option<T>,
) {
    if slot.is_none()
        && let Some(v) = plain_text(&child).and_then(parse)
    {
        *slot = Some(v);
        sink.known(&child.name);
        return;
    }
    sink.push(child);
}

/// Take a composite `child` into `slot` if empty and it has the expected shape.
pub(crate) fn put_with<T>(
    slot: &mut Option<T>,
    child: Element,
    sink: &mut Sink,
    parse: impl FnOnce(Element) -> Result<T, Element>,
) {
    if slot.is_some() {
        sink.push(child);
        return;
    }
    let name = child.name.clone();
    match parse(child) {
        Ok(v) => {
            *slot = Some(v);
            sink.known(&name);
        }
        Err(child) => sink.push(child),
    }
}

/// Add one element of a repeated kind: modelled if `parse` accepts it, else kept.
pub(crate) fn push_with<T>(
    list: &mut Vec<T>,
    child: Element,
    sink: &mut Sink,
    parse: impl FnOnce(Element) -> Result<T, Element>,
) {
    let name = child.name.clone();
    match parse(child) {
        Ok(v) => {
            list.push(v);
            sink.known(&name);
        }
        Err(child) => sink.push(child),
    }
}

/// Strip XML whitespace (wrapped lines) and decode standard base64.
pub(crate) fn decode_base64(text: &str) -> Option<Vec<u8>> {
    use base64::Engine as _;
    let compact: zeroize::Zeroizing<String> = zeroize::Zeroizing::new(
        text.chars()
            .filter(|c| !matches!(c, ' ' | '\t' | '\r' | '\n'))
            .collect(),
    );
    base64::engine::general_purpose::STANDARD
        .decode(compact.as_bytes())
        .ok()
}

pub(crate) fn p_string(s: &str) -> Option<String> {
    Some(s.to_owned())
}

pub(crate) fn p_text(s: &str) -> Option<Text> {
    Some(Text::from(s))
}

pub(crate) fn p_uuid(s: &str) -> Option<Uuid> {
    Uuid::from_base64(s)
}

pub(crate) fn p_time(s: &str) -> Option<Time> {
    Some(Time::parse(s))
}

pub(crate) fn p_bool(s: &str) -> Option<bool> {
    let s = s.trim();
    if s.eq_ignore_ascii_case("true") {
        Some(true)
    } else if s.eq_ignore_ascii_case("false") {
        Some(false)
    } else {
        None
    }
}

/// `True`, `False` or `null` (inherit from the parent group).
pub(crate) fn p_nullable_bool(s: &str) -> Option<Option<bool>> {
    if s.trim().eq_ignore_ascii_case("null") {
        Some(None)
    } else {
        p_bool(s).map(Some)
    }
}

pub(crate) fn p_num<T: std::str::FromStr>(s: &str) -> Option<T> {
    s.trim().parse().ok()
}

// ---- writing back (used by `to_document`, the base of the M2 writer) ----

pub(crate) fn leaf(name: &str, text: impl Into<String>) -> Element {
    Element {
        name: name.to_owned(),
        attrs: Vec::new(),
        value: Value::text(text),
        children: Vec::new(),
    }
}

pub(crate) fn node(name: &str, attrs: &Attrs, children: Vec<Element>) -> Element {
    Element {
        name: name.to_owned(),
        attrs: attrs.clone(),
        value: Value::None,
        children,
    }
}

pub(crate) fn bool_text(b: bool) -> &'static str {
    if b { "True" } else { "False" }
}

/// Output list of child elements with helpers for optional leaves.
#[derive(Default)]
pub(crate) struct Out(pub Vec<Element>);

impl Out {
    pub fn text<S: AsRef<str>>(&mut self, name: &str, v: &Option<S>) {
        if let Some(v) = v {
            self.0.push(leaf(name, v.as_ref()));
        }
    }
    pub fn uuid(&mut self, name: &str, v: &Option<Uuid>) {
        if let Some(v) = v {
            self.0.push(leaf(name, v.to_base64()));
        }
    }
    pub fn time(&mut self, name: &str, v: &Option<Time>) {
        if let Some(v) = v {
            self.0.push(leaf(name, v.raw()));
        }
    }
    pub fn bool(&mut self, name: &str, v: &Option<bool>) {
        if let Some(v) = v {
            self.0.push(leaf(name, bool_text(*v)));
        }
    }
    pub fn nullable_bool(&mut self, name: &str, v: &Option<Option<bool>>) {
        if let Some(v) = v {
            self.0.push(leaf(name, v.map_or("null", bool_text)));
        }
    }
    pub fn num<T: std::fmt::Display>(&mut self, name: &str, v: &Option<T>) {
        if let Some(v) = v {
            self.0.push(leaf(name, v.to_string()));
        }
    }
    pub fn el(&mut self, e: Option<Element>) {
        if let Some(e) = e {
            self.0.push(e);
        }
    }
    /// The children: the known ones in the order written, with each unknown element put
    /// back among its same-named siblings where it was read.
    pub fn finish(self, unknown: &[Unknown]) -> Vec<Element> {
        // Per name, the indexes of its unknown elements in reading order (their `after`
        // values never decrease).
        let mut queues: HashMap<&str, VecDeque<usize>> = HashMap::new();
        for (i, u) in unknown.iter().enumerate() {
            queues.entry(u.element.name.as_str()).or_default().push_back(i);
        }
        let mut done = vec![false; unknown.len()];
        let mut written: HashMap<String, usize> = HashMap::new();
        let mut out = Vec::with_capacity(self.0.len() + unknown.len());
        for k in self.0 {
            let n = written.get(k.name.as_str()).copied().unwrap_or(0);
            if let Some(q) = queues.get_mut(k.name.as_str()) {
                while let Some(&i) = q.front() {
                    let Some(u) = unknown.get(i).filter(|u| u.after <= n) else {
                        break;
                    };
                    q.pop_front();
                    out.push(u.element.clone());
                    if let Some(d) = done.get_mut(i) {
                        *d = true;
                    }
                }
            }
            *written.entry(k.name.clone()).or_insert(0) += 1;
            out.push(k);
        }
        // The rest, in reading order: after the last same-named known element, or of names
        // the model does not know at all.
        for (u, d) in unknown.iter().zip(done) {
            if !d {
                out.push(u.element.clone());
            }
        }
        out
    }
}
