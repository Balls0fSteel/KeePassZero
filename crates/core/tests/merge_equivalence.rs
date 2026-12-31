//! Merge equivalence: many generated pairs of divergent vaults are merged and the whole
//! result (document, binary pool, report, second merge) is hashed and compared with a
//! recorded value. The recorded values were taken from the linear-lookup merge before it
//! was indexed (see docs/reviews/m2-engine.md), so this test proves the indexed merge
//! gives exactly the same result; those that involve two recycle bins, or a bin only one
//! side kept, were recorded again when the merge learned to join them. The VaultBadger rename
//! changed only Meta/Generator, verified against all 400 original fingerprints.
//! UUIDs are random per run; the dump replaces each by the
//! number of its first appearance in document order, so the hash does not depend on them.
//!
//! To record again after a deliberate change of merge rules:
//! `KPZ_BLESS=1 cargo test -p kpz-core --test merge_equivalence`.
//! Synthetic data only. A bigger release-mode workload is in the ignored test of this file.

#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing,
    clippy::print_stderr
)]

use std::collections::HashMap;
use std::fmt::Write as _;

use kpz_core::{Deletion, EntryChange, FieldValue, NewDatabase, Timestamp, Uuid, Vault, VaultSaveOptions};
use kpz_kdbx::CompositeKey;
use kpz_kdbx::crypto::cipher::Cipher;
use kpz_kdbx::crypto::kdf::Kdf;
use kpz_kdbx::header::Compression;
use kpz_kdbx::secret::{SecretBytes, SecretString};
use kpz_kdbx::xml::{Element, Value};

const BASE: i64 = 1_800_000_000;
const CASES: u64 = 400;
/// From this case on the two sides make different recycle bins.
const TWO_BINS: u64 = 300;
const GOLDEN: &str = "tests/merge_equivalence.golden";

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
    fn text(&mut self) -> String {
        const WORDS: &[&str] = &[
            "alpha", "beta", "gamma", "a&b", "x<y>", "é", "日本", "q\"r", "", "same",
        ];
        WORDS[self.below(WORDS.len())].to_owned()
    }
}

fn ts(t: i64) -> Timestamp {
    Timestamp::from_unix(t).unwrap()
}

fn key() -> CompositeKey {
    CompositeKey::new().with_password(b"pw")
}

fn new_vault() -> Vault {
    Vault::create(
        NewDatabase {
            name: "Equivalence".to_owned(),
            cipher: Cipher::ChaCha20,
            kdf: Kdf::new_aes(100).unwrap(),
            compression: Compression::Gzip,
        },
        ts(BASE),
    )
    .unwrap()
}

const FIELDS: &[&str] = &["Title", "UserName", "Password", "URL", "Notes", "alpha", "beta"];
const ATTS: &[&str] = &["f1", "f2", "é.bin"];

fn change(rng: &mut Rng) -> EntryChange {
    match rng.below(8) {
        0..=2 => EntryChange::SetField {
            name: FIELDS[rng.below(FIELDS.len())].to_owned(),
            value: FieldValue::Plain(rng.text().as_str().into()),
        },
        3 | 4 => EntryChange::SetField {
            name: FIELDS[rng.below(FIELDS.len())].to_owned(),
            value: FieldValue::Protected(SecretString::new(rng.text())),
        },
        5 => EntryChange::RemoveField(FIELDS[rng.below(FIELDS.len())].to_owned()),
        6 => EntryChange::SetAttachment {
            name: ATTS[rng.below(ATTS.len())].to_owned(),
            data: SecretBytes::new(vec![u8::try_from(rng.below(4)).unwrap(); 1 + rng.below(5)]),
            protected: rng.below(2) == 0,
        },
        _ => EntryChange::SetTags(Some(rng.text())),
    }
}

