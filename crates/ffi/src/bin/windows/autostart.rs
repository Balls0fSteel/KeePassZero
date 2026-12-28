//! Start with Windows: one value under the user's `Run` key, which starts this program with only
//! the icon beside the clock. The registry is the truth, so nothing about it is in the settings
//! file. Windows keeps its own note of the starts that the user turned off in Windows Settings or
//! in Task Manager; the app reads that note and never changes it.
use super::single::BACKGROUND;
use std::path::{Path, PathBuf};

/// Windows does not start a longer command.
const LONGEST: usize = 260;

/// What the registry says about this program.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum State {
    Off,
    On,
    /// The entry is there, and Windows was told not to use it.
    Disabled,
    /// The entry starts a KeePassZero in another place.
    Other,
    /// The Store edition: Windows ignores such entries of a package.
    Store,
}

/// The command for the program at `program`.
fn command(program: &Path) -> Option<String> {
    let path = program.to_str().filter(|p| !p.contains('"'))?;
    let command = format!("\"{path}\" {BACKGROUND}");
    (command.encode_utf16().count() <= LONGEST).then_some(command)
}

/// The program in a command that this app wrote, or `None` for any other.
fn program_in(command: &str) -> Option<PathBuf> {
    let (path, rest) = command.strip_prefix('"')?.split_once('"')?;
    (rest.trim() == BACKGROUND && !path.is_empty()).then(|| path.into())
}

fn same(a: &Path, b: &Path) -> bool {
    a.to_string_lossy().to_lowercase() == b.to_string_lossy().to_lowercase()
}

/// `approved` is the first byte of the note Windows keeps; an odd one means turned off.
fn state_of(value: Option<&str>, approved: Option<u8>, me: &Path) -> State {
    match value {
        None => State::Off,
        Some(value) if !program_in(value).is_some_and(|p| same(&p, me)) => State::Other,
        Some(_) if approved.is_some_and(|b| b & 1 == 1) => State::Disabled,
        Some(_) => State::On,
    }
}

/// What Settings must do to the entry, from what it found and the two switches: write it, remove
/// it, or nothing. Without the icon there is no start with only the icon.
pub fn wanted(found: State, keep_running: bool, start: bool) -> Option<bool> {
    match (found, keep_running && start) {
        (State::Store, _) => None,
        (State::Off | State::Other, true) => Some(true),
        (State::On, false) => Some(false),
        // Its switch is greyed out, so only the other one speaks.
        (State::Disabled, _) if !keep_running => Some(false),
        _ => None,
    }
}

/// Whether the entry is of this app and its program was moved here: the file it names is gone,
/// and not because a drive is missing.
fn moved(value: &str, me: &Path, there: impl Fn(&Path) -> bool) -> bool {
    let Some(old) = program_in(value) else {
        return false;
    };
    let root = old.ancestors().last().filter(|r| r.has_root());
    !same(&old, me) && !super::settings::is_remote(&old) && root.is_some_and(&there) && !there(&old)
}

pub const NOT_IN_STORE: &str = "Start with Windows: not available in the Microsoft Store version.";
pub const TURNED_OFF: &str =
    "Start with Windows: Windows has turned it off. Turn it on in Windows Settings > Apps > Startup.";

#[cfg(windows)]
pub use win::*;

#[cfg(windows)]
mod win {
    use super::*;
    use crate::{edition, settings};
    use kpz_browser::winpipe::wide;
    use std::ptr::null_mut;
    use windows_sys::Win32::Foundation::{ERROR_FILE_NOT_FOUND, ERROR_PATH_NOT_FOUND, ERROR_SUCCESS};
    use windows_sys::Win32::System::Registry::{
        HKEY_CURRENT_USER, REG_SZ, RRF_RT_REG_BINARY, RRF_RT_REG_SZ, RegDeleteKeyValueW, RegGetValueW,
        RegSetKeyValueW,
    };

    /// Where the entries are. Tests have keys of their own.
    pub struct Keys {
        pub run: String,
        pub approved: String,
    }
    const NAME: &str = "KeePassZero";

    impl Keys {
        fn real() -> Self {
            let root = r"Software\Microsoft\Windows\CurrentVersion";
            Self {
                run: format!(r"{root}\Run"),
                approved: format!(r"{root}\Explorer\StartupApproved\Run"),
            }
        }

        fn value(&self) -> Option<String> {
            // Room for more than a command of ours: a longer one is not ours.
            let mut text = [0u16; 1024];
            let mut size = size_of_val(&text) as u32;
            // SAFETY: names that end in a NUL and a buffer whose size is given; the result ends
            // in a NUL.
            let code = unsafe {
                RegGetValueW(
                    HKEY_CURRENT_USER,
                    wide(&self.run).as_ptr(),
                    wide(NAME).as_ptr(),
                    RRF_RT_REG_SZ,
                    null_mut(),
                    text.as_mut_ptr().cast(),
                    &mut size,
                )
            };
            match code {
                ERROR_SUCCESS => {
                    let end = text.iter().position(|c| *c == 0)?;
                    Some(String::from_utf16_lossy(text.get(..end)?))
                }
                ERROR_FILE_NOT_FOUND | ERROR_PATH_NOT_FOUND => None,
                // Something is there that is not ours to understand.
                _ => Some(String::new()),
            }
        }

