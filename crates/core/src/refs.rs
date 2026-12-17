//! Field references and placeholders (M3, KDBX.md "Conventions").
//!
//! Values are stored unresolved; these functions resolve them for display, copy and
//! AutoFill. Syntax comes from KeePass's public help pages only (D5).
//!
//! # Supported
//!
//! - `{REF:<F>@<S>:<text>}`: `F` is the wanted field (`T` title, `U` user name, `P`
//!   password, `A` URL, `N` notes, `I` UUID as 32 hex digits). `S` is the field searched
//!   (the same letters, and `O` for the values of custom fields). The first entry in
//!   document order whose field contains `<text>` (case and diacritics folded, as in
//!   search) is used; `I` needs the exact UUID. The recycle bin and history are not
//!   searched.
//! - `{TITLE}`, `{USERNAME}`, `{URL}`, `{PASSWORD}`, `{NOTES}`, `{UUID}`, `{S:<name>}`.
//! - `{URL:RMVSCM}`, `{URL:SCM}`, `{URL:HOST}`, `{URL:PORT}`, `{URL:PATH}`,
//!   `{URL:QUERY}`, `{URL:USERINFO}`, `{URL:USERNAME}`, `{URL:PASSWORD}`. The URL is split
//!   leniently: a missing scheme is fine, `[v6]:port` hosts work, nothing is looked up.
//!   `PORT` is the port written in the URL, empty when there is none. `QUERY` includes the
//!   leading `?`; a `#fragment` belongs to no part.
//! - `{GROUP}`, `{GROUP_PATH}` (names from the root group down, joined by `/`),
//!   `{GROUP_NOTES}`, `{DB_NAME}` (the database name from the metadata: the model knows no
//!   file name).
//!
//! Placeholder names are case-insensitive. Anything else, in particular environment
//! variables, `{CMD:...}`, regular-expression replacement, date and time, and auto-type key
//! codes, is left exactly as written: resolving never does I/O.
//!
//! # Limits
//!
//! A resolved value is resolved again, up to [`MAX_DEPTH`] levels. A reference to a field
//! that is already being resolved (a cycle), a token past the depth limit, and a token
//! that would grow the result past [`MAX_OUTPUT`] bytes stay as written. The limit is checked
//! on every write, so a huge field referenced many times costs little; a referenced field
//! longer than the limit is not opened. The text of the field being resolved is kept whole.

use kpz_kdbx::secret::SecretString;
use zeroize::Zeroizing;

use crate::model::Entry;
use crate::search::fold_into;
use crate::uuid::Uuid;
use crate::vault::Vault;

/// Levels of nested resolution.
pub const MAX_DEPTH: usize = 10;
/// The largest result in bytes. Resolution that would exceed it leaves tokens unresolved.
pub const MAX_OUTPUT: usize = 1024 * 1024;
/// The most tokens one call resolves. Bounds the work a hostile file can cause (fields that
/// reference each other many times over stay within the depth limit but multiply); tokens
/// past the budget are left as written.
pub const MAX_TOKENS: usize = 1024;

const TITLE: &str = "Title";
const USER: &str = "UserName";
const PASSWORD: &str = "Password";
const URL: &str = "URL";
const NOTES: &str = "Notes";

impl Vault {
    /// The value of `field` of `entry` with references and placeholders resolved. `None`
    /// when the entry or field does not exist. The result may hold a secret.
    pub fn resolve(&self, entry: &Uuid, field: &str) -> Option<SecretString> {
        let e = self.entry(entry)?;
        let raw = e.field(field)?.reveal();
        let mut r = Resolver::new(self);
        r.stack.push((addr(e), field.to_ascii_lowercase()));
        r.expand(e, raw.as_str(), 0);
        Some(r.finish())
    }

    /// `text` with references and placeholders resolved in the context of `entry`.
    pub fn resolve_text(&self, entry: &Entry, text: &str) -> SecretString {
        let mut r = Resolver::new(self);
        r.expand(entry, text, 0);
        r.finish()
    }
}

