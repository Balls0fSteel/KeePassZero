use super::*;
use crate::reader::tests::{FAST, fixture};
use kpz_ffi::{
    CancelToken, SecretBytes, SecretString,
    desktop::{pending_path, recover},
};
use std::os::unix::fs::PermissionsExt;
use zeroize::Zeroizing;

pub struct Scratch {
    dir: PathBuf,
    pub root: PathBuf,
    pub db: PathBuf,
}

impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.dir);
    }
}

impl Scratch {
    pub fn new() -> Result<Self> {
        let dir = pending_path(&std::env::temp_dir())?.with_extension("tests");
        fs::DirBuilder::new()
            .mode(0o700)
            .create(&dir)
            .map_err(|_| FAILED)?;
        let db = dir.join("copy.kdbx");
        let s = Self {
            root: dir.join("state"),
            dir,
            db,
        };
        fs::copy(fixture(FAST), &s.db).map_err(|_| FAILED)?;
        Ok(s)
    }

    pub(crate) fn write(&self, r: &Reader, change: Change) -> Result<Write> {
        Ok(Write {
            root: self.root.clone(),
            snapshot: r.vault.edit_snapshot().map_err(|_| FAILED)?,
            source: r.source.clone(),
            change,
            upgrade: false,
        })
    }

    fn edit(&self, r: &Reader, title: &str) -> Result<Write> {
        self.write(
            r,
            Change::Fields(Target::Entry(first(r)?), vec![set("Title", title)]),
        )
    }
}

fn first(r: &Reader) -> Result<String> {
    Ok(r.entries.first().ok_or(FAILED)?.id.clone())
}

/// How many pending copies wait in Recover.
pub(crate) fn count(root: &Path) -> usize {
    let folders = fs::read_dir(root).into_iter().flatten().flatten();
    folders
        .filter_map(|f| fs::read_dir(f.path()).ok())
        .flat_map(|d| d.flatten())
        .filter(|f| f.file_name().to_string_lossy().starts_with("pending-"))
        .count()
}

pub fn read(path: &Path) -> Result<Reader> {
    Reader::open(
        path,
        None,
        SecretBytes::new(b"demopass".to_vec()),
        Arc::new(CancelToken::new()),
    )
}

fn set(name: &str, value: &str) -> EntryEdit {
    EntryEdit::SetField {
        name: name.to_owned(),
        value: SecretString::new(value.to_owned()),
        protect: None,
    }
}

fn commit(w: Write) -> Result<Saved> {
    w.commit().map_err(|e| match e {
        Failure::Lock(m) | Failure::Retry(m) => m,
    })
}

fn bytes(path: &Path) -> Result<Vec<u8>> {
    fs::read(path).map_err(|_| FAILED)
}

#[test]
fn edit_reopen_history_backup_and_exclusive_recovery() -> Result<()> {
    let s = Scratch::new()?;
    let original = bytes(&s.db)?;
    let r = read(&s.db)?;
    let id = first(&r)?;
    let edit = Change::Fields(
        Target::Entry(id.clone()),
        vec![set("Password", "replacement"), set("Notes", "line one\nline two")],
    );
    let saved = commit(s.write(&r, edit)?)?;
    assert!(saved.reader.source.identity != r.source.identity);
    let readback = read(&s.db)?;
    assert!(
        !readback
            .vault
            .entry_history(id.clone())
            .map_err(|_| FAILED)?
            .is_empty()
    );
    let pw = |r: &Reader| {
        r.vault
            .reveal(id.clone(), "Password".into())
            .map(Zeroizing::new)
            .map_err(|_| FAILED)
    };
    assert!(*pw(&readback)? == b"replacement");
    assert!(*pw(&r)? == b"hunter2");
    let list = copies(&s.root)?;
    assert!(list.len() == 2);
    assert!(
        list.iter()
            .any(|c| c.checkpoint && bytes(&c.path).is_ok_and(|b| b == bytes(&s.db).unwrap_or_default()))
    );
    let backup = list.iter().find(|c| !c.checkpoint).ok_or(FAILED)?;
    assert!(!backup.pending && bytes(&backup.path)? == original);
    assert!(fs::metadata(&backup.path).map_err(|_| FAILED)?.mode() & 0o777 == 0o600);
    let opened = read(&backup.path)?;
    assert!(recover(&backup.path, &opened.source.identity, &s.db).is_err());
    let restored = s.dir.join("restored.kdbx");
    recover(&backup.path, &opened.source.identity, &restored)?;
    assert!(bytes(&restored)? == original);
    assert!(*pw(&read(&restored)?)? == b"hunter2");
    fs::write(&backup.path, b"invalid").map_err(|_| FAILED)?;
    let new = s.dir.join("stale");
    assert!(recover(&backup.path, &opened.source.identity, &new).is_err() && !new.exists());
    Ok(())
}

#[test]
fn group_entry_delete_and_rotation_keep_pending() -> Result<()> {
    let s = Scratch::new()?;
    let mut r = read(&s.db)?;
    s.edit(&r, "only in draft")?.draft()?;
    let parent = r.groups.first().ok_or(FAILED)?.id.clone();
    r = commit(s.write(&r, Change::Group(Target::NewGroup(parent), "New".into()))?)?.reader;
    let group = r
        .groups
        .iter()
        .find(|g| g.name == "New")
        .ok_or(FAILED)?
        .id
        .clone();
    r = commit(s.write(&r, Change::Group(Target::Group(group.clone()), "Renamed".into()))?)?.reader;
    let saved = commit(s.write(
        &r,
        Change::Fields(Target::New(group.clone()), vec![set("Title", "Added")]),
    )?)?;
    let id = saved.selected.ok_or(FAILED)?;
    assert!(
        saved
            .reader
            .entries
            .iter()
            .any(|e| e.id == id && e.group_id == group)
    );
    r = commit(s.write(&saved.reader, Change::Delete(id.clone()))?)?.reader;
    for n in 0..8 {
        r = commit(s.edit(&r, &format!("revision {n}"))?)?.reader;
    }
    let current = read(&s.db)?;
    assert!(current.entries.iter().all(|e| e.id != id));
    assert!(current.groups.iter().any(|g| g.name == "Renamed"));
    let list = copies(&s.root)?;
    assert!(list.iter().filter(|c| !c.pending && !c.checkpoint).count() == 10);
    let pending = list.iter().find(|c| c.pending).ok_or(FAILED)?;
    assert!(
        read(&pending.path)?
            .entries
            .iter()
            .any(|e| e.title.as_deref() == Some("only in draft"))
    );
    Ok(())
}

