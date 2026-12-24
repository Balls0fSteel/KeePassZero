//! Import from another program's export and the unencrypted CSV export: what the window says,
//! the bounded read, the write of a new file, and the summary shown before an import. An
//! exported file holds passwords: nothing here logs a name, a path or a value. Only the UI
//! thread opens the dialogs.
use super::{
    attachments,
    dialog::{Template, wide},
    modal,
};
use kpz_ffi::{ImportError, ImportFile, ImportFormat, ImportSummary, SecretBytes, Vault};
use std::{
    cell::RefCell,
    ffi::OsString,
    fs::{self, OpenOptions},
    io::{ErrorKind, Write},
    os::windows::{ffi::OsStringExt, fs::OpenOptionsExt},
    path::{Path, PathBuf},
    ptr::null_mut,
    sync::Arc,
};
use windows_sys::{
    Win32::{
        Foundation::*,
        System::LibraryLoader::GetModuleHandleW,
        UI::{
            Controls::Dialogs::*,
            Input::KeyboardAndMouse::{EnableWindow, SetFocus},
            WindowsAndMessaging::*,
        },
    },
    core::w,
};

/// The largest export read, the core's own bound.
pub const LIMIT: u64 = 64 << 20;
/// The group an import goes into.
pub const GROUP: &str = "Imported";
pub const TITLE: &str = "Import";
pub const DONE: &str =
    "Imported into the group \"Imported\". The exported file is not encrypted: delete it now.";
const TOO_LARGE: &str = "That file is too large to import. The limit is 64 MiB.";
pub const CHANGED: &str = "The database changed meanwhile. Choose Import again.";
pub const EXPORT_WARNING: &str = "The exported file is NOT encrypted. Anyone who gets it can read all your passwords.\r\n\r\nCustom fields, attachments, passkeys and the history are not in it. Delete the file when you are done.\r\n\r\nExport the passwords?";
const EXISTS: &str = "That file already exists. Choose a new name. An export never replaces a file.";
const UNWRITTEN: &str = "Cannot write the export. Check the folder and free space.";

pub fn error_text(e: ImportError) -> &'static str {
    match e {
        ImportError::NotRecognized => {
            "This file cannot be imported. Export as CSV, Bitwarden JSON or 1Password 1PUX."
        }
        ImportError::Encrypted => "This export is encrypted. Export again without a password.",
        ImportError::Damaged => "This export is damaged or incomplete. Export again.",
        ImportError::TooLarge => TOO_LARGE,
        ImportError::Empty => "This export holds no entries.",
    }
}

/// Read and recognize an export, and count what an import into `vault` would do. Slow for a
/// large file: a worker calls it.
pub fn read(path: &Path, vault: &Vault, now: i64) -> Result<(Arc<ImportFile>, ImportSummary), &'static str> {
    let mut bytes = attachments::read_bounded(path, LIMIT)
        .map_err(|e| if e == attachments::TOO_BIG { TOO_LARGE } else { e })?;
    let file = ImportFile::read(SecretBytes::new(std::mem::take(&mut *bytes))).map_err(error_text)?;
    let summary = vault.import_summary(&file, now).map_err(|_| CHANGED)?;
    Ok((file, summary))
}

fn count(n: u32, one: &str, many: &str) -> String {
    format!("{n} {}", if n == 1 { one } else { many })
}

/// How many entries an import would add.
pub fn new_entries(s: &ImportSummary) -> u32 {
    s.entries.saturating_sub(s.already_here)
}

