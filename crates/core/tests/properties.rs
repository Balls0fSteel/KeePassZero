//! Property tests (proptest): random edit sequences keep the vault's invariants, a save
//! round trip loses nothing, and merging behaves (idempotent, no lost values).
//!
//! The data is random and synthetic. Cheap KDF so that cases stay fast.

#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing
)]

use std::collections::{BTreeMap, HashSet};

use kpz_core::{Deletion, EntryChange, FieldValue, NewDatabase, Timestamp, Uuid, Vault, VaultSaveOptions};
use kpz_kdbx::CompositeKey;
use kpz_kdbx::crypto::cipher::Cipher;
use kpz_kdbx::crypto::kdf::Kdf;
use kpz_kdbx::header::Compression;
use kpz_kdbx::secret::{SecretBytes, SecretString};
use proptest::prelude::*;

const BASE: i64 = 1_800_000_000;
const FIELD_NAMES: &[&str] = &[
    "Title", "UserName", "Password", "URL", "Notes", "alpha", "beta", "Ünï", "a&b<c>", "x \"y\"",
];
const ATT_NAMES: &[&str] = &["f1", "f2", "é.bin", "a&b"];

// ------------------------------------------------------------------ strategies

fn text() -> impl Strategy<Value = String> {
    let ch = prop_oneof![
        6 => proptest::char::range('a', 'z'),
        1 => Just(' '),
        1 => Just('\t'),
        1 => Just('\n'),
        1 => Just('\r'),
        2 => prop::sample::select(vec!['&', '<', '>', '"', '\'', ']', ';', ',']),
        2 => prop::sample::select(vec!['é', 'ß', '日', '本', '😀', '\u{200b}', '\u{a0}', '\u{2028}']),
    ];
    prop::collection::vec(ch, 0..10).prop_map(|v| v.into_iter().collect())
}

#[derive(Debug, Clone)]
enum Ch {
    Plain(usize, String),
    Protected(usize, String),
    RemoveField(usize),
    SetAtt(usize, Vec<u8>, bool),
    RemoveAtt(usize),
    Tags(Option<String>),
}

fn change() -> impl Strategy<Value = Ch> {
    let f = 0..FIELD_NAMES.len();
    let a = 0..ATT_NAMES.len();
    prop_oneof![
        3 => (f.clone(), text()).prop_map(|(i, s)| Ch::Plain(i, s)),
        3 => (f.clone(), text()).prop_map(|(i, s)| Ch::Protected(i, s)),
        1 => f.prop_map(Ch::RemoveField),
        2 => (a.clone(), prop::collection::vec(any::<u8>(), 0..40), any::<bool>())
            .prop_map(|(i, d, p)| Ch::SetAtt(i, d, p)),
        1 => a.prop_map(Ch::RemoveAtt),
        1 => prop::option::of(text()).prop_map(Ch::Tags),
    ]
}

#[derive(Debug, Clone)]
enum Step {
    AddGroup(usize, String),
    AddEntry(usize),
    Edit(usize, Vec<Ch>),
    MoveEntry(usize, usize),
    MoveGroup(usize, usize),
    DeleteEntry(usize),
    DeleteGroup(usize),
    EmptyBin,
}

fn step() -> impl Strategy<Value = Step> {
    let i = 0usize..64;
    prop_oneof![
        3 => (i.clone(), text()).prop_map(|(p, n)| Step::AddGroup(p, n)),
        5 => i.clone().prop_map(Step::AddEntry),
        10 => (i.clone(), prop::collection::vec(change(), 1..4)).prop_map(|(e, c)| Step::Edit(e, c)),
        2 => (i.clone(), i.clone()).prop_map(|(e, g)| Step::MoveEntry(e, g)),
        1 => (i.clone(), i.clone()).prop_map(|(g, t)| Step::MoveGroup(g, t)),
        2 => i.clone().prop_map(Step::DeleteEntry),
        1 => i.prop_map(Step::DeleteGroup),
        1 => Just(Step::EmptyBin),
    ]
}

