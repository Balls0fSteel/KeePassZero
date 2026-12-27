//! A modal form built from an in-memory dialog template: notes, one-line text
//! boxes (optionally masked, optionally with a Browse button), check boxes and
//! drop-down lists. Each control is named for screen readers by the label that
//! precedes it. A check box is drawn as a switch. A form with headings is laid
//! out in cards, one for each heading, in two columns or scrolling when it would
//! not fit the screen. A checking function runs on OK; its message is shown inside
//! the form and the form stays open. Only the UI thread calls this, and the
//! window procedure only reads thread-local state, as `ui.rs` requires.
use super::dialog::{self, Template, wide};
use super::{
    draw,
    theme::{self, Face, Tone, px},
    widgets,
};
use std::{cell::RefCell, ffi::OsString, os::windows::ffi::OsStringExt, path::PathBuf, ptr::null_mut};
use windows_sys::Win32::{
    Foundation::*,
    Graphics::Gdi::{DT_NOPREFIX, InvalidateRect},
    System::LibraryLoader::GetModuleHandleW,
    UI::{
        Controls::SetScrollInfo,
        Controls::{
            BST_CHECKED,
            Dialogs::{
                GetOpenFileNameW, GetSaveFileNameW, OFN_DONTADDTORECENT, OFN_EXPLORER, OFN_FILEMUSTEXIST,
                OFN_NOCHANGEDIR, OFN_PATHMUSTEXIST, OPENFILENAMEW,
            },
            EM_EMPTYUNDOBUFFER, EM_SETLIMITTEXT,
        },
        Input::KeyboardAndMouse::SetFocus,
        Shell::{DefSubclassProc, RemoveWindowSubclass, SetWindowSubclass},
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
    /// A small explanation of the item before it.
    Hint(&'static str),
    /// A number of up to four digits, in a small box beside its label.
    Number {
        label: String,
        initial: String,
        /// What it counts, after the box.
        unit: &'static str,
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
                Item::Note(_) | Item::Heading(_) | Item::Hint(_) | Item::Unavailable(_) => {}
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
                            Item::Note(_) | Item::Heading(_) | Item::Hint(_) | Item::Unavailable(_) => {}
                        }
                    }
                }
            });
            super::modal::arm(hwnd);
            widgets::dress(hwnd);
            STATE.with_borrow(|s| {
                if let Some(s) = s {
                    pictures(hwnd, &s.items);
                    arrange(hwnd, &s.items);
                }
            });
            if let Some(c) = first {
                // SAFETY: focus moves to a control of this dialog.
                unsafe { SetFocus(c) };
            }
            0 // focus was set above
        }
        WM_VSCROLL => {
            let (top, page) = scrolled(hwnd);
            let line = px(40);
            let to = match i32::from((wp & 0xffff) as u16) {
                SB_LINEUP => top - line,
                SB_LINEDOWN => top + line,
                SB_PAGEUP => top - page,
                SB_PAGEDOWN => top + page,
                SB_THUMBTRACK | SB_THUMBPOSITION => (wp >> 16) as i32,
                _ => top,
            };
            scroll(hwnd, to);
            0
        }
        WM_MOUSEWHEEL => {
            let turned = i32::from((wp >> 16) as u16 as i16);
            scroll(hwnd, scrolled(hwnd).0 - turned * px(48) / 120);
            0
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

/// The switches and drop-down lists.
fn pictures(dialog: HWND, items: &[Item]) {
    for (i, item) in items.iter().enumerate() {
        let c = control(dialog, EDIT_BASE + i as u16);
        match item {
            Item::Check { .. } | Item::Unavailable(_) => widgets::switch(c),
            Item::Combo { .. } => widgets::dropdown(c),
            _ => {}
        }
        // A control that gets the focus is scrolled into view.
        // SAFETY: a control of this dialog; the subclass removes itself with it.
        unsafe { SetWindowSubclass(c, Some(followed), 7, 0) };
    }
}

unsafe extern "system" fn followed(
    window: HWND,
    msg: u32,
    wp: WPARAM,
    lp: LPARAM,
    id: usize,
    _: usize,
) -> LRESULT {
    // SAFETY: the arguments of this very call.
    unsafe {
        if msg == WM_NCDESTROY {
            RemoveWindowSubclass(window, Some(followed), id);
        }
        let result = DefSubclassProc(window, msg, wp, lp);
        if msg == WM_SETFOCUS {
            let dialog = GetParent(window);
            let place = theme::place_of(window);
            let (top, page) = scrolled(dialog);
            if page > 0 {
                let room = px(48);
                if place.top < room {
                    scroll(dialog, top + place.top - room);
                } else if place.bottom > page - room {
                    scroll(dialog, top + place.bottom - page + room);
                }
            }
        }
        result
    }
}

/// How far a form that does not fit is scrolled, and the height of its window; `(0, 0)` else.
fn scrolled(dialog: HWND) -> (i32, i32) {
    // SAFETY: plain queries.
    unsafe {
        if GetWindowLongPtrW(dialog, GWL_STYLE) as u32 & WS_VSCROLL == 0 {
            return (0, 0);
        }
        let mut info = SCROLLINFO {
            cbSize: size_of::<SCROLLINFO>() as u32,
            fMask: SIF_ALL,
            ..Default::default()
        };
        GetScrollInfo(dialog, SB_VERT, &mut info);
        (info.nPos, info.nPage as i32)
    }
}

fn scroll(dialog: HWND, to: i32) {
    let (top, page) = scrolled(dialog);
    if page == 0 {
        return;
    }
    let info = SCROLLINFO {
        cbSize: size_of::<SCROLLINFO>() as u32,
        fMask: SIF_POS,
        nPos: to,
        ..Default::default()
    };
    // SAFETY: the dialog of this thread; its children move with what it shows.
    unsafe {
        SetScrollInfo(dialog, SB_VERT, &info, 1);
        let by = top - scrolled(dialog).0;
        if by != 0 {
            widgets::scroll_cards(dialog, by);
            ScrollWindowEx(
                dialog,
                0,
                by,
                std::ptr::null(),
                std::ptr::null(),
                null_mut(),
                std::ptr::null_mut(),
                SW_SCROLLCHILDREN,
            );
            InvalidateRect(dialog, std::ptr::null(), 1);
        }
    }
}

/// Put every item in its place, as high as its text needs at this width, and give the form the
/// size of it all. A form that would be higher than the screen is made wider: the cards in two
/// columns, else the labels beside the boxes. What still does not fit scrolls.
fn arrange(dialog: HWND, items: &[Item]) {
    let room = dialog::room(dialog) - px(60);
    let cards = items.iter().any(|i| matches!(i, Item::Heading(_)));
    let (width, height) = if cards {
        let mut width = px(500);
        let mut height = place_cards(dialog, items, width, 1);
        if height > room {
            width = px(900);
            height = place_cards(dialog, items, width, 2);
        }
        (width, height)
    } else {
        let mut width = px(480);
        let mut height = place(dialog, items, width, 0);
        if height > room {
            width = px(640);
            height = place(dialog, items, width, px(200));
        }
        (width, height)
    };
    if height > room {
        let info = SCROLLINFO {
            cbSize: size_of::<SCROLLINFO>() as u32,
            fMask: SIF_RANGE | SIF_PAGE | SIF_POS,
            nMax: height - 1,
            nPage: room as u32,
            ..Default::default()
        };
        // SAFETY: the dialog of this thread.
        unsafe {
            let style = GetWindowLongPtrW(dialog, GWL_STYLE) | WS_VSCROLL as isize;
            SetWindowLongPtrW(dialog, GWL_STYLE, style);
            SetScrollInfo(dialog, SB_VERT, &info, 1);
            dialog::resize(dialog, width + GetSystemMetrics(SM_CXVSCROLL), room);
        }
    } else {
        dialog::resize(dialog, width, height);
    }
    // SAFETY: draws the frames of the boxes where they are now.
    unsafe { InvalidateRect(dialog, std::ptr::null(), 1) };
}

fn tall(text: &str, face: Face, width: i32, flags: u32) -> i32 {
    let text: Vec<u16> = text.encode_utf16().collect();
    draw::measure(&text, face, Some(width), flags).cy
}

fn put(c: HWND, x: i32, y: i32, w: i32, h: i32) {
    // SAFETY: a control of this dialog.
    unsafe { MoveWindow(c, x, y, w, h, 0) };
}

/// The next control in the dialog: the label of a box is the one before it, for screen readers
/// too, and the unit of a number the one after it.
fn beside(c: HWND, side: u32) -> HWND {
    // SAFETY: a plain query.
    unsafe { GetWindow(c, side) }
}

/// One card from `y` on, for the items `from..to`, whose first is its heading. Returns where it
/// ends.
fn place_card(
    dialog: HWND,
    items: &[Item],
    (from, to): (usize, usize),
    (x, mut y, width): (i32, i32, i32),
    cards: &mut widgets::Cards,
) -> i32 {
    let pad = px(16);
    let (left, wide) = (x + pad, width - 2 * pad);
    let switch = px(widgets::SWITCH.0 + 16);
    if let Some(Item::Heading(text)) = items.get(from) {
        let c = control(dialog, EDIT_BASE + from as u16);
        theme::style_text(c, Face::Strong, Tone::Plain, true);
        let h = tall(text, Face::Strong, width, DT_NOPREFIX);
        put(c, x + px(2), y, width - px(2), h);
        y += h + px(6);
    }
    let top = y;
    let mut rows = 0;
    for i in from + 1..to {
        let Some(item) = items.get(i) else { break };
        let c = control(dialog, EDIT_BASE + i as u16);
        let hinted = matches!(items.get(i + 1), Some(Item::Hint(_)));
        let after = if hinted { px(2) } else { px(12) };
        if let Item::Hint(text) = item {
            theme::style_text(c, Face::Small, Tone::Quiet, true);
            let room = wide - switch;
            let h = tall(text, Face::Small, room, DT_NOPREFIX);
            put(c, left, y, room, h);
            y += h + px(12);
            continue;
        }
        if rows > 0 {
            cards
                .rules
                .push(draw::rect(x + px(1), y, width - px(2), px(1).max(1)));
        }
        rows += 1;
        y += px(12);
        match item {
            Item::Number { label, unit, .. } => {
                let (text, after_box, small) = (beside(c, GW_HWNDPREV), beside(c, GW_HWNDNEXT), px(64));
                theme::style_text(text, Face::Body, Tone::Plain, true);
                theme::style_text(after_box, Face::Body, Tone::Quiet, true);
                let count = px(64);
                let room = wide - small - count - px(20);
                let h = tall(label, Face::Body, room, 0);
                let row = h.max(px(32));
                put(text, left, y + (row - h) / 2, room, h);
                let frame = draw::rect(
                    left + wide - count - small - px(8),
                    y + (row - px(32)) / 2,
                    small,
                    px(32),
                );
                theme::place_edit(c, &frame, 0, 0);
                let line = tall(unit, Face::Body, count, 0);
                put(after_box, left + wide - count, y + (row - line) / 2, count, line);
                y += row + after;
            }
            Item::Check { label: text, .. } | Item::Unavailable(text) => {
                let h = tall(text, Face::Body, wide - switch, 0).max(px(20)) + px(4);
                put(c, left, y, wide, h);
                y += h + after;
            }
            Item::Combo { label: text, .. } | Item::Edit { label: text, .. } => {
                let label = beside(c, GW_HWNDPREV);
                theme::style_text(label, Face::Body, Tone::Plain, true);
                let h = tall(text, Face::Body, wide, 0);
                put(label, left, y, wide, h);
                y += h + px(6);
                if matches!(item, Item::Combo { .. }) {
                    put(c, left, y, wide, px(260));
                    y += px(34) + after;
                } else {
                    theme::place_edit(c, &draw::rect(left, y, wide, px(34)), 0, 0);
                    y += px(34) + after;
                }
            }
            Item::Note(text) => {
                theme::style_text(c, Face::Body, Tone::Quiet, true);
                let h = tall(text, Face::Body, wide, DT_NOPREFIX);
                put(c, left, y, wide, h);
                y += h + after;
            }
            Item::Heading(_) | Item::Hint(_) => {}
        }
    }
    cards.cards.push(RECT {
        left: x,
        top,
        right: x + width,
        bottom: y,
    });
    y
}

/// The cards in one or two columns, then what is said about all of them, then the buttons.
/// Returns the height.
fn place_cards(dialog: HWND, items: &[Item], width: i32, columns: usize) -> i32 {
    let margin = px(dialog::MARGIN);
    let gap = px(20);
    let column = (width - 2 * margin - (columns as i32 - 1) * gap) / columns as i32;
    // The notes after the last card belong to the whole form.
    let tail = items.len()
        - items
            .iter()
            .rev()
            .take_while(|i| matches!(i, Item::Note(_)))
            .count();
    let heads: Vec<usize> = (0..tail)
        .filter(|i| matches!(items.get(*i), Some(Item::Heading(_))))
        .collect();
    let sections: Vec<(usize, usize)> = heads
        .iter()
        .enumerate()
        .map(|(n, from)| (*from, heads.get(n + 1).copied().unwrap_or(tail)))
        .collect();
    let mut scratch = widgets::Cards::default();
    let heights: Vec<i32> = sections
        .iter()
        .map(|s| place_card(dialog, items, *s, (margin, 0, column), &mut scratch) + px(16))
        .collect();
    // Where the second column starts: so that the higher one is as low as can be.
    let split = if columns == 2 {
        (1..sections.len())
            .min_by_key(|k| {
                let first: i32 = heights.iter().take(*k).sum();
                first.max(heights.iter().sum::<i32>() - first)
            })
            .unwrap_or(sections.len())
    } else {
        sections.len()
    };
    let mut cards = widgets::Cards::default();
    let start = px(16);
    let (mut y, mut bottom) = (start, start);
    let mut x = margin;
    for (n, section) in sections.iter().enumerate() {
        if n == split {
            x += column + gap;
            y = start;
        }
        y = place_card(dialog, items, *section, (x, y, column), &mut cards) + px(16);
        bottom = bottom.max(y);
    }
    let mut y = bottom;
    let wide = width - 2 * margin;
    for (i, item) in items.iter().enumerate().skip(tail) {
        if let Item::Note(text) = item {
            let c = control(dialog, EDIT_BASE + i as u16);
            theme::style_text(c, Face::Small, Tone::Quiet, true);
            let h = tall(text, Face::Small, wide, DT_NOPREFIX);
            put(c, margin, y, wide, h);
            y += h + px(12);
        }
    }
    let height = buttons(dialog, width, y, &mut cards);
    widgets::set_cards(dialog, cards);
    height
}

/// The message, the line above the buttons and the buttons, from `y` on. Returns the height.
fn buttons(dialog: HWND, width: i32, mut y: i32, cards: &mut widgets::Cards) -> i32 {
    let margin = px(dialog::MARGIN);
    let wide = width - 2 * margin;
    let line = theme::line_height(Face::Body);
    let error = control(dialog, ERROR_ID);
    theme::style_text(error, Face::Body, Tone::Danger, true);
    put(error, margin, y, wide, 2 * line);
    y += 2 * line + px(4);
    cards.rules.push(draw::rect(0, y, width, px(1).max(1)));
    y += px(16);
    for (id, x) in [(IDCANCEL, 104), (IDOK, 104 + 8 + 104)] {
        let button = control(dialog, id as u16);
        put(button, margin + wide - px(x), y, px(104), px(34));
    }
    y + px(34) + px(20)
}

/// `column`: the width of the labels when they are beside their boxes, or 0.
fn place(dialog: HWND, items: &[Item], width: i32, column: i32) -> i32 {
    let left = px(dialog::MARGIN);
    let wide = width - 2 * left;
    let line = theme::line_height(Face::Body);
    let mut y = px(20);
    for (i, item) in items.iter().enumerate() {
        let c = control(dialog, EDIT_BASE + i as u16);
        let label = |y: i32, text: &str| {
            let label = beside(c, GW_HWNDPREV);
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
            // Only forms of cards have these.
            Item::Heading(_) | Item::Hint(_) => {}
            Item::Number {
                label: text, unit, ..
            } => {
                y = label(y, text);
                theme::place_edit(c, &draw::rect(left + column, y, px(72), px(36)), 0, 0);
                let after = beside(c, GW_HWNDNEXT);
                theme::style_text(after, Face::Body, Tone::Quiet, true);
                let h = tall(unit, Face::Body, wide - column - px(80), 0);
                put(
                    after,
                    left + column + px(80),
                    y + (px(36) - h) / 2,
                    wide - column - px(80),
                    h,
                );
                y += px(36) + between;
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
                let room = wide - px(widgets::SWITCH.0 + 16);
                let h = tall(text, Face::Body, room, 0).max(line.max(px(20))) + px(4);
                put(c, left, y, wide, h);
                y += h + px(10);
            }
            Item::Combo { label: text, .. } => {
                y = label(y, text);
                // The height of the open list.
                put(c, left + column, y + px(1), wide - column, px(260));
                y += px(36) + between;
            }
        }
    }
    let mut cards = widgets::Cards::default();
    let height = buttons(dialog, width, y, &mut cards);
    widgets::set_cards(dialog, cards);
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
                Item::Heading(text) | Item::Hint(text) => {
                    t.item(TEXT, SS_NOPREFIX, id, PLACE, text);
                    1
                }
                Item::Number { label, unit, .. } => {
                    t.item(TEXT, 0, 0xFFFF, PLACE, label);
                    t.item(0x0081, edit, id, PLACE, "");
                    t.item(TEXT, SS_NOPREFIX, 0xFFFF, PLACE, unit);
                    3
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
                    let drawn = (CBS_DROPDOWNLIST | CBS_OWNERDRAWFIXED | CBS_HASSTRINGS) as u32;
                    t.item(0x0085, WS_TABSTOP | WS_VSCROLL | drawn, id, PLACE, "");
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