#[test]
fn compatible_concurrent_save_merges_and_backs_up_latest_disk() -> Result<()> {
    let s = Scratch::new()?;
    let r = read(&s.db)?;
    let local = s.edit(&r, "local edit")?;
    let group = r.groups.first().ok_or(FAILED)?.id.clone();
    commit(s.write(
        &r,
        Change::Fields(Target::New(group), vec![set("Title", "second writer")]),
    )?)?;
    let other = bytes(&s.db)?;
    let saved = commit(local)?;
    assert!(saved.message.contains("Merged"));
    let disk = read(&s.db)?;
    for title in ["local edit", "second writer"] {
        assert!(disk.entries.iter().any(|e| e.title.as_deref() == Some(title)));
    }
    assert!(
        copies(&s.root)?
            .iter()
            .any(|c| !c.pending && bytes(&c.path).is_ok_and(|b| b == other))
    );
    Ok(())
}

#[test]
fn failed_save_leaves_an_encrypted_draft_and_never_blindly_overwrites() -> Result<()> {
    for mode in [
        "corrupt", "missing", "readonly", "hardlink", "busy", "symlink", "newer",
    ] {
        let s = Scratch::new()?;
        let r = read(&s.db)?;
        let w = s.edit(&r, "pending edit")?;
        let mut lock = None;
        let other = s.dir.join("other");
        match mode {
            "corrupt" => fs::write(&s.db, b"unreadable"),
            "missing" => fs::remove_file(&s.db),
            "readonly" => fs::set_permissions(&s.db, fs::Permissions::from_mode(0o400)),
            "hardlink" => fs::hard_link(&s.db, &other),
            "symlink" => fs::rename(&s.db, &other).and_then(|_| std::os::unix::fs::symlink(&other, &s.db)),
            "busy" => {
                let f = File::open(w.prepare()?).map_err(|_| FAILED)?;
                f.lock().map_err(|_| FAILED)?;
                lock = Some(f);
                Ok(())
            }
            _ => {
                let remote = r.vault.edit_snapshot().map_err(|_| FAILED)?;
                Change::Fields(Target::Entry(first(&r)?), vec![set("Title", "newer edit")])
                    .apply(&remote, now()? + 600)?;
                fs::write(&s.db, encrypt(&remote, false)?)
            }
        }
        .map_err(|_| FAILED)?;
        let before = fs::read(&s.db).ok();
        // The message says why where the reason is one the user can act on.
        let reason = match mode {
            "readonly" => Some(READ_ONLY),
            "hardlink" => Some(LINKED),
            _ => None,
        };
        assert!(
            matches!(w.commit(), Err(Failure::Lock(m)) if reason.is_none_or(|r| r == m) && m.contains("Recover"))
        );
        drop(lock);
        assert!(fs::read(&s.db).ok() == before);
        let pending = copies(&s.root)?.into_iter().find(|c| c.pending).ok_or(FAILED)?;
        assert!(
            read(&pending.path)?
                .entries
                .iter()
                .any(|e| e.title.as_deref() == Some("pending edit"))
        );
    }
    Ok(())
}

#[test]
fn a_full_disk_and_a_read_only_mount_are_named() {
    let io = |kind| StoreError::Io {
        step: kpz_store::Step::WriteTemp,
        kind,
    };
    assert_eq!(store_failure(io(ErrorKind::StorageFull)), FULL);
    assert_eq!(store_failure(io(ErrorKind::ReadOnlyFilesystem)), READ_ONLY);
    assert_eq!(store_failure(io(ErrorKind::Interrupted)), KEPT);
    // Not the database: the folder for its backups.
    let backup = StoreError::Io {
        step: kpz_store::Step::Backup,
        kind: ErrorKind::PermissionDenied,
    };
    assert_eq!(store_failure(backup), KEPT);
}

#[test]
fn upgrade_requires_consent_and_can_save_again() -> Result<()> {
    let s = Scratch::new()?;
    fs::copy(fixture("k3_aeskdf100_keyfile_arbitrary.kdbx"), &s.db).map_err(|_| FAILED)?;
    let key = fixture("keyfile_arbitrary128.key");
    let open = || {
        Reader::open(
            &s.db,
            Some(&key),
            SecretBytes::new(vec![]),
            Arc::new(CancelToken::new()),
        )
    };
    let r = open()?;
    let original = bytes(&s.db)?;
    assert!(matches!(
        s.edit(&r, "first")?.commit(),
        Err(Failure::Lock(ENCRYPT))
    ));
    assert!(bytes(&s.db)? == original);
    let mut w = s.edit(&r, "first")?;
    w.upgrade = true;
    let saved = commit(w).map_err(|_| "first write")?;
    assert!(!saved.reader.vault.info().map_err(|_| FAILED)?.needs_upgrade);
    commit(s.edit(&saved.reader, "again")?).map_err(|_| "second write")?;
    assert!(open()?.vault.info().map_err(|_| FAILED)?.version_major == 4);
    assert!(
        copies(&s.root)?
            .iter()
            .any(|c| bytes(&c.path).is_ok_and(|b| b == original))
    );
    Ok(())
}

#[test]
fn blocked_state_prevents_save_and_draft_without_replacing_database() -> Result<()> {
    let s = Scratch::new()?;
    let r = read(&s.db)?;
    let original = bytes(&s.db)?;
    let w = s.edit(&r, "draft")?;
    fs::create_dir(&s.root).map_err(|_| FAILED)?;
    fs::set_permissions(&s.root, fs::Permissions::from_mode(0o755)).map_err(|_| FAILED)?;
    assert!(matches!(w.commit(), Err(Failure::Retry(_))));
    assert!(s.edit(&r, "draft")?.draft().is_err());
    assert!(bytes(&s.db)? == original);
    Ok(())
}

