//! Shared helpers for code that changes a vault (edit, save, merge): finding and moving
//! objects by UUID, history snapshots, the binary pool, new UUIDs and times.
//!
//! Lookups refuse a UUID that more than one current object uses ([`EditError::Ambiguous`]):
//! duplicates are kept as read (D4) but never edited by guess.

use kpz_kdbx::crypto::inner_stream::InnerStreamKind;
use kpz_kdbx::inner_header::{Binary, InnerHeader};
use kpz_kdbx::secret::{Sealed, SecretBytes, SecretString, SessionKey, Text};
use kpz_kdbx::xml::{Value, xml_char};

use crate::model::{Attachment, Entry, Field, Group, History, Times};
use crate::time::{Time, Timestamp};
use crate::uuid::Uuid;
use crate::vault::Vault;

/// Why a change was refused. Holds no content.
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub enum EditError {
    NoSuchEntry,
    NoSuchGroup,
    /// More than one current object has this UUID.
    Ambiguous,
    /// The root group cannot be deleted or moved.
    RootGroup,
    /// A group cannot move into itself or one of its subgroups.
    IntoOwnSubgroup,
    /// The entry has no field or attachment of that name.
    NoSuchField,
    /// A standard field (Title, UserName, Password, URL, Notes) cannot be removed.
    StandardField,
    /// The entry has several fields or attachments of that name.
    AmbiguousName,
    /// Converting or merging the binary pool could lose an attachment.
    CannotConvertPool,
    /// Two copies use different recycle bins and making one of them would hide something that
    /// was not deleted, or bring back something that was (merge rule 7).
    ConflictingRecycleBins,
    /// The incoming file carries extensions a merge would discard.
    UnmergeableExtensions,
    /// Groups would nest deeper than [`MAX_GROUP_DEPTH`].
    TooDeep,
    /// No custom icon with that UUID.
    NoSuchIcon,
    /// The entry has no history version at that index.
    NoSuchVersion,
    /// A value out of range or malformed (an icon number, a color, a history limit, image
    /// data that is not a PNG or is too large).
    InvalidValue,
    Kdbx(kpz_kdbx::Error),
}

impl std::fmt::Display for EditError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            EditError::NoSuchEntry => f.write_str("no such entry"),
            EditError::NoSuchGroup => f.write_str("no such group"),
            EditError::Ambiguous => f.write_str("more than one object has this UUID"),
            EditError::RootGroup => f.write_str("the root group cannot be moved or deleted"),
            EditError::IntoOwnSubgroup => f.write_str("a group cannot move into its own subgroup"),
            EditError::NoSuchField => f.write_str("no such field or attachment"),
            EditError::StandardField => f.write_str("standard fields cannot be removed"),
            EditError::AmbiguousName => {
                f.write_str("the entry has several fields or attachments of that name")
            }
            EditError::CannotConvertPool => f.write_str("attachments cannot be transferred without loss"),
            EditError::ConflictingRecycleBins => {
                f.write_str("the recycle bins of the two copies cannot be combined")
            }
            EditError::UnmergeableExtensions => f.write_str("cannot preserve extensions during merge"),
            EditError::TooDeep => f.write_str("groups would nest too deep"),
            EditError::NoSuchIcon => f.write_str("no such custom icon"),
            EditError::NoSuchVersion => f.write_str("no such history version"),
            EditError::InvalidValue => f.write_str("invalid value"),
            EditError::Kdbx(e) => e.fmt(f),
        }
    }
}

impl std::error::Error for EditError {}

impl From<kpz_kdbx::Error> for EditError {
    fn from(e: kpz_kdbx::Error) -> Self {
        EditError::Kdbx(e)
    }
}

/// A field value to store.
pub enum FieldValue {
    /// Unprotected text, wiped on drop (it can still be a password the user chose to
    /// keep unprotected).
    Plain(Text),
    /// Written with `Protected="True"`.
    Protected(SecretString),
}

impl std::fmt::Debug for FieldValue {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            // Not even the length: it tells something about a password.
            FieldValue::Plain(_) => f.write_str("Plain(<redacted>)"),
            FieldValue::Protected(_) => f.write_str("Protected(<redacted>)"),
        }
    }
}

pub(crate) const STANDARD_FIELDS: [&str; 5] = ["Title", "UserName", "Password", "URL", "Notes"];

