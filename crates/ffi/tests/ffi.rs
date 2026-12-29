//! The FFI surface through its Rust API: open, list, reveal, edit, save, merge, lock, and
//! the rule that no snapshot, result or `Debug` output carries a secret.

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

use kpz_ffi::{
    CancelToken, CipherKind, Command, CompressionKind, Credentials, DeletionKind, EntryEdit, KdfSettings,
    MatchOptions, NewVaultSettings, SaveOptions, SearchOptions, SecretBytes, SecretString, Vault, VaultError,
};

/// A fixed time: 2023-11-14T22:13:20Z.
const NOW: i64 = 1_700_000_000;

fn fixture(name: &str) -> Vec<u8> {
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../tests/fixtures")
        .join(name);
    std::fs::read(&path).unwrap_or_else(|_| panic!("fixture {name} missing"))
}

fn text(s: &str) -> SecretString {
    SecretString::new(s.to_owned())
}

fn bytes(b: &[u8]) -> SecretBytes {
    SecretBytes::new(b.to_vec())
}

fn password(p: &str) -> Credentials {
    Credentials {
        password: Some(bytes(p.as_bytes())),
        key_file: None,
    }
}

/// KDBX 4.0, AES-KDF with 10 rounds, password `demopass`: one entry `test entry` / `jdoe`
/// with password `hunter2` (the fastest fixture in the corpus).
const FAST: &str = "k40_aeskdf10_aes_pw.kdbx";
const FAST_PASSWORD: &str = "demopass";
const FAST_ENTRY_PASSWORD: &[u8] = b"hunter2";

fn open_fast() -> Arc<Vault> {
    Vault::open(fixture(FAST), password(FAST_PASSWORD), None).unwrap()
}

fn all() -> SearchOptions {
    SearchOptions::default()
}

#[test]
fn opens_lists_and_reveals() {
    let v = open_fast();
    let info = v.info().unwrap();
    assert_eq!((info.version_major, info.version_minor), (4, 0));
    assert_eq!(info.cipher, CipherKind::Aes256);
    assert_eq!(info.kdf, KdfSettings::AesKdf { rounds: 10 });
    assert_eq!(info.compression, CompressionKind::Gzip);
    assert_eq!(info.entry_count, 1);
    assert!(!info.needs_upgrade && !v.needs_upgrade().unwrap());

    let groups = v.groups().unwrap();
    assert_eq!(groups.len(), 1);
    assert_eq!(groups[0].id, info.root_group_id);
    assert_eq!(groups[0].parent_id, None);

    let entries = v.entries(String::new(), all()).unwrap();
    assert_eq!(entries.len(), 1);
    let e = &entries[0];
    assert_eq!(e.title.as_deref(), Some("test entry"));
    assert_eq!(e.user_name.as_deref(), Some("jdoe"));
    assert!(e.has_password);
    assert_eq!(e.group_id, info.root_group_id);
    assert_eq!(e.id.len(), 32);

    let d = v.entry(e.id.clone()).unwrap();
    let pw = d.fields.iter().find(|f| f.name == "Password").unwrap();
    assert!(pw.sensitive && pw.has_value);
    assert_eq!(pw.value, None);
    assert!(d.created.is_some() && d.modified.is_some());

    assert_eq!(
        v.reveal(e.id.clone(), "Password".into()).unwrap(),
        FAST_ENTRY_PASSWORD
    );
    assert_eq!(v.reveal(e.id.clone(), "UserName".into()).unwrap(), b"jdoe");
    assert_eq!(
        v.resolve(e.id.clone(), "Password".into()).unwrap(),
        FAST_ENTRY_PASSWORD
    );
    assert!(v.should_protect(e.id.clone(), "Password".into()).unwrap());
    assert!(!v.should_protect(e.id.clone(), "Title".into()).unwrap());
    assert_eq!(v.totp(e.id.clone(), NOW).unwrap(), None);
    // Search and URL matching are filled in by other M3 work; here only that they answer.
    v.entries("test".into(), all()).unwrap();
    v.match_url("https://example.com".into(), MatchOptions::default())
        .unwrap();
}

