//! Updates as the app sees them (D46). The app opens no connection and never links the code that
//! does: an installation has `keepasszero-updater.exe` beside it, which the app starts for a check
//! or a download and whose words it reads. What the window asks and shows is in `ui.rs`.
//!
//! The portable download and the Store package have no updater, so they never look for updates.
use super::{edition, settings};
use std::cell::RefCell;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, mpsc};
use std::time::{Duration, Instant};

/// This version. The updater beside it has the same.
pub const VERSION: &str = env!("CARGO_PKG_VERSION");
/// Where a version can be had by hand.
pub const DOWNLOADS: &str = "https://balls0fsteel.github.io/KeePassZero/download.html";
const UPDATER: &str = "keepasszero-updater.exe";
/// The time between two checks, and before the next one when there was no connection.
const DAY: u64 = 24 * 60 * 60;
const AGAIN: u64 = 60 * 60;
/// The app starts and unlocks first.
const SETTLE: Duration = Duration::from_secs(30);

/// How this copy gets a new version.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Way {
    /// By its updater, which the setup program put beside it.
    Own,
    /// From the download page.
    ByHand,
    /// Through the Microsoft Store.
    Store,
}

pub fn way() -> Way {
    #[cfg(test)]
    if let Some(way) = tests::WAY.get() {
        return way;
    }
    if edition::packaged() {
        Way::Store
    } else if updater().is_some_and(|p| p.is_file()) {
        Way::Own
    } else {
        Way::ByHand
    }
}

fn updater() -> Option<PathBuf> {
    Some(std::env::current_exe().ok()?.with_file_name(UPDATER))
}

/// A line of the updater.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Said {
    Newer(String),
    Current,
    /// So many of a hundred parts are there.
    Progress(u8),
    Ready(String),
    /// A sentence for the user, and whether there was no connection.
    Failed(&'static str, bool),
}

/// Only what looks like a version is shown or kept.
fn version(text: &str) -> Option<String> {
    let good = text.len() <= 32
        && text.starts_with(|c: char| c.is_ascii_digit())
        && text
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '-'));
    good.then(|| text.to_owned())
}

fn read(line: &str) -> Option<Said> {
    let mut words = line.split_whitespace();
    Some(match (words.next()?, words.next(), words.next()) {
        ("newer", Some(v), None) => Said::Newer(version(v)?),
        ("ready", Some(v), None) => Said::Ready(version(v)?),
        ("current", None, None) => Said::Current,
        ("progress", Some(got), Some(all)) => {
            let (got, all): (u64, u64) = (got.parse().ok()?, all.parse().ok()?);
            let part = got.checked_mul(100)?.checked_div(all)?.min(100);
            Said::Progress(u8::try_from(part).ok()?)
        }
        ("failed", Some(word), None) => failure(word),
        _ => return None,
    })
}

/// What stopped the updater, for the words of `Problem` in `crates/update/src/windows/mod.rs`.
fn failure(word: &str) -> Said {
    let text = match word {
        "offline" => "The KeePassZero website could not be reached. Check the connection and try again.",
        "server" => "The KeePassZero website did not answer as expected. Try again later.",
        "list" => {
            "The list of versions on the website is not signed as it must be, so it was not used. Try again later."
        }
        "file" => "The downloaded update is not the file the website vouches for. It was deleted.",
        "disk" => "The update could not be stored on this PC. Check the free space and try again.",
        "nothing" => "There is no newer version any more.",
        "not-installed" | "no-key" => {
            "This copy cannot update itself. Get the new version from the download page."
        }
        _ => BROKEN,
    };
    Said::Failed(text, word == "offline")
}
const BROKEN: &str = "The updater did not work. Get the new version from the download page.";

/// A running updater. Dropping it ends the program.
pub struct Job {
    lines: mpsc::Receiver<Said>,
    child: Arc<Mutex<Option<std::process::Child>>>,
}

impl Job {
    /// Start `keepasszero-updater <command>` and read what it says on a thread.
    pub fn start(command: &'static str) -> Self {
        let (tx, lines) = mpsc::channel();
        let child = Arc::new(Mutex::new(None));
        #[cfg(test)]
        if let Some(said) = tests::script(command) {
            for line in said {
                let _ = tx.send(line);
            }
            return Self { lines, child };
        }
        let held = child.clone();
        let _ = std::thread::Builder::new()
            .name("updater".into())
            .spawn(move || run(command, &held, &tx));
        Self { lines, child }
    }

