//! The icon of an entry: the 69 standard ones and the pictures kept in the database, in a
//! grid. The grid is a list view, so arrows move in it and each icon has its name for a screen
//! reader; only the cells are drawn here. Only the UI thread opens the dialog, and its
//! procedure reads thread-local state, as `ui.rs` requires.
use super::{
    dialog::{self, Template, wide},
    draw::{self, Buffer, Picture, fill, round},
    modal,
    theme::{look, px},
    widgets,
};
use kpz_ffi::{
    EntryEdit,
    desktop::looks::{ICON_NAMES, icon_name},
};
use std::{cell::RefCell, ptr::null_mut};
use windows_sys::Win32::{
    Foundation::*,
    Graphics::Gdi::InvalidateRect,
    System::LibraryLoader::GetModuleHandleW,
    UI::{Controls::*, Input::KeyboardAndMouse::SetFocus, WindowsAndMessaging::*},
};

/// The sign for icon `id`; the key (icon 0) for a number no list names.
// TODO lead: use glyphs::icon_glyph
pub fn icon_glyph(id: u32) -> char {
    const SIGNS: [u16; 69] = [
        0xE8D7, 0xE774, 0xE7BA, 0xE968, 0xE718, 0xE716, 0xEA86, 0xE70B, 0xE839, 0xE779, // 0
        0xE8A5, 0xE722, 0xEC05, 0xE192, 0xE945, 0xE8FE, 0xE735, 0xE958, 0xE7F4, 0xE715, // 10
        0xE713, 0xE77F, 0xE7C3, 0xECA5, 0xE7E8, 0xE896, 0xEDA2, 0xE74E, 0xE9CE, 0xE7EF, // 20
        0xE756, 0xE749, 0xF0E2, 0xE768, 0xE9E9, 0xE977, 0xE7B8, 0xE825, 0xE7F8, 0xE823, // 30
        0xE721, 0xE7C1, 0xE950, 0xE74D, 0xF000, 0xE711, 0xE946, 0xEBD2, 0xE8B7, 0xE838, // 40
        0xF012, 0xE785, 0xE72E, 0xE73E, 0xE70F, 0xE91B, 0xE82D, 0xEA37, 0xEF58, 0xEC7A, // 50
        0xE80F, 0xE734, 0xEB51, 0xEC0A, 0xE719, 0xE8D2, 0xE8C7, 0xEB95, 0xE8EA, // 60
    ];
    let sign = SIGNS.get(id as usize).copied().unwrap_or(0xE8D7);
    char::from_u32(u32::from(sign)).unwrap_or('\u{E8D7}')
}

/// What an entry's icon is: a standard one and, over it, maybe a picture of the database.
#[derive(Clone, Debug, PartialEq, Eq, Default)]
pub struct Choice {
    pub standard: u32,
    pub custom: Option<String>,
}

/// The change that gives an entry the chosen icon, or `None` when it has it already.
pub fn edit(had: &Choice, chosen: &Choice) -> Option<EntryEdit> {
    if had == chosen {
        return None;
    }
    // A standard icon takes the picture away; a picture leaves the standard icon beneath it.
    Some(match &chosen.custom {
        Some(id) => EntryEdit::SetIcon {
            icon_id: None,
            custom_icon_id: Some(id.clone()),
        },
        None => EntryEdit::SetIcon {
            icon_id: Some(chosen.standard),
            custom_icon_id: None,
        },
    })
}

/// A picture of the database that can be chosen.
pub struct Custom {
    pub id: String,
    pub name: Option<String>,
    /// `None` when it cannot be read: the key stands for it.
    pub picture: Option<Picture>,
}

pub const TITLE: &str = "Choose an icon";
const GRID: u16 = 1701;
/// Room a cell takes, in 96ths of an inch.
const CELL: i32 = 48;

struct State {
    custom: Vec<Custom>,
    current: Choice,
    chosen: Option<Choice>,
}
thread_local! { static STATE: RefCell<Option<State>> = const { RefCell::new(None) }; }

/// The icon at a place of the grid. Choosing a standard one takes a picture away.
fn at(state: &State, index: usize) -> Option<Choice> {
    if index < ICON_NAMES.len() {
        return Some(Choice {
            standard: index as u32,
            custom: None,
        });
    }
    state.custom.get(index - ICON_NAMES.len()).map(|c| Choice {
        standard: state.current.standard,
        custom: Some(c.id.clone()),
    })
}

