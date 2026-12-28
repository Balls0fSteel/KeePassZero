//! Undo and redo against a second copy of the database that already has the change.

#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing
)]

use std::collections::BTreeMap;

use crate::edit::EntryChange;
use crate::edit_tests::new_vault;
use crate::time::Timestamp;
use crate::tree::FieldValue;
use crate::uuid::Uuid;
use crate::vault::Vault;

fn at(n: i64) -> Timestamp {
    Timestamp(63_800_000_000 + n)
}

fn title(v: &mut Vault, id: &Uuid, text: &str, now: Timestamp) {
    let change = EntryChange::SetField {
        name: "Title".to_owned(),
        value: FieldValue::Plain(text.into()),
    };
    v.edit_entry(id, vec![change], now).unwrap();
}

type Seen = (BTreeMap<Uuid, (Uuid, String)>, Option<String>, Option<Uuid>);

/// What the user sees: where each object is and what it is called.
fn seen(v: &Vault) -> Seen {
    let mut out = BTreeMap::new();
    for g in v.groups() {
        let parent = g.parent.map_or(Uuid::NIL, |p| p.id());
        out.insert(g.group.id(), (parent, g.group.name.clone().unwrap_or_default()));
        for e in &g.group.entries {
            let name = v.reveal(&e.id(), "Title").unwrap();
            out.insert(e.id(), (g.group.id(), name.as_str().to_owned()));
        }
    }
    (out, v.meta().database_name.clone(), v.recycle_bin())
}

struct Ids {
    group: Uuid,
    inner: Uuid,
    first: Uuid,
    second: Uuid,
}

/// A group with an entry and a subgroup, and an entry in the root.
fn base() -> (Vault, Ids) {
    let mut v = new_vault();
    let root = v.root_id();
    let group = v.add_group(&root, "Group", at(1)).unwrap();
    let inner = v.add_group(&group, "Inner", at(1)).unwrap();
    let first = v.add_entry(&group, at(1)).unwrap();
    let second = v.add_entry(&root, at(1)).unwrap();
    title(&mut v, &first, "First", at(2));
    title(&mut v, &second, "Second", at(3));
    let ids = Ids {
        group,
        inner,
        first,
        second,
    };
    (v, ids)
}

/// Make the change, let another device have it, undo it here and merge both ways; then the
/// same for redo.
fn holds(prepare: impl Fn(&mut Vault, &Ids), change: impl Fn(&mut Vault, &Ids)) {
    let (mut v, ids) = base();
    prepare(&mut v, &ids);
    let before = seen(&v);
    let mut step = v.clone();
    change(&mut v, &ids);
    let after = seen(&v);
    assert!(before != after, "the change shows");
    let mut device = v.clone();

    for want in [&before, &after, &before] {
        assert!(v.restore_content(&mut step));
        assert!(seen(&v) == *want);
        let old = device.clone();
        device.merge(&v, at(1000)).unwrap();
        assert!(seen(&device) == *want, "the other device follows");
        v.merge(&old, at(1000)).unwrap();
        assert!(seen(&v) == *want, "the other device does not bring it back");
        let again = v.clone();
        assert!(!v.merge(&again, at(1001)).unwrap().changed());
    }
}

fn nothing(_: &mut Vault, _: &Ids) {}

#[test]
fn an_undone_edit_stays_undone() {
    holds(nothing, |v, ids| title(v, &ids.first, "Changed", at(10)));
}

#[test]
fn an_undone_rename_or_move_stays_undone() {
    holds(nothing, |v, ids| {
        v.rename_group(&ids.group, "Changed", at(10)).unwrap()
    });
    holds(nothing, |v, ids| {
        v.move_entry(&ids.second, &ids.inner, at(10)).unwrap();
    });
    holds(nothing, |v, ids| {
        let root = v.root_id();
        v.move_group(&ids.inner, &root, at(10)).unwrap();
    });
}

#[test]
fn an_undone_addition_stays_undone() {
    holds(nothing, |v, ids| {
        v.add_entry(&ids.group, at(10)).unwrap();
    });
    holds(nothing, |v, ids| {
        let g = v.add_group(&ids.group, "New", at(10)).unwrap();
        v.add_entry(&g, at(11)).unwrap();
    });
}

#[test]
fn an_undone_deletion_stays_undone() {
    // Into the bin, with and without a bin before.
    holds(nothing, |v, ids| {
        v.delete_entry(&ids.first, at(10)).unwrap();
    });
    let bin = |v: &mut Vault, ids: &Ids| {
        v.delete_entry(&ids.first, at(5)).unwrap();
        v.delete_group(&ids.group, at(5)).unwrap();
    };
    holds(bin, |v, ids| {
        v.delete_entry(&ids.second, at(10)).unwrap();
    });
    // For good.
    holds(bin, |v, ids| {
        v.delete_entry(&ids.first, at(10)).unwrap();
    });
    holds(bin, |v, ids| {
        v.delete_group(&ids.group, at(10)).unwrap();
    });
    holds(bin, |v, _| v.empty_recycle_bin(at(10)).unwrap());
}

