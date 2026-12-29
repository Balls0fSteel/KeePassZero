//! Merging a newer copy of the database into the open vault (D11; SECURITY_DESIGN.md
//! "Saving"): KeePass synchronize semantics, worked out from the public behaviour, not
//! from any GPL source (D5).
//!
//! Rules, in the order they run:
//!
//! 1. **Matching.** Objects match by UUID. A UUID that several current objects share in
//!    either vault, that is a group on one side and an entry on the other, or that is
//!    missing or nil, is never merged by guess: such objects are left as they are and
//!    counted in [`MergeReport::skipped_ambiguous`].
//! 2. **Groups** (parents before children). In both: name, notes, icon, flags, tags,
//!    custom data and unknown elements come from the side with the newer
//!    `LastModificationTime` (a missing or unparsed time counts as oldest; equal keeps
//!    ours); no history for groups. The side with the newer `LocationChanged` decides the
//!    parent, when that parent exists here and the move makes no cycle; a move records
//!    `PreviousParentGroup`. Only in `other`: added (its parent here, else our root),
//!    unless our `DeletedObjects` deleted it at or after its last change and nothing
//!    inside it changed after that; then it and its subtree stay deleted. A deleted group
//!    that `other` moved something into that we still have elsewhere is added all the same:
//!    the reverse of the rule in 4.
//! 3. **Entries.** In both: the newer `LastModificationTime` gives the current version;
//!    equal times keep ours. Histories are the union of both, plus the losing current
//!    version; a version is identified by its `LastModificationTime` and content (access
//!    times, usage count and location do not count), so the same version is kept once and
//!    different versions with the same time are both kept. Sorted oldest first, then the
//!    vault's history limits apply. Location as for groups. Attachments copied from
//!    `other` have their bytes added to our pool (identical data is shared). Only in
//!    `other`: added unless our deletion record is at or after its last change.
//! 4. **Deletions.** An entry only here is removed when `other` deleted it at or after its
//!    last change (modification or move). A group only here is removed likewise, and only
//!    when nothing inside it changed after the deletion and nothing inside it still exists
//!    in `other` (never lose data).
//! 5. **DeletedObjects:** union; a UUID we already list gets the later time.
//! 6. **Meta:** name, description, default user name, recycle bin and entry templates
//!    group follow their newer `*Changed` time; custom icons and custom data items are a
//!    union by UUID or key, the newer `LastModificationTime` winning where both have one
//!    (an icon only in `other` stays out when a deletion record names it at or after its
//!    last change); everything else stays ours.
//! 7. **Recycle bins** (after 4). A bin here is the group `Meta/RecycleBinUUID` names, if it
//!    exists and is not the root group, whether or not the bin is switched on. What one side
//!    deleted must not come back as a live entry:
//!    - Two different bins become one. The later `RecycleBinChanged` wins, and on a tie the
//!      smaller UUID, so every device picks the same. The other bin becomes a plain group
//!      directly inside the winner, with the winner's `RecycleBinChanged` as its
//!      `LocationChanged` unless it moved later. A winner that lay inside the other bin
//!      moves to the root group first.
//!    - A bin that only one side has or names stays the bin, also when the other side has no
//!      bin and a newer `RecycleBinChanged`. Only a side that still has the group and later
//!      stopped using it as the bin decides otherwise.
//!    - Where "equal keeps ours" would leave two devices with different places: with two
//!      bins, or when both sides deleted the object, equal `LocationChanged` prefers a place
//!      in a bin, then the smaller UUID of the parent.
//!    - Refused with [`EditError::ConflictingRecycleBins`], changing nothing: the bin of one
//!      side is an ordinary group on the other and holds something there that is in no bin
//!      and that the first side does not know as deleted (it would vanish into the bin); a
//!      bin's UUID does not name exactly one group; a bin is the other side's root group.
//!      With [`EditError::TooDeep`]: the inner bin would nest deeper than
//!      [`crate::MAX_GROUP_DEPTH`].
//!
//! The merge never stamps a time of its own: every time written comes from one of the two
//! files, so merging the same file twice changes nothing the second time.
//!
//! Secrets (D12): objects copied from `other` carry values sealed under `other`'s session
//! key. Before [`Vault::merge`] returns, successful or not, the whole model is brought back
//! under this vault's key ([`crate::model::KeePassFile::seal`]), so nothing in this vault
//! depends on `other`'s key afterwards. Comparisons open sealed values into wiped buffers.

use std::collections::{HashMap, HashSet};

use kpz_kdbx::secret::{Sealed, SessionKey};
use kpz_kdbx::xml::{Element, Value};

use crate::model::{DeletedObjects, Entry, Group, History, Meta, Times};
use crate::time::{Time, Timestamp};
use crate::tree::EditError;
use crate::uuid::Uuid;
use crate::vault::Vault;

/// What a merge changed. Counts only, no content.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct MergeReport {
    pub entries_added: usize,
    pub entries_updated: usize,
    pub entries_moved: usize,
    pub entries_deleted: usize,
    pub groups_added: usize,
    pub groups_updated: usize,
    pub groups_moved: usize,
    pub groups_deleted: usize,
    /// Older versions added to entry histories.
    pub history_added: usize,
    /// Deletion records added, or moved to a later time.
    pub deleted_records: usize,
    pub meta_updated: bool,
    /// UUIDs (and objects without one in `other`) left alone because they do not name
    /// exactly one object. Not a change.
    pub skipped_ambiguous: usize,
}

impl MergeReport {
    /// Whether the merge changed the vault (skipped objects are not a change).
    pub fn changed(&self) -> bool {
        MergeReport {
            skipped_ambiguous: 0,
            ..self.clone()
        } != MergeReport::default()
    }
}

// ------------------------------------------------------------------ small helpers

pub(crate) fn tv(t: Option<&Time>) -> Option<Timestamp> {
    t.and_then(Time::value)
}

fn lmt(t: Option<&Times>) -> Option<Timestamp> {
    tv(t.and_then(|t| t.last_modification_time.as_ref()))
}

pub(crate) fn loc(t: Option<&Times>) -> Option<Timestamp> {
    tv(t.and_then(|t| t.location_changed.as_ref()))
}

/// Last change of any kind: modification or move.
pub(crate) fn touched(t: Option<&Times>) -> Option<Timestamp> {
    lmt(t).max(loc(t))
}

fn set_location(times: &mut Option<Times>, t: Option<Time>) {
    times.get_or_insert_with(Times::default).location_changed = t;
}

/// A deletion at `d` wins over an object last changed at `t` (missing counts as oldest).
fn deletion_wins(d: Option<Timestamp>, t: Option<Timestamp>) -> bool {
    d.is_some_and(|d| t <= Some(d))
}

/// Something inside `g` (not `g` itself) changed after `d`.
fn changed_inside_after(g: &Group, d: Timestamp) -> bool {
    g.entries.iter().any(|e| touched(e.times.as_ref()) > Some(d))
        || g.groups
            .iter()
            .any(|c| touched(c.times.as_ref()) > Some(d) || changed_inside_after(c, d))
}

/// A group deleted at `d` may go: neither it nor anything inside changed after `d`, and
/// the deleting side knew every object inside (`known`: it recorded the object's
/// deletion or still has it). An object the deleting side never saw (added on the other
/// side, even before the deletion by the clocks) keeps the group: never lose data (D11).
fn group_deletion_wins(g: &Group, d: Option<Timestamp>, known: &dyn Fn(&Uuid) -> bool) -> bool {
    match d {
        Some(d) => {
            deletion_wins(Some(d), touched(g.times.as_ref()))
                && !changed_inside_after(g, d)
                && !any_inside(g, &|id| !known(id))
        }
        None => false,
    }
}

