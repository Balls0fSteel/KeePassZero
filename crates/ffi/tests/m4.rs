//! M4 additions to the FFI: quick-unlock material, the KDF outside the vault's mutex, and
//! the options the Mac library view needs (groups, smart lists, tags).

#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing,
    clippy::print_stdout,
    clippy::print_stderr
)]

use std::path::PathBuf;
use std::sync::Arc;
use std::time::{Duration, Instant};

use kpz_ffi::{
    CancelToken, Command, Credentials, EntryEdit, KdfSettings, NewVaultSettings, SaveOptions, SearchOptions,
    SecretBytes, SecretString, UnlockPath, Vault, VaultError, quick_unlock_skips_kdf,
};
use kpz_kdbx::crypto::kdf::kdf_runs_on_this_thread;

const NOW: i64 = 1_700_000_000;
const FAST: &str = "k40_aeskdf10_aes_pw.kdbx";
const K3: &str = "k3_aeskdf6000_salsa20_pw.kdbx";
const PASSWORD: &str = "demopass";
const SECRET: &str = "SENTINEL-SECRET-5d1e";
const TITLE: &str = "SENTINEL-TITLE-0b7c";

fn fixture(name: &str) -> Vec<u8> {
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../tests/fixtures")
        .join(name);
    std::fs::read(path).unwrap()
}

fn password(p: &str) -> Credentials {
    Credentials {
        password: Some(SecretBytes::new(p.as_bytes().to_vec())),
        key_file: None,
    }
}

fn runs() -> u64 {
    kdf_runs_on_this_thread()
}

fn quick(bytes: &[u8], material: &SecretBytes) -> Result<Arc<Vault>, VaultError> {
    Vault::open_with_quick_unlock(bytes.to_vec(), material.clone(), None)
}

fn titles(v: &Vault) -> Vec<Option<String>> {
    v.entries(String::new(), SearchOptions::default())
        .unwrap()
        .into_iter()
        .map(|e| e.title)
        .collect()
}

// ------------------------------------------------------------------ quick unlock

#[test]
fn material_round_trip_skips_the_kdf() {
    for name in [FAST, K3] {
        let bytes = fixture(name);
        let before = runs();
        let v = Vault::open(bytes.clone(), password(PASSWORD), None).unwrap();
        assert_eq!(runs(), before + 1, "{name}: a full open runs the KDF");
        assert_eq!(v.unlock_path().unwrap(), UnlockPath::Credentials);
        let m = v.quick_unlock_material().unwrap();
        assert_eq!(m.len(), 97);
        assert_eq!(m.as_bytes()[0], 1, "version byte");

        let before = runs();
        let q = quick(&bytes, &m).unwrap();
        assert_eq!(runs(), before, "{name}: the fast path runs no KDF");
        assert_eq!(q.unlock_path().unwrap(), UnlockPath::QuickUnlockWithoutKdf);
        assert_eq!(titles(&q), titles(&v));
        // Still current: the same material comes back.
        assert_eq!(q.quick_unlock_material().unwrap(), m);
    }
}

