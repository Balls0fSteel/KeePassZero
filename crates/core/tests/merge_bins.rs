//! Merging copies whose recycle bins differ: many generated histories of three devices.
//! Checked after every merge: nothing that was deleted into a bin comes back, nothing live
//! lands in a bin, nothing disappears without a deletion record. Checked at the end: every
//! order of merging leads all devices to the same tree.
//!
//! The first bin of a database has the same UUID everywhere. A database whose bin was once
//! deleted for good gets random ones, so most cases here start from such a database.
//! Synthetic data only.

#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing,
    clippy::print_stderr
)]

use std::collections::{BTreeMap, HashMap, HashSet};

use kpz_core::{EntryChange, FieldValue, NewDatabase, Timestamp, Uuid, Vault};
use kpz_kdbx::crypto::cipher::Cipher;
use kpz_kdbx::crypto::kdf::Kdf;
use kpz_kdbx::header::Compression;

const BASE: i64 = 1_800_000_000;
const CASES: u64 = 300;

struct Rng(u64);

impl Rng {
    fn next(&mut self) -> u64 {
        // xorshift64*
        self.0 ^= self.0 >> 12;
        self.0 ^= self.0 << 25;
        self.0 ^= self.0 >> 27;
        self.0.wrapping_mul(0x2545_F491_4F6C_DD1D)
    }
    fn below(&mut self, n: usize) -> usize {
        usize::try_from(self.next() >> 33).unwrap() % n.max(1)
    }
    fn pick(&mut self, list: &[Uuid]) -> Option<Uuid> {
        (!list.is_empty()).then(|| list[self.below(list.len())])
    }
}

fn ts(t: i64) -> Timestamp {
    Timestamp::from_unix(BASE + t).unwrap()
}

fn new_vault() -> Vault {
    let db = NewDatabase {
        name: "Two bins".to_owned(),
        cipher: Cipher::ChaCha20,
        kdf: Kdf::new_aes(100).unwrap(),
        compression: Compression::Gzip,
    };
    Vault::create(db, ts(0)).unwrap()
}

/// The group that is the bin, switched on or not.
fn bin(v: &Vault) -> Option<Uuid> {
    let id = v.meta().recycle_bin_uuid?;
    v.group(&id).map(|_| id)
}

/// Every object below the root: its parents, nearest first, up to but without the root.
fn parents(v: &Vault) -> HashMap<Uuid, Vec<Uuid>> {
    let mut out: HashMap<Uuid, Vec<Uuid>> = HashMap::new();
    for g in v.groups().iter().skip(1) {
        let mut chain = Vec::new();
        if let Some(p) = g.parent.map(|p| p.id()).filter(|p| *p != v.root().id()) {
            chain.push(p);
            chain.extend(out[&p].iter().copied());
        }
        for e in &g.group.entries {
            let mut c = vec![g.group.id()];
            c.extend(chain.iter().copied());
            out.insert(e.id(), c);
        }
        out.insert(g.group.id(), chain);
    }
    for e in &v.root().entries {
        out.insert(e.id(), Vec::new());
    }
    out
}

/// One random change. `unique` is a second no other device uses; `shared` may be the same
/// second on all of them.
fn step(v: &mut Vault, rng: &mut Rng, unique: Timestamp, shared: Timestamp) {
    let b = bin(v);
    let all = parents(v);
    let binned = |id: &Uuid| b.is_some_and(|b| *id == b || all[id].contains(&b));
    let (mut groups, mut live_groups) = (Vec::new(), vec![v.root().id()]);
    for g in v.groups().iter().skip(1) {
        groups.push(g.group.id());
        if !binned(&g.group.id()) {
            live_groups.push(g.group.id());
        }
    }
    let entries: Vec<Uuid> = v.entries(true).iter().map(|e| e.entry.id()).collect();
    let (gone, live): (Vec<Uuid>, Vec<Uuid>) = entries.iter().partition(|e| binned(e));
    match rng.below(20) {
        0..=3 => {
            let g = rng.pick(&live_groups).unwrap();
            v.add_entry(&g, unique).unwrap();
        }
        4 => {
            let g = rng.pick(&live_groups).unwrap();
            v.add_group(&g, "Group", unique).unwrap();
        }
        5..=6 => {
            if let Some(e) = rng.pick(&entries) {
                let value = FieldValue::Plain(format!("{}", rng.below(1000)).as_str().into());
                let name = "Notes".to_owned();
                v.edit_entry(&e, vec![EntryChange::SetField { name, value }], unique)
                    .unwrap();
            }
        }
        7 => {
            if let (Some(e), Some(g)) = (rng.pick(&live), rng.pick(&live_groups)) {
                v.move_entry(&e, &g, unique).unwrap();
            }
        }
        // Restore: an entry, or a deleted group with what is in it.
        8..=9 => {
            if let (Some(e), Some(g)) = (rng.pick(&gone), rng.pick(&live_groups)) {
                v.move_entry(&e, &g, unique).unwrap();
            }
        }
        10 => {
            let inside: Vec<Uuid> = groups
                .iter()
                .copied()
                .filter(|g| binned(g) && Some(*g) != b)
                .collect();
            if let Some(g) = rng.pick(&inside) {
                v.move_group(&g, &v.root().id(), unique).unwrap();
            }
        }
        11..=14 => {
            if let Some(e) = rng.pick(&entries) {
                v.delete_entry(&e, shared).unwrap();
            }
        }
        15..=16 => {
            // Now and then the bin itself, for good.
            if let Some(g) = rng.pick(&groups) {
                v.delete_group(&g, shared).unwrap();
            }
        }
        17 => v.empty_recycle_bin(shared).unwrap(),
        18 => {
            if let Some(b) = b {
                v.delete_group(&b, shared).unwrap();
            }
        }
        _ => {
            let mut s = v.database_settings();
            s.recycle_bin_enabled = !s.recycle_bin_enabled;
            v.set_database_settings(&s, shared).unwrap();
        }
    }
}

