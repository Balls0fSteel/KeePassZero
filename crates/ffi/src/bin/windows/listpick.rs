//! Choosing lines of the entry list: one, or several with Ctrl and Shift, as in Explorer. The
//! list box of Windows does the choosing (`LBS_EXTENDEDSEL`), so that a screen reader is told
//! what it always is; this adds what that list leaves out: the choice stays when the mouse goes
//! down on it, and it can be dragged onto a group.
use super::{
    control::{Control, Quiet},
    panes::{MK_LBUTTON, Panes},
    theme,
};
use windows_sys::Win32::{
    Foundation::*,
    UI::{Shell::DefSubclassProc, WindowsAndMessaging::*},
};

const MK_SHIFT: usize = 4;
const MK_CONTROL: usize = 8;

/// How many lines are chosen.
pub fn count(list: Control) -> usize {
    usize::try_from(list.message(LB_GETSELCOUNT, 0, 0)).unwrap_or(0)
}

/// The chosen lines from top to bottom.
pub fn lines(list: Control) -> Vec<usize> {
    let mut lines = vec![0i32; count(list)];
    let got = list.message(LB_GETSELITEMS, lines.len(), lines.as_mut_ptr() as isize);
    lines.truncate(usize::try_from(got).unwrap_or(0));
    lines
        .into_iter()
        .filter_map(|i| usize::try_from(i).ok())
        .collect()
}

pub fn is_chosen(list: Control, line: usize) -> bool {
    list.message(LB_GETSEL, line, 0) > 0
}

/// The line the keyboard is on, chosen or not.
pub fn caret(list: Control) -> Option<usize> {
    let count = list.message(LB_GETCOUNT, 0, 0);
    let at = list.message(LB_GETCARETINDEX, 0, 0);
    (0..count).contains(&at).then_some(at as usize)
}

/// Put the keyboard on a line and scroll to it. What is chosen stays.
pub fn set_caret(list: Control, line: usize) {
    list.message(LB_SETCARETINDEX, line, 0);
}

/// Choose this line and no other; nothing when there is no such line.
pub fn only(list: Control, line: usize) -> bool {
    list.message(LB_SETSEL, 0, -1);
    let found = line < list.message(LB_GETCOUNT, 0, 0).max(0) as usize;
    if found {
        list.message(LB_SETSEL, 1, line as isize);
        anchor(list, line);
        set_caret(list, line);
    }
    found
}

/// Choose these lines and no others, with the keyboard on `caret`.
pub fn choose(list: Control, lines: &[usize], caret: Option<usize>) {
    let _quiet = Quiet::new(list);
    list.message(LB_SETSEL, 0, -1);
    for line in lines {
        list.message(LB_SETSEL, 1, *line as isize);
    }
    if let Some(at) = caret.or(lines.first().copied()) {
        anchor(list, at);
        set_caret(list, at);
    }
}

pub fn all(list: Control) {
    let _quiet = Quiet::new(list);
    let (at, top) = (caret(list), list.message(LB_GETTOPINDEX, 0, 0));
    list.message(LB_SETSEL, 1, -1);
    if let Some(at) = at {
        set_caret(list, at);
    }
    list.message(LB_SETTOPINDEX, top.max(0) as usize, 0);
}

/// Ctrl+Space: choose the line of the keyboard too, or no longer.
pub fn toggle(list: Control) {
    if let Some(at) = caret(list) {
        let on = !is_chosen(list, at);
        list.message(LB_SETSEL, usize::from(on), at as isize);
        anchor(list, at);
        set_caret(list, at);
    }
}

/// Where Shift counts from.
fn anchor(list: Control, line: usize) {
    list.message(LB_SETANCHORINDEX, line, 0);
}

/// Tell the window, as the list does after a click.
pub fn notify(list: Control) {
    // SAFETY: a list of this thread and its parent, which only queues it.
    unsafe {
        let id = GetDlgCtrlID(list.0) as usize;
        SendMessageW(
            GetParent(list.0),
            WM_COMMAND,
            id | (LBN_SELCHANGE as usize) << 16,
            list.0 as isize,
        );
    }
}

/// The messages of the entry list that are not left to Windows. `None`: go on as usual.
///
/// # Safety
/// Called with the arguments of a message of the entry list, from its subclass.
pub unsafe fn message(panes: &Panes, msg: u32, wp: WPARAM, lp: LPARAM) -> Option<LRESULT> {
    let list = panes.entries;
    match msg {
        // This list has no such message for several lines; the window speaks to it as to the others.
        LB_SETCURSEL => {
            return Some(if only(list, wp) {
                wp as isize
            } else {
                LB_ERR as isize
            });
        }
        WM_LBUTTONDOWN | WM_LBUTTONDBLCLK => {
            let Some(line) = theme::line_at(list.0, lp) else {
                // Below the last line nothing changes.
                list.focus();
                return Some(0);
            };
            let plain = wp & (MK_SHIFT | MK_CONTROL) == 0;
            if plain && is_chosen(list, line) && count(list) > 1 && panes.press_chosen(line, lp) {
                return Some(0);
            }
            // SAFETY: as Windows would send them. The button goes up at once for the list: it would
            // draw a choice along with the mouse, and it is the entries that go along here.
            unsafe {
                DefSubclassProc(list.0, WM_LBUTTONDOWN, wp, lp);
                DefSubclassProc(list.0, WM_LBUTTONUP, wp & !MK_LBUTTON, lp);
            }
            if is_chosen(list, line)
                && let Some(what) = panes.carried(list.0, line)
            {
                panes.pick_up(list.0, lp, what, None);
            }
        }
        _ => return None,
    }
    Some(0)
}
