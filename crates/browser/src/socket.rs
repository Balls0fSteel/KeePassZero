//! Where the app and the proxy meet: a Unix domain socket inside the app-group container.
//!
//! Both sides compute the path themselves, so nothing is written into the app bundle (a
//! signed app cannot, and browsers pass no arguments to a native-messaging host). The app
//! gets the container from the system; the proxy knows the group identifier from build time
//! (`KPZ_BROWSER_GROUP`, set by the Xcode build from the signing configuration, never
//! tracked) and the user's home folder.
//!
//! A Unix socket path may be at most 103 bytes on macOS; a longer one is refused with a
//! clear error, never cut.

use std::path::{Path, PathBuf};

/// File name of the socket inside the container. Short on purpose (path limit). The Swift
/// side gets the full path from [`socket_path_in`] through the FFI, so there is one copy.
pub const SOCKET_FILE: &str = "kpz-b.sock";

/// The longest socket path macOS accepts (`sun_path` is 104 bytes with the terminator).
pub const MAX_SOCKET_PATH: usize = 103;

/// Why no socket path could be made.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SocketPathError {
    /// The path would be longer than [`MAX_SOCKET_PATH`] bytes.
    TooLong,
    /// The group identifier is empty or not a plain folder name.
    BadGroup,
    /// No home folder is known.
    NoHome,
}

impl std::fmt::Display for SocketPathError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(match self {
            SocketPathError::TooLong => "the socket path is longer than 103 bytes",
            SocketPathError::BadGroup => "the app group identifier is not usable",
            SocketPathError::NoHome => "no home folder",
        })
    }
}

impl std::error::Error for SocketPathError {}

/// The socket's path inside `container` (an absolute folder).
pub fn socket_path_in(container: &Path) -> Result<PathBuf, SocketPathError> {
    let path = container.join(SOCKET_FILE);
    if path.as_os_str().len() > MAX_SOCKET_PATH {
        return Err(SocketPathError::TooLong);
    }
    Ok(path)
}

/// The socket on Linux: in the folder `keepasszero` of the user's runtime folder, which is
/// private and emptied at logout. The app and the proxy both call this.
#[cfg(target_os = "linux")]
pub fn runtime_socket_path() -> Result<PathBuf, SocketPathError> {
    use std::os::unix::fs::MetadataExt;
    let given = std::env::var_os("XDG_RUNTIME_DIR")
        .map(PathBuf::from)
        .filter(|p| p.is_absolute());
    let folder = match given {
        Some(folder) => folder,
        // A browser may start the proxy with a reduced environment.
        None => std::fs::metadata("/proc/self")
            .map(|me| Path::new("/run/user").join(me.uid().to_string()))
            .map_err(|_| SocketPathError::NoHome)?,
    };
    socket_path_in(&folder.join("keepasszero"))
}

/// The user's real home folder. A sandboxed process has `HOME` set to its container
/// (`<home>/Library/Containers/<id>/Data`); the real home is what lies before that.
pub fn real_home(home: &Path) -> PathBuf {
    // `<home>/Library/Containers/<id>/Data`: walk up Data, <id>, Containers, Library.
    let stripped = home
        .file_name()
        .filter(|n| *n == "Data")
        .and_then(|_| home.parent())
        .and_then(Path::parent)
        .filter(|c| c.file_name().is_some_and(|n| n == "Containers"))
        .and_then(Path::parent)
        .filter(|l| l.file_name().is_some_and(|n| n == "Library"))
        .and_then(Path::parent);
    stripped.map_or_else(|| home.to_path_buf(), Path::to_path_buf)
}

/// The group container's folder: `<home>/Library/Group Containers/<group>`.
pub fn group_container(home: &Path, group: &str) -> Result<PathBuf, SocketPathError> {
    if group.is_empty() || group.contains(['/', '\\', '\0']) || group == "." || group == ".." {
        return Err(SocketPathError::BadGroup);
    }
    Ok(real_home(home)
        .join("Library")
        .join("Group Containers")
        .join(group))
}

/// The socket path for app group `group` as seen from a process whose `HOME` is `home`.
pub fn socket_path_for_group(home: &Path, group: &str) -> Result<PathBuf, SocketPathError> {
    socket_path_in(&group_container(home, group)?)
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]

    use super::*;

    #[test]
    fn path_in_container() {
        let p = socket_path_in(Path::new("/a/b")).unwrap();
        assert_eq!(p, Path::new("/a/b/kpz-b.sock"));
    }

    #[test]
    fn too_long_is_refused_not_cut() {
        let long = format!("/{}", "x".repeat(MAX_SOCKET_PATH));
        assert_eq!(socket_path_in(Path::new(&long)), Err(SocketPathError::TooLong));
        // Exactly at the limit is fine.
        let base = "/".to_owned() + &"y".repeat(MAX_SOCKET_PATH - SOCKET_FILE.len() - 2);
        let p = socket_path_in(Path::new(&base)).unwrap();
        assert_eq!(p.as_os_str().len(), MAX_SOCKET_PATH);
    }

    #[test]
    fn real_home_strips_the_sandbox_container() {
        assert_eq!(
            real_home(Path::new("/Users/u/Library/Containers/org.example.app/Data")), // synthetic path; privacy-check: allow
            Path::new("/Users/u")
        );
        assert_eq!(real_home(Path::new("/Users/u")), Path::new("/Users/u"));
        assert_eq!(real_home(Path::new("/Users/u/Data")), Path::new("/Users/u/Data")); // synthetic path; privacy-check: allow
    }

    #[test]
    fn group_path_and_bad_groups() {
        let p = socket_path_for_group(Path::new("/Users/u"), "TEAM.org.example.kpz").unwrap();
        assert_eq!(
            p,
            Path::new("/Users/u/Library/Group Containers/TEAM.org.example.kpz/kpz-b.sock") // synthetic path; privacy-check: allow
        );
        for bad in ["", "..", "a/b"] {
            assert_eq!(
                socket_path_for_group(Path::new("/Users/u"), bad),
                Err(SocketPathError::BadGroup)
            );
        }
    }
}