#[test]
fn retargeted_link_preserves_both_files() -> Result<()> {
    let s = Scratch::new()?;
    let link = s.dir.join("link");
    let other = s.dir.join("other");
    let original = bytes(&s.db)?;
    fs::copy(&s.db, &other).map_err(|_| FAILED)?;
    std::os::unix::fs::symlink(&s.db, &link).map_err(|_| FAILED)?;
    let opened = read(&link)?;
    fs::remove_file(&link).map_err(|_| FAILED)?;
    std::os::unix::fs::symlink(&other, &link).map_err(|_| FAILED)?;
    assert!(matches!(s.edit(&opened, "edit")?.commit(), Err(Failure::Lock(_))));
    assert!(bytes(&s.db)? == original && bytes(&other)? == original);
    Ok(())
}

#[test]
fn combined_key_keeps_both_factors_and_untouched_fields() -> Result<()> {
    let s = Scratch::new()?;
    let key = fixture("gen_keyfile_raw32.key");
    fs::copy(
        fixture("gen_k41_chacha20_argon2id_nocomp_pw_keyfile_raw32.kdbx"),
        &s.db,
    )
    .map_err(|_| FAILED)?;
    let open = |k: Option<&Path>| {
        Reader::open(
            &s.db,
            k,
            SecretBytes::new(b"fixturepass".to_vec()),
            Arc::new(CancelToken::new()),
        )
    };
    let initial = open(Some(&key))?;
    let id = first(&initial)?;
    let original = initial.vault.entry(id.clone()).map_err(|_| FAILED)?;
    commit(s.edit(&initial, "replacement title")?)?;
    assert!(open(None).is_err());
    let saved = open(Some(&key))?;
    for f in original.fields.into_iter().filter(|f| f.name != "Title") {
        let read = |r: &Reader| {
            r.vault
                .reveal(id.clone(), f.name.clone())
                .map(Zeroizing::new)
                .map_err(|_| FAILED)
        };
        assert!(read(&initial)? == read(&saved)?);
    }
    Ok(())
}

impl Scratch {
    fn live(&self) -> Result<Reader> {
        Reader::open_live(
            &self.db,
            None,
            SecretBytes::new(b"demopass".to_vec()),
            Arc::new(CancelToken::new()),
            &self.root,
        )
    }
    fn checkpoint(&self) -> Result<PathBuf> {
        copies(&self.root)?
            .into_iter()
            .find(|c| c.checkpoint)
            .map(|c| c.path)
            .ok_or(FAILED)
    }
    fn add(&self, r: &Reader, title: &str) -> Result<Write> {
        let id = r.groups.first().ok_or(FAILED)?.id.clone();
        self.write(r, Change::Fields(Target::New(id), vec![set("Title", title)]))
    }
    pub(crate) fn branch(&self, r: &Reader, title: &str) -> Result<Vec<u8>> {
        let change = self.add(r, title)?;
        change.change.apply(&change.snapshot, now()?)?;
        encrypt(&change.snapshot, false)
    }
}

fn titles(r: &Reader, names: &[&str]) -> bool {
    names
        .iter()
        .all(|&title| r.entries.iter().any(|e| e.title.as_deref() == Some(title)))
}

#[test]
fn closed_session_merges_baseline_and_siblings_exactly_once() -> Result<()> {
    let s = Scratch::new()?;
    let base = s.live()?;
    let checkpoint = s.checkpoint()?;
    assert!(bytes(&checkpoint)? == bytes(&s.db)?);
    let incoming = s.branch(&base, "incoming")?;
    let sibling = s.branch(&base, "sibling")?;
    let other = s.branch(&base, "also here")?;
    drop(commit(s.add(&base, "local")?)?);
    drop(base);
    let local = bytes(&s.db)?;
    assert!(bytes(&checkpoint)? == local);
    let pc = s.dir.join("copy-PC2.kdbx");
    let conflict = s.dir.join("copy (conflicted copy 2026).KDBX");
    fs::write(&pc, &sibling).map_err(|_| FAILED)?;
    fs::write(&conflict, &other).map_err(|_| FAILED)?;
    fs::write(&s.db, &incoming).map_err(|_| FAILED)?;
    assert!(
        Reader::open_live(
            &s.db,
            None,
            SecretBytes::new(b"wrong".to_vec()),
            Arc::new(CancelToken::new()),
            &s.root
        )
        .is_err()
    );
    assert!(bytes(&checkpoint)? == local && bytes(&s.db)? == incoming);
    let r = s.live()?;
    assert!(r.notice.is_some_and(|s| s.contains("conflict copies")));
    assert!(titles(&r, &["local", "incoming", "sibling", "also here"]));
    let merged = bytes(&s.db)?;
    assert!(merged == bytes(&checkpoint)? && bytes(&pc)? == sibling && bytes(&conflict)? == other);
    let list = copies(&s.root)?;
    for previous in [local, incoming] {
        assert!(
            list.iter()
                .any(|c| !c.pending && !c.checkpoint && bytes(&c.path).is_ok_and(|b| b == previous))
        );
    }
    let again = s.live()?;
    assert!(again.notice.is_none() && bytes(&s.db)? == merged);
    assert!(copies(&s.root)?.len() == list.len());
    Ok(())
}

#[test]
fn authenticated_superset_refreshes_without_rewrite_and_checkpoint_is_read_only() -> Result<()> {
    let s = Scratch::new()?;
    let base = s.live()?;
    let before = bytes(&s.db)?;
    let incoming = s.branch(&base, "remote")?;
    fs::write(&s.db, &incoming).map_err(|_| FAILED)?;
    let next = s.live()?;
    assert!(titles(&next, &["remote"]));
    assert!(bytes(&s.db)? == incoming && bytes(&s.checkpoint()?)? == incoming);
    assert!(
        copies(&s.root)?
            .iter()
            .any(|c| bytes(&c.path).is_ok_and(|b| b == before))
    );
    let copy = Reader::open_live(
        &s.checkpoint()?,
        None,
        SecretBytes::new(b"demopass".to_vec()),
        Arc::new(CancelToken::new()),
        &s.root,
    )?;
    assert!(copy.watch.is_none());
    assert!(s.edit(&copy, "blocked")?.commit().is_err());
    assert!(bytes(&s.checkpoint()?)? == incoming);
    Ok(())
}