fn is_current(state: &State, index: usize) -> bool {
    match &state.current.custom {
        Some(id) => index
            .checked_sub(ICON_NAMES.len())
            .and_then(|i| state.custom.get(i))
            .is_some_and(|c| c.id == *id),
        None => index == state.current.standard.min(ICON_NAMES.len() as u32 - 1) as usize,
    }
}

/// What a screen reader calls a place of the grid.
fn name(state: &State, index: usize) -> String {
    let mut name = match index.checked_sub(ICON_NAMES.len()) {
        None => icon_name(index as u32).to_owned(),
        Some(i) => match state.custom.get(i).and_then(|c| c.name.as_deref()) {
            Some(name) if !name.trim().is_empty() => format!("Picture {}", name.trim()),
            _ => format!("Picture {}", i + 1),
        },
    };
    if is_current(state, index) {
        name.push_str(" (current)");
    }
    name
}

fn control(dialog: HWND, id: u16) -> HWND {
    // SAFETY: a lookup of a child of this dialog.
    unsafe { GetDlgItem(dialog, i32::from(id)) }
}

fn message(window: HWND, msg: u32, wp: usize, lp: isize) -> isize {
    // SAFETY: a synchronous message to a control of this dialog; buffers outlive the call.
    unsafe { SendMessageW(window, msg, wp, lp) }
}

fn selected(dialog: HWND) -> Option<usize> {
    usize::try_from(message(
        control(dialog, GRID),
        LVM_GETNEXTITEM,
        usize::MAX,
        LVNI_SELECTED as isize,
    ))
    .ok()
}

fn fill_grid(dialog: HWND, state: &State) {
    let grid = control(dialog, GRID);
    // Cells without pictures of Windows' own: only their room.
    // SAFETY: an image list that the list view owns and destroys.
    let images = unsafe { ImageList_Create(px(40), px(40), ILC_COLOR32, 0, 1) };
    message(grid, LVM_SETIMAGELIST, LVSIL_NORMAL as usize, images as isize);
    message(
        grid,
        LVM_SETICONSPACING,
        0,
        (px(CELL) as u32 | (px(CELL) as u32) << 16) as isize,
    );
    message(grid, WM_SETREDRAW, 0, 0);
    let count = ICON_NAMES.len() + state.custom.len();
    for i in 0..count {
        let mut text = wide(&name(state, i));
        let item = LVITEMW {
            mask: LVIF_TEXT,
            iItem: i as i32,
            pszText: text.as_mut_ptr(),
            ..Default::default()
        };
        message(grid, LVM_INSERTITEMW, 0, &raw const item as isize);
    }
    message(grid, WM_SETREDRAW, 1, 0);
}

fn select(dialog: HWND, at: usize) {
    let grid = control(dialog, GRID);
    let state = LVIS_SELECTED | LVIS_FOCUSED;
    let item = LVITEMW {
        state,
        stateMask: state,
        ..Default::default()
    };
    message(grid, LVM_SETITEMSTATE, at, &raw const item as isize);
    message(grid, LVM_ENSUREVISIBLE, at, 0);
}

fn draw_cell(item: &NMLVCUSTOMDRAW) {
    let grid = item.nmcd.hdr.hwndFrom;
    let index = item.nmcd.dwItemSpec;
    let mut r = RECT {
        left: LVIR_ICON as i32,
        ..Default::default()
    };
    if message(grid, LVM_GETITEMRECT, index, (&raw mut r) as isize) == 0 {
        return;
    }
    let cx = (r.left + r.right) / 2;
    let cy = (r.top + r.bottom) / 2;
    let half = px(40) / 2;
    let cell = draw::rect(cx - half, cy - half, 2 * half, 2 * half);
    let look = look();
    let chosen = message(grid, LVM_GETITEMSTATE, index, LVIS_SELECTED as isize) != 0;
    // SAFETY: a plain query of the focused control.
    let focus = unsafe { windows_sys::Win32::UI::Input::KeyboardAndMouse::GetFocus() } == grid;
    let buffer = Buffer::new(item.nmcd.hdc, &cell);
    let dc = buffer.dc;
    fill(dc, &cell, look.field);
    if chosen {
        round(dc, &cell, px(6), Some(look.chosen), None);
        let edge = if focus { look.accent } else { look.field_line };
        round(dc, &cell, px(6), None, Some((edge, px(2).max(1))));
    } else if item.nmcd.uItemState & CDIS_HOT != 0 {
        round(dc, &cell, px(6), Some(look.hover), None);
    }
    STATE.with_borrow(|state| {
        let Some(s) = state else { return };
        let ink = if chosen { look.on_chosen } else { look.text };
        let picture = index
            .checked_sub(ICON_NAMES.len())
            .and_then(|i| s.custom.get(i))
            .and_then(|c| c.picture.as_ref());
        let glyph = icon_glyph(u32::try_from(index).unwrap_or(0));
        widgets::icon_in(dc, &cell, glyph, picture, ink);
        if is_current(s, index) {
            let mark = draw::rect(cell.right - px(11), cell.bottom - px(11), px(8), px(8));
            draw::dot(dc, &mark, look.accent);
        }
    });
}

