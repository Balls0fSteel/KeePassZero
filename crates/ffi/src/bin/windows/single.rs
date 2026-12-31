//! One program: a second start of the same program file, in the same logon session, hands its
//! request to the one that runs and ends.
//!
//! A named mutex says who is the one, and a hidden window of that one (`away.rs`) takes the
//! request. Both have the same name, made from the logon session and the path of the program: a
//! copy in another folder, one that runs as administrator and one of another user are other
//! programs. What is handed over is what a double click can ask for, a path or nothing, and the
//! receiver checks it like the argument of its own command line. No secret goes this way.
use super::settings;
use sha2::{Digest, Sha256};
use std::path::{Path, PathBuf};
use std::time::Duration;

/// The argument of a start with only the icon beside the clock (see `autostart.rs`).
pub const BACKGROUND: &str = "--background";
/// How long a start tries to reach the one that runs before it goes on by itself.
#[cfg(windows)]
const PATIENCE: Duration = Duration::from_secs(6);
/// The longest path Windows knows.
const LONGEST: usize = 32767;
/// Marks a message as ours.
pub const MARK: usize = 0x4B50_5A31;

/// The first word of a message.
const SHOW: u16 = 1;
const FILE: u16 = 2;
const STAY: u16 = 3;

/// What a start asks for.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Ask {
    /// A window.
    Show,
    /// This database. The text of a path, not checked yet.
    File(Vec<u16>),
    /// Nothing to see: a start with only the icon.
    Stay,
}

/// What the running program answers.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(usize)]
pub enum Answer {
    Taken = 1,
    /// It is ending: wait for that, then start.
    Ending = 2,
    /// It closes for an update and comes back by itself. A new start would keep the setup
    /// program from replacing the file.
    Updating = 3,
}

impl Answer {
    fn read(value: usize) -> Option<Self> {
        [Self::Taken, Self::Ending, Self::Updating]
            .into_iter()
            .find(|a| *a as usize == value)
    }
}

impl Ask {
    fn write(&self) -> Vec<u16> {
        match self {
            Self::Show => vec![SHOW],
            Self::Stay => vec![STAY],
            Self::File(path) => std::iter::once(FILE).chain(path.iter().copied()).collect(),
        }
    }

    /// What came from another process. Anything that is not exactly a request is `None`.
    pub fn read(words: &[u16]) -> Option<Self> {
        match words {
            [SHOW] => Some(Self::Show),
            [STAY] => Some(Self::Stay),
            [FILE, path @ ..] if !path.is_empty() && path.len() <= LONGEST && !path.contains(&0) => {
                Some(Self::File(path.to_vec()))
            }
            _ => None,
        }
    }
}

/// The name of the program at `path` in the logon session `session`.
fn name_of(session: u64, path: &str) -> String {
    let mut hash = Sha256::new();
    hash.update(session.to_le_bytes());
    hash.update(path.to_lowercase().as_bytes());
    let hash = hash.finalize();
    let hex: String = hash.iter().take(16).map(|b| format!("{b:02x}")).collect();
    format!("VaultBadger-{hex}")
}

/// The database a start was given: a KDBX file that is there, on this PC. A network location is
/// never contacted because of an argument. Else what to tell the user.
pub fn database(path: &Path) -> Result<PathBuf, &'static str> {
    if !path
        .extension()
        .is_some_and(|ext| ext.eq_ignore_ascii_case("kdbx"))
    {
        return Err(NOT_A_DATABASE);
    }
    if settings::is_remote(path) {
        return Err(REMOTE);
    }
    let path = std::path::absolute(path).map_err(|_| NOT_FOUND)?;
    if settings::is_remote(&path) {
        return Err(REMOTE);
    }
    settings::files_within(vec![path], Duration::from_secs(2))
        .pop()
        .ok_or(NOT_FOUND)
}
const NOT_A_DATABASE: &str = "That is not a .kdbx file. Use Open to select a KeePass database.";
const NOT_FOUND: &str = "The database file was not found. Use Open to select it.";
const REMOTE: &str = "That database is on a network location. Use Open to select it.";

#[cfg(windows)]
pub use win::*;

#[cfg(windows)]
mod win {
    use super::*;
    use kpz_browser::winpipe::{string_from_wide, wide};
    use std::ffi::{OsStr, OsString};
    use std::os::windows::ffi::{OsStrExt, OsStringExt};
    use std::ptr::{null, null_mut};
    use std::time::Instant;
    use windows_sys::Win32::Foundation::*;
    use windows_sys::Win32::Security::{GetTokenInformation, TOKEN_QUERY, TOKEN_STATISTICS, TokenStatistics};
    use windows_sys::Win32::System::DataExchange::COPYDATASTRUCT;
    use windows_sys::Win32::System::Threading::*;
    use windows_sys::Win32::UI::WindowsAndMessaging::*;
    use windows_sys::core::{PCWSTR, w};

