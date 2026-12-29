//! Small modal prompts built from an in-memory dialog template: one line of
//! text, a choice from a list, and a question or message with its buttons. Both are named for screen readers by
//! the label that precedes the control. Only the UI thread calls them, and
//! window callbacks only read thread-local state, as `ui.rs` requires.
use crate::{
    control::Control,
    draw,
    theme::{self, Face, Tone, px},
    widgets,
};
use std::{cell::RefCell, ptr::null_mut};
use windows_sys::Win32::{
    Foundation::*,
    Graphics::Gdi::{DT_NOPREFIX, GetMonitorInfoW, MONITOR_DEFAULTTONEAREST, MONITORINFO, MonitorFromWindow},
    System::LibraryLoader::GetModuleHandleW,
    UI::{
        Controls::{EM_EMPTYUNDOBUFFER, EM_SETLIMITTEXT, EM_SETSEL},
        Input::KeyboardAndMouse::SetFocus,
        WindowsAndMessaging::*,
    },
};
use zeroize::Zeroize;

const EDIT_ID: u16 = 1001;
const LIST_ID: u16 = 1002;

struct State {
    initial: String,
    items: Vec<String>,
    text: Option<String>,
    choice: Option<usize>,
}

impl Drop for State {
    fn drop(&mut self) {
        // The value of a hidden field can be in both.
        self.initial.zeroize();
        self.text.zeroize();
    }
}
thread_local! { static STATE: RefCell<Option<State>> = const { RefCell::new(None) }; }

pub(super) fn wide(text: &str) -> Vec<u16> {
    text.encode_utf16().chain([0]).collect()
}

/// A dialog template, built as 16-bit words and kept 32-bit aligned.
pub(super) struct Template(Vec<u16>, u16);
impl Template {
    fn align(&mut self) {
        if self.0.len() % 2 == 1 {
            self.0.push(0);
        }
    }
    fn dword(&mut self, v: u32) {
        self.0.push(v as u16);
        self.0.push((v >> 16) as u16);
    }
    pub(super) fn item(&mut self, class: u16, style: u32, id: u16, rect: [i16; 4], text: &str) {
        self.control(&[0xFFFF, class], style, id, rect, text);
    }
    /// A control of a named window class, such as a list view.
    pub(super) fn item_of(&mut self, class: &str, style: u32, id: u16, rect: [i16; 4], text: &str) {
        self.control(&wide(class), style, id, rect, text);
    }
    fn control(&mut self, class: &[u16], style: u32, id: u16, rect: [i16; 4], text: &str) {
        self.1 += 1;
        self.align();
        self.dword(style | WS_CHILD | WS_VISIBLE);
        self.dword(0);
        self.0.extend(rect.map(|v| v as u16));
        self.0.push(id);
        self.0.extend(class);
        self.0.extend(wide(text));
        self.0.push(0);
    }
    /// A frame the user can drag to make the dialog larger.
    pub(super) fn resizable(mut self) -> Self {
        if let [low, high, extended, ..] = self.0.as_mut_slice() {
            *low &= !(DS_MODALFRAME as u16);
            *high |= (WS_THICKFRAME >> 16) as u16;
            // Without this the caption shows a blank program icon, unlike the other dialogs.
            *extended |= WS_EX_DLGMODALFRAME as u16;
        }
        self
    }
    /// The template as 32-bit words, which Windows requires.
    pub(super) fn aligned(&self) -> Vec<u32> {
        let mut words: Vec<u32> = self
            .0
            .chunks(2)
            .map(|c| {
                u32::from(c.first().copied().unwrap_or(0)) | (u32::from(c.get(1).copied().unwrap_or(0)) << 16)
            })
            .collect();
        words.shrink_to_fit();
        words
    }
    pub(super) fn build(title: &str, size: [i16; 2], items: impl FnOnce(&mut Template) -> u16) -> Self {
        let mut t = Template(Vec::new(), 0);
        t.dword(
            WS_POPUP
                | WS_CAPTION
                | WS_SYSMENU
                | WS_CLIPCHILDREN
                | DS_MODALFRAME as u32
                | DS_CENTER as u32
                | DS_SETFONT as u32,
        );
        t.dword(0);
        let count_at = t.0.len();
        t.0.push(0);
        t.0.extend([0, 0, size[0] as u16, size[1] as u16]);
        t.0.extend([0, 0]);
        t.0.extend(wide(title));
        let (font, points) = theme::dialog_font();
        t.0.push(points);
        t.0.extend(wide(font));
        let count = items(&mut t);
        // Windows leaves out what is above the count.
        debug_assert_eq!(count, t.1);
        if let Some(slot) = t.0.get_mut(count_at) {
            *slot = count;
        }
        t
    }
}