fn steps(max: usize) -> impl Strategy<Value = Vec<Step>> {
    prop::collection::vec(step(), 0..=max)
}

// ------------------------------------------------------------------ simulation

fn key() -> CompositeKey {
    CompositeKey::new().with_password(b"pw")
}

fn ts(t: i64) -> Timestamp {
    Timestamp::from_unix(t).unwrap()
}

fn new_vault() -> Vault {
    Vault::create(
        NewDatabase {
            name: "Property Database".to_owned(),
            cipher: Cipher::ChaCha20,
            kdf: Kdf::new_aes(100).unwrap(),
            compression: Compression::Gzip,
        },
        ts(BASE),
    )
    .unwrap()
}

fn save(v: &Vault) -> Vec<u8> {
    v.save(&key(), &VaultSaveOptions::default()).unwrap()
}

fn entries_under(v: &Vault, group: &Uuid) -> Vec<Uuid> {
    fn walk(g: &kpz_core::Group, out: &mut Vec<Uuid>) {
        out.extend(g.entries.iter().map(|e| e.id()));
        for c in &g.groups {
            walk(c, out);
        }
    }
    let mut out = Vec::new();
    if let Some(g) = v.group(group) {
        walk(g, &mut out);
    }
    out
}

/// A vault plus the model of what the recycle bin must hold.
struct Sim {
    v: Vault,
    bin: HashSet<Uuid>,
    clock: i64,
    stride: i64,
}

impl Sim {
    fn new(v: Vault, clock: i64, stride: i64) -> Sim {
        let bin = in_bin(&v);
        Sim {
            v,
            bin,
            clock,
            stride,
        }
    }

    fn now(&mut self) -> Timestamp {
        self.clock += self.stride;
        ts(self.clock)
    }

    fn apply(&mut self, steps: &[Step]) {
        for s in steps {
            let now = self.now();
            self.step(s, now);
        }
    }

    fn step(&mut self, s: &Step, now: Timestamp) {
        let groups = self.v.groups();
        let live_groups: Vec<Uuid> = groups
            .iter()
            .filter(|g| !g.in_recycle_bin)
            .map(|g| g.group.id())
            .collect();
        let non_root: Vec<Uuid> = groups.iter().skip(1).map(|g| g.group.id()).collect();
        let entries = self.v.entries(true);
        let live_entries: Vec<Uuid> = entries
            .iter()
            .filter(|e| !e.in_recycle_bin)
            .map(|e| e.entry.id())
            .collect();
        let all_entries: Vec<Uuid> = entries.iter().map(|e| e.entry.id()).collect();
        let live_non_root: Vec<Uuid> = groups
            .iter()
            .skip(1)
            .filter(|g| !g.in_recycle_bin)
            .map(|g| g.group.id())
            .collect();
        drop((groups, entries));
        let pick =
            |list: &[Uuid], i: usize| -> Option<Uuid> { (!list.is_empty()).then(|| list[i % list.len()]) };
        match s {
            Step::AddGroup(p, name) => {
                let parent = pick(&live_groups, *p).unwrap();
                self.v.add_group(&parent, name, now).unwrap();
            }
            Step::AddEntry(g) => {
                let group = pick(&live_groups, *g).unwrap();
                self.v.add_entry(&group, now).unwrap();
            }
            Step::Edit(e, chs) => {
                let Some(entry) = pick(&all_entries, *e) else {
                    return;
                };
                let changes = chs.iter().map(to_change).collect();
                let _ = self.v.edit_entry(&entry, changes, now);
            }
            Step::MoveEntry(e, g) => {
                if let (Some(entry), Some(to)) = (pick(&live_entries, *e), pick(&live_groups, *g)) {
                    self.v.move_entry(&entry, &to, now).unwrap();
                }
            }
            Step::MoveGroup(g, t) => {
                if let (Some(group), Some(to)) = (pick(&live_non_root, *g), pick(&live_groups, *t)) {
                    let _ = self.v.move_group(&group, &to, now);
                }
            }
            Step::DeleteEntry(e) => {
                let Some(entry) = pick(&all_entries, *e) else {
                    return;
                };
                match self.v.delete_entry(&entry, now).unwrap() {
                    Deletion::MovedToRecycleBin => {
                        self.bin.insert(entry);
                    }
                    Deletion::Removed => {
                        self.bin.remove(&entry);
                    }
                }
            }
            Step::DeleteGroup(g) => {
                let Some(group) = pick(&non_root, *g) else { return };
                let inside = entries_under(&self.v, &group);
                match self.v.delete_group(&group, now).unwrap() {
                    Deletion::MovedToRecycleBin => self.bin.extend(inside),
                    Deletion::Removed => {
                        for id in inside {
                            self.bin.remove(&id);
                        }
                    }
                }
            }
            Step::EmptyBin => {
                self.v.empty_recycle_bin(now).unwrap();
                self.bin.clear();
            }
        }
    }
}