/// Whether `text` contains something [`Vault::resolve_text`] would replace (a reference or
/// a known placeholder). Lets the UI mark a field as computed.
pub fn has_references(text: &str) -> bool {
    let mut rest = text;
    while let Some(open) = rest.find('{') {
        let after = rest.get(open + 1..).unwrap_or("");
        let Some(close) = after.find('}') else {
            return false;
        };
        let token = after.get(..close).unwrap_or("");
        if let Some(inner) = token.rfind('{') {
            rest = after.get(inner..).unwrap_or("");
            continue;
        }
        if parse_token(token).is_some() {
            return true;
        }
        rest = after;
    }
    false
}

// ------------------------------------------------------------------ tokens

#[derive(Clone, Copy, PartialEq, Eq)]
enum UrlPart {
    RemoveScheme,
    Scheme,
    Host,
    Port,
    Path,
    Query,
    UserInfo,
    UserName,
    Password,
}

enum Token<'a> {
    /// A standard field of the entry.
    Field(&'static str),
    Uuid,
    Custom(&'a str),
    Url(UrlPart),
    Group,
    GroupPath,
    GroupNotes,
    DbName,
    Ref {
        want: u8,
        search: u8,
        text: &'a str,
    },
}

fn parse_token(token: &str) -> Option<Token<'_>> {
    if let Some(rest) = token
        .get(..2)
        .filter(|p| p.eq_ignore_ascii_case("s:"))
        .and(token.get(2..))
    {
        return (!rest.is_empty()).then_some(Token::Custom(rest));
    }
    if let Some(rest) = token
        .get(..4)
        .filter(|p| p.eq_ignore_ascii_case("ref:"))
        .and(token.get(4..))
    {
        let b = rest.as_bytes();
        let (w, at, s, colon) = (*b.first()?, *b.get(1)?, *b.get(2)?, *b.get(3)?);
        let (w, s) = (w.to_ascii_uppercase(), s.to_ascii_uppercase());
        if at != b'@' || colon != b':' || !b"TUPANI".contains(&w) || !b"TUPANIO".contains(&s) {
            return None;
        }
        let text = rest.get(4..)?;
        return (!text.is_empty()).then_some(Token::Ref {
            want: w,
            search: s,
            text,
        });
    }
    // Compared in place: the token can be part of a password, so no copy of it is made.
    let names: [(&str, Token<'static>); 19] = [
        ("TITLE", Token::Field(TITLE)),
        ("USERNAME", Token::Field(USER)),
        ("URL", Token::Field(URL)),
        ("PASSWORD", Token::Field(PASSWORD)),
        ("NOTES", Token::Field(NOTES)),
        ("UUID", Token::Uuid),
        ("GROUP", Token::Group),
        ("GROUP_PATH", Token::GroupPath),
        ("GROUP_NOTES", Token::GroupNotes),
        ("DB_NAME", Token::DbName),
        ("URL:RMVSCM", Token::Url(UrlPart::RemoveScheme)),
        ("URL:SCM", Token::Url(UrlPart::Scheme)),
        ("URL:HOST", Token::Url(UrlPart::Host)),
        ("URL:PORT", Token::Url(UrlPart::Port)),
        ("URL:PATH", Token::Url(UrlPart::Path)),
        ("URL:QUERY", Token::Url(UrlPart::Query)),
        ("URL:USERINFO", Token::Url(UrlPart::UserInfo)),
        ("URL:USERNAME", Token::Url(UrlPart::UserName)),
        ("URL:PASSWORD", Token::Url(UrlPart::Password)),
    ];
    names
        .into_iter()
        .find(|(n, _)| token.eq_ignore_ascii_case(n))
        .map(|(_, t)| t)
}

fn field_name(letter: u8) -> Option<&'static str> {
    Some(match letter {
        b'T' => TITLE,
        b'U' => USER,
        b'P' => PASSWORD,
        b'A' => URL,
        b'N' => NOTES,
        _ => return None,
    })
}

// ------------------------------------------------------------------ the output buffer

/// A growing string that wipes every buffer it leaves behind.
struct SecBuf {
    buf: Zeroizing<String>,
    /// Set when a checked write would pass [`MAX_OUTPUT`] (the write is not made).
    overflow: bool,
}