#[test]
fn errors_tell_the_cases_apart() {
    let wrong = Vault::open(fixture(FAST), password("not the password"), None).unwrap_err();
    assert_eq!(wrong, VaultError::WrongKey);
    assert_eq!(
        Vault::open(fixture("bad_random_data.kdbx"), password("x"), None).unwrap_err(),
        VaultError::NotKdbx
    );
    assert_eq!(
        Vault::open(fixture("bad_version.kdbx"), password("x"), None).unwrap_err(),
        VaultError::Unsupported
    );
    let mut cut = fixture(FAST);
    cut.truncate(cut.len() / 2);
    assert_eq!(
        Vault::open(cut, password(FAST_PASSWORD), None).unwrap_err(),
        VaultError::Damaged
    );
    let empty_key_file = Credentials {
        password: None,
        key_file: Some(bytes(b"")),
    };
    assert_eq!(
        Vault::open(fixture(FAST), empty_key_file, None).unwrap_err(),
        VaultError::InvalidKeyFile
    );

    let v = open_fast();
    assert_eq!(
        v.entry("not hex".into()).unwrap_err(),
        VaultError::InvalidArgument
    );
    assert_eq!(v.entry("00".repeat(16)).unwrap_err(), VaultError::NotFound);
    let id = v.entries(String::new(), all()).unwrap()[0].id.clone();
    assert_eq!(
        v.reveal(id.clone(), "No such field".into()).unwrap_err(),
        VaultError::NotFound
    );
    assert_eq!(
        v.attachment(id.clone(), "none.txt".into()).unwrap_err(),
        VaultError::NotFound
    );
    assert_eq!(v.totp(id, i64::MAX).unwrap_err(), VaultError::InvalidArgument);
    let root = v.info().unwrap().root_group_id;
    assert_eq!(
        v.apply(Command::DeleteGroup { group_id: root }, NOW).unwrap_err(),
        VaultError::InvalidArgument
    );
    assert_eq!(v.revision().unwrap(), 0, "a refused command keeps the revision");
    // Error text is static.
    assert_eq!(wrong.to_string(), "the credentials do not open this database");
}

#[test]
fn lock_drops_everything() {
    let v = open_fast();
    assert!(!v.is_locked());
    v.lock();
    assert!(v.is_locked());
    assert_eq!(v.info().unwrap_err(), VaultError::Locked);
    assert_eq!(v.entries(String::new(), all()).unwrap_err(), VaultError::Locked);
    assert_eq!(v.revision().unwrap_err(), VaultError::Locked);
    assert_eq!(
        v.save(SaveOptions::default(), None).unwrap_err(),
        VaultError::Locked
    );
    assert_eq!(
        v.apply(Command::EmptyRecycleBin, NOW).unwrap_err(),
        VaultError::Locked
    );
    v.lock();
    assert!(v.is_locked());
}

#[test]
fn edit_save_verify_reopen() {
    let v = open_fast();
    let root = v.info().unwrap().root_group_id;
    let r = v
        .apply(
            Command::AddEntry {
                group_id: root.clone(),
            },
            NOW,
        )
        .unwrap();
    assert_eq!(r.revision, 1);
    let id = r.created_id.unwrap();
    let r = v
        .apply(
            Command::EditEntry {
                entry_id: id.clone(),
                changes: vec![
                    EntryEdit::SetField {
                        name: "Title".into(),
                        value: text("Added through the FFI"),
                        protect: None,
                    },
                    EntryEdit::SetField {
                        name: "Password".into(),
                        value: text("s3cret-value"),
                        protect: None,
                    },
                    EntryEdit::SetAttachment {
                        name: "note.txt".into(),
                        data: bytes(b"attached"),
                        protected: false,
                    },
                    EntryEdit::SetExpiry {
                        expires_at: Some(NOW + 86_400),
                    },
                ],
            },
            NOW,
        )
        .unwrap();
    assert_eq!(r.revision, 2);
    let d = v.entry(id.clone()).unwrap();
    assert_eq!(d.title.as_deref(), Some("Added through the FFI"));
    assert_eq!(d.expires_at, Some(NOW + 86_400));
    assert_eq!(d.created, Some(NOW));
    let pw = d.fields.iter().find(|f| f.name == "Password").unwrap();
    assert!(pw.protected, "a password set through the FFI is stored protected");
    assert_eq!(d.attachments.len(), 1);
    assert_eq!(d.attachments[0].size, Some(8));
    assert_eq!(v.attachment(id.clone(), "note.txt".into()).unwrap(), b"attached");

    let g = v
        .apply(
            Command::AddGroup {
                parent_id: root.clone(),
                name: "Sub".into(),
            },
            NOW,
        )
        .unwrap()
        .created_id
        .unwrap();
    v.apply(
        Command::MoveEntry {
            entry_id: id.clone(),
            to_group_id: g.clone(),
        },
        NOW,
    )
    .unwrap();
    assert_eq!(v.entry(id.clone()).unwrap().group_id, g);

    let bytes = v.save(SaveOptions::default(), None).unwrap();
    v.verify_saved(bytes.clone(), None).unwrap();
    assert_eq!(
        v.verify_saved(fixture(FAST), None).unwrap_err(),
        VaultError::SaveFailed,
        "other bytes are not this vault"
    );

    let again = Vault::open(bytes, password(FAST_PASSWORD), None).unwrap();
    assert_eq!(again.revision().unwrap(), 0);
    assert_eq!(again.entries(String::new(), all()).unwrap().len(), 2);
    assert_eq!(
        again.reveal(id.clone(), "Password".into()).unwrap(),
        b"s3cret-value"
    );
    assert_eq!(again.entry(id.clone()).unwrap().group_id, g);

    // Delete: into the recycle bin, which is created on first use.
    let r = again
        .apply(Command::DeleteEntry { entry_id: id.clone() }, NOW)
        .unwrap();
    assert_eq!(r.deletion, Some(DeletionKind::MovedToRecycleBin));
    assert!(again.entry(id.clone()).unwrap().in_recycle_bin);
    assert_eq!(again.entries(String::new(), all()).unwrap().len(), 1);
    let with_bin = SearchOptions {
        include_recycle_bin: true,
        ..SearchOptions::default()
    };
    assert_eq!(again.entries(String::new(), with_bin).unwrap().len(), 2);
    again.apply(Command::EmptyRecycleBin, NOW).unwrap();
    assert_eq!(again.entry(id).unwrap_err(), VaultError::NotFound);
}