/// One random edit of the vault at time `now`.
fn step(v: &mut Vault, rng: &mut Rng, now: Timestamp) {
    let groups = v.groups();
    let live: Vec<Uuid> = groups
        .iter()
        .filter(|g| !g.in_recycle_bin)
        .map(|g| g.group.id())
        .collect();
    let non_root: Vec<Uuid> = groups.iter().skip(1).map(|g| g.group.id()).collect();
    let live_non_root: Vec<Uuid> = groups
        .iter()
        .skip(1)
        .filter(|g| !g.in_recycle_bin)
        .map(|g| g.group.id())
        .collect();
    let entries = v.entries(true);
    let all: Vec<Uuid> = entries.iter().map(|e| e.entry.id()).collect();
    let live_entries: Vec<Uuid> = entries
        .iter()
        .filter(|e| !e.in_recycle_bin)
        .map(|e| e.entry.id())
        .collect();
    drop((groups, entries));
    let pick = |list: &[Uuid], rng: &mut Rng| (!list.is_empty()).then(|| list[rng.below(list.len())]);
    match rng.below(24) {
        0..=1 => {
            let p = pick(&live, rng).unwrap();
            let name = rng.text();
            v.add_group(&p, &name, now).unwrap();
        }
        2..=6 => {
            let g = pick(&live, rng).unwrap();
            let id = v.add_entry(&g, now).unwrap();
            let changes = (0..1 + rng.below(3)).map(|_| change(rng)).collect();
            let _ = v.edit_entry(&id, changes, now);
        }
        7..=13 => {
            if let Some(e) = pick(&all, rng) {
                let changes = (0..1 + rng.below(3)).map(|_| change(rng)).collect();
                let _ = v.edit_entry(&e, changes, now);
            }
        }
        14..=15 => {
            if let (Some(e), Some(g)) = (pick(&live_entries, rng), pick(&live, rng)) {
                let _ = v.move_entry(&e, &g, now);
            }
        }
        16 => {
            if let (Some(g), Some(t)) = (pick(&live_non_root, rng), pick(&live, rng)) {
                let _ = v.move_group(&g, &t, now);
            }
        }
        17..=18 => {
            if let Some(e) = pick(&all, rng) {
                let _: Deletion = v.delete_entry(&e, now).unwrap();
            }
        }
        19 => {
            if let Some(g) = pick(&non_root, rng) {
                let _ = v.delete_group(&g, now);
            }
        }
        20 => {
            if rng.below(3) == 0 {
                v.empty_recycle_bin(now).unwrap();
            }
        }
        21 => {
            if let Some(g) = pick(&non_root, rng) {
                let name = rng.text();
                let _ = v.rename_group(&g, &name, now);
            }
        }
        22 => {
            let mut png = vec![0x89, b'P', b'N', b'G', 0x0D, 0x0A, 0x1A, 0x0A];
            png.push(u8::try_from(rng.below(3)).unwrap());
            let _ = v.add_custom_icon(png, None, now);
        }
        _ => {
            let icons = v.custom_icons();
            if !icons.is_empty() {
                let i = rng.below(icons.len());
                let _ = v.remove_custom_icon(&icons[i].uuid, now);
            }
        }
    }
}

struct Plan {
    seed: u64,
    base_steps: usize,
    steps_a: usize,
    steps_b: usize,
    start_a: i64,
    start_b: i64,
    stride_a: i64,
    stride_b: i64,
    two_bins: bool,
}

fn plan(case: u64) -> Plan {
    let mut r = Rng(0x9E37_79B9_7F4A_7C15 ^ (case + 1).wrapping_mul(0xD6E8_FEB8_6659_FD93));
    r.next();
    let big = case % 10 == 9;
    let (start_a, start_b, stride_a, stride_b) = match case % 4 {
        0 => (BASE + 1000, BASE + 1000, 1, 1), // equal timestamps everywhere
        1 => (BASE + 1000, BASE + 1001, 2, 2),
        2 => (BASE + 1000, BASE + 1000, 1, 0), // b edits all at one instant
        _ => (BASE + 5000, BASE + 1000, 3, 7),
    };
    Plan {
        seed: r.next() | 1,
        base_steps: if big { 120 } else { 5 + r.below(35) },
        steps_a: if big { 80 } else { 3 + r.below(30) },
        steps_b: if big { 80 } else { 3 + r.below(30) },
        start_a,
        start_b,
        stride_a,
        stride_b,
        two_bins: case >= TWO_BINS,
    }
}