/// Whether any group or entry strictly inside `g` satisfies `f`.
fn any_inside(g: &Group, f: &dyn Fn(&Uuid) -> bool) -> bool {
    g.entries.iter().any(|e| f(&e.id())) || g.groups.iter().any(|c| f(&c.id()) || any_inside(c, f))
}

/// (groups, entries) in `g`, `g` included.
fn count_tree(g: &Group) -> (usize, usize) {
    g.groups
        .iter()
        .map(count_tree)
        .fold((1, g.entries.len()), |(a, b), (c, d)| (a + c, b + d))
}

fn find_entry<'a>(g: &'a Group, id: &Uuid) -> Option<&'a Entry> {
    g.entries
        .iter()
        .find(|e| e.uuid.as_ref() == Some(id))
        .or_else(|| g.groups.iter().find_map(|c| find_entry(c, id)))
}

fn find_group<'a>(g: &'a Group, id: &Uuid) -> Option<&'a Group> {
    if g.uuid.as_ref() == Some(id) {
        return Some(g);
    }
    g.groups.iter().find_map(|c| find_group(c, id))
}

/// UUIDs of current groups and entries; objects without a (non-nil) UUID are counted.
#[derive(Default)]
struct Index {
    groups: HashSet<Uuid>,
    entries: HashSet<Uuid>,
    missing: usize,
}

impl Index {
    fn of(v: &Vault) -> Index {
        let mut ix = Index::default();
        // Explicit stack: the order of insertion into sets does not matter, the counts do not
        // depend on it, and a deep tree costs heap rather than call stack.
        let mut todo = vec![v.root()];
        while let Some(g) = todo.pop() {
            match g.uuid.and_then(Uuid::non_nil) {
                Some(id) => {
                    ix.groups.insert(id);
                }
                None => ix.missing += 1,
            }
            for e in &g.entries {
                match e.uuid.and_then(Uuid::non_nil) {
                    Some(id) => {
                        ix.entries.insert(id);
                    }
                    None => ix.missing += 1,
                }
            }
            todo.extend(g.groups.iter());
        }
        ix
    }

    fn contains(&self, id: &Uuid) -> bool {
        self.groups.contains(id) || self.entries.contains(id)
    }
}

/// Latest parsed deletion time per UUID.
pub(crate) fn deletions(v: &Vault) -> HashMap<Uuid, Timestamp> {
    let mut out: HashMap<Uuid, Timestamp> = HashMap::new();
    for d in v.deleted_objects() {
        if let (Some(id), Some(t)) = (d.uuid, tv(d.deletion_time.as_ref())) {
            let slot = out.entry(id).or_insert(t);
            *slot = (*slot).max(t);
        }
    }
    out
}

/// An entry as compared between versions: no history, no access time, usage count or
/// location, attachments without their pool reference (their bytes are compared apart).
/// What apps write differently for the same content does not count: the order of fields
/// and attachments, the protection flag of a field (apps differ, for example, in
/// whether an empty password is marked protected), a default that one app writes and another
/// leaves out (icon 0, auto-type on, an empty standard field), and how tags are separated and
/// ordered (`a;b` and `b,a` are the same tags). Fields compare by name and value (every
/// value sealed under `key` for the comparison, so the protection flag does not count).
fn comparable(e: &Entry, key: &SessionKey) -> Element {
    let mut c = e.clone();
    let mut tags = e.tags();
    tags.sort_unstable();
    tags.dedup();
    c.tags = (!tags.is_empty()).then(|| tags.join(";"));
    for f in &mut c.fields {
        f.value = Value::Protected(Sealed::text(key, f.reveal().as_str()));
        f.value_attrs.retain(|(k, _)| k != "Protected");
    }
    c.fields.retain(|f| {
        !(matches!(
            f.key.as_str(),
            "Title" | "UserName" | "Password" | "URL" | "Notes"
        ) && f.reveal().as_str().is_empty())
    });
    c.icon_id = c.icon_id.filter(|id| *id != 0);
    if let Some(a) = c.auto_type.as_mut() {
        a.enabled = a.enabled.filter(|on| !on);
        a.data_transfer_obfuscation = a.data_transfer_obfuscation.filter(|n| *n != 0);
    }
    c.fields.sort_by(|a, b| a.key.cmp(&b.key));
    c.attachments.sort_by(|a, b| a.name.cmp(&b.name));
    c.history = None;
    c.previous_parent_group = None;
    if let Some(t) = c.times.as_mut() {
        t.last_access_time = None;
        t.usage_count = None;
        t.location_changed = None;
    }
    for a in &mut c.attachments {
        a.value_attrs.retain(|(k, _)| k != "Ref");
    }
    // KDBX 3.1 and 4 encode the same instant differently.
    crate::save::times_entry(&mut c);
    let mut el = c.to_element();
    drop_empty(&mut el);
    el
}

/// Remove empty elements (no attributes, text or children), deepest first: an app may
/// write `<DefaultSequence/>` where another writes nothing, with the same meaning.
fn drop_empty(e: &mut Element) {
    for c in &mut e.children {
        drop_empty(c);
    }
    e.children.retain(|c| {
        !(c.attrs.is_empty()
            && c.children.is_empty()
            && match &c.value {
                Value::None => true,
                Value::Text(t) => t.is_empty(),
                _ => false,
            })
    });
}

fn by_name(e: &Entry) -> Vec<&crate::model::Attachment> {
    let mut v: Vec<_> = e.attachments.iter().collect();
    v.sort_by(|x, y| x.name.cmp(&y.name));
    v
}

/// Same `LastModificationTime` and same content (attachment bytes included).
pub(crate) fn same_version(va: &Vault, a: &Entry, vb: &Vault, b: &Entry) -> bool {
    lmt(a.times.as_ref()) == lmt(b.times.as_ref())
        && a.attachments.len() == b.attachments.len()
        && by_name(a)
            .into_iter()
            .zip(by_name(b))
            .all(|(x, y)| x.name == y.name && va.binary_data(x) == vb.binary_data(y))
        && comparable(a, &va.key) == comparable(b, &va.key)
}

/// A group's own properties as an element (children and location left out).
pub(crate) fn group_shell(g: &mut Group) -> Element {
    let entries = std::mem::take(&mut g.entries);
    let groups = std::mem::take(&mut g.groups);
    let mut c = g.clone();
    g.entries = entries;
    g.groups = groups;
    c.previous_parent_group = None;
    if let Some(t) = c.times.as_mut() {
        t.location_changed = None;
    }
    c.to_element()
}

/// One history candidate: a version from this vault or from `other`.
#[derive(Clone, Copy)]
enum Version<'a> {
    Ours(&'a Entry),
    Theirs(&'a Entry),
}

impl<'a> Version<'a> {
    fn entry(self) -> &'a Entry {
        match self {
            Version::Ours(e) | Version::Theirs(e) => e,
        }
    }
}

fn same(ours: &Vault, theirs: &Vault, a: Version<'_>, b: Version<'_>) -> bool {
    let vault = |v: Version<'_>| match v {
        Version::Ours(_) => ours,
        Version::Theirs(_) => theirs,
    };
    same_version(vault(a), a.entry(), vault(b), b.entry())
}

