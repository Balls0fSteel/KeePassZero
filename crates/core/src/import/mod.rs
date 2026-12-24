//! Import from other password managers, and an unencrypted CSV export.
//!
//! [`ImportFile::read`] recognizes the format from the bytes alone and turns it into plain
//! records; [`Vault::import`] writes them into one new group. Nothing the file holds is
//! dropped without a word: a column or field we have no place for becomes a custom field, a
//! one-time code we cannot read stays as a protected field, and what cannot come along (files,
//! passkeys, old passwords) is counted in the [`ImportSummary`].
//!
//! The formats are read from their public descriptions and synthetic samples (D5). The file
//! is untrusted: sizes, counts and group depth are bounded.

mod bitwarden;
mod csv;
mod export;
mod json;
mod onepux;
mod zip;

#[cfg(test)]
mod tests;

use std::collections::{HashMap, HashSet};

use kpz_kdbx::secret::{SecretString, Text};

use crate::edit::EntryChange;
use crate::fingerprint::Fingerprints;
use crate::model::{Entry, Field, is_sensitive_name};
use crate::otp::{self, Algorithm, Convention, Encoder, OtpKind, OtpSettings};
use crate::time::{Time, Timestamp};
use crate::tree::{EditError, FieldValue, MAX_GROUP_DEPTH, STANDARD_FIELDS, storable};
use crate::urlmatch::host_of;
use crate::uuid::Uuid;
use crate::vault::Vault;

/// The largest file read. Real exports are a few megabytes.
pub const MAX_IMPORT_BYTES: usize = 64 << 20;
/// The most entries one import makes.
pub const MAX_IMPORT_ENTRIES: usize = 100_000;
/// Levels of folders kept; deeper names are joined into the last level.
const MAX_FOLDERS: usize = 16;
/// The tags for what other programs mark with a star or put away.
const FAVORITE: &str = "Favorite";
const ARCHIVED: &str = "Archived";
/// Where a one-time code that cannot be read is kept.
const UNREAD_CODE: &str = "One-time code";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ImportFormat {
    Csv,
    BitwardenJson,
    OnePassword1pux,
}

/// Why a file cannot be imported. Carries nothing from the file.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ImportError {
    /// Not a format we know, or a CSV file without a column of passwords.
    NotRecognized,
    /// An encrypted export: it has to be exported again without a password.
    Encrypted,
    /// The format is known, but the file is cut off or broken.
    Damaged,
    TooLarge,
    /// The format is known and holds nothing to import.
    Empty,
}

impl std::fmt::Display for ImportError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(match self {
            ImportError::NotRecognized => "not a file this version can import",
            ImportError::Encrypted => "the export is encrypted",
            ImportError::Damaged => "the export is damaged or incomplete",
            ImportError::TooLarge => "the export is too large",
            ImportError::Empty => "the export holds no entries",
        })
    }
}

impl std::error::Error for ImportError {}

/// One entry on its way in.
#[derive(Default)]
struct Record {
    folders: Vec<String>,
    title: String,
    user: SecretString,
    password: SecretString,
    url: String,
    more_urls: Vec<String>,
    notes: SecretString,
    /// What the file gives as the one-time code: a link, a key, or something unreadable.
    code: Option<SecretString>,
    tags: Vec<String>,
    /// Name, value, protected.
    custom: Vec<(String, SecretString, bool)>,
    created: Option<Timestamp>,
    modified: Option<Timestamp>,
}

impl Record {
    fn tag(&mut self, tag: &str) {
        // Tags are stored in one string separated by `;` and `,`.
        let tag = storable(tag.to_owned());
        for t in tag.split([';', ',']).map(str::trim).filter(|t| !t.is_empty()) {
            if !self.tags.iter().any(|have| have == t) {
                self.tags.push(t.to_owned());
            }
        }
    }

    fn add_custom(&mut self, name: &str, value: SecretString, protected: bool) {
        if !value.is_empty() {
            let name = storable(name.to_owned());
            let name = name.trim();
            let name = if name.is_empty() { "Field" } else { name };
            self.custom.push((name.to_owned(), value, protected));
        }
    }

