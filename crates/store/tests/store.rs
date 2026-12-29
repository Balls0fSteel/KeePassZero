#![allow(clippy::print_stderr)]

#[cfg(windows)]
use kpz_store::replace_verified;
use kpz_store::{Backups, Step, StoreError, identity, load, save, save_new, save_with_hook};
use std::{fs, io, path::PathBuf};

struct Folder(PathBuf);
impl Folder {
    fn new() -> Self {
        let mut buf = [0; 16];
        assert!(getrandom::fill(&mut buf).is_ok());
        let path = std::env::temp_dir().join(format!("kpz-test-{:032x}", u128::from_be_bytes(buf)));
        assert!(fs::create_dir(&path).is_ok());
        Self(path)
    }

    fn assert_clean(&self) -> io::Result<()> {
        for entry in fs::read_dir(&self.0)? {
            assert!(!entry?.file_name().as_encoded_bytes().starts_with(b".kpz-"));
        }
        Ok(())
    }
}
impl Drop for Folder {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

type Test = Result<(), Box<dyn std::error::Error>>;

#[test]
fn create_and_replace() -> Test {
    let dir = Folder::new();
    let path = dir.0.join("target");
    let policy = Backups {
        dir: dir.0.join("copies"),
        keep: 2,
    };
    let id = save(&path, b"first", None, Some(&policy), |data| data == b"first")?;
    let loaded = load(&path)?;
    assert!(loaded.bytes == b"first" && loaded.identity == id && id.len == 5);
    assert!(!policy.dir.exists());
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        assert_eq!(fs::metadata(&path)?.permissions().mode() & 0o777, 0o600);
        fs::set_permissions(&path, fs::Permissions::from_mode(0o640))?;
    }
    let id = save(&path, b"second", Some(&id), None, |_| true)?;
    assert!(id == identity(&path)?);
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        assert_eq!(fs::metadata(&path)?.permissions().mode() & 0o777, 0o640);
    }
    dir.assert_clean()?;
    Ok(())
}

#[test]
fn rotate_only_backups() -> Test {
    let dir = Folder::new();
    let path = dir.0.join("target");
    let policy = Backups {
        dir: dir.0.join("copies"),
        keep: 2,
    };
    fs::write(&path, [0])?;
    for i in 1..=4 {
        save(&path, &[i], None, Some(&policy), |_| true)?;
        if i == 1 {
            for name in ["other.bak", "kpz-backup-note.txt"] {
                fs::write(policy.dir.join(name), b"keep")?;
            }
        }
    }
    let mut copies = Vec::new();
    for entry in fs::read_dir(&policy.dir)? {
        let entry = entry?;
        if entry.file_name() == "other.bak" || entry.file_name() == "kpz-backup-note.txt" {
            assert!(fs::read(entry.path())? == b"keep");
        } else {
            assert!(entry.file_name().as_encoded_bytes().starts_with(b"kpz-backup-"));
            copies.push(entry.path());
        }
    }
    copies.sort();
    assert_eq!(fs::read_dir(&policy.dir)?.count(), 4);
    assert_eq!(copies.len(), 2);
    for (file, value) in copies.iter().zip([2, 3]) {
        assert!(fs::read(file)? == [value]);
    }
    Ok(())
}

#[test]
fn detect_changes_and_deletion() -> Test {
    let dir = Folder::new();
    let path = dir.0.join("target");
    fs::write(&path, b"old")?;
    let id = load(&path)?.identity;
    fs::write(&path, b"alt")?;
    if let Some(time) = id.modified {
        fs::File::options().write(true).open(&path)?.set_modified(time)?;
    }
    assert!(matches!(
        save(&path, b"new", Some(&id), None, |_| true),
        Err(StoreError::Changed)
    ));
    assert!(fs::read(&path)? == b"alt");
    let current = identity(&path)?;
    let result = save(&path, b"new", Some(&current), None, |_| {
        fs::write(&path, b"late").is_ok()
    });
    assert!(matches!(result, Err(StoreError::Changed)));
    assert!(fs::read(&path)? == b"late");
    fs::remove_file(&path)?;
    assert!(matches!(
        save(&path, b"new", Some(&id), None, |_| true),
        Err(StoreError::Changed)
    ));
    assert!(!path.exists());
    dir.assert_clean()?;
    Ok(())
}

#[test]
fn reject_unverified_and_failed_backup() -> Test {
    let dir = Folder::new();
    let path = dir.0.join("target");
    fs::write(&path, b"old")?;
    let policy = Backups {
        dir: path.clone(),
        keep: 1,
    };
    assert!(matches!(
        save(&path, b"new", None, Some(&policy), |_| false),
        Err(StoreError::Verify)
    ));
    assert!(fs::read(&path)? == b"old");
    dir.assert_clean()?;
    assert!(matches!(
        save(&path, b"new", None, Some(&policy), |_| true),
        Err(StoreError::Io {
            step: Step::Backup,
            ..
        })
    ));
    assert!(fs::read(&path)? == b"old");
    dir.assert_clean()?;
    Ok(())
}

