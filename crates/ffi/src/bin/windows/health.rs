//! The password health list: what each line says, and the dialog that shows it. The report is
//! the core's (`Vault::health`); it carries no password, and neither does anything here. Only
//! the UI thread opens the dialog, and its procedure reads thread-local state, as `ui.rs`
//! requires.
use super::{
    dialog::{Template, wide},
    history, modal, passgen,
};
use kpz_ffi::{EntrySummary, HealthItem, HealthReport, PasswordExpiry};
use std::{
    cell::{Cell, RefCell},
    collections::HashSet,
    ptr::null_mut,
};
use windows_sys::Win32::{
    Foundation::*,
    Graphics::Gdi::InvalidateRect,
    System::LibraryLoader::GetModuleHandleW,
    UI::{
        Controls::*,
        Input::KeyboardAndMouse::{EnableWindow, SetFocus},
        WindowsAndMessaging::*,
    },
};

pub const TITLE: &str = "Password health";
/// How many days ahead "Expires soon" looks.
pub const SOON_DAYS: u32 = 30;
const NOTE: u16 = 1601;
const LABEL: u16 = 1602;
const LIST: u16 = 1603;
const CHECK: u16 = 1604;
/// The dialog in dialog units when it opens, which is also its smallest size.
const SIZE: [i16; 2] = [400, 250];
/// Longest text put in one cell.
const CELL: usize = 200;

/// One line of the list. An entry with several problems has a line for each.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Row {
    pub id: String,
    pub title: String,
    pub user: String,
    pub problem: String,
    /// The user left this entry out of the password checks.
    pub excluded: bool,
}

/// What the user chose in the dialog.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Answer {
    Go(String),
    /// Check the password of this entry or leave it out; the line it was on.
    SetChecked {
        id: String,
        checked: bool,
        at: usize,
    },
}

fn cell(text: Option<&str>, empty: &str) -> String {
    let text: String = text
        .unwrap_or("")
        .chars()
        .map(|c| if c.is_control() { ' ' } else { c })
        .take(CELL)
        .collect();
    if text.trim().is_empty() {
        empty.into()
    } else {
        text
    }
}

/// The day of a time, without the hours.
fn day(unix: Option<i64>) -> Option<String> {
    unix.map(|t| {
        history::time_text(Some(t))
            .chars()
            .take_while(|c| *c != ' ')
            .collect()
    })
}

/// The lines in the order of the sections: reused passwords (entries that share one stay
/// together), weak, expired, expires soon, not checked.
pub fn rows(report: &HealthReport) -> Vec<Row> {
    let excluded: HashSet<&str> = report.excluded.iter().map(|e| e.id.as_str()).collect();
    let row = |e: &EntrySummary, problem: String| Row {
        id: e.id.clone(),
        title: cell(e.title.as_deref(), "Untitled"),
        user: cell(e.user_name.as_deref(), ""),
        problem,
        excluded: excluded.contains(e.id.as_str()),
    };
    let mut rows = Vec::new();
    // Sets in the order of their worst entry, numbered from 1.
    let mut sets: Vec<u32> = Vec::new();
    let mut reused: Vec<(usize, &HealthItem)> = Vec::new();
    for item in &report.items {
        let Some(group) = item.reuse_group else { continue };
        let set = sets.iter().position(|g| *g == group).unwrap_or_else(|| {
            sets.push(group);
            sets.len() - 1
        });
        reused.push((set, item));
    }
    reused.sort_by_key(|(set, _)| *set);
    for (set, item) in reused {
        let others = match item.reused_with {
            1 => "1 other entry".to_owned(),
            n => format!("{n} other entries"),
        };
        rows.push(row(
            &item.entry,
            format!("Reused password (set {}), same as {others}", set + 1),
        ));
    }
    for item in report.items.iter().filter(|i| i.weak.is_some()) {
        rows.push(row(
            &item.entry,
            match item.weaknesses.first() {
                Some(w) => format!("Weak password: {}", passgen::weakness_name(*w)),
                None => "Weak password".into(),
            },
        ));
    }
    for (expiry, text) in [
        (PasswordExpiry::Expired, "Expired"),
        (PasswordExpiry::Soon, "Expires soon"),
    ] {
        for item in report.items.iter().filter(|i| i.expiry == Some(expiry)) {
            rows.push(row(
                &item.entry,
                match day(item.entry.expires_at) {
                    Some(day) => format!("{text}: {day}"),
                    None => text.into(),
                },
            ));
        }
    }
    rows.extend(report.excluded.iter().map(|e| row(e, "Not checked".into())));
    rows
}