/// Put the controls where they belong and give the dialog its size.
fn arrange(dialog: HWND) {
    let margin = px(dialog::MARGIN);
    let (width, mut height) = (px(548), px(500));
    height = height.min(dialog::room(dialog) - px(60));
    let put = |id: u16, x: i32, y: i32, w: i32, h: i32| {
        // SAFETY: a control of this dialog.
        unsafe { MoveWindow(control(dialog, id), x, y, w, h, 0) };
    };
    let buttons = height - px(34 + 20);
    put(
        GRID,
        margin,
        margin - px(4),
        width - 2 * margin,
        buttons - margin - px(12),
    );
    put(IDOK as u16, width - margin - px(216), buttons, px(104), px(34));
    put(
        IDCANCEL as u16,
        width - margin - px(104),
        buttons,
        px(104),
        px(34),
    );
    widgets::set_cards(
        dialog,
        widgets::Cards {
            cards: Vec::new(),
            rules: vec![draw::rect(0, buttons - px(16), width, px(1).max(1))],
        },
    );
    dialog::resize(dialog, width, height);
    // SAFETY: draws the frame of the grid where it is now.
    unsafe { InvalidateRect(dialog, std::ptr::null(), 1) };
}

fn take(dialog: HWND) {
    let Some(index) = selected(dialog) else { return };
    let found = STATE.with_borrow_mut(|state| {
        let s = state.as_mut()?;
        s.chosen = at(s, index);
        s.chosen.as_ref().map(|_| ())
    });
    if found.is_some() {
        // SAFETY: closes this dialog.
        unsafe { EndDialog(dialog, 1) };
    }
}