#[test]
fn a_renewed_seed_takes_the_composite_path() {
    let v = Vault::open(fixture(FAST), password(PASSWORD), None).unwrap();
    let old = v.quick_unlock_material().unwrap();

    // A save (fresh seed) and its verification run the KDF once between them.
    let before = runs();
    let saved = v.save(SaveOptions::default(), None).unwrap();
    v.verify_saved(saved.clone(), None).unwrap();
    assert_eq!(runs(), before + 1);
    let fresh = v.quick_unlock_material().unwrap();
    assert_ne!(fresh, old, "a verified save describes the new file");

    // Told beforehand, without any KDF: the old material no longer skips it, the fresh one
    // does; junk never does.
    let before = runs();
    assert!(!quick_unlock_skips_kdf(saved.clone(), old.clone()));
    assert!(quick_unlock_skips_kdf(saved.clone(), fresh.clone()));
    assert!(quick_unlock_skips_kdf(fixture(FAST), old.clone()));
    assert!(!quick_unlock_skips_kdf(
        saved.clone(),
        SecretBytes::new(vec![1, 2, 3])
    ));
    assert!(!quick_unlock_skips_kdf(b"not kdbx".to_vec(), fresh.clone()));
    assert_eq!(runs(), before);

    let before = runs();
    let q = quick(&saved, &old).unwrap();
    assert_eq!(
        runs(),
        before + 1,
        "stale fingerprint: the KDF runs on the composite key"
    );
    assert_eq!(q.unlock_path().unwrap(), UnlockPath::QuickUnlockWithKdf);
    assert_eq!(q.quick_unlock_material().unwrap(), fresh);
    assert_eq!(titles(&q), titles(&v));

    let before = runs();
    let q2 = quick(&saved, &fresh).unwrap();
    assert_eq!(runs(), before);
    assert_eq!(q2.unlock_path().unwrap(), UnlockPath::QuickUnlockWithoutKdf);
    // The old file still opens fast with the old material.
    assert_eq!(
        quick(&fixture(FAST), &old).unwrap().unlock_path().unwrap(),
        UnlockPath::QuickUnlockWithoutKdf
    );
}

#[test]
fn bad_material_is_a_wrong_key() {
    let bytes = fixture(FAST);
    let v = Vault::open(bytes.clone(), password(PASSWORD), None).unwrap();
    let good = v.quick_unlock_material().unwrap().as_bytes().to_vec();

    let mut cases: Vec<Vec<u8>> = vec![
        Vec::new(),
        vec![1],
        good[..96].to_vec(),
        [good.clone(), vec![0]].concat(),
        vec![0xFF; 97],
    ];
    let mut version = good.clone();
    version[0] = 2;
    cases.push(version);
    let mut random_body = vec![1u8];
    random_body.extend((0..96u32).map(|i| (i * 37 % 251) as u8));
    cases.push(random_body);
    // Right fingerprint, wrong transformed key.
    let mut wrong_key = good.clone();
    wrong_key[40] ^= 1;
    cases.push(wrong_key);
    // Wrong fingerprint and composite key: the KDF runs and fails.
    let mut wrong_both = good.clone();
    wrong_both[5] ^= 1;
    wrong_both[70] ^= 1;
    cases.push(wrong_both);
    for (i, c) in cases.into_iter().enumerate() {
        assert_eq!(
            quick(&bytes, &SecretBytes::new(c)).unwrap_err(),
            VaultError::WrongKey,
            "case {i}"
        );
    }

    // Material of another database.
    let other = Vault::create(
        NewVaultSettings {
            name: "Other".into(),
            cipher: None,
            kdf: Some(KdfSettings::AesKdf { rounds: 10 }),
            compression: None,
        },
        password("another"),
        NOW,
    )
    .unwrap();
    assert_eq!(other.quick_unlock_material().unwrap_err(), VaultError::NotFound);
    let other_bytes = other.save(SaveOptions::default(), None).unwrap();
    other.verify_saved(other_bytes, None).unwrap();
    let foreign = other.quick_unlock_material().unwrap();
    assert_eq!(quick(&bytes, &foreign).unwrap_err(), VaultError::WrongKey);
}

#[test]
fn material_never_shows_in_debug() {
    let v = Vault::open(fixture(FAST), password(PASSWORD), None).unwrap();
    let m = v.quick_unlock_material().unwrap();
    assert_eq!(format!("{m:?}"), "SecretBytes(<97 bytes redacted>)");
    let q = quick(&fixture(FAST), &m).unwrap();
    let dbg = format!("{q:?} {:?}", q.unlock_path().unwrap());
    let hex: String = m.as_bytes()[1..9].iter().map(|b| format!("{b:02x}")).collect();
    assert!(!dbg.contains(&hex));
    assert_eq!(format!("{q:?}"), "Vault { locked: false, .. }");
}

