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