/// What must be the same on all devices.
type State = (
    BTreeMap<Uuid, (Vec<Uuid>, Option<Timestamp>, usize)>,
    Option<Uuid>,
    Option<bool>,
    Option<Timestamp>,
);

fn state(v: &Vault) -> State {
    let mut objects = BTreeMap::new();
    let mut chains = parents(v);
    for g in v.groups().iter().skip(1) {
        let id = g.group.id();
        objects.insert(
            id,
            (
                chains.remove(&id).unwrap(),
                g.group
                    .times
                    .as_ref()
                    .and_then(|t| t.location_changed.as_ref()?.value()),
                0,
            ),
        );
    }
    for e in v.entries(true) {
        let id = e.entry.id();
        let chain = chains.remove(&id).unwrap();
        objects.insert(
            id,
            (
                chain,
                e.entry
                    .times
                    .as_ref()
                    .and_then(|t| t.location_changed.as_ref()?.value()),
                e.entry.history().len(),
            ),
        );
    }
    let m = v.meta();
    (
        objects,
        m.recycle_bin_uuid,
        m.recycle_bin_enabled,
        m.recycle_bin_changed.as_ref().and_then(kpz_core::Time::value),
    )
}

/// `a` merged with `b`, checked against both.
fn merged(a: &Vault, b: &Vault, what: &str) -> Vault {
    let mut out = a.clone();
    out.merge(b, ts(9_000_000))
        .unwrap_or_else(|e| panic!("{what}: {e}"));
    assert!(out.duplicate_uuids().is_empty(), "{what}: duplicates");
    let all = parents(&out);
    let result_bin = bin(&out);
    let sides = [(parents(a), bin(a)), (parents(b), bin(b))];
    let is_bin = |id: &Uuid| sides.iter().any(|(_, b)| *b == Some(*id));
    let binned_in = |s: &(HashMap<Uuid, Vec<Uuid>>, Option<Uuid>), id: &Uuid| {
        s.1.is_some_and(|b| *id == b || s.0.get(id).is_some_and(|c| c.contains(&b)))
    };
    let live_in =
        |s: &(HashMap<Uuid, Vec<Uuid>>, Option<Uuid>), id: &Uuid| s.0.contains_key(id) && !binned_in(s, id);
    for (id, chain) in &all {
        if Some(*id) == result_bin {
            continue;
        }
        let binned = result_bin.is_some_and(|b| chain.contains(&b));
        // The object itself and the groups it lies in: a group takes its contents along.
        let mut line = std::iter::once(id)
            .chain(chain)
            .filter(|x| Some(**x) != result_bin);
        if binned {
            assert!(
                line.any(|x| sides.iter().any(|s| binned_in(s, x))),
                "{what}: live became deleted"
            );
        } else {
            assert!(!is_bin(id), "{what}: a bin outside the bin");
            assert!(
                line.any(|x| sides.iter().any(|s| live_in(s, x))),
                "{what}: deleted became live"
            );
            // Deleted by itself, not with its group, and nowhere live: stays deleted.
            let direct = |s: &(HashMap<Uuid, Vec<Uuid>>, Option<Uuid>)| {
                s.1.is_some() && s.0.get(id).is_some_and(|c| c.first() == s.1.as_ref())
            };
            assert!(
                !sides.iter().any(direct) || sides.iter().any(|s| s.0.contains_key(id) && !direct(s)),
                "{what}: a deleted object came back"
            );
        }
    }
    // Nothing disappears without a record.
    let recorded: HashSet<Uuid> = out.deleted_objects().iter().filter_map(|d| d.uuid).collect();
    for (side, _) in &sides {
        for id in side.keys() {
            assert!(
                all.contains_key(id) || recorded.contains(id),
                "{what}: an object was lost"
            );
        }
    }
    // Once more changes nothing.
    let before = out.to_document();
    let r = out.merge(b, ts(9_000_001)).unwrap();
    assert!(!r.changed(), "{what}: second merge: {r:?}");
    assert!(out.to_document() == before, "{what}: second merge");
    out
}