#[test]
fn credentials_change_retires_the_material() {
    let v = Vault::open(fixture(FAST), password(PASSWORD), None).unwrap();
    let old = v.quick_unlock_material().unwrap();
    v.apply(
        Command::ChangeCredentials {
            credentials: password("new password"),
        },
        NOW,
    )
    .unwrap();
    assert_eq!(v.quick_unlock_material().unwrap_err(), VaultError::NotFound);
    let saved = v.save(SaveOptions::default(), None).unwrap();
    assert_eq!(v.quick_unlock_material().unwrap_err(), VaultError::NotFound);
    v.verify_saved(saved.clone(), None).unwrap();
    let new = v.quick_unlock_material().unwrap();
    assert_eq!(quick(&saved, &old).unwrap_err(), VaultError::WrongKey);
    assert_eq!(
        quick(&saved, &new).unwrap().unlock_path().unwrap(),
        UnlockPath::QuickUnlockWithoutKdf
    );
    Vault::open(saved, password("new password"), None).unwrap();
}

#[test]
fn first_save_after_a_fast_unlock_checks_the_composite_key() {
    let bytes = fixture(FAST);
    let v = Vault::open(bytes.clone(), password(PASSWORD), None).unwrap();
    let m = v.quick_unlock_material().unwrap();

    // Honest material: the save checks the composite key (one KDF) and derives the new
    // key (another); later saves need only the second.
    let q = quick(&bytes, &m).unwrap();
    let before = runs();
    let saved = q.save(SaveOptions::default(), None).unwrap();
    assert_eq!(runs(), before + 2);
    q.verify_saved(saved.clone(), None).unwrap();
    Vault::open(saved, password(PASSWORD), None).unwrap();
    let before = runs();
    q.save(SaveOptions::default(), None).unwrap();
    assert_eq!(runs(), before + 1);

    // Material whose transformed key opens the file but whose composite key is not the
    // user's: nothing may be written with it.
    let mut forged = m.as_bytes().to_vec();
    forged[1] ^= 1;
    let f = quick(&bytes, &SecretBytes::new(forged)).unwrap();
    assert_eq!(f.unlock_path().unwrap(), UnlockPath::QuickUnlockWithoutKdf);
    assert_eq!(
        f.save(SaveOptions::default(), None).unwrap_err(),
        VaultError::WrongKey
    );
}

#[test]
fn keeping_the_seed_reuses_the_key() {
    let v = Vault::open(fixture(FAST), password(PASSWORD), None).unwrap();
    let m = v.quick_unlock_material().unwrap();
    let keep = SaveOptions {
        allow_upgrade: false,
        renew_kdf_seed: false,
    };
    let before = runs();
    let saved = v.save(keep, None).unwrap();
    v.verify_saved(saved.clone(), None).unwrap();
    assert_eq!(runs(), before, "same seed and KDF: no KDF at all");
    assert_eq!(v.quick_unlock_material().unwrap(), m);
    assert_eq!(
        quick(&saved, &m).unwrap().unlock_path().unwrap(),
        UnlockPath::QuickUnlockWithoutKdf
    );
}

/// Also after a save with a new seed, which the header read at the opening does not have.
#[test]
fn keeping_the_seed_means_the_one_of_the_last_save() {
    let v = Vault::open(fixture(FAST), password(PASSWORD), None).unwrap();
    let saved = v.save(SaveOptions::default(), None).unwrap();
    v.verify_saved(saved, None).unwrap();
    let before = runs();
    let keep = SaveOptions {
        allow_upgrade: false,
        renew_kdf_seed: false,
    };
    let again = v.save(keep, None).unwrap();
    v.verify_saved(again.clone(), None).unwrap();
    assert_eq!(runs(), before);
    Vault::open(again, password(PASSWORD), None).unwrap();
}

