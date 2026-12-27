//! Import from another program's export and the unencrypted CSV export: what the window says,
//! the bounded read, the write of a new file, and the summary shown before an import. An
//! exported file holds passwords: nothing here logs a name, a path or a value. Only the UI
//! thread opens the dialogs.
use super::{
    dialog::{Template, wide},
    modal,
};
use kpz_ffi::ImportSummary;
pub use kpz_ffi::desktop::transfer::*;
use std::{cell::RefCell, ffi::OsString, os::windows::ffi::OsStringExt, path::PathBuf, ptr::null_mut};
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

pub const TITLE: &str = "Import";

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

/// What would happen, then the buttons.
fn arrange(hwnd: HWND) {
    use crate::{
        dialog::{self, MARGIN},
        draw,
        theme::{self, Face, Tone, px},
        widgets,
    };
    use windows_sys::Win32::Graphics::Gdi::DT_NOPREFIX;
    // SAFETY: the controls belong to this dialog.
    unsafe {
        let text = GetDlgItem(hwnd, i32::from(TEXT));
        theme::style_text(text, Face::Body, Tone::Plain, true);
        let words = crate::control::Control(text).input().unwrap_or_default();
        let units: Vec<u16> = words.encode_utf16().collect();
        let width = px(460);
        let wide = width - 2 * px(MARGIN);
        let h = draw::measure(&units, Face::Body, Some(wide), DT_NOPREFIX).cy;
        MoveWindow(text, px(MARGIN), px(20), wide, h, 0);
        widgets::dress(hwnd);
        let buttons = [
            (GetDlgItem(hwnd, IDCANCEL), px(104)),
            (GetDlgItem(hwnd, IDOK), px(104)),
        ];
        dialog::footer(hwnd, width, px(20) + h + px(16), &buttons);
    }
}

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
            arrange(hwnd);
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
    use kpz_ffi::desktop::attachments;
    use kpz_ffi::{ImportError, ImportFormat, SecretBytes, Vault};
    use std::fs;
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
