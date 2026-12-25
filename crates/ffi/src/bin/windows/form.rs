//! A modal form built from an in-memory dialog template: notes, one-line text
//! boxes (optionally masked, optionally with a Browse button), check boxes and
//! drop-down lists. Each control is named for screen readers by the label that
//! precedes it. A checking function runs on OK; its message is shown inside
//! the form and the form stays open. Only the UI thread calls this, and the
//! window procedure only reads thread-local state, as `ui.rs` requires.
use super::dialog::{Template, wide};
use std::{cell::RefCell, ffi::OsString, os::windows::ffi::OsStringExt, path::PathBuf, ptr::null_mut};
use windows_sys::Win32::{
    Foundation::*,
    System::LibraryLoader::GetModuleHandleW,
    UI::{
        Controls::{
            BST_CHECKED,
            Dialogs::{
                GetOpenFileNameW, GetSaveFileNameW, OFN_DONTADDTORECENT, OFN_EXPLORER, OFN_FILEMUSTEXIST,
                OFN_NOCHANGEDIR, OFN_PATHMUSTEXIST, OPENFILENAMEW,
            },
            EM_EMPTYUNDOBUFFER, EM_SETLIMITTEXT,
        },
        Input::KeyboardAndMouse::SetFocus,
        WindowsAndMessaging::*,
    },
};
use zeroize::{Zeroize, Zeroizing};

const EDIT_BASE: u16 = 2000;
const BROWSE_BASE: u16 = 3000;
const ERROR_ID: u16 = 1500;
const WIDTH: i16 = 300;
const BOX_TEXT_LIMIT: usize = 4096;

/// Which file dialog a Browse button opens.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Browse {
    /// Choose where a new KDBX file goes.
    NewDatabase,
    /// Choose an existing key file, or where a new one goes when the drop-down
    /// list at this item index says "create" (its choice 2).
    KeyFile(usize),
}

pub enum Item {
    /// Static text that wraps.
    Note(String),
    Edit {
        label: String,
        initial: String,
        masked: bool,
        browse: Option<Browse>,
    },
    Check {
        label: String,
        initial: bool,
    },
    /// A switch that is not available here: shown unchecked and greyed out, with the reason as
    /// its text. Its answer is always `false`.
    Unavailable(String),
    Combo {
        label: String,
        items: Vec<String>,
        selected: usize,
    },
}

/// What the user entered, one slot per item (unused slots stay empty).
#[derive(Default)]
pub struct Answers {
    texts: Vec<Zeroizing<String>>,
    checks: Vec<bool>,
    choices: Vec<usize>,
}

impl Answers {
    pub fn blank(count: usize) -> Self {
        Self {
            texts: (0..count).map(|_| Zeroizing::new(String::new())).collect(),
            checks: vec![false; count],
            choices: vec![0; count],
        }
    }
    pub fn text(&self, item: usize) -> &str {
        self.texts.get(item).map_or("", |t| t.as_str())
    }
    pub fn check(&self, item: usize) -> bool {
        self.checks.get(item).copied().unwrap_or(false)
    }
    pub fn choice(&self, item: usize) -> usize {
        self.choices.get(item).copied().unwrap_or(0)
    }
}

struct State {
    items: Vec<Item>,
    check: fn(&Answers) -> Result<(), String>,
    confirm: fn(HWND, &Answers) -> bool,
    answers: Option<Answers>,
}
thread_local! { static STATE: RefCell<Option<State>> = const { RefCell::new(None) }; }

fn control(dialog: HWND, id: u16) -> HWND {
    // SAFETY: a lookup of a child of this dialog.
    unsafe { GetDlgItem(dialog, i32::from(id)) }
}

fn read_text(edit: HWND) -> Zeroizing<String> {
    // SAFETY: a synchronous read of an edit control of this dialog.
    unsafe {
        let n = GetWindowTextLengthW(edit).max(0) as usize;
        let mut buffer = vec![0u16; n + 1];
        let got = GetWindowTextW(edit, buffer.as_mut_ptr(), buffer.len() as i32).max(0);
        buffer.truncate(got as usize);
        let text = String::from_utf16_lossy(&buffer);
        buffer.zeroize();
        Zeroizing::new(text)
    }
}