#[test]
fn key_memory_is_locked() {
    let v = Vault::open(fixture(FAST), password(PASSWORD), None).unwrap();
    #[cfg(target_os = "macos")]
    assert!(v.key_memory_locked());
    v.lock();
    assert!(!v.key_memory_locked());
}

// ------------------------------------------------------------------ KDF outside the lock

fn heavy_vault() -> Arc<Vault> {
    Vault::create(
        NewVaultSettings {
            name: "Heavy".into(),
            cipher: None,
            // Far longer than any test: only the lock ends it.
            kdf: Some(KdfSettings::AesKdf {
                rounds: kpz_kdbx::limits::MAX_AES_KDF_ROUNDS,
            }),
            compression: None,
        },
        password("p"),
        NOW,
    )
    .unwrap()
}

#[test]
fn lock_returns_at_once_while_a_save_derives() {
    let v = heavy_vault();
    let saver = {
        let v = Arc::clone(&v);
        std::thread::spawn(move || v.save(SaveOptions::default(), None))
    };
    std::thread::sleep(Duration::from_millis(300));
    // Reads do not wait for the KDF either.
    let t = Instant::now();
    v.info().unwrap();
    assert!(t.elapsed() < Duration::from_millis(200));
    let t = Instant::now();
    v.lock();
    assert!(
        t.elapsed() < Duration::from_millis(200),
        "lock waited for the KDF"
    );
    let t = Instant::now();
    assert_eq!(saver.join().unwrap().unwrap_err(), VaultError::Locked);
    assert!(t.elapsed() < Duration::from_secs(2), "the KDF was not stopped");
    assert!(v.is_locked());
}

#[test]
fn a_cancelled_save_leaves_the_vault_open() {
    let v = heavy_vault();
    let token = Arc::new(CancelToken::new());
    let saver = {
        let v = Arc::clone(&v);
        let token = Arc::clone(&token);
        std::thread::spawn(move || v.save(SaveOptions::default(), Some(token)))
    };
    std::thread::sleep(Duration::from_millis(200));
    token.cancel();
    assert_eq!(saver.join().unwrap().unwrap_err(), VaultError::Cancelled);
    assert!(!v.is_locked());
    v.info().unwrap();
}

#[test]
fn lock_stops_a_merge_open() {
    // A KDBX 3.1 file with a huge AES-KDF: the merge's open derives far longer than this.
    let mut other = fixture(K3);
    let mut at = 12;
    loop {
        let id = other[at];
        let len = u16::from_le_bytes([other[at + 1], other[at + 2]]) as usize;
        assert_ne!(id, 0);
        if id == 6 {
            other[at + 3..at + 11].copy_from_slice(&kpz_kdbx::limits::MAX_AES_KDF_ROUNDS.to_le_bytes());
            break;
        }
        at += 3 + len;
    }
    let v = Vault::open(fixture(FAST), password(PASSWORD), None).unwrap();
    let merger = {
        let v = Arc::clone(&v);
        std::thread::spawn(move || v.merge(other, Some(password(PASSWORD)), NOW, None))
    };
    std::thread::sleep(Duration::from_millis(300));
    let t = Instant::now();
    v.lock();
    assert!(t.elapsed() < Duration::from_millis(200));
    assert_eq!(merger.join().unwrap().unwrap_err(), VaultError::Locked);
}

// ------------------------------------------------------------------ library view

fn set(name: &str, value: &str) -> EntryEdit {
    EntryEdit::SetField {
        name: name.into(),
        value: SecretString::new(value.to_owned()),
        protect: None,
    }
}

struct Library {
    v: Arc<Vault>,
    root: String,
    work: String,
    deep: String,
    bin: String,
    a: String,
    b: String,
    c: String,
    d: String,
}