#[test]
fn change_credentials_and_settings() {
    let v = open_fast();
    assert_eq!(
        v.apply(
            Command::ChangeCredentials {
                credentials: Credentials::default()
            },
            NOW
        )
        .unwrap_err(),
        VaultError::NoCredentials
    );
    // A database changes with every save, so it cannot be a key file.
    let database = Credentials {
        password: None,
        key_file: Some(SecretBytes::new(v.save(SaveOptions::default(), None).unwrap())),
    };
    assert_eq!(
        v.apply(
            Command::ChangeCredentials {
                credentials: database
            },
            NOW
        )
        .unwrap_err(),
        VaultError::InvalidKeyFile
    );
    v.apply(
        Command::ChangeCredentials {
            credentials: password("new password"),
        },
        NOW,
    )
    .unwrap();
    v.apply(
        Command::SetCipher {
            cipher: CipherKind::ChaCha20,
        },
        NOW,
    )
    .unwrap();
    v.apply(
        Command::SetCompression {
            compression: CompressionKind::Uncompressed,
        },
        NOW,
    )
    .unwrap();
    v.apply(
        Command::SetKdf {
            kdf: KdfSettings::AesKdf { rounds: 20 },
        },
        NOW,
    )
    .unwrap();
    assert_eq!(
        v.apply(
            Command::SetKdf {
                kdf: KdfSettings::AesKdf { rounds: 0 }
            },
            NOW
        )
        .unwrap_err(),
        VaultError::InvalidArgument
    );
    let bytes = v.save(SaveOptions::default(), None).unwrap();
    v.verify_saved(bytes.clone(), None).unwrap();
    assert_eq!(
        Vault::open(bytes.clone(), password(FAST_PASSWORD), None).unwrap_err(),
        VaultError::WrongKey
    );
    let again = Vault::open(bytes, password("new password"), None).unwrap();
    let info = again.info().unwrap();
    assert_eq!((info.version_major, info.version_minor), (4, 1));
    assert_eq!(info.cipher, CipherKind::ChaCha20);
    assert_eq!(info.compression, CompressionKind::Uncompressed);
    assert_eq!(info.kdf, KdfSettings::AesKdf { rounds: 20 });
}

#[test]
fn kdbx3_needs_upgrade_to_save() {
    let v = Vault::open(
        fixture("k3_aeskdf6000_salsa20_pw.kdbx"),
        password("demopass"),
        None,
    )
    .unwrap();
    assert!(v.info().unwrap().needs_upgrade && v.needs_upgrade().unwrap());
    assert_eq!(
        v.save(SaveOptions::default(), None).unwrap_err(),
        VaultError::UpgradeRequired
    );
    let bytes = v
        .save(
            SaveOptions {
                allow_upgrade: true,
                renew_kdf_seed: true,
            },
            None,
        )
        .unwrap();
    v.verify_saved(bytes, None).unwrap();
}