#[test]
fn undone_settings_stay_undone() {
    holds(nothing, |v, _| {
        let mut s = v.database_settings();
        s.name = "Changed".to_owned();
        v.set_database_settings(&s, at(10)).unwrap();
    });
}

#[test]
fn several_undos_in_a_row_hold() {
    let (mut v, ids) = base();
    let mut steps = Vec::new();
    let mut states = Vec::new();
    for n in 0..4 {
        steps.push(v.clone());
        states.push(seen(&v));
        title(&mut v, &ids.first, &format!("Step {n}"), at(10 + n));
        v.move_entry(
            &ids.second,
            if n % 2 == 0 { &ids.inner } else { &ids.group },
            at(10 + n),
        )
        .unwrap();
    }
    let device = v.clone();
    while let (Some(mut step), Some(want)) = (steps.pop(), states.pop()) {
        assert!(v.restore_content(&mut step));
        assert!(seen(&v) == want);
        let mut here = v.clone();
        here.merge(&device, at(1000)).unwrap();
        assert!(seen(&here) == want);
    }
}

#[test]
fn a_later_change_elsewhere_is_kept() {
    let (mut v, ids) = base();
    let mut step = v.clone();
    title(&mut v, &ids.first, "Changed", at(10));
    let mut device = v.clone();
    title(&mut device, &ids.first, "Later", at(60));
    title(&mut device, &ids.second, "Other", at(60));
    assert!(v.restore_content(&mut step));
    v.merge(&device, at(1000)).unwrap();
    assert!(v.reveal(&ids.first, "Title").unwrap().as_str() == "Later");
    assert!(v.reveal(&ids.second, "Title").unwrap().as_str() == "Other");
}

#[test]
fn an_undo_leaves_untouched_objects_alone() {
    let (mut v, ids) = base();
    let mut step = v.clone();
    title(&mut v, &ids.first, "Changed", at(10));
    let second = v.entry(&ids.second).unwrap().to_element();
    assert!(v.restore_content(&mut step));
    assert!(v.entry(&ids.second).unwrap().to_element() == second);
    assert!(v.deleted_objects().is_empty());
}

#[test]
fn a_change_is_never_older_than_the_last_one() {
    let (mut v, ids) = base();
    title(&mut v, &ids.first, "Clock ahead", at(100));
    v.move_entry(&ids.first, &ids.inner, at(100)).unwrap();
    let mut device = v.clone();
    title(&mut v, &ids.first, "Ours", at(20));
    v.move_entry(&ids.first, &ids.group, at(20)).unwrap();
    device.merge(&v, at(1000)).unwrap();
    assert!(seen(&device) == seen(&v));
    assert!(device.reveal(&ids.first, "Title").unwrap().as_str() == "Ours");

    v.delete_group(&ids.group, at(30)).unwrap();
    v.empty_recycle_bin(at(31)).unwrap();
    device.merge(&v, at(1000)).unwrap();
    assert!(device.entry(&ids.first).is_none());
}

#[test]
fn an_undone_merge_of_two_bins_is_the_old_state_again() {
    let (base, ids) = base();
    let mut v = base.clone();
    v.delete_entry(&ids.first, at(5)).unwrap();
    // The other copy has a bin of its own.
    let mut other = base.clone();
    other.delete_entry(&ids.second, at(6)).unwrap();
    let bin = other.recycle_bin().unwrap();
    other.delete_group(&bin, at(7)).unwrap();
    other.delete_group(&ids.inner, at(8)).unwrap();
    assert!(other.recycle_bin() != v.recycle_bin());

    let before = seen(&v);
    let mut step = v.clone();
    v.merge(&other, at(1000)).unwrap();
    let merged = seen(&v);
    let mut device = v.clone();
    for want in [&before, &merged] {
        assert!(v.restore_content(&mut step));
        assert!(seen(&v) == *want);
        device.merge(&v, at(1000)).unwrap();
        assert!(seen(&device) == *want, "the other device follows");
    }
}

#[test]
fn an_undone_first_deletion_leaves_the_bin_of_another_device_alone() {
    let (mut v, ids) = base();
    let mut device = v.clone();
    let mut step = v.clone();
    v.delete_entry(&ids.first, at(10)).unwrap();
    device.delete_entry(&ids.second, at(5)).unwrap();
    assert!(device.recycle_bin() == v.recycle_bin(), "the same bin on both");
    assert!(v.restore_content(&mut step));
    assert!(v.recycle_bin().is_none());
    // Undone, then deleted something else: the UUID is used up here.
    v.delete_group(&ids.inner, at(12)).unwrap();
    let mut other = v.clone();
    other.merge(&device, at(1000)).unwrap();
    device.merge(&v, at(1000)).unwrap();
    assert!(seen(&other) == seen(&device));
    let live = |id: &Uuid| device.entries(false).iter().any(|e| e.entry.id() == *id);
    assert!(live(&ids.first) && !live(&ids.second));
    assert!(device.entry(&ids.second).is_some());
}
