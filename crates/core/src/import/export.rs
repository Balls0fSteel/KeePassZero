//! CSV export: readable by spreadsheets and by most password managers, and **not
//! encrypted**. The apps warn before they write one.

use zeroize::Zeroizing;

use crate::model::Entry;
use crate::otp;
use crate::time::Time;
use crate::vault::Vault;

/// The columns, named as KeePassXC names them, so that it and others recognize them.
const HEADER: &str = "Group,Title,Username,Password,URL,Notes,TOTP,Tags,Last Modified,Created\r\n";

impl Vault {
    /// Every entry outside the recycle bin as CSV (UTF-8, RFC 4180). References to other
    /// entries are resolved. Custom fields, attachments, passkeys, icons and history have no
    /// column and are left out.
    pub fn export_csv(&self) -> Zeroizing<Vec<u8>> {
        let items = self.entries(false);
        // Room for everything at once: a buffer that grows leaves copies behind.
        let bytes: usize = items
            .iter()
            .map(|i| 2 * i.entry.fields.iter().map(|f| f.len() + 64).sum::<usize>() + 512)
            .sum();
        let mut out = Zeroizing::new(Vec::with_capacity(HEADER.len() + bytes));
        out.extend_from_slice(HEADER.as_bytes());
        for item in &items {
            let e = item.entry;
            cell(&mut out, &item.path.join("/"));
            for name in ["Title", "UserName", "Password", "URL", "Notes"] {
                out.push(b',');
                let raw = e.field(name).map(|f| f.reveal()).unwrap_or_default();
                cell(&mut out, self.resolve_text(e, raw.as_str()).as_str());
            }
            out.push(b',');
            if let Ok(Some(settings)) = otp::settings_of(e) {
                cell(&mut out, otp::to_uri(&settings).as_str());
            }
            out.push(b',');
            cell(&mut out, &e.tags().join(";"));
            for time in [
                times(e, |t| &t.last_modification_time),
                times(e, |t| &t.creation_time),
            ] {
                out.push(b',');
                cell(&mut out, &time);
            }
            out.extend_from_slice(b"\r\n");
        }
        out
    }
}

fn times(e: &Entry, get: fn(&crate::model::Times) -> &Option<Time>) -> String {
    e.times
        .as_ref()
        .and_then(|t| get(t).as_ref())
        .and_then(Time::value)
        .map(|t| t.to_rfc3339())
        .unwrap_or_default()
}

/// Always quoted: spaces at the ends and empty values survive every reader.
fn cell(out: &mut Vec<u8>, text: &str) {
    out.push(b'"');
    for b in text.bytes() {
        if b == b'"' {
            out.push(b'"');
        }
        out.push(b);
    }
    out.push(b'"');
}