#[test]
fn merge_brings_in_changes() {
    let mine = open_fast();
    let theirs = open_fast();
    let root = theirs.info().unwrap().root_group_id;
    let id = theirs
        .apply(Command::AddEntry { group_id: root }, NOW)
        .unwrap()
        .created_id
        .unwrap();
    let their_bytes = theirs.save(SaveOptions::default(), None).unwrap();

    let report = mine.merge(their_bytes.clone(), None, NOW, None).unwrap();
    assert_eq!(report.entries_added, 1);
    assert!(report.changed);
    assert_eq!(report.revision, 1);
    assert_eq!(mine.revision().unwrap(), 1);
    mine.entry(id).unwrap();

    let again = mine.merge(their_bytes.clone(), None, NOW, None).unwrap();
    assert!(!again.changed);
    assert_eq!(mine.revision().unwrap(), 1);

    assert_eq!(
        mine.merge(their_bytes, Some(password("wrong")), NOW, None)
            .unwrap_err(),
        VaultError::WrongKey
    );
}

/// A key change waits for its save when another device writes the file with the old key.
#[test]
fn a_waiting_key_change_merges_a_file_with_the_old_key() {
    let mine = open_fast();
    let theirs = open_fast();
    let root = theirs.info().unwrap().root_group_id;
    theirs.apply(Command::AddEntry { group_id: root }, NOW).unwrap();
    let their_bytes = theirs.save(SaveOptions::default(), None).unwrap();
    let change = |p: &str| {
        let credentials = password(p);
        mine.apply(Command::ChangeCredentials { credentials }, NOW)
            .unwrap();
    };
    change("first new");
    change("second new");
    let report = mine.reconcile_file(their_bytes.clone(), NOW).unwrap();
    assert_eq!(report.entries_added, 1);

    // Good bytes are not a replaced file: another version may come first, more than once,
    // and the key may change again.
    let saved = mine.save(SaveOptions::default(), None).unwrap();
    mine.verify_saved(saved, None).unwrap();
    mine.reconcile_file(their_bytes.clone(), NOW).unwrap();
    change("third new");
    mine.reconcile_file(their_bytes.clone(), NOW).unwrap();

    // Once the new key is in the file, the old one is forgotten.
    let saved = mine.save(SaveOptions::default(), None).unwrap();
    mine.verify_saved(saved.clone(), None).unwrap();
    mine.file_written().unwrap();
    assert_eq!(
        mine.reconcile_file(their_bytes, NOW).unwrap_err(),
        VaultError::WrongKey
    );
    assert!(!mine.reconcile_file(saved.clone(), NOW).unwrap().changed);
    Vault::open(saved, password("third new"), None).unwrap();
}

#[test]
fn create_needs_credentials_and_valid_time() {
    let settings = || NewVaultSettings {
        name: "New".into(),
        cipher: None,
        kdf: Some(KdfSettings::AesKdf { rounds: 10 }),
        compression: None,
    };
    assert_eq!(
        Vault::create(settings(), Credentials::default(), NOW).unwrap_err(),
        VaultError::NoCredentials
    );
    for bad in [i64::MAX, i64::MIN] {
        assert_eq!(
            Vault::create(settings(), password("p"), bad).unwrap_err(),
            VaultError::InvalidArgument
        );
    }
    let v = Vault::create(settings(), password("p"), NOW).unwrap();
    let info = v.info().unwrap();
    assert_eq!(info.name.as_deref(), Some("New"));
    assert_eq!(info.cipher, CipherKind::ChaCha20);
    assert_eq!(info.compression, CompressionKind::Gzip);
    assert_eq!(v.groups().unwrap().len(), 1);
    let bytes = v.save(SaveOptions::default(), None).unwrap();
    Vault::open(bytes, password("p"), None).unwrap();
}

#[test]
fn argon2_settings_round_trip() {
    let v = Vault::create(
        NewVaultSettings {
            name: "A".into(),
            cipher: Some(CipherKind::Twofish),
            kdf: Some(KdfSettings::Argon2d {
                memory: 1 << 20,
                iterations: 1,
                parallelism: 1,
            }),
            compression: Some(CompressionKind::Uncompressed),
        },
        password("p"),
        NOW,
    )
    .unwrap();
    let bytes = v.save(SaveOptions::default(), None).unwrap();
    let info = Vault::open(bytes, password("p"), None).unwrap().info().unwrap();
    assert_eq!(
        info.kdf,
        KdfSettings::Argon2d {
            memory: 1 << 20,
            iterations: 1,
            parallelism: 1
        }
    );
    assert_eq!(info.cipher, CipherKind::Twofish);
}

#[test]
fn harden_process_applies_platform_crash_policy() {
    assert!(kpz_ffi::harden_process());
    // A limit of 0 would not stop a dump that goes to a program.
    #[cfg(target_os = "linux")]
    {
        let limits = std::fs::read_to_string("/proc/self/limits").unwrap();
        let core = limits
            .lines()
            .find(|l| l.starts_with("Max core file size"))
            .unwrap();
        assert_eq!(
            core.split_whitespace().skip(4).take(2).collect::<Vec<_>>(),
            ["1", "1"]
        );
    }
}