    /// The class of the hidden window. Its title is the name of the program.
    pub const CLASS: PCWSTR = w!("VaultBadgerHost");

    impl Ask {
        /// From the argument of this start. A path counts from this program's folder, so it is
        /// made whole here.
        pub fn from_argument(argument: Option<&OsStr>) -> Self {
            match argument {
                None => Self::Show,
                Some(a) if a.is_empty() => Self::Show,
                Some(a) if a == BACKGROUND => Self::Stay,
                Some(a) => {
                    let whole = std::path::absolute(a).map_or_else(|_| a.to_owned(), PathBuf::into_os_string);
                    Self::File(whole.encode_wide().collect())
                }
            }
        }

        pub fn path(&self) -> Option<PathBuf> {
            match self {
                Self::File(path) => Some(OsString::from_wide(path).into()),
                _ => None,
            }
        }
    }

    /// What a claim found.
    pub enum Claim {
        /// This is the program, under this name; or, without one, a program beside one that
        /// does not answer.
        Run(Option<String>),
        /// The one that runs has the request: this one ends.
        Handed,
    }

    /// Become the one program, or hand `ask` to it.
    pub fn claim(ask: &Ask) -> Claim {
        match name() {
            Some(name) => claim_as(name, ask, PATIENCE),
            None => Claim::Run(None),
        }
    }

    /// The mutex is held until the process ends: only then can another one take the place, and
    /// the setup program the file.
    pub fn claim_as(name: String, ask: &Ask, patience: Duration) -> Claim {
        let mutex = wide(&format!("Local\\{name}"));
        // SAFETY: a name that ends in a NUL. The handle stays open for the life of the process.
        let mutex = unsafe { CreateMutexW(null(), 0, mutex.as_ptr()) };
        if mutex.is_null() {
            return Claim::Run(None);
        }
        let end = Instant::now() + patience;
        let mut pause = 0;
        loop {
            // SAFETY: the handle from above.
            match unsafe { WaitForSingleObject(mutex, pause) } {
                WAIT_OBJECT_0 | WAIT_ABANDONED => return Claim::Run(Some(name)),
                WAIT_TIMEOUT => {}
                _ => return Claim::Run(None),
            }
            let left = end.saturating_duration_since(Instant::now());
            if left.is_zero() {
                return Claim::Run(None);
            }
            if let Some(Answer::Taken | Answer::Updating) = hand_over(&name, ask, left) {
                return Claim::Handed;
            }
            pause = 100;
        }
    }

    /// Send `ask` to the window of the program called `name`.
    pub fn hand_over(name: &str, ask: &Ask, limit: Duration) -> Option<Answer> {
        let title = wide(name);
        let words = ask.write();
        let data = COPYDATASTRUCT {
            dwData: MARK,
            cbData: u32::try_from(size_of_val(words.as_slice())).ok()?,
            lpData: words.as_ptr().cast_mut().cast(),
        };
        // SAFETY: names that end in a NUL, and data that outlives the message, which Windows
        // copies into the other process.
        unsafe {
            let window = FindWindowW(CLASS, title.as_ptr());
            if window.is_null() {
                return None;
            }
            let mut process = 0;
            GetWindowThreadProcessId(window, &mut process);
            // Any program can give a window this name.
            if !same_program(process) {
                return None;
            }
            // The user started this one, so it may pass on the right to come to the front.
            AllowSetForegroundWindow(process);
            let mut answer = 0usize;
            let sent = SendMessageTimeoutW(
                window,
                WM_COPYDATA,
                0,
                (&raw const data) as LPARAM,
                SMTO_ABORTIFHUNG,
                u32::try_from(limit.as_millis()).unwrap_or(u32::MAX),
                &mut answer,
            );
            if sent == 0 { None } else { Answer::read(answer) }
        }
    }