/// The two diverged vaults of a case (fresh UUIDs for the new objects each call).
fn diverged(p: &Plan) -> (Vault, Vault) {
    let mut rng = Rng(p.seed);
    let mut base = new_vault();
    for i in 0..p.base_steps {
        step(&mut base, &mut rng, ts(BASE + 1 + i64::try_from(i).unwrap()));
    }
    // Both sides share one recycle bin; a few of these cases still come to have two by
    // deleting it.
    let root = base.root().id();
    let tmp = base.add_entry(&root, ts(BASE + 500)).unwrap();
    base.delete_entry(&tmp, ts(BASE + 501)).unwrap();
    if p.two_bins {
        // After the bin was deleted for good, each side makes one with a random UUID.
        let bin = base.recycle_bin().unwrap();
        base.delete_group(&bin, ts(BASE + 502)).unwrap();
    }
    let bytes = base.save(&key(), &VaultSaveOptions::default()).unwrap();
    let mut a = Vault::open(&bytes, &key()).unwrap();
    let mut b = Vault::open(&bytes, &key()).unwrap();
    let (mut ra, mut rb) = (Rng(p.seed ^ 0xA), Rng(p.seed ^ 0xB));
    for i in 0..p.steps_a {
        step(
            &mut a,
            &mut ra,
            ts(p.start_a + p.stride_a * i64::try_from(i).unwrap()),
        );
    }
    for i in 0..p.steps_b {
        step(
            &mut b,
            &mut rb,
            ts(p.start_b + p.stride_b * i64::try_from(i).unwrap()),
        );
    }
    let mut ids = HashMap::new();
    (renumbered(&a, &mut ids), renumbered(&b, &mut ids))
}

/// The same vault with every UUID replaced by one made from the number of its first
/// appearance: a merge breaks some ties by the order of UUIDs, and random ones would make
/// the result differ from run to run.
fn renumbered(v: &Vault, ids: &mut HashMap<String, String>) -> Vault {
    fn walk(e: &mut Element, ids: &mut HashMap<String, String>) {
        if let Value::Text(t) = &e.value
            && is_uuid_text(t.as_str())
            && t.as_str() != NIL
        {
            let n = u128::try_from(ids.len()).unwrap() + 1;
            let new = ids.entry(t.as_str().to_owned()).or_insert_with(|| {
                Uuid(
                    n.wrapping_mul(0x9E37_79B9_7F4A_7C15_F39C_C060_5CED_C835)
                        .to_be_bytes(),
                )
                .to_base64()
            });
            e.value = Value::Text(new.as_str().into());
        }
        for c in &mut e.children {
            walk(c, ids);
        }
    }
    let mut document = v.to_document();
    walk(&mut document.root, ids);
    Vault::from_parts(v.header().clone(), v.inner_header().cloned(), document).unwrap()
}

// ------------------------------------------------------------------ dump and hash

const NIL: &str = "AAAAAAAAAAAAAAAAAAAAAA==";

fn is_uuid_text(s: &str) -> bool {
    s.len() == 24
        && s.ends_with("==")
        && s.bytes()
            .all(|c| c.is_ascii_alphanumeric() || c == b'+' || c == b'/' || c == b'=')
}