fn devices(case: u64) -> [Vault; 3] {
    let mut rng = Rng(0x9E37_79B9_7F4A_7C15 ^ (case + 1).wrapping_mul(0xD6E8_FEB8_6659_FD93));
    rng.next();
    let mut base = new_vault();
    for i in 0..4 + rng.below(12) {
        let t = ts(1 + i64::try_from(i).unwrap());
        step(&mut base, &mut rng, t, t);
    }
    if !case.is_multiple_of(4) {
        // Every new bin gets a random UUID from now on.
        let root = base.root().id();
        let e = base.add_entry(&root, ts(50)).unwrap();
        base.delete_entry(&e, ts(51)).unwrap();
        if let Some(b) = bin(&base) {
            base.delete_group(&b, ts(52)).unwrap();
        }
    }
    let ties = case.is_multiple_of(3);
    [0i64, 1, 2].map(|device| {
        let mut v = base.clone();
        if case.is_multiple_of(2) {
            // Surely a bin of its own.
            let at = if ties { 90 } else { 90 + device };
            let e = v.add_entry(&base.root().id(), ts(80 + device)).unwrap();
            v.delete_entry(&e, ts(at)).unwrap();
        }
        for i in 0..2 + rng.below(12) {
            let slot = 100 + 10 * i64::try_from(i).unwrap();
            let unique = ts(slot + 1 + device);
            let shared = if ties { ts(slot) } else { unique };
            step(&mut v, &mut rng, unique, shared);
        }
        v
    })
}

#[test]
fn different_bins_merge_the_same_way_in_every_order() {
    // KPZ_CASES: more of them for a longer search.
    let cases = std::env::var("KPZ_CASES").ok().and_then(|n| n.parse().ok());
    let cases: u64 = cases.unwrap_or(CASES).max(100);
    let (mut two, mut nested) = (0, 0);
    for case in 0..cases {
        let [a, b, c] = devices(case);
        if let (Some(x), Some(y)) = (bin(&a), bin(&b))
            && x != y
        {
            two += 1;
        }
        // Two devices, both directions, then again.
        let ab = merged(&a, &b, &format!("case {case} a+b"));
        let ba = merged(&b, &a, &format!("case {case} b+a"));
        let x = merged(&ab, &ba, &format!("case {case} ab+ba"));
        let y = merged(&ba, &ab, &format!("case {case} ba+ab"));
        assert!(state(&x) == state(&y), "case {case}: two devices differ");
        if let (Some(b1), Some(b2)) = (bin(&a), bin(&b))
            && b1 != b2
            && x.group(&b1).is_some()
            && x.group(&b2).is_some()
        {
            nested += 1;
        }
        // A third copy that missed all that, first or last.
        let late = merged(&x, &c, &format!("case {case} ab+c"));
        let back = merged(&c, &x, &format!("case {case} c+ab"));
        let ac = merged(&a, &c, &format!("case {case} a+c"));
        let early = merged(&ac, &b, &format!("case {case} ac+b"));
        let bc = merged(&b, &c, &format!("case {case} b+c"));
        let other = merged(&bc, &a, &format!("case {case} bc+a"));
        let mut copies = [late, back, early, other];
        for round in 0..2 {
            for i in 0..copies.len() {
                for j in 0..copies.len() {
                    if i != j {
                        let what = format!("case {case} round {round} {i}+{j}");
                        copies[i] = merged(&copies[i], &copies[j], &what);
                    }
                }
            }
        }
        let want = state(&copies[0]);
        for v in &copies[1..] {
            assert!(state(v) == want, "case {case}: three devices differ");
        }
    }
    eprintln!("{two} cases with two bins, {nested} nested one in the other");
    assert!(
        two > cases / 10 && nested > cases / 12,
        "too few cases with two bins"
    );
}