fn without_history(e: &Entry) -> Entry {
    let mut c = e.clone();
    c.history = None;
    c
}

// ------------------------------------------------------------------ recycle bins

/// The recycle bins of the two sides and the groups in them, the bins included.
struct Bins {
    ours: Option<Uuid>,
    theirs: Option<Uuid>,
    in_ours: HashSet<Uuid>,
    in_theirs: HashSet<Uuid>,
}

impl Bins {
    fn of(ours: &Vault, theirs: &Vault) -> Bins {
        let inside = |v: &Vault, bin: Option<Uuid>| {
            let mut out = HashSet::new();
            let mut todo: Vec<&Group> = bin.and_then(|b| find_group(v.root(), &b)).into_iter().collect();
            while let Some(g) = todo.pop() {
                out.insert(g.id());
                todo.extend(g.groups.iter());
            }
            out
        };
        let (a, b) = (ours.bin_group(), theirs.bin_group());
        Bins {
            ours: a,
            theirs: b,
            in_ours: inside(ours, a),
            in_theirs: inside(theirs, b),
        }
    }

    /// Both sides have a bin, and not the same one.
    fn two(&self) -> bool {
        matches!((self.ours, self.theirs), (Some(a), Some(b)) if a != b)
    }
}

/// Whether using `bin`, the recycle bin of `other`, as one in `v` too would hide something
/// that is in no bin: an object in that group, outside the bin of `v` (`in_bin`), that
/// `other` neither has in its bin (`in_other_bin`) nor moved elsewhere later nor deleted.
fn hides_live(
    v: &Vault,
    in_bin: &HashSet<Uuid>,
    bin: &Uuid,
    other: &Vault,
    in_other_bin: &HashSet<Uuid>,
    other_deleted: &HashMap<Uuid, Timestamp>,
) -> bool {
    if in_bin.contains(bin) {
        return false;
    }
    let Some(top) = find_group(v.root(), bin) else {
        return false;
    };
    // For each object of `other`: whether it is in the bin there, and its last move.
    let mut there: HashMap<Uuid, (bool, Option<Timestamp>)> = HashMap::new();
    let mut todo = vec![other.root()];
    while let Some(g) = todo.pop() {
        let binned = in_other_bin.contains(&g.id());
        there.insert(g.id(), (binned, loc(g.times.as_ref())));
        for e in &g.entries {
            there.insert(e.id(), (binned, loc(e.times.as_ref())));
        }
        todo.extend(g.groups.iter());
    }
    let safe = |id: &Uuid, times: Option<&Times>| match there.get(id) {
        Some((binned, moved)) => *binned || *moved > loc(times),
        None => deletion_wins(other_deleted.get(id).copied(), touched(times)),
    };
    let mut todo = vec![top];
    while let Some(g) = todo.pop() {
        if g.entries.iter().any(|e| !safe(&e.id(), e.times.as_ref())) {
            return true;
        }
        for c in g.groups.iter().filter(|c| !in_bin.contains(&c.id())) {
            if !safe(&c.id(), c.times.as_ref()) {
                return true;
            }
            todo.push(c);
        }
    }
    false
}

/// Move group `id` into `to`, if it is not there, and date its place `at` unless that is
/// older. Returns whether it moved.
fn put_group(
    v: &mut Vault,
    pos: &mut Locator,
    id: &Uuid,
    to: &Uuid,
    at: Option<&Time>,
) -> Result<bool, EditError> {
    let from = pos.group_parent(v, id)?;
    let moves = from != *to;
    if moves {
        let mut g = pos.take_group(v, id)?;
        if !from.is_nil() {
            g.previous_parent_group = Some(from);
        }
        pos.push_group(v, to, g)?;
    }
    let g = pos.group_mut(v, id)?;
    if tv(at) > loc(g.times.as_ref()) {
        set_location(&mut g.times, at.cloned());
    }
    Ok(moves)
}

// ------------------------------------------------------------------ locating objects

/// Where one group sits: how many groups use its UUID, the child indices from the root
/// (empty for the root) and its parent's UUID. Path and parent count only while `count`
/// is 1.
struct GroupAt {
    count: usize,
    path: Vec<usize>,
    parent: Uuid,
}

/// Index over the vault being merged into, so that finding an object by UUID costs a hash
/// lookup instead of a walk of the whole tree. Built once and kept in step with the merge's
/// own changes: an entry holds the UUID of its group, a group the child indices from the
/// root. Removing a group shifts its siblings' indices, so the group paths are rebuilt
/// (walking groups only) at the next lookup.
///
/// Every lookup gives what the linear walk in `tree.rs` gives, including its errors. An
/// object whose UUID is not unique, and any vault with a group lacking a (non-nil) UUID,
/// are left to the old walks, so odd files behave as before.
struct Locator {
    fast: bool,
    stale: bool,
    groups: HashMap<Uuid, GroupAt>,
    /// Entry UUID to (number of entries with it, UUID of the group holding the last seen).
    entries: HashMap<Uuid, (usize, Uuid)>,
}

fn group_at<'a>(root: &'a Group, path: &[usize]) -> Option<&'a Group> {
    path.iter().try_fold(root, |g, i| g.groups.get(*i))
}

fn group_at_mut<'a>(root: &'a mut Group, path: &[usize]) -> Option<&'a mut Group> {
    path.iter().try_fold(root, |g, i| g.groups.get_mut(*i))
}

impl Locator {
    fn of(v: &Vault) -> Locator {
        let mut pos = Locator {
            fast: v.root().uuid.and_then(Uuid::non_nil).is_some(),
            stale: false,
            groups: HashMap::new(),
            entries: HashMap::new(),
        };
        if pos.fast {
            pos.scan(v, true);
        }
        pos
    }

    /// Walk the groups (and, first time, the entries); explicit stack.
    fn scan(&mut self, v: &Vault, with_entries: bool) {
        self.groups.clear();
        let mut todo: Vec<(&Group, Vec<usize>, Uuid)> = vec![(v.root(), Vec::new(), Uuid::NIL)];
        while let Some((g, path, parent)) = todo.pop() {
            let Some(id) = g.uuid.and_then(Uuid::non_nil) else {
                // No usable identity: stop indexing, the old walks take over.
                self.fast = false;
                return;
            };
            if with_entries {
                for e in &g.entries {
                    if let Some(eid) = e.uuid {
                        let slot = self.entries.entry(eid).or_insert((0, id));
                        slot.0 += 1;
                        slot.1 = id;
                    }
                }
            }
            for (i, c) in g.groups.iter().enumerate() {
                let mut p = path.clone();
                p.push(i);
                todo.push((c, p, id));
            }
            let at = self.groups.entry(id).or_insert(GroupAt {
                count: 0,
                path: Vec::new(),
                parent,
            });
            at.count += 1;
            at.path = path;
            at.parent = parent;
        }
        self.stale = false;
    }

    fn fresh(&mut self, v: &Vault) {
        if self.fast && self.stale {
            self.scan(v, false);
        }
    }

    /// How many current groups and entries use this UUID.
    fn uses(&mut self, v: &Vault, id: &Uuid) -> (usize, usize) {
        self.fresh(v);
        if !self.fast {
            return v.uuid_uses(id);
        }
        (
            self.groups.get(id).map_or(0, |g| g.count),
            self.entries.get(id).map_or(0, |e| e.0),
        )
    }