#[test]
fn fail_each_step() -> Test {
    use Step::*;
    let dir = Folder::new();
    let path = dir.0.join("private-target");
    let policy = Backups {
        dir: dir.0.join("copies"),
        keep: 2,
    };
    fs::write(&path, b"old")?;
    let id = identity(&path)?;
    let steps = [
        CheckUnchanged,
        CreateTemp,
        WriteTemp,
        SyncTemp,
        ReadBack,
        Verify,
        Backup,
        Replace,
        #[cfg(unix)]
        SyncDir,
    ];
    for (index, fail) in steps.iter().copied().enumerate() {
        let mut seen = Vec::new();
        let result = save_with_hook(&path, b"new", Some(&id), Some(&policy), |_| true, &mut |step| {
            seen.push(step);
            if step == fail {
                Err(io::Error::other(path.display().to_string()))
            } else {
                Ok(())
            }
        });
        assert!(seen.iter().copied().eq(steps.iter().copied().take(index + 1)));
        let Err(error) = result else {
            return Err("missing injected failure".into());
        };
        assert!(matches!(error,StoreError::Io {step, kind:io::ErrorKind::Other} if step == fail));
        for message in [error.to_string(), format!("{error:?}")] {
            assert!(!message.contains("private-target") && !message.contains(&dir.0.display().to_string()));
        }
        // SyncDir runs after atomic replacement, so the new file is already visible.
        assert!(fs::read(&path)? == if fail == SyncDir { b"new" } else { b"old" });
        dir.assert_clean()?;
    }
    Ok(())
}

#[test]
fn save_new_never_replaces() -> Test {
    let dir = Folder::new();
    let path = dir.0.join("new");
    let id = save_new(&path, b"made", |d| d == b"made")?;
    assert!(load(&path)?.bytes == b"made" && id == identity(&path)?);
    // A file (or a dangling link) already there stays as it is.
    assert!(matches!(
        save_new(&path, b"other", |_| true),
        Err(StoreError::Exists)
    ));
    assert!(load(&path)?.bytes == b"made");
    #[cfg(unix)]
    {
        let link = dir.0.join("link");
        std::os::unix::fs::symlink(dir.0.join("nowhere"), &link)?;
        assert!(matches!(save_new(&link, b"x", |_| true), Err(StoreError::Exists)));
        assert!(!dir.0.join("nowhere").exists());
    }
    dir.assert_clean()?;
    Ok(())
}

#[cfg(unix)]
#[test]
fn a_new_backup_folder_is_private() -> Test {
    use std::os::unix::fs::PermissionsExt;
    let dir = Folder::new();
    let path = dir.0.join("db");
    let id = save(&path, b"one", None, None, |_| true)?;
    let policy = Backups {
        dir: dir.0.join("copies"),
        keep: 2,
    };
    save(&path, b"two", Some(&id), Some(&policy), |_| true)?;
    assert_eq!(fs::metadata(&policy.dir)?.permissions().mode() & 0o777, 0o700);
    Ok(())
}

#[test]
fn failed_replace_keeps_previous_backup_and_external_edit() -> Test {
    let dir = Folder::new();
    let path = dir.0.join("file");
    let policy = Backups {
        dir: dir.0.join("copies"),
        keep: 1,
    };
    let id = save_new(&path, b"one", |_| true)?;
    let id = save(&path, b"two", Some(&id), Some(&policy), |_| true)?;
    let result = save_with_hook(&path, b"new", Some(&id), Some(&policy), |_| true, &mut |step| {
        if step == Step::Replace {
            fs::write(&path, b"ext")?;
        }
        Ok(())
    });
    assert!(matches!(result, Err(StoreError::Changed)));
    assert!(fs::read(&path)? == b"ext");
    let copies = fs::read_dir(&policy.dir)?
        .map(|e| fs::read(e?.path()))
        .collect::<io::Result<Vec<_>>>()?;
    assert!(copies.iter().any(|b| b == b"one"));
    assert!(copies.iter().any(|b| b == b"two"));
    assert!(kpz_store::load_bounded(&path, 2).is_err());
    assert!(kpz_store::load_bounded(&path, 3)?.bytes == b"ext");
    dir.assert_clean()?;
    Ok(())
}