fn library() -> Library {
    let v = Vault::create(
        NewVaultSettings {
            name: "Library".into(),
            cipher: None,
            kdf: Some(KdfSettings::AesKdf { rounds: 10 }),
            compression: None,
        },
        password("p"),
        NOW,
    )
    .unwrap();
    let root = v.info().unwrap().root_group_id;
    let group = |parent: &str, name: &str| {
        v.apply(
            Command::AddGroup {
                parent_id: parent.to_owned(),
                name: name.into(),
            },
            NOW,
        )
        .unwrap()
        .created_id
        .unwrap()
    };
    let work = group(&root, "Work");
    let deep = group(&work, "Deep");
    let entry = |g: &str, edits: Vec<EntryEdit>| {
        let id = v
            .apply(
                Command::AddEntry {
                    group_id: g.to_owned(),
                },
                NOW,
            )
            .unwrap()
            .created_id
            .unwrap();
        v.apply(
            Command::EditEntry {
                entry_id: id.clone(),
                changes: edits,
            },
            NOW,
        )
        .unwrap();
        id
    };
    let a = entry(
        &root,
        vec![
            set("Title", TITLE),
            set(
                "otp",
                &format!("otpauth://totp/x?secret=JBSWY3DPEHPK3PXP&issuer={SECRET}"),
            ),
            EntryEdit::SetTags {
                tags: Some(format!("Finance;{TITLE}")),
            },
            EntryEdit::SetExpiry {
                expires_at: Some(NOW - 10),
            },
        ],
    );
    let b = entry(
        &work,
        vec![
            set("Title", "B"),
            set("KPEX_PASSKEY_PRIVATE_KEY_PEM", SECRET),
            EntryEdit::SetTags {
                tags: Some("finance".into()),
            },
            EntryEdit::SetExpiry {
                expires_at: Some(NOW + 3 * 86_400),
            },
        ],
    );
    let c = entry(
        &deep,
        vec![
            set("Title", "C"),
            set("TimeOtp-Secret-Base32", "JBSWY3DPEHPK3PXP"),
            EntryEdit::SetExpiry {
                expires_at: Some(NOW + 30 * 86_400),
            },
        ],
    );
    let d = entry(
        &root,
        vec![
            set("Title", "D"),
            EntryEdit::SetTags {
                tags: Some("old".into()),
            },
        ],
    );
    v.apply(Command::DeleteEntry { entry_id: d.clone() }, NOW)
        .unwrap();
    let bin = v.info().unwrap().recycle_bin_id.unwrap();
    Library {
        v,
        root,
        work,
        deep,
        bin,
        a,
        b,
        c,
        d,
    }
}

fn ids(v: &Vault, o: SearchOptions) -> Vec<String> {
    v.entries(String::new(), o)
        .unwrap()
        .into_iter()
        .map(|e| e.id)
        .collect()
}