    /// The next thing it said; when it ended without a last word, that it did not work.
    pub fn poll(&self) -> Option<Said> {
        match self.lines.try_recv() {
            Ok(said) => Some(said),
            Err(mpsc::TryRecvError::Empty) => None,
            Err(mpsc::TryRecvError::Disconnected) => Some(Said::Failed(BROKEN, false)),
        }
    }
}

impl Drop for Job {
    fn drop(&mut self) {
        let child = self.child.lock().unwrap_or_else(|e| e.into_inner()).take();
        if let Some(mut child) = child {
            let _ = child.kill();
        }
    }
}

fn run(command: &str, held: &Mutex<Option<std::process::Child>>, tx: &mpsc::Sender<Said>) {
    use std::io::{BufRead, Read};
    use std::process::{Command, Stdio};
    let Some(program) = updater() else { return };
    let mut start = Command::new(program);
    start
        .arg(command)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null());
    let Ok(mut child) = start.spawn() else { return };
    let Some(out) = child.stdout.take() else { return };
    *held.lock().unwrap_or_else(|e| e.into_inner()) = Some(child);
    // About a hundred short lines at most.
    for line in std::io::BufReader::new(out.take(64 << 10)).lines() {
        let Some(said) = line.ok().as_deref().and_then(read) else {
            continue;
        };
        if tx.send(said).is_err() {
            break;
        }
    }
}

/// What this process knows about updates; every window shows the same.
#[derive(Default)]
pub struct State {
    pub job: Option<Job>,
    /// The user asked, so every answer is told.
    pub by_hand: bool,
    /// A newer version that can be downloaded.
    pub found: Option<String>,
    /// A newer version that is downloaded and can be installed.
    pub ready: Option<String>,
    /// The windows are closing for the installation.
    pub closing: bool,
    /// The question about the daily check was shown in this run.
    pub asked: bool,
    /// When the app started.
    pub started: Option<Instant>,
}

thread_local! {
    static STATE: RefCell<State> = RefCell::new(State::default());
}

pub fn with<R>(f: impl FnOnce(&mut State) -> R) -> R {
    STATE.with_borrow_mut(f)
}

fn now() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_secs())
}

/// Whether the day's check is due. A clock that was set back does not put it off for long.
fn due(allowed: bool, last: u64, now: u64) -> bool {
    allowed && (last > now || now - last >= DAY)
}

/// The app is running: the time from which the first check counts.
pub fn begin() {
    with(|s| s.started = Some(Instant::now()));
}

/// Start the check of the day if the user allowed it and it is due.
pub fn check_if_due() {
    let settled = with(|s| s.job.is_none() && s.started.is_some_and(|at| at.elapsed() >= SETTLE));
    if !settled || way() != Way::Own {
        return;
    }
    let set = settings::current();
    if due(set.update_check, set.update_last, now()) {
        let _ = settings::update(|s| s.update_last = now());
        with(|s| {
            s.by_hand = false;
            s.job = Some(Job::start("check"));
        });
    }
}

/// There was no connection: the next check is in an hour, not in a day.
pub fn sooner() {
    let _ = settings::update(|s| s.update_last = now().saturating_sub(DAY - AGAIN));
}

/// The text of the menu item.
pub fn menu_text() -> String {
    with(|s| match (&s.ready, &s.found) {
        (Some(v), _) => format!("Install the u&pdate to {v}…"),
        (None, Some(v)) => format!("Get the u&pdate to {v}…"),
        (None, None) => MENU.into(),
    })
}
pub const MENU: &str = "Check for u&pdates…";

/// Whether an update of this copy is being installed. A start would keep the setup program from
/// replacing the file, and the app comes back by itself. The updater and the setup program hold
/// the mark (`Mark` in `crates/update/src/windows/place.rs`).
pub fn under_way() -> bool {
    use windows_sys::Win32::Foundation::CloseHandle;
    use windows_sys::Win32::System::Threading::{OpenMutexW, SYNCHRONIZATION_SYNCHRONIZE};
    if way() != Way::Own {
        return false;
    }
    // SAFETY: a name that ends in a NUL; the handle is closed here.
    unsafe {
        let mark = OpenMutexW(
            SYNCHRONIZATION_SYNCHRONIZE,
            0,
            windows_sys::core::w!("Local\\KeePassZeroUpdate"),
        );
        !mark.is_null() && CloseHandle(mark) != 0
    }
}

