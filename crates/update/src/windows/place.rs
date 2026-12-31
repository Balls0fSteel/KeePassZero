//! Whether and how the setup program installed the copy this program belongs to.
use std::io;
use std::os::windows::io::AsRawHandle;
use std::path::Path;
use std::ptr::null_mut;
use windows_sys::Win32::Foundation::{
    CloseHandle, ERROR_SUCCESS, HANDLE, HANDLE_FLAG_INHERIT, SetHandleInformation,
};
use windows_sys::Win32::Security::SECURITY_ATTRIBUTES;
use windows_sys::Win32::System::Registry::{
    HKEY, HKEY_CURRENT_USER, HKEY_LOCAL_MACHINE, RRF_RT_REG_SZ, RegGetValueW,
};
use windows_sys::Win32::System::Threading::CreateMutexW;
use windows_sys::core::w;

/// The entry of the setup program in Settings > Apps (`packaging/windows/vaultbadger.nsi`).
const ENTRY: &str = r"Software\Microsoft\Windows\CurrentVersion\Uninstall\KeePassZero";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Installed {
    ForMe,
    ForAll,
}

/// The entry that names the folder of this program: a copy of the folder elsewhere has none.
pub fn installed() -> Option<Installed> {
    let me = std::env::current_exe().ok()?;
    let folder = me.parent()?;
    [
        (HKEY_CURRENT_USER, Installed::ForMe),
        (HKEY_LOCAL_MACHINE, Installed::ForAll),
    ]
    .into_iter()
    .find(|(root, _)| location(*root).is_some_and(|l| same_folder(Path::new(&l), folder)))
    .map(|(_, how)| how)
}

fn same_folder(a: &Path, b: &Path) -> bool {
    match (std::fs::canonicalize(a), std::fs::canonicalize(b)) {
        (Ok(a), Ok(b)) => a == b,
        _ => false,
    }
}

fn location(root: HKEY) -> Option<String> {
    let wide = |text: &str| text.encode_utf16().chain([0]).collect::<Vec<u16>>();
    let (key, name) = (wide(ENTRY), wide("InstallLocation"));
    let mut buffer = vec![0u16; 32768];
    let mut bytes = (buffer.len() * 2) as u32;
    // SAFETY: names that end in a NUL, and a buffer whose size in bytes is given. The function
    // ends the text with a NUL and sets the size to what it wrote.
    let code = unsafe {
        RegGetValueW(
            root,
            key.as_ptr(),
            name.as_ptr(),
            RRF_RT_REG_SZ,
            null_mut(),
            buffer.as_mut_ptr().cast(),
            &mut bytes,
        )
    };
    if code != ERROR_SUCCESS {
        return None;
    }
    let text = buffer.split(|unit| *unit == 0).next()?;
    String::from_utf16(text).ok().filter(|t| !t.is_empty())
}

/// The sign that an update is being installed. While it is there, a start of the app ends at once
/// (`under_way` in `crates/ffi/src/bin/windows/update.rs`): it would keep the setup program from
/// replacing the file. The setup program inherits it and closes it before it starts the app.
/// It cannot be left behind: Windows removes it with the last program that holds it.
pub struct Mark(HANDLE);

impl Mark {
    pub fn set() -> Option<Self> {
        let inherit = SECURITY_ATTRIBUTES {
            nLength: size_of::<SECURITY_ATTRIBUTES>() as u32,
            lpSecurityDescriptor: null_mut(),
            bInheritHandle: 1,
        };
        // SAFETY: a structure of the size it names and a name that ends in a NUL.
        let mark = unsafe { CreateMutexW(&inherit, 0, w!("Local\\KeePassZeroUpdate")) };
        (!mark.is_null()).then_some(Self(mark))
    }

    /// The number of the handle, which is the same in a program that inherits it.
    pub fn number(&self) -> usize {
        self.0 as usize
    }
}

impl Drop for Mark {
    fn drop(&mut self) {
        // SAFETY: the handle from `set`, closed once.
        unsafe { CloseHandle(self.0) };
    }
}

/// Let a program that is started next keep this file open, too.
pub fn let_inherit(file: &std::fs::File) -> io::Result<()> {
    // SAFETY: an open handle of this process.
    let done =
        unsafe { SetHandleInformation(file.as_raw_handle(), HANDLE_FLAG_INHERIT, HANDLE_FLAG_INHERIT) };
    if done == 0 {
        Err(io::Error::last_os_error())
    } else {
        Ok(())
    }
}
