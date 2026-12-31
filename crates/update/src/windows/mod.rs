//! The updater program: what it does on Windows. All Win32 calls of this crate are below here.
mod http;
mod place;

use crate::list::{File, LARGEST_LIST, LARGEST_SETUP, List, Refused, measure, setup_name};
use crate::version::Version;
use crate::{ARCH, keys};
use place::{Installed, Mark};
use std::fs;
use std::io::{self, Write};
use std::os::windows::fs::OpenOptionsExt;
use std::os::windows::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::Duration;

/// The list as it was downloaded, beside the setup program it vouches for.
const LIST_FILE: &str = "update.txt";
const FILE_SHARE_READ: u32 = 1;
/// The setup program is no child of the browser or of a job of the app.
const DETACHED_PROCESS: u32 = 0x8;

/// Why something did not work, as the word the app reads. The app has the sentences.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Problem {
    /// This copy was not put here by the setup program.
    NotInstalled,
    /// This build trusts no key.
    NoKey,
    /// The website or the file could not be reached.
    Offline,
    /// The server answered something else.
    Server,
    /// The list is damaged or not signed by a trusted key.
    List,
    /// The file is not the one the list names.
    File,
    /// The file could not be stored.
    Disk,
    /// Nothing newer is there any more.
    Nothing,
    /// The setup program did not start.
    Start,
}

impl Problem {
    pub fn word(self) -> &'static str {
        match self {
            Self::NotInstalled => "not-installed",
            Self::NoKey => "no-key",
            Self::Offline => "offline",
            Self::Server => "server",
            Self::List => "list",
            Self::File => "file",
            Self::Disk => "disk",
            Self::Nothing => "nothing",
            Self::Start => "start",
        }
    }
}

impl From<Refused> for Problem {
    fn from(_: Refused) -> Self {
        Self::List
    }
}

/// The version of this program, which came with the app beside it.
fn current() -> Option<Version> {
    Version::parse(env!("CARGO_PKG_VERSION"))
}

fn addresses() -> (String, String) {
    #[cfg(feature = "test-channel")]
    if let (Ok(list), Ok(files)) = (
        std::env::var("KPZ_UPDATE_TEST_LIST"),
        std::env::var("KPZ_UPDATE_TEST_FILES"),
    ) {
        return (list, files);
    }
    (crate::LIST_URL.to_owned(), crate::FILES_URL.to_owned())
}

/// `%LOCALAPPDATA%\KeePassZero\update`: the user's own folder, unlike a shared temporary one.
fn folder() -> Result<PathBuf, Problem> {
    let base = std::env::var_os("LOCALAPPDATA").filter(|v| !v.is_empty());
    let base = base.map(PathBuf::from).filter(|p| p.is_absolute());
    Ok(base.ok_or(Problem::Disk)?.join("KeePassZero").join("update"))
}

/// Remove what an earlier update left. Only files of ours, by their names.
fn sweep(folder: &Path) {
    let Ok(entries) = fs::read_dir(folder) else {
        return;
    };
    for entry in entries.flatten() {
        let name = entry.file_name();
        let name = name.to_string_lossy();
        if name == LIST_FILE
            || name.starts_with("vaultbadger-setup-")
            || name.starts_with("keepasszero-setup-")
        {
            let _ = fs::remove_file(entry.path());
        }
    }
}

fn fetch_list() -> Result<(Vec<u8>, List), Problem> {
    let trusted = keys::trusted();
    if trusted.is_empty() {
        return Err(Problem::NoKey);
    }
    let mut text = Vec::new();
    let limit = http::Limit {
        bytes: LARGEST_LIST,
        time: Duration::from_secs(45),
    };
    http::get(&addresses().0, limit, &mut |piece, _, _| {
        text.extend_from_slice(piece);
        Ok(())
    })?;
    let list = List::open(&text, &trusted)?;
    Ok((text, list))
}

/// Ask whether there is a newer version.
pub fn check() -> Result<Option<Version>, Problem> {
    let me = current().ok_or(Problem::List)?;
    place::installed().ok_or(Problem::NotInstalled)?;
    let (_, list) = fetch_list()?;
    let newer = list.newer(&me, ARCH).map(|(v, _)| v.clone());
    if newer.is_none()
        && let Ok(folder) = folder()
    {
        // The setup program that brought this version is not needed any more.
        sweep(&folder);
        let _ = fs::remove_dir(folder);
    }
    Ok(newer)
}

/// Fetch the setup program of the newest version and check it against the list. `progress` hears
/// the bytes so far and in all.
pub fn download(progress: &mut dyn FnMut(u64, u64)) -> Result<Version, Problem> {
    let me = current().ok_or(Problem::List)?;
    place::installed().ok_or(Problem::NotInstalled)?;
    let (text, list) = fetch_list()?;
    let (version, wanted) = list.newer(&me, ARCH).ok_or(Problem::Nothing)?;
    let folder = folder()?;
    fs::create_dir_all(&folder).map_err(|_| Problem::Disk)?;
    sweep(&folder);
    let name = setup_name(version, ARCH);
    let part = folder.join(format!("{name}.part"));
    let url = format!("{}/v{version}/{name}", addresses().1);
    let result = fetch_setup(&url, &part, wanted, progress).and_then(|()| {
        fs::write(folder.join(LIST_FILE), &text)
            .and_then(|()| fs::rename(&part, folder.join(&name)))
            .map_err(|_| Problem::Disk)
    });
    if result.is_err() {
        sweep(&folder);
    }
    result.map(|()| version.clone())
}