/// Everything typed or chosen now.
fn collect(dialog: HWND, items: &[Item]) -> Answers {
    let mut answers = Answers::blank(items.len());
    for (i, item) in items.iter().enumerate() {
        let id = EDIT_BASE + i as u16;
        // SAFETY: reads of this dialog's own controls.
        unsafe {
            match item {
                Item::Edit { .. } => {
                    if let Some(slot) = answers.texts.get_mut(i) {
                        *slot = read_text(control(dialog, id));
                    }
                }
                Item::Check { .. } => {
                    if let Some(slot) = answers.checks.get_mut(i) {
                        *slot = SendMessageW(control(dialog, id), BM_GETCHECK, 0, 0) == BST_CHECKED as isize;
                    }
                }
                Item::Combo { .. } => {
                    let chosen = SendMessageW(control(dialog, id), CB_GETCURSEL, 0, 0);
                    if let Some(slot) = answers.choices.get_mut(i) {
                        *slot = usize::try_from(chosen).unwrap_or(0);
                    }
                }
                Item::Note(_) | Item::Unavailable(_) => {}
            }
        }
    }
    answers
}

/// Empty every masked box before the dialog goes away.
fn wipe(dialog: HWND, items: &[Item]) {
    for (i, item) in items.iter().enumerate() {
        if matches!(item, Item::Edit { masked: true, .. }) {
            // SAFETY: the control belongs to this dialog; its undo buffer would keep the text.
            unsafe {
                let edit = control(dialog, EDIT_BASE + i as u16);
                SetWindowTextW(edit, wide("").as_ptr());
                SendMessageW(edit, EM_EMPTYUNDOBUFFER, 0, 0);
            }
        }
    }
}

fn show_error(dialog: HWND, message: &str) {
    // SAFETY: the error line belongs to this dialog.
    unsafe { SetWindowTextW(control(dialog, ERROR_ID), wide(message).as_ptr()) };
}

unsafe extern "system" fn procedure(hwnd: HWND, msg: u32, wp: WPARAM, _lp: LPARAM) -> isize {
    match msg {
        WM_INITDIALOG => {
            let mut first = None;
            STATE.with_borrow(|state| {
                let Some(s) = state else { return };
                for (i, item) in s.items.iter().enumerate() {
                    let id = EDIT_BASE + i as u16;
                    // SAFETY: hwnd is the dialog Windows is creating on this thread.
                    unsafe {
                        let c = control(hwnd, id);
                        match item {
                            Item::Edit { initial, .. } => {
                                SendMessageW(c, EM_SETLIMITTEXT, BOX_TEXT_LIMIT, 0);
                                SetWindowTextW(c, wide(initial).as_ptr());
                                first.get_or_insert(c);
                            }
                            Item::Check { initial, .. } => {
                                SendMessageW(c, BM_SETCHECK, usize::from(*initial), 0);
                                first.get_or_insert(c);
                            }
                            Item::Combo { items, selected, .. } => {
                                for text in items {
                                    SendMessageW(c, CB_ADDSTRING, 0, wide(text).as_ptr() as isize);
                                }
                                SendMessageW(c, CB_SETCURSEL, *selected, 0);
                                first.get_or_insert(c);
                            }
                            Item::Note(_) | Item::Unavailable(_) => {}
                        }
                    }
                }
            });
            if let Some(c) = first {
                // SAFETY: focus moves to a control of this dialog.
                unsafe { SetFocus(c) };
            }
            super::modal::arm(hwnd);
            0 // focus was set above
        }
        WM_TIMER => {
            // A lock, suspend or the idle time is waiting behind this form: take the Cancel
            // path, which wipes the masked boxes.
            if super::modal::on_timer(hwnd, wp) {
                // SAFETY: the same window procedure, on the same thread, for the Cancel path.
                return unsafe { procedure(hwnd, WM_COMMAND, IDCANCEL as usize, 0) };
            }
            0
        }
        WM_COMMAND => {
            super::modal::touch();
            let id = (wp & 0xffff) as u16;
            if i32::from(id) == IDOK {
                // Read first and check outside the borrow: the checking function is
                // plain data work, but never hold the state across a nested loop.
                let Some((answers, check, confirm)) =
                    STATE.with_borrow(|s| s.as_ref().map(|s| (collect(hwnd, &s.items), s.check, s.confirm)))
                else {
                    return 0;
                };
                match check(&answers) {
                    Err(message) => show_error(hwnd, &message),
                    // A question over the form: No, or a lock meanwhile, does not accept it.
                    Ok(()) if !confirm(hwnd, &answers) || super::modal::lock_requested() => {
                        show_error(hwnd, "")
                    }
                    Ok(()) => {
                        STATE.with_borrow_mut(|s| {
                            if let Some(s) = s {
                                wipe(hwnd, &s.items);
                                s.answers = Some(answers);
                            }
                        });
                        // SAFETY: closes this dialog.
                        unsafe { EndDialog(hwnd, 1) };
                    }
                }
                1
            } else if i32::from(id) == IDCANCEL {
                STATE.with_borrow(|s| {
                    if let Some(s) = s {
                        wipe(hwnd, &s.items);
                    }
                });
                // SAFETY: closes this dialog.
                unsafe { EndDialog(hwnd, 0) };
                1
            } else if (BROWSE_BASE..BROWSE_BASE + 200).contains(&id) {
                browse(hwnd, usize::from(id - BROWSE_BASE));
                1
            } else {
                0
            }
        }
        _ => 0,
    }
}

