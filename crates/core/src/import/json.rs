//! JSON text whose strings are wiped when the tree is dropped.

use serde_json::Value;
use zeroize::Zeroize;

use super::ImportError;

/// A parsed document. The parser's own scratch space is not wiped.
pub(super) struct Json(Value);

impl Json {
    pub(super) fn parse(text: &[u8]) -> Result<Json, ImportError> {
        serde_json::from_slice(text)
            .map(Json)
            .map_err(|_| ImportError::Damaged)
    }
}

impl std::ops::Deref for Json {
    type Target = Value;
    fn deref(&self) -> &Value {
        &self.0
    }
}

impl Drop for Json {
    fn drop(&mut self) {
        wipe(&mut self.0);
    }
}

/// The parser limits nesting to 128 levels, so this cannot run out of stack.
fn wipe(v: &mut Value) {
    match v {
        Value::String(s) => s.zeroize(),
        Value::Array(a) => a.iter_mut().for_each(wipe),
        Value::Object(o) => o.values_mut().for_each(wipe),
        _ => {}
    }
}

/// The string at `key`, empty when there is none.
pub(super) fn text<'a>(v: &'a Value, key: &str) -> &'a str {
    v.get(key).and_then(Value::as_str).unwrap_or("")
}

/// The array at `key`, empty when there is none.
pub(super) fn list<'a>(v: &'a Value, key: &str) -> &'a [Value] {
    v.get(key).and_then(Value::as_array).map_or(&[], Vec::as_slice)
}

/// `cardholderName` as `Cardholder name`.
pub(super) fn words(key: &str) -> String {
    let mut out = String::new();
    for c in key.chars() {
        if out.is_empty() {
            out.extend(c.to_uppercase());
        } else if c.is_ascii_uppercase() {
            out.push(' ');
            out.push(c.to_ascii_lowercase());
        } else {
            out.push(c);
        }
    }
    out
}