        fn note(&self) -> Option<u8> {
            let mut bytes = [0u8; 64];
            let mut size = bytes.len() as u32;
            // SAFETY: as above.
            let code = unsafe {
                RegGetValueW(
                    HKEY_CURRENT_USER,
                    wide(&self.approved).as_ptr(),
                    wide(NAME).as_ptr(),
                    RRF_RT_REG_BINARY,
                    null_mut(),
                    bytes.as_mut_ptr().cast(),
                    &mut size,
                )
            };
            (code == ERROR_SUCCESS && size > 0).then(|| bytes.first().copied())?
        }

        pub fn state(&self, me: &Path) -> State {
            state_of(self.value().as_deref(), self.note(), me)
        }

        pub fn write(&self, me: &Path) -> Result<(), &'static str> {
            let command = command(me).ok_or(
                "KeePassZero cannot start with Windows from this folder: its path is too long. Everything else was saved.",
            )?;
            let text = wide(&command);
            // SAFETY: names and a text that end in a NUL, and the text's length in bytes.
            let code = unsafe {
                RegSetKeyValueW(
                    HKEY_CURRENT_USER,
                    wide(&self.run).as_ptr(),
                    wide(NAME).as_ptr(),
                    REG_SZ,
                    text.as_ptr().cast(),
                    size_of_val(text.as_slice()) as u32,
                )
            };
            (code == ERROR_SUCCESS).then_some(()).ok_or(FAILED)
        }

        pub fn remove(&self) -> Result<(), &'static str> {
            // SAFETY: names that end in a NUL.
            let code = unsafe {
                RegDeleteKeyValueW(HKEY_CURRENT_USER, wide(&self.run).as_ptr(), wide(NAME).as_ptr())
            };
            matches!(code, ERROR_SUCCESS | ERROR_FILE_NOT_FOUND | ERROR_PATH_NOT_FOUND)
                .then_some(())
                .ok_or(FAILED)
        }

        /// The program was moved: its entry follows.
        pub fn repair(&self, me: &Path) {
            if self.value().is_some_and(|v| moved(&v, me, Path::exists)) {
                let _ = self.write(me);
            }
        }

        /// The program at `me` is being removed.
        pub fn retire(&self, me: &Path) {
            if matches!(self.state(me), State::On | State::Disabled) {
                let _ = self.remove();
            }
        }
    }
    const FAILED: &str = "The start with Windows could not be changed. Everything else was saved.";

    fn me() -> Option<PathBuf> {
        std::env::current_exe().ok()
    }

    /// What Settings shows.
    pub fn state() -> State {
        if edition::packaged() {
            return State::Store;
        }
        // Tests never look at the entry of an installed copy.
        #[cfg(test)]
        return super::tests::FOUND.get();
        #[cfg(not(test))]
        me().map_or(State::Off, |me| Keys::real().state(&me))
    }

    /// Do what [`wanted`] said.
    pub fn follow(wanted: Option<bool>) -> Result<(), &'static str> {
        #[cfg(test)]
        {
            super::tests::ASKED.set(wanted);
            Ok(())
        }
        #[cfg(not(test))]
        {
            let keys = Keys::real();
            match (wanted, me()) {
                (Some(true), Some(me)) => {
                    keys.write(&me)?;
                    // The note of an earlier entry still counts.
                    if keys.state(&me) == State::Disabled {
                        return Err(TURNED_OFF);
                    }
                    Ok(())
                }
                (Some(true), None) => Err(FAILED),
                (Some(false), _) => keys.remove(),
                (None, _) => Ok(()),
            }
        }
    }

    /// At a start by the user. Only a user who wants the icon wants this start, too.
    pub fn repair() {
        if !edition::packaged()
            && settings::current().keep_running
            && let Some(me) = me()
        {
            Keys::real().repair(&me);
        }
    }

    /// The uninstaller asks for this. `program` is what it removes.
    pub fn unregister(program: &Path) {
        Keys::real().retire(program);
    }
}

#[cfg(test)]
pub mod tests {
    use super::*;

    #[cfg(windows)]
    thread_local! {
        /// What the registry says in this test, and what Settings asked for.
        pub static FOUND: std::cell::Cell<State> = const { std::cell::Cell::new(State::Off) };
        pub static ASKED: std::cell::Cell<Option<bool>> = const { std::cell::Cell::new(None) };
    }

    const HERE: &str = r"C:\Apps\Key Pass\KeePassZero.exe";

