//! Search (M3): the as-you-type search of UX.md over one vault.
//!
//! Matches title, user name, URL, notes, tags, custom field names and the values of fields
//! that are not sensitive; sensitive values only when [`SearchOptions::include_protected`]
//! says so. Query syntax: words (all must match), `"quoted phrases"`, field prefixes
//! (`title:`, `user:`/`username:`, `url:`, `notes:`, `tag:`; whitespace after the colon is
//! allowed), and `-` to exclude a term
//! (`-word`, `-title:word`, `-"a phrase"`). A token with an unknown prefix is a plain term.
//!
//! # Folding
//!
//! Case and diacritics are folded without extra dependencies: each character is lowercased
//! with `char::to_lowercase`, combining marks (U+0300 to U+036F) are dropped, and the
//! letters of Latin-1 Supplement and Latin Extended-A map to their plain Latin letters by a
//! small table (`é` to `e`, `ø` to `o`, `æ` to `ae`, `œ` to `oe`, `ĳ` to `ij`). So `cafe`
//! finds `Café`. Limits: no other scripts or Latin Extended-B and later, and `ß`, `ð` and
//! `þ` stay as they are (`strasse` does not find `Straße`). Matching is by substring on
//! the folded text, except `tag:` which compares whole tags.
//!
//! The vault has no clock (D6): expiry is judged against [`SearchOptions::now`].

use kpz_kdbx::secret::SecretString;
use zeroize::{Zeroize, Zeroizing};

use crate::model::{Entry, Field};
use crate::snapshot::EntrySnapshot;
use crate::time::Timestamp;
use crate::uuid::Uuid;
use crate::vault::{EntryItem, Vault};

/// The folding buffer: plaintext of titles, notes and the like passes through it, so it is
/// wiped before each use and on drop, and never grows while it holds text (see [`refold`]).
type Buf = Zeroizing<String>;

/// What a search looks at.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct SearchOptions {
    /// Also match the values of sensitive fields (protected or named like a secret).
    pub include_protected: bool,
    /// Also return entries inside the recycle bin.
    pub include_recycle_bin: bool,
    /// Leave out entries that have expired (they are returned by default).
    pub exclude_expired: bool,
    /// The current time, for `exclude_expired`. With `None` no entry counts as expired.
    pub now: Option<Timestamp>,
    /// Only entries of this group (the first group with this UUID). Entries of the recycle
    /// bin are included when the group is the bin or inside it, whatever
    /// `include_recycle_bin` says. An unknown UUID matches nothing.
    pub group: Option<Uuid>,
    /// With `group`: also the entries of its subgroups, at any depth.
    pub include_subgroups: bool,
    /// Only entries with this tag (whole tag; case and diacritics folded, as `tag:`).
    pub tag: Option<String>,
    /// Only entries with one-time-code settings ([`crate::otp::has_otp`]).
    pub has_otp: bool,
    /// Only entries with a passkey ([`crate::snapshot::has_passkey`]).
    pub has_passkey: bool,
    /// Only entries that expire at or before this time (expired ones included).
    pub expires_before: Option<Timestamp>,
}

/// The field a term is restricted to.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Scope {
    Any,
    Title,
    User,
    Url,
    Notes,
    Tag,
}

#[derive(Clone)]
struct Term {
    scope: Scope,
    negated: bool,
    /// Folded text. Wiped on drop: it is what the user typed.
    text: Zeroizing<String>,
}

/// A parsed search query. `Debug` shows only the number of terms: the text is what the
/// user typed and may be part of a secret.
#[derive(Clone)]
pub struct Query {
    terms: Vec<Term>,
}

impl std::fmt::Debug for Query {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "Query({} terms)", self.terms.len())
    }
}