#[test]
fn corrupt_checkpoint_and_untrusted_siblings_do_not_replace_primary() -> Result<()> {
    let s = Scratch::new()?;
    let r = s.live()?;
    let original = bytes(&s.db)?;
    let fork = s.branch(&r, "other")?;
    let ignored = s.dir.join("copy-old.kdbx");
    fs::write(&ignored, &fork).map_err(|_| FAILED)?;
    std::os::unix::fs::symlink(&ignored, s.dir.join("copy-PC.kdbx")).map_err(|_| FAILED)?;
    fs::write(s.dir.join("copy-DESKTOP-X.kdbx"), b"partial").map_err(|_| FAILED)?;
    fs::copy(
        fixture("k40_argon2d64m_aes_pw_totp.kdbx"),
        s.dir.join("copy-Laptop-1.kdbx"),
    )
    .map_err(|_| FAILED)?;
    let read = s.live()?;
    assert!(read.notice.is_some_and(|m| m.contains("could not be merged")));
    assert!(!titles(&read, &["other"]) && bytes(&s.db)? == original);
    let checkpoint = s.checkpoint()?;
    fs::write(&checkpoint, b"invalid").map_err(|_| FAILED)?;
    fs::write(s.dir.join("copy-PC3.kdbx"), &fork).map_err(|_| FAILED)?;
    let paused = s.live()?;
    assert!(paused.notice.is_some_and(|m| m.contains("Checkpoint")));
    assert!(paused.watch.is_none() && !titles(&paused, &["other"]));
    assert!(bytes(&s.db)? == original && bytes(&checkpoint)? == b"invalid");
    Ok(())
}

#[test]
fn too_many_conflicts_do_not_import_an_arbitrary_subset() -> Result<()> {
    let s = Scratch::new()?;
    let r = s.live()?;
    let fork = s.branch(&r, "another device")?;
    let before = bytes(&s.db)?;
    for i in 1..=9 {
        fs::write(s.dir.join(format!("copy-PC{i}.kdbx")), &fork).map_err(|_| FAILED)?;
    }
    let checked = s.live()?;
    assert!(checked.notice.is_some() && bytes(&s.db)? == before);
    Ok(())
}

#[test]
fn failed_refresh_keeps_the_checkpoint_and_never_recreates_missing_primary() -> Result<()> {
    use crate::sync::Refresh;
    let s = Scratch::new()?;
    let r = s.live()?;
    let before = bytes(&s.db)?;
    let checkpoint = s.checkpoint()?;
    let run = || Refresh::new(&r, &s.root)?.run(None);
    fs::remove_file(&s.db).map_err(|_| FAILED)?;
    assert!(run().is_err() && !s.db.exists() && bytes(&checkpoint)? == before);
    fs::write(&s.db, b"damaged").map_err(|_| FAILED)?;
    assert!(run().is_err() && bytes(&s.db)? == b"damaged" && bytes(&checkpoint)? == before);
    fs::write(&s.db, &before).map_err(|_| FAILED)?;
    fs::write(s.dir.join("copy-PC2.kdbx"), s.branch(&r, "other")?).map_err(|_| FAILED)?;
    let cancel = CancelToken::new();
    cancel.cancel();
    assert!(Refresh::new(&r, &s.root)?.run(Some(&cancel)).is_err());
    assert!(bytes(&s.db)? == before);
    Ok(())
}

/// The change is made while another program saves its own: both must be in the file.
pub(crate) fn beside_another_writer(s: &Scratch, r: &Reader, change: Change) -> Result<Saved> {
    fs::write(&s.db, s.branch(r, "other device")?).map_err(|_| FAILED)?;
    let saved = commit(s.write(r, change)?)?;
    assert!(titles(&saved.reader, &["other device"]));
    Ok(saved)
}

#[test]
fn groups_moves_and_deletions_merge_with_a_changed_file() -> Result<()> {
    let s = Scratch::new()?;
    let mut r = read(&s.db)?;
    let root = r.groups.first().ok_or(FAILED)?.id.clone();
    let entry = first(&r)?;
    for name in ["A", "B"] {
        r = commit(s.write(&r, Change::Group(Target::NewGroup(root.clone()), name.into()))?)?.reader;
    }
    let id = |r: &Reader, name: &str| {
        r.groups
            .iter()
            .find(|g| g.name == name)
            .map(|g| g.id.clone())
            .ok_or(FAILED)
    };
    let (a, b) = (id(&r, "A")?, id(&r, "B")?);
    let to = a.clone();
    r = beside_another_writer(
        &s,
        &r,
        Change::MoveEntry {
            id: entry.clone(),
            to,
        },
    )?
    .reader;
    assert!(r.entries.iter().any(|e| e.id == entry && e.group_id == a));
    r = commit(s.write(
        &r,
        Change::MoveGroup {
            id: a.clone(),
            to: b.clone(),
        },
    )?)?
    .reader;
    assert!(
        r.groups
            .iter()
            .any(|g| g.id == a && g.parent_id.as_ref() == Some(&b))
    );
    let copy = commit(s.write(&r, Change::Duplicate(entry.clone()))?)?;
    assert!(copy.selected.as_ref().is_some_and(|id| *id != entry));
    // KeePass times count in seconds, and at a tie the file wins.
    std::thread::sleep(std::time::Duration::from_millis(1100));
    r = beside_another_writer(&s, &copy.reader, Change::DeleteGroup(b.clone()))?.reader;
    assert!(r.groups.iter().all(|g| g.id != a && g.id != b));
    // Into the recycle bin, and gone for good only when that is emptied.
    let binned = |r: &Reader| r.vault.info().map(|i| i.entries_in_recycle_bin).unwrap_or(0);
    assert!(binned(&r) == 2);
    r = commit(s.write(&r, Change::EmptyRecycleBin)?)?.reader;
    assert!(binned(&r) == 0 && binned(&read(&s.db)?) == 0);
    Ok(())
}