// ------------------------------------------------------------------ no secrets anywhere

const SECRET: &str = "SENTINEL-SECRET-7f3a";
/// A one-time-code seed (valid base32) that must not cross the FFI either.
const OTP_SEED: &str = "SENTINELOTPSEEDZ";
const TITLE: &str = "SENTINEL-TITLE-91c2";

/// The bytes UniFFI sends across for `value`: every string and byte field it holds.
fn wire<T: uniffi::Lower<kpz_ffi::UniFfiTag, FfiType = uniffi::RustBuffer>>(value: T) -> Vec<u8> {
    T::lower(value).destroy_into_vec()
}

fn contains(haystack: &[u8], needle: &str) -> bool {
    haystack.windows(needle.len()).any(|w| w == needle.as_bytes())
}

#[track_caller]
fn assert_clean<T>(what: &str, value: &T)
where
    T: Clone + std::fmt::Debug + uniffi::Lower<kpz_ffi::UniFfiTag, FfiType = uniffi::RustBuffer>,
{
    let debug = format!("{value:?}");
    assert!(!debug.contains(SECRET), "{what}: secret in Debug");
    assert!(!debug.contains(TITLE), "{what}: title in Debug");
    assert!(
        !contains(&wire(value.clone()), SECRET),
        "{what}: secret in the record"
    );
}

#[test]
fn no_secret_in_any_record() {
    let master = format!("{SECRET}-master");
    let v = Vault::create(
        NewVaultSettings {
            name: TITLE.into(),
            cipher: None,
            kdf: Some(KdfSettings::AesKdf { rounds: 10 }),
            compression: None,
        },
        password(&master),
        NOW,
    )
    .unwrap();
    let root = v.info().unwrap().root_group_id;
    let group = v
        .apply(
            Command::AddGroup {
                parent_id: root,
                name: TITLE.into(),
            },
            NOW,
        )
        .unwrap();
    let group_id = group.created_id.clone().unwrap();
    let added = v.apply(Command::AddEntry { group_id }, NOW).unwrap();
    let id = added.created_id.clone().unwrap();
    let edit = v
        .apply(
            Command::EditEntry {
                entry_id: id.clone(),
                changes: vec![
                    EntryEdit::SetField {
                        name: "Title".into(),
                        value: text(TITLE),
                        protect: None,
                    },
                    EntryEdit::SetField {
                        name: "Password".into(),
                        value: text(SECRET),
                        protect: None,
                    },
                    // Named like a secret: protected without being asked.
                    EntryEdit::SetField {
                        name: "otp".into(),
                        value: format!("otpauth://totp/x?secret={OTP_SEED}&label={SECRET}").into(),
                        protect: None,
                    },
                    EntryEdit::SetField {
                        name: "PIN".into(),
                        value: text(SECRET),
                        protect: Some(true),
                    },
                    EntryEdit::SetAttachment {
                        name: "key.txt".into(),
                        data: bytes(SECRET.as_bytes()),
                        protected: true,
                    },
                ],
            },
            NOW,
        )
        .unwrap();
    // A second edit, so history holds a copy with the secret too.
    v.apply(
        Command::EditEntry {
            entry_id: id.clone(),
            changes: vec![EntryEdit::SetField {
                name: "Password".into(),
                value: format!("{SECRET}-2").into(),
                protect: None,
            }],
        },
        NOW + 1,
    )
    .unwrap();

    let detail = v.entry(id.clone()).unwrap();
    for name in ["Password", "otp", "PIN"] {
        let f = detail.fields.iter().find(|f| f.name == name).unwrap();
        assert!(f.sensitive && f.has_value && f.value.is_none(), "{name}");
    }
    assert_eq!(detail.history_count, 1);

    let bytes = v.save(SaveOptions::default(), None).unwrap();
    let other = Vault::open(bytes.clone(), password(&master), None).unwrap();
    let report = v.merge(bytes, None, NOW + 2, None).unwrap();

    assert_clean("VaultInfo", &v.info().unwrap());
    assert_clean("groups", &v.groups().unwrap());
    assert_clean("entries", &v.entries(String::new(), all()).unwrap());
    let everything = SearchOptions {
        include_protected: true,
        include_recycle_bin: true,
        ..all()
    };
    assert_clean("search", &v.entries(SECRET.into(), everything).unwrap());
    assert_clean("EntryDetail", &detail);
    assert_clean("EntryDetail (reopened)", &other.entry(id.clone()).unwrap());
    assert_clean("ApplyResult (group)", &group);
    assert_clean("ApplyResult (entry)", &added);
    assert_clean("ApplyResult (edit)", &edit);
    assert_clean("MergeReport", &report);
    assert_clean(
        "UrlMatch",
        &v.match_url("https://example.com".into(), MatchOptions::default())
            .unwrap(),
    );
    let code = v.totp(id.clone(), NOW).unwrap();
    assert!(code.is_some(), "the entry has a one-time code");
    assert_clean("totp", &code);
    assert!(!format!("{code:?}").contains(OTP_SEED));
    assert!(!contains(&wire(code.clone()), OTP_SEED));

    // The secrets are there, through the explicit calls only.
    assert_eq!(v.reveal(id.clone(), "PIN".into()).unwrap(), SECRET.as_bytes());
    assert_eq!(
        v.attachment(id.clone(), "key.txt".into()).unwrap(),
        SECRET.as_bytes()
    );

    // Inputs and the vault itself do not print secrets either.
    let creds = password(SECRET);
    assert!(!format!("{creds:?}").contains(SECRET));
    let cmd = Command::EditEntry {
        entry_id: id,
        changes: vec![EntryEdit::SetField {
            name: TITLE.into(),
            value: text(SECRET),
            protect: None,
        }],
    };
    let text = format!("{cmd:?}");
    assert!(!text.contains(SECRET) && !text.contains(TITLE));
    let text = format!("{v:?}");
    assert!(!text.contains(SECRET) && !text.contains(TITLE));
    for e in [VaultError::WrongKey, VaultError::Damaged, VaultError::SaveFailed] {
        assert!(!e.to_string().contains(SECRET));
    }
}