unsafe extern "system" fn procedure(hwnd: HWND, msg: u32, wp: WPARAM, _lp: LPARAM) -> isize {
    match msg {
        WM_INITDIALOG => {
            STATE.with_borrow(|state| {
                let Some(s) = state else { return };
                // SAFETY: hwnd is the dialog Windows is creating on this thread.
                unsafe {
                    let edit = GetDlgItem(hwnd, EDIT_ID as i32);
                    if !edit.is_null() {
                        SendMessageW(edit, EM_SETLIMITTEXT, 32768, 0);
                        SetWindowTextW(edit, zeroize::Zeroizing::new(wide(&s.initial)).as_ptr());
                        SendMessageW(edit, EM_SETSEL, 0, -1);
                        SetFocus(edit);
                    }
                    let list = GetDlgItem(hwnd, LIST_ID as i32);
                    if !list.is_null() {
                        for item in &s.items {
                            SendMessageW(list, LB_ADDSTRING, 0, wide(item).as_ptr() as isize);
                        }
                        SendMessageW(list, LB_SETCURSEL, 0, 0);
                        SetFocus(list);
                    }
                }
            });
            super::modal::arm(hwnd);
            widgets::dress(hwnd);
            arrange_prompt(hwnd);
            0 // focus was set above
        }
        WM_TIMER => {
            // A lock, suspend or the idle time is waiting behind this prompt: take the Cancel path.
            if super::modal::on_timer(hwnd, wp) {
                // SAFETY: the same window procedure, on the same thread, for the Cancel path.
                return unsafe { procedure(hwnd, WM_COMMAND, IDCANCEL as usize, 0) };
            }
            0
        }
        WM_COMMAND => {
            super::modal::touch();
            let id = (wp & 0xffff) as i32;
            let notice = (wp >> 16) as u32;
            let list_double = id == LIST_ID as i32 && notice == LBN_DBLCLK;
            if id == IDOK || list_double {
                // SAFETY: the controls belong to this dialog.
                unsafe {
                    let edit = GetDlgItem(hwnd, EDIT_ID as i32);
                    let list = GetDlgItem(hwnd, LIST_ID as i32);
                    STATE.with_borrow_mut(|state| {
                        let Some(s) = state else { return };
                        if !edit.is_null() {
                            let n = GetWindowTextLengthW(edit).max(0) as usize;
                            let mut buffer = vec![0u16; n + 1];
                            let got = GetWindowTextW(edit, buffer.as_mut_ptr(), buffer.len() as i32).max(0);
                            buffer.truncate(got as usize);
                            s.text = Some(String::from_utf16_lossy(&buffer));
                            buffer.zeroize();
                        }
                        if !list.is_null() {
                            let i = SendMessageW(list, LB_GETCURSEL, 0, 0);
                            s.choice = usize::try_from(i).ok().filter(|i| *i < s.items.len());
                        }
                    });
                    wipe_edit(edit);
                    EndDialog(hwnd, 1);
                }
                1
            } else if id == IDCANCEL {
                // SAFETY: closes this dialog; the box (masked or not) is emptied first.
                unsafe {
                    wipe_edit(GetDlgItem(hwnd, EDIT_ID as i32));
                    EndDialog(hwnd, 0);
                }
                1
            } else {
                0
            }
        }
        _ => 0,
    }
}

/// Empty a text box and its undo buffer, so a typed secret does not outlive the dialog.
///
/// # Safety
/// `edit` is null or an edit control of this thread.
unsafe fn wipe_edit(edit: HWND) {
    if !edit.is_null() {
        // SAFETY: per the contract above.
        unsafe {
            SetWindowTextW(edit, wide("").as_ptr());
            SendMessageW(edit, EM_EMPTYUNDOBUFFER, 0, 0);
        }
    }
}

fn run(owner: HWND, template: &Template, state: State) -> Option<State> {
    STATE.with_borrow_mut(|s| *s = Some(state));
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
    if result == 1 { state } else { None }
}