    fn add_url(&mut self, url: &str) {
        let url = url.trim();
        if url.is_empty() || url == self.url || self.more_urls.iter().any(|u| u == url) {
            return;
        }
        if self.url.is_empty() {
            url.clone_into(&mut self.url);
        } else {
            self.more_urls.push(url.to_owned());
        }
    }

    fn is_empty(&self) -> bool {
        self.title.is_empty()
            && self.user.is_empty()
            && self.password.is_empty()
            && self.url.is_empty()
            && self.notes.is_empty()
            && self.code.is_none()
            && self.custom.is_empty()
    }
}

/// A file read and recognized, not yet in a vault. `Debug` shows counts only.
pub struct ImportFile {
    format: ImportFormat,
    records: Vec<Record>,
    left_out: LeftOut,
}

/// What the file holds and an import cannot take along.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct LeftOut {
    pub passkeys: usize,
    pub files: usize,
    pub old_passwords: usize,
}

/// What an import into a vault would do. Counts only.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ImportSummary {
    pub format: ImportFormat,
    /// Entries in the file.
    pub entries: usize,
    /// Of those, entries the vault already has with the same content.
    pub already_here: usize,
    /// Entries with a one-time code we can read.
    pub codes: usize,
    pub left_out: LeftOut,
}

impl std::fmt::Debug for ImportFile {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ImportFile")
            .field("format", &self.format)
            .field("entries", &self.records.len())
            .finish_non_exhaustive()
    }
}

impl ImportFile {
    /// Recognize and read an export: a 1Password `.1pux`, a Bitwarden `.json`, or a CSV file
    /// with a header line, as browsers and most password managers write it.
    pub fn read(bytes: &[u8]) -> Result<ImportFile, ImportError> {
        if bytes.len() > MAX_IMPORT_BYTES {
            return Err(ImportError::TooLarge);
        }
        let mut left_out = LeftOut::default();
        let (format, mut records) = if bytes.starts_with(b"PK\x03\x04") {
            let data = zip::member(bytes, "export.data")?;
            (ImportFormat::OnePassword1pux, onepux::read(&data, &mut left_out)?)
        } else {
            let text = csv::decode(bytes)?;
            if text.trim_start().starts_with('{') {
                (
                    ImportFormat::BitwardenJson,
                    bitwarden::read(&text, &mut left_out)?,
                )
            } else {
                (ImportFormat::Csv, csv::read(&text)?)
            }
        };
        records.retain(|r| !r.is_empty());
        if records.is_empty() {
            return Err(ImportError::Empty);
        }
        if records.len() > MAX_IMPORT_ENTRIES {
            return Err(ImportError::TooLarge);
        }
        for r in &mut records {
            if r.title.trim().is_empty() {
                r.title = host_of(&r.url).unwrap_or_default();
            }
        }
        Ok(ImportFile {
            format,
            records,
            left_out,
        })
    }

    pub fn format(&self) -> ImportFormat {
        self.format
    }

    pub fn len(&self) -> usize {
        self.records.len()
    }

    pub fn is_empty(&self) -> bool {
        self.records.is_empty()
    }
}

/// The settings of a code as exports write it: an `otpauth://` link, `steam://` and a key
/// (Bitwarden), or a bare key of any usable length.
fn code_settings(text: &str) -> Option<OtpSettings> {
    let text = text.trim();
    if let Ok(s) = otp::parse_setup_text(text) {
        return Some(s);
    }
    let bare = |key: &str, encoder| {
        let key: zeroize::Zeroizing<String> =
            zeroize::Zeroizing::new(key.chars().filter(|c| !c.is_whitespace() && *c != '-').collect());
        let secret = otp::decode_base32(&key).filter(|s| s.len() >= 5)?;
        Some(OtpSettings {
            secret,
            algorithm: Algorithm::Sha1,
            encoder,
            kind: OtpKind::Totp { period: 30 },
            issuer: None,
            account: None,
            convention: Convention::OtpAuthUri,
        })
    };
    match text.strip_prefix("steam://") {
        Some(key) => bare(key, Encoder::Steam),
        None => bare(text, Encoder::Digits(6)),
    }
}