    /// `Vault::unique` (same errors) on the indexed counts.
    fn unique(&mut self, v: &Vault, id: &Uuid, group: bool) -> Result<(), EditError> {
        let (g, e) = self.uses(v, id);
        let (mine, other) = if group { (g, e) } else { (e, g) };
        match (mine, other) {
            (0, _) if group => Err(EditError::NoSuchGroup),
            (0, _) => Err(EditError::NoSuchEntry),
            (1, 0) => Ok(()),
            _ => Err(EditError::Ambiguous),
        }
    }

    /// Path of the group holding entry `id` (which exists exactly once), when the holder is
    /// identified by its UUID alone.
    fn holder(&self, id: &Uuid) -> Option<&[usize]> {
        let (_, parent) = self.entries.get(id)?;
        let at = self.groups.get(parent)?;
        (at.count == 1).then_some(at.path.as_slice())
    }

    /// First group with this UUID, as `find_group` finds it.
    fn group<'v>(&mut self, v: &'v Vault, id: &Uuid) -> Option<&'v Group> {
        self.fresh(v);
        if self.fast {
            match self.groups.get(id) {
                None => return None,
                Some(at) if at.count == 1 => return group_at(v.root(), &at.path),
                Some(_) => {}
            }
        }
        find_group(v.root(), id)
    }

    /// First entry with this UUID, as `find_entry` finds it.
    fn entry<'v>(&mut self, v: &'v Vault, id: &Uuid) -> Option<&'v Entry> {
        self.fresh(v);
        if self.fast {
            match self.entries.get(id) {
                None => return None,
                Some((1, _)) => {
                    if let Some(path) = self.holder(id) {
                        let g = group_at(v.root(), path)?;
                        return g.entries.iter().find(|e| e.uuid.as_ref() == Some(id));
                    }
                }
                Some(_) => {}
            }
        }
        find_entry(v.root(), id)
    }

    /// `Vault::group_mut`.
    fn group_mut<'v>(&mut self, v: &'v mut Vault, id: &Uuid) -> Result<&'v mut Group, EditError> {
        if !self.fast {
            return v.group_mut(id);
        }
        self.unique(v, id, true)?;
        match self.groups.get(id) {
            Some(at) => group_at_mut(&mut v.file.root.group, &at.path).ok_or(EditError::NoSuchGroup),
            None => Err(EditError::NoSuchGroup),
        }
    }

    /// `Merger`'s container: the root for the root's UUID, else the only group with it.
    fn container_mut<'v>(&mut self, v: &'v mut Vault, id: &Uuid) -> Result<&'v mut Group, EditError> {
        if *id == v.root_id() {
            Ok(&mut v.file.root.group)
        } else {
            self.group_mut(v, id)
        }
    }

    /// `Vault::entry_mut`.
    fn entry_mut<'v>(&mut self, v: &'v mut Vault, id: &Uuid) -> Result<&'v mut Entry, EditError> {
        if !self.fast {
            return v.entry_mut(id);
        }
        self.unique(v, id, false)?;
        let Some(path) = self.holder(id) else {
            return v.entry_mut(id);
        };
        group_at_mut(&mut v.file.root.group, path)
            .and_then(|g| g.entries.iter_mut().find(|e| e.uuid.as_ref() == Some(id)))
            .ok_or(EditError::NoSuchEntry)
    }

    /// `Vault::entry_parent`.
    fn entry_parent(&mut self, v: &Vault, id: &Uuid) -> Result<Uuid, EditError> {
        if !self.fast {
            return v.entry_parent(id);
        }
        self.unique(v, id, false)?;
        self.entries.get(id).map(|e| e.1).ok_or(EditError::NoSuchEntry)
    }

    /// `Vault::group_parent`.
    fn group_parent(&mut self, v: &Vault, id: &Uuid) -> Result<Uuid, EditError> {
        if !self.fast {
            return v.group_parent(id);
        }
        self.unique(v, id, true)?;
        match self.groups.get(id) {
            Some(at) if !at.path.is_empty() => Ok(at.parent),
            _ => Err(EditError::RootGroup),
        }
    }

    /// `Vault::is_within`: whether `group` is `ancestor` or lies inside it.
    fn is_within(&mut self, v: &Vault, group: &Uuid, ancestor: &Uuid) -> bool {
        self.fresh(v);
        if self.fast && self.groups.get(ancestor).is_some_and(|a| a.count == 1) {
            // Climb from `group`; every group on the way must be identified by its UUID.
            let mut cur = *group;
            loop {
                if cur == *ancestor {
                    return true;
                }
                match self.groups.get(&cur) {
                    Some(at) if at.count == 1 => {
                        if at.path.is_empty() {
                            return false;
                        }
                        cur = at.parent;
                    }
                    _ => break,
                }
            }
        }
        v.is_within(group, ancestor)
    }

    /// Remove the only entry with this UUID and return it.
    fn take_entry(&mut self, v: &mut Vault, id: &Uuid) -> Result<Entry, EditError> {
        if !self.fast {
            return v.take_entry(id);
        }
        self.unique(v, id, false)?;
        let e = match self.holder(id) {
            Some(path) => {
                let g = group_at_mut(&mut v.file.root.group, path).ok_or(EditError::NoSuchEntry)?;
                let i = g
                    .entries
                    .iter()
                    .position(|e| e.uuid.as_ref() == Some(id))
                    .ok_or(EditError::NoSuchEntry)?;
                g.entries.remove(i)
            }
            None => v.take_entry(id)?,
        };
        self.entries.remove(id); // unique: the only one
        Ok(e)
    }

    /// Add an entry at the end of the group `to` (the container rule of `container_mut`).
    fn push_entry(&mut self, v: &mut Vault, to: &Uuid, e: Entry) -> Result<(), EditError> {
        let eid = e.uuid;
        self.container_mut(v, to)?.entries.push(e);
        if let Some(eid) = eid {
            let slot = self.entries.entry(eid).or_insert((0, *to));
            slot.0 += 1;
            slot.1 = *to;
        }
        Ok(())
    }

    /// Add a group at the end of the group `to`: a new one, or one moved with its subtree.
    fn push_group(&mut self, v: &mut Vault, to: &Uuid, g: Group) -> Result<(), EditError> {
        self.fresh(v);
        let gid = g.uuid;
        // A moved group brings its subtree, which the index (rebuilt without it since it
        // was taken out) does not know: rebuild at the next lookup.
        let has_children = !g.groups.is_empty();
        let to_path = if *to == v.root_id() {
            Some(Vec::new())
        } else {
            self.groups
                .get(to)
                .filter(|a| a.count == 1)
                .map(|a| a.path.clone())
        };
        let parent = self.container_mut(v, to)?;
        let mut path = to_path;
        if let Some(p) = &mut path {
            p.push(parent.groups.len());
        }
        parent.groups.push(g);
        if has_children {
            self.stale = true;
        } else if let (true, Some(gid)) = (self.fast, gid) {
            match path {
                Some(path) => {
                    let at = self.groups.entry(gid).or_insert(GroupAt {
                        count: 0,
                        path: Vec::new(),
                        parent: *to,
                    });
                    at.count += 1;
                    at.path = path;
                    at.parent = *to;
                }
                None => self.stale = true,
            }
        }
        Ok(())
    }

    /// Remove the only group with this UUID, with everything in it, to put it back
    /// elsewhere (a move): entries inside keep their holders.
    fn take_group(&mut self, v: &mut Vault, id: &Uuid) -> Result<Group, EditError> {
        if !self.fast {
            return v.take_group(id);
        }
        self.unique(v, id, true)?;
        if v.file.root.group.uuid.as_ref() == Some(id) {
            return Err(EditError::RootGroup);
        }
        let path = self.groups.get(id).map(|a| a.path.clone()).unwrap_or_default();
        let Some((last, parent_path)) = path.split_last() else {
            return v.take_group(id);
        };
        let p = group_at_mut(&mut v.file.root.group, parent_path).ok_or(EditError::NoSuchGroup)?;
        if *last >= p.groups.len() {
            return Err(EditError::NoSuchGroup);
        }
        self.stale = true; // siblings after it shift
        Ok(p.groups.remove(*last))
    }

    /// Like [`Locator::take_group`], for a group that is deleted: what was inside is gone.
    fn delete_group(&mut self, v: &mut Vault, id: &Uuid) -> Result<Group, EditError> {
        let g = self.take_group(v, id)?;
        if self.fast {
            let mut todo = vec![&g];
            while let Some(g) = todo.pop() {
                for e in &g.entries {
                    if let Some(eid) = e.uuid
                        && let Some(slot) = self.entries.get_mut(&eid)
                    {
                        slot.0 = slot.0.saturating_sub(1);
                        if slot.0 == 0 {
                            self.entries.remove(&eid);
                        }
                    }
                }
                todo.extend(g.groups.iter());
            }
        }
        Ok(g)
    }
}