impl Uuid {
    /// A new random, non-nil UUID.
    pub fn random() -> Result<Uuid, EditError> {
        loop {
            let u = Uuid(kpz_kdbx::crypto::random::bytes::<16>()?);
            if !u.is_nil() {
                return Ok(u);
            }
        }
    }
}

impl Times {
    /// Times of an object created at `now`.
    pub(crate) fn created(now: Timestamp) -> Times {
        let t = Some(Time::kdbx4(now));
        Times {
            last_modification_time: t.clone(),
            creation_time: t.clone(),
            last_access_time: t.clone(),
            expiry_time: t.clone(),
            expires: Some(false),
            usage_count: Some(0),
            location_changed: t,
            ..Times::default()
        }
    }
}

/// `text` without the characters a KDBX file cannot hold in plain text (control characters
/// except tab and line breaks). They would be dropped by the save, which then no longer
/// matches the vault and is refused, so they are left out where text enters the vault.
pub(crate) fn storable(mut text: String) -> String {
    text.retain(xml_char);
    text
}

impl Field {
    /// A new field, its value sealed under `key` when sensitive (D12). An empty plain
    /// value is written as an empty `Value` element.
    pub(crate) fn new(name: &str, value: FieldValue, key: &SessionKey) -> Field {
        let mut f = Field {
            attrs: Vec::new(),
            key: storable(name.to_owned()),
            value_attrs: Vec::new(),
            value: Value::None,
            unknown: Vec::new(),
        };
        f.set(value, key);
        f
    }

    /// Replace the value; the `Protected` attribute follows the new value's kind, other
    /// attributes of the `Value` element are kept. A protected value, or any value of a
    /// field named like a secret, is sealed under `key` (D12); the plaintext given is
    /// wiped when dropped here.
    pub(crate) fn set(&mut self, value: FieldValue, key: &SessionKey) {
        self.value_attrs.retain(|(k, _)| k != "Protected");
        self.value = match value {
            FieldValue::Plain(s) if s.is_empty() => Value::None,
            FieldValue::Plain(s) if s.chars().all(xml_char) => Value::Text(s),
            FieldValue::Plain(s) => match storable(s.as_str().to_owned()) {
                s if s.is_empty() => Value::None,
                s => Value::Text(Text::new(s)),
            },
            FieldValue::Protected(s) => {
                self.value_attrs.push(("Protected".to_owned(), "True".to_owned()));
                Value::Protected(Sealed::text(key, s.as_str()))
            }
        };
        self.seal(key);
    }
}

impl Attachment {
    /// A new attachment referring to pool index `index` (KDBX 4 form).
    pub(crate) fn new(name: &str, index: usize) -> Attachment {
        Attachment {
            attrs: Vec::new(),
            name: storable(name.to_owned()),
            value_attrs: vec![("Ref".to_owned(), index.to_string())],
            value: Value::None,
            unknown: Vec::new(),
            pool_index: Some(index),
        }
    }
}

/// The time of a change made `now` to something last changed at `last`. Another device's
/// clock may be ahead of ours: the later change must still have the later time.
pub(crate) fn next(last: Option<&Time>, now: Timestamp) -> Time {
    match last.and_then(Time::value) {
        Some(last) if last > now => Time::kdbx4(Timestamp(last.0.saturating_add(1))),
        _ => Time::kdbx4(now),
    }
}

impl Entry {
    /// Copy the entry as it is now (without its own history) to the end of its history.
    pub(crate) fn push_history(&mut self) {
        let mut old = self.clone();
        old.history = None;
        self.history
            .get_or_insert_with(History::default)
            .entries
            .push(old);
    }

    /// Set the modification and access times to `now`.
    pub(crate) fn touch(&mut self, now: Timestamp) {
        let t = self.times.get_or_insert_with(Times::default);
        t.last_modification_time = Some(next(t.last_modification_time.as_ref(), now));
        t.last_access_time = Some(Time::kdbx4(now));
    }

    /// Rough size in bytes, as history limits count it: field names and values plus the
    /// sizes of attached binaries.
    pub(crate) fn approx_size(&self, vault: &Vault) -> u64 {
        let fields: usize = self.fields.iter().map(|f| f.key.len() + f.len()).sum();
        let bins: usize = self
            .attachments
            .iter()
            .map(|a| a.name.len() + vault.binary_data(a).map_or(0, SecretBytes::len))
            .sum();
        (fields + bins) as u64
    }
}