fn to_change(c: &Ch) -> EntryChange {
    match c {
        Ch::Plain(i, s) => EntryChange::SetField {
            name: FIELD_NAMES[*i].to_owned(),
            value: FieldValue::Plain(s.as_str().into()),
        },
        Ch::Protected(i, s) => EntryChange::SetField {
            name: FIELD_NAMES[*i].to_owned(),
            value: FieldValue::Protected(SecretString::new(s.clone())),
        },
        Ch::RemoveField(i) => EntryChange::RemoveField(FIELD_NAMES[*i].to_owned()),
        Ch::SetAtt(i, d, p) => EntryChange::SetAttachment {
            name: ATT_NAMES[*i].to_owned(),
            data: SecretBytes::new(d.clone()),
            protected: *p,
        },
        Ch::RemoveAtt(i) => EntryChange::RemoveAttachment(ATT_NAMES[*i].to_owned()),
        Ch::Tags(t) => EntryChange::SetTags(t.clone()),
    }
}

fn in_bin(v: &Vault) -> HashSet<Uuid> {
    v.entries(true)
        .iter()
        .filter(|e| e.in_recycle_bin)
        .map(|e| e.entry.id())
        .collect()
}

fn built(base: &[Step]) -> Sim {
    let mut sim = Sim::new(new_vault(), BASE, 1);
    sim.apply(base);
    sim
}

// ------------------------------------------------------------------ summaries

type Fields = Vec<(String, String)>;
type Atts = Vec<(String, Option<Vec<u8>>)>;

#[derive(PartialEq)]
struct EntrySum {
    fields: Fields,
    atts: Atts,
    tags: Vec<String>,
    history: Vec<(Fields, Atts)>,
}

fn fields_of(v: &Vault, e: &kpz_core::Entry) -> Fields {
    e.fields
        .iter()
        .map(|f| {
            (
                f.name().to_owned(),
                v.reveal_in(e, f.name()).unwrap().as_str().to_owned(),
            )
        })
        .collect()
}

fn atts_of(v: &Vault, e: &kpz_core::Entry) -> Atts {
    e.attachments
        .iter()
        .map(|a| {
            (
                a.name.clone(),
                v.attachment_data_of(e, &a.name).map(|d| d.as_bytes().to_vec()),
            )
        })
        .collect()
}

fn summary(v: &Vault) -> BTreeMap<Uuid, EntrySum> {
    v.entries(true)
        .iter()
        .map(|i| {
            let e = i.entry;
            (
                e.id(),
                EntrySum {
                    fields: fields_of(v, e),
                    atts: atts_of(v, e),
                    tags: e.tags().iter().map(|s| (*s).to_owned()).collect(),
                    history: e
                        .history()
                        .iter()
                        .map(|h| (fields_of(v, h), atts_of(v, h)))
                        .collect(),
                },
            )
        })
        .collect()
}