#[test]
fn a_favorite_keeps_what_changed_in_the_entry_elsewhere() -> Result<()> {
    let s = Scratch::new()?;
    let r = read(&s.db)?;
    let id = first(&r)?;
    let remote = r.vault.edit_snapshot().map_err(|_| FAILED)?;
    Change::Fields(Target::Entry(id.clone()), vec![set("Title", "renamed elsewhere")])
        .apply(&remote, now()? - 60)?;
    fs::write(&s.db, encrypt(&remote, false)?).map_err(|_| FAILED)?;
    let on = Change::Favorite {
        id: id.clone(),
        on: true,
    };
    let r = commit(s.write(&r, on)?)?.reader;
    let entry = r.vault.entry(id.clone()).map_err(|_| FAILED)?;
    assert!(entry.title.as_deref() == Some("renamed elsewhere") && fields::is_favorite(&entry.tags));
    let same = Change::Favorite { id, on: true };
    assert!(matches!(s.write(&r, same)?.commit(), Err(Failure::Retry(_))));
    Ok(())
}

#[test]
fn a_new_key_and_new_protection_survive_a_merge() -> Result<()> {
    let s = Scratch::new()?;
    let r = read(&s.db)?;
    let open = |password: &[u8]| {
        Reader::open(
            &s.db,
            None,
            SecretBytes::new(password.to_vec()),
            Arc::new(CancelToken::new()),
        )
    };
    let key = Credentials {
        password: Some(SecretBytes::new(b"another".to_vec())),
        key_file: None,
    };
    let r = beside_another_writer(&s, &r, Change::Key(key, super::Hardware::None))?.reader;
    assert!(open(b"demopass").is_err() && titles(&open(b"another")?, &["other device"]));
    let mut settings = r.vault.database_settings().map_err(|_| FAILED)?;
    settings.name = "Renamed".into();
    let kdf = kpz_ffi::KdfSettings::AesKdf { rounds: 20 };
    let change = SettingsChange {
        settings,
        kdf: Some(kdf),
        cipher: Some(kpz_ffi::CipherKind::Twofish),
    };
    beside_another_writer(&s, &r, Change::Settings(change))?;
    let info = open(b"another")?.vault.info().map_err(|_| FAILED)?;
    assert!(info.name.as_deref() == Some("Renamed") && info.kdf == kdf);
    assert!(info.cipher == kpz_ffi::CipherKind::Twofish);
    Ok(())
}

#[test]
fn undo_and_redo_are_saved_and_refuse_a_changed_file() -> Result<()> {
    let s = Scratch::new()?;
    let r = read(&s.db)?;
    let count = r.entries.len();
    let r = commit(s.add(&r, "added")?)?.reader;
    let r = commit(s.write(&r, Change::Undo)?)?.reader;
    assert!(r.entries.len() == count && read(&s.db)?.entries.len() == count);
    let r = commit(s.write(&r, Change::Redo)?)?.reader;
    assert!(titles(&read(&s.db)?, &["added"]));
    assert!(matches!(
        s.write(&r, Change::Redo)?.commit(),
        Err(Failure::Retry(_))
    ));
    let other = s.branch(&r, "other device")?;
    fs::write(&s.db, &other).map_err(|_| FAILED)?;
    assert!(matches!(
        s.write(&r, Change::Undo)?.commit(),
        Err(Failure::Retry(_))
    ));
    assert!(bytes(&s.db)? == other && copies(&s.root)?.iter().all(|c| !c.pending));
    // Nor after the file came in: a change elsewhere is not a step to undo.
    let id = first(&r)?;
    elsewhere(&s, &r, Change::Edit(id.clone(), vec![set("Password", "rotated")]))?;
    let r = crate::sync::Refresh::new(&r, &s.root)?.run(None)?;
    assert!(matches!(
        s.write(&r, Change::Undo)?.commit(),
        Err(Failure::Retry(_))
    ));
    assert!(*value(&read(&s.db)?, &id, "Password")? == b"rotated");
    Ok(())
}

#[test]
fn an_import_beside_another_writer_comes_in_once() -> Result<()> {
    let s = Scratch::new()?;
    let r = read(&s.db)?;
    let file = || {
        ImportFile::read(SecretBytes::new(
            b"name,url,username,password\nImported one,https://example.org,u,p\n".to_vec(),
        ))
        .map_err(|_| FAILED)
    };
    let r = beside_another_writer(&s, &r, Change::Import(file()?))?.reader;
    let here = |r: &Reader| {
        r.entries
            .iter()
            .filter(|e| e.title.as_deref() == Some("Imported one"))
            .count()
    };
    assert!(here(&r) == 1 && here(&read(&s.db)?) == 1);
    assert!(matches!(
        s.write(&r, Change::Import(file()?))?.commit(),
        Err(Failure::Retry(_))
    ));
    Ok(())
}

#[test]
fn another_copy_merges_in_the_same_save_or_not_at_all() -> Result<()> {
    let s = Scratch::new()?;
    let r = read(&s.db)?;
    let copy = s.branch(&r, "from the copy")?;
    let came = Arc::new(OnceLock::new());
    let r = beside_another_writer(&s, &r, Change::MergeFile(copy.clone(), came.clone()))?.reader;
    assert!(titles(&read(&s.db)?, &["from the copy", "other device"]));
    assert!(came.get().is_some_and(|m| m.entries_added == 1));
    // The same copy again, another master key, and no database at all.
    let before = bytes(&s.db)?;
    let other_key = bytes(&fixture("gen_k41_chacha20_argon2id_nocomp_pw_keyfile_raw32.kdbx"))?;
    for refused in [copy, other_key, b"no database".to_vec()] {
        let came = Arc::new(OnceLock::new());
        let write = s.write(&r, Change::MergeFile(refused, came.clone()))?;
        assert!(matches!(write.commit(), Err(Failure::Retry(_))) && came.get().is_none());
    }
    assert!(bytes(&s.db)? == before && copies(&s.root)?.iter().all(|c| !c.pending));
    Ok(())
}

/// Another program changes the file with `theirs` while `r` is open.
fn elsewhere(s: &Scratch, r: &Reader, theirs: Change) -> Result<()> {
    // KeePass times count in seconds, and at a tie the file wins.
    std::thread::sleep(std::time::Duration::from_millis(1100));
    let remote = r.vault.edit_snapshot().map_err(|_| FAILED)?;
    theirs.apply(&remote, now()?)?;
    fs::write(&s.db, encrypt(&remote, false)?).map_err(|_| FAILED)?;
    std::thread::sleep(std::time::Duration::from_millis(1100));
    Ok(())
}