/// Whether the users of this PC share this copy: it is not in the folder of one of them.
fn shared() -> bool {
    let own = std::env::var_os("LOCALAPPDATA").map(PathBuf::from);
    let me = std::env::current_exe().ok();
    own.zip(me).is_some_and(|(own, me)| !within(&me, &own))
}

fn within(file: &Path, folder: &Path) -> bool {
    let lower = |p: &Path| PathBuf::from(p.to_string_lossy().to_lowercase());
    lower(file).starts_with(lower(folder))
}

/// Another KeePassZero that runs from the same file: the setup could not replace it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Others {
    No,
    Yes,
    /// Another user of this PC runs a KeePassZero. Windows does not say from which file.
    Maybe,
}

/// `same` is what Windows said about a program with our name: from the same file or not.
fn other(same: Option<bool>, shared: bool) -> Others {
    match same {
        Some(true) => Others::Yes,
        None if shared => Others::Maybe,
        _ => Others::No,
    }
}

pub fn others() -> Others {
    // Tests run side by side from one file.
    #[cfg(test)]
    if let Some(others) = tests::OTHERS.get() {
        return others;
    }
    use Others::{Maybe, No, Yes};
    use windows_sys::Win32::Foundation::{CloseHandle, INVALID_HANDLE_VALUE};
    use windows_sys::Win32::System::Diagnostics::ToolHelp::{
        CreateToolhelp32Snapshot, PROCESSENTRY32W, Process32FirstW, Process32NextW, TH32CS_SNAPPROCESS,
    };
    let me = std::env::current_exe().ok();
    let Some(name) = me.as_deref().and_then(Path::file_name) else {
        return No;
    };
    let shared = shared();
    // SAFETY: a snapshot that is closed here, and a structure whose size is given.
    unsafe {
        let list = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0);
        if list == INVALID_HANDLE_VALUE {
            return No;
        }
        let mut entry = PROCESSENTRY32W {
            dwSize: size_of::<PROCESSENTRY32W>() as u32,
            ..Default::default()
        };
        let mut found = No;
        let mut more = Process32FirstW(list, &mut entry) != 0;
        while more && found != Yes {
            let file = kpz_browser::winpipe::string_from_wide(entry.szExeFile.as_ptr());
            if entry.th32ProcessID != std::process::id() && name.eq_ignore_ascii_case(&file) {
                match other(super::single::same_file(entry.th32ProcessID), shared) {
                    No => {}
                    Yes => found = Yes,
                    Maybe => found = Maybe,
                }
            }
            more = Process32NextW(list, &mut entry) != 0;
        }
        CloseHandle(list);
        found
    }
}

/// The app is about to end. Every window has closed; if that was for an update, the updater
/// takes over: it starts the setup program, which waits for this process to end.
pub fn finish() {
    let (closing, ready) = with(|s| {
        s.job = None;
        (s.closing, s.ready.take())
    });
    let (true, Some(version), Some(program)) = (closing, ready, updater()) else {
        return;
    };
    let _ = settings::update(|s| s.update_installing = Some(version));
    let updater = std::process::Command::new(program)
        .args(["install", &std::process::id().to_string()])
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .spawn();
    // Another start takes over as soon as this process ends, unless it sees the updater's mark.
    let Ok(mut updater) = updater else { return };
    let end = Instant::now() + Duration::from_secs(5);
    while !under_way() && matches!(updater.try_wait(), Ok(None)) && Instant::now() < end {
        std::thread::sleep(Duration::from_millis(10));
    }
}

/// What became of the update that ended the last run. Said once.
pub fn outcome() -> Option<String> {
    let version = settings::current().update_installing?;
    let _ = settings::update(|s| s.update_installing = None);
    Some(if version == VERSION {
        format!("KeePassZero was updated to {version}.")
    } else if shared() {
        format!(
            "The update to {version} was not installed. It needs an administrator, and KeePassZero \
             closed for every user of this PC. Choose Menu > Check for updates to try again."
        )
    } else {
        format!(
            "The update to {version} was not installed. Close every KeePassZero window, then choose \
             Menu > Check for updates to try again."
        )
    })
}

#[cfg(test)]
pub mod tests {
    use super::*;
    use std::cell::Cell;