/// The label above its box or list, then the buttons.
fn arrange_prompt(hwnd: HWND) {
    // SAFETY: the controls belong to this dialog.
    unsafe {
        let list = GetDlgItem(hwnd, LIST_ID as i32);
        let what = if list.is_null() {
            GetDlgItem(hwnd, EDIT_ID as i32)
        } else {
            list
        };
        let width = px(440);
        let label = GetWindow(what, GW_HWNDPREV);
        theme::style_text(label, Face::Body, Tone::Plain, true);
        let text = Control(label).input().unwrap_or_default();
        let units: Vec<u16> = text.encode_utf16().collect();
        let wide = width - 2 * px(MARGIN);
        let h = draw::measure(&units, Face::Body, Some(wide), 0).cy;
        let mut y = px(20);
        MoveWindow(label, px(MARGIN), y, wide, h, 0);
        y += h + px(8);
        if list.is_null() {
            theme::place_edit(what, &draw::rect(px(MARGIN), y, wide, px(34)), 0, 0);
            y += px(34);
        } else {
            MoveWindow(list, px(MARGIN), y, wide, px(240), 0);
            y += px(240);
        }
        let ok = GetDlgItem(hwnd, IDOK);
        let cancel = GetDlgItem(hwnd, IDCANCEL);
        footer(hwnd, width, y + px(20), &[(cancel, px(104)), (ok, px(104))]);
    }
}

/// The line above the buttons and the buttons, the rightmost first, then the size of the
/// dialog. `y` is where the line goes.
pub fn footer(dialog: HWND, width: i32, y: i32, buttons: &[(HWND, i32)]) {
    let mut x = width - px(MARGIN);
    for (button, w) in buttons {
        x -= w;
        // SAFETY: a button of this dialog.
        unsafe { MoveWindow(*button, x, y + px(16), *w, px(34), 0) };
        x -= px(8);
    }
    widgets::set_cards(
        dialog,
        widgets::Cards {
            cards: Vec::new(),
            rules: vec![draw::rect(0, y, width, px(1).max(1))],
        },
    );
    resize(dialog, width, y + px(16 + 34 + 20));
}

fn buttons(t: &mut Template, y: i16, width: i16) {
    t.item(
        0x0080,
        BS_DEFPUSHBUTTON as u32 | WS_TABSTOP,
        IDOK as u16,
        [width - 110, y, 50, 14],
        "OK",
    );
    t.item(
        0x0080,
        BS_PUSHBUTTON as u32 | WS_TABSTOP,
        IDCANCEL as u16,
        [width - 56, y, 50, 14],
        "Cancel",
    );
}

/// Ask for one line of text. `None` on Cancel.
pub fn text(owner: HWND, title: &str, label: &str, initial: &str) -> Option<String> {
    line(owner, title, label, initial, false)
}

/// Ask for one line of text shown as dots, for a protected value. `None` on Cancel.
pub fn secret(owner: HWND, title: &str, label: &str) -> Option<zeroize::Zeroizing<String>> {
    line(owner, title, label, "", true).map(zeroize::Zeroizing::new)
}

fn line(owner: HWND, title: &str, label: &str, initial: &str, masked: bool) -> Option<String> {
    let template = Template::build(title, [220, 74], |t| {
        t.item(0x0082, 0, 0xFFFF, [7, 7, 206, 10], label);
        t.item(
            0x0081,
            WS_TABSTOP | ES_AUTOHSCROLL as u32 | if masked { ES_PASSWORD as u32 } else { 0 },
            EDIT_ID,
            [7, 20, 206, 14],
            "",
        );
        buttons(t, 52, 220);
        4
    });
    run(
        owner,
        &template,
        State {
            initial: initial.into(),
            items: Vec::new(),
            text: None,
            choice: None,
        },
    )
    .and_then(|mut s| s.text.take())
}

/// Ask for one of `items`; returns its index. `None` on Cancel.
pub fn choose(owner: HWND, title: &str, label: &str, items: Vec<String>) -> Option<usize> {
    let template = Template::build(title, [220, 160], |t| {
        t.item(0x0082, 0, 0xFFFF, [7, 7, 206, 10], label);
        t.item(
            0x0083,
            WS_TABSTOP
                | WS_VSCROLL
                | (LBS_NOTIFY | LBS_NOINTEGRALHEIGHT | LBS_OWNERDRAWFIXED | LBS_HASSTRINGS) as u32,
            LIST_ID,
            [10, 22, 200, 108],
            "",
        );
        buttons(t, 138, 220);
        4
    });
    run(
        owner,
        &template,
        State {
            initial: String::new(),
            items,
            text: None,
            choice: None,
        },
    )
    .and_then(|s| s.choice)
}