/// A Browse button was pressed: fill the box beside it.
fn browse(dialog: HWND, item: usize) {
    let kind = STATE.with_borrow(|s| {
        s.as_ref().and_then(|s| match s.items.get(item) {
            Some(Item::Edit { browse, .. }) => *browse,
            _ => None,
        })
    });
    let Some(kind) = kind else { return };
    let chosen = match kind {
        Browse::NewDatabase => pick(dialog, File::NewDatabase),
        Browse::KeyFile(mode) => {
            // SAFETY: reads the drop-down list of this dialog.
            let creating =
                unsafe { SendMessageW(control(dialog, EDIT_BASE + mode as u16), CB_GETCURSEL, 0, 0) } == 2;
            pick(dialog, if creating { File::NewKey } else { File::ExistingKey })
        }
    };
    if let Some(path) = chosen {
        // SAFETY: the box belongs to this dialog.
        unsafe {
            SetWindowTextW(
                control(dialog, EDIT_BASE + item as u16),
                wide(&path.to_string_lossy()).as_ptr(),
            );
        }
    }
}

#[derive(Clone, Copy)]
enum File {
    NewDatabase,
    NewKey,
    ExistingKey,
}

fn pick(owner: HWND, kind: File) -> Option<PathBuf> {
    let mut buffer = vec![0u16; 32768];
    let (filter, title, ext, save) = match kind {
        File::NewDatabase => (
            wide_filter(&["KeePass databases", "*.kdbx"]),
            wide("Choose a new database file"),
            wide("kdbx"),
            true,
        ),
        File::NewKey => (
            wide_filter(&["Key files", "*.keyx"]),
            wide("Choose a new key file"),
            wide("keyx"),
            true,
        ),
        File::ExistingKey => (
            wide_filter(&["Key files", "*.key;*.keyx", "All files", "*.*"]),
            wide("Choose a key file"),
            Vec::new(),
            false,
        ),
    };
    let mut dialog = OPENFILENAMEW {
        lStructSize: size_of::<OPENFILENAMEW>() as u32,
        hwndOwner: owner,
        lpstrFile: buffer.as_mut_ptr(),
        nMaxFile: buffer.len() as u32,
        lpstrFilter: filter.as_ptr(),
        lpstrTitle: title.as_ptr(),
        lpstrDefExt: if ext.is_empty() {
            std::ptr::null()
        } else {
            ext.as_ptr()
        },
        Flags: OFN_EXPLORER
            | OFN_PATHMUSTEXIST
            | OFN_DONTADDTORECENT
            | OFN_NOCHANGEDIR
            | if save { 0 } else { OFN_FILEMUSTEXIST },
        ..Default::default()
    };
    let _guard = super::modal::Guard::file_dialog(owner);
    // SAFETY: the file dialog is modal and all buffers outlive it.
    let ok = unsafe {
        if save {
            GetSaveFileNameW(&mut dialog)
        } else {
            GetOpenFileNameW(&mut dialog)
        }
    };
    if ok == 0 {
        return None;
    }
    Some(OsString::from_wide(buffer.split(|c| *c == 0).next()?).into())
}