impl Vault {
    /// What [`Vault::import`] would do with `file`.
    pub fn import_summary(&self, file: &ImportFile, now: Timestamp) -> Result<ImportSummary, EditError> {
        let prints = Fingerprints::new()?;
        let have = self.content_prints(&prints);
        let mut already_here = 0;
        let mut codes = 0;
        for r in &file.records {
            let (entry, code) = self.entry_of(r, now)?;
            codes += usize::from(code);
            already_here += usize::from(have.contains(&content_print(&prints, &entry)));
        }
        Ok(ImportSummary {
            format: file.format,
            entries: file.records.len(),
            already_here,
            codes,
            left_out: file.left_out,
        })
    }

    /// Add the file's entries in a new group `name` under `parent` (the root when `None`),
    /// with the file's folders as subgroups. With `skip_existing`, an entry the vault already
    /// has with the same content is left out. Returns the new group, or `None` when every
    /// entry was left out (then nothing changed).
    pub fn import(
        &mut self,
        file: &ImportFile,
        parent: Option<&Uuid>,
        name: &str,
        skip_existing: bool,
        now: Timestamp,
    ) -> Result<Option<Uuid>, EditError> {
        let parent = parent.copied().unwrap_or_else(|| self.root_id());
        self.group(&parent).ok_or(EditError::NoSuchGroup)?;
        let prints = Fingerprints::new()?;
        let have = if skip_existing {
            self.content_prints(&prints)
        } else {
            HashSet::new()
        };
        let mut new: Vec<(&[String], Entry)> = Vec::new();
        for r in &file.records {
            let (entry, _) = self.entry_of(r, now)?;
            if !have.contains(&content_print(&prints, &entry)) {
                new.push((&r.folders, entry));
            }
        }
        if new.is_empty() {
            return Ok(None);
        }
        let top = self.add_group(&parent, name, now)?;
        // The group limit counts from the root: keep only as many levels as fit below `top`.
        let room = MAX_GROUP_DEPTH
            .saturating_sub(self.group_depth(&top).unwrap_or(MAX_GROUP_DEPTH))
            .min(MAX_FOLDERS);
        let mut groups: HashMap<Vec<String>, Uuid> = HashMap::new();
        let mut filled: HashMap<Uuid, Vec<Entry>> = HashMap::new();
        for (folders, entry) in new {
            let mut at = top;
            let mut path: Vec<String> = Vec::new();
            for f in fold(folders, room) {
                path.push(f.clone());
                at = match groups.get(&path) {
                    Some(id) => *id,
                    None => {
                        let id = self.add_group(&at, &f, now)?;
                        groups.insert(path.clone(), id);
                        id
                    }
                };
            }
            filled.entry(at).or_default().push(entry);
        }
        for (id, entries) in filled {
            self.group_mut(&id)?.entries.extend(entries);
        }
        Ok(Some(top))
    }