pub fn checked_text(checked: u32) -> String {
    match checked {
        1 => "1 password checked.".into(),
        n => format!("{n} passwords checked."),
    }
}

/// The text above the list.
pub fn note(report: &HealthReport) -> String {
    format!(
        "{}{}\r\nThe check runs on this device. Nothing is sent.",
        if report.items.is_empty() {
            "No problems found. "
        } else {
            ""
        },
        checked_text(report.checked)
    )
}

struct State {
    rows: Vec<Row>,
    note: String,
    /// The line to start on.
    at: usize,
    /// Whether entries can be left out (the file can be written).
    writable: bool,
    answer: Option<Answer>,
}
thread_local! {
    static STATE: RefCell<Option<State>> = const { RefCell::new(None) };
    /// The window size when the dialog opened: it can grow but not shrink below it.
    static SMALLEST: Cell<(i32, i32)> = const { Cell::new((0, 0)) };
}

fn control(dialog: HWND, id: u16) -> HWND {
    // SAFETY: a lookup of a child of this dialog.
    unsafe { GetDlgItem(dialog, i32::from(id)) }
}

fn message(window: HWND, msg: u32, wp: usize, lp: isize) -> isize {
    // SAFETY: a synchronous message to a control of this dialog; buffers outlive the call.
    unsafe { SendMessageW(window, msg, wp, lp) }
}

/// The selected line.
fn selected(dialog: HWND) -> Option<usize> {
    usize::try_from(message(
        control(dialog, LIST),
        LVM_GETNEXTITEM,
        usize::MAX,
        LVNI_SELECTED as isize,
    ))
    .ok()
}

fn fill(dialog: HWND, state: &State) {
    let list = control(dialog, LIST);
    let style = LVS_EX_FULLROWSELECT as usize;
    message(list, LVM_SETEXTENDEDLISTVIEWSTYLE, style, style as isize);
    for (i, name) in ["Title", "User name", "Problem"].into_iter().enumerate() {
        let mut text = wide(name);
        let column = LVCOLUMNW {
            mask: LVCF_TEXT | LVCF_WIDTH | LVCF_SUBITEM,
            cx: 100,
            pszText: text.as_mut_ptr(),
            iSubItem: i as i32,
            ..Default::default()
        };
        message(list, LVM_INSERTCOLUMNW, i, &raw const column as isize);
    }
    message(list, WM_SETREDRAW, 0, 0);
    message(list, LVM_SETITEMCOUNT, state.rows.len(), 0);
    for (i, row) in state.rows.iter().enumerate() {
        for (column, text) in [&row.title, &row.user, &row.problem].into_iter().enumerate() {
            let mut text = wide(text);
            let item = LVITEMW {
                mask: LVIF_TEXT,
                iItem: i as i32,
                iSubItem: column as i32,
                pszText: text.as_mut_ptr(),
                ..Default::default()
            };
            message(
                list,
                if column == 0 {
                    LVM_INSERTITEMW
                } else {
                    LVM_SETITEMW
                },
                0,
                &raw const item as isize,
            );
        }
    }
    message(list, WM_SETREDRAW, 1, 0);
}

fn select(dialog: HWND, at: usize) {
    let list = control(dialog, LIST);
    let state = LVIS_SELECTED | LVIS_FOCUSED;
    let item = LVITEMW {
        state,
        stateMask: state,
        ..Default::default()
    };
    message(list, LVM_SETITEMSTATE, at, &raw const item as isize);
    message(list, LVM_ENSUREVISIBLE, at, 0);
}

