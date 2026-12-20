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

    fn write(&self, r: &Reader, change: Change) -> Result<Write> {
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
        assert!(matches!(w.commit(), Err(Failure::Lock(_))));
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