/// A KDBX 3.1 fixture whose AES-KDF rounds are raised to `rounds`. KDBX 3.1 checks nothing
/// before the KDF, so an open runs all the rounds before it fails with `WrongKey`.
fn kdbx3_with_rounds(rounds: u64) -> Vec<u8> {
    let mut bytes = fixture("k3_aeskdf6000_salsa20_pw.kdbx");
    let mut at = 12;
    loop {
        let id = bytes[at];
        let len = u16::from_le_bytes([bytes[at + 1], bytes[at + 2]]) as usize;
        assert_ne!(id, 0, "no transform rounds record");
        if id == 6 {
            assert_eq!(len, 8);
            bytes[at + 3..at + 11].copy_from_slice(&rounds.to_le_bytes());
            return bytes;
        }
        at += 3 + len;
    }
}

/// Cancel `token` after 200 ms from another thread; returns when it was cancelled.
fn cancel_later(token: &Arc<CancelToken>) -> std::thread::JoinHandle<std::time::Instant> {
    let token = Arc::clone(token);
    std::thread::spawn(move || {
        std::thread::sleep(std::time::Duration::from_millis(200));
        token.cancel();
        std::time::Instant::now()
    })
}

#[test]
fn cancelled_token_stops_open_save_verify_and_merge() {
    let token = Arc::new(CancelToken::new());
    assert!(!token.is_cancelled());
    // A token that is never cancelled changes nothing.
    let v = Vault::open(fixture(FAST), password(FAST_PASSWORD), Some(Arc::clone(&token))).unwrap();
    let bytes = v.save(SaveOptions::default(), Some(Arc::clone(&token))).unwrap();
    v.verify_saved(bytes.clone(), Some(Arc::clone(&token))).unwrap();
    v.merge(bytes.clone(), None, NOW, Some(Arc::clone(&token)))
        .unwrap();

    token.cancel();
    assert!(token.is_cancelled());
    let t = || Some(Arc::clone(&token));
    assert_eq!(
        Vault::open(fixture(FAST), password(FAST_PASSWORD), t()).unwrap_err(),
        VaultError::Cancelled
    );
    assert_eq!(
        v.save(SaveOptions::default(), t()).unwrap_err(),
        VaultError::Cancelled
    );
    assert_eq!(
        v.verify_saved(bytes.clone(), t()).unwrap_err(),
        VaultError::Cancelled
    );
    let revision = v.revision().unwrap();
    assert_eq!(v.merge(bytes, None, NOW, t()).unwrap_err(), VaultError::Cancelled);
    assert_eq!(v.revision().unwrap(), revision);
    assert_eq!(VaultError::Cancelled.to_string(), "cancelled");
}

#[test]
fn cancel_from_another_thread_stops_a_heavy_open() {
    let heavy = kdbx3_with_rounds(50_000_000);
    let token = Arc::new(CancelToken::new());
    let canceller = cancel_later(&token);
    let result = Vault::open(heavy, password("demopass"), Some(Arc::clone(&token)));
    let returned = std::time::Instant::now();
    let cancelled_at = canceller.join().unwrap();
    assert_eq!(result.unwrap_err(), VaultError::Cancelled);
    assert!(returned.duration_since(cancelled_at) < std::time::Duration::from_secs(1));
}

