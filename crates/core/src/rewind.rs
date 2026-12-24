//! Going back to an earlier state of the vault (undo and redo) as a change of its own.
//!
//! The earlier state has its old times and lacks later deletion records, so by the merge
//! rules it is older than what it takes back: another device that already has the change
//! would bring it back, or delete again what an undo restored. So what differs gets a time
//! one second after both states, and what disappears gets a deletion record. No clock is
//! needed: every time comes from one of the two states.

use std::collections::{HashMap, HashSet};

use kpz_kdbx::xml::Element;

use crate::merge::{deletions, group_shell, loc, same_version, touched, tv};
use crate::model::{DeletedObject, DeletedObjects, Entry, Group, Times};
use crate::time::{Time, Timestamp};
use crate::uuid::Uuid;
use crate::vault::Vault;

/// One second after the later of the two.
fn after(a: Option<Timestamp>, b: Option<Timestamp>) -> Option<Time> {
    a.max(b).map(|t| Time::kdbx4(Timestamp(t.0.saturating_add(1))))
}

/// The time of a value both states have: later than both when it differs.
fn later(differs: bool, now: Option<&Time>, before: Option<&Time>) -> Option<Time> {
    if differs {
        after(tv(now), tv(before)).or_else(|| now.cloned())
    } else if tv(before) > tv(now) {
        before.cloned()
    } else {
        now.cloned()
    }
}

/// What a group was like: its own properties, its parent and its times.
struct Shell {
    own: Element,
    parent: Option<Uuid>,
    times: Option<Times>,
}

fn shells(g: &mut Group, parent: Option<Uuid>, out: &mut HashMap<Uuid, Shell>) {
    let own = group_shell(g);
    let id = g.id();
    out.insert(
        id,
        Shell {
            own,
            parent,
            times: g.times.clone(),
        },
    );
    for c in &mut g.groups {
        shells(c, Some(id), out);
    }
}

/// Without a look at sealed values, which an untouched entry shares with the other state.
fn untouched(a: &Entry, b: &Entry) -> bool {
    let plain = |e: &Entry| {
        let mut c = e.clone();
        c.history = None;
        c.to_element()
    };
    plain(a) == plain(b)
}

fn restamp(times: &mut Option<Times>, change: Option<Time>, moved: Option<Time>) {
    let t = times.get_or_insert_with(Times::default);
    if change.is_some() {
        t.last_modification_time = change;
    }
    if moved.is_some() {
        t.location_changed = moved;
    }
}

/// The new times (change, move) of an object in both states.
fn times_of(
    same: bool,
    same_parent: bool,
    now: Option<&Times>,
    before: Option<&Times>,
) -> (Option<Time>, Option<Time>) {
    let change = |t: Option<&Times>| t.and_then(|t| t.last_modification_time.clone());
    let place = |t: Option<&Times>| t.and_then(|t| t.location_changed.clone());
    let moved = if same_parent {
        later(false, place(now).as_ref(), place(before).as_ref())
    } else {
        after(loc(now), loc(before)).or_else(|| after(touched(now), touched(before)))
    };
    (
        (!same)
            .then(|| later(true, change(now).as_ref(), change(before).as_ref()))
            .flatten(),
        moved,
    )
}

impl Vault {
    /// Exchange the content with `other`'s, an earlier clone of this vault (see
    /// [`Vault::swap_content`]), and give what differs times that win a merge with any
    /// copy of the state left behind. `other` holds that state, unchanged.
    pub fn restore_content(&mut self, other: &mut Vault) -> bool {
        if !self.swap_content(other) {
            return false;
        }
        let skip: HashSet<Uuid> = self
            .duplicate_uuids()
            .into_iter()
            .chain(other.duplicate_uuids())
            .chain([Uuid::NIL])
            .collect();
        let gone = deletions(other);
        self.rewind_groups(other, &skip, &gone);
        self.rewind_entries(other, &skip, &gone);
        self.rewind_meta(other, &gone);
        self.rewind_deletions(other, &skip, gone);
        true
    }

    fn rewind_groups(&mut self, other: &mut Vault, skip: &HashSet<Uuid>, gone: &HashMap<Uuid, Timestamp>) {
        fn walk(
            g: &mut Group,
            parent: Option<Uuid>,
            before: &HashMap<Uuid, Shell>,
            skip: &HashSet<Uuid>,
            gone: &HashMap<Uuid, Timestamp>,
        ) {
            let id = g.id();
            if !skip.contains(&id) {
                if let Some(b) = before.get(&id) {
                    let same = group_shell(g) == b.own;
                    let (change, moved) =
                        times_of(same, parent == b.parent, g.times.as_ref(), b.times.as_ref());
                    restamp(&mut g.times, change, moved);
                } else if let Some(d) = gone.get(&id) {
                    let change = after(Some(*d), touched(g.times.as_ref()));
                    restamp(&mut g.times, change, None);
                }
            }
            for c in &mut g.groups {
                walk(c, Some(id), before, skip, gone);
            }
        }
        let mut before = HashMap::new();
        shells(&mut other.file.root.group, None, &mut before);
        walk(&mut self.file.root.group, None, &before, skip, gone);
    }

