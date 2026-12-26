//! A modal form built from an in-memory dialog template: notes, one-line text
//! boxes (optionally masked, optionally with a Browse button), check boxes and
//! drop-down lists. Each control is named for screen readers by the label that
//! precedes it. A checking function runs on OK; its message is shown inside
//! the form and the form stays open. Only the UI thread calls this, and the
//! window procedure only reads thread-local state, as `ui.rs` requires.
use super::dialog::{self, Template, wide};
use super::{
    draw,
    theme::{self, Face, Tone, px},
};
use std::{cell::RefCell, ffi::OsString, os::windows::ffi::OsStringExt, path::PathBuf, ptr::null_mut};
use windows_sys::Win32::{
    Foundation::*,
    Graphics::Gdi::{DT_NOPREFIX, InvalidateRect},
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
/// An ampersand is only itself. From winuser.h.
const SS_NOPREFIX: u32 = 0x80;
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
    /// The name of the items that follow it.
    Heading(&'static str),
    /// A number of up to four digits, in a small box beside its label.
    Number {
        label: String,
        initial: String,
    },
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
                Item::Edit { .. } | Item::Number { .. } => {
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
                Item::Note(_) | Item::Heading(_) | Item::Unavailable(_) => {}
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
                            Item::Edit { initial, .. } | Item::Number { initial, .. } => {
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
                            Item::Note(_) | Item::Heading(_) | Item::Unavailable(_) => {}
                        }
                    }
                }
            });
            if let Some(c) = first {
                // SAFETY: focus moves to a control of this dialog.
                unsafe { SetFocus(c) };
            }
            super::modal::arm(hwnd);
            STATE.with_borrow(|s| {
                if let Some(s) = s {
                    arrange(hwnd, &s.items);
                }
            });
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

/// Put every item in its place, as high as its text needs at this width, and give the form the
/// size of it all. In a form that would be higher than the screen the labels go beside the boxes.
fn arrange(dialog: HWND, items: &[Item]) {
    let room = dialog::room(dialog) - px(60);
    if place(dialog, items, px(480), 0) > room {
        place(dialog, items, px(640), px(200));
    }
}

/// `column`: the width of the labels when they are beside their boxes, or 0.
fn place(dialog: HWND, items: &[Item], width: i32, column: i32) -> i32 {
    let left = px(dialog::MARGIN);
    let wide = width - 2 * left;
    let tall = |text: &str, face: Face, width: i32, flags: u32| {
        let text: Vec<u16> = text.encode_utf16().collect();
        draw::measure(&text, face, Some(width), flags).cy
    };
    let put = |c: HWND, x: i32, y: i32, w: i32, h: i32| {
        // SAFETY: a control of this dialog.
        unsafe { MoveWindow(c, x, y, w, h, 0) };
    };
    // The label of a box is the control just before it, for screen readers too.
    // SAFETY: a plain query.
    let before = |c: HWND| unsafe { GetWindow(c, GW_HWNDPREV) };
    let line = theme::line_height(Face::Body);
    let mut y = px(20);
    let mut headed = false;
    for (i, item) in items.iter().enumerate() {
        let c = control(dialog, EDIT_BASE + i as u16);
        let label = |y: i32, text: &str| {
            let label = before(c);
            theme::style_text(label, Face::Body, Tone::Plain, true);
            if column > 0 {
                let h = tall(text, Face::Body, column - px(12), 0);
                put(label, left, y + ((px(36) - h) / 2).max(0), column - px(12), h);
                return y;
            }
            let h = tall(text, Face::Body, wide, 0);
            put(label, left, y, wide, h);
            y + h + px(5)
        };
        let between = if column > 0 { px(8) } else { px(14) };
        match item {
            Item::Note(text) => {
                theme::style_text(c, Face::Body, Tone::Quiet, true);
                let h = tall(text, Face::Body, wide, DT_NOPREFIX);
                put(c, left, y, wide, h);
                y += h + px(14);
            }
            Item::Heading(text) => {
                if headed {
                    y += px(8);
                }
                headed = true;
                theme::style_text(c, Face::Strong, Tone::Plain, true);
                let h = tall(text, Face::Strong, wide, DT_NOPREFIX);
                put(c, left, y, wide, h);
                y += h + px(8);
            }
            Item::Number { label, .. } => {
                let (text, small) = (before(c), px(72));
                theme::style_text(text, Face::Body, Tone::Plain, true);
                let room = wide - small - px(16);
                let h = tall(label, Face::Body, room, 0);
                let row = h.max(px(34));
                put(text, left, y + (row - h) / 2, room, h);
                let frame = draw::rect(left + wide - small, y + (row - px(34)) / 2, small, px(34));
                theme::place_edit(c, &frame, 0, 0);
                y += row + px(8);
            }
            Item::Edit {
                label: text, browse, ..
            } => {
                y = label(y, text);
                let button = if browse.is_some() { px(96 + 8) } else { 0 };
                let frame = draw::rect(left + column, y, wide - column - button, px(36));
                theme::place_edit(c, &frame, 0, 0);
                if browse.is_some() {
                    let b = control(dialog, BROWSE_BASE + i as u16);
                    put(b, left + wide - px(96), y, px(96), px(36));
                }
                y += px(36) + between;
            }
            Item::Check { label: text, .. } | Item::Unavailable(text) => {
                let h = tall(text, Face::Body, wide - px(27), 0).max(line) + px(6);
                put(c, left, y, wide, h);
                y += h + px(5);
            }
            Item::Combo { label: text, .. } => {
                y = label(y, text);
                // The height of the open list.
                put(c, left + column, y + px(2), wide - column, px(260));
                y += px(36) + between;
            }
        }
    }
    let error = control(dialog, ERROR_ID);
    theme::style_text(error, Face::Body, Tone::Danger, true);
    put(error, left, y, wide, 2 * line);
    y += 2 * line + px(8);
    for (id, x) in [(IDCANCEL, 104), (IDOK, 104 + 8 + 104)] {
        let button = control(dialog, id as u16);
        put(button, left + wide - px(x), y, px(104), px(34));
    }
    let height = y + px(34) + px(20);
    dialog::resize(dialog, width, height);
    // SAFETY: draws the frames of the boxes where they are now.
    unsafe { InvalidateRect(dialog, std::ptr::null(), 1) };
    height
}