/// The summary shown before anything changes. Counts only.
pub fn summary_text(s: &ImportSummary) -> String {
    let format = match s.format {
        ImportFormat::Csv => "CSV",
        ImportFormat::BitwardenJson => "Bitwarden JSON",
        ImportFormat::OnePassword1pux => "1Password 1PUX",
    };
    let mut lines = vec![format!(
        "{} in the file ({format}).",
        count(s.entries, "entry", "entries")
    )];
    if s.codes > 0 {
        lines.push(format!(
            "{} a one-time code.",
            count(s.codes, "entry has", "entries have")
        ));
    }
    let new = new_entries(s);
    if s.already_here > 0 && new > 0 {
        lines.push(format!(
            "{} already here and skipped.",
            count(s.already_here, "entry is", "entries are")
        ));
    }
    let left: Vec<String> = [
        (s.left_out_passkeys, "passkey", "passkeys"),
        (s.left_out_files, "file", "files"),
        (s.left_out_old_passwords, "old password", "old passwords"),
    ]
    .into_iter()
    .filter(|(n, ..)| *n > 0)
    .map(|(n, one, many)| count(n, one, many))
    .collect();
    if !left.is_empty() {
        lines.push(format!("Not imported: {}.", left.join(", ")));
    }
    lines.push(String::new());
    lines.push(if new == 0 {
        "Every entry is already here. There is nothing to import.".into()
    } else {
        format!(
            "Import puts {} in a new group, \"{GROUP}\", and saves the database.",
            count(new, "entry", "entries")
        )
    });
    lines.push("The exported file is not encrypted. Delete it afterwards.".into());
    lines.join("\r\n")
}

/// Write the export to a new file. It never replaces one, and a failed write leaves none
/// behind. Nobody else can open the file while it is written.
pub fn write_new(
    destination: &Path,
    bytes: &[u8],
    protected: &attachments::Protected,
) -> Result<(), &'static str> {
    attachments::check_destination(destination, protected)
        .map_err(|e| if e == attachments::PROTECTED { e } else { UNWRITTEN })?;
    let mut file = OpenOptions::new()
        .write(true)
        .create_new(true)
        .share_mode(0)
        .open(destination)
        .map_err(|e| {
            if e.kind() == ErrorKind::AlreadyExists {
                EXISTS
            } else {
                UNWRITTEN
            }
        })?;
    let written = file.write_all(bytes).and_then(|()| file.sync_all());
    drop(file);
    written.map_err(|_| {
        let _ = fs::remove_file(destination);
        UNWRITTEN
    })
}

/// Ask for the export to read (`save_as` is `None`), or for the new CSV file to write.
pub fn pick(owner: HWND, save_as: Option<&str>) -> Option<PathBuf> {
    let mut buffer = vec![0u16; 32768];
    if let Some(name) = save_as {
        for (slot, unit) in buffer.iter_mut().zip(name.encode_utf16().take(260)) {
            *slot = unit;
        }
    }
    let mut dialog = OPENFILENAMEW {
        lStructSize: size_of::<OPENFILENAMEW>() as u32,
        hwndOwner: owner,
        lpstrFile: buffer.as_mut_ptr(),
        nMaxFile: buffer.len() as u32,
        lpstrFilter: if save_as.is_some() {
            w!("CSV files\0*.csv\0")
        } else {
            w!("Password exports\0*.csv;*.json;*.1pux\0All files\0*.*\0")
        },
        lpstrDefExt: if save_as.is_some() {
            w!("csv")
        } else {
            std::ptr::null()
        },
        lpstrTitle: if save_as.is_some() {
            w!("Export as CSV under a new name (not encrypted)")
        } else {
            w!("Choose an export: CSV, Bitwarden JSON or 1Password 1PUX")
        },
        Flags: OFN_EXPLORER
            | OFN_PATHMUSTEXIST
            | OFN_DONTADDTORECENT
            | OFN_NOCHANGEDIR
            | OFN_HIDEREADONLY
            | if save_as.is_some() { 0 } else { OFN_FILEMUSTEXIST },
        ..Default::default()
    };
    let _guard = modal::Guard::file_dialog(owner);
    // SAFETY: the dialog is modal and all buffers outlive it.
    if unsafe {
        if save_as.is_some() {
            GetSaveFileNameW(&mut dialog)
        } else {
            GetOpenFileNameW(&mut dialog)
        }
    } == 0
    {
        return None;
    }
    Some(OsString::from_wide(buffer.split(|c| *c == 0).next()?).into())
}

const TEXT: u16 = 1701;
struct State {
    text: String,
    possible: bool,
}
thread_local! { static STATE: RefCell<Option<State>> = const { RefCell::new(None) }; }

