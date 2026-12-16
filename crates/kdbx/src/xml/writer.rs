//! Serializing the element tree back to KDBX XML (D4).

use crate::crypto::inner_stream::InnerStream;
use crate::error::Result;
use crate::xml::Document;
use zeroize::Zeroizing;

/// Write `doc` as UTF-8 XML with the standard declaration. Protected values are XORed with
/// `stream` in document order and written as base64 with `Protected="True"`.
pub fn write(doc: &Document, stream: &mut InnerStream) -> Result<Zeroizing<Vec<u8>>> {
    let _ = (doc, stream);
    unimplemented!("M2 XML writer")
}