// ------------------------------------------------------------------ the merge

impl Vault {
    /// Merge `other` (typically the file as it is now on disk, changed by another app or
    /// device) into this vault. See the module documentation for the rules.
    ///
    /// `now` is accepted for the interface; the merge takes every time it writes from one
    /// of the two files.
    pub fn merge(&mut self, other: &Vault, now: Timestamp) -> Result<MergeReport, EditError> {
        let bins = Bins::of(self, other);
        // Two bins can turn out to nest too deep only at the end: go back then.
        let before = bins.two().then(|| self.clone());
        let result = self.merge_from(other, &bins, now);
        if let (Err(_), Some(before)) = (&result, before) {
            *self = before;
        }
        // Everything taken from `other` under our key (D12), also after a refused step.
        let key = self.key.clone();
        self.file.seal(&key);
        result
    }

    fn merge_from(&mut self, other: &Vault, bins: &Bins, now: Timestamp) -> Result<MergeReport, EditError> {
        let _ = now;
        let mut r = MergeReport::default();
        // Importing an attachment moves a 3.1 pool to KDBX 4 form; refuse up front when
        // that would lose anything. (Entries cloned before the move keep their pool
        // index; a save writes every `Ref` from it.)
        if !self.pool_convertible() || !other.references_convertible() {
            return Err(EditError::CannotConvertPool);
        }
        self.check_extensions(other)?;

        let ours = Index::of(self);
        let theirs = Index::of(other);
        let mut ambiguous: HashSet<Uuid> = self
            .duplicate_uuids()
            .into_iter()
            .chain(other.duplicate_uuids())
            .collect();
        ambiguous.extend(ours.groups.intersection(&theirs.entries).copied());
        ambiguous.extend(ours.entries.intersection(&theirs.groups).copied());
        ambiguous.remove(&Uuid::NIL);
        r.skipped_ambiguous = ambiguous.len() + theirs.missing;
        ambiguous.insert(Uuid::NIL);

        let our_root = self.root_id();
        let their_root = other.root_id();
        let our_deleted = deletions(self);
        let their_deleted = deletions(other);
        let unsafe_bins = bins.ours == Some(their_root)
            || bins.theirs == Some(our_root)
            || bins.two()
                && ([bins.ours, bins.theirs]
                    .iter()
                    .flatten()
                    .any(|b| ambiguous.contains(b))
                    || bins.theirs.is_some_and(|b| {
                        hides_live(self, &bins.in_ours, &b, other, &bins.in_theirs, &their_deleted)
                    })
                    || bins.ours.is_some_and(|b| {
                        hides_live(other, &bins.in_theirs, &b, self, &bins.in_ours, &our_deleted)
                    }));
        if unsafe_bins {
            return Err(EditError::ConflictingRecycleBins);
        }
        let mut pos = Locator::of(self);
        let m = Merger {
            other,
            bins,
            ambiguous: &ambiguous,
            our_root,
            their_root,
        };

        // 2. Groups, parents before children.
        if our_root == their_root && !ambiguous.contains(&our_root) {
            m.group_content(self, &mut pos, other.root(), &mut r)?;
        }
        let mut skipped: HashSet<Uuid> = HashSet::new();
        for item in other.groups() {
            let Some(parent) = item.parent else {
                continue; // the root group
            };
            let og = item.group;
            let id = og.id();
            if ambiguous.contains(&id) || id == our_root || id == their_root {
                continue;
            }
            // Inside a subtree whose deletion here is honoured: what exists here is still
            // merged but not moved; the rest stays deleted.
            let parent_gone = skipped.contains(&parent.id());
            let target = if parent_gone {
                None
            } else {
                m.place(self, &mut pos, &parent.id())
            };
            if pos.uses(self, &id) == (1, 0) {
                m.group_content(self, &mut pos, og, &mut r)?;
                m.group_location(self, &mut pos, og, &parent.id(), target, &mut r)?;
            } else if parent_gone
                || group_deletion_wins(og, our_deleted.get(&id).copied(), &|x| {
                    our_deleted.contains_key(x) || ours.contains(x)
                }) && !m.fills(self, &mut pos, og)
            {
                skipped.insert(id);
            } else {
                let mut g = og.clone();
                g.entries.clear();
                g.groups.clear();
                let to = target.unwrap_or_else(|| m.lost_and_found(self, &mut pos, &parent.id()));
                pos.push_group(self, &to, g)?;
                r.groups_added += 1;
            }
        }

        // 3. Entries.
        for item in other.entries(true) {
            let oe = item.entry;
            let id = oe.id();
            let pid = item.group.id();
            if ambiguous.contains(&id) {
                continue;
            }
            let parent_gone = skipped.contains(&pid);
            let target = if parent_gone {
                None
            } else {
                m.place(self, &mut pos, &pid)
            };
            if pos.uses(self, &id) == (0, 1) {
                m.entry_content(self, &mut pos, oe, &mut r)?;
                m.entry_location(self, &mut pos, oe, &pid, target, &mut r)?;
            } else if !parent_gone
                && !deletion_wins(our_deleted.get(&id).copied(), touched(oe.times.as_ref()))
            {
                let e = m.import(self, oe);
                let to = target.unwrap_or_else(|| m.lost_and_found(self, &mut pos, &pid));
                pos.push_entry(self, &to, e)?;
                r.entries_added += 1;
            }
        }

        // 4. Deletions made in `other`.
        let mine: Vec<(Uuid, Option<Timestamp>)> = self
            .entries(true)
            .iter()
            .map(|i| (i.entry.id(), touched(i.entry.times.as_ref())))
            .collect();
        for (id, t) in mine {
            if ambiguous.contains(&id) || theirs.contains(&id) {
                continue;
            }
            if deletion_wins(their_deleted.get(&id).copied(), t) {
                pos.take_entry(self, &id)?;
                r.entries_deleted += 1;
            }
        }
        let group_ids: Vec<Uuid> = self.groups().iter().skip(1).map(|g| g.group.id()).collect();
        for id in group_ids.into_iter().rev() {
            if ambiguous.contains(&id) || theirs.contains(&id) || id == our_root {
                continue;
            }
            let Some(g) = pos.group(self, &id) else {
                continue;
            };
            let blocked = |x: &Uuid| ambiguous.contains(x) || theirs.contains(x);
            if !group_deletion_wins(g, their_deleted.get(&id).copied(), &|x| {
                their_deleted.contains_key(x) || theirs.contains(x)
            }) || any_inside(g, &blocked)
            {
                continue;
            }
            let (groups, entries) = count_tree(g);
            pos.delete_group(self, &id)?;
            r.groups_deleted += groups;
            r.entries_deleted += entries;
        }

        // 7. One recycle bin (what is left of the two decides).
        let bin = self.join_bins(other, bins, &mut pos, &ours, &theirs, &mut r)?;

        // 5. Deletion records.
        r.deleted_records = self.merge_deleted_objects(other);

        // 6. Meta.
        r.meta_updated = self.merge_meta(other, bin);

        Ok(r)
    }

