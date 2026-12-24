//! Two small modal prompts built from an in-memory dialog template: one line
//! of text, and a choice from a list. Both are named for screen readers by
//! the label that precedes the control. Only the UI thread calls them, and
//! window callbacks only read thread-local state, as `ui.rs` requires.
use std::{cell::RefCell, ptr::null_mut};
use windows_sys::Win32::{
    Foundation::*,
    System::LibraryLoader::GetModuleHandleW,
    UI::{
        Controls::{EM_EMPTYUNDOBUFFER, EM_SETLIMITTEXT, EM_SETSEL},
        Input::KeyboardAndMouse::SetFocus,
        WindowsAndMessaging::*,
    },
};

const EDIT_ID: u16 = 1001;
const LIST_ID: u16 = 1002;

struct State {
    initial: String,
    items: Vec<String>,
    text: Option<String>,
    choice: Option<usize>,
}
thread_local! { static STATE: RefCell<Option<State>> = const { RefCell::new(None) }; }

pub(super) fn wide(text: &str) -> Vec<u16> {
    text.encode_utf16().chain([0]).collect()
}

/// A dialog template, built as 16-bit words and kept 32-bit aligned.
pub(super) struct Template(Vec<u16>);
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
        let mut t = Template(Vec::new());
        t.dword(
            WS_POPUP | WS_CAPTION | WS_SYSMENU | DS_MODALFRAME as u32 | DS_CENTER as u32 | DS_SETFONT as u32,
        );
        t.dword(0);
        let count_at = t.0.len();
        t.0.push(0);
        t.0.extend([0, 0, size[0] as u16, size[1] as u16]);
        t.0.extend([0, 0]);
        t.0.extend(wide(title));
        t.0.push(9);
        t.0.extend(wide("Segoe UI"));
        let count = items(&mut t);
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
                        SetWindowTextW(edit, wide(&s.initial).as_ptr());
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
                            zeroize::Zeroize::zeroize(&mut buffer);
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
            WS_TABSTOP | WS_BORDER | ES_AUTOHSCROLL as u32 | if masked { ES_PASSWORD as u32 } else { 0 },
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
    .and_then(|s| s.text)
}

/// Ask for one of `items`; returns its index. `None` on Cancel.
pub fn choose(owner: HWND, title: &str, label: &str, items: Vec<String>) -> Option<usize> {
    let template = Template::build(title, [220, 160], |t| {
        t.item(0x0082, 0, 0xFFFF, [7, 7, 206, 10], label);
        t.item(
            0x0083,
            WS_TABSTOP | WS_BORDER | WS_VSCROLL | (LBS_NOTIFY | LBS_NOINTEGRALHEIGHT) as u32,
            LIST_ID,
            [7, 20, 206, 110],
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