/// Every save that reports success is in the file, also when several run at once.
#[test]
fn savers_at_once_lose_nothing() -> Test {
    let dir = Folder::new();
    let path = dir.0.join("target");
    save(&path, b"", None, None, |_| true)?;
    let confirmed: usize = std::thread::scope(|scope| {
        let writers: Vec<_> = (0..4)
            .map(|_| {
                scope.spawn(|| {
                    (0..100)
                        .filter(|_| {
                            let Ok(old) = load(&path) else { return false };
                            let mut bytes = old.bytes;
                            bytes.push(b'x');
                            save(&path, &bytes, Some(&old.identity), None, |_| true).is_ok()
                        })
                        .count()
                })
            })
            .collect();
        writers.into_iter().map(|w| w.join().unwrap_or(usize::MAX)).sum()
    });
    assert!(confirmed > 0);
    assert_eq!(load(&path)?.bytes.len(), confirmed);
    dir.assert_clean()?;
    Ok(())
}

/// The Linux apps hold a lock on the folder that a save writes its checkpoint to.
#[cfg(unix)]
#[test]
fn a_locked_folder_does_not_hold_a_save_up() -> Test {
    let dir = Folder::new();
    let path = dir.0.join("target");
    let id = save(&path, b"first", None, None, |_| true)?;
    let guard = fs::File::open(&dir.0)?;
    guard.try_lock()?;
    let start = std::time::Instant::now();
    save(&path, b"second", Some(&id), None, |_| true)?;
    assert!(start.elapsed() < std::time::Duration::from_secs(5));
    Ok(())
}

fn set_age(path: &std::path::Path, hours: u64) -> Test {
    let time = std::time::SystemTime::now() - std::time::Duration::from_secs(hours * 3600);
    fs::File::options().write(true).open(path)?.set_modified(time)?;
    Ok(())
}

#[test]
fn a_save_removes_only_its_own_old_leftovers() -> Test {
    let dir = Folder::new();
    let path = dir.0.join("target");
    let policy = Backups {
        dir: dir.0.join("copies"),
        keep: 2,
    };
    let id = save(&path, b"first", None, None, |_| true)?;
    fs::create_dir(&policy.dir)?;
    let old = ".kpz-0123456789abcdef.tmp";
    let kept = [
        ".kpz-0123456789abcde.tmp",
        ".kpz-0123456789abcdef0.tmp",
        ".kpz-ABCDEF0123456789.tmp",
        ".kpz-0123456789abcdeg.tmp",
        "x.kpz-0123456789abcdef.tmp",
        ".kpz-0123456789abcdef.tmp.kdbx",
    ];
    for folder in [&dir.0, &policy.dir] {
        for name in kept.iter().chain([&old]) {
            fs::write(folder.join(name), b"left")?;
            set_age(&folder.join(name), 25)?;
        }
        fs::write(folder.join(".kpz-00000000000000aa.tmp"), b"young")?;
        set_age(&folder.join(".kpz-00000000000000aa.tmp"), 23)?;
        fs::create_dir(folder.join(".kpz-00000000000000bb.tmp"))?;
        #[cfg(unix)]
        std::os::unix::fs::symlink(folder.join(old), folder.join(".kpz-00000000000000cc.tmp"))?;
    }
    save(&path, b"second", Some(&id), Some(&policy), |_| true)?;
    for folder in [&dir.0, &policy.dir] {
        assert!(!folder.join(old).exists());
        for name in kept {
            assert!(folder.join(name).exists());
        }
        assert!(folder.join(".kpz-00000000000000aa.tmp").exists());
        assert!(folder.join(".kpz-00000000000000bb.tmp").exists());
        #[cfg(unix)]
        assert!(fs::symlink_metadata(folder.join(".kpz-00000000000000cc.tmp")).is_ok());
    }
    Ok(())
}

/// An interruption can come at any moment, so a backup's name only ever shows a whole file.
#[test]
fn a_backup_gets_its_name_when_complete() -> Test {
    let dir = Folder::new();
    let path = dir.0.join("target");
    let policy = Backups {
        dir: dir.0.join("copies"),
        keep: 2,
    };
    fs::create_dir(&policy.dir)?;
    let big = vec![7; 32 << 20];
    let id = save(&path, &big, None, None, |_| true)?;
    let done = std::sync::atomic::AtomicBool::new(false);
    let sizes = std::thread::scope(|scope| {
        let watcher = scope.spawn(|| {
            let mut sizes = Vec::new();
            while !done.load(std::sync::atomic::Ordering::Relaxed) {
                for entry in fs::read_dir(&policy.dir).into_iter().flatten().flatten() {
                    if entry.file_name().as_encoded_bytes().ends_with(b".bak") {
                        sizes.extend(entry.metadata().map(|m| m.len()));
                    }
                }
            }
            sizes
        });
        let saved = save(&path, b"next", Some(&id), Some(&policy), |_| true);
        done.store(true, std::sync::atomic::Ordering::Relaxed);
        saved.map(|_| watcher.join().unwrap_or_default())
    })?;
    assert!(sizes.iter().all(|n| *n == big.len() as u64));
    Ok(())
}

