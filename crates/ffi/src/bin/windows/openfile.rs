//! The dialog that opens a backup in the backup folder. `GetOpenFileNameW` treats its folder as a
//! wish: once another folder was used it shows that one, and a backup is hard to find. Only
//! `IFileOpenDialog::SetFolder` always counts.
use super::modal;
use std::ffi::{OsString, c_void};
use std::os::windows::ffi::{OsStrExt, OsStringExt};
use std::path::{Path, PathBuf};
use std::ptr::null_mut;
use windows_sys::Win32::Foundation::HWND;
use windows_sys::Win32::System::Com::*;
use windows_sys::Win32::UI::Shell::*;
use windows_sys::core::{GUID, HRESULT, w};

const FILE_OPEN_DIALOG: GUID = GUID::from_u128(0xdc1c5a9c_e88a_4dde_a5a1_60f82a20aef7);
const IID_FILE_OPEN_DIALOG: GUID = GUID::from_u128(0xd57c7288_d4ad_4768_be02_9d969532d960);
const IID_SHELL_ITEM: GUID = GUID::from_u128(0x43826d1e_e718_42ee_bc55_a1e261c37bfe);

/// `COMDLG_FILTERSPEC`.
#[repr(C)]
struct Filter {
    name: *const u16,
    pattern: *const u16,
}

/// A COM object, released when dropped.
struct Object(*mut c_void);

impl Object {
    /// The method at `index` of the object's table, as a function of type `F`.
    ///
    /// # Safety
    /// `F` is the type of that method, with the object as its first argument.
    unsafe fn method<F: Copy>(&self, index: usize) -> F {
        // SAFETY: a live COM object starts with a pointer to its table; see the contract.
        unsafe {
            let table = *self.0.cast::<*const *const c_void>();
            std::mem::transmute_copy(&*table.add(index))
        }
    }

    /// Call a method that takes one argument the size of a pointer.
    ///
    /// # Safety
    /// The method at `index` takes that argument.
    unsafe fn call(&self, index: usize, argument: usize) -> bool {
        // SAFETY: per the contract above.
        unsafe {
            let method: unsafe extern "system" fn(*mut c_void, usize) -> HRESULT = self.method(index);
            method(self.0, argument) >= 0
        }
    }
}

impl Drop for Object {
    fn drop(&mut self) {
        // SAFETY: `IUnknown::Release`, once.
        unsafe {
            let release: unsafe extern "system" fn(*mut c_void) -> u32 = self.method(2);
            release(self.0);
        }
    }
}

struct Apartment(bool);

impl Drop for Apartment {
    fn drop(&mut self) {
        if self.0 {
            // SAFETY: pairs with the successful call in `apartment`.
            unsafe { CoUninitialize() };
        }
    }
}

/// The dialog, ready to be shown in `folder`.
fn dialog(folder: &Path) -> Option<Object> {
    let place: Vec<u16> = folder.as_os_str().encode_wide().chain([0]).collect();
    let filter = Filter {
        name: w!("Encrypted backups and pending changes"),
        pattern: w!("*.bak"),
    };
    // SAFETY: the indexes are those of IModalWindow (3), IFileDialog (4 to 26) in shobjidl.h; the
    // strings outlive the calls, which copy them.
    unsafe {
        let mut made = null_mut();
        let code = CoCreateInstance(
            &FILE_OPEN_DIALOG,
            null_mut(),
            CLSCTX_INPROC_SERVER,
            &IID_FILE_OPEN_DIALOG,
            &mut made,
        );
        if code < 0 || made.is_null() {
            return None;
        }
        let dialog = Object(made);
        let types: unsafe extern "system" fn(*mut c_void, u32, *const Filter) -> HRESULT = dialog.method(4);
        types(dialog.0, 1, &filter);
        let options = FOS_FORCEFILESYSTEM | FOS_FILEMUSTEXIST | FOS_DONTADDTORECENT | FOS_NOCHANGEDIR;
        dialog.call(9, options as usize);
        dialog.call(17, w!("Choose a backup or pending edit to unlock") as usize);
        let mut item = null_mut();
        if SHCreateItemFromParsingName(place.as_ptr(), null_mut(), &IID_SHELL_ITEM, &mut item) >= 0
            && !item.is_null()
        {
            let item = Object(item);
            dialog.call(12, item.0 as usize);
        }
        Some(dialog)
    }
}

/// The path of the shell item that the method at `index` of `dialog` gives.
fn path_of(dialog: &Object, index: usize) -> Option<PathBuf> {
    // SAFETY: GetFolder (13) and GetResult (20) give an IShellItem, whose GetDisplayName (5) gives
    // a string of the COM allocator.
    unsafe {
        let mut item: *mut c_void = null_mut();
        if !dialog.call(index, (&raw mut item) as usize) || item.is_null() {
            return None;
        }
        let item = Object(item);
        let name: unsafe extern "system" fn(*mut c_void, SIGDN, *mut *mut u16) -> HRESULT = item.method(5);
        let mut text: *mut u16 = null_mut();
        if name(item.0, SIGDN_FILESYSPATH, &mut text) < 0 || text.is_null() {
            return None;
        }
        let length = (0..).take_while(|i| *text.add(*i) != 0).count();
        let path = OsString::from_wide(std::slice::from_raw_parts(text, length));
        CoTaskMemFree(text.cast());
        Some(path.into())
    }
}

fn apartment() -> Apartment {
    // SAFETY: undone on this thread by the guard when it succeeded.
    Apartment(unsafe { CoInitializeEx(std::ptr::null(), COINIT_APARTMENTTHREADED as u32) } >= 0)
}

/// Let the user choose a backup or a pending edit in `folder`.
pub fn backup(owner: HWND, folder: &Path) -> Option<PathBuf> {
    let _apartment = apartment();
    let dialog = dialog(folder)?;
    let _guard = modal::Guard::file_dialog(owner);
    // SAFETY: Show (3) takes the owner and returns when the dialog is closed.
    unsafe { dialog.call(3, owner as usize) }
        .then(|| path_of(&dialog, 20))
        .flatten()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_dialog_is_made_for_the_backup_folder() -> Result<(), &'static str> {
        let folder = std::env::temp_dir().join(format!("kpz-backups-{}", std::process::id()));
        std::fs::create_dir_all(&folder).map_err(|_| "folder")?;
        let _apartment = apartment();
        let dialog = dialog(&folder).ok_or("no dialog")?;
        let shown = path_of(&dialog, 13);
        std::fs::remove_dir_all(&folder).map_err(|_| "folder")?;
        let name = |p: &Path| p.file_name().map(|n| n.to_owned());
        assert!(shown.is_some_and(|p| name(&p) == name(&folder)));
        Ok(())
    }
}