    /// The request in a `WM_COPYDATA`.
    ///
    /// # Safety
    /// `lp` is the parameter of the `WM_COPYDATA` that is being handled.
    pub unsafe fn received(lp: LPARAM) -> Option<Ask> {
        // SAFETY: Windows passes a valid structure, and `cbData` readable bytes, for the length
        // of this message.
        unsafe {
            let data = (lp as *const COPYDATASTRUCT).as_ref()?;
            let bytes = data.cbData as usize;
            if data.dwData != MARK
                || data.lpData.is_null()
                || !bytes.is_multiple_of(2)
                || bytes > 2 * (LONGEST + 1)
            {
                return None;
            }
            let bytes = std::slice::from_raw_parts(data.lpData.cast::<u8>(), bytes);
            let words: Vec<u16> = bytes
                .as_chunks()
                .0
                .iter()
                .copied()
                .map(u16::from_ne_bytes)
                .collect();
            Ask::read(&words)
        }
    }

    fn name() -> Option<String> {
        let me = std::env::current_exe().ok()?;
        let me = std::fs::canonicalize(&me).unwrap_or(me);
        Some(name_of(logon_session()?, &me.to_string_lossy()))
    }

    /// The number of this logon. A program run as administrator has another one.
    fn logon_session() -> Option<u64> {
        // SAFETY: a token that is closed here, and a buffer whose size is given.
        unsafe {
            let mut token: HANDLE = null_mut();
            if OpenProcessToken(GetCurrentProcess(), TOKEN_QUERY, &mut token) == 0 {
                return None;
            }
            let mut about = TOKEN_STATISTICS::default();
            let mut length = 0;
            let size = size_of::<TOKEN_STATISTICS>() as u32;
            let read =
                GetTokenInformation(token, TokenStatistics, (&raw mut about).cast(), size, &mut length);
            CloseHandle(token);
            let id = about.AuthenticationId;
            (read != 0).then(|| (id.HighPart as u32 as u64) << 32 | u64::from(id.LowPart))
        }
    }

    /// Whether the process runs from the same file as this one. Windows is asked about both in
    /// the same way: the path that a start was given can lead through a link or a short name.
    pub fn same_program(process: u32) -> bool {
        same_file(process) == Some(true)
    }

    /// The same, or `None` when Windows does not say: a process of another user.
    pub fn same_file(process: u32) -> Option<bool> {
        let (me, other) = file_of(std::process::id()).zip(file_of(process))?;
        Some(me.eq_ignore_ascii_case(other))
    }

    /// The file a process runs from.
    fn file_of(process: u32) -> Option<OsString> {
        // SAFETY: a handle that is closed here, and a buffer whose size is given.
        unsafe {
            let process = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, process);
            if process.is_null() {
                return None;
            }
            let mut path = vec![0u16; 32768];
            // The last unit stays a NUL.
            let mut length = path.len() as u32 - 1;
            let read = QueryFullProcessImageNameW(process, 0, path.as_mut_ptr(), &mut length) != 0;
            CloseHandle(process);
            read.then(|| string_from_wide(path.as_ptr()).into())
        }
    }
}

#[cfg(test)]
pub mod tests {
    use super::*;

    /// A second start that asks the program called `name`.
    #[cfg(windows)]
    pub fn send_to(name: &str, ask: &Ask) -> Option<Answer> {
        hand_over(name, ask, Duration::from_secs(10))
    }

    #[test]
    fn a_message_is_read_as_it_was_written_and_nothing_else_is_taken() {
        let path: Vec<u16> = r"C:\Döner\測試.kdbx".encode_utf16().collect();
        for ask in [Ask::Show, Ask::Stay, Ask::File(path.clone())] {
            assert_eq!(Ask::read(&ask.write()), Some(ask));
        }
        let with = |tail: &[u16]| [&[FILE], tail].concat();
        for bad in [
            vec![],
            vec![0],
            vec![9],
            vec![SHOW, 1],
            vec![STAY, 1],
            with(&[]),
            with(&[65, 0, 66]),
            with(&vec![65; LONGEST + 1]),
        ] {
            assert_eq!(Ask::read(&bad), None);
        }
        assert!(Ask::read(&with(&vec![65; LONGEST])).is_some());
        assert_eq!(Answer::read(Answer::Updating as usize), Some(Answer::Updating));
        assert_eq!(Answer::read(0), None);
        assert_eq!(Answer::read(4), None);
    }

    #[test]
    fn a_name_belongs_to_one_logon_and_one_file_and_tells_neither() {
        let name = name_of(7, r"C:\Apps\VaultBadger.exe");
        assert_eq!(name, name_of(7, r"c:\apps\VAULTBADGER.EXE"));
        assert_ne!(name, name_of(8, r"C:\Apps\VaultBadger.exe"));
        assert_ne!(name, name_of(7, r"C:\Other\VaultBadger.exe"));
        assert!(!name.contains("Apps") && !name.contains('\\') && name.len() < 100);
    }

