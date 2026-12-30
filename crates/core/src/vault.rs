//! The read-only vault (M1): an opened database as a typed, lossless model.

use std::sync::LazyLock;

use kpz_kdbx::header::{Compression, OuterHeader, Version};
use kpz_kdbx::inner_header::InnerHeader;
use kpz_kdbx::secret::{Sealed, SecretBytes, SecretString, SessionKey};
use kpz_kdbx::xml::{Document, Element, Value};
use kpz_kdbx::{CachedKey, CancelToken, CompositeKey, DerivedKey, Kdbx};

use crate::model::{Attachment, DeletedObject, Entry, Group, KeePassFile, Meta};
use crate::snapshot::{EntrySnapshot, GroupSnapshot};
use crate::uuid::Uuid;
use crate::xmlutil::decode_base64;

static EMPTY_META: LazyLock<Meta> = LazyLock::new(Meta::default);

/// An opened database.
///
/// Holds the outer and inner header as read (the M2 writer needs them) and the document
/// as a typed model ([`KeePassFile`]) in which every element of the XML has a place.
///
/// # Secrets in memory (D12)
///
/// The vault owns a random session key. **Invariant:** every sealed value in the model
/// (protected values, and the values of fields named like secrets, wherever they sit:
/// fields, history versions, attachments, elements of other apps, KDBX 3.1
/// `Meta/Binaries`) is sealed under this vault's key, and a field's value is sealed
/// exactly when the field is sensitive ([`crate::model::Field::is_sensitive`]). Other
/// decrypted text sits in buffers wiped on drop. Plaintext of a sealed value exists only
/// for the moment it is used: [`crate::model::Field::reveal`], comparisons in a merge,
/// and the writer during a save, each in a buffer wiped on drop.
///
/// Where values enter the vault, the invariant is restored: on open the whole model is
/// brought under the key ([`Vault::from_parts`]); edits seal new values under it; a merge
/// re-seals everything taken from the other vault before it returns. Dropping the vault
/// (locking) drops the key; clones of entries taken out of it keep the key alive until
/// they are dropped too.
///
/// A clone of the vault (an undo snapshot) shares the session key: its sealed values stay
/// sealed, under the same key, and nothing is opened to make the copy.
#[derive(Clone)]
pub struct Vault {
    pub(crate) header: OuterHeader,
    pub(crate) inner_header: Option<InnerHeader>,
    pub(crate) file: KeePassFile,
    /// KDBX 3.1: binaries decoded from `Meta/Binaries`, in document order. Emptied when
    /// the pool moves to KDBX 4 form ([`Vault::ensure_kdbx4_pool`]).
    pub(crate) v3_pool: Vec<V3Binary>,
    /// Pool size when the file was read. Binaries below this index are kept on save even
    /// when nothing refers to them (D4); unreferenced ones added since are dropped.
    pub(crate) pool_original: usize,
    /// The session key every sealed value in `file` is sealed under (D12).
    pub(crate) key: SessionKey,
}

#[derive(Clone)]
pub(crate) struct V3Binary {
    pub(crate) id: Option<String>,
    /// `None` when the base64 or gzip data does not decode.
    pub(crate) data: Option<SecretBytes>,
}

/// A group with its place in the tree.
pub struct GroupItem<'a> {
    pub group: &'a Group,
    pub parent: Option<&'a Group>,
    /// Names from the root group down to this group, inclusive.
    pub path: Vec<&'a str>,
    /// 0 for the root group.
    pub depth: usize,
    /// The recycle bin itself or a group inside it.
    pub in_recycle_bin: bool,
}

/// A current (non-history) entry with its group.
pub struct EntryItem<'a> {
    pub entry: &'a Entry,
    pub group: &'a Group,
    /// Names from the root group down to the entry's group, inclusive.
    pub path: Vec<&'a str>,
    pub in_recycle_bin: bool,
}