#[test]
fn empty_backups_take_no_place() -> Test {
    let dir = Folder::new();
    let path = dir.0.join("target");
    let policy = Backups {
        dir: dir.0.join("copies"),
        keep: 2,
    };
    let mut id = save(&path, b"0", None, None, |_| true)?;
    id = save(&path, b"1", Some(&id), Some(&policy), |_| true)?;
    let real = fs::read_dir(&policy.dir)?.next().ok_or("no backup")??.path();
    let name = real.to_string_lossy().replace(".bak", "f.bak");
    fs::write(&name, b"")?;
    save(&path, b"2", Some(&id), Some(&policy), |_| true)?;
    assert_eq!(fs::read(real)?, b"0");
    Ok(())
}

#[cfg(unix)]
#[test]
fn a_new_file_never_has_two_names() -> Test {
    use std::os::unix::fs::MetadataExt;
    let dir = Folder::new();
    let path = dir.0.join("target");
    let id = save_new(&path, b"new", |_| true)?;
    assert_eq!(fs::metadata(&path)?.nlink(), 1);
    assert!(id == identity(&path)?);
    dir.assert_clean()?;
    Ok(())
}

#[cfg(unix)]
#[test]
fn a_save_keeps_the_group() -> Test {
    use std::os::unix::fs::{MetadataExt, PermissionsExt, chown};
    let dir = Folder::new();
    let path = dir.0.join("target");
    let id = save(&path, b"first", None, None, |_| true)?;
    let own = fs::metadata(&path)?.gid();
    // Needs a second group of the user who runs this (any group for root).
    let Some(other) = (0..100).find(|g| *g != own && chown(&path, None, Some(*g)).is_ok()) else {
        eprintln!("skipped: no second group");
        return Ok(());
    };
    fs::set_permissions(&path, fs::Permissions::from_mode(0o660))?;
    save(&path, b"second", Some(&id), None, |_| true)?;
    let meta = fs::metadata(&path)?;
    assert_eq!((meta.gid(), meta.mode() & 0o777), (other, 0o660));
    Ok(())
}

#[cfg(any(target_os = "linux", target_vendor = "apple"))]
#[test]
fn a_save_keeps_extended_attributes() -> Test {
    use rustix::fs::{XattrFlags, getxattr, setxattr};
    let dir = Folder::new();
    let path = dir.0.join("target");
    let id = save(&path, b"first", None, None, |_| true)?;
    if setxattr(&path, "user.kpz-test", b"tag", XattrFlags::empty()).is_err() {
        eprintln!("skipped: no extended attributes here");
        return Ok(());
    }
    #[cfg(target_vendor = "apple")]
    let created = fs::metadata(&path)?.created()?;
    let id = save(&path, b"second", Some(&id), None, |_| true)?;
    let mut value = [0; 8];
    let n = getxattr(&path, "user.kpz-test", &mut value)?;
    assert_eq!(value.get(..n), Some(&b"tag"[..]));
    #[cfg(target_vendor = "apple")]
    assert_eq!(fs::metadata(&path)?.created()?, created);
    assert!(id == identity(&path)?);
    Ok(())
}

/// A program that keeps the file open makes the replacement fail for a moment. When it saved
/// meanwhile, its version stays.
#[cfg(windows)]
#[test]
fn a_program_that_holds_the_file_and_saves_is_not_overwritten() -> Test {
    use std::io::{Seek, Write};
    use std::os::windows::fs::OpenOptionsExt;
    for (writes, own_step) in [(false, false), (true, false), (false, true), (true, true)] {
        let dir = Folder::new();
        let policy = Backups {
            dir: dir.0.join("Backups"),
            keep: 0,
        };
        let path = dir.0.join("target");
        let id = save(&path, b"first", None, None, |_| true)?;
        // Others may read, not replace.
        let mut held = fs::OpenOptions::new().write(true).share_mode(1).open(&path)?;
        let saved = std::thread::scope(|scope| {
            scope.spawn(move || {
                std::thread::sleep(std::time::Duration::from_millis(500));
                if writes {
                    let _ = held.rewind().and_then(|()| held.write_all(b"other"));
                }
            });
            if own_step {
                replace_verified(
                    &path,
                    b"second",
                    &id,
                    &policy,
                    |_| true,
                    |from, to| fs::rename(from, to),
                )
            } else {
                save(&path, b"second", Some(&id), None, |_| true)
            }
        });
        if writes {
            assert!(matches!(saved, Err(StoreError::Changed)));
            assert_eq!(fs::read(&path)?, b"other");
        } else {
            saved?;
            assert_eq!(fs::read(&path)?, b"second");
        }
        dir.assert_clean()?;
    }
    Ok(())
}
