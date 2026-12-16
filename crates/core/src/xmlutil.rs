//! Helpers that move XML elements into typed slots without losing any.
//!
//! The rule that makes the model lossless (D4): a child element is taken into a typed field
//! only when it has exactly the shape the field expects (a plain leaf with no attributes and
//! a value that parses, or a composite with no text) and the field is still empty. Anything
//! else, including a second copy of a known element, goes to the owner's `unknown` list
//! whole, in document order.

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
        Value::Protected(_) | Value::ProtectedBytes(_) => None,
    }
}

/// A composite element may hold children but no meaningful text.
pub(crate) fn is_composite(e: &Element) -> bool {
    match &e.value {
        Value::None => true,
        Value::Text(t) => t.trim().is_empty(),
        Value::Protected(_) | Value::ProtectedBytes(_) => false,
    }
}

/// Take `child` into `slot` if the slot is empty and the leaf parses; else keep it unknown.
pub(crate) fn put<T>(
    slot: &mut Option<T>,
    child: Element,
    unknown: &mut Vec<Element>,
    parse: impl FnOnce(&str) -> Option<T>,
) {
    if slot.is_none()
        && let Some(v) = plain_text(&child).and_then(parse)
    {
        *slot = Some(v);
        return;
    }
    unknown.push(child);
}

/// Take a composite `child` into `slot` if empty and it has the expected shape.
pub(crate) fn put_with<T>(
    slot: &mut Option<T>,
    child: Element,
    unknown: &mut Vec<Element>,
    parse: impl FnOnce(Element) -> Result<T, Element>,
) {
    if slot.is_some() {
        unknown.push(child);
        return;
    }
    match parse(child) {
        Ok(v) => *slot = Some(v),
        Err(child) => unknown.push(child),
    }
}

pub(crate) fn p_string(s: &str) -> Option<String> {
    Some(s.to_owned())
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
    let text = text.into();
    Element {
        name: name.to_owned(),
        attrs: Vec::new(),
        value: if text.is_empty() {
            Value::None
        } else {
            Value::Text(text)
        },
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
    pub fn text(&mut self, name: &str, v: &Option<String>) {
        if let Some(v) = v {
            self.0.push(leaf(name, v.clone()));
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
    pub fn unknown(&mut self, unknown: &[Element]) {
        self.0.extend(unknown.iter().cloned());
    }
}