fn fetch_setup(
    url: &str,
    part: &Path,
    wanted: &File,
    progress: &mut dyn FnMut(u64, u64),
) -> Result<(), Problem> {
    let mut file = fs::File::create_new(part).map_err(|_| Problem::Disk)?;
    let limit = http::Limit {
        // One more than the size, so that a longer file is not taken for the right one.
        bytes: (wanted.size + 1).min(LARGEST_SETUP),
        time: Duration::from_secs(60 * 60),
    };
    http::get(url, limit, &mut |piece, got, _| {
        progress(got.min(wanted.size), wanted.size);
        file.write_all(piece)
    })?;
    file.sync_all().map_err(|_| Problem::Disk)?;
    drop(file);
    let got = fs::File::open(part).and_then(|f| measure(f, LARGEST_SETUP));
    if got.map_err(|_| Problem::Disk)? == *wanted {
        Ok(())
    } else {
        Err(Problem::File)
    }
}

/// Start the downloaded setup program over this installation. It waits for the process `app` to
/// end and starts the app again when it is done.
///
/// Nothing that was found out at the download is taken on trust: the list is checked again, and the
/// file is measured while nobody else can write, rename or delete it. The setup program inherits
/// that hold, so it lasts also while an installation for all users waits for the administrator.
pub fn install(app: u32) -> Result<(), Problem> {
    // First of all: the app ends as soon as it is there. After a problem it is gone again before
    // `start_app`.
    let mark = Mark::set();
    let me = current().ok_or(Problem::List)?;
    let place = place::installed().ok_or(Problem::NotInstalled)?;
    let folder = folder()?;
    let text = fs::read(folder.join(LIST_FILE)).map_err(|_| Problem::Nothing)?;
    let list = List::open(&text, &keys::trusted())?;
    let (version, wanted) = list.newer(&me, ARCH).ok_or(Problem::Nothing)?;
    let path = folder.join(setup_name(version, ARCH));
    let file = hold(&path).map_err(|_| Problem::File)?;
    if measure(&file, LARGEST_SETUP).map_err(|_| Problem::File)? != *wanted {
        return Err(Problem::File);
    }
    place::let_inherit(&file).map_err(|_| Problem::Start)?;
    Command::new(&path)
        .args(setup_arguments(place, app))
        .args(mark.as_ref().map(|m| format!("/MARK={}", m.number())))
        .current_dir(&folder)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .creation_flags(DETACHED_PROCESS)
        .spawn()
        .map(drop)
        .map_err(|_| Problem::Start)
}

/// Open for reading so that nobody can write to the file, rename it or delete it meanwhile.
fn hold(path: &Path) -> io::Result<fs::File> {
    fs::OpenOptions::new()
        .read(true)
        .share_mode(FILE_SHARE_READ)
        .open(path)
}

fn setup_arguments(place: Installed, app: u32) -> [String; 3] {
    let place = match place {
        Installed::ForMe => "/CURRENTUSER",
        Installed::ForAll => "/ALLUSERS",
    };
    ["/S".into(), place.into(), format!("/UPDATE={app}")]
}

/// The app beside this program, for when the setup program cannot take over from it.
pub fn start_app() {
    if let Ok(me) = std::env::current_exe() {
        let app = if me
            .file_name()
            .and_then(|n| n.to_str())
            .is_some_and(|s| s.eq_ignore_ascii_case("keepasszero-updater.exe"))
        {
            "KeePassZero.exe"
        } else {
            "VaultBadger.exe"
        };
        let _ = Command::new(me.with_file_name(app))
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn();
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;

    #[test]
    fn the_setup_gets_the_place_and_the_program_to_wait_for() {
        assert_eq!(
            setup_arguments(Installed::ForMe, 42),
            ["/S", "/CURRENTUSER", "/UPDATE=42"]
        );
        assert_eq!(setup_arguments(Installed::ForAll, 1)[1], "/ALLUSERS");
        // A test program is no installed copy, so nothing is asked, fetched or started.
        assert_eq!(check(), Err(Problem::NotInstalled));
        assert_eq!(download(&mut |_, _| {}), Err(Problem::NotInstalled));
        assert_eq!(install(1), Err(Problem::NotInstalled));
    }

    #[test]
    fn a_held_file_cannot_be_changed_and_only_our_files_are_swept() {
        let mut nonce = [0u8; 8];
        getrandom::fill(&mut nonce).unwrap();
        let folder = std::env::temp_dir().join(format!("kpz-update-{:016x}", u64::from_be_bytes(nonce)));
        fs::create_dir(&folder).unwrap();
        let setup = folder.join("vaultbadger-setup-1.0.0-x64.exe");
        fs::write(&setup, b"abc").unwrap();
        fs::write(folder.join(LIST_FILE), b"x").unwrap();
        fs::write(folder.join("mine.txt"), b"x").unwrap();
        let held = hold(&setup).unwrap();
        assert_eq!(measure(&held, 3).unwrap().size, 3);
        assert!(fs::OpenOptions::new().append(true).open(&setup).is_err());
        assert!(fs::rename(&setup, folder.join("other.exe")).is_err());
        assert!(fs::remove_file(&setup).is_err());
        drop(held);
        sweep(&folder);
        let left: Vec<_> = fs::read_dir(&folder)
            .unwrap()
            .map(|e| e.unwrap().file_name())
            .collect();
        assert_eq!(left, ["mine.txt"]);
        fs::remove_dir_all(&folder).unwrap();
    }
}