/// `["Name", "*.ext", ...]` as a double-terminated filter string.
fn wide_filter(parts: &[&str]) -> Vec<u16> {
    let mut out = Vec::new();
    for part in parts {
        out.extend(part.encode_utf16());
        out.push(0);
    }
    out.push(0);
    out
}

/// Rough number of text lines `text` takes in a box of `columns` characters.
fn lines(text: &str, columns: usize) -> i16 {
    text.split('\n')
        .map(|line| line.chars().count().div_ceil(columns).max(1))
        .sum::<usize>()
        .min(12) as i16
}

fn build(title: &str, items: &[Item], ok: &str) -> Template {
    let mut rows = 7i16;
    for item in items {
        rows += match item {
            Item::Note(text) => lines(text, 58) * 9 + 5,
            Item::Edit { .. } | Item::Combo { .. } => 29,
            Item::Check { .. } => 16,
            Item::Unavailable(text) => lines(text, 58) * 9 + 7,
        };
    }
    let error_y = rows;
    let button_y = rows + 24;
    Template::build(title, [WIDTH, button_y + 21], |t| {
        let mut count = 0u16;
        let mut y = 7i16;
        for (i, item) in items.iter().enumerate() {
            let id = EDIT_BASE + i as u16;
            match item {
                Item::Note(text) => {
                    let height = lines(text, 58) * 9;
                    t.item(0x0082, 0, 0xFFFF, [7, y, WIDTH - 14, height], text);
                    y += height + 5;
                    count += 1;
                }
                Item::Edit {
                    label,
                    masked,
                    browse,
                    ..
                } => {
                    t.item(0x0082, 0, 0xFFFF, [7, y, WIDTH - 14, 10], label);
                    let width = if browse.is_some() { WIDTH - 85 } else { WIDTH - 14 };
                    t.item(
                        0x0081,
                        WS_TABSTOP
                            | WS_BORDER
                            | ES_AUTOHSCROLL as u32
                            | if *masked { ES_PASSWORD as u32 } else { 0 },
                        id,
                        [7, y + 11, width, 14],
                        "",
                    );
                    count += 2;
                    if browse.is_some() {
                        t.item(
                            0x0080,
                            BS_PUSHBUTTON as u32 | WS_TABSTOP,
                            BROWSE_BASE + i as u16,
                            [WIDTH - 72, y + 11, 65, 14],
                            "Browse…",
                        );
                        count += 1;
                    }
                    y += 29;
                }
                Item::Check { label, .. } => {
                    t.item(
                        0x0080,
                        BS_AUTOCHECKBOX as u32 | WS_TABSTOP,
                        id,
                        [7, y, WIDTH - 14, 12],
                        label,
                    );
                    y += 16;
                    count += 1;
                }
                Item::Unavailable(label) => {
                    t.item(
                        0x0080,
                        BS_AUTOCHECKBOX as u32 | WS_DISABLED,
                        id,
                        [7, y, WIDTH - 14, lines(label, 58) * 9 + 3],
                        label,
                    );
                    y += lines(label, 58) * 9 + 7;
                    count += 1;
                }
                Item::Combo { label, .. } => {
                    t.item(0x0082, 0, 0xFFFF, [7, y, WIDTH - 14, 10], label);
                    t.item(
                        0x0085,
                        WS_TABSTOP | WS_VSCROLL | CBS_DROPDOWNLIST as u32,
                        id,
                        [7, y + 11, WIDTH - 14, 90],
                        "",
                    );
                    y += 29;
                    count += 2;
                }
            }
        }
        // The message shown when a check fails; read by screen readers as text.
        t.item(0x0082, 0, ERROR_ID, [7, error_y, WIDTH - 14, 20], "");
        t.item(
            0x0080,
            BS_DEFPUSHBUTTON as u32 | WS_TABSTOP,
            IDOK as u16,
            [WIDTH - 112, button_y, 50, 14],
            ok,
        );
        t.item(
            0x0080,
            BS_PUSHBUTTON as u32 | WS_TABSTOP,
            IDCANCEL as u16,
            [WIDTH - 56, button_y, 50, 14],
            "Cancel",
        );
        count + 3
    })
}