unsafe extern "system" fn procedure(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> isize {
    match msg {
        WM_INITDIALOG => {
            modal::arm(hwnd);
            widgets::dress(hwnd);
            arrange(hwnd);
            STATE.with_borrow(|state| {
                let Some(s) = state else { return };
                fill_grid(hwnd, s);
                let current = (0..ICON_NAMES.len() + s.custom.len())
                    .find(|i| is_current(s, *i))
                    .unwrap_or(0);
                select(hwnd, current);
                // SAFETY: this dialog's own control.
                unsafe { SetFocus(control(hwnd, GRID)) };
            });
            0 // focus was set above
        }
        WM_TIMER => {
            // A lock, suspend or the idle time is waiting behind this dialog.
            if modal::on_timer(hwnd, wp) {
                // SAFETY: closes this dialog without a choice.
                unsafe { EndDialog(hwnd, 0) };
            }
            0
        }
        WM_NOTIFY => {
            // SAFETY: Windows passes a valid header; NM_CUSTOMDRAW of a list view comes with
            // an NMLVCUSTOMDRAW.
            unsafe {
                let header = &*(lp as *const NMHDR);
                if header.idFrom != usize::from(GRID) {
                    return 0;
                }
                if header.code == NM_CUSTOMDRAW {
                    let item = &*(lp as *const NMLVCUSTOMDRAW);
                    let answer = if item.nmcd.dwDrawStage == CDDS_PREPAINT {
                        CDRF_NOTIFYITEMDRAW
                    } else if item.nmcd.dwDrawStage == CDDS_ITEMPREPAINT {
                        draw_cell(item);
                        CDRF_SKIPDEFAULT
                    } else {
                        CDRF_DODEFAULT
                    };
                    SetWindowLongPtrW(hwnd, DWLP_MSGRESULT as i32, answer as isize);
                    return 1;
                }
                if header.code == NM_DBLCLK {
                    modal::touch();
                    take(hwnd);
                } else if header.code == LVN_ITEMCHANGED {
                    modal::touch();
                }
            }
            0
        }
        WM_COMMAND => {
            modal::touch();
            match (wp & 0xffff) as i32 {
                IDOK => take(hwnd),
                // SAFETY: closes this dialog without a choice.
                IDCANCEL => unsafe {
                    EndDialog(hwnd, 0);
                },
                _ => return 0,
            }
            1
        }
        _ => 0,
    }
}

/// Ask for an icon. `None` on Cancel.
pub fn choose(owner: HWND, current: Choice, custom: Vec<Custom>) -> Option<Choice> {
    widgets::init();
    STATE.with_borrow_mut(|s| {
        *s = Some(State {
            custom,
            current,
            chosen: None,
        });
    });
    let words = Template::build(TITLE, [280, 250], |t| {
        t.item_of(
            "SysListView32",
            WS_TABSTOP
                | WS_BORDER
                | LVS_ICON
                | LVS_SINGLESEL
                | LVS_SHOWSELALWAYS
                // Labels may wrap: unwrapped ones, though not drawn, would widen the grid.
                | LVS_AUTOARRANGE,
            GRID,
            [0; 4],
            "Icons",
        );
        t.item(
            0x0080,
            BS_DEFPUSHBUTTON as u32 | WS_TABSTOP,
            IDOK as u16,
            [0; 4],
            "Choose",
        );
        t.item(
            0x0080,
            BS_PUSHBUTTON as u32 | WS_TABSTOP,
            IDCANCEL as u16,
            [0; 4],
            "Cancel",
        );
        3
    })
    .aligned();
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
    STATE.with_borrow_mut(Option::take).and_then(|s| s.chosen)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn state(current: Choice) -> State {
        State {
            custom: vec![Custom {
                id: "ab".into(),
                name: None,
                picture: None,
            }],
            current,
            chosen: None,
        }
    }

    #[test]
    fn every_place_has_a_name_and_the_current_one_is_marked() {
        let s = state(Choice {
            standard: 1,
            custom: None,
        });
        assert_eq!(name(&s, 0), "Key");
        assert_eq!(name(&s, 1), "Globe (current)");
        assert_eq!(name(&s, 68), "Phone");
        assert_eq!(name(&s, 69), "Picture 1");
        assert_eq!(at(&s, 70), None);
        let s = state(Choice {
            standard: 5,
            custom: Some("ab".into()),
        });
        assert!(is_current(&s, 69) && !is_current(&s, 5));
        assert_eq!(
            at(&s, 3),
            Some(Choice {
                standard: 3,
                custom: None
            })
        );
        // A picture keeps the standard icon beneath it.
        assert_eq!(
            at(&s, 69),
            Some(Choice {
                standard: 5,
                custom: Some("ab".into())
            })
        );
    }

    #[test]
    fn a_choice_becomes_one_edit() {
        let plain = Choice::default();
        assert!(edit(&plain, &plain).is_none());
        let globe = Choice {
            standard: 1,
            custom: None,
        };
        assert!(matches!(
            edit(&plain, &globe),
            Some(EntryEdit::SetIcon {
                icon_id: Some(1),
                custom_icon_id: None
            })
        ));
        let picture = Choice {
            standard: 0,
            custom: Some("ab".into()),
        };
        assert!(matches!(
            edit(&plain, &picture),
            Some(EntryEdit::SetIcon { icon_id: None, custom_icon_id: Some(id) }) if id == "ab"
        ));
        assert!(matches!(
            edit(&picture, &plain),
            Some(EntryEdit::SetIcon {
                icon_id: Some(0),
                custom_icon_id: None
            })
        ));
    }

    #[test]
    fn native_arrows_move_in_the_grid_and_a_lock_changes_nothing() {
        let driver = std::thread::spawn(|| {
            let Some(dialog) = dialog::wait_open(TITLE) else {
                return false;
            };
            // SAFETY: posted messages to the grid of a dialog of this process.
            unsafe {
                let grid = control(dialog, GRID);
                use windows_sys::Win32::UI::Input::KeyboardAndMouse::VK_RIGHT;
                PostMessageW(grid, WM_KEYDOWN, usize::from(VK_RIGHT), 0);
                PostMessageW(dialog, WM_COMMAND, IDOK as usize, 0);
            }
            true
        });
        let current = Choice {
            standard: 1,
            custom: None,
        };
        let chosen = choose(null_mut(), current, Vec::new());
        assert!(driver.join().unwrap_or(false));
        assert_eq!(chosen.map(|c| c.standard), Some(2));

        // A lock waiting behind the dialog closes it with no choice. The same test as above: the
        // helper finds a dialog by its title, so two of them must not be open at once.
        modal::request_lock();
        assert_eq!(choose(null_mut(), Choice::default(), Vec::new()), None);
        modal::clear();
    }
}