#[test]
fn an_edit_keeps_what_changed_in_other_fields_elsewhere() -> Result<()> {
    let s = Scratch::new()?;
    let mut r = read(&s.db)?;
    let id = first(&r)?;
    let entry = || Target::Entry(id.clone());
    let read_field = |r: &Reader, field: &str| {
        r.vault
            .reveal(id.clone(), field.into())
            .map(Zeroizing::new)
            .map_err(|_| FAILED)
    };
    let attach = EntryEdit::SetAttachment {
        name: "a.txt".into(),
        data: SecretBytes::new(b"data".to_vec()),
        protected: false,
    };
    for (new, ours) in [
        ("rotated", Change::Fields(entry(), vec![set("Notes", "ours")])),
        ("rotated again", Change::Edit(id.clone(), vec![attach])),
    ] {
        elsewhere(&s, &r, Change::Fields(entry(), vec![set("Password", new)]))?;
        r = commit(s.write(&r, ours)?)?.reader;
        assert!(*read_field(&r, "Password")? == new.as_bytes());
        assert!(*read_field(&read(&s.db)?, "Password")? == new.as_bytes());
    }
    assert!(*read_field(&r, "Notes")? == b"ours");
    let detail = |r: &Reader| r.vault.entry(id.clone()).map_err(|_| FAILED);
    assert!(detail(&r)?.attachments.iter().any(|a| a.name == "a.txt"));

    // The same field on both sides: ours is current, theirs is in the history.
    elsewhere(&s, &r, Change::Fields(entry(), vec![set("Password", "theirs")]))?;
    r = commit(s.write(&r, Change::Fields(entry(), vec![set("Password", "ours")]))?)?.reader;
    assert!(*read_field(&r, "Password")? == b"ours");
    let versions = r.vault.entry_history(id.clone()).map_err(|_| FAILED)?;
    assert!(versions.iter().any(|v| {
        r.vault
            .reveal_history(id.clone(), v.index, "Password".into())
            .is_ok_and(|p| p == b"theirs")
    }));
    Ok(())
}

#[test]
fn a_deleted_version_and_changed_settings_survive_a_merge() -> Result<()> {
    let s = Scratch::new()?;
    let mut r = read(&s.db)?;
    let id = first(&r)?;
    let count = |r: &Reader| {
        r.vault
            .entry_history(id.clone())
            .map(|v| v.len())
            .map_err(|_| FAILED)
    };
    let title = |t| Change::Fields(Target::Entry(id.clone()), vec![set("Title", t)]);
    r = commit(s.write(&r, title("one"))?)?.reader;
    let before = count(&r)?;
    assert!(before > 0);
    // The other side adds a version of its own, so the places in the list differ.
    elsewhere(&s, &r, title("two"))?;
    let drop = Change::DeleteHistory {
        id: id.clone(),
        index: 0,
    };
    r = commit(s.write(&r, drop)?)?.reader;
    assert!(count(&r)? == before && count(&read(&s.db)?)? == before);

    let settings = |r: &Reader| r.vault.database_settings().map_err(|_| FAILED);
    let only = |settings| {
        Change::Settings(SettingsChange {
            settings,
            kdf: None,
            cipher: None,
        })
    };
    let (mut theirs, mut ours) = (settings(&r)?, settings(&r)?);
    theirs.description = "theirs".into();
    theirs.history_max_size = 1 << 20;
    ours.history_max_items = 3;
    elsewhere(&s, &r, only(theirs))?;
    commit(s.write(&r, only(ours))?)?;
    let now = settings(&read(&s.db)?)?;
    assert!(now.history_max_items == 3 && now.history_max_size == 1 << 20);
    assert!(now.description == "theirs");
    Ok(())
}

#[test]
fn both_sides_change_the_same_entry_or_group() -> Result<()> {
    let s = Scratch::new()?;
    let mut r = read(&s.db)?;
    let id = first(&r)?;
    let fields = |changes| Change::Fields(Target::Entry(id.clone()), changes);
    let detail = |r: &Reader| r.vault.entry(id.clone()).map_err(|_| FAILED);
    let tags = |t: &str| EntryEdit::SetTags { tags: Some(t.into()) };
    let gone = || EntryEdit::RemoveField { name: "Extra".into() };
    r = commit(s.write(&r, fields(vec![set("Extra", "x"), tags("base")]))?)?.reader;

    // Both remove the same field, and each adds a tag.
    let theirs = vec![gone(), set("Password", "rotated"), tags("base;theirs")];
    elsewhere(&s, &r, fields(theirs))?;
    r = commit(s.write(&r, fields(vec![gone(), tags("base;ours")]))?)?.reader;
    let password = r.vault.reveal(id.clone(), "Password".into()).map(Zeroizing::new);
    assert!(password.is_ok_and(|p| *p == b"rotated"));
    assert!(detail(&r)?.tags == ["base", "theirs", "ours"]);

    // An entry in the recycle bin can still be edited beside another writer.
    r = commit(s.write(&r, Change::Delete(id.clone()))?)?.reader;
    let root = r.vault.info().map_err(|_| FAILED)?.root_group_id;
    elsewhere(
        &s,
        &r,
        Change::Fields(Target::New(root.clone()), vec![set("Title", "other")]),
    )?;
    r = commit(s.write(&r, fields(vec![set("Notes", "binned")]))?)?.reader;
    assert!(detail(&r)?.in_recycle_bin && detail(&r)?.notes.as_deref() == Some("binned"));

    // The bin emptied elsewhere, then the entry edited here.
    let remote = r.vault.edit_snapshot().map_err(|_| FAILED)?;
    std::thread::sleep(std::time::Duration::from_millis(1100));
    Change::EmptyRecycleBin.apply(&remote, now()?)?;
    fs::write(&s.db, encrypt(&remote, false)?).map_err(|_| FAILED)?;
    std::thread::sleep(std::time::Duration::from_millis(1100));
    r = commit(s.write(&r, fields(vec![set("Notes", "again")]))?)?.reader;
    assert!(detail(&r)?.in_recycle_bin && detail(&r)?.notes.as_deref() == Some("again"));

    // Deleted for good elsewhere, then edited here: the later edit brings it back.
    r = commit(s.write(
        &r,
        Change::MoveEntry {
            id: id.clone(),
            to: root.clone(),
        },
    )?)?
    .reader;
    let remote = r.vault.edit_snapshot().map_err(|_| FAILED)?;
    std::thread::sleep(std::time::Duration::from_millis(1100));
    for _ in 0..2 {
        Change::Delete(id.clone()).apply(&remote, now()?)?;
    }
    fs::write(&s.db, encrypt(&remote, false)?).map_err(|_| FAILED)?;
    std::thread::sleep(std::time::Duration::from_millis(1100));
    r = commit(s.write(&r, fields(vec![set("Title", "kept")]))?)?.reader;
    assert!(detail(&r)?.title.as_deref() == Some("kept"));

    // Binned elsewhere: not reported as saved, and the edit waits in Recover.
    let before = count(&s.root);
    elsewhere(&s, &r, Change::Delete(id.clone()))?;
    let lost = s.write(&r, fields(vec![set("Title", "lost")]))?.commit();
    assert!(matches!(lost, Err(Failure::Lock(_))) && count(&s.root) == before + 1);
    Ok(())
}