#[test]
fn cancel_from_another_thread_stops_a_heavy_save() {
    for kdf in [
        KdfSettings::AesKdf { rounds: 50_000_000 },
        KdfSettings::Argon2id {
            memory: 1 << 30,
            iterations: 64,
            parallelism: 2,
        },
    ] {
        let settings = NewVaultSettings {
            name: "Heavy".into(),
            cipher: None,
            kdf: Some(kdf),
            compression: None,
        };
        let v = Vault::create(settings, password("p"), NOW).unwrap();
        let token = Arc::new(CancelToken::new());
        let canceller = cancel_later(&token);
        let result = v.save(SaveOptions::default(), Some(Arc::clone(&token)));
        let returned = std::time::Instant::now();
        let cancelled_at = canceller.join().unwrap();
        assert_eq!(result.unwrap_err(), VaultError::Cancelled);
        assert!(returned.duration_since(cancelled_at) < std::time::Duration::from_secs(1));
        // The vault is untouched and still usable.
        assert!(!v.is_locked());
    }
}

// ------------------------------------------------------------------ secrets on the way in

/// Secrets arrive in wiping containers (`SecretBytes`, `SecretString`) straight from the
/// wire, so a call that fails early drops them wiped. Wiping cannot be observed here; these
/// check that each early-error path still gives the right error and changes nothing.
#[test]
fn early_errors_with_secrets_in_hand() {
    let settings = NewVaultSettings {
        name: "New".into(),
        cipher: None,
        kdf: Some(KdfSettings::AesKdf { rounds: 10 }),
        compression: None,
    };
    // create: the time is checked before the credentials are used.
    assert_eq!(
        Vault::create(settings, password(SECRET), i64::MAX).unwrap_err(),
        VaultError::InvalidArgument
    );

    let v = open_fast();
    let bytes_now = v.save(SaveOptions::default(), None).unwrap();
    // merge: the time is checked before the other credentials are used.
    assert_eq!(
        v.merge(bytes_now, Some(password(SECRET)), i64::MAX, None)
            .unwrap_err(),
        VaultError::InvalidArgument
    );
    let id = v.entries(String::new(), all()).unwrap()[0].id.clone();
    let edit = |entry_id: String, last: Option<EntryEdit>| Command::EditEntry {
        entry_id,
        changes: [
            EntryEdit::SetField {
                name: "Password".into(),
                value: text(SECRET),
                protect: None,
            },
            EntryEdit::SetAttachment {
                name: "s.bin".into(),
                data: bytes(SECRET.as_bytes()),
                protected: true,
            },
        ]
        .into_iter()
        .chain(last)
        .collect(),
    };
    // apply: invalid time, unknown id, a later change that does not convert, an edit the
    // vault refuses.
    assert_eq!(
        v.apply(edit(id.clone(), None), i64::MAX).unwrap_err(),
        VaultError::InvalidArgument
    );
    assert_eq!(
        v.apply(edit("not hex".into(), None), NOW).unwrap_err(),
        VaultError::InvalidArgument
    );
    let bad_expiry = EntryEdit::SetExpiry {
        expires_at: Some(i64::MAX),
    };
    assert_eq!(
        v.apply(edit(id.clone(), Some(bad_expiry)), NOW).unwrap_err(),
        VaultError::InvalidArgument
    );
    let refused = EntryEdit::RemoveField { name: "Title".into() };
    assert_eq!(
        v.apply(edit(id.clone(), Some(refused)), NOW).unwrap_err(),
        VaultError::InvalidArgument
    );
    assert_eq!(
        v.apply(
            Command::ChangeCredentials {
                credentials: password(SECRET)
            },
            i64::MAX
        )
        .unwrap_err(),
        VaultError::InvalidArgument
    );
    assert_eq!(v.revision().unwrap(), 0, "nothing changed");
    assert_eq!(
        v.reveal(id.clone(), "Password".into()).unwrap(),
        FAST_ENTRY_PASSWORD
    );
    // apply on a locked vault.
    v.lock();
    assert_eq!(v.apply(edit(id, None), NOW).unwrap_err(), VaultError::Locked);
}