impl Group {
    /// Set the modification and access times to `now`.
    pub(crate) fn touch(&mut self, now: Timestamp) {
        let t = self.times.get_or_insert_with(Times::default);
        t.last_modification_time = Some(next(t.last_modification_time.as_ref(), now));
        t.last_access_time = Some(Time::kdbx4(now));
    }
}

/// Default history limits when `Meta` has none (KeePass's defaults).
pub(crate) const DEFAULT_HISTORY_MAX_ITEMS: i32 = 10;
pub(crate) const DEFAULT_HISTORY_MAX_SIZE: i64 = 6 * 1024 * 1024;

fn count_group(g: &Group, id: &Uuid, groups: &mut usize, entries: &mut usize) {
    if g.uuid.as_ref() == Some(id) {
        *groups += 1;
    }
    *entries += g.entries.iter().filter(|e| e.uuid.as_ref() == Some(id)).count();
    for c in &g.groups {
        count_group(c, id, groups, entries);
    }
}

fn find_group_mut<'a>(g: &'a mut Group, id: &Uuid) -> Option<&'a mut Group> {
    if g.uuid.as_ref() == Some(id) {
        return Some(g);
    }
    g.groups.iter_mut().find_map(|c| find_group_mut(c, id))
}

fn find_entry_parent_mut<'a>(g: &'a mut Group, id: &Uuid) -> Option<&'a mut Group> {
    if g.entries.iter().any(|e| e.uuid.as_ref() == Some(id)) {
        return Some(g);
    }
    g.groups.iter_mut().find_map(|c| find_entry_parent_mut(c, id))
}

fn find_group_parent_mut<'a>(g: &'a mut Group, id: &Uuid) -> Option<&'a mut Group> {
    if g.groups.iter().any(|c| c.uuid.as_ref() == Some(id)) {
        return Some(g);
    }
    g.groups.iter_mut().find_map(|c| find_group_parent_mut(c, id))
}

/// How deep groups may nest below the root through edits. A file nests its XML at most
/// `kpz_kdbx::limits::MAX_XML_DEPTH` (256) deep; a group at depth d sits at element
/// depth 3 + d, and an entry's history values five levels below that. 128 leaves room
/// for elements of other apps inside.
pub const MAX_GROUP_DEPTH: usize = 128;

/// Depth of `id` below `g` (`g` itself is 0).
fn depth_of(g: &Group, id: &Uuid) -> Option<usize> {
    if g.uuid.as_ref() == Some(id) {
        return Some(0);
    }
    g.groups.iter().find_map(|c| depth_of(c, id).map(|d| d + 1))
}

/// Levels of groups in `g`, `g` included.
pub(crate) fn height(g: &Group) -> usize {
    1 + g.groups.iter().map(height).max().unwrap_or(0)
}

fn contains_group(g: &Group, id: &Uuid) -> bool {
    g.uuid.as_ref() == Some(id) || g.groups.iter().any(|c| contains_group(c, id))
}

impl Vault {
    /// How many current groups and entries use this UUID.
    pub(crate) fn uuid_uses(&self, id: &Uuid) -> (usize, usize) {
        let (mut g, mut e) = (0, 0);
        count_group(&self.file.root.group, id, &mut g, &mut e);
        (g, e)
    }

    fn unique(&self, id: &Uuid, group: bool) -> Result<(), EditError> {
        let (g, e) = self.uuid_uses(id);
        let (mine, other) = if group { (g, e) } else { (e, g) };
        match (mine, other) {
            (0, _) if group => Err(EditError::NoSuchGroup),
            (0, _) => Err(EditError::NoSuchEntry),
            (1, 0) => Ok(()),
            _ => Err(EditError::Ambiguous),
        }
    }

    /// The root group's UUID (nil when the file has none).
    pub(crate) fn root_id(&self) -> Uuid {
        self.file.root.group.id()
    }

    /// The only current group with this UUID.
    pub(crate) fn group_mut(&mut self, id: &Uuid) -> Result<&mut Group, EditError> {
        self.unique(id, true)?;
        find_group_mut(&mut self.file.root.group, id).ok_or(EditError::NoSuchGroup)
    }

    /// The only current entry with this UUID.
    pub(crate) fn entry_mut(&mut self, id: &Uuid) -> Result<&mut Entry, EditError> {
        self.unique(id, false)?;
        find_entry_parent_mut(&mut self.file.root.group, id)
            .and_then(|g| g.entries.iter_mut().find(|e| e.uuid.as_ref() == Some(id)))
            .ok_or(EditError::NoSuchEntry)
    }