/// Counts over the whole database.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Counts {
    /// All groups including the root group and the recycle bin.
    pub groups: usize,
    /// Current entries, including those in the recycle bin.
    pub entries: usize,
    pub entries_in_recycle_bin: usize,
    pub history_entries: usize,
    /// Attachment references of current entries.
    pub attachments: usize,
    /// Attachment references (current and history) that do not resolve.
    pub damaged_attachments: usize,
    /// Binaries in the pool (inner header for KDBX 4, `Meta/Binaries` for 3.1).
    pub binaries: usize,
    pub custom_icons: usize,
    pub deleted_objects: usize,
    /// UUIDs used by more than one current entry or group (see [`Vault::duplicate_uuids`]).
    pub duplicate_uuids: usize,
}

/// What [`Vault::open_with_cache`] opened, and the key it opened it with.
pub struct OpenedVault {
    pub vault: Vault,
    /// The file's KDF and the transformed key that opened it.
    pub key: DerivedKey,
    /// The KDF ran (no cached key fitted).
    pub kdf_ran: bool,
}

impl std::fmt::Debug for OpenedVault {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("OpenedVault")
            .field("kdf_ran", &self.kdf_ran)
            .finish_non_exhaustive()
    }
}

/// Summary for `kpz info`. Holds no secret and no user content.
#[derive(Debug, Clone)]
pub struct Info {
    pub version: Version,
    pub cipher: &'static str,
    pub kdf: String,
    pub compression: Compression,
    pub counts: Counts,
}

impl Vault {
    /// Open database bytes with the given credentials.
    pub fn open(bytes: &[u8], key: &CompositeKey) -> kpz_kdbx::Result<Self> {
        Self::from_kdbx(kpz_kdbx::open(bytes, key)?)
    }

    /// [`Vault::open`] that stops with [`kpz_kdbx::Error::Cancelled`] once `cancel` is
    /// cancelled (see [`kpz_kdbx::open_cancellable`]).
    pub fn open_cancellable(
        bytes: &[u8],
        key: &CompositeKey,
        cancel: &CancelToken,
    ) -> kpz_kdbx::Result<Self> {
        Self::from_kdbx(kpz_kdbx::open_cancellable(bytes, key, cancel)?)
    }