    #[test]
    fn a_command_is_quoted_and_only_ours_is_read() {
        let made = command(Path::new(HERE)).unwrap_or_default();
        assert_eq!(made, format!("\"{HERE}\" --background"));
        assert_eq!(program_in(&made), Some(HERE.into()));
        for other in [
            HERE,
            "",
            "\"\" --background",
            "\"C:\\a.exe\"",
            "\"C:\\a.exe\" --other",
            "\"C:\\a.exe",
        ] {
            assert_eq!(program_in(other), None, "{other}");
        }
        assert!(command(Path::new(&"a".repeat(300))).is_none());
        assert!(command(Path::new("a\"b.exe")).is_none());
    }

    #[test]
    fn the_registry_says_what_settings_shows() {
        let me = Path::new(HERE);
        let ours = command(me);
        let ours = ours.as_deref();
        assert_eq!(state_of(None, None, me), State::Off);
        // The note about an entry that is gone says nothing.
        assert_eq!(state_of(None, Some(3), me), State::Off);
        assert_eq!(state_of(ours, None, me), State::On);
        assert_eq!(state_of(ours, Some(2), me), State::On);
        assert_eq!(state_of(ours, Some(3), me), State::Disabled);
        assert_eq!(state_of(ours, None, Path::new(&HERE.to_uppercase())), State::On);
        assert_eq!(
            state_of(ours, None, Path::new(r"D:\KeePassZero.exe")),
            State::Other
        );
        assert_eq!(state_of(Some("notepad"), None, me), State::Other);
    }

    #[test]
    fn the_two_switches_decide_together() {
        use State::*;
        assert_eq!(wanted(Off, true, true), Some(true));
        assert_eq!(wanted(Other, true, true), Some(true), "this copy takes over");
        assert_eq!(wanted(On, true, true), None);
        assert_eq!(wanted(On, true, false), Some(false));
        for found in [On, Disabled] {
            assert_eq!(
                wanted(found, false, true),
                Some(false),
                "no icon, no hidden start"
            );
        }
        assert_eq!(
            wanted(Disabled, true, false),
            None,
            "Windows Settings has the word"
        );
        for found in [Off, Other] {
            assert_eq!(wanted(found, false, false), None, "not ours to remove");
            assert_eq!(wanted(found, false, true), None);
        }
        assert_eq!(wanted(Store, true, true), None);
    }

    #[test]
    fn only_an_entry_of_ours_whose_file_is_gone_follows_a_move() {
        let ours = r#""C:\Old\KeePassZero.exe" --background"#;
        let me = Path::new(HERE);
        // Paths of Windows have a root only on Windows.
        let drive = |p: &Path| p.to_string_lossy() == r"C:\";
        if cfg!(windows) {
            assert!(moved(ours, me, drive));
        }
        assert!(!moved(ours, me, |_| true), "the other copy is still there");
        assert!(!moved(ours, me, |_| false), "its drive is missing");
        assert!(!moved(r#""C:\Old\x.exe" --other"#, me, drive));
        assert!(!moved(r#""\\pc\x\KeePassZero.exe" --background"#, me, |_| false));
        assert!(!moved(&command(me).unwrap_or_default(), me, drive));
    }

    #[cfg(windows)]
    #[test]
    fn the_entry_is_written_moved_and_removed_and_others_stay() {
        use kpz_browser::winpipe::wide;
        use windows_sys::Win32::System::Registry::{
            HKEY_CURRENT_USER, REG_BINARY, RegDeleteTreeW, RegSetKeyValueW,
        };
        let root = format!(r"Software\KpzTest\{}-start", std::process::id());
        let keys = Keys {
            run: format!(r"{root}\Run"),
            approved: format!(r"{root}\Approved"),
        };
        let gone = std::env::temp_dir().join(format!("kpz-gone-{}.exe", std::process::id()));
        let me = Path::new(HERE);
        assert_eq!(keys.state(me), State::Off);
        keys.repair(me);
        assert_eq!(keys.state(me), State::Off, "a repair never turns it on");
        assert!(keys.write(&gone).is_ok());
        assert_eq!(keys.state(&gone), State::On);
        assert_eq!(keys.state(me), State::Other);
        keys.retire(me);
        assert_eq!(keys.state(&gone), State::On, "another copy's entry stays");
        keys.repair(me);
        assert_eq!(keys.state(me), State::On, "the file it named is gone");
        // Windows' note: 3 is off, 2 is on.
        for (byte, state) in [(3u8, State::Disabled), (2, State::On)] {
            let note = [byte, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0];
            // SAFETY: names that end in a NUL and a buffer with its size.
            unsafe {
                RegSetKeyValueW(
                    HKEY_CURRENT_USER,
                    wide(&keys.approved).as_ptr(),
                    wide("KeePassZero").as_ptr(),
                    REG_BINARY,
                    note.as_ptr().cast(),
                    12,
                );
            }
            assert_eq!(keys.state(me), state);
        }
        keys.retire(me);
        assert_eq!(keys.state(me), State::Off);
        assert!(keys.remove().is_ok(), "nothing to remove is fine");
        // SAFETY: the key of this test.
        unsafe { RegDeleteTreeW(HKEY_CURRENT_USER, wide(&root).as_ptr()) };
    }
}