#[test]
fn a_renamed_group_keeps_notes_changed_elsewhere() -> Result<()> {
    let s = Scratch::new()?;
    let r = read(&s.db)?;
    let root = r.vault.info().map_err(|_| FAILED)?.root_group_id;
    let r = commit(s.write(&r, Change::Group(Target::NewGroup(root), "one".into()))?)?.reader;
    let group = |r: &Reader, name: &str| r.vault.groups().ok()?.into_iter().find(|g| g.name == name);
    let id = group(&r, "one").ok_or(FAILED)?.id;
    let remote = r.vault.edit_snapshot().map_err(|_| FAILED)?;
    std::thread::sleep(std::time::Duration::from_millis(1100));
    let notes = Command::EditGroup {
        group_id: id.clone(),
        changes: vec![kpz_ffi::GroupEdit::SetNotes {
            notes: "theirs".into(),
        }],
    };
    remote.apply(notes, now()?).map_err(|_| FAILED)?;
    fs::write(&s.db, encrypt(&remote, false)?).map_err(|_| FAILED)?;
    let r = commit(s.write(&r, Change::Group(Target::Group(id), "two".into()))?)?.reader;
    assert!(group(&r, "two").is_some_and(|g| g.notes.as_deref() == Some("theirs")));
    Ok(())
}

fn value(r: &Reader, id: &str, field: &str) -> Result<Zeroizing<Vec<u8>>> {
    r.vault
        .reveal(id.into(), field.into())
        .map(Zeroizing::new)
        .map_err(|_| FAILED)
}

/// Whether the entry is in the recycle bin, or `None` when it is gone.
fn binned(r: &Reader, id: &str) -> Option<bool> {
    r.vault.entry(id.into()).ok().map(|e| e.in_recycle_bin)
}

#[test]
fn emptying_the_bin_spares_what_was_restored_or_changed_elsewhere() -> Result<()> {
    let s = Scratch::new()?;
    let mut r = read(&s.db)?;
    let root = r.groups.first().ok_or(FAILED)?.id.clone();
    let restored = first(&r)?;
    let mut ids = vec![restored.clone()];
    for title in ["changed", "untouched"] {
        let saved = commit(s.add(&r, title)?)?;
        ids.push(saved.selected.ok_or(FAILED)?);
        r = saved.reader;
    }
    for id in &ids {
        r = commit(s.write(&r, Change::Delete(id.clone()))?)?.reader;
    }
    let (changed, untouched) = (ids.get(1).ok_or(FAILED)?, ids.get(2).ok_or(FAILED)?);
    std::thread::sleep(std::time::Duration::from_millis(1100));
    let remote = r.vault.edit_snapshot().map_err(|_| FAILED)?;
    let to = root.clone();
    Change::MoveEntry {
        id: restored.clone(),
        to,
    }
    .apply(&remote, now()?)?;
    Change::Edit(changed.clone(), vec![set("Password", "rotated")]).apply(&remote, now()?)?;
    fs::write(&s.db, encrypt(&remote, false)?).map_err(|_| FAILED)?;
    std::thread::sleep(std::time::Duration::from_millis(1100));

    let saved = commit(s.write(&r, Change::EmptyRecycleBin)?)?;
    assert!(saved.message == SPARED);
    for r in [&saved.reader, &read(&s.db)?] {
        assert!(binned(r, &restored) == Some(false));
        assert!(binned(r, changed) == Some(true) && *value(r, changed, "Password")? == b"rotated");
        assert!(binned(r, untouched).is_none());
    }
    // Seen now, so it goes.
    let saved = commit(s.write(&saved.reader, Change::EmptyRecycleBin)?)?;
    assert!(binned(&saved.reader, changed).is_none() && binned(&saved.reader, &restored) == Some(false));
    Ok(())
}

#[test]
fn deleting_for_good_spares_an_entry_changed_elsewhere() -> Result<()> {
    let s = Scratch::new()?;
    let r = read(&s.db)?;
    let id = first(&r)?;
    let delete = || Change::Delete(id.clone());
    // Into the bin: the password changed elsewhere goes along.
    elsewhere(&s, &r, Change::Edit(id.clone(), vec![set("Password", "rotated")]))?;
    let r = commit(s.write(&r, delete())?)?.reader;
    assert!(binned(&r, &id) == Some(true) && *value(&r, &id, "Password")? == b"rotated");
    // For good, but it was changed again.
    elsewhere(&s, &r, Change::Edit(id.clone(), vec![set("Password", "again")]))?;
    let saved = commit(s.write(&r, delete())?)?;
    assert!(saved.message == SPARED && binned(&saved.reader, &id) == Some(true));
    assert!(*value(&read(&s.db)?, &id, "Password")? == b"again");
    // An unrelated change does not keep it.
    let r = beside_another_writer(&s, &saved.reader, delete())?.reader;
    assert!(binned(&r, &id).is_none());
    Ok(())
}