    /// The group holding the only current entry with this UUID.
    pub(crate) fn entry_parent(&self, id: &Uuid) -> Result<Uuid, EditError> {
        self.unique(id, false)?;
        self.groups()
            .into_iter()
            .find(|g| g.group.entries.iter().any(|e| e.uuid.as_ref() == Some(id)))
            .map(|g| g.group.id())
            .ok_or(EditError::NoSuchEntry)
    }

    /// The parent of the only current group with this UUID (`RootGroup` for the root).
    pub(crate) fn group_parent(&self, id: &Uuid) -> Result<Uuid, EditError> {
        self.unique(id, true)?;
        self.groups()
            .into_iter()
            .find(|g| g.group.uuid.as_ref() == Some(id))
            .and_then(|g| g.parent.map(Group::id))
            .ok_or(EditError::RootGroup)
    }

    /// Remove the only current entry with this UUID from its group and return it.
    pub(crate) fn take_entry(&mut self, id: &Uuid) -> Result<Entry, EditError> {
        self.unique(id, false)?;
        let g = find_entry_parent_mut(&mut self.file.root.group, id).ok_or(EditError::NoSuchEntry)?;
        let i = g
            .entries
            .iter()
            .position(|e| e.uuid.as_ref() == Some(id))
            .ok_or(EditError::NoSuchEntry)?;
        Ok(g.entries.remove(i))
    }

    /// Remove the only current group with this UUID (with everything in it) and return it.
    pub(crate) fn take_group(&mut self, id: &Uuid) -> Result<Group, EditError> {
        self.unique(id, true)?;
        if self.file.root.group.uuid.as_ref() == Some(id) {
            return Err(EditError::RootGroup);
        }
        let p = find_group_parent_mut(&mut self.file.root.group, id).ok_or(EditError::NoSuchGroup)?;
        let i = p
            .groups
            .iter()
            .position(|c| c.uuid.as_ref() == Some(id))
            .ok_or(EditError::NoSuchGroup)?;
        Ok(p.groups.remove(i))
    }

    /// Whether `group` is `ancestor` or lies inside it.
    /// Depth of a group below the root (the root is 0).
    pub(crate) fn group_depth(&self, id: &Uuid) -> Option<usize> {
        depth_of(&self.file.root.group, id)
    }

    pub(crate) fn is_within(&self, group: &Uuid, ancestor: &Uuid) -> bool {
        self.group(ancestor).is_some_and(|a| contains_group(a, group))
    }

    /// Trim an entry's history to the limits in `Meta` (oldest first). `-1` means no limit.
    pub(crate) fn prune_history(&self, entry: &mut Entry) {
        let meta = self.meta();
        let max_items = meta.history_max_items.unwrap_or(DEFAULT_HISTORY_MAX_ITEMS);
        let max_size = meta.history_max_size.unwrap_or(DEFAULT_HISTORY_MAX_SIZE);
        let Some(h) = entry.history.as_mut() else {
            return;
        };
        // The oldest by modification time goes first, whatever the stored order.
        fn oldest(h: &History) -> usize {
            let t = |e: &Entry| {
                e.times
                    .as_ref()
                    .and_then(|t| t.last_modification_time.as_ref())
                    .and_then(Time::value)
            };
            (0..h.entries.len())
                .min_by_key(|&i| h.entries.get(i).and_then(t))
                .unwrap_or(0)
        }
        if let Ok(max) = usize::try_from(max_items) {
            while h.entries.len() > max {
                h.entries.remove(oldest(h));
            }
        }
        if let Ok(max) = u64::try_from(max_size) {
            let mut total: u64 = h.entries.iter().map(|e| e.approx_size(self)).sum();
            while total > max && !h.entries.is_empty() {
                total -= h.entries.remove(oldest(h)).approx_size(self);
            }
        }
    }

    // ------------------------------------------------------------ binary pool