fn dump_element(e: &Element, out: &mut String, labels: &mut HashMap<String, usize>, depth: usize) {
    let _ = write!(out, "{:depth$}<{}", "", e.name, depth = depth);
    for (k, v) in &e.attrs {
        let _ = write!(out, " {k}={v:?}");
    }
    let text = |s: &str, labels: &mut HashMap<String, usize>| -> String {
        if is_uuid_text(s) && s != NIL {
            let n = labels.len();
            format!("#{}", labels.entry(s.to_owned()).or_insert(n))
        } else {
            s.to_owned()
        }
    };
    match &e.value {
        Value::None => {}
        Value::Text(t) => {
            let _ = write!(out, " T{:?}", text(t.as_str(), labels));
        }
        Value::Protected(s) => {
            let _ = write!(out, " P{:?}", String::from_utf8_lossy(&s.open()));
        }
        Value::ProtectedBytes(s) => {
            let _ = write!(out, " B{:?}", s.open().to_vec());
        }
        Value::SealedText(s) => {
            let _ = write!(out, " S{:?}", String::from_utf8_lossy(&s.open()));
        }
    }
    out.push('\n');
    for c in &e.children {
        dump_element(c, out, labels, depth + 1);
    }
}

fn dump(v: &Vault) -> String {
    let mut out = String::new();
    let mut labels = HashMap::new();
    dump_element(&v.to_document().root, &mut out, &mut labels, 0);
    if let Some(ih) = v.inner_header() {
        for b in &ih.binaries {
            let _ = writeln!(out, "pool flags={} data={:?}", b.flags, b.data.as_bytes());
        }
    }
    out
}

fn fnv(s: &str) -> u64 {
    let mut h: u64 = 0xcbf2_9ce4_8422_2325;
    for b in s.bytes() {
        h ^= u64::from(b);
        h = h.wrapping_mul(0x0100_0000_01b3);
    }
    h
}

/// Merge `b` into `a` and describe everything that came out of it.
fn merged(a: &mut Vault, b: &Vault) -> String {
    let mut out = String::new();
    let first = a.merge(b, ts(BASE + 10_000_000));
    let _ = writeln!(out, "first: {first:?}");
    out.push_str(&dump(a));
    let second = a.merge(b, ts(BASE + 10_000_100));
    let _ = writeln!(out, "second: {second:?}");
    out.push_str(&dump(a));
    out
}

fn case_hash(case: u64) -> u64 {
    let p = plan(case);
    let (mut a, b) = diverged(&p);
    let forward = merged(&mut a, &b);
    let (a2, mut b2) = diverged(&p);
    let backward = merged(&mut b2, &a2);
    if let Some(dir) = std::env::var_os("KPZ_DUMP_DIR") {
        let dir = std::path::Path::new(&dir);
        std::fs::write(dir.join(format!("{case}-forward.txt")), &forward).unwrap();
        std::fs::write(dir.join(format!("{case}-backward.txt")), &backward).unwrap();
    }
    fnv(&forward) ^ fnv(&backward).rotate_left(17)
}

#[test]
fn merge_results_match_the_recorded_ones() {
    let hashes: Vec<u64> = (0..CASES).map(case_hash).collect();
    let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join(GOLDEN);
    if std::env::var_os("KPZ_BLESS").is_some() {
        let text: String = hashes
            .iter()
            .enumerate()
            .map(|(i, h)| format!("{i} {h:016x}\n"))
            .collect();
        std::fs::write(&path, text).unwrap();
        return;
    }
    let want = std::fs::read_to_string(&path).expect("golden file");
    let want: Vec<&str> = want.lines().collect();
    assert_eq!(want.len(), hashes.len(), "number of recorded cases");
    for (i, h) in hashes.iter().enumerate() {
        assert_eq!(
            want[i],
            format!("{i} {h:016x}"),
            "merge result of case {i} changed"
        );
    }
}