#[test]
fn an_entry_deleted_on_both_sides_stays_in_the_bin() -> Result<()> {
    let s = Scratch::new()?;
    let r = read(&s.db)?;
    let id = first(&r)?;
    elsewhere(&s, &r, Change::Delete(id.clone()))?;
    let r = commit(s.write(&r, Change::Delete(id.clone()))?)?.reader;
    assert!(binned(&r, &id) == Some(true) && binned(&read(&s.db)?, &id) == Some(true));
    Ok(())
}

#[test]
fn deleting_a_group_for_good_spares_what_is_new_in_it() -> Result<()> {
    let s = Scratch::new()?;
    let mut r = read(&s.db)?;
    let root = r.groups.first().ok_or(FAILED)?.id.clone();
    let find = |r: &Reader, name: &str| r.all.iter().find(|g| g.name == name).map(|g| g.id.clone());
    r = commit(s.write(&r, Change::Group(Target::NewGroup(root), "Outer".into()))?)?.reader;
    let outer = find(&r, "Outer").ok_or(FAILED)?;
    for name in ["Kept", "Gone"] {
        let target = Target::NewGroup(outer.clone());
        r = commit(s.write(&r, Change::Group(target, name.into()))?)?.reader;
    }
    let (kept, gone) = (find(&r, "Kept").ok_or(FAILED)?, find(&r, "Gone").ok_or(FAILED)?);
    let mut old = Vec::new();
    for group in [&kept, &gone] {
        let change = Change::Fields(Target::New(group.clone()), vec![set("Title", "old")]);
        let saved = commit(s.write(&r, change)?)?;
        old.push(saved.selected.ok_or(FAILED)?);
        r = saved.reader;
    }
    r = commit(s.write(&r, Change::DeleteGroup(outer.clone()))?)?.reader;
    let late = Change::Fields(Target::New(kept.clone()), vec![set("Title", "late")]);
    elsewhere(&s, &r, late)?;
    let saved = commit(s.write(&r, Change::DeleteGroup(outer))?)?;
    assert!(saved.message == SPARED);
    let r = read(&s.db)?;
    assert!(find(&r, "Outer").is_some() && find(&r, "Kept").is_some() && find(&r, "Gone").is_none());
    assert!(old.iter().all(|id| binned(&r, id).is_none()));
    let late = r.vault.entries(
        "late".into(),
        kpz_ffi::SearchOptions {
            include_recycle_bin: true,
            ..Default::default()
        },
    );
    assert!(late.is_ok_and(|e| e.iter().any(|e| e.group_id == kept)));
    Ok(())
}

#[test]
fn without_a_history_a_value_changed_on_both_sides_is_a_conflict() -> Result<()> {
    let s = Scratch::new()?;
    let r = read(&s.db)?;
    let id = first(&r)?;
    let mut settings = r.vault.database_settings().map_err(|_| FAILED)?;
    settings.history_max_items = 0;
    let change = SettingsChange {
        settings,
        kdf: None,
        cipher: None,
    };
    let r = commit(s.write(&r, Change::Settings(change))?)?.reader;
    let password = |text: &str| Change::Edit(id.clone(), vec![set("Password", text)]);
    elsewhere(&s, &r, password("theirs"))?;
    assert!(matches!(
        s.write(&r, password("ours"))?.commit(),
        Err(Failure::Lock(CONFLICT))
    ));
    assert!(*value(&read(&s.db)?, &id, "Password")? == b"theirs" && count(&s.root) == 1);
    let copy = copies(&s.root)?.into_iter().find(|c| c.pending).ok_or(FAILED)?;
    assert!(*value(&read(&copy.path)?, &id, "Password")? == b"ours");
    // Another field is no conflict.
    let notes = Change::Edit(id.clone(), vec![set("Notes", "ours")]);
    commit(s.write(&r, notes)?)?;
    assert!(*value(&read(&s.db)?, &id, "Password")? == b"theirs");
    Ok(())
}

#[test]
fn a_login_updated_from_the_browser_keeps_what_changed_elsewhere() -> Result<()> {
    let s = Scratch::new()?;
    let r = read(&s.db)?;
    let id = first(&r)?;
    let theirs = vec![set("Notes", "theirs"), set("URL", "https://new.example")];
    elsewhere(&s, &r, Change::Edit(id.clone(), theirs))?;
    // The browser changes the open vault itself.
    let ours = vec![set("UserName", "user-two"), set("Password", "ours")];
    Change::Edit(id.clone(), ours).apply(&r.vault, now()?)?;
    commit(s.write(&r, Change::Browser { revoke: None })?)?;
    let r = read(&s.db)?;
    for (field, wanted) in [
        ("Notes", "theirs"),
        ("URL", "https://new.example"),
        ("UserName", "user-two"),
        ("Password", "ours"),
    ] {
        assert!(*value(&r, &id, field)? == wanted.as_bytes(), "{field}");
    }
    Ok(())
}

#[test]
fn an_icon_chosen_here_keeps_what_changed_elsewhere() -> Result<()> {
    let s = Scratch::new()?;
    let r = read(&s.db)?;
    let id = first(&r)?;
    let icon = |n| {
        vec![EntryEdit::SetIcon {
            icon_id: Some(n),
            custom_icon_id: None,
        }]
    };
    let chosen =
        |r: &Reader| -> Result<Option<u32>> { Ok(r.vault.entry(id.clone()).map_err(|_| FAILED)?.icon_id) };
    elsewhere(
        &s,
        &r,
        Change::Fields(Target::Entry(id.clone()), vec![set("Notes", "theirs")]),
    )?;
    let r = commit(s.write(&r, Change::Edit(id.clone(), icon(7)))?)?.reader;
    assert!(chosen(&r)? == Some(7) && chosen(&read(&s.db)?)? == Some(7));
    assert!(*value(&r, &id, "Notes")? == b"theirs");
    // Both sides choose: ours is current, theirs is in the history.
    elsewhere(&s, &r, Change::Edit(id.clone(), icon(9)))?;
    let r = commit(s.write(&r, Change::Edit(id.clone(), icon(11)))?)?.reader;
    assert!(chosen(&r)? == Some(11));
    let versions = r.vault.entry_history(id.clone()).map_err(|_| FAILED)?;
    assert!(versions.iter().any(|v| v.entry.icon_id == Some(9)));
    Ok(())
}