impl Query {
    /// Parse the text of a search field. Never fails; an empty text gives an empty query.
    pub fn parse(text: &str) -> Query {
        let mut terms = Vec::new();
        let mut rest = text;
        loop {
            rest = rest.trim_start();
            if rest.is_empty() {
                break;
            }
            let mut negated = false;
            if let Some(after) = rest.strip_prefix('-')
                && after.chars().next().is_some_and(|c| !c.is_whitespace())
            {
                negated = true;
                rest = after;
            }
            let mut scope = Scope::Any;
            if let Some((word, after)) = rest.split_once(':')
                && let Some(s) = prefix_scope(word)
            {
                scope = s;
                // `title: foo` is `title:foo`; a prefix at the very end is ignored.
                rest = after.trim_start();
            }
            let raw;
            if let Some(after) = rest.strip_prefix('"') {
                let (inner, tail) = after.split_once('"').unwrap_or((after, ""));
                raw = inner;
                rest = tail;
            } else {
                let end = rest.find(char::is_whitespace).unwrap_or(rest.len());
                let (word, tail) = rest.split_at(end);
                raw = word;
                rest = tail;
            }
            // Room for the worst case up front, so the buffer never moves while it holds text.
            let mut folded = Zeroizing::new(String::with_capacity(raw.len().saturating_mul(2)));
            fold_into(raw, &mut folded);
            if !folded.is_empty() {
                terms.push(Term {
                    scope,
                    negated,
                    text: folded,
                });
            }
        }
        Query { terms }
    }

    /// No terms: matches every entry the options allow.
    pub fn is_empty(&self) -> bool {
        self.terms.is_empty()
    }

    fn matches(&self, entry: &Entry, include_protected: bool, buf: &mut Buf) -> bool {
        self.terms
            .iter()
            .all(|t| term_matches(entry, t, include_protected, buf) != t.negated)
    }
}

fn prefix_scope(word: &str) -> Option<Scope> {
    const PREFIXES: [(&str, Scope); 6] = [
        ("title", Scope::Title),
        ("user", Scope::User),
        ("username", Scope::User),
        ("url", Scope::Url),
        ("notes", Scope::Notes),
        ("tag", Scope::Tag),
    ];
    PREFIXES
        .iter()
        .find(|(p, _)| word.eq_ignore_ascii_case(p))
        .map(|(_, s)| *s)
}

const STANDARD: [&str; 5] = ["Title", "UserName", "Password", "URL", "Notes"];

fn term_matches(entry: &Entry, term: &Term, include_protected: bool, buf: &mut Buf) -> bool {
    let needle = term.text.as_str();
    let named = |name: &str, buf: &mut Buf| {
        entry
            .field(name)
            .is_some_and(|f| value_contains(f, needle, include_protected, buf))
    };
    match term.scope {
        Scope::Title => named("Title", buf),
        Scope::User => named("UserName", buf),
        Scope::Url => named("URL", buf),
        Scope::Notes => named("Notes", buf),
        Scope::Tag => entry.tags().iter().any(|t| {
            refold(t, buf);
            buf.as_str() == needle
        }),
        Scope::Any => {
            for f in &entry.fields {
                if !STANDARD.contains(&f.key.as_str()) && contains_folded(&f.key, needle, buf) {
                    return true;
                }
                if value_contains(f, needle, include_protected, buf) {
                    return true;
                }
            }
            entry.tags().iter().any(|t| contains_folded(t, needle, buf))
        }
    }
}

/// Whether the folded value of `f` contains `needle`. Sensitive values are looked at only
/// when allowed, folded in a wiped buffer.
fn value_contains(f: &Field, needle: &str, include_protected: bool, buf: &mut Buf) -> bool {
    if let Some(p) = f.plain() {
        return contains_folded(p, needle, buf);
    }
    if !include_protected {
        return false;
    }
    let secret: SecretString = f.reveal();
    contains_folded(secret.as_str(), needle, buf)
}

fn contains_folded(hay: &str, needle: &str, buf: &mut Buf) -> bool {
    if hay.is_empty() {
        return false;
    }
    refold(hay, buf);
    buf.contains(needle)
}

/// Wipe `buf` and fill it with the folded form of `hay`. Room for the worst case (twice
/// the length: a lowercase letter takes at most 1.5 times the bytes, see [`fold_into`]) is
/// made while the buffer is wiped and empty, so it never moves while it holds text and no
/// copy is freed unwiped.
fn refold(hay: &str, buf: &mut Buf) {
    buf.zeroize();
    let need = hay.len().saturating_mul(2);
    if buf.capacity() < need {
        // The old allocation was wiped above; dropping it here leaves nothing behind.
        **buf = String::with_capacity(need);
    }
    fold_into(hay, buf);
}