/// Two divergent vaults of 10,000 entries, a few thousand changes on each side. Run in
/// release mode: `cargo nextest run -p kpz-core --release --run-ignored ignored-only`.
#[test]
#[ignore = "large release workload"]
fn merge_of_large_divergent_vaults_is_fast() {
    use std::time::Instant;

    // KPZ_BENCH_ENTRIES: a bigger vault for scaling checks (changes scale with it).
    let entries_n: usize = std::env::var("KPZ_BENCH_ENTRIES")
        .ok()
        .and_then(|v| v.parse().ok())
        .unwrap_or(10_000);
    let scale = entries_n / 10_000;
    const GROUPS: usize = 100;
    let mut base = new_vault();
    let root = base.root().id();
    let mut groups = Vec::new();
    for i in 0..GROUPS {
        groups.push(
            base.add_group(&root, &format!("Group {i}"), ts(BASE + 1))
                .unwrap(),
        );
    }
    let tmp = base.add_entry(&root, ts(BASE + 1)).unwrap();
    base.delete_entry(&tmp, ts(BASE + 1)).unwrap(); // both sides share this recycle bin
    let mut ids = Vec::new();
    for i in 0..entries_n {
        let id = base.add_entry(&groups[i % GROUPS], ts(BASE + 2)).unwrap();
        let change = |name: &str, value: FieldValue| EntryChange::SetField {
            name: name.to_owned(),
            value,
        };
        let changes = vec![
            change(
                "Title",
                FieldValue::Plain(format!("Account {i:05}").as_str().into()),
            ),
            change(
                "Password",
                FieldValue::Protected(SecretString::new(format!("pw{i}"))),
            ),
        ];
        base.edit_entry(&id, changes, ts(BASE + 2)).unwrap();
        ids.push(id);
    }
    let bytes = base.save(&key(), &VaultSaveOptions::default()).unwrap();
    drop(base);
    let side = |seed: u64, start: i64| -> Vault {
        let mut v = Vault::open(&bytes, &key()).unwrap();
        let mut rng = Rng(seed);
        let mut t = start;
        let mut tick = || {
            t += 1;
            ts(t)
        };
        for _ in 0..2000 * scale.max(1) {
            let e = ids[rng.below(ids.len())];
            let change = EntryChange::SetField {
                name: "Notes".to_owned(),
                value: FieldValue::Plain(rng.text().as_str().into()),
            };
            let _ = v.edit_entry(&e, vec![change], tick());
        }
        for _ in 0..500 * scale.max(1) {
            let g = groups[rng.below(GROUPS)];
            let id = v.add_entry(&g, tick()).unwrap();
            let _ = v.edit_entry(&id, vec![EntryChange::SetTags(Some("new".to_owned()))], tick());
        }
        for _ in 0..300 * scale.max(1) {
            let (e, g) = (ids[rng.below(ids.len())], groups[rng.below(GROUPS)]);
            let _ = v.move_entry(&e, &g, tick());
        }
        for _ in 0..200 * scale.max(1) {
            let _ = v.delete_entry(&ids[rng.below(ids.len())], tick());
        }
        for _ in 0..20 {
            let (g, t) = (groups[rng.below(GROUPS)], groups[rng.below(GROUPS)]);
            let _ = v.move_group(&g, &t, tick());
        }
        for _ in 0..10 {
            let _ = v.add_group(&root, "New", tick());
        }
        v
    };
    let mut a = side(1, BASE + 1_000_000);
    let b = side(2, BASE + 1_000_500);
    let start = Instant::now();
    let report = a.merge(&b, ts(BASE + 10_000_000)).unwrap();
    let took = start.elapsed();
    eprintln!("entries={entries_n} merge={took:?} {report:?}");
    assert!(report.changed());
    let start = Instant::now();
    let again = a.merge(&b, ts(BASE + 10_000_100)).unwrap();
    let again_took = start.elapsed();
    eprintln!("second merge={again_took:?}");
    assert!(!again.changed());
    assert!(
        took < std::time::Duration::from_secs(BOUND_SECS),
        "merge took {took:?}"
    );
}

/// Measured in release mode on the development Mac: about 0.12 s with the index, about
/// 0.65 s with the linear lookups (and 7 s against 0.57 s at 40,000 entries). The bound
/// leaves room for slow machines.
const BOUND_SECS: u64 = 2;