    /// The group that is the recycle bin of the merged vault, with the other side's bin
    /// moved into it. Nil: there was one and it is deleted. `None`: the newer settings decide.
    fn join_bins(
        &mut self,
        other: &Vault,
        bins: &Bins,
        pos: &mut Locator,
        ours: &Index,
        theirs: &Index,
        r: &mut MergeReport,
    ) -> Result<Option<Uuid>, EditError> {
        let our_time = self.meta().recycle_bin_changed.clone();
        let their_time = other.meta().recycle_bin_changed.clone();
        let (a, b) = (tv(our_time.as_ref()), tv(their_time.as_ref()));
        let mut left = |bin: Option<Uuid>| bin.filter(|id| pos.uses(self, id) == (1, 0));
        let (x, y) = match (left(bins.ours), left(bins.theirs)) {
            (Some(x), Some(y)) if x != y => (x, y),
            (Some(x), None) => {
                let dropped = bins.theirs.is_none() && theirs.groups.contains(&x) && b > a;
                return Ok((!dropped).then_some(x));
            }
            (None, Some(y)) => {
                let dropped = bins.ours.is_none() && ours.groups.contains(&y) && a > b;
                return Ok((!dropped).then_some(y));
            }
            (Some(x), _) => return Ok(Some(x)),
            (None, None) => {
                // A name that never led to a group stays as it is.
                let had = bins.ours.is_some() || bins.theirs.is_some();
                return Ok(had.then_some(Uuid::NIL));
            }
        };
        let (winner, inner, at) = if b > a || (a == b && y < x) {
            (y, x, their_time)
        } else {
            (x, y, our_time)
        };
        let mut moved = |id: &Uuid, moves: bool| {
            // One that is new here counts as added only.
            r.groups_moved += usize::from(moves && ours.groups.contains(id));
        };
        if pos.is_within(self, &winner, &inner) {
            let root = self.root_id();
            moved(&winner, put_group(self, pos, &winner, &root, at.as_ref())?);
        }
        moved(&inner, put_group(self, pos, &inner, &winner, at.as_ref())?);
        let levels = pos.group(self, &inner).map_or(0, crate::tree::height);
        if self.group_depth(&winner).unwrap_or(0) + levels > crate::tree::MAX_GROUP_DEPTH {
            return Err(EditError::TooDeep);
        }
        Ok(Some(winner))
    }

    /// These containers have no field-level merge rules for extensions. Accept
    /// incoming extensions only if we already retain them or copy the record whole.
    fn check_extensions(&self, other: &Vault) -> Result<(), EditError> {
        fn covered<T: PartialEq>(ours: &[T], theirs: &[T]) -> bool {
            theirs.is_empty() || ours == theirs
        }
        let conflict = EditError::UnmergeableExtensions;
        if !covered(&self.meta().unknown, &other.meta().unknown)
            || !covered(&self.meta().attrs, &other.meta().attrs)
        {
            return Err(conflict);
        }
        if let Some(records) = &other.file.root.deleted_objects {
            let ours = self.file.root.deleted_objects.as_ref();
            if !covered(ours.map_or(&[], |d| d.unknown.as_slice()), &records.unknown)
                || !covered(ours.map_or(&[], |d| d.attrs.as_slice()), &records.attrs)
            {
                return Err(conflict);
            }
            // Our records by UUID, built when the first record with extensions asks.
            let mut ours_by_id: Option<HashMap<Uuid, Vec<&crate::model::DeletedObject>>> = None;
            for record in &records.objects {
                if record.unknown.is_empty() && record.attrs.is_empty() {
                    continue;
                }
                let Some(id) = record.uuid else {
                    return Err(conflict);
                };
                let by_id = ours_by_id.get_or_insert_with(|| {
                    let mut m: HashMap<Uuid, Vec<&crate::model::DeletedObject>> = HashMap::new();
                    for d in self.deleted_objects() {
                        if let Some(id) = d.uuid {
                            m.entry(id).or_default().push(d);
                        }
                    }
                    m
                });
                if by_id.get(&id).is_some_and(|same| {
                    same.iter()
                        .any(|d| !covered(&d.unknown, &record.unknown) || !covered(&d.attrs, &record.attrs))
                }) {
                    return Err(conflict);
                }
            }
        }
        // Our first entry per UUID, built when the first history with extensions asks.
        let mut first: Option<HashMap<Uuid, &Entry>> = None;
        for item in other.entries(true) {
            let Some(h) = &item.entry.history else { continue };
            if h.unknown.is_empty() && h.attrs.is_empty() {
                continue;
            }
            let first = first.get_or_insert_with(|| {
                let mut m: HashMap<Uuid, &Entry> = HashMap::new();
                for i in self.entries(true) {
                    if let Some(id) = i.entry.uuid {
                        m.entry(id).or_insert(i.entry);
                    }
                }
                m
            });
            if let Some(existing) = first.get(&item.entry.id()).copied() {
                let Some(ours) = &existing.history else {
                    return Err(conflict);
                };
                if !covered(&ours.unknown, &h.unknown) || !covered(&ours.attrs, &h.attrs) {
                    return Err(conflict);
                }
            }
        }
        Ok(())
    }

    fn merge_deleted_objects(&mut self, other: &Vault) -> usize {
        let mut changes = 0;
        let mut mine: Option<DeletedObjects> = self.file.root.deleted_objects.take();
        // Positions of our records per UUID, in order, so that a record is found by lookup.
        let mut at: HashMap<Uuid, Vec<usize>> = HashMap::new();
        for (i, d) in mine.iter().flat_map(|m| m.objects.iter()).enumerate() {
            if let Some(id) = d.uuid {
                at.entry(id).or_default().push(i);
            }
        }
        for rec in other.deleted_objects() {
            let Some(id) = rec.uuid else {
                continue;
            };
            let existing = mine.as_mut().and_then(|m| {
                // The last of the latest, as `max_by_key` picks.
                let i = at
                    .get(&id)?
                    .iter()
                    .copied()
                    .max_by_key(|i| m.objects.get(*i).and_then(|d| tv(d.deletion_time.as_ref())))?;
                m.objects.get_mut(i)
            });
            match existing {
                Some(d) => {
                    if tv(rec.deletion_time.as_ref()) > tv(d.deletion_time.as_ref()) {
                        d.deletion_time = rec.deletion_time.clone();
                        changes += 1;
                    }
                }
                None => {
                    let objects = &mut mine.get_or_insert_with(DeletedObjects::default).objects;
                    at.entry(id).or_default().push(objects.len());
                    objects.push(rec.clone());
                    changes += 1;
                }
            }
        }
        self.file.root.deleted_objects = mine;
        changes
    }