/// Append the folded form of `s` (lowercase, no diacritics) to `out`.
pub(crate) fn fold_into(s: &str, out: &mut String) {
    for c in s.chars() {
        if c.is_ascii() {
            out.push(c.to_ascii_lowercase());
            continue;
        }
        for l in c.to_lowercase() {
            match base_letters(l) {
                Some(b) => out.push_str(b),
                None if ('\u{300}'..='\u{36f}').contains(&l) => {}
                None => out.push(l),
            }
        }
    }
}

/// Plain letters for a lowercase Latin-1 Supplement or Latin Extended-A letter.
fn base_letters(c: char) -> Option<&'static str> {
    Some(match c {
        'à' | 'á' | 'â' | 'ã' | 'ä' | 'å' | 'ā' | 'ă' | 'ą' => "a",
        'æ' => "ae",
        'ç' | 'ć' | 'ĉ' | 'ċ' | 'č' => "c",
        'ď' | 'đ' => "d",
        'è' | 'é' | 'ê' | 'ë' | 'ē' | 'ĕ' | 'ė' | 'ę' | 'ě' => "e",
        'ĝ' | 'ğ' | 'ġ' | 'ģ' => "g",
        'ĥ' | 'ħ' => "h",
        'ì' | 'í' | 'î' | 'ï' | 'ĩ' | 'ī' | 'ĭ' | 'į' | 'ı' => "i",
        'ĳ' => "ij",
        'ĵ' => "j",
        'ķ' | 'ĸ' => "k",
        'ĺ' | 'ļ' | 'ľ' | 'ŀ' | 'ł' => "l",
        'ñ' | 'ń' | 'ņ' | 'ň' | 'ŉ' | 'ŋ' => "n",
        'ò' | 'ó' | 'ô' | 'õ' | 'ö' | 'ø' | 'ō' | 'ŏ' | 'ő' => "o",
        'œ' => "oe",
        'ŕ' | 'ŗ' | 'ř' => "r",
        'ś' | 'ŝ' | 'ş' | 'š' | 'ſ' => "s",
        'ţ' | 'ť' | 'ŧ' => "t",
        'ù' | 'ú' | 'û' | 'ü' | 'ũ' | 'ū' | 'ŭ' | 'ů' | 'ű' | 'ų' => "u",
        'ŵ' => "w",
        'ý' | 'ÿ' | 'ŷ' => "y",
        'ź' | 'ż' | 'ž' => "z",
        _ => return None,
    })
}

impl Vault {
    /// Entries matching `query`, in document order. An empty query matches every entry
    /// the options allow. History versions are never results.
    pub fn search(&self, query: &str, options: &SearchOptions) -> Vec<Uuid> {
        self.search_query(&Query::parse(query), options)
    }

    /// As [`Vault::search`] with an already parsed query (parse once per keystroke, run
    /// over several vaults).
    pub fn search_query(&self, query: &Query, options: &SearchOptions) -> Vec<Uuid> {
        self.search_items(query, options)
            .iter()
            .filter_map(|i| i.entry.uuid)
            .collect()
    }

    /// As [`Vault::search`], with a snapshot of each hit (and only of the hits), in document
    /// order. Entries that share a UUID each get their own snapshot.
    pub fn search_snapshots(&self, query: &str, options: &SearchOptions) -> Vec<EntrySnapshot> {
        self.search_items(&Query::parse(query), options)
            .iter()
            .map(|i| self.snapshot_of(i))
            .collect()
    }