    /// [`Vault::open`] that also returns the transformed key and skips the KDF when one of
    /// `cached` fits the file's KDF (see [`kpz_kdbx::open_with_cache`]).
    pub fn open_with_cache(
        bytes: &[u8],
        key: &CompositeKey,
        cached: &[CachedKey<'_>],
        cancel: Option<&CancelToken>,
    ) -> kpz_kdbx::Result<OpenedVault> {
        let opened = kpz_kdbx::open_with_cache(bytes, key, cached, cancel)?;
        Ok(OpenedVault {
            vault: Self::from_kdbx(opened.kdbx)?,
            key: opened.key,
            kdf_ran: opened.kdf_ran,
        })
    }

    pub fn from_kdbx(kdbx: Kdbx) -> kpz_kdbx::Result<Self> {
        Self::from_parts(kdbx.header, kdbx.inner_header, kdbx.document)
    }

    /// Build the model from an opened container's parts. Fails only when the document has
    /// no `Root` or no root group; anything else unusual is kept as read.
    ///
    /// The vault makes its own session key and brings every value of the document under
    /// it (see the invariant on [`Vault`]): values the reader sealed are opened into wiped
    /// buffers and sealed again, so no two vaults share a key, not even one built from
    /// another's [`Vault::to_document`].
    pub fn from_parts(
        header: OuterHeader,
        inner_header: Option<InnerHeader>,
        document: Document,
    ) -> kpz_kdbx::Result<Self> {
        // The tree and the model built from it exist together while the model is built:
        // one budget with the open's (about two tree sizes), refused before any work.
        let mut budget = kpz_kdbx::MemoryBudget::default();
        let tree = document.approx_bytes();
        budget.charge(tree)?;
        budget.charge(tree)?;
        check_group_depth(&document.root)?;
        let key = SessionKey::new()?;
        let mut file = KeePassFile::from_element(document.root)?;
        file.seal(&key);
        let v3_pool = match (
            &inner_header,
            file.meta.as_ref().and_then(|m| m.binaries.as_ref()),
        ) {
            (None, Some(binaries)) => decode_v3_pool(binaries, kpz_kdbx::limits::MAX_PAYLOAD)?,
            _ => Vec::new(),
        };
        let pool_original = inner_header
            .as_ref()
            .map_or(v3_pool.len(), |ih| ih.binaries.len());
        let mut vault = Vault {
            header,
            inner_header,
            file,
            v3_pool,
            pool_original,
            key,
        };
        let mut root = std::mem::take(&mut vault.file.root.group);
        vault.resolve_group(&mut root);
        vault.file.root.group = root;
        Ok(vault)
    }

    fn resolve_group(&self, g: &mut Group) {
        let mut todo = vec![g];
        while let Some(g) = todo.pop() {
            for e in &mut g.entries {
                self.resolve_entry(e);
            }
            todo.extend(g.groups.iter_mut());
        }
    }

    fn resolve_entry(&self, e: &mut Entry) {
        for a in &mut e.attachments {
            a.pool_index = self.resolve_ref(a);
        }
        if let Some(h) = &mut e.history {
            for old in &mut h.entries {
                self.resolve_entry(old);
            }
        }
    }

    fn resolve_ref(&self, a: &Attachment) -> Option<usize> {
        let r = a.reference()?.trim();
        match &self.inner_header {
            Some(ih) => {
                let i: usize = r.parse().ok()?;
                (i < ih.binaries.len()).then_some(i)
            }
            None => self
                .v3_pool
                .iter()
                .position(|b| b.data.is_some() && b.id.as_deref().map(str::trim) == Some(r)),
        }
    }

    // ------------------------------------------------------------ parts

    pub fn header(&self) -> &OuterHeader {
        &self.header
    }

    pub fn inner_header(&self) -> Option<&InnerHeader> {
        self.inner_header.as_ref()
    }

    pub fn version(&self) -> Version {
        self.header.version
    }

    /// The whole typed document.
    pub fn file(&self) -> &KeePassFile {
        &self.file
    }

    /// `Meta`, or an empty one when the file has none.
    pub fn meta(&self) -> &Meta {
        self.file.meta.as_ref().unwrap_or(&EMPTY_META)
    }

    pub fn root(&self) -> &Group {
        &self.file.root.group
    }

    pub fn deleted_objects(&self) -> &[DeletedObject] {
        self.file
            .root
            .deleted_objects
            .as_ref()
            .map_or(&[], |d| d.objects.as_slice())
    }

    /// The recycle bin group's UUID, when enabled and set.
    pub fn recycle_bin(&self) -> Option<Uuid> {
        self.meta().recycle_bin()
    }

    // ------------------------------------------------------------ walking

    /// All groups, depth-first, parents before children, in document order.
    pub fn groups(&self) -> Vec<GroupItem<'_>> {
        let mut out = Vec::new();
        let bin = self.recycle_bin();
        walk(&self.file.root.group, bin, &mut |item| out.push(item));
        out
    }