/// The room around what a dialog of ours holds, in 96ths of an inch.
pub const MARGIN: i32 = 24;

/// Give a dialog this size inside its frame, and put it in the middle of its owner, or of the
/// screen, without leaving the screen.
pub fn resize(dialog: HWND, width: i32, height: i32) {
    // SAFETY: plain queries and a move of a dialog of this thread.
    unsafe {
        let (mut outer, mut inner) = (RECT::default(), RECT::default());
        GetWindowRect(dialog, &mut outer);
        GetClientRect(dialog, &mut inner);
        let w = width + outer.right - outer.left - inner.right;
        let h = height + outer.bottom - outer.top - inner.bottom;
        let owner = GetWindow(dialog, GW_OWNER);
        let near = if owner.is_null() { dialog } else { owner };
        let mut screen = MONITORINFO {
            cbSize: size_of::<MONITORINFO>() as u32,
            ..Default::default()
        };
        GetMonitorInfoW(MonitorFromWindow(near, MONITOR_DEFAULTTONEAREST), &mut screen);
        let work = screen.rcWork;
        let mut over = work;
        if !owner.is_null() && IsIconic(owner) == 0 {
            GetWindowRect(owner, &mut over);
        }
        let x = (over.left + over.right - w) / 2;
        let y = (over.top + over.bottom - h) / 2;
        SetWindowPos(
            dialog,
            null_mut(),
            x.min(work.right - w).max(work.left),
            y.min(work.bottom - h).max(work.top),
            w,
            h,
            SWP_NOZORDER | SWP_NOACTIVATE,
        );
    }
}

/// Give a shown dialog a new size without moving its corner, unless it would leave the screen.
pub fn grow(dialog: HWND, width: i32, height: i32) {
    // SAFETY: plain queries and a move of a dialog of this thread.
    unsafe {
        let (mut outer, mut inner) = (RECT::default(), RECT::default());
        GetWindowRect(dialog, &mut outer);
        GetClientRect(dialog, &mut inner);
        let w = width + outer.right - outer.left - inner.right;
        let h = height + outer.bottom - outer.top - inner.bottom;
        let work = work_area(dialog);
        SetWindowPos(
            dialog,
            null_mut(),
            outer.left.min(work.right - w).max(work.left),
            outer.top.min(work.bottom - h).max(work.top),
            w,
            h,
            SWP_NOZORDER | SWP_NOACTIVATE,
        );
    }
}

/// Put a dialog that sized itself over its window, and make it no larger than the screen.
pub fn centre(dialog: HWND) {
    // SAFETY: a plain query of a dialog of this thread.
    let inner = unsafe {
        let (mut outer, mut inner) = (RECT::default(), RECT::default());
        GetWindowRect(dialog, &mut outer);
        GetClientRect(dialog, &mut inner);
        let work = work_area(dialog);
        let border = (outer.bottom - outer.top) - inner.bottom;
        let side = (outer.right - outer.left) - inner.right;
        (
            inner.right.min(work.right - work.left - side),
            inner.bottom.min(work.bottom - work.top - border),
        )
    };
    resize(dialog, inner.0, inner.1);
}

fn work_area(window: HWND) -> RECT {
    let mut screen = MONITORINFO {
        cbSize: size_of::<MONITORINFO>() as u32,
        ..Default::default()
    };
    // SAFETY: a plain query.
    unsafe { GetMonitorInfoW(MonitorFromWindow(window, MONITOR_DEFAULTTONEAREST), &mut screen) };
    screen.rcWork
}

/// How high the working area of the screen under this window is.
pub fn room(window: HWND) -> i32 {
    let work = work_area(window);
    work.bottom - work.top
}

/// What a question answers when it is closed, or left with Escape.
struct Question {
    escape: i32,
    /// The button that Enter presses.
    first: i32,
}

const TEXT_ID: u16 = 1003;
const SIGN_ID: u16 = 1004;