unsafe extern "system" fn procedure(hwnd: HWND, msg: u32, wp: WPARAM, _lp: LPARAM) -> isize {
    match msg {
        WM_INITDIALOG => {
            STATE.with_borrow(|state| {
                let Some(s) = state else { return };
                // SAFETY: the controls belong to the dialog Windows is creating on this thread.
                unsafe {
                    SetWindowTextW(GetDlgItem(hwnd, i32::from(TEXT)), wide(&s.text).as_ptr());
                    EnableWindow(GetDlgItem(hwnd, IDOK), s.possible.into());
                    SetFocus(GetDlgItem(hwnd, if s.possible { IDOK } else { IDCANCEL }));
                }
            });
            modal::arm(hwnd);
            0 // focus was set above
        }
        WM_TIMER => {
            // A lock, suspend or the idle time is waiting behind this dialog.
            if modal::on_timer(hwnd, wp) {
                // SAFETY: closes this dialog as Cancel does.
                unsafe { EndDialog(hwnd, 0) };
            }
            0
        }
        WM_COMMAND => {
            modal::touch();
            let id = (wp & 0xffff) as i32;
            let possible = STATE.with_borrow(|s| s.as_ref().is_some_and(|s| s.possible));
            if id == IDCANCEL || (id == IDOK && possible) {
                // SAFETY: closes this dialog.
                unsafe { EndDialog(hwnd, isize::from(id == IDOK)) };
                1
            } else {
                0
            }
        }
        _ => 0,
    }
}

/// Show what an import would do. `true` for Import, which is off when nothing is new.
pub fn ask(owner: HWND, summary: &ImportSummary) -> bool {
    let template = Template::build(TITLE, [270, 116], |t| {
        t.item(0x0082, 0, TEXT, [7, 7, 256, 82], "");
        for (style, id, x, text) in [
            (BS_DEFPUSHBUTTON, IDOK as u16, 157, "Import"),
            (BS_PUSHBUTTON, IDCANCEL as u16, 213, "Cancel"),
        ] {
            t.item(0x0080, style as u32 | WS_TABSTOP, id, [x, 95, 50, 14], text);
        }
        3
    });
    STATE.with_borrow_mut(|s| {
        *s = Some(State {
            text: summary_text(summary),
            possible: new_entries(summary) > 0,
        });
    });
    let words = template.aligned();
    // SAFETY: the template outlives the call; the procedure only reads thread-local state.
    let result = unsafe {
        DialogBoxIndirectParamW(
            GetModuleHandleW(null_mut()),
            words.as_ptr().cast(),
            owner,
            Some(procedure),
            0,
        )
    };
    STATE.with_borrow_mut(Option::take);
    result == 1
}

/// The warning before an export. Cancel is the default button.
pub fn confirm_export(owner: HWND) -> bool {
    let text = wide(EXPORT_WARNING);
    modal::message_box(
        owner,
        text.as_ptr(),
        w!("Export as CSV"),
        MB_OKCANCEL | MB_DEFBUTTON2 | MB_ICONWARNING,
        IDCANCEL,
    ) == IDOK
}

#[cfg(test)]
pub mod tests {
    use super::*;
    use windows_sys::Win32::UI::Input::KeyboardAndMouse::IsWindowEnabled;
    type Test = Result<(), Box<dyn std::error::Error>>;

    fn summary(entries: u32, already_here: u32) -> ImportSummary {
        ImportSummary {
            format: ImportFormat::Csv,
            entries,
            already_here,
            codes: 0,
            left_out_passkeys: 0,
            left_out_files: 0,
            left_out_old_passwords: 0,
        }
    }

    struct Dir(PathBuf);
    impl Dir {
        fn new() -> Result<Self, Box<dyn std::error::Error>> {
            let mut nonce = [0u8; 8];
            getrandom::fill(&mut nonce).map_err(|_| "random")?;
            let path = std::env::temp_dir().join(format!("kpz-transfer-{:016x}", u64::from_be_bytes(nonce)));
            fs::create_dir(&path)?;
            Ok(Self(path))
        }
    }
    impl Drop for Dir {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    #[test]
    fn the_summary_names_only_what_there_is() {
        let text = summary_text(&summary(1, 0));
        assert!(text.starts_with("1 entry in the file (CSV).\r\n\r\nImport puts 1 entry"));
        assert!(!text.contains("Not imported") && !text.contains("already") && !text.contains("code"));
        let text = summary_text(&ImportSummary {
            format: ImportFormat::BitwardenJson,
            codes: 2,
            left_out_passkeys: 1,
            left_out_old_passwords: 3,
            ..summary(5, 1)
        });
        for part in [
            "5 entries in the file (Bitwarden JSON).",
            "2 entries have a one-time code.",
            "1 entry is already here and skipped.",
            "Not imported: 1 passkey, 3 old passwords.",
            "Import puts 4 entries",
        ] {
            assert!(text.contains(part), "{part}");
        }
        assert!(summary_text(&summary(3, 3)).contains("nothing to import"));
    }