#[test]
fn groups_smart_lists_and_tags() {
    let l = library();
    let v = &l.v;
    let in_group = |g: &str, sub: bool| SearchOptions {
        group_id: Some(g.to_owned()),
        include_subgroups: sub,
        ..SearchOptions::default()
    };
    assert_eq!(ids(v, in_group(&l.root, false)), vec![l.a.clone()]);
    assert_eq!(ids(v, in_group(&l.work, false)), vec![l.b.clone()]);
    assert_eq!(ids(v, in_group(&l.work, true)), vec![l.b.clone(), l.c.clone()]);
    assert_eq!(ids(v, in_group(&l.deep, true)), vec![l.c.clone()]);
    // All entries, outside the bin.
    assert_eq!(
        ids(v, in_group(&l.root, true)),
        vec![l.a.clone(), l.b.clone(), l.c.clone()]
    );
    // The recycle bin's contents.
    assert_eq!(ids(v, in_group(&l.bin, true)), vec![l.d.clone()]);
    let deleted = v.entries(String::new(), in_group(&l.bin, true)).unwrap();
    assert!(deleted[0].in_recycle_bin);
    assert_eq!(
        v.entries(String::new(), in_group(&"0".repeat(32), false))
            .unwrap_err(),
        VaultError::NotFound
    );
    assert_eq!(
        v.entries(String::new(), in_group("not an id", false))
            .unwrap_err(),
        VaultError::InvalidArgument
    );

    let otp = SearchOptions {
        has_otp: true,
        ..SearchOptions::default()
    };
    assert_eq!(ids(v, otp), vec![l.a.clone(), l.c.clone()]);
    let passkeys = SearchOptions {
        has_passkey: true,
        ..SearchOptions::default()
    };
    assert_eq!(ids(v, passkeys), vec![l.b.clone()]);
    let expiring = SearchOptions {
        expires_before_unix: Some(NOW + 7 * 86_400),
        ..SearchOptions::default()
    };
    assert_eq!(ids(v, expiring), vec![l.a.clone(), l.b.clone()]);
    let tagged = SearchOptions {
        tag: Some("FINANCE".into()),
        ..SearchOptions::default()
    };
    assert_eq!(ids(v, tagged), vec![l.a.clone(), l.b.clone()]);

    let summary = v.entries(String::new(), SearchOptions::default()).unwrap();
    assert_eq!(
        summary
            .iter()
            .map(|e| (e.has_otp, e.has_passkey))
            .collect::<Vec<_>>(),
        vec![(true, false), (false, true), (true, false)]
    );
    let detail = v.entry(l.b.clone()).unwrap();
    assert!(detail.has_passkey && !detail.has_otp);

    let tags: Vec<(String, u32)> = v
        .tags(false)
        .unwrap()
        .into_iter()
        .map(|t| (t.name, t.entry_count))
        .collect();
    assert_eq!(tags, vec![("Finance".to_owned(), 2), (TITLE.to_owned(), 1)]);
    assert_eq!(v.tags(true).unwrap().len(), 3);

    let groups = v.groups().unwrap();
    let count = |id: &str| {
        let g = groups.iter().find(|g| g.id == id).unwrap();
        (g.entry_count, g.total_entry_count)
    };
    assert_eq!(count(&l.root), (1, 4));
    assert_eq!(count(&l.work), (1, 2));
    assert_eq!(count(&l.bin), (1, 1));
    assert!(
        groups
            .iter()
            .any(|g| g.id == l.bin && g.is_recycle_bin && g.in_recycle_bin)
    );
}

#[test]
fn new_records_carry_no_secret() {
    let l = library();
    let v = &l.v;
    let everything = SearchOptions {
        include_protected: true,
        include_recycle_bin: true,
        has_otp: true,
        ..SearchOptions::default()
    };
    let check = |what: &str, debug: String, wire: Vec<u8>| {
        assert!(!debug.contains(SECRET) && !debug.contains(TITLE), "{what}: Debug");
        assert!(
            !wire.windows(SECRET.len()).any(|w| w == SECRET.as_bytes()),
            "{what}: record"
        );
    };
    use uniffi::Lower;
    let lower = |e: Vec<kpz_ffi::EntrySummary>| {
        <Vec<kpz_ffi::EntrySummary> as Lower<kpz_ffi::UniFfiTag>>::lower(e).destroy_into_vec()
    };
    let entries = v.entries(String::new(), everything).unwrap();
    check("entries", format!("{entries:?}"), lower(entries.clone()));
    let tags = v.tags(true).unwrap();
    check(
        "tags",
        format!("{tags:?}"),
        <Vec<kpz_ffi::TagInfo> as Lower<kpz_ffi::UniFfiTag>>::lower(tags.clone()).destroy_into_vec(),
    );
    let groups = v.groups().unwrap();
    check(
        "groups",
        format!("{groups:?}"),
        <Vec<kpz_ffi::GroupInfo> as Lower<kpz_ffi::UniFfiTag>>::lower(groups).destroy_into_vec(),
    );
    for id in [&l.a, &l.b, &l.c] {
        let d = v.entry(id.clone()).unwrap();
        check(
            "detail",
            format!("{d:?}"),
            <kpz_ffi::EntryDetail as Lower<kpz_ffi::UniFfiTag>>::lower(d).destroy_into_vec(),
        );
    }
}