    /// Current entries (not history), in group order.
    pub fn entries(&self, include_recycle_bin: bool) -> Vec<EntryItem<'_>> {
        let mut out = Vec::new();
        for g in self.groups() {
            if g.in_recycle_bin && !include_recycle_bin {
                continue;
            }
            for e in &g.group.entries {
                out.push(EntryItem {
                    entry: e,
                    group: g.group,
                    path: g.path.clone(),
                    in_recycle_bin: g.in_recycle_bin,
                });
            }
        }
        out
    }

    /// The first group with this UUID, depth-first. UUIDs can repeat in a file (see
    /// [`Vault::duplicate_uuids`]); a caller holding a [`GroupItem`] already has its group.
    pub fn group(&self, uuid: &Uuid) -> Option<&Group> {
        self.groups()
            .into_iter()
            .find(|g| g.group.uuid.as_ref() == Some(uuid))
            .map(|g| g.group)
    }

    /// The first current entry (not a history version) with this UUID, in the order of
    /// [`Vault::entries`]. UUIDs can repeat in a file (see [`Vault::duplicate_uuids`]): to
    /// act on an entry found by walking, use the `*_of` / `*_in` calls with that entry.
    pub fn entry(&self, uuid: &Uuid) -> Option<&Entry> {
        self.entry_item(uuid).map(|i| i.entry)
    }

    /// True for the same current entry version in the same group of two
    /// copies, outside the recycle bin. Compare protected fields and attachments
    /// inside the core, using the same rules as a merge.
    pub fn same_active_entry(&self, other: &Self, uuid: &Uuid) -> bool {
        let (Some(a), Some(b)) = (self.entry_item(uuid), other.entry_item(uuid)) else {
            return false;
        };
        !a.in_recycle_bin
            && !b.in_recycle_bin
            && a.group.id() == b.group.id()
            && crate::merge::same_version(self, a.entry, other, b.entry)
    }

    pub(crate) fn entry_item(&self, uuid: &Uuid) -> Option<EntryItem<'_>> {
        // Only the entry asked for is copied out: many lookups in a row stay quick.
        self.groups().into_iter().find_map(|g| {
            let entry = g.group.entries.iter().find(|e| e.uuid.as_ref() == Some(uuid))?;
            Some(EntryItem {
                entry,
                group: g.group,
                path: g.path,
                in_recycle_bin: g.in_recycle_bin,
            })
        })
    }

    // ------------------------------------------------------------ snapshots and secrets

    /// Snapshots of all groups, depth-first. No secret values.
    pub fn group_snapshots(&self) -> Vec<GroupSnapshot> {
        let bin = self.recycle_bin();
        self.groups().iter().map(|g| GroupSnapshot::new(g, bin)).collect()
    }

    /// Snapshots of current entries. No secret values.
    pub fn entry_snapshots(&self, include_recycle_bin: bool) -> Vec<EntrySnapshot> {
        self.entries(include_recycle_bin)
            .iter()
            .map(|i| EntrySnapshot::new(self, i))
            .collect()
    }

    /// Snapshot of the first current entry with this UUID (see [`Vault::entry`]).
    pub fn entry_snapshot(&self, uuid: &Uuid) -> Option<EntrySnapshot> {
        self.entry_item(uuid).map(|i| EntrySnapshot::new(self, &i))
    }

    /// Snapshot of exactly the entry this item holds.
    pub fn snapshot_of(&self, item: &EntryItem<'_>) -> EntrySnapshot {
        EntrySnapshot::new(self, item)
    }

    /// Whether `value` is sealed under this vault's session key (for checks of the
    /// invariant on [`Vault`]).
    pub fn seals(&self, value: &Sealed) -> bool {
        value.key().same(&self.key)
    }

    /// One field's value of the first current entry with this UUID (see
    /// [`Vault::entry`]), protected or not, on explicit request.
    pub fn reveal(&self, entry: &Uuid, field: &str) -> Option<SecretString> {
        self.entry(entry)?.field(field).map(|f| f.reveal())
    }

    /// One field's value of exactly this entry (current or history version), on explicit
    /// request.
    pub fn reveal_in(&self, entry: &Entry, field: &str) -> Option<SecretString> {
        entry.field(field).map(|f| f.reveal())
    }

    /// The bytes of an attachment of exactly this entry of this vault (current or history
    /// version).
    pub fn attachment_data_of(&self, entry: &Entry, name: &str) -> Option<&SecretBytes> {
        self.binary_data(entry.attachment(name)?)
    }

    /// UUIDs used by more than one current entry or group (history versions share their
    /// entry's UUID by design and are not counted), sorted. Kept as read, never repaired.
    pub fn duplicate_uuids(&self) -> Vec<Uuid> {
        let mut seen: std::collections::BTreeMap<Uuid, usize> = std::collections::BTreeMap::new();
        for g in self.groups() {
            for id in g
                .group
                .uuid
                .iter()
                .chain(g.group.entries.iter().filter_map(|e| e.uuid.as_ref()))
            {
                *seen.entry(*id).or_insert(0) += 1;
            }
        }
        seen.into_iter()
            .filter(|(_, n)| *n > 1)
            .map(|(id, _)| id)
            .collect()
    }

    /// The bytes of an attachment of the first current entry with this UUID (see
    /// [`Vault::entry`]).
    pub fn attachment_data(&self, entry: &Uuid, name: &str) -> Option<&SecretBytes> {
        self.binary_data(self.entry(entry)?.attachment(name)?)
    }

    /// The bytes an attachment (of any entry or history version of this vault) refers to.
    pub fn binary_data(&self, a: &Attachment) -> Option<&SecretBytes> {
        let i = a.pool_index?;
        match &self.inner_header {
            Some(ih) => ih.binaries.get(i).map(|b| &b.data),
            None => self.v3_pool.get(i).and_then(|b| b.data.as_ref()),
        }
    }

    /// Number of binaries in the pool.
    pub fn binary_count(&self) -> usize {
        match &self.inner_header {
            Some(ih) => ih.binaries.len(),
            None => self.v3_pool.len(),
        }
    }

    /// Exchange the content of this vault (document and binary pool) with `other`'s,
    /// keeping each one's outer header (cipher, KDF, compression, seeds). For undo, where
    /// `other` is an earlier clone of this vault. Refused (`false`, nothing exchanged)
    /// unless both seal under the same session key, so the invariant on [`Vault`] holds.
    pub fn swap_content(&mut self, other: &mut Vault) -> bool {
        if !self.key.same(&other.key) {
            return false;
        }
        std::mem::swap(&mut self.file, &mut other.file);
        std::mem::swap(&mut self.inner_header, &mut other.inner_header);
        std::mem::swap(&mut self.v3_pool, &mut other.v3_pool);
        std::mem::swap(&mut self.pool_original, &mut other.pool_original);
        true
    }

    /// Bytes held by the binary pool (attachments). A measure of what a copy of the vault
    /// costs, for bounding undo snapshots.
    pub fn pool_bytes(&self) -> usize {
        match &self.inner_header {
            Some(ih) => ih.binaries.iter().map(|b| b.data.len()).sum(),
            None => self
                .v3_pool
                .iter()
                .map(|b| b.data.as_ref().map_or(0, SecretBytes::len))
                .sum(),
        }
    }

    // ------------------------------------------------------------ summary

    pub fn counts(&self) -> Counts {
        fn damaged(e: &Entry) -> usize {
            e.attachments.iter().filter(|a| a.is_damaged()).count()
                + e.history().iter().map(damaged).sum::<usize>()
        }
        let mut c = Counts {
            binaries: self.binary_count(),
            custom_icons: self.meta().custom_icons.as_ref().map_or(0, |i| i.icons.len()),
            deleted_objects: self.deleted_objects().len(),
            duplicate_uuids: self.duplicate_uuids().len(),
            ..Counts::default()
        };
        for g in self.groups() {
            c.groups += 1;
            for e in &g.group.entries {
                c.entries += 1;
                if g.in_recycle_bin {
                    c.entries_in_recycle_bin += 1;
                }
                c.history_entries += e.history().len();
                c.attachments += e.attachments.len();
                c.damaged_attachments += damaged(e);
            }
        }
        c
    }

    /// Format, cipher, KDF and counts.
    pub fn info(&self) -> Info {
        Info {
            version: self.header.version,
            cipher: self.header.cipher.name(),
            kdf: self.header.kdf.describe(),
            compression: self.header.compression,
            counts: self.counts(),
        }
    }

    /// The model back as an element tree: known elements in KeePass's order, each unknown
    /// element back in its place among same-named siblings. Values (times, protected
    /// strings, binary references) are written as read. The M2 writer builds on this.
    pub fn to_document(&self) -> Document {
        Document {
            root: self.file.to_element(),
        }
    }
}