    /// Whether [`Vault::ensure_kdbx4_pool`] can move this vault's pool to KDBX 4 form
    /// without losing anything: always for KDBX 4; for 3.1 only when every binary decoded,
    /// every attachment reference resolved and `Meta/Binaries` holds nothing but plain
    /// `Binary` elements with `ID`, `Compressed` and `Protected` attributes.
    pub(crate) fn pool_convertible(&self) -> bool {
        if self.inner_header.is_some() {
            return true;
        }
        if self.v3_pool.iter().any(|b| b.data.is_none()) {
            return false;
        }
        let plain = self
            .file
            .meta
            .as_ref()
            .and_then(|m| m.binaries.as_ref())
            .is_none_or(|b| {
                b.attrs.is_empty()
                    && b.children.iter().all(|c| {
                        c.name == "Binary"
                            && c.children.is_empty()
                            && c.attrs
                                .iter()
                                .all(|(k, _)| matches!(k.as_str(), "ID" | "Compressed" | "Protected"))
                    })
            });
        plain && self.references_convertible()
    }

    /// Changing pools requires every reference, including those in history, to
    /// be understood. A malformed Binary survives ordinary same-pool saves as XML.
    pub(crate) fn references_convertible(&self) -> bool {
        fn refs_ok(e: &Entry) -> bool {
            !e.unknown.iter().any(|u| u.element.name == "Binary")
                && e.attachments
                    .iter()
                    .all(|a| a.pool_index.is_some() || a.reference().is_none())
                && e.history.as_ref().is_none_or(|h| h.entries.iter().all(refs_ok))
        }
        fn group_ok(g: &Group) -> bool {
            g.entries.iter().all(refs_ok) && g.groups.iter().all(group_ok)
        }
        group_ok(&self.file.root.group)
    }

    /// Bring the binary pool into KDBX 4 form: a KDBX 3.1 vault's `Meta/Binaries` move into
    /// an inner header, attachment references become pool indices. Nothing else changes.
    /// A 3.1 binary that did not decode becomes an empty binary at its index, so references
    /// stay where they were; such attachments were already reported damaged.
    pub(crate) fn ensure_kdbx4_pool(&mut self) {
        if self.inner_header.is_some() {
            return;
        }
        let flags: Vec<u8> = self
            .file
            .meta
            .as_ref()
            .and_then(|m| m.binaries.as_ref())
            .map(|b| {
                b.children
                    .iter()
                    .filter(|c| c.name == "Binary")
                    .map(|c| {
                        u8::from(
                            c.attr("Protected")
                                .is_some_and(|v| v.eq_ignore_ascii_case("true"))
                                || matches!(c.value, Value::ProtectedBytes(_) | Value::Protected(_)),
                        )
                    })
                    .collect()
            })
            .unwrap_or_default();
        let pool = std::mem::take(&mut self.v3_pool);
        let binaries = pool
            .into_iter()
            .enumerate()
            .map(|(i, b)| Binary {
                flags: flags.get(i).copied().unwrap_or(0),
                data: b.data.unwrap_or_default(),
            })
            .collect();
        self.inner_header = Some(InnerHeader {
            stream: InnerStreamKind::ChaCha20,
            stream_key: SecretBytes::default(),
            binaries,
            unknown: Vec::new(),
        });
        if let Some(m) = self.file.meta.as_mut() {
            m.binaries = None;
        }
        fn fix(e: &mut Entry) {
            for a in &mut e.attachments {
                a.value_attrs.retain(|(k, _)| k != "Ref");
                if let Some(i) = a.pool_index {
                    a.value_attrs.push(("Ref".to_owned(), i.to_string()));
                }
            }
            if let Some(h) = &mut e.history {
                h.entries.iter_mut().for_each(fix);
            }
        }
        let mut todo = vec![&mut self.file.root.group];
        while let Some(g) = todo.pop() {
            g.entries.iter_mut().for_each(fix);
            todo.extend(g.groups.iter_mut());
        }
    }

    /// Add binary data to the pool (KDBX 4 form) and return its index. Identical data
    /// already in the pool is reused, as KeePass does.
    pub(crate) fn pool_add(&mut self, data: SecretBytes, protected: bool) -> usize {
        self.ensure_kdbx4_pool();
        let Some(ih) = self.inner_header.as_mut() else {
            return 0; // unreachable: ensure_kdbx4_pool always sets it
        };
        if let Some(i) = ih
            .binaries
            .iter()
            .position(|b| b.data.as_bytes() == data.as_bytes())
        {
            if let Some(b) = ih.binaries.get_mut(i) {
                b.flags |= u8::from(protected);
            }
            return i;
        }
        ih.binaries.push(Binary {
            flags: u8::from(protected),
            data,
        });
        ih.binaries.len() - 1
    }
}