/// Show the form. `check` runs on OK; an `Err` stays on screen as its message.
/// `None` on Cancel.
pub fn run(
    owner: HWND,
    title: &str,
    items: Vec<Item>,
    ok: &str,
    check: fn(&Answers) -> Result<(), String>,
) -> Option<Answers> {
    run_asking(owner, title, items, ok, check, |_, _| true)
}

/// As `run`; `confirm` may ask a question over the form once `check` is content. The form stays
/// open, with what was typed, when it returns `false`.
pub fn run_asking(
    owner: HWND,
    title: &str,
    items: Vec<Item>,
    ok: &str,
    check: fn(&Answers) -> Result<(), String>,
    confirm: fn(HWND, &Answers) -> bool,
) -> Option<Answers> {
    let template = build(title, &items, ok);
    STATE.with_borrow_mut(|s| {
        *s = Some(State {
            items,
            check,
            confirm,
            answers: None,
        });
    });
    let aligned = template.aligned();
    // SAFETY: the template outlives the call; the procedure only reads thread-local state.
    let result = unsafe {
        DialogBoxIndirectParamW(
            GetModuleHandleW(null_mut()),
            aligned.as_ptr().cast(),
            owner,
            Some(procedure),
            0,
        )
    };
    let state = STATE.with_borrow_mut(Option::take);
    if result == 1 {
        state.and_then(|s| s.answers)
    } else {
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    use crate::dialog::wait_open as find;

    fn same(a: &Answers) -> Result<(), String> {
        if a.text(1) == a.text(2) {
            Ok(())
        } else {
            Err("The two passwords differ.".into())
        }
    }

    fn items() -> Vec<Item> {
        vec![
            Item::Note("Both password boxes must match.".into()),
            Item::Edit {
                label: "Password".into(),
                initial: String::new(),
                masked: true,
                browse: None,
            },
            Item::Edit {
                label: "Repeat".into(),
                initial: "x".into(),
                masked: true,
                browse: Some(Browse::NewDatabase),
            },
            Item::Check {
                label: "Tick".into(),
                initial: false,
            },
            Item::Combo {
                label: "Choose".into(),
                items: vec!["a".into(), "b".into(), "c".into()],
                selected: 0,
            },
        ]
    }

    #[test]
    fn form_checks_before_closing_and_returns_every_answer() {
        let driver = std::thread::spawn(|| {
            let Some(dialog) = find("Test form") else {
                return false;
            };
            // SAFETY: messages to a dialog of this process.
            unsafe {
                let set = |item: u16, text: &str| {
                    SendMessageW(
                        control(dialog, EDIT_BASE + item),
                        WM_SETTEXT,
                        0,
                        wide(text).as_ptr() as isize,
                    );
                };
                set(1, "Café 測試");
                // "x" differs: the form must stay open and say why.
                SendMessageW(dialog, WM_COMMAND, IDOK as usize, 0);
                let shown = read_text(control(dialog, ERROR_ID));
                if shown.as_str() != "The two passwords differ." || IsWindow(dialog) == 0 {
                    PostMessageW(dialog, WM_COMMAND, IDCANCEL as usize, 0);
                    return false;
                }
                set(2, "Café 測試");
                SendMessageW(control(dialog, EDIT_BASE + 3), BM_SETCHECK, 1, 0);
                SendMessageW(control(dialog, EDIT_BASE + 4), CB_SETCURSEL, 2, 0);
                PostMessageW(dialog, WM_COMMAND, IDOK as usize, 0);
            }
            true
        });
        let answers = run(null_mut(), "Test form", items(), "OK", same);
        assert!(driver.join().unwrap_or(false));
        assert!(answers.is_some());
        let answers = answers.unwrap_or_default();
        assert_eq!(answers.text(1), "Café 測試");
        assert_eq!(answers.text(2), "Café 測試");
        assert!(answers.check(3));
        assert_eq!(answers.choice(4), 2);
    }

    #[test]
    fn form_cancel_returns_nothing() {
        let driver = std::thread::spawn(|| {
            let Some(dialog) = find("Test form cancel") else {
                return false;
            };
            // SAFETY: a posted message to a dialog of this process.
            unsafe { PostMessageW(dialog, WM_COMMAND, IDCANCEL as usize, 0) };
            true
        });
        assert!(run(null_mut(), "Test form cancel", items(), "OK", same).is_none());
        assert!(driver.join().unwrap_or(false));
    }
}