    fn rewind_entries(&mut self, other: &Vault, skip: &HashSet<Uuid>, gone: &HashMap<Uuid, Timestamp>) {
        let before: HashMap<Uuid, (&Entry, Uuid)> = other
            .entries(true)
            .into_iter()
            .map(|i| (i.entry.id(), (i.entry, i.group.id())))
            .collect();
        let mut new: HashMap<Uuid, (Option<Time>, Option<Time>)> = HashMap::new();
        for i in self.entries(true) {
            let id = i.entry.id();
            if skip.contains(&id) {
                continue;
            }
            let times = i.entry.times.as_ref();
            if let Some((old, parent)) = before.get(&id) {
                let same = untouched(i.entry, old) || same_version(self, i.entry, other, old);
                let same_parent = i.group.id() == *parent;
                new.insert(id, times_of(same, same_parent, times, old.times.as_ref()));
            } else if let Some(d) = gone.get(&id) {
                new.insert(id, (after(Some(*d), touched(times)), None));
            }
        }
        fn walk(g: &mut Group, new: &mut HashMap<Uuid, (Option<Time>, Option<Time>)>) {
            for e in &mut g.entries {
                if let Some((change, moved)) = new.remove(&e.id()) {
                    restamp(&mut e.times, change, moved);
                }
            }
            for c in &mut g.groups {
                walk(c, new);
            }
        }
        walk(&mut self.file.root.group, &mut new);
    }

    fn rewind_meta(&mut self, other: &Vault, gone: &HashMap<Uuid, Timestamp>) {
        let (Some(m), Some(b)) = (self.file.meta.as_mut(), other.file.meta.as_ref()) else {
            return;
        };
        macro_rules! restored {
            ($time:ident: $($field:ident),+) => {
                let differs = $(m.$field != b.$field)||+;
                m.$time = later(differs, m.$time.as_ref(), b.$time.as_ref());
            };
        }
        restored!(database_name_changed: database_name);
        restored!(database_description_changed: database_description);
        restored!(default_user_name_changed: default_user_name);
        restored!(recycle_bin_changed: recycle_bin_enabled, recycle_bin_uuid);
        restored!(entry_templates_group_changed: entry_templates_group);
        for icon in m.custom_icons.iter_mut().flat_map(|c| c.icons.iter_mut()) {
            let Some(id) = icon.uuid else { continue };
            let old = b.custom_icons.iter().flat_map(|c| c.icons.iter());
            for old in old.filter(|o| o.uuid == Some(id)) {
                let (now, before) = (&icon.last_modification_time, &old.last_modification_time);
                icon.last_modification_time = later(false, now.as_ref(), before.as_ref());
            }
            if let Some(d) = gone.get(&id)
                && tv(icon.last_modification_time.as_ref()) <= Some(*d)
            {
                icon.last_modification_time = after(Some(*d), None);
            }
        }
    }

    /// Records for what disappeared, and those the state left behind had: other devices may
    /// still hold these objects.
    fn rewind_deletions(&mut self, other: &Vault, skip: &HashSet<Uuid>, mut gone: HashMap<Uuid, Timestamp>) {
        // A group counts as changed when anything in it was: a deletion older than its
        // contents would not hold.
        let objects = |v: &Vault| -> HashMap<Uuid, Option<Timestamp>> {
            let groups = v.groups();
            let groups = groups
                .iter()
                .map(|g| (g.group.id(), Some(crate::edit::last_change(g.group))));
            let entries = v.entries(true);
            let entries = entries
                .iter()
                .map(|e| (e.entry.id(), touched(e.entry.times.as_ref())));
            let icons = v.meta().custom_icons.iter().flat_map(|c| c.icons.iter());
            let icons = icons.filter_map(|i| Some((i.uuid?, tv(i.last_modification_time.as_ref()))));
            groups.chain(entries).chain(icons).collect()
        };
        for (id, last) in objects(other) {
            if let Some(last) = last {
                let slot = gone.entry(id).or_insert(last);
                *slot = (*slot).max(last);
            }
        }
        let here = objects(self);
        gone.retain(|id, _| !here.contains_key(id) && !skip.contains(id));
        if gone.is_empty() {
            return;
        }
        let records = self
            .file
            .root
            .deleted_objects
            .get_or_insert_with(DeletedObjects::default);
        for d in &mut records.objects {
            if let Some(time) = d.uuid.and_then(|id| gone.remove(&id))
                && tv(d.deletion_time.as_ref()) < Some(time)
            {
                d.deletion_time = Some(Time::kdbx4(time));
            }
        }
        let mut new: Vec<_> = gone.into_iter().collect();
        new.sort_by_key(|(id, time)| (*time, *id));
        records
            .objects
            .extend(new.into_iter().map(|(id, time)| DeletedObject {
                uuid: Some(id),
                deletion_time: Some(Time::kdbx4(time)),
                ..DeletedObject::default()
            }));
    }
}