/// Visit `root` and everything below it, parents before children, in document order, with
/// an explicit stack: a deep tree costs heap, not call stack.
/// Refuse a document whose groups nest deeper than [`crate::tree::MAX_GROUP_DEPTH`], the
/// depth edits stop at. The XML reader already stops at 256 levels; this keeps the model's
/// own walks (which recurse) within a few hundred frames on a small thread stack.
fn check_group_depth(root: &Element) -> kpz_kdbx::Result<()> {
    let Some(r) = root.child("Root") else {
        return Ok(());
    };
    let mut todo: Vec<(&Element, usize)> = r.children_named("Group").map(|g| (g, 0)).collect();
    while let Some((g, depth)) = todo.pop() {
        if depth > crate::tree::MAX_GROUP_DEPTH {
            return Err(kpz_kdbx::Error::LimitExceeded("group depth"));
        }
        todo.extend(g.children_named("Group").map(|c| (c, depth + 1)));
    }
    Ok(())
}

fn walk<'a>(root: &'a Group, bin: Option<Uuid>, f: &mut dyn FnMut(GroupItem<'a>)) {
    type Todo<'a> = (&'a Group, Option<&'a Group>, Vec<&'a str>, usize, bool);
    let mut todo: Vec<Todo<'a>> = vec![(root, None, Vec::new(), 0, false)];
    while let Some((g, parent, mut path, depth, in_bin)) = todo.pop() {
        path.push(g.name());
        let in_bin = in_bin || (bin.is_some() && g.uuid == bin);
        f(GroupItem {
            group: g,
            parent,
            path: path.clone(),
            depth,
            in_recycle_bin: in_bin,
        });
        // Reversed, so the first child is popped (and visited) first.
        for c in g.groups.iter().rev() {
            todo.push((c, Some(g), path.clone(), depth + 1, in_bin));
        }
    }
}