    #[test]
    fn only_a_local_database_that_is_there_is_opened() -> Result<(), Box<dyn std::error::Error>> {
        let mut nonce = [0u8; 8];
        getrandom::fill(&mut nonce).map_err(|_| "randomness")?;
        let dir = std::env::temp_dir().join(format!("kpz-single-{:016x}", u64::from_be_bytes(nonce)));
        std::fs::create_dir(&dir)?;
        let (good, text) = (dir.join("a.KDBX"), dir.join("a.txt"));
        std::fs::write(&good, b"x")?;
        std::fs::write(&text, b"x")?;
        let found = [
            database(&good),
            database(&text),
            database(&dir.join("missing.kdbx")),
            database(Path::new(r"\\server\share\a.kdbx")),
            database(&dir),
        ];
        std::fs::remove_dir_all(&dir)?;
        assert_eq!(
            found,
            [
                Ok(good),
                Err(NOT_A_DATABASE),
                Err(NOT_FOUND),
                Err(REMOTE),
                Err(NOT_A_DATABASE)
            ]
        );
        Ok(())
    }

    /// Starts are threads here: a mutex belongs to one, as it does to a process. Nothing uses the
    /// name of the program itself, so an installed copy never notices.
    #[cfg(windows)]
    #[test]
    fn two_starts_at_once_give_one_program_and_the_next_one_follows_its_end() {
        use std::sync::{Arc, Barrier, mpsc};
        let name = format!("VaultBadger-test-{}", std::process::id());
        let short = Duration::from_millis(300);
        let gate = Arc::new(Barrier::new(2));
        let (tx, rx) = mpsc::channel();
        let starts: Vec<_> = (0..2)
            .map(|_| {
                let (gate, tx, name) = (gate.clone(), tx.clone(), name.clone());
                std::thread::spawn(move || {
                    gate.wait();
                    let first = matches!(claim_as(name, &Ask::Show, short), Claim::Run(Some(_)));
                    let _ = tx.send(first);
                    // Hold it until both have said what they are.
                    gate.wait();
                })
            })
            .collect();
        let said: Vec<bool> = rx.iter().take(2).collect();
        assert_eq!(said.iter().filter(|first| **first).count(), 1);
        for start in starts {
            assert!(start.join().is_ok());
        }
        // The one is gone: the next start takes its place.
        assert!(matches!(claim_as(name, &Ask::Show, short), Claim::Run(Some(_))));
    }

    #[cfg(windows)]
    #[test]
    fn the_argument_of_a_start_is_a_whole_path() {
        use std::ffi::OsStr;
        assert_eq!(Ask::from_argument(None), Ask::Show);
        assert_eq!(Ask::from_argument(Some(OsStr::new(""))), Ask::Show);
        assert_eq!(Ask::from_argument(Some(OsStr::new(BACKGROUND))), Ask::Stay);
        let path = Ask::from_argument(Some(OsStr::new("a.kdbx"))).path();
        assert!(path.is_some_and(|p| p.is_absolute() && p.ends_with("a.kdbx")));
        assert!(same_program(std::process::id()));
        assert!(!same_program(4));
    }

    /// Started through a link to its folder, a program is still the same one.
    #[cfg(windows)]
    #[test]
    fn a_start_through_a_link_is_the_same_program() -> Result<(), Box<dyn std::error::Error>> {
        const ASKED: &str = "KPZ_TEST_SAME_PROGRAM";
        if let Ok(parent) = std::env::var(ASKED) {
            assert!(same_program(parent.parse()?));
            return Ok(());
        }
        let me = std::env::current_exe()?;
        let link = std::env::temp_dir().join(format!("kpz-link-{}", std::process::id()));
        let made = std::process::Command::new("cmd")
            .args(["/c", "mklink", "/J"])
            .arg(&link)
            .arg(me.parent().ok_or("no folder")?)
            .output()?;
        assert!(made.status.success());
        let child = std::process::Command::new(link.join(me.file_name().ok_or("no name")?))
            .args([
                "--exact",
                "single::tests::a_start_through_a_link_is_the_same_program",
            ])
            .env(ASKED, std::process::id().to_string())
            .output();
        // Only the link goes, not what it leads to.
        std::fs::remove_dir(&link)?;
        let child = child?;
        assert!(child.status.success() && String::from_utf8_lossy(&child.stdout).contains("1 passed"));
        Ok(())
    }
}