    /// `bin`: the recycle bin as [`Vault::join_bins`] found it.
    fn merge_meta(&mut self, other: &Vault, bin: Option<Uuid>) -> bool {
        let Some(om) = other.file.meta.as_ref() else {
            return false;
        };
        let had = self.file.meta.is_some();
        // Deletion records (ours and, merged just before, theirs) that name an icon.
        let deleted = deletions(self);
        let mut m: Meta = self.file.meta.take().unwrap_or_default();
        let mut changed = false;

        macro_rules! newer {
            ($time:ident: $($field:ident),+) => {
                if tv(om.$time.as_ref()) > tv(m.$time.as_ref()) {
                    $(m.$field = om.$field.clone();)+
                    m.$time = om.$time.clone();
                    changed = true;
                }
            };
        }
        newer!(database_name_changed: database_name);
        newer!(database_description_changed: database_description);
        newer!(default_user_name_changed: default_user_name);
        let same_time = tv(om.recycle_bin_changed.as_ref()) == tv(m.recycle_bin_changed.as_ref());
        newer!(recycle_bin_changed: recycle_bin_enabled, recycle_bin_uuid);
        if bin.is_some() && m.recycle_bin_uuid != bin {
            m.recycle_bin_uuid = bin;
            changed = true;
        }
        // Switched off on one side only, at the same second: on hides what was deleted.
        if same_time && m.recycle_bin_enabled == Some(false) && om.recycle_bin_enabled != Some(false) {
            m.recycle_bin_enabled = om.recycle_bin_enabled;
            changed = true;
        }
        newer!(entry_templates_group_changed: entry_templates_group);

        if let Some(icons) = &om.custom_icons {
            // First position per UUID (what a front-to-back search finds).
            let mut at: HashMap<Uuid, usize> = HashMap::new();
            for (i, x) in m.custom_icons.iter().flat_map(|c| c.icons.iter()).enumerate() {
                if let Some(id) = x.uuid {
                    at.entry(id).or_insert(i);
                }
            }
            for icon in &icons.icons {
                let Some(id) = icon.uuid else {
                    continue;
                };
                let mine = m
                    .custom_icons
                    .as_mut()
                    .and_then(|c| at.get(&id).and_then(|i| c.icons.get_mut(*i)));
                match mine {
                    Some(x) => {
                        if tv(icon.last_modification_time.as_ref()) > tv(x.last_modification_time.as_ref()) {
                            *x = icon.clone();
                            changed = true;
                        }
                    }
                    None => {
                        // An icon removed here at or after its last change stays removed.
                        if deleted
                            .get(&id)
                            .is_some_and(|d| Some(*d) >= tv(icon.last_modification_time.as_ref()))
                        {
                            continue;
                        }
                        let icons = &mut m.custom_icons.get_or_insert_with(Default::default).icons;
                        at.insert(id, icons.len());
                        icons.push(icon.clone());
                        changed = true;
                    }
                }
            }
        }
        if let Some(data) = &om.custom_data {
            let mut at: HashMap<String, usize> = HashMap::new();
            for (i, x) in m.custom_data.iter().flat_map(|c| c.items.iter()).enumerate() {
                at.entry(x.key.clone()).or_insert(i);
            }
            for item in &data.items {
                let mine = m
                    .custom_data
                    .as_mut()
                    .and_then(|c| at.get(item.key.as_str()).and_then(|i| c.items.get_mut(*i)));
                match mine {
                    Some(x) => {
                        if tv(item.last_modification_time.as_ref()) > tv(x.last_modification_time.as_ref()) {
                            *x = item.clone();
                            changed = true;
                        }
                    }
                    None => {
                        let items = &mut m.custom_data.get_or_insert_with(Default::default).items;
                        at.insert(item.key.clone(), items.len());
                        items.push(item.clone());
                        changed = true;
                    }
                }
            }
        }

        if had || changed {
            self.file.meta = Some(m);
        }
        changed
    }
}

/// What every step of one merge needs to know about the two vaults.
struct Merger<'a> {
    other: &'a Vault,
    bins: &'a Bins,
    ambiguous: &'a HashSet<Uuid>,
    our_root: Uuid,
    their_root: Uuid,
}