/// Put the controls where the size of the dialog wants them.
fn layout(dialog: HWND) {
    // SAFETY: plain queries and moves of this dialog's own controls.
    unsafe {
        let (mut client, mut unit) = (
            RECT::default(),
            RECT {
                left: 7,
                top: 14,
                right: 70,
                bottom: 100,
            },
        );
        GetClientRect(dialog, &mut client);
        MapDialogRect(dialog, &mut unit);
        let (gap, button, wide_button) = (unit.left, unit.top, unit.bottom * 13 / 10);
        let row = unit.top * 5 / 7; // one line of text
        let width = client.right - 2 * gap;
        let place = |id: u16, x: i32, y: i32, w: i32, h: i32| {
            MoveWindow(control(dialog, id), x, y, w.max(0), h.max(0), 1);
        };
        place(NOTE, gap, gap, width, 2 * row);
        place(LABEL, gap, gap + 2 * row + gap / 2, width, row);
        let top = gap + 3 * row + gap;
        let bottom = client.bottom - gap - button;
        place(LIST, gap, top, width, bottom - gap - top);
        place(IDOK as u16, gap, bottom, unit.right, button);
        place(CHECK, gap + unit.right + gap, bottom, wide_button, button);
        place(
            IDCANCEL as u16,
            client.right - gap - unit.right,
            bottom,
            unit.right,
            button,
        );
        let list = control(dialog, LIST);
        let mut inner = RECT::default();
        GetClientRect(list, &mut inner);
        // Room for the scroll bar, so that no horizontal one appears.
        let room = width.min(inner.right.max(0) + GetSystemMetrics(SM_CXVSCROLL))
            - GetSystemMetrics(SM_CXVSCROLL)
            - 4;
        for (i, part) in [30, 25, 45].into_iter().enumerate() {
            message(list, LVM_SETCOLUMNWIDTH, i, (room * part / 100) as isize);
        }
        InvalidateRect(dialog, std::ptr::null(), 1);
    }
}

/// The buttons follow the selected line.
fn show_choice(dialog: HWND) {
    let at = selected(dialog);
    STATE.with_borrow(|state| {
        let Some(s) = state else { return };
        let row = at.and_then(|i| s.rows.get(i));
        let text = if row.is_some_and(|r| r.excluded) {
            "&Check this password again"
        } else {
            "&Don't check this password"
        };
        // SAFETY: this dialog's own buttons.
        unsafe {
            let check = control(dialog, CHECK);
            SetWindowTextW(check, wide(text).as_ptr());
            EnableWindow(check, (row.is_some() && s.writable).into());
            EnableWindow(control(dialog, IDOK as u16), row.is_some().into());
        }
    });
}

/// Close with the choice for the selected line, or stay open when none is selected.
fn answer(dialog: HWND, choice: impl FnOnce(&Row, usize) -> Answer) {
    let Some(at) = selected(dialog) else { return };
    let chosen = STATE.with_borrow_mut(|state| {
        let s = state.as_mut()?;
        s.answer = s.rows.get(at).map(|row| choice(row, at));
        s.answer.as_ref().map(|_| ())
    });
    if chosen.is_some() {
        // SAFETY: closes this dialog.
        unsafe { EndDialog(dialog, 1) };
    }
}