unsafe extern "system" fn question(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> isize {
    // SAFETY: the pointer that `ask` passes, alive for as long as the dialog; null before
    // WM_INITDIALOG.
    let q = unsafe {
        if msg == WM_INITDIALOG {
            SetWindowLongPtrW(hwnd, GWLP_USERDATA, lp);
        }
        (GetWindowLongPtrW(hwnd, GWLP_USERDATA) as *const Question).as_ref()
    };
    let Some(q) = q else { return 0 };
    match msg {
        WM_INITDIALOG => {
            super::modal::arm(hwnd);
            // SAFETY: controls of this dialog, on its thread.
            unsafe {
                let child = |id: i32| Control(GetDlgItem(hwnd, id));
                let text = child(i32::from(TEXT_ID));
                theme::style_text(text.0, Face::Body, Tone::Plain, true);
                let words = text.input().unwrap_or_default();
                let units: Vec<u16> = words.encode_utf16().collect();
                let sign = child(i32::from(SIGN_ID));
                let mut left = px(MARGIN);
                if !sign.0.is_null() {
                    theme::style_sign(sign.0);
                    MoveWindow(sign.0, left, px(MARGIN - 4), px(32), px(32), 0);
                    left += px(32 + 14);
                }
                let widest = draw::measure(&units, Face::Body, Some(px(400)), DT_NOPREFIX);
                let (w, h) = (widest.cx.max(px(260)), widest.cy.max(px(24)));
                MoveWindow(text.0, left, px(MARGIN), w + px(2), h, 0);
                let (width, top) = (left + w + px(MARGIN), px(MARGIN) + h + px(24));
                widgets::dress(hwnd);
                let buttons: Vec<(HWND, i32)> = [IDCANCEL, IDNO, IDOK, IDYES]
                    .into_iter()
                    .map(|id| child(id).0)
                    .filter(|b| !b.is_null())
                    .map(|b| (b, px(96)))
                    .collect();
                footer(hwnd, width, top - px(4), &buttons);
                SetFocus(GetDlgItem(hwnd, q.first));
            }
            0 // focus was set above
        }
        WM_TIMER if super::modal::on_timer(hwnd, wp) => {
            // SAFETY: closes this dialog.
            unsafe { EndDialog(hwnd, q.escape as isize) };
            1
        }
        WM_COMMAND => {
            super::modal::touch();
            let id = (wp & 0xffff) as i32;
            let answer = match id {
                IDCANCEL => q.escape,
                IDOK | IDYES | IDNO => id,
                _ => return 0,
            };
            // SAFETY: closes this dialog.
            unsafe { EndDialog(hwnd, answer as isize) };
            1
        }
        _ => 0,
    }
}

/// A question or a message, with the flags and answers of `MessageBoxW` that this app uses.
/// `closing` is the answer when the window must lock meanwhile; Escape gives it too.
pub fn ask(owner: HWND, text: &str, title: &str, flags: u32, closing: i32) -> i32 {
    let kind = flags & 0xF;
    let sign = flags & MB_ICONWARNING == MB_ICONWARNING;
    let buttons: &[(i32, &str)] = match kind {
        MB_YESNO => &[(IDYES, "&Yes"), (IDNO, "&No")],
        MB_OKCANCEL if sign => &[(IDOK, "C&ontinue"), (IDCANCEL, "Cancel")],
        MB_OKCANCEL => &[(IDOK, "OK"), (IDCANCEL, "Cancel")],
        _ => &[(IDOK, "OK")],
    };
    let at = usize::from(flags & MB_DEFBUTTON2 != 0);
    let first = buttons.get(at).map_or(IDOK, |b| b.0);
    let template = Template::build(title, [200, 80], |t| {
        t.item(0x0082, SS_NOPREFIX, TEXT_ID, [0; 4], text);
        if sign {
            t.item(
                0x0082,
                SS_CENTER | SS_CENTERIMAGE,
                SIGN_ID,
                [0; 4],
                theme::WARNING_TEXT,
            );
        }
        for (id, name) in buttons {
            let style = if *id == first {
                BS_DEFPUSHBUTTON
            } else {
                BS_PUSHBUTTON
            };
            t.item(0x0080, style as u32 | WS_TABSTOP, *id as u16, [0; 4], name);
        }
        1 + u16::from(sign) + buttons.len() as u16
    });
    let q = Question {
        escape: if kind == MB_OK { IDOK } else { closing },
        first,
    };
    let aligned = template.aligned();
    // SAFETY: the template and the question outlive the call.
    let answer = unsafe {
        DialogBoxIndirectParamW(
            GetModuleHandleW(null_mut()),
            aligned.as_ptr().cast(),
            owner,
            Some(question),
            &raw const q as isize,
        )
    };
    if answer <= 0 { closing } else { answer as i32 }
}

/// Styles of a STATIC, as in winuser.h.
const SS_CENTER: u32 = 0x1;
const SS_NOPREFIX: u32 = 0x80;
const SS_CENTERIMAGE: u32 = 0x200;

/// For tests that drive a dialog from another thread: the open dialog with this title. Only of
/// this process, because tests run side by side, and only once it is visible: before that its
/// controls may be missing or about to be filled.
#[cfg(test)]
pub fn wait_open(title: &str) -> Option<HWND> {
    use std::time::{Duration, Instant};
    let title = wide(title);
    let start = Instant::now();
    while start.elapsed() < Duration::from_secs(30) {
        let mut found = null_mut();
        loop {
            // SAFETY: lookups; a window that is gone meanwhile only makes them fail.
            unsafe {
                found = FindWindowExW(null_mut(), found, null_mut(), title.as_ptr());
                if found.is_null() {
                    break;
                }
                let mut process = 0;
                GetWindowThreadProcessId(found, &mut process);
                if process == std::process::id() && IsWindowVisible(found) != 0 {
                    return Some(found);
                }
            }
        }
        std::thread::sleep(Duration::from_millis(20));
    }
    None
}

/// Tests that open the dialog of a new database take turns: they find it by its title.
#[cfg(test)]
pub fn new_database_turn() -> std::sync::MutexGuard<'static, ()> {
    static TURN: std::sync::Mutex<()> = std::sync::Mutex::new(());
    TURN.lock().unwrap_or_else(|e| e.into_inner())
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Find the dialog by title from another thread, then drive it.
    fn drive(title: &'static str, act: impl FnOnce(HWND) + Send + 'static) -> std::thread::JoinHandle<bool> {
        std::thread::spawn(move || {
            let found = wait_open(title);
            found.map(act).is_some()
        })
    }

    #[test]
    fn text_prompt_returns_typed_text_and_cancels() {
        let driver = drive("Test text prompt", |dialog| unsafe {
            let edit = GetDlgItem(dialog, EDIT_ID as i32);
            SendMessageW(edit, WM_SETTEXT, 0, wide("Café 測試").as_ptr() as isize);
            PostMessageW(dialog, WM_COMMAND, IDOK as usize, 0);
        });
        let answer = text(null_mut(), "Test text prompt", "Name", "start");
        assert!(driver.join().unwrap_or(false));
        assert_eq!(answer.as_deref(), Some("Café 測試"));
        let driver = drive("Test text cancel", |dialog| unsafe {
            PostMessageW(dialog, WM_COMMAND, IDCANCEL as usize, 0);
        });
        assert!(text(null_mut(), "Test text cancel", "Name", "start").is_none());
        assert!(driver.join().unwrap_or(false));
    }

    #[test]
    fn a_text_of_several_lines_comes_back_whole() {
        for initial in ["one\r\ntwo\r\n", "one\ntwo", "a\tb"] {
            let driver = drive("Test several lines", |dialog| unsafe {
                PostMessageW(dialog, WM_COMMAND, IDOK as usize, 0);
            });
            let answer = text(null_mut(), "Test several lines", "Value", initial);
            assert!(driver.join().unwrap_or(false));
            assert_eq!(answer.as_deref(), Some(initial));
        }
    }

    #[test]
    fn choice_prompt_returns_the_selected_index() {
        let driver = drive("Test choice prompt", |dialog| unsafe {
            let list = GetDlgItem(dialog, LIST_ID as i32);
            SendMessageW(list, LB_SETCURSEL, 2, 0);
            PostMessageW(dialog, WM_COMMAND, IDOK as usize, 0);
        });
        let items = ["a", "b", "c"].map(String::from).to_vec();
        let answer = choose(null_mut(), "Test choice prompt", "Pick", items);
        assert!(driver.join().unwrap_or(false));
        assert_eq!(answer, Some(2));
    }
}