impl Merger<'_> {
    /// Our group for a parent in `other`: our root for their root, else the only group
    /// here with that UUID; `None` when there is none.
    fn place(&self, v: &Vault, pos: &mut Locator, parent: &Uuid) -> Option<Uuid> {
        if *parent == self.their_root {
            Some(self.our_root)
        } else if !self.ambiguous.contains(parent) && pos.uses(v, parent) == (1, 0) {
            Some(*parent)
        } else {
            None
        }
    }

    /// Where an object goes whose `parent` in `other` is not here: our root, or a recycle bin
    /// when it is in one there.
    fn lost_and_found(&self, v: &Vault, pos: &mut Locator, parent: &Uuid) -> Uuid {
        if !self.bins.in_theirs.contains(parent) {
            return self.our_root;
        }
        [self.bins.theirs, self.bins.ours]
            .into_iter()
            .flatten()
            .find_map(|b| self.place(v, pos, &b))
            .unwrap_or(self.our_root)
    }

    /// Whether the place in `other` (last move `theirs`, in the group `their_parent`, which
    /// is `to` here) wins over ours.
    fn moves(
        &self,
        theirs: Option<Timestamp>,
        their_parent: &Uuid,
        to: &Uuid,
        ours: Option<Timestamp>,
        from: &Uuid,
    ) -> bool {
        let there = self.bins.in_theirs.contains(their_parent);
        let here = self.bins.in_ours.contains(from);
        theirs > ours
            || theirs == ours
                && to != from
                && (self.bins.two() || (there && here))
                && (there, from) > (here, to)
    }

    /// Whether `other` moved something into the group `og` (at any depth) that we have in
    /// another place.
    fn fills(&self, v: &Vault, pos: &mut Locator, og: &Group) -> bool {
        let mut todo = vec![og];
        while let Some(g) = todo.pop() {
            let into = g.id();
            for e in &g.entries {
                let id = e.id();
                if let Ok(from) = pos.entry_parent(v, &id) {
                    let ours = pos.entry(v, &id).and_then(|e| loc(e.times.as_ref()));
                    if self.moves(loc(e.times.as_ref()), &into, &into, ours, &from) {
                        return true;
                    }
                }
            }
            for c in &g.groups {
                let id = c.id();
                if let Ok(from) = pos.group_parent(v, &id) {
                    let ours = pos.group(v, &id).and_then(|c| loc(c.times.as_ref()));
                    if self.moves(loc(c.times.as_ref()), &into, &into, ours, &from) {
                        return true;
                    }
                    // It stays where it is here, and what is in it goes there.
                    continue;
                }
                todo.push(c);
            }
        }
        false
    }

    /// A copy of an entry of `other` (history included) whose attachments refer to our
    /// pool.
    fn import(&self, v: &mut Vault, e: &Entry) -> Entry {
        let mut c = e.clone();
        self.import_binaries(v, &mut c);
        c
    }

    fn import_binaries(&self, v: &mut Vault, e: &mut Entry) {
        for a in &mut e.attachments {
            let data = self.other.binary_data(a).cloned();
            let protected = a.pool_index.is_some_and(|i| {
                self.other
                    .inner_header
                    .as_ref()
                    .and_then(|ih| ih.binaries.get(i))
                    .is_some_and(|b| b.flags & 1 != 0)
            });
            a.value_attrs.retain(|(k, _)| k != "Ref");
            a.pool_index = match data {
                Some(d) => {
                    let i = v.pool_add(d, protected);
                    a.value_attrs.push(("Ref".to_owned(), i.to_string()));
                    Some(i)
                }
                // Damaged in `other` already: keep the attachment, with no reference that
                // could point at a wrong binary here.
                None => None,
            };
        }
        if let Some(h) = &mut e.history {
            for old in &mut h.entries {
                self.import_binaries(v, old);
            }
        }
    }

    fn group_content(
        &self,
        v: &mut Vault,
        pos: &mut Locator,
        og: &Group,
        r: &mut MergeReport,
    ) -> Result<(), EditError> {
        let sg = pos.container_mut(v, &og.id())?;
        if lmt(og.times.as_ref()) <= lmt(sg.times.as_ref()) {
            return Ok(());
        }
        let before = group_shell(sg);
        let keep_location = sg.times.as_ref().and_then(|t| t.location_changed.clone());
        sg.attrs.clone_from(&og.attrs);
        sg.name.clone_from(&og.name);
        sg.notes.clone_from(&og.notes);
        sg.icon_id = og.icon_id;
        sg.custom_icon_uuid = og.custom_icon_uuid;
        sg.is_expanded = og.is_expanded;
        sg.default_auto_type_sequence
            .clone_from(&og.default_auto_type_sequence);
        sg.enable_auto_type = og.enable_auto_type;
        sg.enable_searching = og.enable_searching;
        sg.last_top_visible_entry = og.last_top_visible_entry;
        sg.tags.clone_from(&og.tags);
        sg.custom_data.clone_from(&og.custom_data);
        sg.unknown.clone_from(&og.unknown);
        sg.times.clone_from(&og.times);
        set_location(&mut sg.times, keep_location);
        if group_shell(sg) != before {
            r.groups_updated += 1;
        }
        Ok(())
    }

    fn group_location(
        &self,
        v: &mut Vault,
        pos: &mut Locator,
        og: &Group,
        their_parent: &Uuid,
        target: Option<Uuid>,
        r: &mut MergeReport,
    ) -> Result<(), EditError> {
        let Some(to) = target else {
            return Ok(());
        };
        let id = og.id();
        let from = pos.group_parent(v, &id)?;
        let ours = pos.group(v, &id).and_then(|g| loc(g.times.as_ref()));
        if !self.moves(loc(og.times.as_ref()), their_parent, &to, ours, &from) {
            return Ok(());
        }
        if to == from {
            // Moved away and back: no move here, but the newer time counts (deletions
            // are judged against it).
            if let Ok(g) = pos.group_mut(v, &id) {
                set_location(
                    &mut g.times,
                    og.times.as_ref().and_then(|t| t.location_changed.clone()),
                );
            }
            return Ok(());
        }
        if pos.is_within(v, &to, &id) {
            return Ok(());
        }
        let mut g = pos.take_group(v, &id)?;
        if !from.is_nil() {
            g.previous_parent_group = Some(from);
        }
        set_location(
            &mut g.times,
            og.times.as_ref().and_then(|t| t.location_changed.clone()),
        );
        pos.push_group(v, &to, g)?;
        r.groups_moved += 1;
        Ok(())
    }

    fn entry_content(
        &self,
        v: &mut Vault,
        pos: &mut Locator,
        oe: &Entry,
        r: &mut MergeReport,
    ) -> Result<(), EditError> {
        let id = oe.id();
        let Some(se) = pos.entry(v, &id).cloned() else {
            return Err(EditError::NoSuchEntry);
        };
        let theirs_win = lmt(oe.times.as_ref()) > lmt(se.times.as_ref());
        let se_bare = without_history(&se);
        let oe_bare = without_history(oe);
        let winner = if theirs_win {
            Version::Theirs(&oe_bare)
        } else {
            Version::Ours(&se_bare)
        };

        // Our history as it is, then each new version not already there.
        let mut kept: Vec<(Version<'_>, bool)> =
            se.history().iter().map(|h| (Version::Ours(h), false)).collect();
        let mut offers: Vec<Version<'_>> = oe.history().iter().map(Version::Theirs).collect();
        if theirs_win {
            offers.push(Version::Ours(&se_bare));
        } else {
            offers.push(Version::Theirs(&oe_bare));
        }
        for offer in offers {
            let known = same(v, self.other, offer, winner)
                || kept.iter().any(|(k, _)| same(v, self.other, *k, offer));
            if !known {
                kept.push((offer, true));
            }
        }
        if !theirs_win && !kept.iter().any(|(_, new)| *new) {
            return Ok(());
        }
        kept.sort_by_key(|(k, _)| lmt(k.entry().times.as_ref()));

        let mut versions = Vec::with_capacity(kept.len());
        let mut fresh = Vec::with_capacity(kept.len());
        for (k, new) in kept {
            versions.push(match k {
                Version::Ours(e) => e.clone(),
                Version::Theirs(e) => self.import(v, e),
            });
            fresh.push(new);
        }
        let mut current = if theirs_win {
            let mut c = self.import(v, &oe_bare);
            c.previous_parent_group = se.previous_parent_group;
            set_location(
                &mut c.times,
                se.times.as_ref().and_then(|t| t.location_changed.clone()),
            );
            c
        } else {
            se_bare
        };
        let shell = se.history.as_ref().or(oe.history.as_ref());
        current.history = if versions.is_empty() && se.history.is_none() {
            None
        } else {
            Some(History {
                attrs: shell.map(|h| h.attrs.clone()).unwrap_or_default(),
                entries: versions,
                unknown: shell.map(|h| h.unknown.clone()).unwrap_or_default(),
            })
        };
        v.prune_history(&mut current);
        let left = current.history().len();
        let added = fresh.iter().rev().take(left).filter(|n| **n).count();
        if !theirs_win && added == 0 {
            return Ok(());
        }
        *pos.entry_mut(v, &id)? = current;
        r.history_added += added;
        if theirs_win {
            r.entries_updated += 1;
        }
        Ok(())
    }

    fn entry_location(
        &self,
        v: &mut Vault,
        pos: &mut Locator,
        oe: &Entry,
        their_parent: &Uuid,
        target: Option<Uuid>,
        r: &mut MergeReport,
    ) -> Result<(), EditError> {
        let Some(to) = target else {
            return Ok(());
        };
        let id = oe.id();
        let from = pos.entry_parent(v, &id)?;
        let ours = pos.entry(v, &id).and_then(|e| loc(e.times.as_ref()));
        if !self.moves(loc(oe.times.as_ref()), their_parent, &to, ours, &from) {
            return Ok(());
        }
        if to == from {
            let e = pos.entry_mut(v, &id)?;
            set_location(
                &mut e.times,
                oe.times.as_ref().and_then(|t| t.location_changed.clone()),
            );
            return Ok(());
        }
        let mut e = pos.take_entry(v, &id)?;
        if !from.is_nil() {
            e.previous_parent_group = Some(from);
        }
        set_location(
            &mut e.times,
            oe.times.as_ref().and_then(|t| t.location_changed.clone()),
        );
        pos.push_entry(v, &to, e)?;
        r.entries_moved += 1;
        Ok(())
    }
}