    thread_local! {
        pub static WAY: Cell<Option<Way>> = const { Cell::new(None) };
        pub static OTHERS: Cell<Option<Others>> = const { Cell::new(None) };
        /// What the updater says in this test, by its command.
        pub static SCRIPT: RefCell<Vec<(&'static str, Vec<Said>)>> = const { RefCell::new(Vec::new()) };
    }

    pub fn script(command: &str) -> Option<Vec<Said>> {
        SCRIPT.with_borrow_mut(|s| {
            let at = s.iter().position(|(c, _)| *c == command)?;
            Some(s.remove(at).1)
        })
    }

    #[test]
    fn the_words_of_the_updater_are_read_and_nothing_else_is() {
        assert_eq!(
            read("newer 1.1.0-beta.2"),
            Some(Said::Newer("1.1.0-beta.2".into()))
        );
        assert_eq!(read("ready 1.1.0"), Some(Said::Ready("1.1.0".into())));
        assert_eq!(read("current"), Some(Said::Current));
        assert_eq!(read("progress 50 200"), Some(Said::Progress(25)));
        assert_eq!(read("progress 300 200"), Some(Said::Progress(100)));
        assert!(matches!(read("failed offline"), Some(Said::Failed(_, true))));
        assert!(matches!(
            read("failed whatever"),
            Some(Said::Failed(BROKEN, false))
        ));
        for line in [
            "",
            "newer",
            "newer <b>1</b>",
            "newer 1.0 2",
            "newer v1",
            "progress 1 0",
            "progress x 1",
            "hello",
        ] {
            assert_eq!(read(line), None, "{line}");
        }
        assert!(read(&format!("newer 1{}", "0".repeat(40))).is_none());
        // Every word the updater has gets a sentence of its own.
        for word in [
            "offline",
            "server",
            "list",
            "file",
            "disk",
            "nothing",
            "no-key",
            "not-installed",
        ] {
            assert!(!matches!(failure(word), Said::Failed(BROKEN, _)), "{word}");
        }
    }

    #[test]
    fn a_program_of_another_user_counts_only_for_a_shared_copy() {
        assert_eq!(other(Some(true), false), Others::Yes);
        assert_eq!(other(Some(false), true), Others::No);
        assert_eq!(other(None, true), Others::Maybe);
        assert_eq!(other(None, false), Others::No);
        let mine = Path::new(r"D:\Home\a\AppData\Local");
        assert!(within(
            Path::new(r"d:\home\A\AppData\Local\Programs\KeePassZero\KeePassZero.exe"),
            mine
        ));
        assert!(!within(
            Path::new(r"C:\Program Files\KeePassZero\KeePassZero.exe"),
            mine
        ));
        assert!(!within(
            Path::new(r"D:\Home\a\AppData\Locally\KeePassZero.exe"),
            mine
        ));
    }

    #[test]
    fn a_check_is_due_once_a_day_and_only_when_allowed() {
        let now = 1_800_000_000;
        assert!(due(true, 0, now));
        assert!(!due(false, 0, now), "off is off");
        assert!(!due(true, now - DAY + 1, now));
        assert!(due(true, now - DAY, now));
        assert!(due(true, now + 5 * DAY, now), "a clock that was wrong");
        assert!(due(true, now - (DAY - AGAIN), now + AGAIN));
    }

    #[test]
    fn a_test_program_is_no_installation_and_says_how_the_last_update_went() {
        assert_eq!(way(), Way::ByHand);
        assert_eq!(edition::with_edition(true, way), Way::Store);
        assert!(outcome().is_none());
        let _ = settings::update(|s| s.update_installing = Some(VERSION.into()));
        assert!(outcome().is_some_and(|t| t.contains("was updated to")));
        assert!(outcome().is_none(), "said once");
        let _ = settings::update(|s| s.update_installing = Some("99.0.0".into()));
        assert!(outcome().is_some_and(|t| t.contains("99.0.0 was not installed")));
        // The program that is not there is an answer, too.
        let job = Job::start("check");
        let end = Instant::now() + Duration::from_secs(10);
        let said = loop {
            match job.poll() {
                None if Instant::now() < end => std::thread::sleep(Duration::from_millis(10)),
                said => break said,
            }
        };
        assert_eq!(said, Some(Said::Failed(BROKEN, false)));
    }
}