impl SecBuf {
    fn new() -> Self {
        SecBuf {
            buf: Zeroizing::new(String::new()),
            overflow: false,
        }
    }

    fn len(&self) -> usize {
        self.buf.len()
    }

    fn push_str(&mut self, s: &str) {
        let need = self.buf.len().saturating_add(s.len());
        if need > self.buf.capacity() {
            let cap = need.max(self.buf.capacity().saturating_mul(2)).max(64);
            let mut bigger = Zeroizing::new(String::with_capacity(cap));
            bigger.push_str(&self.buf);
            self.buf = bigger; // the old buffer is wiped as it drops
        }
        self.buf.push_str(s);
    }

    /// Append unless the result would pass [`MAX_OUTPUT`]; then flag the overflow.
    fn push_checked(&mut self, s: &str) -> bool {
        if self.overflow || self.buf.len().saturating_add(s.len()) > MAX_OUTPUT {
            self.overflow = true;
            return false;
        }
        self.push_str(s);
        true
    }

    fn truncate(&mut self, len: usize) {
        self.buf.truncate(len);
    }

    fn take(&mut self) -> String {
        std::mem::take(&mut *self.buf)
    }
}

/// The address of an entry in the vault: identifies it even when UUIDs repeat or are nil.
fn addr(e: &Entry) -> usize {
    std::ptr::from_ref(e) as usize
}

// ------------------------------------------------------------------ resolving

struct Resolver<'v> {
    vault: &'v Vault,
    out: SecBuf,
    /// Fields being resolved: (address of the entry, lowercase field name).
    stack: Vec<(usize, String)>,
    /// Tokens this call may still resolve ([`MAX_TOKENS`]).
    budget: usize,
}

impl<'v> Resolver<'v> {
    fn new(vault: &'v Vault) -> Self {
        Resolver {
            vault,
            out: SecBuf::new(),
            stack: Vec::new(),
            budget: MAX_TOKENS,
        }
    }

    fn finish(mut self) -> SecretString {
        SecretString::new(self.out.take())
    }

    /// Write `piece`. Text of the call's own input (`lit`, depth 0) is never refused; all
    /// else stops at [`MAX_OUTPUT`]. `false`: the limit was hit, stop expanding.
    fn put(&mut self, piece: &str, lit: bool) -> bool {
        if lit {
            self.out.push_str(piece);
            true
        } else {
            self.out.push_checked(piece)
        }
    }

    /// Append `text` to the output with its tokens resolved in the context of `ctx`.
    /// Below depth 0 it stops as soon as the output limit is hit (`out.overflow`); the
    /// caller that went down undoes its part.
    fn expand(&mut self, ctx: &'v Entry, text: &str, depth: usize) {
        let lit = depth == 0;
        let mut rest = text;
        while let Some(open) = rest.find('{') {
            if !self.put(rest.get(..open).unwrap_or(""), lit) {
                return;
            }
            let after = rest.get(open + 1..).unwrap_or("");
            let Some(close) = after.find('}') else {
                self.put(rest.get(open..).unwrap_or(""), lit);
                return;
            };
            let token = after.get(..close).unwrap_or("");
            if let Some(inner) = token.rfind('{') {
                // The first brace cannot start a token: keep the text up to the last one.
                if !self.put(rest.get(open..open + 1 + inner).unwrap_or(""), lit) {
                    return;
                }
                rest = after.get(inner..).unwrap_or("");
                continue;
            }
            let handled = depth < MAX_DEPTH && self.token(ctx, token, depth);
            if !handled && !(self.put("{", lit) && self.put(token, lit) && self.put("}", lit)) {
                return;
            }
            rest = after.get(close + 1..).unwrap_or("");
        }
        self.put(rest, lit);
    }