fn group_ids(v: &Vault) -> Vec<Uuid> {
    let mut ids: Vec<Uuid> = v.groups().iter().map(|g| g.group.id()).collect();
    ids.sort();
    ids
}

// ------------------------------------------------------------------ invariants

fn check_invariants(sim: &Sim) -> Result<(), TestCaseError> {
    let v = &sim.v;
    prop_assert!(v.duplicate_uuids().is_empty(), "duplicate UUIDs");
    let max_items = v.meta().history_max_items.unwrap_or(10);
    for item in v.entries(true) {
        let e = item.entry;
        let hist = e.history();
        if max_items >= 0 {
            prop_assert!(hist.len() <= max_items as usize, "history over the item limit");
        }
        let times: Vec<i64> = hist
            .iter()
            .map(|h| {
                h.times
                    .as_ref()
                    .unwrap()
                    .last_modification_time
                    .as_ref()
                    .unwrap()
                    .value()
                    .unwrap()
                    .0
            })
            .collect();
        // Strictly: versions are told apart by their time (KeePassXC warns about two
        // history versions with one time and different content).
        prop_assert!(times.windows(2).all(|w| w[0] < w[1]), "history out of order");
        let cur = e
            .times
            .as_ref()
            .unwrap()
            .last_modification_time
            .as_ref()
            .unwrap()
            .value()
            .unwrap()
            .0;
        prop_assert!(
            times.last().is_none_or(|l| *l < cur),
            "history newer than the entry"
        );
        for version in std::iter::once(e).chain(hist.iter()) {
            for a in &version.attachments {
                prop_assert!(
                    v.attachment_data_of(version, &a.name).is_some(),
                    "dangling attachment"
                );
            }
        }
    }
    prop_assert!(in_bin(v) == sim.bin, "recycle bin content differs from the model");
    Ok(())
}

fn config(cases: u32) -> ProptestConfig {
    ProptestConfig {
        cases,
        ..ProptestConfig::default()
    }
}

// ------------------------------------------------------------------ properties

proptest! {
    #![proptest_config(config(64))]

    /// 1. Random edit sequences keep the invariants.
    #[test]
    fn edit_sequences_keep_invariants(s in steps(30)) {
        let mut sim = Sim::new(new_vault(), BASE, 1);
        for st in &s {
            let now = sim.now();
            sim.step(st, now);
            check_invariants(&sim)?;
        }
    }

    /// 2. Save, open: the same content; saving twice gives the same content.
    #[test]
    fn save_round_trip(s in steps(30)) {
        let sim = built(&s);
        let v = &sim.v;
        let bytes = save(v);
        v.verify_saved(&bytes, &key()).unwrap();
        let reopened = Vault::open(&bytes, &key()).unwrap();
        // Binaries added since the file was read and no longer used are not written (by design).
        let written = Vault::from_kdbx(v.to_kdbx4()).unwrap();
        prop_assert!(reopened.counts() == written.counts());
        prop_assert!(group_ids(&reopened) == group_ids(v));
        let before = summary(v);
        prop_assert!(summary(&reopened) == before, "content changed by save and open");
        prop_assert!(in_bin(&reopened) == sim.bin);

        let again = save(v);
        let reopened2 = Vault::open(&again, &key()).unwrap();
        prop_assert!(summary(&reopened2) == before);
        // And a save of the reopened vault.
        let third = Vault::open(&save(&reopened), &key()).unwrap();
        prop_assert!(summary(&third) == before);
    }
}