/// Decode `Meta/Binaries` (KDBX 3.1): base64 (line wrapping allowed), gzip when
/// `Compressed="True"`. All decoded binaries together may hold at most `budget` bytes;
/// beyond that the open fails with `LimitExceeded("attachments")`. A binary that does not
/// decode is kept as `None` (its attachments are reported damaged).
pub(crate) fn decode_v3_pool(binaries: &Element, budget: usize) -> kpz_kdbx::Result<Vec<V3Binary>> {
    let mut left = budget;
    let mut pool = Vec::new();
    for b in binaries.children_named("Binary") {
        let data = decode_v3_binary(b, left)?;
        if let Some(d) = &data {
            left = left.saturating_sub(d.len());
        }
        pool.push(V3Binary {
            id: b.attr("ID").map(str::to_owned),
            data,
        });
    }
    Ok(pool)
}

const OVER_BUDGET: kpz_kdbx::Error = kpz_kdbx::Error::LimitExceeded("attachments");

/// `Ok(None)` when the binary does not decode; `Err` when it is larger than `left`.
fn decode_v3_binary(b: &Element, left: usize) -> kpz_kdbx::Result<Option<SecretBytes>> {
    if !b.children.is_empty() {
        return Ok(None);
    }
    let stored = SecretBytes::new(match &b.value {
        Value::None => Vec::new(),
        Value::Text(t) => match decode_base64(t) {
            Some(v) => v,
            None => return Ok(None),
        },
        // The XML reader already removed base64 and the inner stream.
        Value::Protected(s) | Value::ProtectedBytes(s) => std::mem::take(&mut *s.open()),
        Value::SealedText(s) => match decode_base64(s.open_string().as_str()) {
            Some(v) => v,
            None => return Ok(None),
        },
    });
    let compressed = b
        .attr("Compressed")
        .is_some_and(|v| v.trim().eq_ignore_ascii_case("true"));
    // KeePass writes an empty attachment as an empty element even when it is marked
    // compressed: there is no gzip stream to read, the content is simply empty.
    if !compressed || stored.is_empty() {
        return if stored.len() > left {
            Err(OVER_BUDGET)
        } else {
            Ok(Some(stored))
        };
    }
    // Decompressed into a buffer that is wiped as it grows.
    match kpz_kdbx::gunzip(stored.as_bytes(), left) {
        Ok(out) => Ok(Some(out)),
        Err(kpz_kdbx::Error::LimitExceeded(_)) => Err(OVER_BUDGET),
        Err(_) => Ok(None),
    }
}

/// Version and counts only: no names, titles or values.
impl std::fmt::Debug for Vault {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Vault")
            .field("version", &self.header.version)
            .field("counts", &self.counts())
            .finish_non_exhaustive()
    }
}