    #[test]
    fn an_export_is_a_new_file_and_never_replaces_one() -> Test {
        let dir = Dir::new()?;
        let protected = attachments::Protected {
            files: Vec::new(),
            folder: Some(dir.0.join("Backups")),
        };
        fs::create_dir(dir.0.join("Backups"))?;
        let file = dir.0.join("out.csv");
        write_new(&file, b"first", &protected)?;
        assert_eq!(write_new(&file, b"second", &protected), Err(EXISTS));
        assert_eq!(fs::read(&file)?, b"first");
        let inside = dir.0.join("Backups").join("out.csv");
        assert_eq!(write_new(&inside, b"x", &protected), Err(attachments::PROTECTED));
        assert!(!inside.exists());
        let nowhere = dir.0.join("missing").join("out.csv");
        assert_eq!(write_new(&nowhere, b"x", &protected), Err(UNWRITTEN));
        Ok(())
    }

    #[test]
    fn a_file_over_the_limit_is_refused_before_it_is_read() -> Test {
        let dir = Dir::new()?;
        let path = dir.0.join("big.csv");
        fs::File::create(&path)?.set_len(LIMIT + 1)?;
        let vault = Vault::create(
            kpz_ffi::NewVaultSettings {
                name: "T".into(),
                cipher: None,
                kdf: Some(kpz_ffi::KdfSettings::AesKdf { rounds: 10 }),
                compression: None,
            },
            kpz_ffi::Credentials {
                password: Some(SecretBytes::new(b"x".to_vec())),
                key_file: None,
            },
            1_760_000_000,
        )?;
        assert_eq!(read(&path, &vault, 1_760_000_000).err(), Some(TOO_LARGE));
        fs::write(&path, b"nothing useful")?;
        assert_eq!(
            read(&path, &vault, 1_760_000_000).err(),
            Some(error_text(ImportError::NotRecognized))
        );
        Ok(())
    }

    /// Press `button` in the summary; the answer is whether Import could be pressed.
    pub fn press(button: i32) -> std::thread::JoinHandle<Option<bool>> {
        std::thread::spawn(move || {
            let dialog = crate::dialog::wait_open(TITLE)?;
            // SAFETY: a query and a posted message to a dialog of this process.
            unsafe {
                let on = IsWindowEnabled(GetDlgItem(dialog, IDOK)) != 0;
                PostMessageW(dialog, WM_COMMAND, button as usize, 0);
                Some(on)
            }
        })
    }

    #[test]
    fn import_is_off_when_every_entry_is_already_here() {
        let _turn = super::super::health::tests::turn();
        for (s, button, want, on) in [
            (summary(3, 1), IDOK, true, true),
            (summary(3, 1), IDCANCEL, false, true),
            (summary(3, 3), IDCANCEL, false, false),
        ] {
            let driver = press(button);
            assert_eq!(ask(null_mut(), &s), want);
            assert_eq!(driver.join().ok().flatten(), Some(on));
        }
    }

    #[test]
    fn the_export_warning_defaults_to_cancel() {
        let _turn = super::super::health::tests::turn();
        let driver = std::thread::spawn(|| {
            let Some(dialog) = crate::dialog::wait_open("Export as CSV") else {
                return false;
            };
            // SAFETY: a query and a posted message to a message box of this process.
            unsafe {
                // DM_GETDEFID: the low word is the default button.
                let id = SendMessageW(dialog, WM_USER, 0, 0) as i32 & 0xffff;
                PostMessageW(dialog, WM_COMMAND, IDCANCEL as usize, 0);
                id == IDCANCEL
            }
        });
        assert!(!confirm_export(null_mut()));
        assert!(driver.join().unwrap_or(false));
    }
}