    /// The entry a record becomes, and whether it has a readable one-time code.
    fn entry_of(&self, r: &Record, now: Timestamp) -> Result<(Entry, bool), EditError> {
        let mut e = self.blank_entry(now)?;
        let key = self.key.clone();
        let set = |e: &mut Entry, name: &str, value: &str, protected: bool| {
            let value = if protected {
                FieldValue::Protected(SecretString::new(value.to_owned()))
            } else {
                FieldValue::Plain(Text::from(value))
            };
            match e.fields.iter_mut().find(|f| f.key == name) {
                Some(f) => f.set(value, &key),
                None => e.fields.push(Field::new(name, value, &key)),
            }
        };
        for (name, value) in [
            ("Title", r.title.as_str()),
            ("UserName", r.user.as_str()),
            ("Password", r.password.as_str()),
            ("URL", r.url.as_str()),
            ("Notes", r.notes.as_str()),
        ] {
            set(&mut e, name, value, self.protects(name));
        }
        for (i, url) in r.more_urls.iter().enumerate() {
            let name = match i {
                0 => "KP2A_URL".to_owned(),
                n => format!("KP2A_URL_{n}"),
            };
            set(&mut e, &name, url, false);
        }
        let mut readable = false;
        if let Some(code) = &r.code {
            match code_settings(code.as_str()) {
                Some(settings) => {
                    readable = true;
                    for c in otp::setup_changes(&e, &settings) {
                        if let EntryChange::SetField { name, value } = c {
                            match e.fields.iter_mut().find(|f| f.key == name) {
                                Some(f) => f.set(value, &key),
                                None => e.fields.push(Field::new(&name, value, &key)),
                            }
                        }
                    }
                }
                None => {
                    let name = free_name(&e, UNREAD_CODE);
                    set(&mut e, &name, code.as_str(), true);
                }
            }
        }
        for (name, value, protected) in &r.custom {
            let name = free_name(&e, name);
            let protected = *protected || is_sensitive_name(&name);
            set(&mut e, &name, value.as_str(), protected);
        }
        if !r.tags.is_empty() {
            e.tags = Some(r.tags.join(";"));
        }
        if let Some(t) = &mut e.times {
            // A time in the future would win every later merge.
            let past = |t: Option<Timestamp>| t.filter(|t| *t >= Timestamp::YEAR_ONE && *t <= now);
            if let Some(at) = past(r.modified).or(past(r.created)) {
                t.last_modification_time = Some(Time::kdbx4(at));
            }
            if let Some(at) = past(r.created) {
                t.creation_time = Some(Time::kdbx4(at));
            }
        }
        Ok((e, readable))
    }

    /// Fingerprints of the content of every entry outside the recycle bin.
    fn content_prints(&self, prints: &Fingerprints) -> HashSet<[u8; 32]> {
        self.entries(false)
            .iter()
            .map(|i| content_print(prints, i.entry))
            .collect()
    }
}

/// Two entries with the same non-empty fields and tags have the same print, whatever their
/// place, times, icon and history.
fn content_print(prints: &Fingerprints, e: &Entry) -> [u8; 32] {
    let mut fields: Vec<(&str, SecretString)> = e
        .fields
        .iter()
        .filter(|f| !f.is_empty())
        .map(|f| (f.name(), f.reveal()))
        .collect();
    fields.sort_by(|a, b| a.0.cmp(b.0));
    let mut tags = e.tags();
    tags.sort_unstable();
    let count = (fields.len() as u64).to_le_bytes();
    prints.of(std::iter::once(count.as_slice())
        .chain(
            fields
                .iter()
                .flat_map(|(n, v)| [n.as_bytes(), v.as_str().as_bytes()]),
        )
        .chain(tags.iter().map(|t| t.as_bytes())))
}

/// `name`, or `name (2)`, `name (3)`, ... when the entry has that field already.
fn free_name(e: &Entry, name: &str) -> String {
    let taken = |n: &str| {
        STANDARD_FIELDS.iter().any(|s| s.eq_ignore_ascii_case(n))
            || n.starts_with("KP2A_URL")
            || n.starts_with("KPEX_PASSKEY")
            || otp::is_otp_field(n)
            || e.field(n).is_some()
    };
    if !taken(name) {
        return name.to_owned();
    }
    (2u32..)
        .map(|i| format!("{name} ({i})"))
        .find(|n| e.field(n).is_none())
        .unwrap_or_else(|| name.to_owned())
}

/// Folder names cut to `room` levels; what is deeper is joined into the last name.
fn fold(folders: &[String], room: usize) -> Vec<String> {
    if folders.len() <= room {
        return folders.to_vec();
    }
    let Some(keep) = room.checked_sub(1) else {
        return Vec::new();
    };
    let (head, tail) = folders.split_at(keep);
    let mut out = head.to_vec();
    out.push(tail.join("/"));
    out
}

/// `A/B/C` as folder names.
fn split_folders(path: &str, separators: &[char]) -> Vec<String> {
    path.split(separators)
        .map(str::trim)
        .filter(|p| !p.is_empty())
        .map(str::to_owned)
        .collect()
}