/// The controls of the form. Their places are set by [`arrange`], in pixels.
fn build(title: &str, items: &[Item], ok: &str) -> Template {
    const TEXT: u16 = 0x0082;
    const PLACE: [i16; 4] = [0; 4];
    Template::build(title, [200, 100], |t| {
        let mut count = 0u16;
        for (i, item) in items.iter().enumerate() {
            let id = EDIT_BASE + i as u16;
            let edit = WS_TABSTOP | ES_AUTOHSCROLL as u32;
            count += match item {
                Item::Note(text) => {
                    t.item(TEXT, SS_NOPREFIX, id, PLACE, text);
                    1
                }
                Item::Heading(text) => {
                    t.item(TEXT, SS_NOPREFIX, id, PLACE, text);
                    1
                }
                Item::Number { label, .. } => {
                    t.item(TEXT, 0, 0xFFFF, PLACE, label);
                    t.item(0x0081, edit, id, PLACE, "");
                    2
                }
                Item::Edit {
                    label,
                    masked,
                    browse,
                    ..
                } => {
                    t.item(TEXT, 0, 0xFFFF, PLACE, label);
                    let masked = if *masked { ES_PASSWORD as u32 } else { 0 };
                    t.item(0x0081, edit | masked, id, PLACE, "");
                    if browse.is_some() {
                        t.item(
                            0x0080,
                            BS_PUSHBUTTON as u32 | WS_TABSTOP,
                            BROWSE_BASE + i as u16,
                            PLACE,
                            "Browse…",
                        );
                    }
                    2 + u16::from(browse.is_some())
                }
                Item::Check { label, .. } => {
                    t.item(0x0080, BS_AUTOCHECKBOX as u32 | WS_TABSTOP, id, PLACE, label);
                    1
                }
                Item::Unavailable(label) => {
                    t.item(0x0080, BS_AUTOCHECKBOX as u32 | WS_DISABLED, id, PLACE, label);
                    1
                }
                Item::Combo { label, .. } => {
                    t.item(TEXT, 0, 0xFFFF, PLACE, label);
                    t.item(
                        0x0085,
                        WS_TABSTOP | WS_VSCROLL | CBS_DROPDOWNLIST as u32,
                        id,
                        PLACE,
                        "",
                    );
                    2
                }
            };
        }
        // The message shown when a check fails; read by screen readers as text.
        t.item(TEXT, SS_NOPREFIX, ERROR_ID, PLACE, "");
        t.item(
            0x0080,
            BS_DEFPUSHBUTTON as u32 | WS_TABSTOP,
            IDOK as u16,
            PLACE,
            ok,
        );
        t.item(
            0x0080,
            BS_PUSHBUTTON as u32 | WS_TABSTOP,
            IDCANCEL as u16,
            PLACE,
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