    /// Resolve one token and append the value. `false`: leave the token as written.
    fn token(&mut self, ctx: &'v Entry, token: &str, depth: usize) -> bool {
        let Some(t) = parse_token(token) else { return false };
        let Some(left) = self.budget.checked_sub(1) else {
            return false;
        };
        self.budget = left;
        match t {
            Token::Field(name) => self.entry_field(ctx, name, depth),
            Token::Custom(name) => {
                let key = ctx
                    .fields
                    .iter()
                    .find(|f| f.key == name)
                    .or_else(|| ctx.fields.iter().find(|f| f.key.eq_ignore_ascii_case(name)))
                    .map(|f| f.key.as_str());
                match key {
                    Some(k) => self.entry_field(ctx, k, depth),
                    // A missing custom field is empty, as in KeePass.
                    None => true,
                }
            }
            Token::Uuid => self.append_final(&uuid_hex(&ctx.id())),
            Token::Url(part) => {
                let Some(url) = self.field_value(ctx, URL, depth) else {
                    return false;
                };
                let v = url_part(url.as_str(), part);
                self.append_final(v)
            }
            Token::Group | Token::GroupPath | Token::GroupNotes => {
                let item = self
                    .vault
                    .entries(true)
                    .into_iter()
                    .find(|i| std::ptr::eq(i.entry, ctx));
                let Some(item) = item else { return false };
                match t {
                    Token::Group => self.append_final(item.group.name()),
                    Token::GroupPath => self.append_final(&item.path.join("/")),
                    _ => self.append_final(item.group.notes.as_deref().unwrap_or("")),
                }
            }
            Token::DbName => {
                let name = self.vault.meta().database_name.as_deref().unwrap_or("");
                self.append_final(name)
            }
            Token::Ref { want, search, text } => {
                let Some(target) = self.find(search, text) else {
                    return false;
                };
                if want == b'I' {
                    return self.append_final(&uuid_hex(&target.id()));
                }
                match field_name(want) {
                    Some(name) => self.entry_field(target, name, depth),
                    None => false,
                }
            }
        }
    }

    /// The raw value of a field of `e`, resolved in turn, appended. `false` for a cycle or
    /// when the result would be too large (the output is left as it was).
    fn entry_field(&mut self, e: &'v Entry, name: &str, depth: usize) -> bool {
        let key = (addr(e), name.to_ascii_lowercase());
        if self.stack.contains(&key) || too_long(e, name) {
            return false;
        }
        let raw = e.field(name).map(|f| f.reveal()).unwrap_or_default();
        // Resolve into the same buffer; undo if the size limit is hit.
        let mark = self.out.len();
        self.stack.push(key);
        self.expand(e, raw.as_str(), depth + 1);
        self.stack.pop();
        if self.out.overflow {
            self.out.overflow = false;
            self.out.truncate(mark);
            return false;
        }
        true
    }

    /// The fully resolved value of a field (for URL parts), without touching the output.
    fn field_value(&mut self, e: &'v Entry, name: &str, depth: usize) -> Option<SecretString> {
        let key = (addr(e), name.to_ascii_lowercase());
        if self.stack.contains(&key) || too_long(e, name) {
            return None;
        }
        let mut inner = Resolver {
            vault: self.vault,
            out: SecBuf::new(),
            stack: std::mem::take(&mut self.stack),
            budget: self.budget,
        };
        let raw = e.field(name).map(|f| f.reveal()).unwrap_or_default();
        inner.stack.push(key);
        inner.expand(e, raw.as_str(), depth + 1);
        inner.stack.pop();
        let result = (!inner.out.overflow).then(|| SecretString::new(inner.out.take()));
        self.stack = std::mem::take(&mut inner.stack);
        self.budget = inner.budget;
        result
    }

    /// Append a value that is not resolved again.
    fn append_final(&mut self, s: &str) -> bool {
        if self.out.len().saturating_add(s.len()) > MAX_OUTPUT {
            return false;
        }
        self.out.push_str(s);
        true
    }