unsafe extern "system" fn procedure(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> isize {
    match msg {
        WM_INITDIALOG => {
            let mut size = RECT::default();
            // SAFETY: a query of the dialog Windows is creating on this thread.
            unsafe { GetWindowRect(hwnd, &mut size) };
            SMALLEST.set((size.right - size.left, size.bottom - size.top));
            STATE.with_borrow(|state| {
                let Some(s) = state else { return };
                // SAFETY: this dialog's own control.
                unsafe { SetWindowTextW(control(hwnd, NOTE), wide(&s.note).as_ptr()) };
                fill(hwnd, s);
                layout(hwnd);
                if !s.rows.is_empty() {
                    select(hwnd, s.at.min(s.rows.len() - 1));
                }
                let first = if s.rows.is_empty() { IDCANCEL as u16 } else { LIST };
                // SAFETY: as above.
                unsafe { SetFocus(control(hwnd, first)) };
            });
            show_choice(hwnd);
            modal::arm(hwnd);
            0 // focus was set above
        }
        WM_SIZE => {
            layout(hwnd);
            1
        }
        WM_GETMINMAXINFO => {
            let (x, y) = SMALLEST.get();
            // SAFETY: Windows provides a writable MINMAXINFO for this message.
            unsafe { (*(lp as *mut MINMAXINFO)).ptMinTrackSize = POINT { x, y } };
            1
        }
        WM_TIMER => {
            // A lock, suspend or the idle time is waiting behind this dialog.
            if modal::on_timer(hwnd, wp) {
                // SAFETY: closes this dialog without an answer.
                unsafe { EndDialog(hwnd, 0) };
            }
            0
        }
        WM_NOTIFY => {
            // SAFETY: Windows passes a valid NMHDR for the length of this message.
            let (from, code) = unsafe {
                let header = &*(lp as *const NMHDR);
                (header.idFrom, header.code)
            };
            if from == usize::from(LIST) {
                if code == LVN_ITEMCHANGED {
                    modal::touch();
                    show_choice(hwnd);
                } else if code == NM_DBLCLK {
                    answer(hwnd, |row, _| Answer::Go(row.id.clone()));
                }
            }
            0
        }
        WM_COMMAND => {
            modal::touch();
            match (wp & 0xffff) as i32 {
                IDOK => answer(hwnd, |row, _| Answer::Go(row.id.clone())),
                IDCANCEL => {
                    // SAFETY: closes this dialog without an answer.
                    unsafe { EndDialog(hwnd, 0) };
                }
                id if id == i32::from(CHECK) => answer(hwnd, |row, at| Answer::SetChecked {
                    id: row.id.clone(),
                    checked: row.excluded,
                    at,
                }),
                _ => return 0,
            }
            1
        }
        _ => 0,
    }
}

fn template() -> Template {
    let [w, h] = SIZE;
    // The places are set by `layout`; these only have to be inside the dialog.
    Template::build(TITLE, SIZE, |t| {
        t.item(0x0082, 0, NOTE, [7, 7, w - 14, 20], "");
        t.item(0x0082, 0, LABEL, [7, 30, w - 14, 10], "Passwords to look at");
        t.item_of(
            "SysListView32",
            WS_TABSTOP | WS_BORDER | LVS_REPORT | LVS_SINGLESEL | LVS_SHOWSELALWAYS | LVS_NOSORTHEADER,
            LIST,
            [7, 42, w - 14, h - 70],
            "",
        );
        for (style, id, x, text) in [
            (BS_DEFPUSHBUTTON, IDOK as u16, 7, "&Go to entry"),
            (BS_PUSHBUTTON, CHECK, 80, "&Don't check this password"),
            (BS_PUSHBUTTON, IDCANCEL as u16, w - 77, "Close"),
        ] {
            t.item(0x0080, style as u32 | WS_TABSTOP, id, [x, h - 21, 70, 14], text);
        }
        6
    })
    .resizable()
}

/// Show the report. `at` is the line to start on. `None` when it was closed.
pub fn show(owner: HWND, report: &HealthReport, at: usize, writable: bool) -> Option<Answer> {
    // SAFETY: registers the list class, once per process in effect.
    unsafe {
        InitCommonControlsEx(&INITCOMMONCONTROLSEX {
            dwSize: size_of::<INITCOMMONCONTROLSEX>() as u32,
            dwICC: ICC_LISTVIEW_CLASSES,
        })
    };
    STATE.with_borrow_mut(|s| {
        *s = Some(State {
            rows: rows(report),
            note: note(report),
            at,
            writable,
            answer: None,
        });
    });
    let words = template().aligned();
    // SAFETY: the template outlives the call; the procedure only reads thread-local state.
    unsafe {
        DialogBoxIndirectParamW(
            GetModuleHandleW(null_mut()),
            words.as_ptr().cast(),
            owner,
            Some(procedure),
            0,
        )
    };
    STATE.with_borrow_mut(Option::take).and_then(|s| s.answer)
}

#[cfg(test)]
pub mod tests {
    use super::*;
    use kpz_ffi::{StrengthRating, Weakness};
    use windows_sys::Win32::UI::Input::KeyboardAndMouse::IsWindowEnabled;

    fn entry(id: &str, title: Option<&str>) -> EntrySummary {
        EntrySummary {
            id: id.into(),
            group_id: "g".into(),
            title: title.map(Into::into),
            user_name: Some("demo".into()),
            url: None,
            tags: Vec::new(),
            icon_id: None,
            custom_icon_id: None,
            modified: None,
            expires_at: None,
            has_password: true,
            attachment_count: 0,
            in_recycle_bin: false,
            has_otp: false,
            has_passkey: false,
        }
    }
    fn item(id: &str, group: Option<u32>) -> HealthItem {
        HealthItem {
            entry: entry(id, Some(id)),
            weak: None,
            weaknesses: Vec::new(),
            reused_with: u32::from(group.is_some()),
            reuse_group: group,
            expiry: None,
        }
    }

    /// Entries in every section; "a" is in two of them, "f" has expired and is left out.
    fn sample() -> HealthReport {
        let mut a = item("a", Some(7));
        a.weak = Some(StrengthRating::VeryWeak);
        a.weaknesses = vec![Weakness::CommonPassword, Weakness::Short];
        let mut e = item("e", None);
        e.expiry = Some(PasswordExpiry::Soon);
        e.entry.expires_at = Some(1_767_225_599);
        let mut f = item("f", None);
        f.expiry = Some(PasswordExpiry::Expired);
        f.entry.expires_at = Some(0);
        HealthReport {
            checked: 12,
            items: vec![
                a,
                item("b", Some(3)),
                item("c", Some(7)),
                item("d", Some(3)),
                e,
                f,
            ],
            excluded: vec![entry("f", Some("f")), entry("g", Some("  "))],
        }
    }

    #[test]
    fn lines_follow_the_sections_and_keep_shared_passwords_together() {
        let rows = rows(&sample());
        let got: Vec<_> = rows
            .iter()
            .map(|r| (r.title.as_str(), r.problem.as_str(), r.excluded))
            .collect();
        assert_eq!(
            got,
            [
                ("a", "Reused password (set 1), same as 1 other entry", false),
                ("c", "Reused password (set 1), same as 1 other entry", false),
                ("b", "Reused password (set 2), same as 1 other entry", false),
                ("d", "Reused password (set 2), same as 1 other entry", false),
                ("a", "Weak password: a common password", false),
                ("f", "Expired: 1970-01-01", true),
                ("e", "Expires soon: 2025-12-31", false),
                ("f", "Not checked", true),
                ("Untitled", "Not checked", true),
            ]
        );
    }

    #[test]
    fn the_note_says_what_was_checked_and_where() {
        let mut report = sample();
        assert_eq!(
            note(&report),
            "12 passwords checked.\r\nThe check runs on this device. Nothing is sent."
        );
        report.items.clear();
        report.checked = 1;
        assert!(note(&report).starts_with("No problems found. 1 password checked."));
    }

    /// The tests that open these dialogs or the import's take turns: they find a dialog by its
    /// title, and tests run side by side in one process.
    pub fn turn() -> std::sync::MutexGuard<'static, ()> {
        static TURN: std::sync::Mutex<()> = std::sync::Mutex::new(());
        TURN.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// Press `button` in the dialog with line `at` selected.
    pub fn press(at: usize, button: u16) -> std::thread::JoinHandle<bool> {
        std::thread::spawn(move || {
            let Some(dialog) = crate::dialog::wait_open(TITLE) else {
                return false;
            };
            // From another thread of this process, so the pointer in the message is valid.
            select(dialog, at);
            // SAFETY: a posted message to a dialog of this process.
            unsafe { PostMessageW(dialog, WM_COMMAND, usize::from(button), 0) };
            true
        })
    }
    pub const GO: u16 = IDOK as u16;
    pub const LEAVE_OUT: u16 = CHECK;

    #[test]
    fn the_dialog_answers_for_the_selected_line() {
        let _turn = turn();
        let report = sample();
        for (at, button, want) in [
            (3, GO, Some(Answer::Go("d".into()))),
            (
                4,
                CHECK,
                Some(Answer::SetChecked {
                    id: "a".into(),
                    checked: false,
                    at: 4,
                }),
            ),
            (
                8,
                CHECK,
                Some(Answer::SetChecked {
                    id: "g".into(),
                    checked: true,
                    at: 8,
                }),
            ),
            (0, IDCANCEL as u16, None),
        ] {
            let driver = press(at, button);
            assert_eq!(show(null_mut(), &report, 0, true), want);
            assert!(driver.join().unwrap_or(false));
        }
    }

    #[test]
    fn the_dialog_grows_and_a_read_only_file_keeps_its_entries_checked() {
        let _turn = turn();
        let driver = std::thread::spawn(|| {
            let Some(dialog) = crate::dialog::wait_open(TITLE) else {
                return false;
            };
            // SAFETY: queries and moves of a dialog of this process.
            unsafe {
                let (mut before, mut after) = (RECT::default(), RECT::default());
                GetWindowRect(control(dialog, LIST), &mut before);
                let count = message(control(dialog, LIST), LVM_GETITEMCOUNT, 0, 0);
                let off = IsWindowEnabled(control(dialog, CHECK)) == 0
                    && IsWindowEnabled(control(dialog, IDOK as u16)) != 0;
                SetWindowPos(
                    dialog,
                    null_mut(),
                    0,
                    0,
                    1500,
                    1000,
                    SWP_NOZORDER | SWP_NOACTIVATE,
                );
                GetWindowRect(control(dialog, LIST), &mut after);
                PostMessageW(dialog, WM_COMMAND, IDCANCEL as usize, 0);
                off && count == 9
                    && after.right - after.left > before.right - before.left
                    && after.bottom - after.top > before.bottom - before.top
            }
        });
        assert_eq!(show(null_mut(), &sample(), 99, false), None);
        assert!(driver.join().unwrap_or(false));
    }

    #[test]
    fn a_lock_closes_the_dialog() {
        let _turn = turn();
        modal::request_lock();
        assert_eq!(show(null_mut(), &sample(), 0, true), None);
        modal::clear();
    }
}