/// The custom types lift from and lower to the same wire form as plain `Data`/`String`.
#[test]
fn secret_types_cross_the_wire_as_bytes_and_strings() {
    use uniffi::{Lift, Lower};
    let c = Credentials {
        password: Some(bytes(b"pw")),
        key_file: Some(bytes(&[0, 1, 2])),
    };
    let buf = <Credentials as Lower<kpz_ffi::UniFfiTag>>::lower(c);
    let back = <Credentials as Lift<kpz_ffi::UniFfiTag>>::try_lift(buf).unwrap();
    assert_eq!(back.password.unwrap().as_bytes(), b"pw");
    assert_eq!(back.key_file.unwrap().as_bytes(), [0, 1, 2]);
    // A record is its fields written in order.
    let mut plain = Vec::new();
    <Option<Vec<u8>> as Lower<kpz_ffi::UniFfiTag>>::write(Some(b"pw".to_vec()), &mut plain);
    <Option<Vec<u8>> as Lower<kpz_ffi::UniFfiTag>>::write(Some(vec![0, 1, 2]), &mut plain);
    let custom = wire(Credentials {
        password: Some(bytes(b"pw")),
        key_file: Some(bytes(&[0, 1, 2])),
    });
    assert_eq!(plain, custom);
}

#[test]
fn generator_and_strength_take_and_give_bytes() {
    use kpz_ffi::{CharsetProfile, PasswordProfile, StrengthRating, estimate_strength, generate_password};
    let profile = PasswordProfile::Charset {
        profile: CharsetProfile {
            length: 24,
            lower: true,
            upper: true,
            digits: true,
            symbols: false,
            include: String::new(),
            exclude: String::new(),
            exclude_lookalikes: false,
            each_class: true,
        },
    };
    let pw = generate_password(profile).unwrap();
    assert_eq!(pw.len(), 24);
    assert!(pw.as_bytes().iter().all(u8::is_ascii_alphanumeric));
    assert!(estimate_strength(pw).bits > 100.0);
    assert_eq!(
        estimate_strength(bytes(b"password")).rating,
        StrengthRating::VeryWeak
    );
    // Not UTF-8: estimated with replacement characters, no panic.
    let odd = estimate_strength(bytes(&[0xff, 0xfe, b'a']));
    assert!(odd.bits >= 0.0);
}

#[test]
fn urls_cross_without_password_and_reveal_keeps_it() {
    let v = open_fast();
    let root = v.info().unwrap().root_group_id;
    let id = v
        .apply(Command::AddEntry { group_id: root }, NOW)
        .unwrap()
        .created_id
        .unwrap();
    let url = format!("https://alice:{SECRET}@example.com/x"); // privacy-check: allow
    v.apply(
        Command::EditEntry {
            entry_id: id.clone(),
            changes: vec![
                EntryEdit::SetField {
                    name: "URL".into(),
                    value: text(&url),
                    protect: None,
                },
                EntryEdit::SetField {
                    name: "KP2A_URL_1".into(),
                    value: text(&format!("alice:{SECRET}@example.org")), // privacy-check: allow
                    protect: None,
                },
            ],
        },
        NOW,
    )
    .unwrap();
    let detail = v.entry(id.clone()).unwrap();
    assert_eq!(detail.url.as_deref(), Some("https://alice@example.com/x")); // privacy-check: allow
    let extra = detail.fields.iter().find(|f| f.name == "KP2A_URL_1").unwrap();
    assert_eq!(extra.value.as_deref(), Some("alice@example.org")); // privacy-check: allow
    assert_clean("detail", &detail);
    let list = v.entries(String::new(), all()).unwrap();
    let summary = list.iter().find(|s| s.id == id).unwrap();
    assert_eq!(summary.url.as_deref(), Some("https://alice@example.com/x")); // privacy-check: allow
    assert_clean("summary", summary);
    assert_eq!(v.reveal(id, "URL".into()).unwrap(), url.as_bytes());
}

#[test]
fn entries_returns_only_hits_in_order() {
    let v = open_fast();
    let root = v.info().unwrap().root_group_id;
    let mut ids = Vec::new();
    for title in ["Needle one", "Other", "Needle two"] {
        let id = v
            .apply(
                Command::AddEntry {
                    group_id: root.clone(),
                },
                NOW,
            )
            .unwrap()
            .created_id
            .unwrap();
        v.apply(
            Command::EditEntry {
                entry_id: id.clone(),
                changes: vec![EntryEdit::SetField {
                    name: "Title".into(),
                    value: text(title),
                    protect: None,
                }],
            },
            NOW,
        )
        .unwrap();
        ids.push(id);
    }
    let hits: Vec<String> = v
        .entries("needle".into(), all())
        .unwrap()
        .into_iter()
        .map(|s| s.id)
        .collect();
    assert_eq!(hits, vec![ids[0].clone(), ids[2].clone()]);
}