    fn search_items(&self, query: &Query, options: &SearchOptions) -> Vec<EntryItem<'_>> {
        let mut buf = Buf::default();
        // The groups whose entries count, when the options name one.
        let scope: Option<Vec<*const crate::model::Group>> = options.group.map(|id| {
            let mut groups = Vec::new();
            if let Some(g) = self.group(&id) {
                if options.include_subgroups {
                    subtree(g, &mut groups);
                } else {
                    groups.push(std::ptr::from_ref(g));
                }
            }
            groups
        });
        let include_bin = options.include_recycle_bin
            || options.group.is_some_and(|id| {
                self.groups()
                    .iter()
                    .any(|g| g.group.uuid == Some(id) && g.in_recycle_bin)
            });
        let tag = options.tag.as_deref().map(|t| {
            let mut folded = Zeroizing::new(String::with_capacity(t.len().saturating_mul(2)));
            fold_into(t.trim(), &mut folded);
            folded
        });
        let mut out = self.entries(include_bin);
        out.retain(|item| {
            let e = item.entry;
            if e.uuid.is_none() {
                return false;
            }
            if let Some(groups) = &scope
                && !groups.contains(&std::ptr::from_ref(item.group))
            {
                return false;
            }
            if options.has_otp && !crate::otp::has_otp(e) {
                return false;
            }
            if options.has_passkey && !crate::snapshot::has_passkey(e) {
                return false;
            }
            if let Some(before) = options.expires_before
                && !e.expiry().and_then(|t| t.value()).is_some_and(|x| x <= before)
            {
                return false;
            }
            if let Some(tag) = &tag
                && !e.tags().iter().any(|t| {
                    refold(t.trim(), &mut buf);
                    buf.as_str() == tag.as_str()
                })
            {
                return false;
            }
            if options.exclude_expired
                && let Some(now) = options.now
                && e.expiry().and_then(|t| t.value()).is_some_and(|x| x <= now)
            {
                return false;
            }
            query.matches(e, options.include_protected, &mut buf)
        });
        out
    }
}

/// `g` and every group below it.
fn subtree(g: &crate::model::Group, out: &mut Vec<*const crate::model::Group>) {
    out.push(std::ptr::from_ref(g));
    for c in &g.groups {
        subtree(c, out);
    }
}

/// One tag and how many entries carry it.
#[derive(Clone, PartialEq, Eq)]
pub struct TagCount {
    /// As first written in the file (tags that differ only in case count as one).
    pub name: String,
    pub entries: usize,
}

impl std::fmt::Debug for TagCount {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("TagCount")
            .field("entries", &self.entries)
            .finish_non_exhaustive()
    }
}

impl Vault {
    /// Every tag of the current entries (not history), with the number of entries that
    /// carry it, sorted by folded name. Tags that fold to the same text (case,
    /// diacritics) are one tag, named as first seen in document order. Entries in the
    /// recycle bin count only with `include_recycle_bin`.
    pub fn tag_counts(&self, include_recycle_bin: bool) -> Vec<TagCount> {
        let mut found: std::collections::BTreeMap<String, TagCount> = std::collections::BTreeMap::new();
        for item in self.entries(include_recycle_bin) {
            let mut seen: Vec<String> = Vec::new();
            for t in item.entry.tags() {
                let t = t.trim();
                let mut key = String::with_capacity(t.len().saturating_mul(2));
                fold_into(t, &mut key);
                if key.is_empty() || seen.contains(&key) {
                    continue;
                }
                found
                    .entry(key.clone())
                    .and_modify(|c| c.entries = c.entries.saturating_add(1))
                    .or_insert_with(|| TagCount {
                        name: t.to_owned(),
                        entries: 1,
                    });
                seen.push(key);
            }
        }
        found.into_values().collect()
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, clippy::indexing_slicing)]

    use super::*;

    /// [`refold`] reserves twice the input: no character may fold to more than twice its
    /// bytes, or the buffer would move while it holds text.
    #[test]
    fn folding_never_more_than_doubles() {
        let mut out = String::new();
        let mut utf8 = [0u8; 4];
        for c in (0..=0x10_FFFF).filter_map(char::from_u32) {
            out.clear();
            let s: &str = c.encode_utf8(&mut utf8);
            fold_into(s, &mut out);
            assert!(out.len() <= s.len() * 2, "U+{:04X}", c as u32);
        }
    }

    #[test]
    fn refold_keeps_its_buffer_once_large_enough() {
        let mut buf = Buf::default();
        refold("ÀBC", &mut buf);
        assert_eq!(buf.as_str(), "abc");
        let cap = buf.capacity();
        let ptr = buf.as_ptr();
        refold("x", &mut buf);
        assert_eq!(buf.as_str(), "x");
        assert_eq!((buf.capacity(), buf.as_ptr()), (cap, ptr));
        refold(&"É".repeat(100), &mut buf);
        assert_eq!(buf.as_str(), "e".repeat(100));
    }
}