proptest! {
    #![proptest_config(config(48))]

    /// 3. Two independent edit sequences from one base, merged.
    #[test]
    fn merge_keeps_entries_and_values(base in steps(10), sa in steps(8), sb in steps(8)) {
        let bytes = save(&built(&base).v);
        let mut a = Sim::new(Vault::open(&bytes, &key()).unwrap(), BASE + 1_000_000, 2);
        let mut b = Sim::new(Vault::open(&bytes, &key()).unwrap(), BASE + 1_000_001, 2);
        a.apply(&sa);
        b.apply(&sb);
        let (mut a, b) = (a.v, b.v);

        let a_deleted: HashSet<Uuid> = a.deleted_objects().iter().filter_map(|d| d.uuid).collect();
        let a_ids: HashSet<Uuid> = a.entries(true).iter().map(|e| e.entry.id()).collect();
        let b_ids: Vec<Uuid> = b.entries(true).iter().map(|e| e.entry.id()).collect();
        let a_cur: BTreeMap<Uuid, Vec<(String, String)>> =
            a.entries(true).iter().map(|e| (e.entry.id(), fields_of(&a, e.entry))).collect();
        let b_cur: BTreeMap<Uuid, Vec<(String, String)>> =
            b.entries(true).iter().map(|e| (e.entry.id(), fields_of(&b, e.entry))).collect();

        // Entries deleted by themselves (not with their group) on the only side that has
        // them, or on both: still in the (one) recycle bin after the merge.
        let direct = |v: &Vault| -> HashSet<Uuid> {
            let bin = v.recycle_bin();
            let entries = v.entries(true);
            entries.iter().filter(|e| Some(e.group.id()) == bin).map(|e| e.entry.id()).collect()
        };
        let (a_gone, b_gone) = (direct(&a), direct(&b));
        a.merge(&b, ts(BASE + 10_000_000)).unwrap();
        for e in a.entries(false) {
            let id = e.entry.id();
            let still = (a_gone.contains(&id) && (!b_ids.contains(&id) || b_gone.contains(&id)))
                || (b_gone.contains(&id) && !a_ids.contains(&id));
            prop_assert!(!still, "a deleted entry came back");
        }
        prop_assert!(a.duplicate_uuids().is_empty());

        let merged_ids: HashSet<Uuid> = a.entries(true).iter().map(|e| e.entry.id()).collect();
        // An entry of b may stay gone only when a deleted that entry itself: a group
        // deletion never takes an entry the deleting side did not know.
        for id in &b_ids {
            prop_assert!(merged_ids.contains(id) || a_deleted.contains(id), "entry of b lost");
        }
        for item in a.entries(true) {
            let id = item.entry.id();
            let hist = item.entry.history();
            if hist.len() >= 10 {
                continue; // may have been pruned at the limit
            }
            let present = |name: &str, value: &str| -> bool {
                std::iter::once(item.entry).chain(hist.iter()).any(|e| {
                    e.field(name).is_some_and(|_| a.reveal_in(e, name).unwrap().as_str() == value)
                })
            };
            for side in [&a_cur, &b_cur] {
                if let Some(fields) = side.get(&id) {
                    for (n, val) in fields {
                        prop_assert!(present(n, val), "a field value was lost in the merge");
                    }
                }
            }
        }

        // Merging again: nothing to do.
        let r = a.merge(&b, ts(BASE + 10_000_100)).unwrap();
        prop_assert!(!r.changed(), "second merge changed the vault: {:?}", r);
    }

    /// 4. A vault merged with a copy of itself does not change.
    #[test]
    fn merge_with_own_copy_changes_nothing(s in steps(25)) {
        let bytes = save(&built(&s).v);
        let mut a = Vault::open(&bytes, &key()).unwrap();
        let b = Vault::open(&bytes, &key()).unwrap();
        let before = summary(&a);
        let r = a.merge(&b, ts(BASE + 10_000_000)).unwrap();
        prop_assert!(!r.changed(), "{:?}", r);
        prop_assert!(summary(&a) == before);
        prop_assert!(group_ids(&a) == group_ids(&b));
    }
}