    /// The first current entry (recycle bin excluded) whose `search` field matches.
    fn find(&self, search: u8, text: &str) -> Option<&'v Entry> {
        let items = self.vault.entries(false);
        if search == b'I' {
            let id = Uuid::from_hex(text.trim())?;
            return items.into_iter().map(|i| i.entry).find(|e| e.uuid == Some(id));
        }
        let mut needle = Zeroizing::new(String::with_capacity(text.len().saturating_mul(2)));
        fold_into(text, &mut needle);
        if needle.is_empty() {
            return None; // only combining marks: matches nothing
        }
        let mut buf = Zeroizing::new(String::new());
        for item in items {
            let e = item.entry;
            let hit = if search == b'O' {
                e.fields
                    .iter()
                    .filter(|f| ![TITLE, USER, PASSWORD, URL, NOTES].contains(&f.key.as_str()))
                    .any(|f| folded_contains(f.reveal().as_str(), &needle, &mut buf))
            } else {
                field_name(search)
                    .and_then(|n| e.field(n))
                    .is_some_and(|f| folded_contains(f.reveal().as_str(), &needle, &mut buf))
            };
            if hit {
                return Some(e);
            }
        }
        None
    }
}

/// Folds `hay` into `buf` (wiped afterwards, `hay` can be a password) and looks for `needle`.
fn folded_contains(hay: &str, needle: &str, buf: &mut Zeroizing<String>) -> bool {
    use zeroize::Zeroize;
    buf.zeroize();
    // Reserve the worst case first so that the buffer never moves while it holds text.
    let need = hay.len().saturating_mul(2);
    if buf.capacity() < need {
        **buf = String::with_capacity(need);
    }
    fold_into(hay, buf);
    let hit = buf.contains(needle);
    buf.zeroize();
    hit
}

/// Whether a nested field is longer than any result may be (it is not opened).
fn too_long(e: &Entry, name: &str) -> bool {
    e.field(name).is_some_and(|f| f.len() > MAX_OUTPUT)
}

fn uuid_hex(id: &Uuid) -> String {
    use std::fmt::Write as _;
    let mut s = String::with_capacity(32);
    for b in id.0 {
        let _ = write!(s, "{b:02X}");
    }
    s
}

// ------------------------------------------------------------------ URL parts

fn is_scheme(s: &str) -> bool {
    let mut chars = s.chars();
    chars.next().is_some_and(|c| c.is_ascii_alphabetic())
        && chars.all(|c| c.is_ascii_alphanumeric() || matches!(c, '+' | '-' | '.'))
}

/// One part of `url`, split leniently. Missing parts are empty.
fn url_part(url: &str, part: UrlPart) -> &str {
    let (scheme, rest) = match url.split_once("://") {
        Some((s, r)) if is_scheme(s) => (s, r),
        _ => ("", url),
    };
    if part == UrlPart::Scheme {
        return scheme;
    }
    if part == UrlPart::RemoveScheme {
        return rest;
    }
    let auth_end = rest.find(['/', '?', '#']).unwrap_or(rest.len());
    let (authority, tail) = rest.split_at(auth_end);
    let (userinfo, hostport) = match authority.rsplit_once('@') {
        Some((u, h)) => (u, h),
        None => ("", authority),
    };
    match part {
        UrlPart::UserInfo => return userinfo,
        UrlPart::UserName => return userinfo.split_once(':').map_or(userinfo, |(u, _)| u),
        UrlPart::Password => return userinfo.split_once(':').map_or("", |(_, p)| p),
        UrlPart::Host | UrlPart::Port => {
            let (host, port) = if hostport.starts_with('[') {
                match hostport.find(']') {
                    Some(i) => {
                        let (h, p) = hostport.split_at(i + 1);
                        (h, p.strip_prefix(':').unwrap_or(""))
                    }
                    None => (hostport, ""),
                }
            } else {
                match hostport.rsplit_once(':') {
                    Some((h, p)) if p.bytes().all(|b| b.is_ascii_digit()) => (h, p),
                    _ => (hostport, ""),
                }
            };
            return if part == UrlPart::Host { host } else { port };
        }
        _ => {}
    }
    let tail = tail.split('#').next().unwrap_or("");
    let (path, query) = match tail.find('?') {
        Some(i) => tail.split_at(i),
        None => (tail, ""),
    };
    if part == UrlPart::Path { path } else { query }
}
