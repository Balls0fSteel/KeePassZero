//! Which window holds which database file. No Win32 here: a window is
//! any `Copy` id, so the rules can be tested without a desktop.
//!
//! Two paths name the same database when the file system says they are one
//! file (volume and file index), so links, case and spellings do not matter.
//! Files are compared when asked, never cached: a save can replace the file
//! and give it a new index. When either side cannot be opened (or the file system gives no
//! id), the paths are made canonical where they can be and compared as text without regard
//! to case.
use super::attachments::file_id;
use std::path::{Path, PathBuf};

pub struct Registry<Id: Copy + PartialEq> {
    entries: Vec<(Id, Option<PathBuf>)>,
}

impl<Id: Copy + PartialEq> Default for Registry<Id> {
    fn default() -> Self {
        Self { entries: Vec::new() }
    }
}

fn same_file(a: &Path, b: &Path) -> bool {
    match (file_id(a), file_id(b)) {
        (Some(x), Some(y)) => x == y,
        _ => text_key(a) == text_key(b),
    }
}

/// The path as text for the fallback: canonical when the file system can say (so `..`, links
/// and short names are resolved), else as given; without regard to case.
fn text_key(path: &Path) -> String {
    let canonical = std::fs::canonicalize(path).unwrap_or_else(|_| path.to_path_buf());
    canonical.to_string_lossy().to_lowercase()
}

impl<Id: Copy + PartialEq> Registry<Id> {
    pub fn add(&mut self, id: Id) {
        if !self.entries.iter().any(|(i, _)| *i == id) {
            self.entries.push((id, None));
        }
    }

    pub fn remove(&mut self, id: Id) {
        self.entries.retain(|(i, _)| *i != id);
    }

    /// The database this window has chosen (open or locked); `None` clears it.
    pub fn set_path(&mut self, id: Id, path: Option<&Path>) {
        if let Some((_, slot)) = self.entries.iter_mut().find(|(i, _)| *i == id) {
            *slot = path.map(Path::to_path_buf);
        }
    }

    /// Another window that holds the same file as `path`, if any.
    pub fn holder(&self, path: &Path, except: Id) -> Option<Id> {
        self.entries
            .iter()
            .find(|(i, held)| *i != except && held.as_deref().is_some_and(|h| same_file(h, path)))
            .map(|(i, _)| *i)
    }

    /// The databases the windows hold, in the order the windows were added.
    pub fn paths(&self) -> Vec<PathBuf> {
        self.entries.iter().filter_map(|(_, p)| p.clone()).collect()
    }

    /// How many windows are registered.
    pub fn count(&self) -> usize {
        self.entries.len()
    }

    #[cfg(test)]
    pub fn len(&self) -> usize {
        self.entries.len()
    }
}

pub const ALREADY_OPEN: &str = "That database is already open in another window. Showing that window.";

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    type Test = Result<(), Box<dyn std::error::Error>>;

    struct Dir(PathBuf);
    impl Drop for Dir {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }
    fn dir() -> Result<Dir, Box<dyn std::error::Error>> {
        let mut nonce = [0u8; 8];
        getrandom::fill(&mut nonce).map_err(|_| "randomness")?;
        let path = std::env::temp_dir().join(format!("kpz-inst-{:016x}", u64::from_be_bytes(nonce)));
        fs::create_dir(&path)?;
        Ok(Dir(path))
    }

    #[test]
    fn same_file_under_another_name_is_the_same_database() -> Test {
        let d = dir()?;
        let a = d.0.join("a.kdbx");
        fs::write(&a, b"x")?;
        let link = d.0.join("link.kdbx");
        fs::hard_link(&a, &link)?;
        let other = d.0.join("b.kdbx");
        fs::write(&other, b"x")?;
        let mut reg = Registry::<u32>::default();
        reg.add(1);
        reg.add(2);
        reg.add(2);
        assert_eq!(reg.len(), 2);
        reg.set_path(1, Some(&a));
        assert_eq!(reg.holder(&link, 2), Some(1));
        assert_eq!(reg.holder(&a, 1), None, "a window never conflicts with itself");
        assert_eq!(reg.holder(&other, 2), None);
        reg.set_path(2, Some(&other));
        assert_eq!(reg.holder(&a, 2), Some(1));
        assert_eq!(reg.holder(&other, 1), Some(2));
        Ok(())
    }

    #[test]
    fn a_replaced_file_is_still_found_and_removal_frees_it() -> Test {
        let d = dir()?;
        let a = d.0.join("a.kdbx");
        fs::write(&a, b"one")?;
        let mut reg = Registry::<u32>::default();
        reg.add(1);
        reg.add(2);
        reg.set_path(1, Some(&a));
        // A save replaces the file: its index may change, the name stays.
        let temp = d.0.join("new");
        fs::write(&temp, b"two")?;
        fs::rename(&temp, &a)?;
        assert_eq!(reg.holder(&a, 2), Some(1));
        reg.set_path(1, None);
        assert_eq!(reg.holder(&a, 2), None);
        reg.set_path(1, Some(&a));
        reg.remove(1);
        assert_eq!(reg.holder(&a, 2), None);
        Ok(())
    }

    #[test]
    fn an_unknown_id_is_never_the_same_and_spellings_of_one_file_agree() -> Test {
        let d = dir()?;
        let a = d.0.join("a.kdbx");
        fs::write(&a, b"x")?;
        let sub = d.0.join("sub");
        fs::create_dir(&sub)?;
        let dotted = sub.join("..").join("a.kdbx");
        assert_eq!(file_id(&a), file_id(&dotted));
        assert!(file_id(&a).is_some_and(|(_, id)| id != 0));
        assert!(file_id(&d.0.join("missing.kdbx")).is_none());
        assert!(same_file(&a, &dotted));
        // The text fallback resolves what it can: a spelling with `..` of a file that exists.
        assert_eq!(text_key(&a), text_key(&dotted));
        Ok(())
    }

    #[test]
    fn paths_follow_windows_in_order_and_skip_empty_ones() {
        let mut reg = Registry::<u32>::default();
        reg.add(1);
        reg.add(2);
        reg.add(3);
        reg.set_path(1, Some(Path::new("/x/a.kdbx")));
        reg.set_path(3, Some(Path::new("/x/c.kdbx")));
        assert_eq!(reg.count(), 3);
        assert_eq!(
            reg.paths(),
            [PathBuf::from("/x/a.kdbx"), PathBuf::from("/x/c.kdbx")]
        );
        reg.remove(1);
        assert_eq!(reg.paths(), [PathBuf::from("/x/c.kdbx")]);
    }

    #[test]
    fn missing_files_fall_back_to_text_without_case() {
        let mut reg = Registry::<u32>::default();
        reg.add(1);
        reg.add(2);
        reg.set_path(1, Some(Path::new("/nowhere/Vault.kdbx")));
        assert_eq!(reg.holder(Path::new("/nowhere/vault.kdbx"), 2), Some(1));
        assert_eq!(reg.holder(Path::new("/nowhere/other.kdbx"), 2), None);
    }
}
