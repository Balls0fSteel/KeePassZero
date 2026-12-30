//! Win32 shell, one top-level window per database, all on one UI thread.
//! Window callbacks enqueue actions (tagged with their window) only, so a
//! nested message pump never borrows a session or aliases a Rust reference. What is drawn is
//! apart from its window (`Panes`), so that the callbacks can paint and hide a shown value.
#[path = "away.rs"]
mod away;
#[path = "chosen.rs"]
mod chosen;
#[path = "health.rs"]
mod health;
#[path = "layout.rs"]
mod layout;
#[path = "menus.rs"]
mod menus;
#[path = "qrbox.rs"]
mod qrbox;
#[path = "transfer.rs"]
mod transfer;

use super::{
    attachments, batch,
    browser::{BrowserEvent, PasskeyWrite},
    browser_ui::{self, Next, Snap},
    clipboard::{self, Clipboard},
    control::{self, Control, Quiet, wide},
    cost, dbsettings, details, dialog, draw, edition, fields, genbox, glyphs, groups, hello, history, hwkey,
    iconbox, instances,
    listing::{self, Place, Sort},
    listpick,
    localtime::{self, DateBox, Minute},
    modal, newdb, oldpass, openfile, otpsetup,
    panes::{self, Acts, Carried, Code, DetailList, Edges, Ids, Page, Panes, Part, REVEAL, Shown, Wish},
    passgen,
    saving::{self, Change, FIELDS, Failure, Flush, HwKeyChange, KeyChange, Target, Write},
    session::{self, Pending},
    settings,
    theme::{self, Face, px},
    update,
    watch::Watch,
    widgets,
};
use crate::single::{self, Ask, Claim};
use away::raise;
use kpz_ffi::{
    AttachmentInfo, EntryDetail, EntryEdit, EntrySummary, GroupInfo, HealthReport, ImportFile, ImportSummary,
    SecretBytes, SecretString, Vault,
};
use menus::Menus;
use std::{
    cell::{Cell, RefCell},
    collections::VecDeque,
    ffi::OsString,
    os::windows::ffi::OsStringExt,
    path::PathBuf,
    ptr::null_mut,
    rc::Rc,
    sync::{Arc, Mutex, mpsc},
    time::{Instant, SystemTime, UNIX_EPOCH},
};
use windows_sys::{
    Win32::{
        Foundation::*,
        Graphics::Gdi::*,
        System::{LibraryLoader::GetModuleHandleW, RemoteDesktop::*},
        UI::{
            Controls::{
                DATETIMEPICK_CLASSW, DRAWITEMSTRUCT, Dialogs::*, EM_EMPTYUNDOBUFFER, EM_GETMODIFY,
                EM_GETPASSWORDCHAR, EM_GETSEL, EM_SETLIMITTEXT, EM_SETMODIFY, EM_SETPASSWORDCHAR,
                MEASUREITEMSTRUCT, ODT_MENU,
            },
            HiDpi::*,
            Input::KeyboardAndMouse::*,
            Shell::{DefSubclassProc, RemoveWindowSubclass, SetWindowSubclass},
            WindowsAndMessaging::*,
        },
    },
    core::w,
};
use zeroize::{Zeroize, Zeroizing};

/// The longest a lock waits for a running hardware-key save before it hides the window and goes on
/// when the save reports (R15).
const LOCK_WAIT: std::time::Duration = std::time::Duration::from_secs(2);
const OPEN: usize = 101;
const KEY: usize = 102;
const UNLOCK: usize = 103;
const LOCK: usize = 104;
const FIND: usize = 105;
const GROUP: usize = 106;
const ENTRY: usize = 107;
const USER: usize = 108;
const PASSWORD: usize = 109;
const CODE: usize = 110;
const PASS: usize = 111;
const CANCEL: usize = 112;

const NEW: usize = 113;
const EDIT: usize = 114;
const SAVE: usize = 115;
const DISCARD: usize = 116;
const RECOVER: usize = 117;
const EXPORT: usize = 118;
const MERGE: usize = 119;
const NEW_GROUP: usize = 120;
const RENAME_GROUP: usize = 121;
const DELETE_GROUP: usize = 122;
const MOVE_ENTRY: usize = 123;
const DELETE_ENTRY: usize = 124;
const GENERATE: usize = 125;
const ADD_ATTACH: usize = 126;
const SAVE_ATTACH: usize = 127;
const REMOVE_ATTACH: usize = 128;
const CF_LIST: usize = 130;
const CF_ADD: usize = 131;
const CF_EDIT: usize = 132;
const CF_REMOVE: usize = 133;
const CF_PROTECT: usize = 134;
const HISTORY: usize = 135;
const NEW_DB: usize = 136;
const DATABASE: usize = 137;
const RECENT: usize = 138;
const RECENT_CLEAR: usize = 139;
const NEW_WINDOW: usize = 140;
const SETTINGS: usize = 141;
const CLOSE_WINDOW: usize = 142;
const HELLO: usize = 143;
const HELLO_FORGET: usize = 144;
const BROWSER: usize = 145;
const STORE_GUIDE: usize = 146;
const UPDATE: usize = 129;
/// The "Use a hardware key" box on the unlock screen, its key and slot lists, Refresh, and the
/// Cancel that ends a wait for the key during a save.
const HW_CHECK: usize = 147;
const HW_KEYS: usize = 148;
const HW_SLOT: usize = 149;
const HW_REFRESH: usize = 150;
const HW_CANCEL: usize = 151;
/// Set up, replace or remove a one-time code, or remove a passkey.
const CODE_SETUP: usize = 152;
const READ_QR: usize = 179;
/// The password health list, and the import and export of other programs' files.
const HEALTH: usize = 153;
const IMPORT: usize = 154;
const EXPORT_CSV: usize = 155;
const DUPLICATE: usize = 156;
const FAVORITE: usize = 157;
/// The details list, and what can be done with its lines and the website.
const DETAILS: usize = 158;
const SHOW: usize = 159;
const COPY_VALUE: usize = 160;
const OPEN_SITE: usize = 161;
const COPY_SITE: usize = 162;
const UNDO: usize = 163;
const REDO: usize = 164;
/// The orders of the entry list, in the order of `Sort::ALL`, and turning it around.
const SORT: usize = 165;
const SORT_LAST: usize = 168;
const SORT_REVERSED: usize = 169;
/// The password generator by itself.
const GENERATOR: usize = 170;
/// The buttons that open a menu.
const MENU: usize = 171;
const MORE: usize = 172;
const GROUP_MORE: usize = 173;
const SORT_MENU: usize = 174;
/// Back from the locked page to the first one.
const BACK: usize = 175;
/// Show or hide what is typed in a password box: on the locked page, and in the form.
const EYE: usize = 176;
const EYE_FORM: usize = 177;
/// The heads of the table's columns, in the order of `Sort::ALL`.
const COLUMN: usize = 180;
const COLUMN_LAST: usize = 183;
/// How the entries are shown.
const VIEW_LIST: usize = 184;
const VIEW_TABLE: usize = 185;
/// Said when the table is chosen in a window too narrow for it.
const TABLE_WAITS: &str = "The table appears when the window is wider.";
/// What only several chosen entries have.
const ADD_TAG: usize = 190;
const REMOVE_TAG: usize = 191;
/// The box for the expiry date in the editor.
const EXPIRES: usize = 207;
/// The switch before it.
const EXPIRES_ON: usize = 208;
/// The button beside the title that shows and changes the icon.
const ENTRY_ICON: usize = 178;
/// The groups follow the ready-made lists on the left, the tags follow the groups.
const FIRST_GROUP: usize = listing::LISTS.len();
/// The statuses after an undo and a redo.
const UNDONE: &str = "Undone.";
const REDONE: &str = "Redone.";
/// The status after a duplicate, which also tells `complete_result` to select the copy.
const DUPLICATED: &str = "Entry duplicated.";
/// The title of the list that button opens for an entry with a code or a passkey.
const CODE_CHOICE: &str = "One-time code and passkey";
/// The smallest client area the layout is made for, at 96 dpi. A laptop at 1920 x 1080 and
/// 150% has a work area of 1280 x 672, and the window with its frame and menu must fit it.
const MIN_CLIENT: (i32, i32) = (764, 600);
/// The boxes of the form from top to bottom, by their place in `FIELDS`.
const FORM_ORDER: [usize; 5] = [0, 1, 3, 2, 4];
/// The key file button while there is none.
const KEY_FILE: &str = "Add a key file…";
/// The edit box for tags.
const TAGS_FIELD: usize = 206;
/// The edit box for the title, whose first letter is on the icon tile.
const TITLE_FIELD: usize = 201;
/// The edit box for the new password.
const PW_FIELD: usize = 204;

enum Action {
    Command(usize),
    /// A right click, or the menu key, in the control with this number; where the mouse is.
    Context(usize, Option<(i32, i32)>),
    /// Text of a shown password that Windows was asked to copy, and the box it is cut from.
    Copy(Zeroizing<String>, Option<Control>),
    /// The mouse opened, closed or dropped something in the list of groups.
    Wish(Wish),
    /// Windows changed between light and dark, or its colours.
    Look,
    /// The window is on a display with another scale now.
    Scale,
    Resize,
    /// The window is wanted in front; whether it was hidden.
    Shown(bool),
    Tick,
    Close,
}
/// An action and the window it is for.
struct Event {
    window: HWND,
    action: Action,
}
/// What a window asks the loop to do for it (the loop owns the window list).
enum Request {
    NewWindow,
    /// A window for this database.
    Open(PathBuf),
    /// What a second start of the program was given: not checked yet.
    Given(PathBuf),
}
thread_local! {
    static QUEUE: RefCell<VecDeque<Event>> = const { RefCell::new(VecDeque::new()) };
    static REQUESTS: RefCell<VecDeque<Request>> = const { RefCell::new(VecDeque::new()) };
    /// Which window holds which database file.
    static HELD: RefCell<instances::Registry<isize>> = RefCell::new(instances::Registry::default());
}
thread_local! {
    /// What every window shows.
    static VIEWS: RefCell<Vec<(HWND, Rc<Panes>)>> = const { RefCell::new(Vec::new()) };
}
fn panes_of(window: HWND) -> Option<Rc<Panes>> {
    VIEWS.with_borrow(|v| v.iter().find(|(w, _)| *w == window).map(|(_, view)| view.clone()))
}
thread_local! {
    /// Set when the message loop ends: windows dropped after that are the app closing,
    /// not the user closing them, so the reopen list is left as it was.
    static SHUTTING_DOWN: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}
// Test hook: the Store guide is counted instead of shown as a real modal.
#[cfg(test)]
thread_local! {
    static GUIDE_HOOK: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
    static GUIDE_SHOWN: std::cell::Cell<u32> = const { std::cell::Cell::new(0) };
}
// Test hook: the address is kept instead of opened in a browser.
#[cfg(test)]
thread_local! {
    static OPENED: RefCell<Vec<String>> = const { RefCell::new(Vec::new()) };
}
/// Open a checked web address in the user's browser.
fn open_in_browser(owner: HWND, address: &str) -> bool {
    #[cfg(test)]
    {
        OPENED.with_borrow_mut(|o| o.push(address.to_owned()));
        !owner.is_null()
    }
    #[cfg(not(test))]
    // SAFETY: the strings end in a NUL and outlive the call; no parameters are passed.
    unsafe {
        windows_sys::Win32::UI::Shell::ShellExecuteW(
            owner,
            w!("open"),
            wide(address).as_ptr(),
            std::ptr::null(),
            std::ptr::null(),
            SW_SHOWNORMAL,
        ) as isize
            > 32
    }
}
fn send(window: HWND, action: Action) {
    QUEUE.with_borrow_mut(|q| q.push_back(Event { window, action }));
}
fn key(window: HWND) -> isize {
    window as isize
}

/// A password box lets its text be copied while it is shown. Windows would leave that on the
/// clipboard for good and in its history, so Copy and Cut go through the program's own copy.
fn guard_copy(edit: HWND) {
    // SAFETY: a live text box of this thread.
    unsafe { SetWindowSubclass(edit, Some(guarded), 3, 0) };
}

unsafe extern "system" fn guarded(
    window: HWND,
    msg: u32,
    wp: WPARAM,
    lp: LPARAM,
    id: usize,
    _: usize,
) -> LRESULT {
    let copies = control::copies(msg, wp);
    let cuts = copies == Some(true);
    // SAFETY: the arguments of this message, for a control of this thread.
    unsafe {
        if msg == WM_NCDESTROY {
            RemoveWindowSubclass(window, Some(guarded), id);
        }
        if copies.is_none() || SendMessageW(window, EM_GETPASSWORDCHAR, 0, 0) != 0 {
            return DefSubclassProc(window, msg, wp, lp);
        }
        let (mut from, mut to) = (0u32, 0u32);
        SendMessageW(window, EM_GETSEL, &raw mut from as WPARAM, &raw mut to as LPARAM);
        let length = GetWindowTextLengthW(window).max(0) as usize;
        let mut text = Zeroizing::new(vec![0u16; length + 1]);
        let got = GetWindowTextW(window, text.as_mut_ptr(), text.len() as i32).max(0) as usize;
        let chosen = text
            .get(from as usize..(to as usize).min(got))
            .unwrap_or_default();
        if let Some(chosen) = String::from_utf16(chosen).ok().filter(|t| !t.is_empty()) {
            let from = cuts.then_some(Control(window));
            send(
                GetAncestor(window, GA_ROOT),
                Action::Copy(Zeroizing::new(chosen), from),
            );
        }
        0
    }
}

/// Draw a window and everything in it in the colours of now.
fn show_look(root: HWND) {
    theme::dress_frame(root, theme::look().chrome);
    theme::dress_children(root);
    // SAFETY: draws a window of this thread again.
    unsafe {
        RedrawWindow(
            root,
            std::ptr::null(),
            null_mut(),
            RDW_INVALIDATE | RDW_ALLCHILDREN | RDW_ERASE,
        );
    }
}

unsafe extern "system" fn procedure(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    // What is drawn or measured here is in the scale of this window's display.
    let _scale = theme::scoped(hwnd);
    // SAFETY: the arguments of this very message, for both.
    if let Some(done) =
        unsafe { widgets::message(hwnd, msg, wp, lp).or_else(|| theme::message(hwnd, msg, wp, lp)) }
    {
        return done;
    }
    match msg {
        WM_ERASEBKGND => return 1,
        WM_PAINT => {
            // SAFETY: a paint of this window between BeginPaint and EndPaint.
            unsafe {
                let mut paint = PAINTSTRUCT::default();
                let dc = BeginPaint(hwnd, &mut paint);
                let mut r = RECT::default();
                GetClientRect(hwnd, &mut r);
                if let Some(panes) = panes_of(hwnd) {
                    panes.paint(hwnd, dc, &r);
                }
                EndPaint(hwnd, &paint);
            }
        }
        WM_DRAWITEM => {
            // SAFETY: Windows passes a valid structure for the length of this message.
            let item = unsafe { &*(lp as *const DRAWITEMSTRUCT) };
            if item.CtlType == ODT_MENU {
                // SAFETY: the structure of this message, for a menu of ours.
                unsafe { menus::draw(item) };
                return 1;
            }
            if panes_of(hwnd).is_some_and(|panes| panes.draw_item(item)) {
                return 1;
            }
        }
        WM_MEASUREITEM => {
            // SAFETY: Windows passes a writable structure for the length of this message.
            let item = unsafe { &mut *(lp as *mut MEASUREITEMSTRUCT) };
            if item.CtlType == ODT_MENU {
                // SAFETY: as above, for a menu of ours.
                unsafe { menus::measure(item) };
                return 1;
            }
            return unsafe { DefWindowProcW(hwnd, msg, wp, lp) };
        }
        // A letter typed in a menu: the menus draw their items, so they also read the letters.
        WM_MENUCHAR => return menus::letter(lp as HMENU, wp as u16),
        WM_DPICHANGED => {
            theme::set_window_dpi(hwnd, i32::from(wp as u16));
            crate::tray::window_icons(hwnd, Some(u32::from(wp as u16)));
            // Before the move below, whose resize must find the new scale.
            send(hwnd, Action::Scale);
            // SAFETY: Windows suggests a place for the window on its new display.
            unsafe {
                let r = &*(lp as *const RECT);
                SetWindowPos(
                    hwnd,
                    null_mut(),
                    r.left,
                    r.top,
                    r.right - r.left,
                    r.bottom - r.top,
                    SWP_NOZORDER | SWP_NOACTIVATE,
                );
            }
        }
        WM_DESTROY => {
            crate::tray::window_icons(hwnd, None);
            theme::forget_window(hwnd);
        }
        WM_LBUTTONDOWN => theme::click_frame(hwnd, lp as i16 as i32, (lp >> 16) as i16 as i32),
        WM_CONTEXTMENU => {
            // SAFETY: a plain query of the control that was clicked.
            let id = unsafe { GetDlgCtrlID(wp as HWND) } as usize;
            if !matches!(id, GROUP | ENTRY | DETAILS) {
                return unsafe { DefWindowProcW(hwnd, msg, wp, lp) };
            }
            let place = (lp as i16 as i32, (lp >> 16) as i16 as i32);
            send(hwnd, Action::Context(id, (lp != -1).then_some(place)));
        }
        // Alt, F10, and the letters that opened the menus of a menu bar.
        WM_SYSCOMMAND
            if wp & 0xFFF0 == SC_KEYMENU as usize
                && matches!(u8::try_from(lp).unwrap_or(b' '), 0 | b'f' | b'e' | b'v') =>
        {
            send(hwnd, Action::Command(MENU))
        }
        WM_SETTINGCHANGE | WM_SYSCOLORCHANGE | WM_THEMECHANGED => {
            send(hwnd, Action::Look);
            // SAFETY: a query of this window.
            if unsafe { IsWindowEnabled(hwnd) } == 0 {
                // The queue waits for the dialog over this window; the colours do not.
                theme::reload();
                show_look(hwnd);
            }
            return unsafe { DefWindowProcW(hwnd, msg, wp, lp) };
        }
        WM_COMMAND if wp & 0xffff == DETAILS && (wp >> 16) as u32 == LBN_DBLCLK => {
            send(hwnd, Action::Command(COPY_VALUE))
        }
        WM_COMMAND if wp & 0xffff == GROUP && (wp >> 16) as u32 == panes::WISHES => {
            if let Some(panes) = panes_of(hwnd) {
                for wish in panes.wishes.take() {
                    send(hwnd, Action::Wish(wish));
                }
            }
        }
        // The keyboard came to the bare window: wake the loop, which gives it back.
        // SAFETY: a message without content to this window.
        WM_SETFOCUS => unsafe {
            PostMessageW(hwnd, WM_NULL, 0, 0);
        },
        // A menu item (File > Close window) is not a button.
        WM_COMMAND if wp & 0xffff == CLOSE_WINDOW && lp == 0 => send(hwnd, Action::Close),
        WM_COMMAND => {
            let id = wp & 0xffff;
            let notice = (wp >> 16) as u32;
            if matches!(
                (id, notice),
                (FIND | PW_FIELD | TITLE_FIELD, EN_CHANGE)
                    | (GROUP | ENTRY | DETAILS, LBN_SELCHANGE)
                    | (RECENT, LBN_DBLCLK)
            ) || (notice == BN_CLICKED
                && matches!(
                    id,
                    OPEN | KEY
                        | UNLOCK
                        | LOCK
                        | USER
                        | PASSWORD
                        | CODE
                        | CODE_SETUP
                        | READ_QR
                        | CANCEL
                        | NEW
                        | EDIT
                        | SAVE
                        | DISCARD
                        | RECOVER
                        | MERGE
                        | EXPORT
                        | NEW_GROUP
                        | RENAME_GROUP
                        | DELETE_GROUP
                        | MOVE_ENTRY
                        | DELETE_ENTRY
                        | GENERATE
                        | GENERATOR
                        | ADD_ATTACH
                        | SAVE_ATTACH
                        | REMOVE_ATTACH
                        | CF_ADD
                        | CF_EDIT
                        | CF_REMOVE
                        | CF_PROTECT
                        | HISTORY
                        | NEW_DB
                        | DATABASE
                        | RECENT_CLEAR
                        | NEW_WINDOW
                        | SETTINGS
                        | BROWSER
                        | HELLO
                        | HELLO_FORGET
                        | STORE_GUIDE
                        | UPDATE
                        | HW_CHECK
                        | HW_REFRESH
                        | HW_CANCEL
                        | HEALTH
                        | IMPORT
                        | EXPORT_CSV
                        | DUPLICATE
                        | FAVORITE
                        | ADD_TAG
                        | REMOVE_TAG
                        | SHOW
                        | COPY_VALUE
                        | OPEN_SITE
                        | COPY_SITE
                        | MENU
                        | MORE
                        | GROUP_MORE
                        | SORT_MENU
                        | BACK
                        | EYE
                        | EYE_FORM
                        | ENTRY_ICON
                        | EXPIRES_ON
                        | UNDO
                        | REDO
                        | SORT..=SORT_REVERSED
                        | COLUMN..=COLUMN_LAST
                        | VIEW_LIST
                        | VIEW_TABLE
                ))
            {
                send(hwnd, Action::Command(id));
            } else if matches!(
                (id, notice),
                (
                    GROUP | ENTRY | DETAILS | RECENT | CF_LIST,
                    LBN_SETFOCUS | LBN_KILLFOCUS
                )
            ) {
                // The chosen line looks different where the keyboard is.
                Control(lp as HWND).redraw();
            }
        }
        WM_SIZE if wp == SIZE_MINIMIZED as usize => {
            if let Some(panes) = panes_of(hwnd) {
                panes.view.conceal();
            }
            if settings::current().lock_on_minimize {
                modal::request_lock();
                send(hwnd, Action::Command(LOCK))
            }
        }
        WM_SIZE => send(hwnd, Action::Resize),
        WM_WTSSESSION_CHANGE
            if matches!(
                wp as u32,
                WTS_SESSION_LOCK | WTS_CONSOLE_DISCONNECT | WTS_REMOTE_DISCONNECT
            ) =>
        {
            // Also tells any open dialog to close: the queue is only drained after it.
            modal::request_lock();
            send(hwnd, Action::Command(LOCK))
        }
        WM_POWERBROADCAST if wp == PBT_APMSUSPEND as usize => {
            modal::request_lock();
            send(hwnd, Action::Command(LOCK));
            return 1;
        }
        // Logging off or shutting down: lock now, whatever dialog is open.
        WM_QUERYENDSESSION => {
            modal::request_lock();
            send(hwnd, Action::Command(LOCK));
            // Wakes the loop at once: it does not return for a message that was sent.
            unsafe { PostMessageW(hwnd, WM_NULL, 0, 0) };
            return 1;
        }
        WM_ENDSESSION => {
            modal::request_lock();
            send(hwnd, Action::Command(LOCK));
            // Windows may end the process as soon as this returns. The lock that the question
            // before queued has handed an open form to a worker: let it reach the disk.
            if wp != 0 {
                saving::finish_writes(std::time::Duration::from_secs(4));
            }
        }
        WM_TIMER => {
            // Actions wait while a dialog of any window is open. These two must not.
            if let Some(panes) = panes_of(hwnd) {
                panes.view.expire();
            }
            menus::give_way();
            clipboard::expire();
            send(hwnd, Action::Tick)
        }
        WM_CLOSE => send(hwnd, Action::Close),
        WM_GETMINMAXINFO => {
            // SAFETY: Windows provides a writable MINMAXINFO for this message.
            unsafe {
                let (x, y) = min_window();
                (*(lp as *mut MINMAXINFO)).ptMinTrackSize = POINT { x, y };
            }
        }
        _ => return unsafe { DefWindowProcW(hwnd, msg, wp, lp) },
    }
    0
}

/// The smallest window: [`MIN_CLIENT`] and the frame and caption around it.
fn min_window() -> (i32, i32) {
    // SAFETY: plain queries.
    unsafe {
        let of = |what| GetSystemMetricsForDpi(what, theme::dpi() as u32);
        let frame = 2 * (of(SM_CXSIZEFRAME) + of(SM_CXPADDEDBORDER));
        let caption = of(SM_CYCAPTION);
        (px(MIN_CLIENT.0) + frame, px(MIN_CLIENT.1) + frame + caption)
    }
}

/// Move a new window so that all of it is on the screen, smaller if it must be.
fn fit_to_screen(window: HWND) {
    // SAFETY: a live window of this thread; both structures are plain data with their size set.
    unsafe {
        let mut rect = RECT::default();
        let mut info = MONITORINFO {
            cbSize: size_of::<MONITORINFO>() as u32,
            ..Default::default()
        };
        if GetWindowRect(window, &mut rect) == 0
            || GetMonitorInfoW(MonitorFromWindow(window, MONITOR_DEFAULTTONEAREST), &mut info) == 0
        {
            return;
        }
        let work = info.rcWork;
        let (min_width, min_height) = min_window();
        let width = (rect.right - rect.left)
            .min(work.right - work.left)
            .max(min_width);
        let height = (rect.bottom - rect.top)
            .min(work.bottom - work.top)
            .max(min_height);
        let x = rect.left.min(work.right - width).max(work.left);
        let y = rect.top.min(work.bottom - height).max(work.top);
        MoveWindow(window, x, y, width, height, 0);
    }
}

/// Unix seconds now.
fn unix_now() -> i64 {
    i64::try_from(hello::now()).unwrap_or(0)
}

/// What an unlock was started with, kept until its result: after a yes to the question about an
/// unusual cost the same unlock runs again.
struct Attempt {
    path: PathBuf,
    key: Option<PathBuf>,
    password: Option<SecretBytes>,
    hardware: Option<hwkey::Key>,
}

/// What the head of the details shows.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Head {
    None,
    Entry,
    /// An entry in the recycle bin.
    Binned,
    /// Several entries.
    Many,
}

struct Window {
    root: HWND,
    scale: i32,
    /// The colours its controls have.
    look: Cell<theme::Look>,
    panes: Rc<Panes>,
    menus: Menus,
    back: Control,
    app: Control,
    brand: Control,
    tagline: Control,
    folder: Control,
    eye: Control,
    form_eye: Control,
    undo: Control,
    redo: Control,
    menu_button: Control,
    group_more: Control,
    entry_count: Control,
    sort: Control,
    /// The heads of the table's columns.
    columns: [Control; 4],
    tile: Control,
    group_path: Control,
    restore: Control,
    star: Control,
    more: Control,
    many: chosen::Buttons,
    title: Control,
    status: Control,
    open: Control,
    new_db: Control,
    file: Control,
    key: Control,
    pass_label: Control,
    pass: Control,
    unlock: Control,
    hello: Control,
    hello_forget: Control,
    hw_check: Control,
    hw_keys: Control,
    hw_slot: Control,
    hw_refresh: Control,
    hw_note: Control,
    hw_cancel: Control,
    cancel: Control,
    lock: Control,
    find: Control,
    find_label: Control,
    groups: Control,
    entry_label: Control,
    entries: Control,
    detail_label: Control,
    details: Control,
    new_entry: Control,
    edit: Control,
    save: Control,
    discard: Control,
    recover: Control,
    export: Control,
    new_group: Control,
    generate: Control,
    strength: Control,
    tags_label: Control,
    tags: Control,
    cf_label: Control,
    cf_list: Control,
    cf_add: Control,
    cf_edit: Control,
    cf_remove: Control,
    cf_protect: Control,
    icon_button: Control,
    /// The icon the form shows, and the one the entry had.
    entry_icon: iconbox::Choice,
    stored_icon: iconbox::Choice,
    recent_label: Control,
    recent: Control,
    recent_clear: Control,
    /// How many edits wait under Recover.
    pending_copies: Cell<usize>,
    /// Since when a typed password is shown as text.
    eyes: Cell<Option<Instant>>,
    /// When the page last changed: the second click of a double click on the old page must not
    /// press what is there now.
    turned: Cell<Option<Instant>>,
    /// The pending work makes a new database, whose file is not there yet.
    making: bool,
    /// The control that had the keyboard last.
    focused: HWND,
    /// The paths behind the recent list, in list order.
    recent_paths: Vec<String>,
    /// Set when this window has finished closing: the loop drops it.
    done: bool,
    /// The custom fields in the editor, in list order.
    custom: Vec<fields::Custom>,
    /// The stored custom fields and tags the editor started from.
    stored_fields: Vec<kpz_ffi::FieldInfo>,
    stored_tags: Vec<String>,
    /// The entry the details list shows.
    detail_entry: RefCell<String>,
    /// The names of its files, as the details list numbers them.
    shown_files: RefCell<Vec<String>>,
    /// What the layout made room for above the details.
    head: Cell<Head>,
    expires_label: Control,
    expires_on: Control,
    expires: Control,
    /// What the date box held when the editor opened, and whether it cannot show the date.
    stored_expiry: Option<Minute>,
    expiry_blocked: bool,
    /// The selected entry's attachments, in list order.
    attachments: RefCell<Vec<AttachmentInfo>>,
    /// Generator choices, kept for this run only.
    generator: passgen::Settings,
    /// Past-tense text for the group or placement command being saved.
    structural: Option<&'static str>,
    /// The write in flight only stages the open form as a draft (the window is locking).
    drafting: bool,
    /// The key file the open database will use once a master key change is saved.
    rekey: Option<Option<PathBuf>>,
    fields: [(Control, Control); 5],
    blocked: [bool; 5],
    editing: Option<Target>,
    upgrade: bool,
    identity: Option<kpz_store::FileIdentity>,
    backups: Option<PathBuf>,
    recovering: bool,
    writing: Option<mpsc::Receiver<saving::Outcome>>,
    /// A plaintext attachment copy being written off the UI thread.
    copying: Option<mpsc::Receiver<Result<(), &'static str>>>,
    /// The password health check that runs, and the line its list starts on.
    checking: Option<(mpsc::Receiver<Option<HealthReport>>, usize)>,
    /// Show the health list again, on this line, once the save that runs has succeeded.
    recheck: Option<usize>,
    /// Another program's export being read off the UI thread.
    importing: Option<mpsc::Receiver<ImportRead>>,
    watch: Option<Watch>,
    /// The watch that a save stopped: goes on when the save was refused before it wrote.
    parked: Option<Watch>,
    /// Said before the result of the next check of the file.
    notice: Option<&'static str>,
    emergency: Option<Vec<u8>>,
    closing: bool,
    /// The last window was closed and hides when the save that runs has ended (`away.rs`).
    leaving: bool,
    /// The window was locked while a hardware-key save was still running (R15): nothing is
    /// shown, the vault and the form stay in memory only until that save reports, then the
    /// lock goes on (an edit whose save failed becomes a draft first).
    locking: bool,
    /// A warning that the unlocked database is below the key-derivation floor (D27, R21),
    /// said once in the status line.
    weak_kdf: Option<String>,
    /// The open file had the read-only attribute when the groups were last read.
    file_read_only: bool,
    path: Option<PathBuf>,
    key_path: Option<PathBuf>,
    /// The key file that belongs to this database, as far as an unlock with its credentials, a
    /// new database or a key change in this window told.
    key_in_file: newdb::KeyFileInUse,
    pending: Option<Pending>,
    /// The unlock in flight, unless it is one with Windows Hello.
    attempt: Option<Attempt>,
    /// Windows Hello (D23): a usable file exists for the chosen database.
    hello_offer: bool,
    /// Set while a Hello unlock runs; its worker leaves the session secret here.
    hello_slot: Option<Arc<Mutex<Option<hello::Armed>>>>,
    /// The session secret, so a save can refresh the Hello file without a second gesture.
    hello_session: Option<hello::Armed>,
    /// The YubiKeys found when the list was last refreshed, in list order.
    hw_found: Vec<hwkey::KeyInfo>,
    /// The key this window's open database is protected by (device and slot), if any.
    key_device: Option<hwkey::Key>,
    /// The key an unlock, create or key change in flight is using; adopted when it succeeds.
    pending_key: Option<hwkey::Key>,
    /// What a master key change in flight leaves of the hardware key (`None`: unchanged).
    hw_after: Option<Option<hwkey::Key>>,
    /// A Hello file being made after a password unlock (the prompt waits on a worker).
    hello_job: Option<mpsc::Receiver<Result<hello::Armed, hello::Fail>>>,
    vault: Option<Arc<Vault>>,
    /// This window's side of browser support: the gate that keeps browser edits from landing
    /// behind a save, and which revision of the vault the last save covered.
    link: browser_ui::Link,
    /// The write in flight saves changes that came from the browser.
    browser_flush: bool,
    /// Registration waiting for the current browser flush to be verified.
    passkey_save: Option<PasskeyWrite>,
    /// A check of the disk copy that found a browser request still inside the vault: tried
    /// again on the next tick (the gate stays paused so nothing new enters).
    retry_sync: Option<RetrySync>,
    folders: Vec<GroupInfo>,
    /// Which groups are closed, and the database that is about.
    tree: groups::Tree,
    tree_of: Option<PathBuf>,
    /// The groups in the list on the left: all but those in a closed one.
    lines: Vec<GroupInfo>,
    /// How many entries the lists and the tags have.
    counts: ([usize; FIRST_GROUP], Vec<usize>),
    /// The tags below the groups in the list on the left.
    tag_lines: Vec<String>,
    rows: Vec<EntrySummary>,
    clipboard: Clipboard,
    last: Instant,
}

/// A recognized export and what importing it would do.
type ImportRead = Result<(Arc<ImportFile>, ImportSummary), &'static str>;

/// What `sync_change` keeps while it waits for the gate.
struct RetrySync {
    revision: saving::Revision,
    manual: Option<PathBuf>,
}

/// A browser request is still inside the vault: not a failure, try again.
const BROWSER_BUSY: &str = "A browser request is still running. Trying again.";

fn pick(owner: HWND, key: bool, export: bool) -> Option<PathBuf> {
    let mut buffer = vec![0u16; 32768];
    let mut dialog = OPENFILENAMEW {
        lpstrDefExt: if export { w!("kdbx") } else { std::ptr::null() },
        lpstrTitle: if export {
            w!("Save recovered copy under a new name")
        } else {
            std::ptr::null()
        },
        lStructSize: size_of::<OPENFILENAMEW>() as u32,
        hwndOwner: owner,
        lpstrFile: buffer.as_mut_ptr(),
        nMaxFile: buffer.len() as u32,
        lpstrFilter: if key {
            w!("Key files\0*.key;*.keyx\0All files\0*.*\0")
        } else {
            w!("KeePass databases\0*.kdbx\0")
        },
        Flags: OFN_EXPLORER
            | (if export { 0 } else { OFN_FILEMUSTEXIST })
            | OFN_PATHMUSTEXIST
            | OFN_DONTADDTORECENT
            | OFN_NOCHANGEDIR,
        ..Default::default()
    };
    let _guard = modal::Guard::file_dialog(owner);
    // SAFETY: the dialog is modal and all buffers outlive it.
    if unsafe {
        if export {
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

/// A field whose value is a web address: the website and the further addresses.
fn is_address(name: &str) -> bool {
    name == "URL" || name.starts_with("KP2A_URL")
}

/// A line of the custom fields in the form. A password inside a web address is not shown; Edit
/// shows it.
fn custom_line(field: &fields::Custom) -> String {
    match &field.value {
        Some(value) if !field.protected && is_address(&field.name) => fields::Custom {
            name: field.name.clone(),
            value: Some(Zeroizing::new(
                kpz_core::snapshot::without_password(value).into_owned(),
            )),
            protected: false,
            from: None,
        }
        .describe(),
        _ => field.describe(),
    }
}

/// A file dialog for any file: open one to attach (`save_as` is `None`), or
/// choose where to write an attachment copy.
fn pick_attachment(owner: HWND, save_as: Option<&str>) -> Option<PathBuf> {
    pick_file(owner, save_as, false)
}

fn pick_file(owner: HWND, save_as: Option<&str>, qr: bool) -> Option<PathBuf> {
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
        lpstrFilter: if qr {
            w!("Screenshots\0*.png;*.jpg;*.jpeg;*.bmp\0All files\0*.*\0")
        } else {
            w!("All files\0*.*\0")
        },
        lpstrTitle: if qr {
            w!("Choose a QR image")
        } else if save_as.is_some() {
            w!("Save an unencrypted copy of the attachment")
        } else {
            w!("Choose a file to attach (up to 16 MiB)")
        },
        Flags: OFN_EXPLORER
            | OFN_PATHMUSTEXIST
            | OFN_DONTADDTORECENT
            | OFN_NOCHANGEDIR
            | if save_as.is_some() {
                OFN_OVERWRITEPROMPT
            } else {
                OFN_FILEMUSTEXIST
            },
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

impl Window {
    /// Show the recent list from the shared settings.
    fn fill_recent(&mut self) {
        self.recent.reset();
        self.recent_paths = settings::current().recent;
        let mut looks = Vec::new();
        for path in &self.recent_paths {
            let p = std::path::Path::new(path);
            let name = p.file_stem().map(|n| n.to_string_lossy().into_owned());
            let folder = p.parent().map(|d| d.to_string_lossy().into_owned());
            let (name, folder) = (name.unwrap_or_else(|| path.clone()), folder.unwrap_or_default());
            self.recent.add(&if folder.is_empty() {
                name.clone()
            } else {
                format!("{name}  —  {folder}")
            });
            looks.push((name, folder));
        }
        *self.panes.recents.borrow_mut() = looks;
        self.recent.first();
        self.recent_clear.enable(!self.recent_paths.is_empty());
    }

    /// The name of the database on the locked page, and the folder it is in.
    fn show_file(&self, path: &std::path::Path) {
        self.file
            .set(&path.file_stem().unwrap_or_default().to_string_lossy());
        self.folder
            .set(&path.parent().map(|p| p.to_string_lossy()).unwrap_or_default());
    }

    /// The key file button: what it would add, or the file that it takes away again.
    fn show_key_file(&self) {
        let name = self.key_path.as_deref().and_then(|p| p.file_name());
        self.key.set(&match name {
            Some(name) => format!("Remove key file: {}", name.to_string_lossy()),
            None => KEY_FILE.to_owned(),
        });
    }

    /// Back to the first page, to choose another database.
    fn leave(&mut self) {
        self.attempt = None;
        self.wipe_pass();
        self.recovering = false;
        self.set_path(None);
        self.key_path = None;
        self.show_key_file();
        self.choose_hardware(None);
        self.status.set("");
        self.fill_recent();
        self.layout();
        self.open.focus();
    }

    /// Copy what was chosen in a shown password box; it goes like every copy. What is cut leaves
    /// the box only once it is on the clipboard.
    fn copy_typed(&mut self, text: &str, cut_from: Option<Control>) {
        let said = match self.clipboard.copy_generated(self.root, text) {
            Some(()) => {
                if let Some(input) = cut_from {
                    input.message(WM_CLEAR, 0, 0);
                }
                format!(
                    "Copied. Clears in {} seconds or on lock.",
                    session::clipboard().as_secs()
                )
            }
            None => "Cannot copy this text.".to_owned(),
        };
        self.status.set(&said);
        self.last = Instant::now();
    }

    /// Show the typed password as text, or as dots again.
    fn turn_eye(&self, on: bool) {
        let form = self.fields.get(3).map(|(_, input)| *input);
        for (button, input) in [(Some(self.eye), Some(self.pass)), (Some(self.form_eye), form)] {
            let (Some(button), Some(input)) = (button, input) else {
                continue;
            };
            // U+25CF is what Windows itself uses.
            input.message(EM_SETPASSWORDCHAR, if on { 0 } else { 0x25CF }, 0);
            input.redraw();
            theme::set_glyph(button.0, if on { theme::EYE_OFF } else { theme::EYE }, on);
        }
        self.eyes.set(on.then(Instant::now));
    }

    /// Choose `path` as this window's database. A database already open or
    /// locked in another window is brought to the front instead.
    fn choose_path(&mut self, path: PathBuf, recovering: bool) -> bool {
        let holder = HELD.with_borrow(|open| open.holder(&path, key(self.root)));
        if let Some(other) = holder {
            raise(other as HWND);
            self.status.set(instances::ALREADY_OPEN);
            return false;
        }
        self.recovering = recovering;
        self.attempt = None;
        self.wipe_pass();
        self.show_file(&path);
        if !recovering {
            self.remember(&path);
        }
        self.set_path(Some(path.clone()));
        self.key_path = None;
        self.show_key_file();
        self.apply_hardware_memory(&path);
        self.status.set(&edition::with_recovery_note(
            "",
            recovering && edition::packaged(),
        ));
        self.layout();
        if self.hw_check.checked() {
            self.status.set("Plug in your YubiKey. Touch it if it blinks.");
            self.pass.focus();
        } else if self.hello_offer {
            self.hello.focus();
        } else {
            self.pass.focus();
        }
        true
    }

    /// Every write of `self.path` goes through here so the registry follows.
    fn set_path(&mut self, path: Option<PathBuf>) {
        HELD.with_borrow_mut(|open| open.set_path(key(self.root), path.as_deref()));
        if self.path != path {
            self.key_in_file = newdb::KeyFileInUse::Unknown;
        }
        self.path = path;
        record_open_databases();
        self.refresh_hello();
    }

    /// Put a database in the recent list (if the setting allows it).
    fn remember(&mut self, path: &std::path::Path) {
        if settings::update(|s| s.record_recent(path)).is_err() {
            self.status.set("Cannot save the settings file.");
        }
        self.fill_recent();
    }

    fn pick_recent(&mut self) {
        let Some(text) = self.recent_paths.get(self.recent.index()).cloned() else {
            return;
        };
        let path = PathBuf::from(&text);
        if !path.is_file() {
            let _ = settings::update(|s| s.forget_recent(&text));
            self.fill_recent();
            self.layout();
            // The second click of a double click must not press the next line.
            self.turned.set(Some(Instant::now()));
            self.status
                .set("That file is no longer there. It was removed from the recent list.");
            return;
        }
        let recovering = self.is_copy(&path);
        self.choose_path(path, recovering);
    }

    /// A backup, or a file that is not named as a database: only looked at, never changed.
    fn is_copy(&self, path: &std::path::Path) -> bool {
        path.extension().is_none_or(|s| !s.eq_ignore_ascii_case("kdbx"))
            || self.backups.as_ref().is_some_and(|p| path.starts_with(p))
    }

    /// Note where the keyboard is, and give it back when only the bare window or nothing has it.
    fn keep_focus(&mut self) {
        // SAFETY: plain queries and a change of focus on this thread's windows.
        unsafe {
            if GetActiveWindow() != self.root || IsWindowEnabled(self.root) == 0 {
                return;
            }
            let now = GetFocus();
            if !now.is_null() && now != self.root && IsWindowVisible(now) != 0 {
                self.focused = now;
                return;
            }
            let usable = |c: HWND| !c.is_null() && IsWindowVisible(c) != 0 && IsWindowEnabled(c) != 0;
            if usable(self.focused) {
                SetFocus(self.focused);
            } else if self.writing.is_none() && self.pending.is_none() {
                self.focus_page();
            }
            if GetFocus().is_null() {
                // Shortcuts work at least.
                SetFocus(self.root);
            }
        }
    }

    fn clear_recent(&mut self) {
        let _ = settings::update(settings::Settings::clear_recent);
        self.fill_recent();
        self.layout();
        self.status.set("Recent list cleared.");
    }

    fn edit_settings(&mut self) {
        let now = settings::current();
        if let Some((next, start)) = settings::edit(self.root, &now) {
            let result = settings::update(|s| {
                s.idle_minutes = next.idle_minutes;
                s.clipboard_seconds = next.clipboard_seconds;
                s.lock_on_minimize = next.lock_on_minimize;
                s.browser_support = next.browser_support;
                s.set_remember_recent(next.remember_recent);
                s.set_at_start(next.at_start);
                s.windows_hello = next.windows_hello;
                s.backups = next.backups;
                s.search_hidden = next.search_hidden;
                s.keep_running = next.keep_running;
                if next.update_check != now.update_check {
                    s.update_check = next.update_check;
                    s.update_asked = true;
                }
            });
            let result = result.and(crate::autostart::follow(start));
            record_open_databases();
            if now.windows_hello && !next.windows_hello {
                self.forget_hello_everywhere();
            }
            let browser = if now.browser_support == next.browser_support {
                Ok(())
            } else {
                browser_ui::follow_setting(&browser_ui::global(), next.browser_support)
            };
            if let Err(text) = browser {
                // A server that cannot start leaves the setting off.
                let _ = settings::update(|s| s.browser_support = false);
                browser_ui::warn_not_started(self.root, text);
            }
            self.refresh_hello();
            self.fill_recent();
            self.layout();
            if now.search_hidden != next.search_hidden && self.vault.is_some() && self.editing.is_none() {
                self.refresh();
            }
            self.status.set(match result {
                Ok(()) => "Settings saved.",
                Err(message) => message,
            });
        }
    }

    /// Whether a usable Windows Hello file exists for the chosen database (D23).
    fn refresh_hello(&mut self) {
        self.hello_offer = settings::current().windows_hello
            && self.vault.is_none()
            && !self.recovering
            && self
                .path
                .as_deref()
                .zip(hello::Store::standard())
                .is_some_and(|(path, store)| store.offered(path, hello::now()));
    }

    /// Look for YubiKeys and show them. Called when the box is ticked, on Refresh, and before
    /// an unlock: the HID system is never touched while the box is off.
    fn refresh_keys(&mut self) {
        let before = self
            .hw_keys
            .choice()
            .and_then(|i| self.hw_found.get(i))
            .map(|k| k.id.clone());
        self.hw_found = hwkey::list_now();
        self.hw_keys.drop_reset();
        for key in &self.hw_found {
            self.hw_keys.drop_add(&key.name);
        }
        let at = before
            .and_then(|id| self.hw_found.iter().position(|k| k.id == id))
            .unwrap_or(0);
        if !self.hw_found.is_empty() {
            self.hw_keys.pick(at);
        }
        self.hw_note.set(if self.hw_found.is_empty() {
            hwkey::NONE_FOUND
        } else if self.hello_offer {
            hwkey::NO_HELLO
        } else {
            ""
        });
    }

    /// The box was ticked or cleared.
    fn toggle_hardware_key(&mut self) {
        if self.hw_check.checked() {
            self.refresh_keys();
            self.status.set(if self.hello_offer {
                hwkey::NO_HELLO
            } else {
                "Plug in your YubiKey. It is asked once when you unlock."
            });
        } else {
            self.hw_note.set("");
        }
        self.layout();
    }

    /// The key and slot chosen on the unlock screen, opened for use.
    fn open_chosen_key(&mut self) -> Result<hwkey::Key, &'static str> {
        self.refresh_keys();
        let slot = hwkey::slot_of(self.hw_slot.choice().unwrap_or(0));
        let info = hwkey::pick(&self.hw_found, self.hw_keys.choice())?.clone();
        hwkey::Key::open(hwkey::bus().as_ref(), &info.id, slot)
    }

    /// Set the box and slot from what is remembered for `path` (the HID system is touched
    /// only for a database that was unlocked with a key).
    fn apply_hardware_memory(&mut self, path: &std::path::Path) {
        self.choose_hardware(settings::current().hardware_key_slot(path));
    }

    /// Set the box and slot of the unlock screen.
    fn choose_hardware(&mut self, slot: Option<u8>) {
        match slot {
            Some(slot) => {
                self.hw_check.set_checked(true);
                self.hw_slot.pick(hwkey::index_of(slot));
                self.refresh_keys();
            }
            None => {
                self.hw_check.set_checked(false);
                self.hw_slot.pick(0);
                self.hw_note.set("");
            }
        }
    }

    /// Remember (or forget) that the open database uses `key`, per database, only while
    /// recent files are remembered. Only a path and a slot number are kept.
    fn remember_key(&mut self, key: Option<&hwkey::Key>) {
        let Some(path) = self.path.clone() else { return };
        let had = settings::current().hardware_key_slot(&path);
        let now = key.map(|k| k.slot);
        if had != now {
            let _ = settings::update(|s| s.record_hardware_key(&path, now));
        }
    }

    /// A hardware key is part of what this window is saving or has open.
    fn key_in_use(&self) -> bool {
        self.key_device.is_some() || self.pending_key.is_some()
    }

    /// End a wait for the hardware key (the Cancel button, a lock or a close). The save that
    /// waits fails with "Cancelled" and keeps the edits. Safe when nothing waits.
    fn cancel_key_wait(&self) {
        if let Some(key) = &self.key_device {
            key.device.cancel();
        }
        if let Some(key) = &self.pending_key {
            key.device.cancel();
        }
    }

    /// The private snapshot a worker saves from (a hardware-key vault too: its snapshot
    /// carries the key, so a failed save or credential change never touches the visible vault).
    fn write_copy(&mut self, vault: &Arc<Vault>, forced: bool) -> Result<Arc<Vault>, Snap> {
        if forced {
            self.link.snapshot_forced(vault)
        } else {
            self.link.snapshot(vault)
        }
    }

    /// A save is running on a hardware-key vault: wait a moment for it to report before the
    /// window locks, so an edit whose save fails (the key wait was cancelled, the key is
    /// gone) is still in the form and gets staged as a draft instead of being lost.
    /// `cancel_wait` first ends a wait for a touch, so a lock never waits for the key.
    /// Returns whether the worker ended within `LOCK_WAIT`; if not, the caller hides the
    /// window and goes on when the save reports (`begin_locking`, R15).
    fn settle_write(&mut self, cancel_wait: bool) -> bool {
        if self.key_device.is_none() || self.writing.is_none() {
            return true;
        }
        if cancel_wait {
            self.cancel_key_wait();
        }
        let result = self.writing.as_ref().map(|rx| rx.recv_timeout(LOCK_WAIT));
        match result {
            Some(Ok(result)) => {
                self.complete(result);
                true
            }
            Some(Err(mpsc::RecvTimeoutError::Disconnected)) => {
                self.complete(Err(Failure::Unstaged("Save interrupted. Check recovery copies.")));
                true
            }
            _ => false,
        }
    }

    /// The save of a hardware-key vault is still running (it may be in the key derivation,
    /// which nothing ends early): lock the screen now without waiting. Nothing is shown and
    /// the clipboard is cleared; the vault and an open form stay in memory until the save
    /// reports, and `complete` then locks for real, staging a draft if the save failed.
    fn begin_locking(&mut self) {
        self.panes.end_drag();
        self.locking = true;
        self.clipboard.clear(self.root, true);
        self.wipe_pass();
        self.wipe_details();
        self.status.set("Locking… finishing the save that is running.");
        self.layout();
    }

    /// Unlock with Windows Hello: the gesture, then the quick-unlock open, on a worker.
    fn start_hello(&mut self) {
        let (Some(path), Some(store)) = (self.path.clone(), hello::Store::standard()) else {
            return;
        };
        if !self.hello_offer || self.pending.is_some() {
            return;
        }
        self.wipe_pass();
        let owner = self.root as isize;
        let slot = Arc::new(Mutex::new(None));
        let out = slot.clone();
        match Pending::spawn(move |token| {
            hello::quick_unlock(&path, owner, &store, &hello::Passport, &hello::Dpapi, token, &out)
        }) {
            Ok(worker) => {
                self.hello_slot = Some(slot);
                self.pending = Some(worker);
                self.status.set("Unlocking with Windows Hello…");
                self.layout();
                self.cancel.focus();
            }
            Err(e) => self.status.set(e),
        }
    }

    /// After a password unlock: make the Hello file (one gesture, on a worker).
    fn arm_hello(&mut self, vault: &Vault) {
        self.hello_session = None;
        if !settings::current().windows_hello || self.recovering {
            return;
        }
        let (Some(path), Some(store)) = (self.path.clone(), hello::Store::standard()) else {
            return;
        };
        // None for a database with a hardware key or without credentials (D23).
        let Some(material) = hello::material_of(vault) else {
            store.remove(&path);
            return;
        };
        let owner = self.root as isize;
        let (tx, rx) = mpsc::channel();
        let spawned = std::thread::Builder::new().spawn(move || {
            let _ = tx.send(store.arm(
                &path,
                material.as_bytes(),
                owner,
                hello::now(),
                &hello::Passport,
                &hello::Dpapi,
            ));
        });
        if spawned.is_ok() {
            self.hello_job = Some(rx);
        }
    }

    fn poll_hello(&mut self) {
        let Some(rx) = &self.hello_job else { return };
        let result = match rx.try_recv() {
            Ok(result) => result,
            Err(mpsc::TryRecvError::Empty) => return,
            Err(mpsc::TryRecvError::Disconnected) => Err(hello::Fail::Failed),
        };
        self.hello_job = None;
        match result {
            Ok(armed) if self.vault.is_some() => {
                self.hello_session = Some(armed);
                self.status
                    .set("Windows Hello can unlock this database for the next 7 days.");
            }
            Ok(_) => {}
            Err(hello::Fail::Cancelled) => self
                .status
                .set("Windows Hello was not turned on for this database. Your password still works."),
            // Hello is not set up, or the file could not be written: nothing to offer.
            Err(_) => {}
        }
    }

    /// After a save: the file's KDF seed has changed, so write the new material (no gesture).
    /// A new master key retires the Hello file instead (D20).
    fn hello_after_save(&mut self, rekeyed: bool) {
        let Some(path) = self.path.clone() else { return };
        let Some(store) = hello::Store::standard() else {
            return;
        };
        if rekeyed {
            store.remove(&path);
            self.hello_session = None;
            return;
        }
        let (Some(session), Some(vault)) = (&self.hello_session, &self.vault) else {
            return;
        };
        let Some(material) = hello::material_of(vault) else {
            return;
        };
        if store
            .refresh(&path, session, material.as_bytes(), hello::now(), &hello::Dpapi)
            .is_err_and(|fail| fail == hello::Fail::Gone)
        {
            self.hello_session = None;
        }
    }

    fn forget_hello(&mut self) {
        if let (Some(path), Some(store)) = (self.path.as_deref(), hello::Store::standard()) {
            store.remove(path);
        }
        self.refresh_hello();
        self.layout();
        self.status
            .set("Windows Hello was forgotten for this database. Use your password.");
        self.pass.focus();
    }

    /// Quick unlock switched off in Settings: every file and the Hello key go.
    fn forget_hello_everywhere(&mut self) {
        if let Some(store) = hello::Store::standard() {
            store.remove_all();
        }
        use hello::Signer;
        hello::Passport.forget();
        self.hello_session = None;
        self.hello_job = None;
    }

    fn update_recovery_hint(&self) {
        let pending = self
            .backups
            .as_ref()
            .and_then(|dir| std::fs::read_dir(dir).ok())
            .into_iter()
            .flatten()
            .flatten()
            .filter(|e| {
                let name = e.file_name();
                let name = name.to_string_lossy();
                name.starts_with("pending-") && name.ends_with(".bak")
            })
            .count();
        self.pending_copies.set(pending);
        if pending == 0 {
            self.recover.set("Recover…");
        } else {
            self.recover.set(&format!("Recover… ({pending} pending)"));
        }
    }

    fn wipe_pass(&self) {
        self.pass.set("");
        self.pass.message(EM_EMPTYUNDOBUFFER, 0, 0);
        self.turn_eye(false);
    }

    fn lock(&mut self) {
        // A write already in progress still goes through recovery and verification,
        // but even a hardware-key save settled below can no longer approve a website.
        self.passkey_save = None;
        if self.locking && self.writing.is_some() {
            // Already locked on screen; the save that runs will finish the lock.
            return;
        }
        // Browser requests stop first, so no browser edit can land after the final save; then
        // the ones already inside are waited for (a question aborts within ~200 ms), so the
        // dirty check below sees every edit a browser was told succeeded.
        self.link.stop_requests();
        self.link.quiesce(browser_ui::LOCK_QUIET);
        self.retry_sync = None;
        // A save that waits for a touch ends now (the key is never waited for), and a hardware
        // key database's worker reports before anything is wiped, so its edit becomes a draft.
        self.cancel_key_wait();
        let was_writing = self.writing.is_some();
        if !self.settle_write(true) {
            self.begin_locking();
            return;
        }
        if was_writing && self.vault.is_none() {
            // The save that ended locked the window itself (and said why).
            return;
        }
        if self.emergency.is_some() {
            if self.closing {
                self.closing = false;
                if modal::message_box(
                    self.root,
                    w!("Your encrypted draft has not been saved to disk. Discard it and quit?"),
                    w!("Unsaved draft"),
                    MB_YESNO | MB_DEFBUTTON2,
                    IDNO,
                ) == IDYES
                {
                    self.done = true;
                }
            }
            return;
        }
        self.clipboard.clear(self.root, true);
        if self.editing.is_some()
            && self.writing.is_none()
            && let Err(message) = self.submit(true)
        {
            self.unstaged(message);
            return;
        }
        // Changes that came from the browser and are not saved yet go through the normal
        // verified save (or, when the file needs an upgrade nobody agreed to, into Recover).
        if self.writing.is_none()
            && self.vault.as_ref().is_some_and(|v| self.link.is_dirty(Some(v)))
            && let Err(message) = self.flush_browser(true)
        {
            self.unstaged(message);
            return;
        }
        // A request that was still inside when the wait ran out may have changed the vault
        // since: check once more, and stage a draft rather than discard.
        if self.writing.is_none()
            && self.vault.as_ref().is_some_and(|v| self.link.is_dirty(Some(v)))
            && let Err(message) = self.flush_browser(true)
        {
            self.unstaged(message);
            return;
        }
        // The draft of an open form (no key needed) is written before the vault is wiped.
        let had_vault = self.vault.is_some();
        if self.writing.is_some() && !self.settle_write(false) {
            self.begin_locking();
            return;
        }
        if had_vault && self.vault.is_none() {
            // The draft's own result locked the window.
            return;
        }
        // The worker owns an independent snapshot. Wipe the interactive
        // session now, including while encryption or a merge is running.
        self.finish_lock();
        if self.writing.is_some() {
            self.status.set("Locked. Finishing encrypted save…");
        }
    }

    fn unstaged(&mut self, message: &str) {
        self.closing = false;
        self.leaving = false;
        self.finish_lock();
        self.status.set(&format!("Locked. Draft may be lost. {message}"));
    }

    fn finish_lock(&mut self) {
        self.locking = false;
        self.checking = None;
        self.recheck = None;
        self.importing = None;
        self.weak_kdf = None;
        self.clear_editor();
        self.watch = None;
        self.parked = None;
        self.notice = None;
        self.identity = None;
        self.pending = None;
        self.attempt = None;
        self.retry_sync = None;
        self.hello_slot = None;
        self.hello_session = None;
        self.hello_job = None;
        self.link.detach();
        self.cancel_key_wait();
        self.key_device = None;
        self.pending_key = None;
        // A save that still runs may change the key: `complete_result` needs to know.
        if self.writing.is_none() {
            self.hw_after = None;
        }
        if let Some(v) = self.vault.take() {
            v.lock();
        }
        self.clipboard.clear(self.root, true);
        self.wipe_pass();
        let position = if !self.recovering && !self.folders.is_empty() {
            self.path.clone().map(|path| {
                (
                    path,
                    self.selected_group().map(|g| g.id.clone()).unwrap_or_default(),
                    self.rows
                        .get(self.entries.index())
                        .map(|r| r.id.clone())
                        .unwrap_or_default(),
                )
            })
        } else {
            None
        };
        self.find.set("");
        self.find.message(EM_EMPTYUNDOBUFFER, 0, 0);
        self.groups.reset();
        self.entries.reset();
        self.rows.clear();
        self.folders.clear();
        self.lines.clear();
        self.counts = Default::default();
        self.tag_lines.clear();
        self.wipe_details();
        self.panes.wipe();
        for control in [
            self.detail_label,
            self.group_path,
            self.entry_label,
            self.entry_count,
        ] {
            control.set("");
        }
        self.attachments.borrow_mut().clear();
        self.update_recovery_hint();
        self.status.set("");
        if let Some((path, group, entry)) = position {
            let _ = settings::update(|s| s.record_position(&path, &group, &entry));
        }
        self.refresh_hello();
        self.layout();
        self.pass.focus();
        self.fill_recent();
        if std::mem::take(&mut self.making) {
            // Stopped before the new database was ready: there is nothing to unlock.
            self.leave();
        }
        if self.closing && self.writing.is_none() {
            self.done = true;
        }
    }

    fn start(&mut self) {
        let Some(path) = self.path.clone() else { return };
        // The key first: a missing key leaves what was typed in place.
        let hardware = if self.hw_check.checked() {
            match self.open_chosen_key() {
                Ok(key) => Some(key),
                Err(text) => {
                    self.status.set(text);
                    self.layout();
                    return;
                }
            }
        } else {
            None
        };
        let input = self.pass.input();
        self.wipe_pass();
        let Some(mut input) = input else {
            self.status.set("Cannot read password.");
            return;
        };
        // With a hardware key the key can be the whole protection: a blank password is fine.
        let password = if input.is_empty() && (self.key_path.is_some() || hardware.is_some()) {
            None
        } else {
            Some(SecretBytes::new(std::mem::take(&mut *input).into_bytes()))
        };
        self.unlock_with(Attempt {
            path,
            key: self.key_path.clone(),
            password,
            hardware,
        });
    }

    fn unlock_with(&mut self, attempt: Attempt) {
        self.hello_slot = None;
        let (path, key, password) = (
            attempt.path.clone(),
            attempt.key.clone(),
            attempt.password.clone(),
        );
        let started = match &attempt.hardware {
            Some(hardware) => Pending::start_with_key(path, key, password, hardware.device.clone()),
            None => Pending::start(path, key, password),
        };
        match started {
            Ok(worker) => {
                self.pending = Some(worker);
                self.pending_key = attempt.hardware.clone();
                self.attempt = Some(attempt);
                self.status.set(if self.pending_key.is_some() {
                    "Unlocking… Touch your key if it blinks."
                } else {
                    "Unlocking…"
                });
                self.layout();
                self.cancel.focus();
            }
            Err(e) => self.status.set(e),
        }
    }

    /// Ask about the unusual cost that stopped an unlock. The default answer is No.
    fn accept_cost(&mut self) -> bool {
        // Another window may have been told yes about the same cost: then try again.
        let Some(question) = cost::question() else {
            return true;
        };
        let yes = self.confirm(&format!("{}\n\n{question}", cost::ASK), w!("Unusual unlock cost"));
        self.count_input();
        // Closed by a lock that waits behind the question, or answered just before it.
        if !yes || modal::lock_requested() {
            return false;
        }
        // Another window may have asked for its own file meanwhile. The yes is not about that
        // one: this unlock then asks again.
        cost::allow(&question);
        true
    }

    fn tick(&mut self) {
        if let Some(rx) = &self.copying {
            let result = match rx.try_recv() {
                Ok(result) => Some(result),
                Err(mpsc::TryRecvError::Disconnected) => Some(Err(attachments::UNSAVED)),
                Err(mpsc::TryRecvError::Empty) => None,
            };
            if let Some(result) = result {
                self.copying = None;
                self.last = Instant::now();
                self.status.set(match result {
                    Ok(()) => "Saved a copy. It is not encrypted. Delete it when you are done.",
                    Err(message) => message,
                });
            }
        }
        if let Some(rx) = &self.writing {
            match rx.try_recv() {
                Ok(result) => self.complete(result),
                Err(mpsc::TryRecvError::Disconnected) => {
                    self.complete(Err(Failure::Unstaged("Save interrupted. Check recovery copies.")))
                }
                Err(mpsc::TryRecvError::Empty) => {}
            }
            if self.writing.is_none() || self.vault.is_none() || self.locking {
                return;
            }
        }
        self.clipboard
            .clear(self.root, self.vault.is_none() && self.clipboard.needs_database());
        if self
            .eyes
            .get()
            .is_some_and(|since| session::expired(since, Instant::now(), REVEAL))
        {
            self.turn_eye(false);
        }
        if (self.vault.is_some()
            || self.pending.is_some()
            || unsafe { GetWindowTextLengthW(self.pass.0) } > 0)
            && session::idle().is_some_and(|limit| session::expired(self.last, Instant::now(), limit))
        {
            self.lock();
            return;
        }
        if self.writing.is_none()
            && self.editing.is_none()
            && !self.link.is_busy()
            && self.watch.as_ref().is_some_and(Watch::ready)
            && let Some(watch) = self.watch.take()
        {
            self.sync_change(watch.revision, None);
            return;
        }
        if self.writing.is_none()
            && let Some(retry) = self.retry_sync.take()
        {
            if self.editing.is_none() {
                self.sync_change(retry.revision, retry.manual);
                return;
            }
            // An edit form is open: do not keep the browser out meanwhile. Check later.
            self.link.resume();
            self.rewatch(retry.revision);
        }
        self.panes.view.expire();
        if self.panes.view.hidden.take() {
            self.detail_buttons();
        }
        self.show_code();
        self.poll_jobs();
        self.poll_browser();
        self.poll_hello();
        let Some(result) = self.pending.as_ref().and_then(Pending::poll) else {
            return;
        };
        self.pending = None;
        let quick = self.hello_slot.take();
        let used_key = self.pending_key.take();
        let attempt = self.attempt.take();
        let making = std::mem::take(&mut self.making);
        match result {
            // There is no file to unlock.
            Err(e) if making => {
                self.leave();
                self.status.set(e);
            }
            Err(e) => {
                self.status.set(e);
                self.refresh_hello();
                self.layout();
                self.pass.focus();
                if e == cost::ASK {
                    if !self.accept_cost() {
                        self.status.set("The database was not unlocked.");
                    } else if let Some(attempt) = attempt {
                        self.unlock_with(attempt);
                    } else if quick.is_some() {
                        self.start_hello();
                    }
                }
            }
            Ok(opened) => {
                self.weak_kdf = opened
                    .vault
                    .info()
                    .ok()
                    .and_then(|info| dbsettings::unlock_warning(&info));
                self.identity = Some(opened.identity.clone());
                self.link.attach(&opened.vault);
                self.vault = Some(opened.vault.clone());
                if making && let Some(path) = self.path.clone() {
                    self.remember(&path);
                }
                // A database made or opened with a hardware key is remembered as one (its
                // path and slot only), so the box is ticked for it next time.
                if !self.recovering {
                    self.remember_key(used_key.as_ref());
                }
                self.key_device = used_key;
                match quick {
                    Some(slot) => {
                        self.hello_session = slot.lock().unwrap_or_else(|e| e.into_inner()).take();
                    }
                    None => {
                        // Unlocked with its credentials, or just made.
                        let key = attempt.map_or_else(|| self.key_path.clone(), |a| a.key);
                        self.key_in_file = key.into();
                        self.arm_hello(&opened.vault)
                    }
                }
                if !self.recovering
                    && let (Some(path), Some(folder)) = (self.path.clone(), self.backups.clone())
                    && opened.vault.info().is_ok_and(|info| !info.needs_upgrade)
                    && let Ok(snapshot) = self.write_copy(&opened.vault, false)
                {
                    let (tx, rx) = mpsc::channel();
                    if std::thread::Builder::new()
                        .spawn(move || {
                            let _ = tx.send(saving::resume(path, folder, opened.identity, snapshot));
                        })
                        .is_ok()
                    {
                        self.writing = Some(rx);
                        self.layout();
                        self.status.set(if self.key_device.is_some() {
                            "Checking the previous session and conflict copies… Touch your key if it blinks."
                        } else {
                            "Checking the previous session and conflict copies…"
                        });
                    } else {
                        self.complete(Err(Failure::Resume));
                    }
                    return;
                }
                // No snapshot was made (or none was wanted): the gate must not stay paused.
                self.link.resume();
                if !self.reload_groups() {
                    return;
                }
                self.layout();
                self.refresh();
                self.restore_position();
                self.find.focus();
                if let Some(text) = self.weak_kdf.take() {
                    self.status.set(&text);
                }
            }
        }
    }

    fn sync_change(&mut self, revision: saving::Revision, manual: Option<PathBuf>) {
        let vault = self.vault.clone();
        let snapshot = match vault.map(|v| self.write_copy(&v, false)) {
            Some(Ok(snapshot)) => snapshot,
            // A browser request is still inside: never lock for that. The gate stays paused,
            // so nothing new enters; ask again on the next tick, for a while.
            Some(Err(Snap::Busy)) if self.link.patient() => {
                self.retry_sync = Some(RetrySync { revision, manual });
                return;
            }
            Some(Err(Snap::Busy)) => {
                // Patience used up (the gate is open again): keep the session as it is and
                // watch the file again; the next change of the file tries again.
                self.rewatch(revision);
                self.status
                    .set("A browser request kept this database busy. Checking the disk copy later.");
                return;
            }
            _ => {
                self.complete(Err(Failure::InMemory(revision.bytes)));
                return;
            }
        };
        self.retry_sync = None;
        let (tx, rx) = mpsc::channel();
        // Keep ownership of the verified ciphertext until the worker starts.
        let (send, receive) = mpsc::channel::<saving::Revision>();
        let worker = std::thread::Builder::new().spawn(move || {
            if let Ok(revision) = receive.recv() {
                let _ = tx.send(revision.update(snapshot, manual.as_deref()));
            }
        });
        if worker.is_err() {
            self.complete(Err(Failure::InMemory(revision.bytes)));
            return;
        }
        if let Err(e) = send.send(revision) {
            self.complete(Err(Failure::InMemory(e.0.bytes)));
            return;
        }
        self.writing = Some(rx);
        self.layout();
        self.status.set(if self.key_device.is_some() {
            "Checking changes from disk… Touch your key if it blinks."
        } else {
            "Checking changes from disk…"
        });
    }

    /// Watch the file again from a revision that was not applied (the check is tried later).
    fn rewatch(&mut self, revision: saving::Revision) {
        self.watch = self
            .identity
            .clone()
            .and_then(|id| Watch::start(revision, id, Default::default()).ok());
    }

    /// Save what the browser changed, through the normal verified save path (`saving::Flush`:
    /// encrypt, stage a recovery copy, replace only the file this session read, verify the
    /// readback, merge with a changed disk copy). `locking`: the window is about to lock,
    /// so a file that needs an upgrade nobody agreed to is staged in Recover instead.
    fn flush_browser(&mut self, locking: bool) -> saving::Result<()> {
        self.start_browser_flush(locking, None)
    }

    fn start_browser_flush(
        &mut self,
        locking: bool,
        registration: Option<PasskeyWrite>,
    ) -> saving::Result<()> {
        let vault = self.vault.clone().ok_or(saving::FAILED)?;
        let upgrade_needed = vault.info().map_err(|_| saving::FAILED)?.needs_upgrade;
        if upgrade_needed && !locking {
            return Ok(());
        }
        let folder = self
            .backups
            .clone()
            .ok_or("Backup storage is unavailable. Cannot save the browser's changes.")?;
        let mut request = Flush {
            path: self.path.clone().ok_or(saving::FAILED)?,
            expected: self.identity.clone().ok_or(saving::FAILED)?,
            folder,
            upgrade: false,
            draft_only: upgrade_needed,
        };
        let snapshot = if let Some(write) = &registration {
            self.link
                .passkey_snapshot(write)
                .ok_or("Could not save this passkey. Try again on the website.")?
        } else {
            match self.write_copy(&vault, false) {
                Ok(snapshot) => snapshot,
                // Never drop an edit for a busy gate: when locking, stage what the vault holds
                // now in Recover (the gate is shut and the vault is about to be wiped); when
                // not, the live check asks again on the next tick.
                Err(Snap::Busy) if locking => {
                    request.draft_only = true;
                    self.write_copy(&vault, true).map_err(|_| saving::FAILED)?
                }
                Err(Snap::Busy) => return Err(BROWSER_BUSY),
                Err(Snap::Failed) => return Err(saving::FAILED),
            }
        };
        let (tx, rx) = mpsc::channel();
        let busy = saving::Busy::new();
        if std::thread::Builder::new()
            .spawn(move || {
                let _busy = busy;
                let _ = tx.send(request.commit(snapshot));
            })
            .is_err()
        {
            self.link.resume();
            return Err(saving::FAILED);
        }
        self.watch = None;
        self.writing = Some(rx);
        self.browser_flush = true;
        self.passkey_save = registration;
        self.layout();
        self.status.set(if self.key_device.is_some() {
            "Saving changes made from the browser… Touch your key if it blinks."
        } else {
            "Saving changes made from the browser…"
        });
        Ok(())
    }

    fn browser_cancelled(&self) -> bool {
        modal::lock_requested()
            || QUEUE.with_borrow(|q| {
                q.iter().any(|e| {
                    e.window == self.root
                        && matches!(e.action, Action::Close | Action::Command(LOCK | CANCEL))
                })
            })
            || session::idle().is_some_and(|limit| session::expired(self.last, Instant::now(), limit))
    }

    /// Check both before showing Create and again after the connection leaves the gate.
    fn can_create_passkey(&self, source: &Arc<Vault>) -> bool {
        self.ready()
            && !self.closing
            && !self.leaving
            && !self.browser_cancelled()
            && !self.file_read_only
            && self.path.as_deref().is_some_and(|path| !saving::read_only(path))
            && self.identity.is_some()
            && self.backups.is_some()
            && self.watch.is_some()
            && self.retry_sync.is_none()
            && self.emergency.is_none()
            && self.importing.is_none()
            && self.vault.as_ref().is_some_and(|v| Arc::ptr_eq(v, source))
            && source.info().is_ok_and(|info| !info.needs_upgrade)
    }

    /// The live check: when the vault's revision differs from what the last save covered,
    /// save. Waits while anything else is writing, editing, unlocking or locked.
    fn sync_browser(&mut self) {
        if self.writing.is_some()
            || self.editing.is_some()
            || self.pending.is_some()
            || self.emergency.is_some()
        {
            return;
        }
        let Some(vault) = self.vault.clone() else { return };
        if !self.link.needs_flush(&vault) {
            return;
        }
        let upgrade = vault.info().is_ok_and(|i| i.needs_upgrade);
        // Not between two requests of one browser action, and never under an open question.
        if !upgrade && !self.link.settled() {
            return;
        }
        let result = if upgrade {
            Err(
                "The browser changed this database. Saving needs the upgrade to KDBX 4: edit an entry to save.",
            )
        } else {
            self.flush_browser(false)
        };
        match result {
            // A request is still inside: the gate stays paused, ask again next tick (for a
            // while; then the gate opens again and this revision is left to the next try).
            Err(BROWSER_BUSY) if self.link.patient() => {}
            Err(message) => {
                // Do not retry this revision every tick; the next change or a lock tries again.
                self.link.flush_refused(&vault);
                if self.writing.is_none() {
                    self.link.resume();
                }
                self.status.set(message);
            }
            Ok(()) => {}
        }
    }

    /// Show what the browser asked for, then check the vault's revision. Questions are
    /// modal to this window and refused when a lock or close is waiting.
    fn poll_browser(&mut self) {
        if self.vault.is_none() {
            if self.link.take_unlock() && !self.closing {
                raise(self.root);
                bring_to_top(self.root);
            }
            return;
        }
        // SAFETY: plain queries of window state on the UI thread.
        let in_front = unsafe { GetAncestor(GetForegroundWindow(), GA_ROOT) } == self.root;
        if in_front {
            self.link.touch();
        }
        for _ in 0..8 {
            let Some(event) = self.link.next_event() else {
                break;
            };
            if let BrowserEvent::Passkey {
                database, request, ..
            } = &event
                && request.create_for.is_some()
                && !self.can_create_passkey(database)
            {
                self.status
                    .set("To create a passkey, open a writable KDBX 4 database and finish any edits first.");
                continue;
            }
            // Browser activity is not input in this window: the idle time keeps running.
            let key_file = match &self.key_in_file {
                newdb::KeyFileInUse::File(path) => Some(path.as_path()),
                newdb::KeyFileInUse::Unknown | newdb::KeyFileInUse::None => None,
            };
            match browser_ui::handle(self.root, event, key_file, &|| self.browser_cancelled()) {
                Next::Lock => {
                    self.lock();
                    return;
                }
                Next::SavePasskey(write) => {
                    if self.can_create_passkey(&write.database)
                        && let Err(message) = self.start_browser_flush(false, Some(write))
                    {
                        self.status.set(message);
                    }
                }
                Next::Nothing | Next::Save => {}
            }
            if self.vault.is_none() {
                return;
            }
        }
        self.sync_browser();
    }

    /// Called only after unlock and the initial disk reconciliation. No search
    /// text survives. Missing IDs never select a different row by index.
    fn restore_position(&mut self) {
        let settings = settings::current();
        let Some((group, entry)) = self
            .path
            .as_deref()
            .and_then(|p| settings.position(p))
            .filter(|_| !self.recovering)
        else {
            return;
        };
        if !group.is_empty() {
            if !self.go_to(&Place::Group(group.to_owned())) {
                self.entries.message(LB_SETCURSEL, usize::MAX, 0);
                self.detail();
                return;
            }
            self.refresh();
        }
        let index = self.rows.iter().position(|r| r.id == entry).unwrap_or(usize::MAX);
        self.entries.message(LB_SETCURSEL, index, 0);
        self.detail();
    }

    fn reload_groups(&mut self) -> bool {
        if let Some((groups, tags, counts)) = self.vault.as_ref().and_then(|v| {
            // Counted once here, not while drawing.
            let all = session::search(v, String::new(), Default::default()).ok()?;
            let counts = listing::counts(&all, unix_now());
            Some((v.groups().ok()?, v.tags(false).ok()?, counts))
        }) {
            self.folders = groups;
            self.tag_lines = listing::listed_tags(tags.iter().map(|t| t.name.clone()).collect());
            if self.tree_of != self.path {
                self.tree = groups::Tree::default();
                self.tree_of.clone_from(&self.path);
            }
            self.tree.start(&self.folders);
            let tagged: Vec<usize> = self
                .tag_lines
                .iter()
                .map(|name| {
                    let tag = tags.iter().find(|t| t.name == *name);
                    tag.map_or(0, |t| t.entry_count as usize)
                })
                .collect();
            self.file_read_only = self.path.as_deref().is_some_and(saving::read_only);
            self.counts = (counts, tagged);
            self.read_pictures(self.folders.iter().filter_map(|g| g.custom_icon_id.clone()));
            return self.fill_places();
        }
        self.no_places()
    }

    /// The list on the left, from what is known of the database.
    fn fill_places(&mut self) -> bool {
        let quiet = Quiet::new(self.groups);
        self.groups.reset();
        self.lines = (self.tree.shown(&self.folders).into_iter())
            .filter_map(|i| self.folders.get(i).cloned())
            .collect();
        // The text of a line is its name for a screen reader, so it has the count too.
        let counted = |name: &str, count: usize| match count {
            0 => name.to_owned(),
            n => format!("{name}, {n}"),
        };
        let (counts, tagged) = &self.counts;
        let group = |g: &GroupInfo| {
            let closed = if self.tree.is_closed(&g.id) {
                ", closed"
            } else {
                ""
            };
            counted(&g.name, g.entry_count as usize) + closed
        };
        let mut lines = listing::LISTS.iter().zip(counts);
        let mut tags = self.tag_lines.iter().zip(tagged);
        if lines.all(|(line, n)| self.groups.add(&counted(line, *n)))
            && self.lines.iter().all(|g| self.groups.add(&group(g)))
            && tags.all(|(tag, n)| self.groups.add(&counted(&format!("Tag: {tag}"), *n)))
        {
            self.panes
                .set_places(&self.folders, &self.tree, &self.tag_lines, counts, tagged);
            self.groups.first();
            return true;
        }
        drop(quiet);
        self.no_places()
    }

    fn no_places(&mut self) -> bool {
        self.lock();
        self.status.set("Cannot display groups.");
        false
    }

    /// Read the pictures of the file that these entries or groups show.
    fn read_pictures(&self, ids: impl Iterator<Item = String>) {
        if let Some(vault) = &self.vault {
            self.panes.read_pictures(ids, |id| vault.custom_icon(id).ok());
        }
    }

    /// What the chosen line on the left stands for.
    fn place(&self) -> Place {
        Place::at(self.groups.index(), &self.lines, &self.tag_lines)
    }

    /// Choose this place on the left, opening the groups above it. Whether it is there; the
    /// entries are not listed yet.
    fn go_to(&mut self, place: &Place) -> bool {
        if let Place::Group(id) = place
            && self.tree.reveal(&self.folders, id)
            && !self.fill_places()
        {
            return false;
        }
        let line = place.line(&self.lines, &self.tag_lines);
        if let Some(line) = line {
            self.groups.message(LB_SETCURSEL, line, 0);
        }
        line.is_some()
    }

    /// Open or close a group on the left. A chosen group that would be hidden gives way to the
    /// one that closes.
    fn fold(&mut self, id: &str, closed: bool) {
        let place = self.place();
        let top = self.groups.message(LB_GETTOPINDEX, 0, 0);
        if self.vault.is_none() || self.editing.is_some() || !self.tree.set(id, closed) || !self.fill_places()
        {
            return;
        }
        let _quiet = Quiet::new(self.groups);
        let line = place.line(&self.lines, &self.tag_lines);
        let hidden = line.is_none();
        if let Some(line) = line.or_else(|| Place::Group(id.to_owned()).line(&self.lines, &self.tag_lines)) {
            self.groups.message(LB_SETCURSEL, line, 0);
        }
        self.groups.message(LB_SETTOPINDEX, top.max(0) as usize, 0);
        if hidden {
            self.refresh();
        }
    }

    /// Left and Right in the groups, as in any tree: close or open, else out or in.
    fn fold_by_key(&mut self, left: bool) {
        let Some(group) = self.selected_group().cloned() else {
            return;
        };
        let Some(at) = self.folders.iter().position(|g| g.id == group.id) else {
            return;
        };
        let below = groups::has_below(&self.folders, at);
        let closed = self.tree.is_closed(&group.id);
        if below && closed != left {
            return self.fold(&group.id, left);
        }
        let next = if left {
            group.parent_id
        } else {
            self.folders.get(at + 1).filter(|_| below).map(|g| g.id.clone())
        };
        if let Some(id) = next
            && self.go_to(&Place::Group(id))
        {
            self.refresh();
        }
    }

    /// What the mouse did in the list of groups.
    fn grant(&mut self, wish: Wish) {
        match wish {
            Wish::Turn(id) => {
                let closed = self.tree.is_closed(&id);
                self.fold(&id, !closed);
            }
            Wish::Open(id) => self.fold(&id, false),
            Wish::Drop { what, onto } => {
                if let Err(message) = self.take_drop(what, onto) {
                    self.status.set(message);
                }
            }
        }
        self.count_input();
    }

    /// Something was dropped on a group: move it there, as Move to does.
    fn take_drop(&mut self, what: Carried, to: String) -> saving::Result<()> {
        if !self.ready() {
            return Ok(());
        }
        let info = (self.vault.as_ref().ok_or(saving::FAILED)?)
            .info()
            .map_err(|_| saving::FAILED)?;
        // The database may have changed since the mouse picked it up.
        let (change, done) = match what {
            Carried::Entries { ids, .. } => return self.drop_entries(&ids, to),
            Carried::Group(id) => {
                if !groups::takes(&self.folders, groups::Dragged::Group(&id), &to) {
                    return Ok(());
                }
                (Change::MoveGroup { id, to }, "Group moved.")
            }
        };
        self.upgrade_consent(&info)?;
        self.save_structure(change, done, info.needs_upgrade)
    }

    fn refresh(&mut self) {
        let Some(v) = &self.vault else { return };
        let place = self.place();
        let query = self.find.input().map(|q| Zeroizing::new(q.trim().to_owned()));
        let searching = query.as_ref().is_some_and(|q| !q.is_empty());
        // Drawing once at the end keeps a long list from being painted line by line.
        let _quiet = Quiet::new(self.entries);
        self.entries.reset();
        self.rows.clear();
        self.panes.set_entries(&[], 0);
        let Some(query) = query else {
            self.detail();
            self.status.set("Cannot read the search text.");
            return;
        };
        let mut options = place.options(unix_now(), searching, &self.folders);
        options.include_protected = searching && settings::current().search_hidden;
        match session::search(v, query.to_string(), options) {
            Ok(mut rows) => {
                if place == Place::Favorites && !searching {
                    rows.retain(|r| !r.in_recycle_bin && fields::is_favorite(&r.tags));
                }
                let settings = settings::current();
                listing::sort(
                    &mut rows,
                    settings.sort,
                    settings.sort_reversed,
                    localtime::sort_key,
                );
                self.entries.message(LB_INITSTORAGE, rows.len(), 64);
                for row in rows {
                    if !self.entries.add(&listing::entry_text(&row)) {
                        self.entries.reset();
                        self.rows.clear();
                        self.status.set("Cannot display entries.");
                        self.detail();
                        return;
                    }
                    self.rows.push(row);
                }
                self.panes.set_entries(&self.rows, unix_now());
                self.read_pictures(self.rows.iter().filter_map(|r| r.custom_icon_id.clone()));
                self.entries.first();
                self.entry_label.set(&match (searching, &place) {
                    (true, _) if place.in_bin(&self.folders) => "Found in the recycle bin".to_owned(),
                    (true, _) => "Search results".to_owned(),
                    (_, Place::Group(id)) => self
                        .folders
                        .iter()
                        .find(|g| g.id == *id)
                        .map(|g| g.name.clone())
                        .unwrap_or_default(),
                    (_, Place::Tag(tag)) => tag.clone(),
                    _ => listing::LISTS
                        .get(self.groups.index())
                        .copied()
                        .unwrap_or_default()
                        .to_owned(),
                });
                self.entry_count.set(&self.rows.len().to_string());
                self.panes.empty.set(if searching {
                    (theme::SEARCH, "Nothing found", "Try fewer or other words.")
                } else if place == Place::All {
                    (
                        theme::KEY,
                        "No entries yet",
                        "Choose New entry to add the first one.",
                    )
                } else {
                    (theme::LIBRARY, "No entries here", "")
                });
                self.status.set(&format!(
                    "{} {}{}     •     {}",
                    self.rows.len(),
                    if self.rows.len() == 1 { "entry" } else { "entries" },
                    match (searching, place.in_bin(&self.folders)) {
                        (false, _) => "",
                        (true, false) => " found in the whole database",
                        (true, true) => " found in the recycle bin",
                    },
                    match settings::current().idle_minutes {
                        Some(1) => "Locks after 1 minute of inactivity".to_owned(),
                        Some(n) => format!("Locks after {n} minutes of inactivity"),
                        None => "Does not lock when idle (see Settings)".to_owned(),
                    }
                ));
            }
            Err(e) => self.status.set(e),
        }
        self.detail();
    }

    fn detail(&self) {
        let row = self.rows.get(self.entries.index());
        let head = match row {
            None => self.head_without_one(),
            Some(row) if row.in_recycle_bin => Head::Binned,
            Some(_) => Head::Entry,
        };
        if self.head.replace(head) != head {
            // The room for the head comes or goes; this comes back here at its end.
            self.layout();
            return;
        }
        self.entry_menu();
        let group = self.selected_group();
        let ready = self.ready();
        self.panes.movable.set(ready && !self.file_read_only);
        let on = |id: usize, on: bool| self.menus.enable(id, on && ready);
        on(EDIT, head == Head::Entry);
        for id in [MOVE_ENTRY, DELETE_ENTRY] {
            on(id, row.is_some() && !self.recovering);
        }
        on(HISTORY, row.is_some());
        self.new_group.enable(ready && groups::can_add_group_in(group));
        on(NEW_GROUP, groups::can_add_group_in(group));
        on(RENAME_GROUP, group.is_some_and(|g| groups::can_rename(Some(g))));
        on(DELETE_GROUP, group.is_some_and(|g| g.parent_id.is_some()));
        on(
            CODE_SETUP,
            match row {
                Some(row) => !row.in_recycle_bin,
                None => groups::can_add_group_in(group),
            },
        );
        self.menus.name(
            MOVE_ENTRY,
            if head == Head::Binned {
                "&Restore…"
            } else {
                "&Move to…"
            },
        );
        let entry = row
            .zip(self.vault.as_ref())
            .and_then(|(r, v)| v.entry(r.id.clone()).ok());
        self.panes.set_head(row);
        self.detail_label.set(row.map_or("", |r| {
            r.title.as_deref().filter(|t| !t.is_empty()).unwrap_or("Untitled")
        }));
        self.group_path.set(
            &entry
                .as_ref()
                .map(|e| e.group_path.join("  ›  "))
                .unwrap_or_default(),
        );
        self.tile.redraw();
        *self.panes.view.code.borrow_mut() = self.code_now();
        self.show_details(entry.as_ref());
        let files = entry.map(|e| e.attachments).unwrap_or_default();
        on(ADD_ATTACH, head == Head::Entry && !self.recovering);
        on(SAVE_ATTACH, !files.is_empty());
        on(
            REMOVE_ATTACH,
            head == Head::Entry && !files.is_empty() && !self.recovering,
        );
        *self.attachments.borrow_mut() = files;
        self.show_several();
    }

    /// Fill the details list. The chosen line and the scroll position stay while the same entry
    /// is shown again; another entry starts on its password, hidden.
    fn show_details(&self, entry: Option<&EntryDetail>) {
        let id = entry.map(|e| e.id.clone()).unwrap_or_default();
        if self
            .panes
            .view
            .shown
            .borrow()
            .as_ref()
            .is_some_and(|s| s.entry != id)
        {
            *self.panes.view.shown.borrow_mut() = None;
        }
        let same = *self.detail_entry.borrow() == id;
        let kept = self.detail_row().filter(|_| same).map(|row| {
            // Files share a label, and a merge can change their order.
            let file = match row.kind {
                details::Kind::File(at) => self.shown_files.borrow().get(at).cloned(),
                _ => None,
            };
            (row.label, row.field, file)
        });
        let files: Vec<String> = entry
            .map(|e| e.attachments.iter().map(|a| a.name.clone()).collect())
            .unwrap_or_default();
        let top = if same {
            self.details.message(LB_GETTOPINDEX, 0, 0)
        } else {
            0
        };
        let rows = entry
            .map(|e| details::rows(e, unix_now(), localtime::text))
            .unwrap_or_default();
        let at = kept
            .and_then(|(label, field, file)| {
                rows.iter().position(|r| {
                    let named = match r.kind {
                        details::Kind::File(at) => files.get(at),
                        _ => None,
                    };
                    r.label == label && r.field == field && named == file.as_ref()
                })
            })
            .or_else(|| rows.iter().position(|r| r.field.as_deref() == Some("Password")))
            .unwrap_or(0);
        *self.shown_files.borrow_mut() = files;
        *self.detail_entry.borrow_mut() = id;
        *self.panes.view.rows.borrow_mut() = rows;
        self.draw_details(at, top);
    }

    /// Write the rows into the list and choose row `at`.
    fn draw_details(&self, at: usize, top: isize) {
        self.panes.view.draw(at, top);
        self.detail_buttons();
    }

    /// The row of the chosen line.
    fn detail_row(&self) -> Option<details::Row> {
        let row = self.panes.view.chosen()?;
        self.panes.view.rows.borrow().get(row).cloned()
    }

    /// The protected field that Show is about: the chosen line, or else the password.
    fn show_target(&self) -> Option<(usize, String)> {
        let chosen = self.detail_row().filter(|r| r.kind == details::Kind::Secret);
        let rows = self.panes.view.rows.borrow();
        let name = chosen
            .and_then(|r| r.field)
            .unwrap_or_else(|| "Password".to_owned());
        let at = rows
            .iter()
            .position(|r| r.kind == details::Kind::Secret && r.field.as_ref() == Some(&name))?;
        Some((at, name))
    }

    fn website(&self) -> Option<Zeroizing<String>> {
        let row = self.rows.get(self.entries.index()).filter(|r| r.url.is_some())?;
        let bytes = Zeroizing::new(self.vault.as_ref()?.resolve(row.id.clone(), "URL".into()).ok()?);
        Some(Zeroizing::new(std::str::from_utf8(&bytes).ok()?.to_owned()))
    }

    /// The buttons under the details and the matching menu items.
    fn detail_buttons(&self) {
        let ready = self.vault.is_some()
            && !self.locking
            && self.writing.is_none()
            && self.pending.is_none()
            && self.editing.is_none();
        let target = self.show_target().filter(|_| ready);
        let shown = self
            .panes
            .view
            .shown
            .borrow()
            .as_ref()
            .zip(target.as_ref())
            .is_some_and(|(s, (_, name))| s.field == *name);
        let password = target.as_ref().is_none_or(|(_, name)| name == "Password");
        self.menus.name(
            SHOW,
            match (shown, password) {
                (false, true) => "&Show password\tCtrl+Shift+R",
                (true, true) => "&Hide password\tCtrl+Shift+R",
                (false, false) => "&Show value\tCtrl+Shift+R",
                (true, false) => "&Hide value\tCtrl+Shift+R",
            },
        );
        let site = self.website().filter(|_| ready);
        let web = site.as_ref().is_some_and(|s| details::web_address(s).is_some());
        let row = self.rows.get(self.entries.index()).filter(|_| ready);
        let undo = (self.ready() && !self.file_read_only)
            .then(|| self.vault.as_ref()?.undo_state().ok())
            .flatten();
        let (can_undo, can_redo) = undo.map_or((false, false), |u| (u.can_undo, u.can_redo));
        for (id, on) in [
            (SHOW, target.is_some()),
            (COPY_VALUE, ready && self.detail_row().is_some()),
            (OPEN_SITE, web),
            (COPY_SITE, site.is_some_and(|s| !s.is_empty())),
            (
                USER,
                row.is_some_and(|r| r.user_name.as_ref().is_some_and(|n| !n.is_empty())),
            ),
            (PASSWORD, row.is_some_and(|r| r.has_password)),
            (CODE, row.is_some_and(|r| r.has_otp)),
            (READ_QR, self.ready() && !self.several()),
            (UNDO, can_undo),
            (REDO, can_redo),
        ] {
            self.menus.enable(id, on);
        }
        self.undo.enable(can_undo);
        self.redo.enable(can_redo);
        let settings = settings::current();
        for (id, on) in (SORT..).zip(Sort::ALL.map(|s| s == settings.sort)).chain([
            (SORT_REVERSED, settings.sort_reversed),
            (VIEW_LIST, !settings.table),
            (VIEW_TABLE, settings.table),
        ]) {
            self.menus.check(id, on);
        }
        self.panes.view.redraw();
    }

    /// Show a protected value, or hide it again. References are followed, as Copy does.
    fn toggle_shown(&mut self) {
        let Some((at, field)) = self.show_target() else {
            return;
        };
        let entry = self.detail_entry.borrow().clone();
        let hide = self
            .panes
            .view
            .shown
            .borrow()
            .as_ref()
            .is_some_and(|s| s.entry == entry && s.field == field);
        let value = self
            .vault
            .as_ref()
            .filter(|_| !hide)
            .and_then(|v| v.resolve(entry.clone(), field.clone()).ok())
            .map(Zeroizing::new)
            .and_then(|bytes| Some(Zeroizing::new(std::str::from_utf8(&bytes).ok()?.to_owned())));
        if value.is_none() && !hide {
            self.status.set("Cannot show this value.");
        }
        *self.panes.view.shown.borrow_mut() = value.map(|value| Shown {
            entry,
            field,
            value,
            since: Instant::now(),
        });
        let top = self.details.message(LB_GETTOPINDEX, 0, 0);
        self.draw_details(at, top);
    }

    /// Hide a value that was shown, here or while a dialog was open.
    fn conceal(&self) {
        self.panes.view.conceal();
        if self.panes.view.hidden.take() {
            self.detail_buttons();
        }
    }

    /// Empty the details list and forget what it showed.
    fn wipe_details(&self) {
        self.panes.view.wipe();
        self.detail_entry.borrow_mut().clear();
    }

    /// Edit > Open website.
    fn open_website(&mut self) {
        let site = self.website();
        let opened = site
            .as_deref()
            .and_then(|s| details::web_address(s))
            .is_some_and(|address| open_in_browser(self.root, &address));
        self.status.set(if opened {
            "Opened in your browser."
        } else {
            "Cannot open this website. Only web addresses (http or https) open."
        });
    }

    /// Edit > Undo and Redo: a verified save of its own.
    fn undo_command(&mut self, id: usize) -> saving::Result<()> {
        if self.file_read_only {
            return Err(
                "This database file is read-only. Clear Read-only in the file's Properties to edit it.",
            );
        }
        let vault = self.vault.as_ref().ok_or(saving::FAILED)?;
        let state = vault.undo_state().map_err(|_| saving::FAILED)?;
        let info = vault.info().map_err(|_| saving::FAILED)?;
        let (possible, change, done) = if id == UNDO {
            (state.can_undo, Change::Undo, UNDONE)
        } else {
            (state.can_redo, Change::Redo, REDONE)
        };
        if !possible {
            return Err(if id == UNDO {
                "There is nothing to undo."
            } else {
                "There is nothing to redo."
            });
        }
        self.upgrade_consent(&info)?;
        self.save_structure(change, done, info.needs_upgrade)
    }

    /// View > Sort by, and Reverse order. The chosen entry stays chosen.
    fn sort_command(&mut self, id: usize) {
        let several = self.keep_several();
        let chosen = self.rows.get(self.entries.index()).map(|r| r.id.clone());
        let _ = settings::update(|s| match id {
            VIEW_LIST | VIEW_TABLE => s.table = id == VIEW_TABLE,
            // A column head chooses its column, and turns the order when it is chosen.
            COLUMN..=COLUMN_LAST => {
                if let Some(sort) = Sort::ALL.get(id - COLUMN) {
                    s.sort_reversed = s.sort == *sort && !s.sort_reversed;
                    s.sort = *sort;
                }
            }
            _ => match Sort::ALL.get(id - SORT) {
                Some(sort) => {
                    s.sort_reversed &= s.sort == *sort;
                    s.sort = *sort;
                }
                None => s.sort_reversed = !s.sort_reversed,
            },
        });
        // The column heads and the height of a line follow before the list is filled.
        self.layout();
        self.refresh();
        // Chosen, but there is no room for columns: say why nothing changed.
        if id == VIEW_TABLE && !self.panes.table.get() {
            self.status.set(TABLE_WAITS);
        }
        if let Some(several) = several {
            self.choose_again(&several);
        } else if let Some(i) = self.rows.iter().position(|r| Some(&r.id) == chosen.as_ref()) {
            self.entries.message(LB_SETCURSEL, i, 0);
            self.detail();
        }
    }

    /// The code of the selected entry and how long it lasts.
    fn code_now(&self) -> Option<Code> {
        let row = self
            .rows
            .get(self.entries.index())
            .filter(|row| row.has_otp && self.page() == Page::Browse)?;
        let now = SystemTime::now().duration_since(UNIX_EPOCH).ok()?.as_secs() as i64;
        let code = self.vault.as_ref()?.totp(row.id.clone(), now).ok().flatten();
        let nothing = |why: &str| Code {
            text: Zeroizing::new(why.to_owned()),
            left: 0,
            period: 0,
        };
        Some(match code {
            None => nothing("Cannot be read"),
            Some(code) if code.period == 0 => nothing("Counter-based, not supported here"),
            Some(code) => {
                let digits = Zeroizing::new(code.code);
                let half = digits.len().div_ceil(2);
                let (a, b) = digits.split_at_checked(half).unwrap_or((&digits, ""));
                Code {
                    text: Zeroizing::new(format!("{a} {b}")),
                    left: code.remaining,
                    period: code.period,
                }
            }
        })
    }

    /// Runs on every tick, whatever entry is selected; only what changed is drawn.
    fn show_code(&self) {
        self.panes.view.set_code(self.code_now());
    }

    /// What the selected entry has, and what to do with it: straight to setting up a code when
    /// it has neither a code nor a passkey.
    fn code_command(&mut self) -> saving::Result<()> {
        let row = self
            .rows
            .get(self.entries.index())
            .filter(|r| !r.in_recycle_bin && (r.has_otp || r.has_passkey))
            .cloned();
        let Some(row) = row else {
            return self.set_up_code();
        };
        enum CodeAction {
            Browser,
            Setup,
            RemoveCode,
            RemovePasskey,
        }
        let mut actions = Vec::new();
        if row.has_passkey && !edition::packaged() {
            actions.push((
                CodeAction::Browser,
                "Set up browser sign-in with a saved passkey…",
            ));
        }
        actions.push((
            CodeAction::Setup,
            if row.has_otp {
                "Read a QR image, replace the code or set up a new entry"
            } else {
                "Read a QR image or set up a one-time code"
            },
        ));
        if row.has_otp {
            actions.push((CodeAction::RemoveCode, "Remove the one-time code"));
        }
        if row.has_passkey {
            actions.push((CodeAction::RemovePasskey, "Remove the passkey"));
        }
        let items = actions.iter().map(|(_, label)| (*label).to_owned()).collect();
        let Some((action, _)) = dialog::choose(self.root, CODE_CHOICE, "What do you want to do?", items)
            .and_then(|at| actions.get(at))
        else {
            return Ok(());
        };
        let (what, question, title, done) = match action {
            CodeAction::Browser => {
                self.run_command(BROWSER);
                return Ok(());
            }
            CodeAction::Setup => return self.set_up_code(),
            CodeAction::RemoveCode => (
                EntryEdit::RemoveOneTimeCode,
                "Remove the one-time code from this entry? If the website still asks for codes, turn them off there first. The code stays in the entry's history.",
                w!("Remove one-time code"),
                "One-time code removed.",
            ),
            CodeAction::RemovePasskey => (
                EntryEdit::RemovePasskey,
                "Remove the passkey from this entry? Make sure that you can sign in another way, and remove it in your account on the website too. The passkey stays in the entry's history.",
                w!("Remove passkey"),
                "Passkey removed.",
            ),
        };
        if !self.confirm(question, title) {
            return Ok(());
        }
        let info = self
            .vault
            .as_ref()
            .ok_or(saving::FAILED)?
            .info()
            .map_err(|_| saving::FAILED)?;
        self.upgrade_consent(&info)?;
        self.save_structure(Change::Remove { id: row.id, what }, done, info.needs_upgrade)
    }

    /// Set up a one-time code from an image, link or key: ask, check, choose where it goes,
    /// then save like any other change.
    fn set_up_code(&mut self) -> saving::Result<()> {
        let vault = self.vault.clone().ok_or(saving::FAILED)?;
        let info = vault.info().map_err(|_| saving::FAILED)?;
        let row = self
            .rows
            .get(self.entries.index())
            .filter(|r| !r.in_recycle_bin)
            .cloned();
        let setup = match qrbox::prompt(self.root)? {
            Some(qrbox::Choice::Setup(setup)) => setup,
            Some(qrbox::Choice::BrowserIntegration) => {
                self.run_command(BROWSER);
                return Ok(());
            }
            None => return Ok(()),
        };
        let group = self.selected_group();
        let group = groups::can_add_group_in(group)
            .then(|| group.map_or(info.root_group_id.clone(), |g| g.id.clone()));
        // A bare key names nothing, so it can only go to an entry that exists.
        let new = group.filter(|_| setup.name.is_some());
        let entry = match (row, new.is_some()) {
            (None, true) => None,
            (None, false) => return Err("Select the entry this code belongs to first."),
            (Some(row), false) => Some(row),
            (Some(row), true) => {
                let name = setup.name.as_deref().unwrap_or_default();
                let Some(at) = dialog::choose(
                    self.root,
                    "Store the one-time code",
                    "Where should the code go?",
                    vec![
                        format!(
                            "The selected entry: {}",
                            row.title
                                .as_deref()
                                .filter(|t| !t.is_empty())
                                .unwrap_or("Untitled")
                        ),
                        format!("A new entry: {name}"),
                    ],
                ) else {
                    return Ok(());
                };
                (at == 0).then_some(row)
            }
        };
        if let Some(row) = &entry
            && row.has_otp
            && !self.confirm(
                "This entry already has a one-time code. Replace it? The old one stays in the entry's history.",
                w!("Replace one-time code"),
            )
        {
            return Ok(());
        }
        self.upgrade_consent(&info)?;
        let (entry, group, done) = match entry {
            Some(row) => (Some(row.id), None, "One-time code stored."),
            None => (None, new, "Entry added with its one-time code."),
        };
        self.save_structure(
            Change::OneTimeCode {
                group,
                entry,
                uri: setup.uri,
            },
            done,
            info.needs_upgrade,
        )
    }

    /// Duplicate and favorite: off when the entry cannot be changed, and the second one says what
    /// it would do.
    fn entry_menu(&self) {
        let row = self
            .rows
            .get(self.entries.index())
            .filter(|r| !r.in_recycle_bin && !self.file_read_only && self.ready());
        let favorite = row.is_some_and(|r| fields::is_favorite(&r.tags));
        self.menus.name(
            FAVORITE,
            if favorite {
                "Remove from &favorites"
            } else {
                "Add to &favorites"
            },
        );
        self.star.set(if favorite {
            "Remove from favorites"
        } else {
            "Add to favorites"
        });
        theme::set_glyph(
            self.star.0,
            if favorite { theme::STAR_FULL } else { theme::STAR },
            favorite,
        );
        self.star.enable(row.is_some());
        self.menus.enable(FAVORITE, row.is_some());
        self.menus.enable(DUPLICATE, row.is_some());
        self.detail_buttons();
        self.show_several();
    }

    /// File > Duplicate entry, and Add to or Remove from favorites. Each is one verified save.
    fn entry_command(&mut self, command: usize) -> saving::Result<()> {
        if self.path.as_deref().is_some_and(saving::read_only) {
            return Err(
                "This database file is read-only. Clear Read-only in the file's Properties to edit it.",
            );
        }
        let row = self
            .rows
            .get(self.entries.index())
            .filter(|r| !r.in_recycle_bin)
            .ok_or("Select an entry outside the recycle bin.")?;
        let (id, on) = (row.id.clone(), !fields::is_favorite(&row.tags));
        let (change, done) = match (command, on) {
            (DUPLICATE, _) => (Change::DuplicateEntry { id }, DUPLICATED),
            (_, true) => (Change::Favorite { id, on }, "Added to favorites."),
            (_, false) => (Change::Favorite { id, on }, "Removed from favorites."),
        };
        let info = self
            .vault
            .as_ref()
            .ok_or(saving::FAILED)?
            .info()
            .map_err(|_| saving::FAILED)?;
        self.upgrade_consent(&info)?;
        self.save_structure(change, done, info.needs_upgrade)
    }

    /// The group chosen on the left, or `None` for the other lists and the tags.
    fn selected_group(&self) -> Option<&GroupInfo> {
        self.groups
            .index()
            .checked_sub(FIRST_GROUP)
            .and_then(|i| self.lines.get(i))
    }

    /// Ask for consent to write KDBX 4.1 when the open file is older.
    fn upgrade_consent(&self, info: &kpz_ffi::VaultInfo) -> saving::Result<()> {
        if !info.needs_upgrade {
            return Ok(());
        }
        let prompt = if info.missing_header_hash {
            w!(
                "This 3.1 file has no header hash. Its header could not be authenticated. Save as KDBX 4.1 and retain the original in Backups?"
            )
        } else {
            w!(
                "Saving upgrades this database to KDBX 4.1. The previous version will remain in Backups. Continue?"
            )
        };
        if modal::message_box(
            self.root,
            prompt,
            w!("Upgrade on save"),
            MB_YESNO | MB_DEFBUTTON2,
            IDNO,
        ) != IDYES
        {
            return Err("Upgrade cancelled.");
        }
        Ok(())
    }

    fn confirm(&self, text: &str, title: windows_sys::core::PCWSTR) -> bool {
        let text = wide(text);
        let answer = modal::message_box(
            self.root,
            text.as_ptr(),
            title,
            MB_YESNO | MB_DEFBUTTON2 | MB_ICONWARNING,
            IDNO,
        );
        answer == IDYES
    }

    /// Group, delete and move commands. Each starts the same verified save that
    /// an entry edit uses, so merging, backups and recovery behave the same.
    fn structure_command(&mut self, id: usize) -> saving::Result<()> {
        let vault = self.vault.clone().ok_or(saving::FAILED)?;
        let info = vault.info().map_err(|_| saving::FAILED)?;
        self.upgrade_consent(&info)?;
        let group = self.selected_group().cloned();
        let row = self.rows.get(self.entries.index()).cloned();
        let (change, done) = match id {
            NEW_GROUP => {
                if !groups::can_add_group_in(group.as_ref()) {
                    return Err("Choose a group outside the recycle bin.");
                }
                let Some(name) = dialog::text(self.root, "New group", "Name of the new group", "") else {
                    return Ok(());
                };
                let parent = group.map_or(info.root_group_id.clone(), |g| g.id);
                let name = groups::clean_name(&name)?;
                // The new group shows.
                self.fold(&parent, false);
                (Change::AddGroup { parent, name }, "Group added.")
            }
            RENAME_GROUP => {
                let group = group
                    .filter(|g| groups::can_rename(Some(g)))
                    .ok_or("Select a group to rename.")?;
                let Some(name) =
                    dialog::text(self.root, "Rename group", "New name of the group", &group.name)
                else {
                    return Ok(());
                };
                (
                    Change::RenameGroup {
                        id: group.id,
                        name: groups::clean_name(&name)?,
                    },
                    "Group renamed.",
                )
            }
            DELETE_GROUP => {
                let group = group.ok_or("Select a group to delete.")?;
                let removal = groups::group_removal(&self.folders, &group.id, info.recycle_bin_enabled)?;
                if let Some(text) = groups::confirm_text("group and everything in it", removal)
                    && !self.confirm(&text, w!("Delete group permanently"))
                {
                    return Ok(());
                }
                (
                    Change::DeleteGroup { id: group.id },
                    if removal == groups::Removal::Recycle {
                        "Group moved to the recycle bin."
                    } else {
                        "Group deleted."
                    },
                )
            }
            DELETE_ENTRY => {
                let row = row.ok_or("Select an entry to delete.")?;
                let removal = groups::entry_removal(row.in_recycle_bin, info.recycle_bin_enabled);
                if let Some(text) = groups::confirm_text("entry", removal)
                    && !self.confirm(&text, w!("Delete entry permanently"))
                {
                    return Ok(());
                }
                (
                    Change::DeleteEntry { id: row.id },
                    if removal == groups::Removal::Recycle {
                        "Entry moved to the recycle bin."
                    } else {
                        "Entry deleted."
                    },
                )
            }
            MOVE_ENTRY => {
                let row = row.ok_or("Select an entry to move.")?;
                let targets = groups::move_targets(&self.folders, &row.group_id);
                if targets.is_empty() {
                    return Err("There is no other group to move it to.");
                }
                let labels = targets.iter().map(|(_, label)| label.clone()).collect();
                let (title, label, done) = if row.in_recycle_bin {
                    (
                        "Restore entry",
                        "Restore the selected entry to",
                        "Entry restored.",
                    )
                } else {
                    ("Move entry", "Move the selected entry to", "Entry moved.")
                };
                let Some(choice) = dialog::choose(self.root, title, label, labels) else {
                    return Ok(());
                };
                let (to, _) = targets.into_iter().nth(choice).ok_or(saving::FAILED)?;
                (Change::MoveEntry { id: row.id, to }, done)
            }
            _ => return Ok(()),
        };
        self.save_structure(change, done, info.needs_upgrade)
    }

    /// File > New database: ask, lock any open database first, then make the
    /// file on a worker and open it like an unlock does.
    fn new_database(&mut self) {
        if self.editing.is_some() {
            self.status.set("Save or cancel the edit first.");
            return;
        }
        if self.pending.is_some() || self.writing.is_some() {
            return;
        }
        let Some(request) = newdb::ask_new(self.root) else {
            return;
        };
        self.create_database(request);
    }

    /// Lock any open database, then make the new file on a worker. The form ran
    /// a nested message loop, so the window state is checked again first.
    fn create_database(&mut self, request: newdb::Request) {
        if self.pending.is_some() || self.writing.is_some() || self.editing.is_some() {
            self.status.set("The window is busy. Try again in a moment.");
            return;
        }
        if self.vault.is_some() {
            self.lock();
        }
        if self.vault.is_some() || self.emergency.is_some() || self.writing.is_some() {
            return;
        }
        let (path, key) = (request.path.clone(), request.key.key.path());
        let hardware = request.hardware.clone();
        match Pending::spawn_keyed(hardware.as_ref().map(|k| k.device.clone()), move |token| {
            newdb::create(request, token)
        }) {
            Ok(worker) => {
                self.pending = Some(worker);
                self.hw_check.set_checked(hardware.is_some());
                if let Some(k) = &hardware {
                    self.hw_slot.pick(hwkey::index_of(k.slot));
                }
                self.pending_key = hardware;
                self.recovering = false;
                self.wipe_pass();
                self.making = true;
                self.show_file(&path);
                self.set_path(Some(path));
                self.key_path = key;
                self.show_key_file();
                self.status.set(if self.pending_key.is_some() {
                    "Creating the database… Touch your key if it blinks."
                } else {
                    "Creating the database…"
                });
                self.layout();
                self.cancel.focus();
            }
            Err(message) => self.status.set(message),
        }
    }

    /// The Database button: master key, settings, recycle bin and group moves.
    /// Each ends in the same verified, merging write as an entry edit.
    fn database_command(&mut self) -> saving::Result<()> {
        let vault = self.vault.clone().ok_or(saving::FAILED)?;
        let info = vault.info().map_err(|_| saving::FAILED)?;
        let actions = dbsettings::ACTIONS.iter().map(|a| (*a).to_owned()).collect();
        let Some(choice) = dialog::choose(self.root, "Database", "Choose an action", actions) else {
            return Ok(());
        };
        // The dialogs run a nested message loop: re-check before going on.
        if self.vault.is_none() || self.writing.is_some() || self.editing.is_some() {
            return Ok(());
        }
        let (change, done, rekey) = match choice {
            0 => {
                let keyed = vault.uses_hardware_key().map_err(|_| saving::FAILED)?;
                let Some(answer) = newdb::ask_key(self.root, keyed, &self.key_in_file) else {
                    return Ok(());
                };
                // The form ran a nested message loop: re-check before going on.
                if self.vault.is_none() || self.writing.is_some() || self.editing.is_some() {
                    return Ok(());
                }
                self.upgrade_consent(&info)?;
                return self.change_key(answer.request, answer.hardware, info.needs_upgrade);
            }
            1 => {
                let current = dbsettings::Current {
                    settings: vault.database_settings().map_err(|_| saving::FAILED)?,
                    kdf: info.kdf,
                    cipher: info.cipher,
                };
                let Some(change) = dbsettings::ask_settings(self.root, current) else {
                    return Ok(());
                };
                (Change::Settings(change), "Database settings saved.", None)
            }
            2 => {
                let items = dbsettings::bin_items(&info, &self.folders)?;
                if !self.confirm(&dbsettings::empty_bin_text(items), w!("Empty the recycle bin")) {
                    return Ok(());
                }
                (Change::EmptyRecycleBin, "Recycle bin emptied.", None)
            }
            3 => {
                let group = dbsettings::can_move_group(self.selected_group())?.clone();
                let targets = dbsettings::move_group_targets(&self.folders, &group.id);
                if targets.is_empty() {
                    return Err("There is no other group to move it to.");
                }
                let labels = targets.iter().map(|(_, label)| label.clone()).collect();
                let Some(at) =
                    dialog::choose(self.root, "Move group", "Move the selected group into", labels)
                else {
                    return Ok(());
                };
                let (to, _) = targets.into_iter().nth(at).ok_or(saving::FAILED)?;
                (Change::MoveGroup { id: group.id, to }, "Group moved.", None)
            }
            4 => {
                self.command(HEALTH);
                return Ok(());
            }
            5 => return self.import_command(),
            6 => return self.export_csv_command(),
            _ => return Ok(()),
        };
        self.upgrade_consent(&info)?;
        self.save_database_change(change, done, rekey, info.needs_upgrade)
    }

    /// Save a new master key, with what the Change master key form chose about the hardware
    /// key. A key that stays or goes is applied to the open vault itself (it cannot be
    /// copied); the key is asked at the change and again when the database is written.
    fn change_key(
        &mut self,
        request: newdb::KeyRequest,
        plan: newdb::HwPlan,
        upgrade: bool,
    ) -> saving::Result<()> {
        let (credentials, key_path) = newdb::credentials(request)?;
        let mut hw_after = None;
        let change = match plan {
            newdb::HwPlan::Nothing => Change::Key(KeyChange(credentials)),
            newdb::HwPlan::Add(key) | newdb::HwPlan::Replace(key) => {
                let device = Some(key.device.clone());
                self.pending_key = Some(key.clone());
                hw_after = Some(Some(key));
                Change::HwKey(HwKeyChange { credentials, device })
            }
            newdb::HwPlan::Keep => {
                let key = self.key_device.clone().ok_or(saving::FAILED)?;
                Change::HwKey(HwKeyChange {
                    credentials,
                    device: Some(key.device),
                })
            }
            newdb::HwPlan::Remove => {
                hw_after = Some(None);
                Change::HwKey(HwKeyChange {
                    credentials,
                    device: None,
                })
            }
        };
        let started = self.save_database_change(change, "Master key changed.", Some(key_path), upgrade);
        if self.writing.is_some() {
            self.hw_after = hw_after;
        } else {
            self.pending_key = None;
        }
        started
    }

    /// Start the save of a database-level change. `rekey` is the key file the
    /// database uses afterwards, when the change is a new master key.
    fn save_database_change(
        &mut self,
        change: Change,
        done: &'static str,
        rekey: Option<Option<PathBuf>>,
        upgrade: bool,
    ) -> saving::Result<()> {
        self.save_structure(change, done, upgrade)?;
        if self.writing.is_some() {
            self.rekey = rekey;
        }
        Ok(())
    }

    /// Save one group or placement change through the verified, merging write.
    fn save_structure(&mut self, change: Change, done: &'static str, upgrade: bool) -> saving::Result<()> {
        // The dialogs ran a nested message loop: re-check before writing.
        if self.vault.is_none() || self.writing.is_some() || self.editing.is_some() {
            return Ok(());
        }
        if self.backups.is_none() {
            return Err("Backup storage is unavailable. Cannot save changes.");
        }
        self.last = Instant::now();
        self.spawn_write(Write {
            path: self.path.clone().ok_or(saving::FAILED)?,
            expected: self.identity.clone().ok_or(saving::FAILED)?,
            target: Target::Structure(change),
            changes: Vec::new(),
            upgrade,
            draft_only: false,
            folder: self.backups.clone().ok_or(saving::FAILED)?,
        })?;
        self.structural = Some(done);
        Ok(())
    }

    /// Whether the window shows an unlocked database that can be changed now.
    fn ready(&self) -> bool {
        self.vault.is_some()
            && !self.locking
            && !self.recovering
            && self.writing.is_none()
            && self.pending.is_none()
            && self.editing.is_none()
    }

    /// Work out the health report on a worker; `poll_jobs` shows it, starting on line `at`.
    fn start_health(&mut self, at: usize) {
        let Some(vault) = self.vault.clone() else { return };
        let (tx, rx) = mpsc::channel();
        let started = std::thread::Builder::new().spawn(move || {
            let _ = tx.send(vault.health(unix_now(), health::SOON_DAYS).ok());
        });
        self.checking = started.is_ok().then_some((rx, at));
        if self.checking.is_none() {
            self.status.set("Cannot check the passwords.");
        }
    }

    /// File > Import: choose an export and read it on a worker. Nothing changes yet.
    fn import_command(&mut self) -> saving::Result<()> {
        if self.importing.is_some() {
            return Err("Another file is still being read.");
        }
        if self.path.as_deref().is_some_and(saving::read_only) {
            return Err(
                "This database file is read-only. Clear Read-only in the file's Properties to import into it.",
            );
        }
        if self.backups.is_none() {
            return Err("Backup storage is unavailable. Cannot save changes.");
        }
        let Some(file) = transfer::pick(self.root, None) else {
            return Ok(());
        };
        self.start_import(file)
    }

    fn start_import(&mut self, file: PathBuf) -> saving::Result<()> {
        // The file dialog ran a nested message loop: re-check before going on.
        if !self.ready() {
            return Ok(());
        }
        self.last = Instant::now();
        let vault = self.vault.clone().ok_or(saving::FAILED)?;
        let (tx, rx) = mpsc::channel();
        std::thread::Builder::new()
            .spawn(move || {
                let _ = tx.send(transfer::read(&file, &vault, unix_now()));
            })
            .map_err(|_| saving::FAILED)?;
        self.importing = Some(rx);
        self.status.set("Reading the file…");
        Ok(())
    }

    /// Show what a finished worker found: the health list or the import summary.
    fn poll_jobs(&mut self) {
        if self.checking.is_none() && self.importing.is_none() {
            return;
        }
        if self.editing.is_some() {
            // An edit began meanwhile: do not put a dialog over it later.
            self.checking = None;
            if self.importing.take().is_some() {
                self.status
                    .set("Import stopped: an edit is open. Choose Import again afterwards.");
            }
            return;
        }
        if !self.ready() {
            return;
        }
        if let Some((rx, at)) = &self.checking {
            let at = *at;
            match rx.try_recv() {
                Err(mpsc::TryRecvError::Empty) => {}
                Ok(Some(report)) => {
                    self.checking = None;
                    self.show_health(&report, at);
                    return;
                }
                _ => {
                    self.checking = None;
                    self.status.set("Cannot check the passwords. Try again.");
                }
            }
        }
        if let Some(rx) = &self.importing {
            let result = match rx.try_recv() {
                Err(mpsc::TryRecvError::Empty) => return,
                Ok(result) => result,
                Err(mpsc::TryRecvError::Disconnected) => Err(saving::FAILED),
            };
            self.importing = None;
            if let Err(message) = result.and_then(|(file, summary)| self.finish_import(file, &summary)) {
                self.status.set(message);
            }
        }
    }

    /// The summary, the consent for an older file, then one save with all entries in it.
    fn finish_import(&mut self, file: Arc<ImportFile>, summary: &ImportSummary) -> saving::Result<()> {
        let go = transfer::ask(self.root, summary);
        self.count_input();
        if !go {
            return Err("Nothing was imported. The exported file is not encrypted: delete it.");
        }
        let info = self
            .vault
            .as_ref()
            .ok_or(saving::FAILED)?
            .info()
            .map_err(|_| saving::FAILED)?;
        self.upgrade_consent(&info)?;
        self.save_structure(
            Change::Import {
                file,
                group: transfer::GROUP.into(),
            },
            transfer::DONE,
            info.needs_upgrade,
        )
    }

    fn show_health(&mut self, report: &HealthReport, at: usize) {
        let writable = self.backups.is_some() && !self.path.as_deref().is_some_and(saving::read_only);
        let pictures = self.vault.clone();
        let picture = move |id: &str| pictures.as_ref()?.custom_icon(id.to_owned()).ok();
        let answer = health::show(self.root, report, at, writable, &picture);
        self.count_input();
        self.status.set(&health::checked_text(report.checked));
        if !self.ready() {
            return;
        }
        match answer {
            None => {}
            Some(health::Answer::Go(id)) => self.go_to_entry(&id),
            Some(health::Answer::SetChecked { id, checked, at }) => {
                if let Err(message) = self.set_checked(id, checked) {
                    self.status.set(message);
                } else if self.writing.is_some() {
                    self.recheck = Some(at);
                }
            }
        }
    }

    /// Leave an entry out of the password checks, or take it back: an ordinary edit.
    fn set_checked(&mut self, id: String, checked: bool) -> saving::Result<()> {
        let info = self
            .vault
            .as_ref()
            .ok_or(saving::FAILED)?
            .info()
            .map_err(|_| saving::FAILED)?;
        self.upgrade_consent(&info)?;
        self.save_attachment_edit(
            id,
            EntryEdit::SetPasswordChecked { checked },
            if checked {
                "This password is checked again."
            } else {
                "This password is not checked any more."
            },
            info.needs_upgrade,
        )
    }

    /// Show an entry in its group, with the search cleared.
    fn go_to_entry(&mut self, id: &str) {
        self.find.set("");
        // The search box reported that change; a later refresh for it would move the selection.
        QUEUE.with_borrow_mut(|q| {
            q.retain(|e| e.window != self.root || !matches!(e.action, Action::Command(FIND)))
        });
        self.groups.message(LB_SETCURSEL, 0, 0);
        self.refresh();
        let group = self.rows.iter().find(|r| r.id == id).map(|r| r.group_id.clone());
        let Some(group) = group else {
            self.status.set("That entry is no longer here.");
            return;
        };
        if self.go_to(&Place::Group(group)) {
            self.refresh();
        }
        if let Some(i) = self.rows.iter().position(|r| r.id == id) {
            self.entries.message(LB_SETCURSEL, i, 0);
            self.detail();
        }
        self.entries.focus();
    }

    /// File > Export as CSV: warn, ask for a new name, write on a worker.
    fn export_csv_command(&mut self) -> saving::Result<()> {
        if self.copying.is_some() {
            return Err("Another copy is still being written.");
        }
        if !transfer::confirm_export(self.root) {
            return Ok(());
        }
        let name = self
            .path
            .as_deref()
            .and_then(|p| p.file_stem())
            .map_or("export".into(), |s| s.to_string_lossy().into_owned());
        let Some(destination) = transfer::pick(self.root, Some(&format!("{name}.csv"))) else {
            return Ok(());
        };
        self.start_export(destination)
    }

    fn start_export(&mut self, destination: PathBuf) -> saving::Result<()> {
        // The dialogs ran a nested message loop: re-check before going on.
        if !self.ready() {
            return Ok(());
        }
        self.last = Instant::now();
        let vault = self.vault.clone().ok_or(saving::FAILED)?;
        let protected = attachments::Protected {
            files: self.path.iter().chain(self.key_path.iter()).cloned().collect(),
            folder: self.backups.clone(),
        };
        let (tx, rx) = mpsc::channel();
        std::thread::Builder::new()
            .spawn(move || {
                // The text is wiped when it is dropped, whatever happens to the file.
                let result = vault
                    .export_csv()
                    .map_err(|_| "Cannot export the passwords. Nothing was written.")
                    .and_then(|csv| transfer::write_new(&destination, csv.as_bytes(), &protected));
                let _ = tx.send(result);
            })
            .map_err(|_| saving::FAILED)?;
        self.copying = Some(rx);
        self.status.set("Writing the export…");
        Ok(())
    }

    /// Update the line under the password box. It rates what is typed and
    /// never shows or stores it.
    fn update_strength(&self) {
        if self.editing.is_none() {
            return;
        }
        let Some((_, input)) = self.fields.get(3) else {
            return;
        };
        let mut level = None;
        let text = match input.input() {
            None => "Cannot read the password box.".to_owned(),
            Some(typed) if typed.is_empty() => {
                passgen::empty_text(matches!(self.editing, Some(Target::Existing(_)))).to_owned()
            }
            Some(typed) => {
                let e = kpz_ffi::estimate_strength(SecretBytes::new(typed.as_bytes().to_vec()));
                level = Some(e.rating as u8);
                passgen::strength_text(&e)
            }
        };
        self.panes.strength.set(level);
        self.strength.set(&text);
        self.strength.redraw();
    }

    /// The tile beside the title, named for what it shows.
    fn show_icon(&self) {
        let choice = &self.entry_icon;
        let picture = choice
            .custom
            .as_deref()
            .zip(self.vault.as_ref())
            .and_then(|(id, vault)| vault.custom_icon(id.to_owned()).ok())
            .and_then(|bytes| draw::Picture::read(&bytes));
        let name = match choice.custom {
            Some(_) => "a picture of this database",
            None => kpz_ffi::desktop::looks::icon_name(choice.standard),
        };
        self.icon_button.set(&format!("Icon: {name}. Change"));
        // As in the list: the picture, else the sign, else the letter of the title. A picture
        // that cannot be read shows the letter too.
        let face = match (picture, choice.custom.as_ref()) {
            (Some(picture), _) => widgets::Tile::Picture(picture),
            (None, None) if glyphs::standard(choice.standard).is_some() => {
                widgets::Tile::Sign(glyphs::icon_glyph(choice.standard))
            }
            _ => widgets::Tile::Letter(
                self.fields
                    .first()
                    .and_then(|(_, title)| title.input())
                    .map(|title| title.to_string())
                    .unwrap_or_default(),
            ),
        };
        widgets::icon_tile(self.icon_button.0, face);
    }

    /// Ask for another icon; it is saved with the rest of the form.
    fn choose_icon(&mut self) {
        if self.editing.is_none() || self.writing.is_some() {
            return;
        }
        let Some(vault) = &self.vault else { return };
        let custom = vault
            .custom_icons()
            .unwrap_or_default()
            .into_iter()
            .map(|icon| iconbox::Custom {
                picture: vault
                    .custom_icon(icon.id.clone())
                    .ok()
                    .and_then(|bytes| draw::Picture::read(&bytes)),
                id: icon.id,
                name: icon.name,
            })
            .collect();
        let chosen = iconbox::choose(self.root, self.entry_icon.clone(), custom);
        // The dialog ran a nested message loop: the edit may have ended.
        if self.editing.is_none() {
            return;
        }
        if let Some(chosen) = chosen {
            self.entry_icon = chosen;
            self.show_icon();
        }
        self.icon_button.focus();
    }

    /// Open the generator and put the chosen password in the masked box.
    fn generate_password(&mut self) {
        if self.editing.is_none() || self.writing.is_some() {
            return;
        }
        let chosen = genbox::generate_password_dialog(self.root, &mut self.generator, &mut self.clipboard);
        // The dialog ran a nested message loop: the edit may have ended.
        if self.editing.is_none() {
            return;
        }
        if let (Some(password), Some((_, input))) = (chosen, self.fields.get(3)) {
            input.set(&password);
            input.message(EM_SETMODIFY, 1, 0);
            input.focus();
            self.update_strength();
            self.status.set("Password generated. Save to keep it.");
        }
    }

    /// File > Password generator: also without a database, and over a form for its password box.
    fn open_generator(&mut self) {
        if self.editing.is_some() {
            self.generate_password();
            return;
        }
        genbox::generator(self.root, &mut self.generator, &mut self.clipboard);
    }

    /// The row and the attachment chosen in the details pane.
    fn chosen_attachment(&self) -> saving::Result<(EntrySummary, AttachmentInfo)> {
        let row = self
            .rows
            .get(self.entries.index())
            .cloned()
            .ok_or("Select an entry first.")?;
        // The chosen row of the details; when there is only one file, that one.
        let at = match self.detail_row().map(|r| r.kind) {
            Some(details::Kind::File(at)) => at,
            _ if self.attachments.borrow().len() == 1 => 0,
            _ => return Err("Select a file in the details first."),
        };
        let info = self
            .attachments
            .borrow()
            .get(at)
            .cloned()
            .ok_or("Select an attachment first.")?;
        Ok((row, info))
    }

    /// Add, save as and remove for attachments. Add and remove save through the
    /// same verified, merging write as an entry edit.
    fn attachment_command(&mut self, id: usize) -> saving::Result<()> {
        let vault = self.vault.clone().ok_or(saving::FAILED)?;
        if id == SAVE_ATTACH {
            let (row, info) = self.chosen_attachment()?;
            let bytes = Zeroizing::new(
                vault
                    .attachment(row.id, info.name.clone())
                    .map_err(|_| "Cannot read this attachment.")?,
            );
            if !self.confirm(attachments::WARNING, w!("Save unencrypted copy")) {
                return Ok(());
            }
            let Some(destination) =
                pick_attachment(self.root, Some(&attachments::suggested_file_name(&info.name)))
            else {
                return Ok(());
            };
            if self.copying.is_some() {
                return Err("Another copy is still being written.");
            }
            self.last = Instant::now();
            let protected = attachments::Protected {
                files: self.path.iter().chain(self.key_path.iter()).cloned().collect(),
                folder: self.backups.clone(),
            };
            let (tx, rx) = mpsc::channel();
            std::thread::Builder::new()
                .spawn(move || {
                    let _ = tx.send(attachments::save_checked(&destination, &bytes, &protected));
                })
                .map_err(|_| attachments::UNSAVED)?;
            self.copying = Some(rx);
            self.status.set("Writing the copy…");
            return Ok(());
        }
        if self.backups.is_none() {
            return Err("Backup storage is unavailable. Cannot save changes.");
        }
        let row = self
            .rows
            .get(self.entries.index())
            .filter(|r| !r.in_recycle_bin)
            .cloned()
            .ok_or("Select an entry outside the recycle bin.")?;
        let info = vault.info().map_err(|_| saving::FAILED)?;
        self.upgrade_consent(&info)?;
        let (edit, done) = if id == ADD_ATTACH {
            let Some(file) = pick_attachment(self.root, None) else {
                return Ok(());
            };
            let name = attachments::name_for(&file)?;
            attachments::check_new(&self.attachments.borrow(), &name)?;
            let bytes = attachments::read_bounded(&file, attachments::LIMIT)?;
            (
                EntryEdit::SetAttachment {
                    name,
                    data: SecretBytes::new(bytes.to_vec()),
                    protected: false,
                },
                "Attachment added.",
            )
        } else {
            let (_, chosen) = self.chosen_attachment()?;
            let question = format!("{}\n\n{}", chosen.name, attachments::confirm_remove());
            if !self.confirm(&question, w!("Remove attachment")) {
                return Ok(());
            }
            (
                EntryEdit::RemoveAttachment { name: chosen.name },
                "Attachment removed.",
            )
        };
        self.save_attachment_edit(row.id, edit, done, info.needs_upgrade)
    }

    /// Save one attachment change through the verified, merging write.
    fn save_attachment_edit(
        &mut self,
        entry: String,
        edit: EntryEdit,
        done: &'static str,
        upgrade: bool,
    ) -> saving::Result<()> {
        // The dialogs ran a nested message loop: re-check before writing.
        if self.vault.is_none() || self.writing.is_some() || self.editing.is_some() {
            return Ok(());
        }
        self.last = Instant::now();
        self.spawn_write(Write {
            path: self.path.clone().ok_or(saving::FAILED)?,
            expected: self.identity.clone().ok_or(saving::FAILED)?,
            target: Target::Existing(entry),
            changes: vec![edit],
            upgrade,
            draft_only: false,
            folder: self.backups.clone().ok_or(saving::FAILED)?,
        })?;
        self.structural = Some(done);
        Ok(())
    }

    /// Fill the custom field list, keeping `select` highlighted.
    fn show_custom(&self, select: usize) {
        self.cf_list.reset();
        for c in &self.custom {
            self.cf_list.add(&custom_line(c));
        }
        if !self.custom.is_empty() {
            self.cf_list
                .message(LB_SETCURSEL, select.min(self.custom.len() - 1), 0);
        }
        // The list and its buttons are only there for fields.
        if self.page() == Page::Edit && self.panes.page.get() == Page::Edit {
            self.layout();
        }
    }

    /// The protected value of the stored field `name`, read for a rename or unprotect.
    fn reveal_stored(&self, name: &str) -> saving::Result<Zeroizing<String>> {
        let (vault, entry) = self
            .vault
            .as_ref()
            .zip(match &self.editing {
                Some(Target::Existing(id)) => Some(id.clone()),
                _ => None,
            })
            .ok_or("Cannot read a protected field to rename or unprotect it.")?;
        let bytes = Zeroizing::new(
            vault
                .reveal(entry, name.to_owned())
                .map_err(|_| "Cannot read a protected field to rename or unprotect it.")?,
        );
        String::from_utf8(bytes.to_vec())
            .map(Zeroizing::new)
            .map_err(|_| "Cannot read a protected field to rename or unprotect it.")
    }

    /// Add, edit, remove and protect for the custom fields in the editor. The
    /// changes are saved with Save, like the other boxes.
    fn custom_command(&mut self, id: usize) -> saving::Result<()> {
        let at = usize::try_from(self.cf_list.message(LB_GETCURSEL, 0, 0)).ok();
        let others = |custom: &[fields::Custom], skip: Option<usize>| -> Vec<String> {
            custom
                .iter()
                .enumerate()
                .filter(|(i, _)| Some(*i) != skip)
                .map(|(_, c)| c.name.clone())
                .collect()
        };
        match id {
            CF_ADD => {
                let Some(raw) = dialog::text(self.root, "Add custom field", "Field name", "") else {
                    return Ok(());
                };
                let taken = others(&self.custom, None);
                let name = fields::clean_name(&raw, &taken.iter().map(String::as_str).collect::<Vec<_>>())?;
                let protected = self.confirm(
                    "Protect this value? A protected value is masked here and in the file, and can only be replaced.",
                    w!("Protect value"),
                );
                let value = if protected {
                    dialog::secret(self.root, "Add custom field", "Value (hidden)")
                } else {
                    dialog::text(self.root, "Add custom field", "Value", "").map(Zeroizing::new)
                };
                let Some(value) = value else { return Ok(()) };
                if self.editing.is_none() {
                    return Ok(());
                }
                self.custom.push(fields::Custom {
                    name,
                    value: Some(value),
                    protected,
                    from: None,
                });
                self.show_custom(self.custom.len() - 1);
            }
            CF_EDIT | CF_REMOVE | CF_PROTECT => {
                let at = at
                    .filter(|i| *i < self.custom.len())
                    .ok_or("Select a custom field first.")?;
                match id {
                    CF_REMOVE => {
                        self.custom.remove(at);
                        self.show_custom(at);
                    }
                    CF_PROTECT => {
                        let row = self.custom.get(at).ok_or("Select a custom field first.")?;
                        if row.protected
                            && !self.confirm(
                                "Unprotect this field? Its value is then shown in this list and saved without protection.",
                                w!("Unprotect value"),
                            )
                        {
                            return Ok(());
                        }
                        // Also when a field named like a secret gets protected: saving writes it anew.
                        if row.value.is_none() {
                            let from = row.from.clone().ok_or("Cannot read this field.")?;
                            let value = self.reveal_stored(&from)?;
                            if let Some(row) = self.custom.get_mut(at) {
                                row.value = Some(value);
                            }
                        }
                        if let Some(row) = self.custom.get_mut(at) {
                            row.protected = !row.protected;
                        }
                        self.show_custom(at);
                    }
                    _ => {
                        let (old_name, old_value, protected) = {
                            let row = self.custom.get(at).ok_or("Select a custom field first.")?;
                            (row.name.clone(), row.value.clone(), row.protected)
                        };
                        let Some(raw) = dialog::text(self.root, "Edit custom field", "Field name", &old_name)
                        else {
                            return Ok(());
                        };
                        let taken = others(&self.custom, Some(at));
                        let name =
                            fields::clean_name(&raw, &taken.iter().map(String::as_str).collect::<Vec<_>>())?;
                        let value = if protected {
                            dialog::secret(
                                self.root,
                                "Edit custom field",
                                "New value (hidden; leave blank to keep the current one)",
                            )
                            .filter(|v| !v.is_empty())
                        } else {
                            let initial = match old_value {
                                Some(v) => v,
                                // Named like a secret: the list does not hold the value.
                                None => {
                                    let from = self.custom.get(at).and_then(|r| r.from.clone());
                                    self.reveal_stored(&from.ok_or("Cannot read this field.")?)?
                                }
                            };
                            let Some(v) = dialog::text(self.root, "Edit custom field", "Value", &initial)
                            else {
                                return Ok(());
                            };
                            if v == *initial && name == old_name {
                                return Ok(());
                            }
                            Some(Zeroizing::new(v))
                        };
                        if self.editing.is_none() {
                            return Ok(());
                        }
                        let renamed = name != old_name;
                        let hidden = self.custom.get(at).is_some_and(|r| r.value.is_none());
                        let revealed = if renamed && protected && value.is_none() && hidden {
                            let from = self
                                .custom
                                .get(at)
                                .and_then(|r| r.from.clone())
                                .ok_or("Cannot read this field.")?;
                            Some(self.reveal_stored(&from)?)
                        } else {
                            None
                        };
                        if let Some(row) = self.custom.get_mut(at) {
                            row.name = name;
                            if let Some(v) = value.or(revealed) {
                                row.value = Some(v);
                            }
                        }
                        self.show_custom(at);
                    }
                }
            }
            _ => {}
        }
        Ok(())
    }

    /// The history list of the selected entry: compare, restore or delete a version.
    fn history_command(&mut self) -> saving::Result<()> {
        let vault = self.vault.clone().ok_or(saving::FAILED)?;
        let row = self
            .rows
            .get(self.entries.index())
            .cloned()
            .ok_or("Select an entry first.")?;
        loop {
            // A lock or the idle time closed the last dialog: do not open the next one.
            if modal::must_close() {
                return Ok(());
            }
            let versions = history::newest_first(
                vault
                    .entry_history(row.id.clone())
                    .map_err(|_| "Cannot read the entry history.")?,
            );
            if versions.is_empty() {
                return Err("This entry has no earlier versions.");
            }
            let when =
                |at: Option<i64>| at.map_or_else(|| history::time_text(None), localtime::text_with_seconds);
            let items = versions
                .iter()
                .map(|v| history::row_text(&v.entry, &when(v.entry.modified)))
                .collect();
            let Some(picked) = dialog::choose(
                self.root,
                "Entry history",
                "Earlier versions, newest first (time, title, user name)",
                items,
            ) else {
                return Ok(());
            };
            let version = versions.get(picked).ok_or("Select a version first.")?;
            let (index, at) = (version.index, version.entry.modified);
            let password = version
                .entry
                .fields
                .iter()
                .any(|f| f.name == "Password" && f.has_value);
            if self.vault.is_none() || self.editing.is_some() || self.writing.is_some() {
                return Ok(());
            }
            let writable = !self.recovering && !row.in_recycle_bin;
            let actions = vec![
                "Compare with the current entry".to_owned(),
                if password {
                    "Show or copy its password".to_owned()
                } else {
                    "Show or copy its password (it has none)".to_owned()
                },
                if writable {
                    "Restore this version".to_owned()
                } else {
                    "Restore this version (not available here)".to_owned()
                },
                if writable {
                    "Delete this version".to_owned()
                } else {
                    "Delete this version (not available here)".to_owned()
                },
            ];
            let Some(action) = dialog::choose(
                self.root,
                "Entry history",
                "What to do with this version",
                actions,
            ) else {
                continue;
            };
            if self.vault.is_none() || self.editing.is_some() || self.writing.is_some() {
                return Ok(());
            }
            if action == 0 {
                let comparison = vault
                    .compare_history(row.id.clone(), index)
                    .map_err(|_| "Cannot compare this version.")?;
                let text = wide(&history::compare_text_at(&comparison, &when(at)));
                modal::message_box(
                    self.root,
                    text.as_ptr(),
                    w!("Compare version"),
                    MB_OK | MB_ICONINFORMATION,
                    IDOK,
                );
                continue;
            }
            if action == 1 {
                if !password {
                    return Err("This version has no password.");
                }
                let bytes = vault
                    .reveal_history(row.id.clone(), index, "Password".into())
                    .map(Zeroizing::new)
                    .map_err(|_| "Cannot read this version.")?;
                let text = std::str::from_utf8(&bytes).map_err(|_| "Cannot read this version.")?;
                let text = Zeroizing::new(text.to_owned());
                oldpass::run(self.root, text, REVEAL, &mut self.clipboard);
                continue;
            }
            if !writable {
                return Err("Restore and delete are not available for this entry.");
            }
            let info = vault.info().map_err(|_| saving::FAILED)?;
            self.upgrade_consent(&info)?;
            let (change, done, ask) = if action == 2 {
                (
                    Change::RestoreHistory {
                        id: row.id.clone(),
                        index,
                    },
                    "Version restored.",
                    history::confirm_restore(&when(at)),
                )
            } else {
                (
                    Change::DeleteHistory {
                        id: row.id.clone(),
                        index,
                    },
                    "Version deleted.",
                    history::confirm_delete(&when(at)),
                )
            };
            if !self.confirm(&ask, w!("Entry history")) {
                continue;
            }
            return self.save_structure(change, done, info.needs_upgrade);
        }
    }

    fn copy(&mut self, id: usize) -> Option<()> {
        let vault = self.vault.as_ref()?;
        let row = self.rows.get(self.entries.index())?;
        let value = if id == CODE {
            let now = SystemTime::now().duration_since(UNIX_EPOCH).ok()?.as_secs() as i64;
            let otp = vault.totp(row.id.clone(), now).ok()??;
            let bytes = Zeroizing::new(otp.code.into_bytes());
            if otp.period == 0 {
                return None;
            }
            bytes
        } else {
            let field = match id {
                USER => "UserName".to_owned(),
                COPY_SITE => "URL".to_owned(),
                COPY_VALUE => {
                    let line = self.detail_row()?;
                    if line.kind == details::Kind::Code {
                        return self.copy(CODE);
                    }
                    let Some(field) = line.field else {
                        return self.clipboard.copy(self.root, line.value.as_deref()?);
                    };
                    field
                }
                _ => "Password".to_owned(),
            };
            Zeroizing::new(vault.resolve(row.id.clone(), field).ok()?)
        };
        self.clipboard.copy(self.root, std::str::from_utf8(&value).ok()?)
    }

    fn clear_editor(&mut self) {
        for (_, input) in self.fields {
            input.set("");
            input.message(EM_EMPTYUNDOBUFFER, 0, 0);
            input.message(EM_SETMODIFY, 0, 0);
        }
        self.editing = None;
        self.entry_icon = Default::default();
        self.stored_icon = Default::default();
        // The hidden tile keeps no picture, letter or name of the entry.
        widgets::icon_tile(self.icon_button.0, widgets::Tile::Letter(String::new()));
        self.icon_button.set("Icon");
        self.tags.set("");
        self.tags.message(EM_SETMODIFY, 0, 0);
        self.cf_list.reset();
        self.custom.clear();
        for f in &mut self.stored_fields {
            f.value.zeroize();
        }
        self.stored_fields.clear();
        self.stored_tags.clear();
        self.show_expiry(None);
        self.strength.set("");
        self.title.set("");
        self.turn_eye(false);
        self.upgrade = false;
    }

    fn date_box(&self) -> DateBox {
        DateBox {
            picker: self.expires.0,
            on: self.expires_on.0,
        }
    }

    /// Put a date in the editor. While it is off the box offers a year from now, as on the Mac.
    fn show_expiry(&mut self, expires: Option<i64>) {
        let date = self.date_box();
        self.expiry_blocked = !date.show(expires, unix_now() + 365 * 86_400);
        self.stored_expiry = date.chosen();
    }

    /// The change for the date box, or `None` when it holds what it held at the start.
    fn expiry_edit(&self) -> saving::Result<Option<EntryEdit>> {
        let chosen = self.date_box().chosen();
        if self.expiry_blocked || chosen == self.stored_expiry {
            return Ok(None);
        }
        let expires_at = match chosen {
            Some(minute) => Some(localtime::unix(minute).ok_or("Cannot use that expiry date.")?),
            None => None,
        };
        Ok(Some(EntryEdit::SetExpiry { expires_at }))
    }

    fn begin_edit(&mut self, new: bool) -> saving::Result<()> {
        let vault = self.vault.as_ref().ok_or(saving::FAILED)?;
        if self.backups.is_none() {
            return Err("Backup storage is unavailable. Cannot start editing.");
        }
        if self.path.as_deref().is_some_and(saving::read_only) {
            return Err(
                "This database file is read-only. Clear Read-only in the file's Properties to edit it.",
            );
        }
        let info = vault.info().map_err(|_| saving::FAILED)?;
        let target = if new {
            let group = self.selected_group();
            if group.is_some_and(|g| g.in_recycle_bin) {
                return Err("Choose a group outside the recycle bin.");
            }
            Target::New(group.map_or(info.root_group_id.clone(), |g| g.id.clone()))
        } else {
            Target::Existing(
                self.rows
                    .get(self.entries.index())
                    .filter(|row| !row.in_recycle_bin)
                    .ok_or("Select an entry outside the recycle bin.")?
                    .id
                    .clone(),
            )
        };
        self.upgrade_consent(&info)?;
        let entry = match &target {
            Target::New(_) => None,
            Target::Existing(id) => Some(vault.entry(id.clone()).map_err(|_| saving::FAILED)?),
            Target::Structure(_) => return Err(saving::FAILED),
        };
        let default_user = if new {
            vault
                .database_settings()
                .map_err(|_| saving::FAILED)?
                .default_user_name
        } else {
            String::new()
        };
        self.clear_editor();
        self.editing = Some(target);
        self.upgrade = info.needs_upgrade;
        self.title.set(if new { "New entry" } else { "Edit entry" });
        self.stored_fields = entry.as_ref().map(|e| e.fields.clone()).unwrap_or_default();
        // The entry's record leaves out the password inside a web address. The form needs the
        // whole address: what is saved is what stands in the box.
        for at in 0..self.stored_fields.len() {
            let whole = match self.stored_fields.get(at) {
                Some(f) if f.value.is_some() && is_address(&f.name) => self.reveal_stored(&f.name),
                _ => continue,
            };
            match (whole, self.stored_fields.get_mut(at)) {
                (Ok(whole), Some(f)) => f.value = Some(whole.to_string()),
                _ => {
                    self.clear_editor();
                    return Err("Cannot read the web address of this entry.");
                }
            }
        }
        for (((label, input), name), blocked) in self.fields.iter().zip(FIELDS).zip(&mut self.blocked) {
            let field = self.stored_fields.iter().find(|f| f.name == name);
            let caption = match name {
                "UserName" => "Username",
                "URL" => "Website",
                "Password" if !new => "New password",
                _ => name,
            };
            *blocked = name != "Password" && field.is_some_and(|f| f.sensitive);
            if *blocked {
                label.set(&format!("{caption} (protected)"));
            } else {
                label.set(caption);
                if name != "Password"
                    && let Some(value) = field.and_then(|f| f.value.as_ref())
                {
                    if name == "Notes" {
                        input.set(&value.replace("\r\n", "\n").replace('\n', "\r\n"));
                    } else {
                        input.set(value);
                    }
                }
            }
            if new && name == "UserName" {
                // Not a change of its own: an untouched form still has nothing to save.
                input.set(&default_user);
            }
            input.message(EM_SETMODIFY, 0, 0);
        }
        self.stored_tags = entry.as_ref().map(|e| e.tags.clone()).unwrap_or_default();
        self.stored_icon = entry.as_ref().map_or_else(Default::default, |e| iconbox::Choice {
            standard: e.icon_id.unwrap_or(0),
            custom: e.custom_icon_id.clone(),
        });
        self.entry_icon = self.stored_icon.clone();
        self.show_icon();
        self.custom = fields::Custom::list(&self.stored_fields);
        self.tags
            .set(&fields::tags_text(&fields::shown_tags(&self.stored_tags)));
        self.tags.message(EM_SETMODIFY, 0, 0);
        self.show_custom(0);
        self.show_expiry(entry.as_ref().and_then(|e| e.expires_at));
        self.layout();
        self.update_strength();
        self.status
            .set("If the app locks, your unsaved edit is kept under Recover.");
        if let Some((_, input)) = self.fields.first() {
            input.focus();
        }
        Ok(())
    }

    /// What the form changes in the entry.
    fn edits(&self) -> saving::Result<Vec<EntryEdit>> {
        let mut changes = Vec::new();
        for (((_, input), name), blocked) in self.fields.iter().zip(FIELDS).zip(self.blocked) {
            if blocked || input.message(EM_GETMODIFY, 0, 0) == 0 {
                continue;
            }
            let mut value = input
                .input()
                .ok_or("Cannot read the edit. Check the text and retry.")?;
            if name == "Password" && value.is_empty() {
                continue;
            }
            changes.push(EntryEdit::SetField {
                name: name.into(),
                value: SecretString::new(std::mem::take(&mut *value)),
                protect: (name == "Password").then_some(true),
            });
        }
        let tags = self
            .tags
            .input()
            .ok_or("Cannot read the tags. Check the text and retry.")?;
        changes.extend(fields::tag_edit(&self.stored_tags, &tags)?);
        changes.extend(fields::custom_edits(&self.stored_fields, &self.custom)?);
        changes.extend(self.expiry_edit()?);
        changes.extend(iconbox::edit(&self.stored_icon, &self.entry_icon));
        // The default user name a new entry starts with is stored with the first real change.
        if !changes.is_empty()
            && matches!(self.editing, Some(Target::New(_)))
            && let Some(((_, input), name)) = self.fields.iter().zip(FIELDS).find(|(_, n)| *n == "UserName")
            && input.message(EM_GETMODIFY, 0, 0) == 0
        {
            let mut value = input
                .input()
                .ok_or("Cannot read the edit. Check the text and retry.")?;
            if !value.is_empty() {
                changes.push(EntryEdit::SetField {
                    name: name.into(),
                    value: SecretString::new(std::mem::take(&mut *value)),
                    protect: None,
                });
            }
        }
        Ok(changes)
    }

    fn drop_edit(&mut self) {
        self.clear_editor();
        self.layout();
        self.status.set("Edit cancelled.");
        self.entries.focus();
    }

    fn submit(&mut self, draft_only: bool) -> saving::Result<()> {
        let changes = self.edits()?;
        if changes.is_empty() {
            if !draft_only {
                self.status.set("No changes to save.");
            }
            return Ok(());
        }
        self.spawn_write(Write {
            path: self.path.clone().ok_or(saving::FAILED)?,
            expected: self.identity.clone().ok_or(saving::FAILED)?,
            target: self.editing.clone().ok_or(saving::FAILED)?,
            changes,
            upgrade: self.upgrade,
            draft_only,
            folder: self.backups.clone().ok_or(saving::FAILED)?,
        })
    }

    /// Hand a request and a private snapshot to the save worker.
    fn spawn_write(&mut self, request: Write) -> saving::Result<()> {
        let draft_only = request.draft_only;
        let vault = self.vault.clone().ok_or(saving::FAILED)?;
        let snapshot = match self.write_copy(&vault, false) {
            Ok(snapshot) => snapshot,
            // A lock is staging the open form as a draft and a request still has not left:
            // stage what the vault holds now rather than lose the form (the gate is shut and
            // the vault is about to be wiped).
            Err(Snap::Busy) if request.draft_only => {
                self.write_copy(&vault, true).map_err(|_| saving::FAILED)?
            }
            Err(Snap::Busy) => {
                // The edit stays in the form; the gate is open again for the next try.
                self.link.resume();
                return Err("A browser request is still running. Try saving again.");
            }
            Err(Snap::Failed) => return Err(saving::FAILED),
        };
        let (tx, rx) = mpsc::channel();
        let busy = saving::Busy::new();
        if std::thread::Builder::new()
            .spawn(move || {
                let _busy = busy;
                let _ = tx.send(request.commit(snapshot));
            })
            .is_err()
        {
            self.link.resume();
            return Err(saving::FAILED);
        }
        self.parked = self.watch.take();
        self.drafting = draft_only;
        self.writing = Some(rx);
        self.layout();
        self.status.set(if self.key_device.is_some() && !draft_only {
            "Encrypting and verifying… Touch your key if it blinks."
        } else {
            "Encrypting and verifying…"
        });
        Ok(())
    }

    fn complete(&mut self, result: saving::Outcome) {
        // Capture the exact source and verified replacement before complete_result
        // retires the old gate. Only the installed, still-open session may reply.
        let registration = self.passkey_save.take().and_then(|write| {
            let saved = result.as_ref().ok()?;
            (self.browser_flush
                && !saved.draft_kept
                && !saved.refreshed
                && !write.gate.is_retired()
                && self
                    .vault
                    .as_ref()
                    .is_some_and(|v| Arc::ptr_eq(v, &write.database)))
            .then(|| (write, saved.opened.vault.clone()))
        });
        let relock = std::mem::take(&mut self.locking);
        self.complete_result(result);
        if relock && self.vault.is_some() {
            // The window was locked on screen while this save ran (R15): lock for real now.
            self.lock();
        }
        if let Some((write, saved)) = registration
            && write.live()
            && !relock
            && !self.closing
            && !self.leaving
            && !self.browser_cancelled()
            && self.vault.as_ref().is_some_and(|v| Arc::ptr_eq(v, &saved))
            && !saved.is_locked()
        {
            let _ = write.reply.send(Some(saved));
        }
    }

    fn complete_result(&mut self, result: saving::Outcome) {
        self.writing = None;
        // The write is over. When the visible vault stays, browser requests are admitted
        // again. When it is replaced below, the old gate stays shut until `attach` retires
        // it: a request that entered the old vault now would be told "done" and be lost.
        // The gate also stays shut where the window locks below (`finish_lock` retires it).
        let keeps_vault = match &result {
            Err(Failure::Resume | Failure::Device(_)) => self.vault.is_some(),
            Err(Failure::Unstaged(_)) => {
                (self.structural.is_some() || (self.editing.is_some() && !self.drafting))
                    && self.vault.is_some()
            }
            _ => false,
        };
        self.link.write_ended(!keeps_vault);
        let browser = std::mem::take(&mut self.browser_flush);
        let drafting = std::mem::take(&mut self.drafting);
        let structural = self.structural.take();
        let recheck = self.recheck.take();
        let parked = self.parked.take();
        let notice = self.notice.take();
        let rekey = self.rekey.take();
        let hw_after = self.hw_after.take();
        self.pending_key = None;
        let background = self.editing.is_none();
        if !background {
            self.last = Instant::now();
        }
        match result {
            Ok(saved) => {
                // The next unlock needs the new key file, even if the window locked meanwhile.
                let rekeyed = rekey.is_some() && !saved.draft_kept;
                // A key added, replaced or removed with the master key stays as it was set.
                if let Some(after) = hw_after.clone()
                    && !saved.draft_kept
                    && self.vault.is_some()
                {
                    self.remember_key(after.as_ref());
                    self.choose_hardware(after.as_ref().map(|k| k.slot));
                    self.key_device = after;
                }
                if let Some(key) = rekey
                    && !saved.draft_kept
                {
                    self.key.set(if key.is_some() {
                        "Remove key file"
                    } else {
                        "Add key file…"
                    });
                    self.key_in_file = key.clone().into();
                    self.key_path = key;
                }
                let opening = background && self.folders.is_empty();
                let changed = structural.filter(|_| !saved.draft_kept).map(|done| {
                    if saved.merged {
                        format!("{done} Merged with changes from disk and verified.")
                    } else {
                        format!("{done} Saved and verified locally. The previous version is in Recover.")
                    }
                });
                let message = if let Some(notice) = saved.report.message() {
                    notice
                } else if let Some(done) = changed.as_deref() {
                    done
                } else if saved.draft_kept {
                    "Merged. Another version won. Your edit is in Recover → pending."
                } else if browser && saved.merged {
                    "Saved changes made from the browser. Merged with changes from disk and verified."
                } else if browser {
                    "Saved changes made from the browser. The previous version is in Recover."
                } else if opening && saved.refreshed {
                    // Nothing to tell: the count of the entries stays.
                    ""
                } else if saved.refreshed {
                    "Updated from disk. No write needed."
                } else if background {
                    "Merged changes from disk and saved the combined database."
                } else if saved.merged {
                    "Merged and verified. The previous disk version is in Recover."
                } else {
                    "Saved and verified locally. The previous version is in Recover."
                };
                if self.vault.is_none() {
                    // The window locked while this save ran. The file on disk is changed all
                    // the same, so what follows from it still happens (R19b): the remembered
                    // key slot, and the Windows Hello file of the old credentials goes.
                    if !saved.draft_kept {
                        if let Some(after) = &hw_after {
                            self.remember_key(after.as_ref());
                            self.choose_hardware(after.as_ref().map(|k| k.slot));
                        }
                        self.hello_after_save(rekeyed || hw_after.is_some());
                    }
                    saved.opened.vault.lock();
                    self.finish_lock();
                    self.status.set(format!("Locked. {message}").trim());
                    return;
                }
                let copied = structural == Some(DUPLICATED);
                let selection = if background && !copied {
                    self.rows.get(self.entries.index()).map(|r| r.id.clone())
                } else {
                    Some(saved.selected.clone())
                };
                let several = self.keep_several().filter(|_| background);
                let place = self.place();
                self.watch = self
                    .path
                    .clone()
                    .zip(self.backups.clone())
                    .and_then(|(path, folder)| {
                        Watch::start(
                            saving::Revision {
                                path,
                                folder,
                                selected: saved.selected,
                                bytes: saved.encrypted,
                            },
                            saved.opened.identity.clone(),
                            saved.report.copies,
                        )
                        .ok()
                    });
                self.clear_editor();
                self.identity = Some(saved.opened.identity);
                // The browser's connections follow the new vault, not the old one.
                self.link.attach(&saved.opened.vault);
                // A save that hands back the vault it was given (the old and the new are one).
                let same = self
                    .vault
                    .as_ref()
                    .is_some_and(|v| Arc::ptr_eq(v, &saved.opened.vault));
                if let Some(old) = self.vault.replace(saved.opened.vault)
                    && !same
                {
                    old.lock();
                }
                self.hello_after_save(rekeyed);
                if !self.reload_groups() {
                    return;
                }
                self.go_to(&place);
                self.layout();
                self.refresh();
                if let Some(several) = several {
                    self.choose_again(&several);
                } else if let Some(i) = self
                    .rows
                    .iter()
                    .position(|row| Some(&row.id) == selection.as_ref())
                {
                    self.entries.message(LB_SETCURSEL, i, 0);
                    self.detail();
                } else if (copied || !background)
                    && let Some(id) = &selection
                {
                    // The search, the list or the group chosen hides the entry just saved.
                    self.go_to_entry(id);
                } else if background && !opening {
                    // A removed selection must never silently switch the
                    // copy buttons to a different account.
                    self.entries.message(LB_SETCURSEL, usize::MAX, 0);
                    self.detail();
                }
                if opening {
                    self.restore_position();
                    self.find.focus();
                } else if !background {
                    self.entries.focus();
                } else if structural.is_some() {
                    self.keyboard_back();
                }
                let text = if self.watch.is_some() {
                    message
                } else {
                    "Saved. Cannot monitor changes. Reopen before editing again."
                };
                let text = &match notice {
                    Some(notice) => format!("{notice} {text}"),
                    None => text.to_owned(),
                };
                let text = &match self.weak_kdf.take() {
                    Some(warning) => format!("{text} {warning}"),
                    None => text.to_owned(),
                };
                if !text.is_empty() {
                    self.status.set(text.trim());
                }
                if let Some(at) = recheck {
                    self.start_health(at);
                }
            }
            Err(Failure::Resume) => {
                if self.vault.is_none() {
                    self.finish_lock();
                } else if self.reload_groups() {
                    self.layout();
                    self.refresh();
                    self.restore_position();
                    self.status
                        .set("Opened without sync. Check backup access and reopen before editing.");
                }
            }
            Err(Failure::InMemory(bytes)) => {
                self.closing = false;
                self.leaving = false;
                self.emergency = Some(bytes);
                self.finish_lock();
                self.export.focus();
                self.status.set("Locked. Backup storage failed. The encrypted draft is only in memory. Save a copy before quitting.");
            }
            Err(Failure::Stored(message)) => {
                self.finish_lock();
                self.status.set(message);
            }
            // The hardware key could not be used. Nothing was written and nothing is lost:
            // the edit stays in the form (a change of key or settings was made on a snapshot
            // that is dropped, so the vault is as it was), and the user can plug the key in
            // and try again.
            Err(Failure::Device(message)) => {
                if self.vault.is_none() {
                    self.finish_lock();
                    self.status.set(message);
                    return;
                }
                if let Some(vault) = self.vault.clone()
                    && browser
                {
                    // Do not ask for the key again every tick: the next change or a lock tries.
                    self.link.flush_refused(&vault);
                }
                self.layout();
                self.status
                    .set(&if background && structural.is_none() && !browser {
                        format!("{message} Lock and unlock to check the file for changes again.")
                    } else if structural.is_some() {
                        format!("{message} The change was not saved.")
                    } else if browser {
                        format!("{message} The browser's changes are not saved yet.")
                    } else {
                        format!("{message} Your edit is still open: plug in the key and choose Save again.")
                    });
            }
            // A refused group or placement change holds no draft: the session
            // is unchanged, so say why and stay unlocked.
            Err(Failure::Unstaged(message)) if structural.is_some() && self.vault.is_some() => {
                if [saving::NOT_UNDONE, saving::NOT_REDONE].contains(&message) {
                    // The changed file is read next: keep the reason on screen.
                    self.notice = Some(message);
                }
                self.watch = parked;
                self.layout();
                self.status.set(message);
            }
            // A refused save of the form: nothing was written and the vault is unchanged, so
            // locking now would only throw away what was typed.
            Err(Failure::Unstaged(message))
                if self.editing.is_some() && !drafting && self.vault.is_some() =>
            {
                self.watch = parked;
                self.layout();
                self.status
                    .set(&format!("{message} Nothing was saved. Your edit is still open."));
            }
            // An undo that was refused after the window locked: there is no draft to lose.
            Err(Failure::Unstaged(message)) if matches!(structural, Some(UNDONE | REDONE)) => {
                self.finish_lock();
                self.status.set(format!("Locked. {message}").trim());
            }
            Err(Failure::Unstaged(message)) => self.unstaged(message),
        }
    }

    fn export_copy(&mut self) {
        let Some(destination) = pick(self.root, false, true) else {
            return;
        };
        if !destination
            .extension()
            .is_some_and(|s| s.eq_ignore_ascii_case("kdbx"))
        {
            self.status.set("Choose a new file ending in .kdbx.");
            return;
        }
        let result = if let Some(bytes) = &self.emergency {
            saving::export_encrypted(bytes, &destination)
        } else if let (Some(path), Some(expected)) = (&self.path, &self.identity) {
            saving::recover(path, expected, &destination)
        } else {
            return;
        };
        match result {
            Ok(()) => {
                self.emergency = None;
                self.finish_lock();
                self.show_file(&destination);
                self.set_path(Some(destination));
                self.recovering = false;
                self.layout();
                self.status
                    .set("Copy saved. Unlock it to check the recovered entries.");
            }
            Err(message) => self.status.set(message),
        }
    }

    /// The Store-edition guide (D25), a plain modal that closes on session lock. Showing it
    /// records that it was shown, so the first-start offer is not repeated.
    fn show_store_guide(&self) {
        #[cfg(test)]
        if GUIDE_HOOK.with(std::cell::Cell::get) {
            GUIDE_SHOWN.with(|n| n.set(n.get() + 1));
            let _ = settings::update(|s| s.store_guide_shown = true);
            return;
        }
        let text = wide(edition::GUIDE_TEXT);
        let title = wide(edition::GUIDE_TITLE);
        modal::message_box(
            self.root,
            text.as_ptr(),
            title.as_ptr(),
            MB_OK | MB_ICONINFORMATION,
            IDOK,
        );
        // A file that cannot be written shows the guide again next start; acceptable.
        let _ = settings::update(|s| s.store_guide_shown = true);
    }

    /// At the first start of the Store edition, after the first window is visible.
    fn show_store_guide_if_due(&self) {
        if edition::guide_due(edition::packaged(), settings::current().store_guide_shown) {
            self.show_store_guide();
        }
    }

    /// Menu > Check for updates, or what is known about one already (D46).
    fn update_wanted(&mut self) {
        if update::way() == update::Way::ByHand {
            let text = format!(
                "This is KeePassZero {}, the portable version. It does not look for updates. Open the \
                 download page in your browser?",
                update::VERSION
            );
            if self.ask_update(&text, IDNO) == IDYES && !open_in_browser(self.root, update::DOWNLOADS) {
                self.status.set("The browser could not be opened.");
            }
            return;
        }
        let (busy, ready, found) = update::with(|s| (s.job.is_some(), s.ready.clone(), s.found.clone()));
        if busy {
            update::with(|s| s.by_hand = true);
            self.status.set("Looking for updates…");
        } else if let Some(version) = ready {
            self.offer_install(&version);
        } else if let Some(version) = found {
            self.offer_download(&version);
        } else {
            update::with(|s| {
                s.by_hand = true;
                s.job = Some(update::Job::start("check"));
            });
            self.status.set("Looking for updates…");
        }
    }

    fn ask_update(&self, text: &str, closing: i32) -> i32 {
        let text = wide(text);
        modal::message_box(
            self.root,
            text.as_ptr(),
            w!("KeePassZero update"),
            MB_YESNO,
            closing,
        )
    }

    fn say_update(&self, text: &str) {
        let text = wide(text);
        modal::message_box(self.root, text.as_ptr(), w!("KeePassZero update"), MB_OK, IDOK);
    }

    /// Whether a question that the user did not ask for may come now: this window is in front,
    /// nothing is being typed, and no form or work is open in it.
    fn is_calm(&self) -> bool {
        let front = unsafe { GetForegroundWindow() } == self.root;
        front
            && self.last.elapsed() > std::time::Duration::from_secs(3)
            && !self.closing
            && !self.locking
            && self.pending.is_none()
            && self.writing.is_none()
            && self.editing.is_none()
            && self.emergency.is_none()
    }

    /// On the timer of every window: what the updater said, and the questions that wait.
    fn follow_update(&mut self) {
        if update::way() != update::Way::Own || self.closing || self.locking {
            return;
        }
        let before = modal::touched();
        self.update_questions();
        if modal::touched() != before {
            self.count_input();
        }
    }

    fn update_questions(&mut self) {
        use update::Said;
        let set = settings::current();
        if !set.update_asked
            && update::with(|s| s.job.is_none())
            && self.is_calm()
            && !update::with(|s| std::mem::replace(&mut s.asked, true))
        {
            let answer = self.ask_update(
                "May KeePassZero look for a new version once a day? It asks the KeePassZero website. \
                 Nothing about you or your databases is sent, and nothing is installed without asking \
                 you.\n\nYou can change this in Settings and look yourself with Menu > Check for updates.",
                IDCANCEL,
            );
            // Closed without an answer, by a lock for example: asked again at the next start.
            if answer != IDCANCEL {
                let _ = settings::update(|s| {
                    s.update_asked = true;
                    s.update_check = answer == IDYES;
                });
            }
            return;
        }
        update::check_if_due();
        let (said, by_hand) = update::with(|s| (s.job.as_ref().and_then(update::Job::poll), s.by_hand));
        if let Some(said) = said {
            if let Said::Progress(part) = said {
                self.status.set(&format!("Downloading the update… {part}%"));
                return;
            }
            let version = match &said {
                Said::Newer(v) | Said::Ready(v) => Some(v.clone()),
                _ => None,
            };
            update::with(|s| {
                s.job = None;
                // What was downloaded stays good until there is something newer.
                s.ready = match &said {
                    Said::Ready(v) => Some(v.clone()),
                    Said::Newer(v) => s.ready.take().filter(|r| r == v),
                    Said::Failed(..) => s.ready.take(),
                    _ => None,
                };
                // Without a connection nothing was found out.
                let known = s.found.take().filter(|_| matches!(said, Said::Failed(_, true)));
                s.found = version.clone().or_else(|| s.ready.clone()).or(known);
            });
            if by_hand {
                self.status.set("");
            }
            match (said, version) {
                (Said::Newer(_), Some(v)) if by_hand => self.offer_download(&v),
                (Said::Ready(_), Some(v)) => {
                    self.status.set("The update is downloaded.");
                    // In the middle of something else, the menu has it.
                    if self.editing.is_none()
                        && self.pending.is_none()
                        && self.writing.is_none()
                        // Not since the window that asked was hidden.
                        && by_hand
                    {
                        self.offer_install(&v);
                    }
                }
                (Said::Current, _) if by_hand => {
                    self.say_update(&format!("KeePassZero {} is the newest version.", update::VERSION))
                }
                (Said::Failed(text, _), _) if by_hand => self.say_update(text),
                (Said::Failed(_, true), _) => update::sooner(),
                _ => {}
            }
            return;
        }
        // Each version is told about once; after that the menu has it.
        let found = update::with(|s| s.found.clone().filter(|_| s.job.is_none() && s.ready.is_none()));
        if let Some(version) = found.filter(|v| set.update_seen.as_ref() != Some(v))
            && self.is_calm()
        {
            self.offer_download(&version);
        }
    }

    fn offer_download(&mut self, version: &str) {
        let seen = version.to_owned();
        let _ = settings::update(|s| s.update_seen = Some(seen));
        let text = format!(
            "KeePassZero {version} is available. You have {}.\n\nDownload it now? You are asked again \
             before it is installed.",
            update::VERSION
        );
        if self.ask_update(&text, IDNO) == IDYES {
            update::with(|s| {
                s.by_hand = true;
                s.job = Some(update::Job::start("download"));
            });
            self.status.set("Downloading the update…");
        }
    }

    fn offer_install(&mut self, version: &str) {
        let text = format!(
            "Install KeePassZero {version} now?\n\nAll windows of KeePassZero close first: databases are \
             locked, and a form that is open is kept as a draft. KeePassZero starts again when the update \
             is done."
        );
        if self.ask_update(&text, IDNO) != IDYES {
            return;
        }
        match update::others() {
            update::Others::No => {}
            update::Others::Yes => {
                self.say_update(
                    "KeePassZero was started more than once. Close the other KeePassZero windows, then \
                     choose the update in the menu again.",
                );
                return;
            }
            update::Others::Maybe => {
                let text = "Another user of this PC has KeePassZero open. The update does not work until it is \
                            closed there, too.\n\nTry it now all the same?";
                if self.ask_update(text, IDNO) != IDYES {
                    return;
                }
            }
        }
        // The app is closing, as far as the list of databases to reopen goes.
        SHUTTING_DOWN.set(true);
        update::with(|s| s.closing = true);
        for (window, _) in VIEWS.with_borrow(|v| v.clone()) {
            send(window, Action::Close);
        }
    }

    /// Take over the last input a dialog of this window saw. When the idle time closed the
    /// dialog, that is the input before it ran out, and the next tick locks.
    fn count_input(&mut self) {
        if let Some(at) = modal::touched() {
            self.last = self.last.max(at);
        }
    }

    fn command(&mut self, id: usize) {
        let before = modal::touched();
        self.run_command(id);
        if modal::touched() != before {
            // The command opened a dialog.
            self.count_input();
        }
    }

    fn run_command(&mut self, id: usize) {
        if id == LOCK || id == CANCEL {
            self.lock();
            return;
        }
        if self.locking {
            return;
        }
        if id == HW_CANCEL {
            self.cancel_key_wait();
            return;
        }
        match id {
            NEW_WINDOW => {
                REQUESTS.with_borrow_mut(|r| r.push_back(Request::NewWindow));
                return;
            }
            // A dialog over a window that is saving or unlocking changes nothing there.
            SETTINGS => {
                self.edit_settings();
                return;
            }
            BROWSER => {
                // A backup or recovery copy is only looked at.
                let vault = self.vault.clone().filter(|_| !self.recovering);
                // A save that runs puts its own copy in place of this vault: a pairing revoked
                // here meanwhile would come back.
                browser_ui::integrate(self.root, vault.as_ref(), self.writing.is_some());
                return;
            }
            GENERATOR => {
                self.open_generator();
                return;
            }
            MENU => {
                self.menus.name(UPDATE, &update::menu_text());
                self.open_menu(self.menus.main, self.menu_button);
                return;
            }
            EYE | EYE_FORM => {
                self.turn_eye(self.eyes.get().is_none());
                return;
            }
            UPDATE => {
                self.update_wanted();
                return;
            }
            STORE_GUIDE if edition::packaged() => {
                self.show_store_guide();
                return;
            }
            _ => {}
        }
        if self.emergency.is_some() {
            if id == EXPORT {
                self.export_copy();
            }
            return;
        }
        if self.pending.is_some() {
            return;
        }
        if self.writing.is_some() {
            return;
        }
        if id == NEW_DB {
            self.new_database();
            return;
        }
        if self.editing.is_some() {
            match id {
                SAVE => {
                    // Nothing was written: the form stays open with what was typed.
                    if let Err(message) = self.submit(false) {
                        self.last = Instant::now();
                        self.status.set(message);
                    }
                }
                GENERATE => self.generate_password(),
                ENTRY_ICON => self.choose_icon(),
                PW_FIELD => self.update_strength(),
                // Only the letter comes from the title.
                TITLE_FIELD if widgets::tile_is_letter(self.icon_button.0) => self.show_icon(),
                EXPIRES_ON => self.date_box().follow_switch(),
                CF_ADD | CF_EDIT | CF_REMOVE | CF_PROTECT => {
                    if let Err(message) = self.custom_command(id) {
                        self.status.set(message);
                    }
                }
                DISCARD => {
                    // A form that cannot be read has something in it, too.
                    let changed = self.edits().map_or(true, |c| !c.is_empty());
                    if !changed
                        || self.confirm("Discard what you changed in this entry?", w!("Unsaved changes"))
                    {
                        self.drop_edit();
                    }
                }
                _ => {}
            }
            return;
        }
        if self.vault.is_some() {
            if self.run_for_several(id) {
                return;
            }
            match id {
                OPEN => self.open_elsewhere(),
                MORE => self.open_menu(self.menus.entry, self.more),
                GROUP_MORE => self.open_menu(self.menus.group, self.group_more),
                SORT_MENU => self.open_menu(self.menus.sort, self.sort),
                NEW | EDIT if !self.recovering => {
                    if let Err(message) = self.begin_edit(id == NEW) {
                        self.status.set(message);
                    }
                }
                NEW_GROUP | RENAME_GROUP | DELETE_GROUP | MOVE_ENTRY | DELETE_ENTRY if !self.recovering => {
                    if let Err(message) = self.structure_command(id) {
                        self.status.set(message);
                    }
                }
                CODE_SETUP if !self.recovering => {
                    if let Err(message) = self.code_command() {
                        self.status.set(message);
                    }
                }
                READ_QR if !self.recovering => {
                    if let Err(message) = self.set_up_code() {
                        self.status.set(message);
                    }
                }
                DATABASE if !self.recovering => {
                    if let Err(message) = self.database_command() {
                        self.status.set(message);
                    }
                }
                HEALTH if !self.recovering => {
                    if self.checking.is_none() {
                        self.start_health(0);
                        if self.checking.is_some() {
                            self.status.set("Checking the passwords…");
                        }
                    }
                }
                IMPORT if !self.recovering => {
                    if let Err(message) = self.import_command() {
                        self.status.set(message);
                    }
                }
                EXPORT_CSV if !self.recovering => {
                    if let Err(message) = self.export_csv_command() {
                        self.status.set(message);
                    }
                }
                DUPLICATE | FAVORITE if !self.recovering => {
                    if let Err(message) = self.entry_command(id) {
                        self.status.set(message);
                    }
                }
                ADD_ATTACH | REMOVE_ATTACH if !self.recovering => {
                    if let Err(message) = self.attachment_command(id) {
                        self.status.set(message);
                    }
                }
                SAVE_ATTACH => {
                    if let Err(message) = self.attachment_command(id) {
                        self.status.set(message);
                    }
                }
                HISTORY => {
                    if let Err(message) = self.history_command() {
                        self.status.set(message);
                    }
                }
                MERGE if !self.recovering => {
                    if let Some(copy) = pick(self.root, false, false)
                        && let Some(watch) = self.watch.take()
                    {
                        self.sync_change(watch.revision, Some(copy));
                    }
                }
                EXPORT if self.recovering => self.export_copy(),
                FIND | GROUP => self.refresh(),
                ENTRY => self.detail(),
                DETAILS => self.detail_buttons(),
                SHOW => self.toggle_shown(),
                OPEN_SITE => self.open_website(),
                UNDO | REDO if !self.recovering => {
                    if let Err(message) = self.undo_command(id) {
                        self.status.set(message);
                    }
                }
                SORT..=SORT_REVERSED | COLUMN..=VIEW_TABLE => self.sort_command(id),
                USER | PASSWORD | CODE | COPY_SITE | COPY_VALUE => {
                    let what = match id {
                        USER => "Username".to_owned(),
                        PASSWORD => "Password".to_owned(),
                        CODE => "One-time code".to_owned(),
                        COPY_SITE => "Website".to_owned(),
                        _ => self.detail_row().map(|r| r.label).unwrap_or_default(),
                    };
                    if self.copy(id).is_some() {
                        let text = format!(
                            "{what} copied. Clears in {} seconds.",
                            session::clipboard().as_secs()
                        );
                        *self.panes.done.borrow_mut() = text.encode_utf16().collect();
                        self.status.set(&text);
                    } else {
                        self.status.set("Cannot copy this value.");
                    }
                }
                _ => {}
            }
        } else {
            match id {
                OPEN | RECOVER => {
                    let dir = if id == RECOVER {
                        let Some(p) = self.backups.as_deref() else {
                            self.status.set(saving::FAILED);
                            return;
                        };
                        if !p.is_dir() {
                            self.status.set(&edition::with_recovery_note(
                                "No local backups yet.",
                                edition::packaged(),
                            ));
                            return;
                        }
                        Some(p)
                    } else {
                        None
                    };
                    let picked = match dir {
                        Some(dir) => openfile::backup(self.root, dir),
                        None => pick(self.root, false, false),
                    };
                    if let Some(path) = picked {
                        let recovering = id == RECOVER || self.is_copy(&path);
                        self.choose_path(path, recovering);
                    }
                }
                BACK => self.leave(),
                RECENT => self.pick_recent(),
                RECENT_CLEAR => self.clear_recent(),
                KEY if self.path.is_some() => {
                    if self.key_path.is_some() {
                        self.key_path = None;
                    } else {
                        self.key_path = pick(self.root, true, false);
                    }
                    self.show_key_file();
                    self.pass.focus();
                }
                UNLOCK => self.start(),
                HW_CHECK => self.toggle_hardware_key(),
                HW_REFRESH => {
                    self.refresh_keys();
                    self.layout();
                }
                HELLO => self.start_hello(),
                HELLO_FORGET => self.forget_hello(),
                _ => {}
            }
        }
    }

    /// Open a menu under the button for it.
    fn open_menu(&self, menu: HMENU, button: Control) {
        let mut r = RECT::default();
        // SAFETY: a plain query of a control of this window.
        unsafe { GetWindowRect(button.0, &mut r) };
        let gap = px(4);
        self.menus.open(
            menu,
            self.root,
            POINT {
                x: r.right,
                y: r.bottom + gap,
            },
            true,
        );
    }

    /// A right click or the menu key in a list: the menu of the chosen line.
    fn context(&mut self, list: usize, place: Option<(i32, i32)>) {
        if self.page() != Page::Browse || self.writing.is_some() {
            return;
        }
        let (menu, list) = match list {
            GROUP => (self.menus.group, self.groups),
            ENTRY if listpick::count(self.entries) > 1 => (self.menus.many, self.entries),
            ENTRY => (self.menus.entry, self.entries),
            _ => (self.menus.entry, self.details),
        };
        if menu == self.menus.entry && self.rows.get(self.entries.index()).is_none() {
            return;
        }
        let at = place.map_or_else(
            || {
                // Beside the chosen line.
                let mut r = RECT::default();
                let line = listpick::caret(list).unwrap_or(0);
                list.message(LB_GETITEMRECT, line, (&raw mut r) as isize);
                let mut at = POINT {
                    x: r.left + px(48),
                    y: r.bottom - px(8),
                };
                // SAFETY: a plain query of a control of this window.
                unsafe { ClientToScreen(list.0, &mut at) };
                at
            },
            |(x, y)| POINT { x, y },
        );
        self.menus.open(menu, self.root, at, false);
        self.count_input();
    }

    /// Menu > Open database, while one is open here: the other one gets a window of its own.
    fn open_elsewhere(&mut self) {
        let Some(path) = pick(self.root, false, false) else {
            return;
        };
        match HELD.with_borrow(|open| open.holder(&path, 0)) {
            Some(other) => {
                raise(other as HWND);
                self.status.set(instances::ALREADY_OPEN);
            }
            None => REQUESTS.with_borrow_mut(|r| r.push_back(Request::Open(path))),
        }
    }

    /// Windows changed its colours: every control takes the new ones.
    fn follow_look(&self) {
        theme::reload();
        // Each window for itself: another one may have read the new colours already.
        if self.look.replace(theme::look()) == theme::look() {
            return;
        }
        theme::dress_control(self.panes.tips);
        show_look(self.root);
    }

    /// Fonts, sizes and places for the scale of the display the window is on now.
    fn follow_scale(&mut self) {
        self.scale = theme::dpi();
        theme::refont(self.root);
        theme::dress_children(self.root);
        theme::tip_width(self.panes.tips);
        theme::style_box(self.cf_list.0);
        self.panes.rescale();
        self.menus.remeasure();
        self.layout();
        // SAFETY: draws this window and everything in it again.
        unsafe {
            RedrawWindow(
                self.root,
                std::ptr::null(),
                null_mut(),
                RDW_INVALIDATE | RDW_ALLCHILDREN | RDW_ERASE,
            );
        }
    }

    fn keyboard(&mut self, msg: &MSG) -> bool {
        let down = |key: u16| unsafe { GetKeyState(key as i32) } < 0;
        // While no control has the keyboard Windows calls plain keys system keys.
        // SAFETY: a plain query.
        let plain = msg.message == WM_KEYDOWN
            || msg.message == WM_SYSKEYDOWN && !down(VK_MENU) && unsafe { GetFocus() }.is_null();
        if !plain {
            return false;
        }
        let key = msg.wParam as u16;
        if key == VK_ESCAPE && self.panes.dragging() {
            self.panes.end_drag();
            return true;
        }
        // The box of several lines keeps Tab for itself, and nothing below it could be reached.
        if key == VK_TAB
            && !down(VK_CONTROL)
            && self.fields.get(4).is_some_and(|(_, notes)| msg.hwnd == notes.0)
        {
            // SAFETY: the next control of this window.
            unsafe {
                SetFocus(GetNextDlgTabItem(self.root, msg.hwnd, i32::from(down(VK_SHIFT))));
            }
            return true;
        }
        if down(VK_CONTROL) {
            // Windows reports AltGr as Ctrl+Alt. On many keyboards it types letters and signs
            // (in Polish AltGr+L is a letter, in Hungarian AltGr+comma is a semicolon), so it
            // must never run a shortcut.
            if down(VK_MENU) {
                return false;
            }
            let browsing = self.vault.is_some() && self.editing.is_none() && self.writing.is_none();
            if browsing && msg.hwnd == self.entries.0 && !down(VK_SHIFT) && self.choose_with_keys(key) {
                return true;
            }
            match key {
                VK_B if browsing => self.command(USER),
                VK_C if browsing && msg.hwnd == self.details.0 => self.command(COPY_VALUE),
                // In the search box Ctrl+C copies the text selected there.
                VK_C if browsing && msg.hwnd != self.find.0 => self.command(PASSWORD),
                VK_T if browsing => self.command(CODE),
                VK_U if browsing && down(VK_SHIFT) => self.command(OPEN_SITE),
                VK_U if browsing => self.command(COPY_SITE),
                VK_R if browsing && down(VK_SHIFT) => self.command(SHOW),
                // The search box undoes its own typing.
                VK_Z if browsing && msg.hwnd != self.find.0 => {
                    self.command(if down(VK_SHIFT) { REDO } else { UNDO })
                }
                VK_Y if browsing && msg.hwnd != self.find.0 => self.command(REDO),
                VK_L => self.lock(),
                VK_S if self.editing.is_some() => self.command(SAVE),
                VK_G => self.command(GENERATOR),
                VK_N if down(VK_SHIFT) => self.command(NEW_WINDOW),
                VK_N if self.vault.is_some() => self.command(NEW),
                VK_E if self.vault.is_some() => self.command(EDIT),
                VK_F if self.vault.is_some() && self.editing.is_none() && self.writing.is_none() => {
                    self.find.focus()
                }
                VK_O if self.editing.is_none() => self.command(OPEN),
                VK_OEM_COMMA => self.command(SETTINGS),
                VK_D if down(VK_SHIFT) => self.command(NEW_DB),
                // A list would look for a line with this letter.
                0x30..=0x5A => {
                    return [self.entries.0, self.groups.0, self.details.0, self.recent.0]
                        .contains(&msg.hwnd);
                }
                _ => return false,
            }
        } else if key == VK_DELETE && self.vault.is_some() && self.editing.is_none() && !self.recovering {
            // Only from a list: Delete inside a text box edits its text.
            if msg.hwnd == self.entries.0 {
                self.command(DELETE_ENTRY);
            } else if msg.hwnd == self.groups.0 {
                self.command(DELETE_GROUP);
            } else {
                return false;
            }
        } else if matches!(key, VK_LEFT | VK_RIGHT)
            && msg.hwnd == self.groups.0
            && self.vault.is_some()
            && self.editing.is_none()
        {
            self.fold_by_key(key == VK_LEFT);
        } else if key == VK_F2 && msg.hwnd == self.groups.0 && self.vault.is_some() && self.editing.is_none()
        {
            self.command(RENAME_GROUP);
        } else if matches!(key, VK_DOWN | VK_RETURN)
            && msg.hwnd == self.find.0
            && self.page() == Page::Browse
            && !self.rows.is_empty()
        {
            // From the search on to what it found.
            self.entries.focus();
        } else if key == VK_RETURN && msg.hwnd == self.pass.0 {
            // Windows Hello is the default action while nothing is typed.
            let empty = unsafe { GetWindowTextLengthW(self.pass.0) } == 0;
            self.command(if self.hello_offer && empty && self.key_path.is_none() {
                HELLO
            } else {
                UNLOCK
            });
        } else if key == VK_RETURN && msg.hwnd == self.recent.0 && self.vault.is_none() {
            self.command(RECENT);
        } else if key == VK_RETURN && msg.hwnd == self.details.0 && self.vault.is_some() {
            self.command(COPY_VALUE);
        } else if key == VK_ESCAPE && self.editing.is_some() && self.date_box().open() {
            // Escape closes the calendar first.
            return false;
        } else if key == VK_ESCAPE {
            // One step back, and never a lock: that is Ctrl+L.
            if self.editing.is_some() {
                self.command(DISCARD);
            } else if self.page() == Page::Browse && self.find.input().is_some_and(|q| !q.is_empty()) {
                self.find.set("");
                self.entries.focus();
            } else {
                return false;
            }
        } else {
            return false;
        }
        true
    }
}

impl Drop for Window {
    fn drop(&mut self) {
        self.cancel_key_wait();
        if let Some(v) = self.vault.take() {
            v.lock();
        }
        self.pending = None;
        self.wipe_pass();
        self.clipboard.clear(self.root, true);
        self.wipe_details();
        VIEWS.with_borrow_mut(|v| v.retain(|(w, _)| *w != self.root));
        HELD.with_borrow_mut(|open| open.remove(key(self.root)));
        // The last window going away is the app closing: its database stays in the reopen list.
        if HELD.with_borrow(|open| open.count()) > 0 && !SHUTTING_DOWN.get() {
            record_open_databases();
        }
        // SAFETY: controls belong to root. The lists go before what draws them.
        unsafe {
            KillTimer(self.root, 1);
            WTSUnRegisterSessionNotification(self.root);
            DestroyWindow(self.root);
        }
        // Events still queued for this window must not reach a later one that reuses the handle.
        QUEUE.with_borrow_mut(|q| q.retain(|e| e.window != self.root));
    }
}

/// Keep the "reopen at start" list in step with the windows now holding a database.
/// Nothing is stored unless the setting asks for it.
fn record_open_databases() {
    let paths = HELD.with_borrow(|open| open.paths());
    // A recovery copy (under the backups folder) is never put on the reopen list (R17).
    let recovery = saving::folder();
    let mut probe = settings::current();
    if probe.record_open_except(&paths, recovery.as_deref()) {
        let _ = settings::update(|s| {
            s.record_open_except(&paths, recovery.as_deref());
        });
    }
}

/// At start with "reopen": one locked window per database that was open, the first in `first`.
fn reopen_databases(first: &mut Window, windows: &mut Vec<Window>) {
    // Nothing is probed on this thread, and a network path is never contacted (D1, R16): the
    // local files are looked at on a worker for at most two seconds; what is not confirmed
    // then, and every network location, is treated as missing.
    let now = settings::current();
    let remote = now.remote_reopen_count();
    let found = settings::files_within(now.reopen_candidates(), std::time::Duration::from_secs(2));
    let recovery = saving::folder();
    let mut paths = Vec::new();
    let _ = settings::update(|s| {
        paths = s.take_reopen(|p| found.iter().any(|f| f == p));
        paths.retain(|p| !recovery.as_deref().is_some_and(|r| p.starts_with(r)));
    });
    let mut paths = paths.into_iter();
    if let Some(path) = paths.next() {
        first.choose_path(path, false);
    }
    for path in paths {
        if let Some(mut w) = Window::create() {
            // At a start with only the icon the first one is hidden, and so is this one.
            if away::visible(first.root) {
                // SAFETY: the window was created on this thread.
                unsafe { ShowWindow(w.root, SW_SHOW) };
            }
            w.choose_path(path, false);
            windows.push(w);
        }
    }
    if remote > 0 {
        first.status.set(
            "Some databases on network locations were not reopened at start. Choose them from Recent or Open.",
        );
    }
}

/// Put a window above the others although another program has the keyboard: Windows lets only
/// the program in use give it away, and a window that comes up behind the browser is missed.
fn bring_to_top(window: HWND) {
    let how = SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE;
    // SAFETY: plain calls on a window of this process.
    unsafe {
        if GetForegroundWindow() != window {
            SetWindowPos(window, HWND_TOPMOST, 0, 0, 0, 0, how);
            SetWindowPos(window, HWND_NOTOPMOST, 0, 0, 0, 0, how);
        }
    }
}

/// Handle what is queued: one pass over the events, the requests they made,
/// and windows that have finished closing. Returns false once no window is left.
fn step(windows: &mut Vec<Window>) -> bool {
    loop {
        let mut ticked = false;
        while let Some(Event { window, action }) = QUEUE.with_borrow_mut(VecDeque::pop_front) {
            let last = matches!(action, Action::Close) && away::is_last(windows, window);
            // An event for a window already gone is dropped.
            if let Some(w) = windows.iter_mut().find(|w| w.root == window) {
                let _scale = theme::scoped(window);
                match action {
                    Action::Command(id) => w.command(id),
                    Action::Context(list, place) => w.context(list, place),
                    Action::Copy(text, from) => w.copy_typed(&text, from),
                    Action::Wish(wish) => w.grant(wish),
                    Action::Look => w.follow_look(),
                    Action::Scale => w.follow_scale(),
                    Action::Resize => w.layout(),
                    Action::Shown(hidden) => w.shown(hidden),
                    Action::Tick => {
                        ticked = true;
                        w.tick();
                        if away::may_tell(window) {
                            w.follow_update();
                        }
                    }
                    Action::Close if last && w.put_away() => {}
                    Action::Close => {
                        w.closing = true;
                        w.lock();
                    }
                }
            }
        }
        // Every lock that was queued has run: open dialogs need not close for it any more.
        modal::clear();
        if ticked {
            away::follow(windows);
        }
        let mut more = false;
        // Not while every window closes: a new one would call that off. If a window stays, the
        // requests are taken in the next step.
        while !away::ending()
            && let Some(request) = REQUESTS.with_borrow_mut(VecDeque::pop_front)
        {
            more = true;
            let Some(request) = away::settle(windows, request) else {
                continue;
            };
            match Window::create() {
                Some(mut w) => {
                    raise(w.root);
                    w.open.focus();
                    if let Request::Open(path) = request {
                        let recovering = w.is_copy(&path);
                        w.choose_path(path, recovering);
                    }
                    windows.push(w);
                }
                None => unsafe {
                    MessageBoxW(
                        null_mut(),
                        w!("Could not open another window."),
                        w!("KeePassZero"),
                        MB_OK,
                    );
                },
            }
        }
        // Dropping a window locks it and destroys it.
        let before = windows.len();
        windows.retain(|w| !w.done);
        away::quit_refused(windows);
        // A window that is not closing after all: the update waits for another time.
        if let Some(w) = windows.iter().find(|w| !w.closing)
            && update::with(|s| std::mem::take(&mut s.closing))
        {
            SHUTTING_DOWN.set(false);
            record_open_databases();
            // It can be hidden, and what it says about the change that was not saved is in it.
            raise(w.root);
            // SAFETY: a message box on this thread.
            let _scale = theme::scoped(w.root);
            w.say_update(
                "The update was not installed, because this window has something that is not saved.",
            );
        }
        if !more && windows.len() == before && QUEUE.with_borrow(VecDeque::is_empty) {
            for w in windows.iter_mut() {
                w.keep_focus();
            }
            return !windows.is_empty();
        }
    }
}

pub fn run() {
    if !kpz_ffi::harden_process() {
        unsafe {
            MessageBoxW(
                null_mut(),
                w!("Could not configure Windows crash reporting. The vault will remain closed."),
                w!("KeePassZero"),
                MB_OK,
            );
        }
        return;
    }
    unsafe {
        SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
    }
    // Before anything is read or written: another start may be the program already.
    let ask = Ask::from_argument(std::env::args_os().nth(1).as_deref());
    if update::under_way() {
        return;
    }
    let Claim::Run(name) = single::claim(&ask) else {
        return;
    };
    // The one before may have ended for an update while this start waited for it.
    if update::under_way() {
        return;
    }
    let hidden = ask == Ask::Stay;
    settings::init(settings::startup_path(
        settings::default_path(),
        settings::legacy_path(),
    ));
    if let Some(store) = hello::Store::standard() {
        store.sweep(hello::now());
    }
    let host = away::Host::create(name.as_deref());
    // Without the icon nobody would find a hidden window.
    let hidden = hidden && host.is_some();
    if hidden {
        if !settings::current().keep_running {
            let _ = settings::update(|s| s.keep_running = true);
        }
    } else {
        crate::autostart::repair();
    }
    let browser = browser_ui::start_at_launch(hidden);
    let Some(window) = Window::create() else {
        unsafe {
            MessageBoxW(
                null_mut(),
                w!("Could not start the Windows interface or monitor session locking."),
                w!("KeePassZero"),
                MB_OK,
            );
        }
        return;
    };
    // SAFETY: dispatch on the thread that owns every window until the last one closes.
    unsafe {
        if hidden {
            away::start_hidden(browser);
        } else {
            ShowWindow(window.root, SW_SHOW);
            window.open.focus();
            window.show_store_guide_if_due();
        }
        let mut windows = vec![window];
        if let Some(note) = settings::take_startup_note()
            && let Some(first) = windows.first_mut()
        {
            first.status.set(note);
        }
        if let Some(path) = ask.path()
            && let Some(first) = windows.first_mut()
        {
            match single::database(&path) {
                Ok(path) => {
                    let recovering = first.is_copy(&path);
                    first.choose_path(path, recovering);
                }
                Err(why) => first.status.set(why),
            }
        } else if settings::current().at_start == settings::AtStart::Reopen {
            let mut more = Vec::new();
            if let Some(first) = windows.first_mut() {
                reopen_databases(first, &mut more);
            }
            windows.append(&mut more);
        }
        if let Some(note) = update::outcome()
            && let Some(first) = windows.first_mut()
        {
            first.status.set(&note);
        }
        update::begin();
        let mut msg = MSG::default();
        let mut click = (0u32, POINT::default());
        // The last press of the mouse was left out, so its release is too.
        let mut dropped = false;
        loop {
            if !step(&mut windows) {
                browser_ui::shutdown();
                update::finish();
                return;
            }
            if GetMessageW(&mut msg, null_mut(), 0, 0) <= 0 {
                SHUTTING_DOWN.set(true);
                browser_ui::shutdown();
                return;
            }
            // Input goes to the window it is for, and only that one stays awake.
            let target = GetAncestor(msg.hwnd, GA_ROOT);
            let target = windows.iter_mut().find(|w| w.root == target);
            let Some(window) = target else {
                TranslateMessage(&msg);
                DispatchMessageW(&msg);
                continue;
            };
            let _scale = theme::scoped(window.root);
            theme::follow_cues(window.root, &msg);
            if matches!(
                msg.message,
                WM_KEYDOWN | WM_LBUTTONDOWN | WM_RBUTTONDOWN | WM_MOUSEWHEEL
            ) {
                window.last = Instant::now();
                modal::touch();
                window.link.touch();
            }
            if msg.message == WM_LBUTTONUP && std::mem::take(&mut dropped) {
                continue;
            }
            if matches!(msg.message, WM_LBUTTONDOWN | WM_LBUTTONDBLCLK) {
                // The release of the last one may have gone to another window.
                dropped = false;
                let (time, at) = std::mem::replace(&mut click, (msg.time, msg.pt));
                let quick = GetDoubleClickTime();
                let near = (at.x - msg.pt.x).abs() < px(8) && (at.y - msg.pt.y).abs() < px(8);
                let turned = window
                    .turned
                    .get()
                    .is_some_and(|t| t.elapsed().as_millis() < u128::from(quick));
                if near && turned && msg.time.wrapping_sub(time) < quick {
                    dropped = true;
                    continue;
                }
            }
            if window.keyboard(&msg) || IsDialogMessageW(window.root, &msg) != 0 {
                continue;
            }
            TranslateMessage(&msg);
            DispatchMessageW(&msg);
        }
    }
}

#[cfg(test)]
mod tests {
    mod chosen;
    use super::*;
    use std::time::Duration;
    use windows_sys::Win32::UI::Controls::EM_SETSEL;

    #[path = "away.rs"]
    mod away_tests;

    const FAVORITES_LINE: usize = 1;

    /// The lines of a list, each on a line of its own.
    fn list_text(list: Control) -> String {
        let count = list.message(LB_GETCOUNT, 0, 0).max(0) as usize;
        let mut lines = Vec::new();
        for i in 0..count {
            let length = list.message(LB_GETTEXTLEN, i, 0).max(0) as usize;
            let mut buffer = vec![0u16; length + 1];
            list.message(LB_GETTEXT, i, buffer.as_mut_ptr() as isize);
            buffer.truncate(length);
            lines.push(String::from_utf16_lossy(&buffer));
        }
        lines.join("\n")
    }

    fn detail_text(window: &Window) -> String {
        list_text(window.details)
    }

    fn enabled(control: Control) -> bool {
        // SAFETY: a query of a control of this thread.
        unsafe { IsWindowEnabled(control.0) != 0 }
    }

    /// Whether a menu item can be chosen, and whether it is ticked.
    fn item(window: &Window, id: usize) -> (bool, bool) {
        // SAFETY: queries of this window's menus.
        let state = window
            .menus
            .all()
            .map(|menu| unsafe { GetMenuState(menu, id as u32, MF_BYCOMMAND) })
            .into_iter()
            .find(|state| *state != u32::MAX);
        assert!(state.is_some(), "a menu has the item");
        let state = state.unwrap_or(MF_GRAYED);
        (state & MF_GRAYED == 0, state & MF_CHECKED != 0)
    }

    /// The words of a menu item, without its shortcut.
    fn item_text(window: &Window, id: usize) -> String {
        let mut text = [0u16; 64];
        for menu in window.menus.all() {
            // SAFETY: a query of this window's menu; the buffer has the length passed.
            let n = unsafe { GetMenuStringW(menu, id as u32, text.as_mut_ptr(), 64, MF_BYCOMMAND) };
            if n > 0 {
                let text = String::from_utf16_lossy(text.get(..n as usize).unwrap_or(&[]));
                return text.split('\t').next().unwrap_or("").replace('&', "");
            }
        }
        String::new()
    }

    /// The one-time code on screen and the seconds it has left; nothing without one.
    fn code_shown(window: &Window) -> String {
        let code = window.panes.view.code.borrow();
        code.as_ref()
            .map_or_else(String::new, |c| format!("{} {}", c.text.as_str(), c.left))
    }

    fn status(window: &Window) -> String {
        window.status.input().map(|t| t.to_string()).unwrap_or_default()
    }

    /// Choose the line of the details list that starts with `label`.
    fn choose_line(window: &mut Window, label: &str) -> Result<(), &'static str> {
        let line = detail_text(window)
            .lines()
            .position(|l| l.starts_with(label))
            .ok_or("no such line")?;
        window.details.message(LB_SETCURSEL, line, 0);
        window.command(DETAILS);
        Ok(())
    }

    /// Add an entry through the save path and leave it chosen.
    fn add_entry(window: &mut Window, fields: &[(&str, &str, bool)]) -> Result<String, Failed> {
        let group = window.folders.first().ok_or("root")?.id.clone();
        window.command(NEW);
        window.editing = Some(Target::New(group));
        let at = |name: &str| FIELDS.iter().position(|f| *f == name);
        for (name, value, protected) in fields {
            if let Some(i) = at(name) {
                type_field(window, i, value)?;
            } else {
                window.custom.push(fields::Custom {
                    name: (*name).into(),
                    value: Some(Zeroizing::new((*value).into())),
                    protected: *protected,
                    from: None,
                });
            }
        }
        window.command(SAVE);
        wait(window)?;
        Ok(window
            .rows
            .get(window.entries.index())
            .ok_or("the new entry is chosen")?
            .id
            .clone())
    }

    #[test]
    fn native_details_show_and_hide_protected_values() -> Result<(), Failed> {
        let dir = scratch()?;
        let mut w = window_on(&dir, "k40_aeskdf10_aes_pw.kdbx", "details.kdbx")?;
        assert!(!item(&w, SHOW).0 && !item(&w, UNDO).0 && !item(&w, OPEN_SITE).0);
        wait(&mut w)?;
        let long = "word ".repeat(60);
        let id = add_entry(
            &mut w,
            &[
                ("Title", "Shown", false),
                ("UserName", "demo", false),
                ("Password", "test-Pa55-value", true),
                ("URL", "https://example.com/{S:Path}", false),
                ("Notes", &format!("first line\nsecond line\n{long}"), false),
                ("Path", "a", false),
                ("Pin", "test-pin-1", true),
            ],
        )?;
        let text = detail_text(&w);
        for line in [
            "Username: demo",
            "Password: ••••••••",
            "Path: a",
            "Pin: ••••••••",
            "Notes: first line",
            "second line",
            "Created: ",
        ] {
            assert!(text.contains(line), "{line}");
        }
        assert!(!text.contains("test-"));
        // A long note takes several lines, and every one of them is the note.
        assert!(text.lines().filter(|l| l.contains("word word")).count() > 2);
        // Show starts on the password, whatever line is chosen, and hides it again.
        choose_line(&mut w, "Username: ")?;
        assert_eq!(item_text(&w, SHOW), "Show password");
        w.command(SHOW);
        assert!(detail_text(&w).contains("Password: test-Pa55-value"));
        assert_eq!(item_text(&w, SHOW), "Hide password");
        w.command(SHOW);
        assert!(!detail_text(&w).contains("test-"));
        // A protected custom field, and a second one hides the first.
        w.command(SHOW);
        choose_line(&mut w, "Pin: ")?;
        assert_eq!(item_text(&w, SHOW), "Show value");
        w.command(SHOW);
        assert!(detail_text(&w).contains("Pin: test-pin-1") && !detail_text(&w).contains("Pa55"));
        w.command(COPY_VALUE);
        assert!(status(&w).starts_with("Pin copied. Clears in"), "{}", status(&w));
        // It stays over a resize, and goes after a while.
        w.layout();
        assert!(detail_text(&w).contains("test-pin-1"));
        if let Some(shown) = w.panes.view.shown.borrow_mut().as_mut() {
            shown.since = Instant::now().checked_sub(REVEAL).ok_or("clock")?;
        }
        w.tick();
        assert!(!detail_text(&w).contains("test-"));
        // Another entry, the editor, a minimized window and a lock hide it too.
        let other = w.rows.iter().position(|r| r.id != id).ok_or("another entry")?;
        let mine = w.rows.iter().position(|r| r.id == id).ok_or("the entry")?;
        let choose = |w: &mut Window, i| {
            w.entries.message(LB_SETCURSEL, i, 0);
            w.command(ENTRY);
        };
        w.command(SHOW);
        assert!(detail_text(&w).contains("test-"));
        choose(&mut w, other);
        assert!(w.panes.view.shown.borrow().is_none());
        choose(&mut w, mine);
        assert!(!detail_text(&w).contains("test-"));
        w.command(SHOW);
        w.command(EDIT);
        assert!(w.panes.view.shown.borrow().is_none() && !item(&w, SHOW).0);
        w.command(SHOW);
        assert!(w.panes.view.shown.borrow().is_none(), "the editor is open");
        w.drop_edit();
        w.command(SHOW);
        assert!(w.panes.view.shown.borrow().is_some());
        // SAFETY: this test's own window, which never takes the focus.
        unsafe { ShowWindow(w.root, SW_SHOWMINNOACTIVE) };
        // At once, also when the window is not to lock then.
        assert!(!detail_text(&w).contains("test-"));
        assert!(w.panes.view.shown.borrow().is_none());
        // SAFETY: as above.
        unsafe { ShowWindow(w.root, SW_HIDE) };
        w.layout();
        w.command(SHOW);
        assert!(w.panes.view.shown.borrow().is_some());
        w.lock();
        assert_locked(&w);
        assert!(!item(&w, SHOW).0 && !item(&w, COPY_SITE).0);
        Ok(())
    }

    #[test]
    fn native_only_a_web_address_opens_and_references_are_followed() -> Result<(), Failed> {
        let dir = scratch()?;
        let mut w = window_on(&dir, "k40_aeskdf10_aes_pw.kdbx", "site.kdbx")?;
        wait(&mut w)?;
        let first = add_entry(
            &mut w,
            &[("Title", "A", false), ("URL", "https://example.com/a", false)],
        )?;
        assert!(item(&w, OPEN_SITE).0);
        w.command(OPEN_SITE);
        assert_eq!(OPENED.take(), ["https://example.com/a"]);
        assert_eq!(status(&w), "Opened in your browser.");
        w.command(COPY_SITE);
        assert!(status(&w).starts_with("Website copied."));
        add_entry(
            &mut w,
            &[
                ("Title", "B", false),
                ("URL", &format!("{{REF:A@I:{}}}", first.to_uppercase()), false),
            ],
        )?;
        w.command(OPEN_SITE);
        assert_eq!(OPENED.take(), ["https://example.com/a"]);
        // One without a scheme opens as https.
        add_entry(&mut w, &[("Title", "D", false), ("URL", "example.com/b", false)])?;
        assert!(item(&w, OPEN_SITE).0);
        w.command(OPEN_SITE);
        assert_eq!(OPENED.take(), ["https://example.com/b"]);
        for address in ["file:///C:/Windows/notepad.exe", "mailto:a@example.com"] {
            add_entry(&mut w, &[("Title", "C", false), ("URL", address, false)])?;
            assert!(!item(&w, OPEN_SITE).0 && item(&w, COPY_SITE).0);
            w.command(OPEN_SITE);
            assert!(OPENED.take().is_empty() && status(&w).starts_with("Cannot open"));
        }
        w.lock();
        w.command(OPEN_SITE);
        assert!(OPENED.take().is_empty());
        Ok(())
    }

    #[test]
    fn native_an_expiry_date_is_set_kept_and_cleared() -> Result<(), Failed> {
        let dir = scratch()?;
        let mut w = window_on(&dir, "k40_aeskdf10_aes_pw.kdbx", "expiry.kdbx")?;
        wait(&mut w)?;
        let id = add_entry(&mut w, &[("Title", "Expiring", false)])?;
        assert!(!detail_text(&w).contains("Expire"));
        let stored = |w: &Window| -> Result<Option<i64>, Failed> {
            Ok(w.vault.as_ref().ok_or("vault")?.entry(id.clone())?.expires_at)
        };
        let soon = unix_now() / 60 * 60 + 3 * 86_400;
        for (at, word) in [(soon, "Expires: "), (soon - 9 * 86_400, "Expired: ")] {
            w.command(EDIT);
            assert!(w.date_box().show(Some(at), 0));
            w.command(SAVE);
            wait(&mut w)?;
            assert_eq!(stored(&w)?, Some(at));
            assert!(detail_text(&w).contains(&format!("{word}{}", localtime::text(at))));
            // The list of such entries has it, whatever the search box holds.
            w.groups.message(LB_SETCURSEL, 4, 0);
            w.command(GROUP);
            assert!(w.rows.iter().any(|r| r.id == id));
        }
        // An untouched date is no change, and another edit leaves it alone.
        w.command(EDIT);
        w.command(SAVE);
        assert!(w.writing.is_none() && status(&w) == "No changes to save.");
        type_field(&w, 1, "someone")?;
        w.command(SAVE);
        wait(&mut w)?;
        assert_eq!(stored(&w)?, Some(soon - 9 * 86_400));
        w.command(EDIT);
        assert!(w.date_box().show(None, soon));
        assert!(w.date_box().chosen().is_none());
        w.command(SAVE);
        wait(&mut w)?;
        assert_eq!(stored(&w)?, None);
        assert!(!detail_text(&w).contains("Expire"));
        assert_eq!(w.rows.get(w.entries.index()).map(|r| &r.id), Some(&id));
        // The dates of the editor do not stay behind in the next one.
        w.command(NEW);
        assert!(w.date_box().chosen().is_none());
        w.lock();
        assert_locked(&w);
        Ok(())
    }

    #[test]
    fn native_undo_and_redo_are_saved_and_refused_when_the_file_changed() -> Result<(), Failed> {
        let dir = scratch()?;
        let mut w = window_on(&dir, "k40_aeskdf10_aes_pw.kdbx", "undo.kdbx")?;
        wait(&mut w)?;
        let path = w.path.clone().ok_or("path")?;
        let titles = || -> Result<Vec<String>, Failed> {
            let vault = reopen(&path)?;
            let rows = vault.entries(String::new(), kpz_ffi::SearchOptions::default())?;
            Ok(rows.into_iter().filter_map(|r| r.title).collect())
        };
        let has = |title: &str| titles().map(|t| t.iter().any(|x| x == title));
        assert!(!item(&w, UNDO).0 && !item(&w, REDO).0);
        w.command(UNDO);
        assert!(w.writing.is_none() && status(&w) == "There is nothing to undo.");
        let entries = w.rows.len();
        add_entry(&mut w, &[("Title", "Undo me", false), ("UserName", "u", false)])?;
        assert!(has("Undo me")? && item(&w, UNDO).0 && !item(&w, REDO).0);
        // One save is one step: the entry goes with its fields.
        w.command(UNDO);
        assert!(!item(&w, UNDO).0, "off while it saves");
        wait(&mut w)?;
        assert!(status(&w).starts_with(UNDONE), "{}", status(&w));
        assert!(!has("Undo me")? && w.rows.len() == entries);
        assert!(!item(&w, UNDO).0 && item(&w, REDO).0);
        w.command(REDO);
        wait(&mut w)?;
        assert!(status(&w).starts_with(REDONE) && has("Undo me")?);
        assert!(item(&w, UNDO).0 && !item(&w, REDO).0);
        // Another program saves the file: nothing is undone, nothing is left behind, and the
        // window goes on to read the file.
        let other = reopen(&path)?;
        let group = other.info()?.root_group_id;
        other.apply(kpz_ffi::Command::AddEntry { group_id: group }, unix_now())?;
        let bytes = other.save(kpz_ffi::SaveOptions::default(), None)?;
        std::fs::write(&path, bytes)?;
        let before = std::fs::read(&path)?;
        w.command(UNDO);
        wait(&mut w)?;
        assert_eq!(status(&w), saving::NOT_UNDONE);
        assert!(w.vault.is_some() && std::fs::read(&path)? == before);
        let kept = std::fs::read_dir(dir.0.join("backups-undo.kdbx"))?
            .flatten()
            .any(|f| f.file_name().to_string_lossy().starts_with("pending-"));
        assert!(!kept && has("Undo me")?);
        tick_for(&mut w, 30, |w| {
            w.writing.is_none() && status(w).len() > saving::NOT_UNDONE.len()
        })?;
        assert!(status(&w).starts_with(saving::NOT_UNDONE) && w.watch.is_some());
        assert!(
            w.rows
                .iter()
                .any(|r| r.title.is_none() || r.title.as_deref() == Some(""))
        );
        assert!(!item(&w, UNDO).0, "the merge starts afresh");
        w.lock();
        assert!(!item(&w, UNDO).0);
        Ok(())
    }

    #[test]
    fn native_entries_sort_and_the_lists_and_tags_pick() -> Result<(), Failed> {
        let dir = scratch()?;
        let mut w = window_on(&dir, "k40_aeskdf10_aes_pw.kdbx", "lists.kdbx")?;
        wait(&mut w)?;
        for (title, user) in [("Zed", "amy"), ("Éva", "bob"), ("eve", "Carl")] {
            w.command(NEW);
            type_field(&w, 0, title)?;
            type_field(&w, 1, user)?;
            w.tags.set(if title == "Zed" { "Sort; bank" } else { "Sort" });
            w.command(SAVE);
            wait(&mut w)?;
        }
        let tag = |w: &Window, name: &str| {
            w.tag_lines
                .iter()
                .position(|t| t == name)
                .map(|i| i + FIRST_GROUP + w.folders.len())
                .ok_or("tag")
        };
        assert!(list_text(w.groups).contains("Tag: Sort"));
        let line = tag(&w, "Sort")?;
        w.groups.message(LB_SETCURSEL, line, 0);
        w.command(GROUP);
        let order = |w: &Window| list_text(w.entries).replace("   •   ", "/");
        assert_eq!(order(&w), "Éva/bob\neve/Carl\nZed/amy");
        assert!(item(&w, SORT).1 && !item(&w, SORT + 1).1);
        // The chosen entry stays chosen when the order changes.
        w.entries.message(LB_SETCURSEL, 2, 0);
        w.command(SORT + 1);
        assert_eq!(order(&w), "Zed/amy\nÉva/bob\neve/Carl");
        assert_eq!(w.entries.index(), 0);
        w.command(SORT_REVERSED);
        assert_eq!(order(&w), "eve/Carl\nÉva/bob\nZed/amy");
        assert!(item(&w, SORT + 1).1 && item(&w, SORT_REVERSED).1);
        assert!(settings::current().sort == Sort::User && settings::current().sort_reversed);
        w.command(SORT);
        assert!(!settings::current().sort_reversed && order(&w).starts_with("Éva"));
        // A new entry with such a list chosen is shown where it was saved.
        let id = add_entry(&mut w, &[("Title", "Elsewhere", false)])?;
        assert_eq!(
            w.place(),
            Place::Group(w.folders.first().ok_or("root")?.id.clone())
        );
        // Codes and passkeys: the fixture's lists, and nothing in the recycle bin.
        for (line, place) in [(2, Place::Codes), (3, Place::Passkeys)] {
            w.groups.message(LB_SETCURSEL, line, 0);
            w.command(GROUP);
            assert_eq!(w.place(), place);
            assert!(
                w.rows
                    .iter()
                    .all(|r| if line == 2 { r.has_otp } else { r.has_passkey })
            );
        }
        // From the recycle bin the move command is a restore.
        w.save_structure(Change::DeleteEntry { id: id.clone() }, "Deleted.", false)?;
        wait(&mut w)?;
        let bin = w.folders.iter().position(|g| g.is_recycle_bin).ok_or("bin")?;
        w.groups.message(LB_SETCURSEL, bin + FIRST_GROUP, 0);
        w.command(GROUP);
        assert_eq!(item_text(&w, MOVE_ENTRY), "Restore…");
        assert!(w.head.get() == Head::Binned && enabled(w.restore));
        let answer = std::thread::spawn(|| {
            let list = dialog::wait_open("Restore entry").unwrap_or(null_mut());
            // SAFETY: messages to a dialog of this process.
            unsafe {
                SendMessageW(GetDlgItem(list, 1002), LB_SETCURSEL, 0, 0);
                PostMessageW(list, WM_COMMAND, IDOK as usize, 0) != 0
            }
        });
        w.command(MOVE_ENTRY);
        assert!(answer.join().unwrap_or(false));
        wait(&mut w)?;
        assert!(status(&w).starts_with("Entry restored."), "{}", status(&w));
        assert!(!w.vault.as_ref().ok_or("vault")?.entry(id)?.in_recycle_bin);
        Ok(())
    }

    /// Wait for the dialog `title`, then run `act` on it from another thread.
    #[test]
    fn native_places_are_counted_and_the_entries_make_a_table() -> Result<(), Failed> {
        let dir = scratch()?;
        let mut w = window_on(&dir, "k40_aeskdf10_aes_pw.kdbx", "table.kdbx")?;
        wait(&mut w)?;
        add_entry(&mut w, &[("Title", "Counted", false)])?;
        w.command(FAVORITE);
        wait(&mut w)?;
        let places = list_text(w.groups);
        assert!(places.contains("Favorites, 1\n"), "{places}");
        let all = format!("All entries, {}\n", w.rows.len());
        assert!(places.starts_with(&all), "{places}");
        // Wide enough: the entries are a table with a head for every column.
        // SAFETY: resizes a window of this thread.
        unsafe {
            SetWindowPos(
                w.root,
                null_mut(),
                0,
                0,
                px(1240),
                px(800),
                SWP_NOMOVE | SWP_NOZORDER,
            )
        };
        assert!(!w.panes.table.get() && item(&w, VIEW_LIST).1);
        w.command(VIEW_TABLE);
        assert!(w.panes.table.get() && item(&w, VIEW_TABLE).1 && settings::current().table);
        let height = |w: &Window| w.entries.message(LB_GETITEMHEIGHT, 0, 0) as i32;
        assert_eq!(height(&w), px(panes::ROW));
        let head = |w: &Window, i: usize| {
            let text = w.columns.get(i).and_then(|c| c.input());
            text.map(|t| t.to_string()).unwrap_or_default()
        };
        assert_eq!(head(&w, 0), "Title, sorted ascending");
        assert_eq!(head(&w, 3), "Changed");
        w.command(COLUMN);
        assert!(settings::current().sort_reversed);
        assert_eq!(head(&w, 0), "Title, sorted descending");
        w.command(COLUMN + 3);
        assert!(settings::current().sort == Sort::Changed && !settings::current().sort_reversed);
        assert_eq!(head(&w, 3), "Changed, sorted descending");
        // Too narrow for columns: a list again, and the choice is kept.
        // SAFETY: as above.
        unsafe {
            SetWindowPos(
                w.root,
                null_mut(),
                0,
                0,
                px(800),
                px(700),
                SWP_NOMOVE | SWP_NOZORDER,
            )
        };
        w.layout();
        assert!(!w.panes.table.get() && settings::current().table);
        assert_eq!(height(&w), px(panes::ENTRY));
        w.command(VIEW_LIST);
        assert!(!settings::current().table);
        // Chosen while there is no room: a word instead of nothing.
        w.command(VIEW_TABLE);
        assert!(settings::current().table && status(&w) == TABLE_WAITS);
        w.command(VIEW_LIST);
        assert!(!settings::current().table);
        Ok(())
    }

    /// A move to a display with another scale: fonts, line heights and places follow.
    #[test]
    #[allow(clippy::indexing_slicing)]
    fn native_a_window_follows_the_scale_of_its_display() -> Result<(), Failed> {
        let dir = scratch()?;
        let mut windows = vec![window_on(&dir, "k40_aeskdf10_aes_pw.kdbx", "scale.kdbx")?];
        wait_all(&mut windows)?;
        let check_icons = |w: &Window| {
            for (kind, metric) in [(ICON_SMALL, SM_CXSMICON), (ICON_BIG, SM_CXICON)] {
                // SAFETY: query this window's borrowed icon and free only the bitmap copies.
                unsafe {
                    let icon = SendMessageW(w.root, WM_GETICON, kind as usize, 0) as HICON;
                    let mut info = ICONINFO::default();
                    assert_ne!(GetIconInfo(icon, &mut info), 0);
                    let mut bitmap = BITMAP::default();
                    let read = GetObjectW(
                        info.hbmColor,
                        size_of::<BITMAP>() as i32,
                        (&raw mut bitmap).cast(),
                    );
                    DeleteObject(info.hbmColor);
                    DeleteObject(info.hbmMask);
                    assert_ne!(read, 0);
                    let side = GetSystemMetricsForDpi(metric, w.scale as u32);
                    assert_eq!((bitmap.bmWidth, bitmap.bmHeight), (side, side));
                }
            }
        };
        check_icons(&windows[0]);
        let before = windows[0].scale;
        let (other, line) = (before * 2, windows[0].entries.message(LB_GETITEMHEIGHT, 0, 0));
        let font = |w: &Window| w.find.message(WM_GETFONT, 0, 0);
        let (small, place) = (
            font(&windows[0]),
            windows[0].groups.message(LB_GETITEMHEIGHT, 0, 0),
        );
        let mut to = RECT::default();
        // SAFETY: the message as Windows sends it, to a window of this thread.
        unsafe {
            GetWindowRect(windows[0].root, &mut to);
            let dpi = other as usize | (other as usize) << 16;
            SendMessageW(windows[0].root, WM_DPICHANGED, dpi, (&raw const to) as isize);
        }
        step_in_place(&mut windows)?;
        let w = &windows[0];
        assert_eq!(w.scale, other);
        check_icons(w);
        assert!(font(w) != small, "a font of the new size");
        assert_eq!(w.entries.message(LB_GETITEMHEIGHT, 0, 0), line * 2);
        assert_eq!(w.groups.message(LB_GETITEMHEIGHT, 0, 0), place * 2);
        theme::use_scale(before);
        Ok(())
    }

    fn drive(title: &'static str, act: impl FnOnce(HWND) + Send + 'static) -> std::thread::JoinHandle<bool> {
        std::thread::spawn(move || dialog::wait_open(title).map(act).is_some())
    }

    #[test]
    fn native_an_unusual_unlock_cost_is_asked_about_and_the_password_kept_only_for_a_yes()
    -> Result<(), Failed> {
        const TITLE: &str = "Unusual unlock cost";
        let _one = session::COST.lock().unwrap_or_else(|e| e.into_inner());
        let dir = scratch()?;
        let path = dir.0.join("cost.kdbx");
        let plain = std::fs::read(fixture("k40_aeskdf10_aes_pw.kdbx"))?;
        let costly = |rounds| session::with_rounds(&plain, rounds).ok_or("rounds");
        let press = |button: i32| {
            move |dialog: HWND| {
                // SAFETY: a message to a dialog of this process.
                unsafe { PostMessageW(dialog, WM_COMMAND, button as usize, 0) };
            }
        };
        let mut w = Window::create().ok_or("no Windows desktop")?;
        w.backups = Some(dir.0.join("backups"));
        let unlock = |w: &mut Window| {
            w.pass.set("demopass");
            w.command(UNLOCK);
            assert!(w.attempt.is_some());
        };
        // No: nothing is unlocked and nothing is kept.
        std::fs::write(&path, costly(300_000_011)?)?;
        w.choose_path(path.clone(), false);
        unlock(&mut w);
        let driver = drive(TITLE, press(IDNO));
        wait(&mut w)?;
        assert!(driver.join().unwrap_or(false));
        assert!(w.vault.is_none() && w.attempt.is_none());
        assert_eq!(status(&w), "The database was not unlocked.");
        // Yes: the same unlock runs again with the password typed before, also for a recovery
        // copy. The file is made cheap meanwhile, so that it opens.
        for (rounds, recovering) in [(300_000_011, false), (300_000_012, true)] {
            std::fs::write(&path, costly(rounds)?)?;
            w.choose_path(path.clone(), recovering);
            unlock(&mut w);
            let (file, bytes, yes) = (path.clone(), plain.clone(), press(IDYES));
            let driver = drive(TITLE, move |dialog| {
                if std::fs::write(file, bytes).is_ok() {
                    yes(dialog);
                }
            });
            wait(&mut w)?;
            assert!(driver.join().unwrap_or(false));
            assert!(w.vault.is_some() && w.attempt.is_none());
            w.lock();
            assert_locked(&w);
        }
        // Yes, then Cancel while the key derivation runs.
        std::fs::write(&path, costly(300_000_013)?)?;
        w.choose_path(path.clone(), false);
        unlock(&mut w);
        let driver = drive(TITLE, press(IDYES));
        while !driver.is_finished() {
            w.tick();
            std::thread::sleep(Duration::from_millis(10));
        }
        assert!(driver.join().unwrap_or(false));
        assert!(w.pending.is_some() && w.attempt.is_some());
        w.command(CANCEL);
        assert!(w.pending.is_none() && w.attempt.is_none());
        // A session lock answers No.
        std::fs::write(&path, costly(300_000_014)?)?;
        unlock(&mut w);
        let driver = lock_session_when_open(TITLE, w.root as isize);
        wait(&mut w)?;
        assert!(driver.join().unwrap_or(false));
        assert!(w.vault.is_none() && w.attempt.is_none());
        modal::clear();
        Ok(())
    }

    #[test]
    fn native_a_search_covers_the_database_and_a_group_shows_its_own_entries() -> Result<(), Failed> {
        let dir = scratch()?;
        let mut w = window_on(&dir, "k40_aeskdf10_aes_pw.kdbx", "search.kdbx")?;
        wait(&mut w)?;
        let top = add_entry(&mut w, &[("Title", "Findme top", false)])?;
        let gone = add_entry(&mut w, &[("Title", "Findme gone", false)])?;
        let root = w.folders.first().ok_or("root")?.id.clone();
        let vault = w.vault.clone().ok_or("vault")?;
        for command in [
            kpz_ffi::Command::AddGroup {
                parent_id: root,
                name: "Below".into(),
            },
            kpz_ffi::Command::DeleteEntry { entry_id: gone },
        ] {
            vault.apply(command, unix_now())?;
        }
        assert!(w.reload_groups());
        let titles = |w: &Window| {
            let mut titles: Vec<_> = w.rows.iter().filter_map(|r| r.title.clone()).collect();
            titles.sort();
            titles
        };
        let choose = |w: &mut Window, place: &Place| -> Result<(), Failed> {
            let line = place.line(&w.folders, &w.tag_lines).ok_or("line")?;
            w.groups.message(LB_SETCURSEL, line, 0);
            w.command(GROUP);
            Ok(())
        };
        let search = |w: &mut Window, text: &str| {
            w.find.set(text);
            w.command(FIND);
        };
        let group = |w: &Window, of: &dyn Fn(&GroupInfo) -> bool| {
            w.folders
                .iter()
                .find(|g| of(g))
                .map(|g| Place::Group(g.id.clone()))
                .ok_or("group")
        };
        let below = group(&w, &|g| g.name == "Below")?;
        let bin = group(&w, &|g| g.is_recycle_bin)?;
        // Only its own entries, and the search finds what is elsewhere.
        let root = group(&w, &|g| g.depth == 0)?;
        choose(&mut w, &root)?;
        assert!(w.rows.iter().any(|r| r.id == top));
        for place in [Place::All, Place::Favorites, Place::Codes, below] {
            choose(&mut w, &place)?;
            let before = titles(&w);
            assert!(place == Place::All || before.is_empty());
            search(&mut w, " findme ");
            assert_eq!(titles(&w), ["Findme top"]);
            assert!(status(&w).starts_with("1 entry found in the whole database"));
            search(&mut w, "");
            assert_eq!(titles(&w), before);
            assert!(w.place() == place && !status(&w).contains("found"));
        }
        choose(&mut w, &bin)?;
        assert_eq!(titles(&w), ["Findme gone"]);
        search(&mut w, "findme");
        assert_eq!(titles(&w), ["Findme gone"]);
        assert!(status(&w).contains("found in the recycle bin"));
        w.lock();
        Ok(())
    }

    #[test]
    fn native_the_password_of_an_earlier_version_is_shown_and_copied_and_goes_on_lock() -> Result<(), Failed>
    {
        let _turn = clipboard::tests::turn();
        use oldpass::tests::{REVEAL, press, texts};
        /// Choose line `at` in the history list whose first line contains `first`.
        fn choose(first: &str, at: usize) -> bool {
            let start = Instant::now();
            while start.elapsed() < Duration::from_secs(30) {
                let Some(dialog) = dialog::wait_open("Entry history") else {
                    return false;
                };
                let mut line = [0u16; 512];
                // SAFETY: messages to a dialog of this process; the buffer holds these lines.
                unsafe {
                    let list = GetDlgItem(dialog, 1002);
                    let got = SendMessageW(list, LB_GETTEXT, 0, line.as_mut_ptr() as isize);
                    let text = String::from_utf16_lossy(line.get(..got.max(0) as usize).unwrap_or(&[]));
                    if text.contains(first) {
                        SendMessageW(list, LB_SETCURSEL, at, 0);
                        return PostMessageW(dialog, WM_COMMAND, IDOK as usize, 0) != 0;
                    }
                }
                std::thread::sleep(Duration::from_millis(20));
            }
            false
        }
        let dir = scratch()?;
        let mut w = window_on(&dir, "k40_aeskdf10_aes_pw.kdbx", "oldpass.kdbx")?;
        wait(&mut w)?;
        add_entry(
            &mut w,
            &[("Title", "Old", false), ("Password", "made-up & first", true)],
        )?;
        // History is kept per second.
        std::thread::sleep(Duration::from_millis(1100));
        w.command(EDIT);
        type_field(&w, 3, "made-up second")?;
        w.command(SAVE);
        wait(&mut w)?;
        let root = w.root as isize;
        let driver = std::thread::spawn(move || {
            if !choose("Old", 0) || !choose("Compare", 1) {
                return false;
            }
            let Some(dialog) = dialog::wait_open(oldpass::TITLE) else {
                return false;
            };
            let hidden = texts(dialog);
            press(dialog, REVEAL);
            let shown = texts(dialog);
            press(dialog, REVEAL);
            let again = texts(dialog);
            press(dialog, IDOK);
            let copied = texts(dialog);
            press(dialog, REVEAL);
            // The session lock closes the dialog and the ones before it.
            // SAFETY: a sent message to a window of this process.
            unsafe { SendMessageW(root as HWND, WM_WTSSESSION_CHANGE, WTS_SESSION_LOCK as usize, 0) };
            let [value, _] = shown;
            hidden == [details::DOTS, ""]
                && value == "made-up & first"
                && again == hidden
                && copied.iter().any(|t| t.starts_with("Copied. Clears in"))
        });
        w.command(HISTORY);
        assert!(driver.join().unwrap_or(false));
        assert!(w.clipboard.holds() && w.clipboard.needs_database());
        let mut windows = vec![w];
        assert!(step(&mut windows));
        let mut w = windows.pop().ok_or("window")?;
        assert_locked(&w);
        assert!(!w.clipboard.holds());
        // A shown password goes by itself after its time.
        let driver = drive(oldpass::TITLE, |dialog| {
            press(dialog, REVEAL);
            let start = Instant::now();
            while texts(dialog) != [details::DOTS, ""] && start.elapsed() < Duration::from_secs(10) {
                std::thread::sleep(Duration::from_millis(20));
            }
            assert!(texts(dialog) == [details::DOTS, ""]);
            press(dialog, IDCANCEL);
        });
        let text = Zeroizing::new("made-up".to_owned());
        oldpass::run(w.root, text, Duration::ZERO, &mut w.clipboard);
        assert!(driver.join().unwrap_or(false));
        Ok(())
    }

    #[test]
    fn native_the_generator_opens_without_a_database_and_copies() -> Result<(), Failed> {
        let _turn = clipboard::tests::turn();
        /// Press Copy (or copy from the box) and close; whether the dialog said so.
        fn copy(dialog: HWND, from_box: bool) {
            let mut line = [0u16; 128];
            // SAFETY: messages to a dialog of this process; the buffer holds the line.
            let said = unsafe {
                if from_box {
                    SendMessageW(GetDlgItem(dialog, 1114), WM_COPY, 0, 0);
                } else {
                    SendMessageW(dialog, WM_COMMAND, IDOK as usize, 0);
                }
                let info = GetDlgItem(dialog, 1115);
                let got = SendMessageW(info, WM_GETTEXT, line.len(), line.as_mut_ptr() as isize);
                String::from_utf16_lossy(line.get(..got.max(0) as usize).unwrap_or(&[]))
            };
            // SAFETY: as above.
            unsafe { PostMessageW(dialog, WM_COMMAND, IDCANCEL as usize, 0) };
            assert!(said.starts_with("Copied. Clears in"));
        }
        let mut w = Window::create().ok_or("no Windows desktop")?;
        assert!(item(&w, GENERATOR).0);
        for from_box in [false, true] {
            let driver = drive(genbox::TITLE, move |dialog| copy(dialog, from_box));
            w.command(GENERATOR);
            assert!(driver.join().unwrap_or(false));
            // It stays although no database is open, and a lock takes it.
            w.tick();
            assert!(w.clipboard.holds());
            w.command(LOCK);
            assert!(!w.clipboard.holds());
        }
        let dir = scratch()?;
        let mut w = window_on(&dir, "k40_aeskdf10_aes_pw.kdbx", "generator.kdbx")?;
        wait(&mut w)?;
        let driver = lock_session_when_open(genbox::TITLE, w.root as isize);
        w.command(GENERATOR);
        assert!(driver.join().unwrap_or(false));
        let mut windows = vec![w];
        assert!(step(&mut windows));
        assert_locked(windows.first().ok_or("window")?);
        Ok(())
    }

    #[test]
    fn native_the_search_looks_in_hidden_fields_only_when_asked() -> Result<(), Failed> {
        let dir = scratch()?;
        let mut w = window_on(&dir, "k40_aeskdf10_aes_pw.kdbx", "hidden.kdbx")?;
        wait(&mut w)?;
        let id = w.rows.first().ok_or("fixture entry")?.id.clone();
        let vault = w.vault.clone().ok_or("unlocked")?;
        vault.apply(
            kpz_ffi::Command::EditEntry {
                entry_id: id,
                changes: vec![EntryEdit::SetField {
                    name: "Recovery".into(),
                    value: kpz_ffi::SecretString::new("qzx-hidden".into()),
                    protect: Some(true),
                }],
            },
            unix_now(),
        )?;
        w.find.set("qzx-hidden");
        w.refresh();
        assert!(w.rows.is_empty());
        let _ = settings::update(|s| s.search_hidden = true);
        w.refresh();
        let found = w.rows.len();
        let _ = settings::update(|s| s.search_hidden = false);
        assert_eq!(found, 1);
        Ok(())
    }

    #[test]
    fn native_every_button_and_menu_item_does_something() -> Result<(), Failed> {
        fn menu_ids(menu: HMENU, ids: &mut Vec<usize>) {
            // SAFETY: queries of a menu of this thread.
            unsafe {
                for at in 0..GetMenuItemCount(menu) {
                    let sub = GetSubMenu(menu, at);
                    if !sub.is_null() {
                        menu_ids(sub, ids);
                    } else if GetMenuState(menu, at as u32, MF_BYPOSITION) & MF_SEPARATOR == 0 {
                        ids.push(GetMenuItemID(menu, at) as usize);
                    }
                }
            }
        }
        edition::with_edition(true, || {
            let w = Window::create().ok_or("no Windows desktop")?;
            let mut sent = Vec::new();
            // SAFETY: queries of this window's menu and children.
            unsafe {
                for menu in w.menus.all() {
                    menu_ids(menu, &mut sent);
                }
                assert!(sent.contains(&STORE_GUIDE) && sent.contains(&UNDO) && sent.contains(&SORT_REVERSED));
                let mut sent: Vec<(usize, HWND)> = sent.into_iter().map(|id| (id, null_mut())).collect();
                let menus = sent.len();
                let mut child = GetWindow(w.root, GW_CHILD);
                while !child.is_null() {
                    let mut class = [0u16; 32];
                    let got = GetClassNameW(child, class.as_mut_ptr(), class.len() as i32);
                    let class = String::from_utf16_lossy(class.get(..got as usize).unwrap_or(&[]));
                    if class.eq_ignore_ascii_case("BUTTON") {
                        sent.push((GetDlgCtrlID(child) as usize, child));
                    }
                    child = GetWindow(child, GW_HWNDNEXT);
                }
                assert!(sent.len() > menus + 25, "the buttons were found");
                for (id, control) in sent {
                    QUEUE.with_borrow_mut(VecDeque::clear);
                    SendMessageW(w.root, WM_COMMAND, id, control as isize);
                    let queued = QUEUE.with_borrow_mut(VecDeque::pop_front).map(|e| e.action);
                    assert!(
                        match queued {
                            Some(Action::Command(got)) => got == id,
                            Some(Action::Close) => id == CLOSE_WINDOW,
                            _ => false,
                        },
                        "button or menu item {id} does nothing"
                    );
                }
            }
            Ok(())
        })
    }

    #[test]
    fn native_a_dialog_the_idle_time_closed_does_not_put_the_lock_off() -> Result<(), Failed> {
        const SHORT: Duration = Duration::from_millis(700);
        let dir = scratch()?;
        let mut w = window_on(&dir, "k40_aeskdf10_aes_pw.kdbx", "idle.kdbx")?;
        wait(&mut w)?;
        let entry = add_entry(&mut w, &[("Title", "Idle", false)])?;
        std::thread::sleep(Duration::from_millis(1100));
        w.command(EDIT);
        type_field(&w, 1, "someone")?;
        w.command(SAVE);
        wait(&mut w)?;
        w.groups.message(LB_SETCURSEL, FIRST_GROUP, 0);
        w.command(GROUP);
        for id in [
            NEW_DB, SETTINGS, GENERATOR, DATABASE, NEW_GROUP, CODE_SETUP, READ_QR, HISTORY,
        ] {
            // Other tests drive these same dialogs by title. Take their turn
            // before starting the timer so nobody answers the idle dialog.
            let _database = (id == NEW_DB).then(crate::dialog::new_database_turn);
            let _clipboard = matches!(id, GENERATOR | HISTORY).then(clipboard::tests::turn);
            let _codes = matches!(id, CODE_SETUP | READ_QR)
                .then(|| CODE_LIST.lock().unwrap_or_else(|e| e.into_inner()));
            let row = w.rows.iter().position(|r| r.id == entry).ok_or("entry")?;
            w.entries.message(LB_SETCURSEL, row, 0);
            w.command(ENTRY);
            session::SHORT_IDLE.set(Some(SHORT));
            modal::touch();
            w.last = Instant::now();
            let started = Instant::now();
            // Nobody answers it.
            w.command(id);
            assert!(
                started.elapsed() < Duration::from_secs(5),
                "one dialog, not the next too: {id}"
            );
            assert!(started.elapsed() >= SHORT, "{id} opened a dialog");
            assert!(
                session::expired(w.last, Instant::now(), SHORT),
                "{id} counts as input"
            );
            // As the main loop does after the lock.
            session::SHORT_IDLE.set(None);
            modal::clear();
        }
        // The tick that waited behind the dialog locks.
        session::SHORT_IDLE.set(Some(SHORT));
        w.last = Instant::now();
        w.command(NEW_GROUP);
        let mut windows = vec![w];
        assert!(step(&mut windows));
        session::SHORT_IDLE.set(None);
        let mut w = windows.pop().ok_or("window")?;
        assert_locked(&w);
        assert!(!modal::lock_requested());
        // An answered dialog is input.
        let before = Instant::now()
            .checked_sub(Duration::from_secs(60))
            .ok_or("clock")?;
        w.last = before;
        let _alone = crate::dialog::new_database_turn();
        let driver = drive("New database", |dialog| {
            // SAFETY: a message to a dialog of this process.
            unsafe { PostMessageW(dialog, WM_COMMAND, IDCANCEL as usize, 0) };
        });
        w.command(NEW_DB);
        assert!(driver.join().unwrap_or(false));
        assert!(w.last.elapsed() < Duration::from_secs(30));
        Ok(())
    }

    #[test]
    fn native_shown_values_and_copies_go_on_time_behind_an_open_dialog() -> Result<(), Failed> {
        let _turn = clipboard::tests::turn();
        let dir = scratch()?;
        let mut windows = Vec::new();
        for name in ["behind-a.kdbx", "behind-b.kdbx"] {
            let mut w = window_on(&dir, "k40_aeskdf10_aes_pw.kdbx", name)?;
            wait(&mut w)?;
            add_entry(
                &mut w,
                &[("Title", "Behind", false), ("Password", "test-behind", true)],
            )?;
            w.command(SHOW);
            assert!(detail_text(&w).contains("test-behind"));
            windows.push(w);
        }
        let first = windows.first_mut().ok_or("window")?;
        first.command(PASSWORD);
        assert!(first.clipboard.holds() && clipboard::tests::waits());
        for w in &windows {
            if let Some(shown) = w.panes.view.shown.borrow_mut().as_mut() {
                shown.since = Instant::now().checked_sub(REVEAL).ok_or("clock")?;
            }
        }
        clipboard::tests::age_last();
        let lists: Vec<isize> = windows.iter().map(|w| w.details.0 as isize).collect();
        let driver = drive("Behind this box", move |dialog| {
            let hidden = || {
                lists
                    .iter()
                    .all(|list| !list_text(Control(*list as HWND)).contains("test-behind"))
            };
            let start = Instant::now();
            while !hidden() && start.elapsed() < Duration::from_secs(10) {
                std::thread::sleep(Duration::from_millis(20));
            }
            // Also some time for the clipboard, which another program may hold for a moment.
            std::thread::sleep(Duration::from_millis(1000));
            let done = hidden();
            // SAFETY: a message to a dialog of this process.
            unsafe { PostMessageW(dialog, WM_CLOSE, 0, 0) };
            assert!(done);
        });
        let first = windows.first().ok_or("window")?;
        modal::message_box(first.root, w!("Wait"), w!("Behind this box"), MB_OK, IDOK);
        assert!(driver.join().unwrap_or(false), "hidden while the box was open");
        assert!(!clipboard::tests::waits());
        assert!(windows.iter().all(|w| w.panes.view.shown.borrow().is_none()));
        assert!(step(&mut windows));
        for w in &mut windows {
            assert!(w.vault.is_some() && !w.panes.view.hidden.get());
            assert_eq!(item_text(w, SHOW), "Show password");
            // The same line is still chosen, and it can be shown again.
            w.command(SHOW);
            assert!(detail_text(w).contains("Password: test-behind"));
        }
        Ok(())
    }

    #[test]
    fn native_the_key_file_in_use_is_known_after_an_unlock_and_a_key_change() -> Result<(), Failed> {
        use newdb::KeyFileInUse;
        let dir = scratch()?;
        let mut w = window_on(&dir, "k40_aeskdf10_aes_pw.kdbx", "keyfile.kdbx")?;
        wait(&mut w)?;
        assert_eq!(w.key_in_file, KeyFileInUse::None);
        let file = dir.0.join("in-use.keyx");
        let request = |key| newdb::KeyRequest {
            password: Some(SecretBytes::new(b"made-up".to_vec())),
            key,
        };
        w.change_key(
            request(newdb::KeyChoice::Create(file.clone())),
            newdb::HwPlan::Nothing,
            false,
        )?;
        wait(&mut w)?;
        let used = KeyFileInUse::File(file.clone());
        assert_eq!(w.key_in_file, used);
        w.lock();
        // Chosen or taken away on the unlock screen, it is known again only by an unlock.
        w.pass.set("made-up");
        w.command(UNLOCK);
        wait(&mut w)?;
        assert!(w.vault.is_some());
        assert_eq!(w.key_in_file, used);
        w.change_key(request(newdb::KeyChoice::None), newdb::HwPlan::Nothing, false)?;
        wait(&mut w)?;
        assert_eq!(w.key_in_file, KeyFileInUse::None);
        w.lock();
        let other = dir.0.join("other.kdbx");
        std::fs::copy(fixture("k40_aeskdf10_aes_pw.kdbx"), &other)?;
        w.choose_path(other, false);
        assert_eq!(w.key_in_file, KeyFileInUse::Unknown);
        Ok(())
    }

    fn has_store_item(window: &Window) -> bool {
        // SAFETY: the window and its menu belong to this thread.
        unsafe { GetMenuState(window.menus.main, STORE_GUIDE as u32, MF_BYCOMMAND) != u32::MAX }
    }

    #[test]
    fn native_open_databases_are_recorded_only_for_reopen_and_the_last_window_stays()
    -> Result<(), &'static str> {
        let path = std::env::temp_dir().join("kpz-w2-reopen-probe.kdbx");
        let recorded = || {
            settings::current()
                .reopen
                .iter()
                .any(|p| std::path::Path::new(p) == path)
        };
        let _ = settings::update(|s| s.set_at_start(settings::AtStart::Recent));
        let mut first = Window::create().ok_or("no Windows desktop")?;
        first.set_path(Some(path.clone()));
        assert!(!recorded(), "nothing is kept with the default choice");
        let _ = settings::update(|s| s.set_at_start(settings::AtStart::Reopen));
        record_open_databases();
        assert!(recorded(), "turning the choice on records the open windows");
        let second = Window::create().ok_or("no Windows desktop")?;
        drop(first);
        assert!(
            !recorded(),
            "a window closed while another remains leaves the list"
        );
        let mut second = second;
        second.set_path(Some(path.clone()));
        assert!(recorded());
        drop(second);
        assert!(recorded(), "the last window closing is the app closing");
        let _ = settings::update(|s| s.set_at_start(settings::AtStart::Recent));
        assert!(!recorded(), "leaving the choice forgets the list");
        Ok(())
    }

    #[test]
    fn native_the_store_guide_is_offered_once_and_only_in_the_store_edition() -> Result<(), &'static str> {
        GUIDE_HOOK.set(true);
        GUIDE_SHOWN.set(0);
        let _ = settings::update(|s| s.store_guide_shown = false);
        // Portable: no menu item, never due, the command does nothing.
        let portable = edition::with_edition(false, || -> Result<(), &'static str> {
            let mut w = Window::create().ok_or("no Windows desktop")?;
            assert!(!has_store_item(&w));
            w.show_store_guide_if_due();
            w.command(STORE_GUIDE);
            assert_eq!(GUIDE_SHOWN.get(), 0);
            assert!(!settings::current().store_guide_shown);
            Ok(())
        });
        portable?;
        edition::with_edition(true, || -> Result<(), &'static str> {
            let mut w = Window::create().ok_or("no Windows desktop")?;
            assert!(has_store_item(&w));
            w.show_store_guide_if_due();
            assert_eq!(GUIDE_SHOWN.get(), 1, "shown at the first start");
            assert!(settings::current().store_guide_shown, "and remembered");
            w.show_store_guide_if_due();
            assert_eq!(GUIDE_SHOWN.get(), 1, "not again at the next start");
            w.command(STORE_GUIDE);
            assert_eq!(GUIDE_SHOWN.get(), 2, "the menu item always opens it");
            Ok(())
        })?;
        GUIDE_HOOK.set(false);
        let _ = settings::update(|s| s.store_guide_shown = false);
        Ok(())
    }

    #[test]
    fn native_controls_filter_cancel_and_lock() -> Result<(), &'static str> {
        let mut window = Window::create().ok_or("no Windows desktop")?;
        window.backups = None;
        // SAFETY: query our registered window class for the embedded application icon.
        assert_ne!(unsafe { GetClassLongPtrW(window.root, GCLP_HICON) }, 0);
        window.path = Some(
            PathBuf::from(env!("CARGO_MANIFEST_DIR"))
                .join("../../tests/fixtures/gen_k41_chacha20_argon2id_pw_otp_refs.kdbx"),
        );
        window.layout();
        window.pass.set("fixturepass");
        window.command(UNLOCK);
        assert!(window.pass.input().is_some_and(|s| s.is_empty()));
        window.command(CANCEL);
        window.tick();
        assert!(window.vault.is_none() && window.pending.is_none());
        window.pass.set("fixturepass");
        window.command(UNLOCK);
        let start = Instant::now();
        while window.pending.is_some() {
            if start.elapsed() > Duration::from_secs(30) {
                return Err("unlock timeout");
            }
            std::thread::sleep(Duration::from_millis(10));
            window.tick();
        }
        let vault = window.vault.clone().ok_or("fixture failed")?;
        assert!(!window.rows.is_empty());
        assert!(window.rows.iter().any(|r| r.has_otp));
        assert!(detail_text(&window).contains("Created: "));
        assert!(window.detail_label.input().is_some_and(|t| !t.is_empty()));
        window.find.set("no-match-unique-query");
        window.command(FIND);
        assert!(window.rows.is_empty());
        window.find.set("");
        window.command(FIND);
        assert!(!window.rows.is_empty());
        window.last = Instant::now() - session::IDLE;
        window.tick();
        assert!(vault.is_locked());
        assert!(window.rows.is_empty() && window.folders.is_empty());
        assert!(window.details.message(LB_GETCOUNT, 0, 0) == 0);
        assert!(window.entries.message(LB_GETCOUNT, 0, 0) == 0);
        assert!(window.groups.message(LB_GETCOUNT, 0, 0) == 0);
        Ok(())
    }

    fn wait(window: &mut Window) -> Result<(), &'static str> {
        let start = Instant::now();
        while window.pending.is_some() || window.writing.is_some() {
            if start.elapsed() > Duration::from_secs(30) {
                return Err("worker timeout");
            }
            std::thread::sleep(Duration::from_millis(10));
            window.tick();
        }
        Ok(())
    }

    fn type_field(window: &Window, index: usize, value: &str) -> Result<(), &'static str> {
        let (_, input) = window.fields.get(index).ok_or("missing field")?;
        input.set(value);
        input.message(EM_SETMODIFY, 1, 0);
        Ok(())
    }

    struct Scratch(PathBuf);
    impl Drop for Scratch {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    fn scratch() -> Result<Scratch, Box<dyn std::error::Error>> {
        let mut nonce = [0u8; 8];
        getrandom::fill(&mut nonce).map_err(|_| "missing random source")?;
        let temp = std::env::temp_dir().join(format!("kpz-ui-{:016x}", u64::from_be_bytes(nonce)));
        std::fs::create_dir(&temp)?;
        Ok(Scratch(temp))
    }

    fn assert_locked(window: &Window) {
        assert!(window.vault.is_none() && window.editing.is_none() && window.identity.is_none());
        assert!(window.rows.is_empty() && window.folders.is_empty() && window.tag_lines.is_empty());
        assert!(window.details.message(LB_GETCOUNT, 0, 0) == 0);
        assert!(window.panes.view.shown.borrow().is_none() && window.panes.view.rows.borrow().is_empty());
        for control in window
            .fields
            .iter()
            .map(|(_, c)| *c)
            .chain([window.find, window.pass])
        {
            assert!(control.input().is_some_and(|t| t.is_empty()));
        }
    }

    #[test]
    fn native_group_and_entry_resume_only_after_unlock() -> Result<(), Box<dyn std::error::Error>> {
        let dir = scratch()?;
        let path = dir.0.join("view.KDBX");
        std::fs::copy(
            PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../tests/fixtures/k40_aeskdf10_aes_pw.kdbx"),
            &path,
        )?;
        let config = dir.0.join("prefs.json");
        settings::init(Some(config.clone()));
        let mut w = Window::create().ok_or("desktop")?;
        w.backups = Some(dir.0.join("backups"));
        assert!(w.choose_path(path.clone(), false));
        w.pass.set("demopass");
        w.command(UNLOCK);
        wait(&mut w)?;
        let row = w.rows.first().ok_or("entry")?.clone();
        let group = w
            .folders
            .iter()
            .position(|g| g.id == row.group_id)
            .ok_or("group")?;
        w.groups.message(LB_SETCURSEL, group + FIRST_GROUP, 0);
        w.refresh();
        w.lock();
        assert_locked(&w);
        drop(w);
        settings::init(Some(config));
        let mut next = Window::create().ok_or("desktop")?;
        next.backups = Some(dir.0.join("backups"));
        assert!(next.choose_path(path, false));
        assert_locked(&next);
        next.pass.set("demopass");
        next.command(UNLOCK);
        wait(&mut next)?;
        assert!(next.selected_group().is_some_and(|g| g.id == row.group_id));
        assert!(
            next.rows
                .get(next.entries.index())
                .is_some_and(|r| r.id == row.id)
        );
        next.lock();
        Ok(())
    }

    #[test]
    fn a_refused_save_keeps_the_form_and_a_refused_lock_still_locks() -> Result<(), Box<dyn std::error::Error>>
    {
        let dir = scratch()?;
        let path = dir.0.join("test.kdbx");
        std::fs::copy(
            PathBuf::from(env!("CARGO_MANIFEST_DIR"))
                .join("../../tests/fixtures/k3_aeskdf6000_salsa20_pw.kdbx"),
            &path,
        )?;
        let initial = kpz_store::identity(&path)?;
        let mut window = Window::create().ok_or("no Windows desktop")?;
        window.path = Some(path.clone());
        for mode in 0..5 {
            window.backups = Some(dir.0.join("backups"));
            window.pass.set("demopass");
            window.command(UNLOCK);
            wait(&mut window)?;
            let v = window.vault.clone().ok_or("unlock")?;
            // Exercise a real rejection from Vault::save without opening
            // the interactive 3.1 consent dialog or injecting a mock result.
            window.editing = Some(Target::New(v.info()?.root_group_id));
            window.upgrade = false;
            type_field(&window, 3, "synthetic")?;
            match mode {
                0 => window.command(SAVE),
                1 => window.lock(),
                2 => {
                    window.closing = true;
                    window.lock();
                }
                3 => {
                    window.backups = None;
                    window.lock();
                }
                _ => {
                    window.last = Instant::now() - session::IDLE;
                    window.tick();
                }
            }
            if mode == 0 {
                // Nothing was written, so the edit is still there to be saved or cancelled.
                wait(&mut window)?;
                assert!(window.vault.is_some() && v.info().is_ok());
                let typed = window.fields.get(3).and_then(|(_, c)| c.input());
                assert_eq!(typed.as_deref().map(String::as_str), Some("synthetic"));
                assert!(status_has(&window, "Your edit is still open"));
                assert!(kpz_store::identity(&path)? == initial);
                // A mistake found before the worker starts keeps the form as well.
                window.tags.set(&"x".repeat(300));
                window.command(SAVE);
                assert!(window.writing.is_none() && window.editing.is_some());
                assert!(status_has(&window, "too long"));
                window.drop_edit();
                window.lock();
                assert_locked(&window);
                continue;
            }
            assert_locked(&window);
            assert!(v.info().is_err());
            wait(&mut window)?;
            assert_locked(&window);
            assert!(v.info().is_err() && !window.closing);
            assert!(
                window
                    .status
                    .input()
                    .is_some_and(|s| s.contains("Draft may be lost"))
            );
            assert!(kpz_store::identity(&path)? == initial);
        }
        Ok(())
    }

    #[test]
    fn native_resume_after_lock_restart_and_live_conflict() -> Result<(), Box<dyn std::error::Error>> {
        let dir = scratch()?;
        let path = dir.0.join("test.kdbx");
        let fixture =
            PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../tests/fixtures/k40_aeskdf10_aes_pw.kdbx");
        std::fs::copy(&fixture, &path)?;
        let create = || -> Result<Window, &'static str> {
            let mut window = Window::create().ok_or("no Windows desktop")?;
            window.path = Some(path.clone());
            window.backups = Some(dir.0.join("backups"));
            Ok(window)
        };
        let unlock = |window: &mut Window| {
            window.pass.set("demopass");
            window.command(UNLOCK);
            wait(window)
        };
        let mut window = create()?;
        unlock(&mut window)?;
        let before = window.rows.len();
        let other = window.vault.as_ref().ok_or("no vault")?.edit_snapshot()?;
        window.command(NEW);
        type_field(&window, 0, "Local")?;
        window.command(SAVE);
        wait(&mut window)?;
        window.lock();
        assert_locked(&window);
        std::fs::copy(&fixture, &path)?;
        let stale = kpz_store::identity(&path)?;
        window.pass.set("wrong");
        window.command(UNLOCK);
        wait(&mut window)?;
        assert_locked(&window);
        assert!(stale == kpz_store::identity(&path)?);
        unlock(&mut window)?;
        assert_eq!(window.rows.len(), before + 1);
        assert!(
            window
                .status
                .input()
                .is_some_and(|s| s.contains("previous session"))
        );
        window.lock();
        drop(window);
        std::fs::copy(&fixture, &path)?;
        let add_copy = |name: &str| -> Result<(), Box<dyn std::error::Error>> {
            other.apply(
                kpz_ffi::Command::AddEntry {
                    group_id: other.info()?.root_group_id,
                },
                1_800_000_000,
            )?;
            std::fs::write(dir.0.join(name), other.save(Default::default(), None)?)?;
            Ok(())
        };
        add_copy("test-DESKTOP-123.kdbx")?;
        let mut window = create()?;
        unlock(&mut window)?;
        assert_eq!(window.rows.len(), before + 2);
        assert!(window.watch.is_some());
        add_copy("test-LAPTOP-987.kdbx")?;
        let start = Instant::now();
        while window.rows.len() != before + 3 {
            window.tick();
            if start.elapsed().as_secs() > 18 {
                return Err("live conflict timeout".into());
            }
            std::thread::sleep(Duration::from_millis(100));
        }
        let final_id = kpz_store::identity(&path)?;
        window.lock();
        unlock(&mut window)?;
        assert_eq!(window.rows.len(), before + 3);
        assert!(kpz_store::identity(&path)? == final_id);
        Ok(())
    }

    #[test]
    fn native_late_delivery_defers_during_edit_and_never_resets_idle()
    -> Result<(), Box<dyn std::error::Error>> {
        let dir = scratch()?;
        let path = dir.0.join("test.kdbx");
        let fixture =
            PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../tests/fixtures/k40_aeskdf10_aes_pw.kdbx");
        std::fs::copy(&fixture, &path)?;
        let mut window = Window::create().ok_or("no Windows desktop")?;
        window.path = Some(path.clone());
        window.backups = Some(dir.0.join("backups"));
        window.pass.set("demopass");
        window.command(UNLOCK);
        wait(&mut window)?;
        assert!(window.watch.is_some());
        let before = window.rows.len();
        window.command(NEW);
        type_field(&window, 0, "saved locally")?;
        window.command(SAVE);
        wait(&mut window)?;
        assert!(window.watch.is_some());
        let last = window.last;
        let old_selection = window
            .rows
            .get(window.entries.index())
            .ok_or("selection")?
            .id
            .clone();
        window.command(EDIT);
        type_field(&window, 0, "still typing")?;
        std::fs::copy(&fixture, &path)?;
        let incoming = kpz_store::identity(&path)?;
        let start = Instant::now();
        while start.elapsed() < Duration::from_secs(5) {
            window.tick();
            std::thread::sleep(Duration::from_millis(100));
        }
        assert!(window.writing.is_none() && window.editing.is_some());
        assert!(
            window
                .fields
                .first()
                .and_then(|(_, c)| c.input())
                .is_some_and(|v| *v == "still typing")
        );
        assert!(kpz_store::identity(&path)? == incoming);
        window.drop_edit();
        for lock in [false, true] {
            if lock {
                std::fs::copy(&fixture, &path)?;
            }
            let start = Instant::now();
            while window.writing.is_none() {
                window.tick();
                if start.elapsed().as_secs() > 12 {
                    return Err("monitor timeout".into());
                }
                std::thread::sleep(Duration::from_millis(50));
            }
            if lock {
                window.lock();
                assert_locked(&window);
            }
            wait(&mut window)?;
            assert!(window.last == last);
            if lock {
                assert_locked(&window);
                assert!(window.watch.is_none());
            } else {
                assert_eq!(window.rows.len(), before + 1);
                assert!(
                    window
                        .rows
                        .get(window.entries.index())
                        .is_some_and(|row| row.id == old_selection)
                );
                assert!(window.watch.is_some());
                assert!(window.identity.as_ref() == Some(&kpz_store::identity(&path)?));
            }
        }
        window.pass.set("demopass");
        window.command(UNLOCK);
        wait(&mut window)?;
        assert_eq!(window.rows.len(), before + 1);
        Ok(())
    }

    #[test]
    fn native_editor_merges_groups_and_locks_during_save() -> Result<(), Box<dyn std::error::Error>> {
        let dir = scratch()?;
        let path = dir.0.join("test.kdbx");
        std::fs::copy(
            PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../tests/fixtures/k40_aeskdf10_aes_pw.kdbx"),
            &path,
        )?;
        let mut window = Window::create().ok_or("no Windows desktop")?;
        window.path = Some(path.clone());
        window.backups = Some(dir.0.join("backups"));
        window.pass.set("demopass");
        window.command(UNLOCK);
        wait(&mut window)?;
        for lock in [false, true] {
            let groups = window.folders.len();
            let rows = window.rows.len();
            let external = window.vault.as_ref().ok_or("unlock")?.edit_snapshot()?;
            window.command(NEW);
            type_field(&window, 0, "local")?;
            external.apply(
                kpz_ffi::Command::AddGroup {
                    parent_id: external.info()?.root_group_id,
                    name: "remote".into(),
                },
                1_800_000_000,
            )?;
            std::fs::write(&path, external.save(Default::default(), None)?)?;
            window.command(SAVE);
            if lock {
                window.lock();
                assert_locked(&window);
                window.command(UNLOCK);
                assert!(window.pending.is_none());
            }
            wait(&mut window)?;
            assert!(
                window.status.input().is_some_and(|s| s.contains("Merged")),
                "status {:?}; retries seen: {}",
                window.status.input().map(|s| s.to_string()),
                crate::retry::log()
            );
            if lock {
                assert_locked(&window);
                window.pass.set("demopass");
                window.command(UNLOCK);
                wait(&mut window)?;
            }
            assert_eq!(window.folders.len(), groups + 1);
            assert_eq!(window.rows.len(), rows + 1);
        }
        Ok(())
    }

    #[test]
    fn native_editor_saves_cancels_and_recovers_on_lock() -> Result<(), Box<dyn std::error::Error>> {
        let mut window = Window::create().ok_or("no Windows desktop")?;
        let dir = scratch()?;
        let path = dir.0.join("test.kdbx");
        let backups = dir.0.join("backups");
        std::fs::copy(
            PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../tests/fixtures/k40_aeskdf10_aes_pw.kdbx"),
            &path,
        )?;
        window.path = Some(path.clone());
        window.backups = Some(backups.clone());
        window.pass.set("demopass");
        window.command(UNLOCK);
        wait(&mut window)?;
        let before = window.rows.len();
        window.command(NEW);
        type_field(&window, 0, "Test entry")?;
        type_field(&window, 3, "synthetic")?;
        window.command(SAVE);
        wait(&mut window)?;
        assert_eq!(window.rows.len(), before + 1);
        let id = window
            .rows
            .get(window.entries.index())
            .ok_or("selection")?
            .id
            .clone();
        let initial = kpz_store::identity(&path)?;
        window.command(EDIT);
        type_field(&window, 1, "cancelled")?;
        window.drop_edit();
        assert!(initial == kpz_store::identity(&path)?);
        window.command(EDIT);
        type_field(&window, 1, "saved")?;
        window.command(SAVE);
        window.lock();
        wait(&mut window)?;
        assert!(window.vault.is_none());
        window.pass.set("demopass");
        window.command(UNLOCK);
        wait(&mut window)?;
        let v = window.vault.as_ref().ok_or("unlock")?;
        assert!(v.reveal(id.clone(), "UserName".into())? == b"saved");
        assert!(v.reveal(id, "Password".into())? == b"synthetic");
        let saved = kpz_store::identity(&path)?;
        window.command(NEW);
        type_field(&window, 0, "pending")?;
        window.lock();
        wait(&mut window)?;
        assert!(window.vault.is_none() && kpz_store::identity(&path)? == saved);
        // A save interrupted by the lock can leave an older pending file: the draft is the newest.
        let pending = std::fs::read_dir(backups)?
            .flatten()
            .filter(|f| f.file_name().to_string_lossy().starts_with("pending-"))
            .max_by_key(|f| f.file_name())
            .ok_or("missing draft")?;
        window.path = Some(pending.path());
        window.recovering = true;
        window.pass.set("demopass");
        window.command(UNLOCK);
        wait(&mut window)?;
        assert!(window.rows.iter().any(|r| r.title.as_deref() == Some("pending")));
        window.command(EDIT);
        assert!(window.editing.is_none());
        window.lock();
        assert!(
            window.recover.input().is_some_and(|s| s.contains("1 pending")),
            "recover hint {:?}; backup folder {:?}; retries seen: {}",
            window.recover.input().map(|s| s.to_string()),
            std::fs::read_dir(window.backups.as_deref().unwrap_or(std::path::Path::new(".")))
                .into_iter()
                .flatten()
                .flatten()
                .map(|e| e.file_name())
                .collect::<Vec<_>>(),
            crate::retry::log()
        );
        window.recovering = false;
        window.backups = Some(path.clone()); // a file cannot serve as a directory
        window.path = Some(path.clone());
        window.pass.set("demopass");
        window.command(UNLOCK);
        wait(&mut window)?;
        window.command(NEW);
        type_field(&window, 0, "emergency")?;
        window.lock();
        wait(&mut window)?;
        assert!(window.vault.is_none() && window.editing.is_none());
        assert!(window.emergency.is_some() && kpz_store::identity(&path)? == saved);
        window.command(UNLOCK);
        assert!(window.pending.is_none());
        Ok(())
    }

    #[test]
    fn native_group_commands_save_refresh_and_follow_recycle_rules() -> Result<(), Box<dyn std::error::Error>>
    {
        let mut window = Window::create().ok_or("no Windows desktop")?;
        let dir = scratch()?;
        let path = dir.0.join("test.kdbx");
        std::fs::copy(
            PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../tests/fixtures/k40_aeskdf10_aes_pw.kdbx"),
            &path,
        )?;
        window.path = Some(path.clone());
        window.backups = Some(dir.0.join("backups"));
        window.pass.set("demopass");
        window.command(UNLOCK);
        wait(&mut window)?;
        let root = window.folders.first().ok_or("root")?.id.clone();
        window.command(NEW);
        type_field(&window, 0, "Mover")?;
        window.command(SAVE);
        wait(&mut window)?;
        let entry = window.rows.get(window.entries.index()).ok_or("entry")?.id.clone();
        // New group appears in the list; the controls follow the selection.
        window.save_structure(
            Change::AddGroup {
                parent: root.clone(),
                name: "Sub".into(),
            },
            "Group added.",
            false,
        )?;
        wait(&mut window)?;
        let sub = window
            .folders
            .iter()
            .find(|g| g.name == "Sub")
            .ok_or("new group")?
            .id
            .clone();
        // Move the entry; the saved file agrees after a fresh unlock.
        window.save_structure(
            Change::MoveEntry {
                id: entry.clone(),
                to: sub.clone(),
            },
            "Entry moved.",
            false,
        )?;
        wait(&mut window)?;
        window.lock();
        window.pass.set("demopass");
        window.command(UNLOCK);
        wait(&mut window)?;
        let v = window.vault.clone().ok_or("unlock")?;
        assert!(v.entry(entry.clone())?.group_id == sub);
        // Delete goes to the bin; a second delete is permanent.
        let bin_enabled = v.info()?.recycle_bin_enabled;
        window.save_structure(
            Change::DeleteEntry { id: entry.clone() },
            "Entry moved to the recycle bin.",
            false,
        )?;
        wait(&mut window)?;
        let v = window.vault.clone().ok_or("session")?;
        if bin_enabled {
            assert!(v.entry(entry.clone())?.in_recycle_bin);
            window.save_structure(Change::DeleteEntry { id: entry.clone() }, "Entry deleted.", false)?;
            wait(&mut window)?;
        }
        assert!(window.vault.as_ref().ok_or("session")?.entry(entry).is_err());
        // A refused command reports and leaves the session usable.
        window.save_structure(Change::DeleteGroup { id: root }, "Group deleted.", false)?;
        wait(&mut window)?;
        assert!(window.vault.is_some() && window.writing.is_none());
        assert!(
            window
                .status
                .input()
                .is_some_and(|s| s.starts_with("Cannot apply"))
        );
        Ok(())
    }

    #[test]
    fn native_new_database_master_key_settings_bin_and_group_move() -> Result<(), Box<dyn std::error::Error>>
    {
        use kpz_ffi::{CipherKind, Credentials, KdfSettings};
        let mut window = Window::create().ok_or("no Windows desktop")?;
        let dir = scratch()?;
        let path = dir.0.join("fresh.kdbx");
        window.backups = Some(dir.0.join("backups"));
        let password = |p: &str| Some(SecretBytes::new(p.as_bytes().to_vec()));
        // A new database opens unlocked, with its own groups and name.
        window.create_database(newdb::Request {
            path: path.clone(),
            name: "Fresh".into(),
            key: newdb::KeyRequest {
                password: password("first pass"),
                key: newdb::KeyChoice::None,
            },
            hardware: None,
        });
        wait(&mut window)?;
        let vault = window.vault.clone().ok_or("created database did not open")?;
        assert!(!window.folders.is_empty() && window.path.as_deref() == Some(path.as_path()));
        assert_eq!(vault.info()?.name.as_deref(), Some("Fresh"));
        let root = window.folders.first().ok_or("root")?.id.clone();
        // Change the master key to a new password plus a new key file.
        let key_file = dir.0.join("fresh.keyx");
        let request = newdb::KeyRequest {
            password: password("second pass"),
            key: newdb::KeyChoice::Create(key_file.clone()),
        };
        let (credentials, key_path) = newdb::credentials(request)?;
        window.save_database_change(
            Change::Key(KeyChange(credentials)),
            "Master key changed.",
            Some(key_path),
            false,
        )?;
        wait(&mut window)?;
        assert!(window.vault.is_some() && window.key_path.as_deref() == Some(key_file.as_path()));
        assert!(
            window
                .status
                .input()
                .is_some_and(|s| s.starts_with("Master key changed.")),
            "status {:?}; retries seen: {}",
            window.status.input().map(|s| s.to_string()),
            crate::retry::log()
        );
        window.lock();
        // The old credentials no longer open it; the new ones do.
        window.pass.set("first pass");
        window.key_path = None;
        window.command(UNLOCK);
        wait(&mut window)?;
        assert!(window.vault.is_none());
        window.key_path = Some(key_file.clone());
        window.pass.set("second pass");
        window.command(UNLOCK);
        wait(&mut window)?;
        let vault = window.vault.clone().ok_or("new credentials did not open it")?;
        // Settings: name, bin, history, KDF and cipher.
        let mut settings = vault.database_settings()?;
        settings.name = "Renamed".into();
        settings.history_max_items = 3;
        let kdf = KdfSettings::AesKdf { rounds: 20_000 };
        window.save_database_change(
            Change::Settings(saving::SettingsChange {
                settings,
                kdf: Some(kdf),
                cipher: Some(CipherKind::ChaCha20),
            }),
            "Database settings saved.",
            None,
            false,
        )?;
        wait(&mut window)?;
        let info = window.vault.as_ref().ok_or("session")?.info()?;
        assert!(info.kdf == kdf && info.cipher == CipherKind::ChaCha20);
        assert_eq!(info.name.as_deref(), Some("Renamed"));
        // A group moves under another; an entry is deleted and the bin emptied.
        for name in ["One", "Two"] {
            window.save_structure(
                Change::AddGroup {
                    parent: root.clone(),
                    name: name.into(),
                },
                "Group added.",
                false,
            )?;
            wait(&mut window)?;
        }
        let find = |window: &Window, name: &str| {
            window
                .folders
                .iter()
                .find(|g| g.name == name)
                .map(|g| g.id.clone())
                .ok_or("group")
        };
        let (one, two) = (find(&window, "One")?, find(&window, "Two")?);
        window.save_database_change(
            Change::MoveGroup {
                id: one.clone(),
                to: two.clone(),
            },
            "Group moved.",
            None,
            false,
        )?;
        wait(&mut window)?;
        assert!(
            window
                .folders
                .iter()
                .any(|g| g.id == one && g.parent_id.as_deref() == Some(two.as_str()))
        );
        window.command(NEW);
        type_field(&window, 0, "Doomed")?;
        window.command(SAVE);
        wait(&mut window)?;
        let entry = window.rows.get(window.entries.index()).ok_or("entry")?.id.clone();
        window.save_structure(
            Change::DeleteEntry { id: entry.clone() },
            "Entry moved to the recycle bin.",
            false,
        )?;
        wait(&mut window)?;
        window.save_database_change(Change::EmptyRecycleBin, "Recycle bin emptied.", None, false)?;
        wait(&mut window)?;
        let vault = window.vault.clone().ok_or("session")?;
        assert!(vault.entry(entry).is_err() && vault.info()?.entries_in_recycle_bin == 0);
        // The file on disk matches: only the new credentials open it.
        window.lock();
        let bytes = std::fs::read(&path)?;
        let key_bytes = std::fs::read(&key_file)?;
        let open = |pw: &str, key: Option<&[u8]>| {
            kpz_ffi::Vault::open(
                bytes.clone(),
                Credentials {
                    password: password(pw),
                    key_file: key.map(|k| SecretBytes::new(k.to_vec())),
                },
                None,
            )
        };
        assert!(open("second pass", Some(&key_bytes)).is_ok());
        assert!(open("second pass", None).is_err() && open("first pass", None).is_err());
        Ok(())
    }

    #[test]
    fn native_attachments_and_password_strength() -> Result<(), Box<dyn std::error::Error>> {
        let mut window = Window::create().ok_or("no Windows desktop")?;
        let dir = scratch()?;
        let path = dir.0.join("test.kdbx");
        std::fs::copy(
            PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../tests/fixtures/k40_aeskdf10_aes_pw.kdbx"),
            &path,
        )?;
        window.path = Some(path.clone());
        window.backups = Some(dir.0.join("backups"));
        window.pass.set("demopass");
        window.command(UNLOCK);
        wait(&mut window)?;
        // The strength line follows the typed password and never shows it.
        window.command(NEW);
        type_field(&window, 0, "With files")?;
        let line = |window: &Window| window.strength.input().map(|t| t.to_string()).unwrap_or_default();
        assert_eq!(line(&window), passgen::empty_text(false));
        type_field(&window, 3, "password")?;
        window.command(PW_FIELD);
        assert!(line(&window).starts_with("Strength: very weak") && !line(&window).contains("password"));
        type_field(&window, 3, "k7#Qv9!zLm2$Xr8@Wd4&")?;
        window.command(PW_FIELD);
        assert!(line(&window).starts_with("Strength: ") && !line(&window).contains("Qv9"));
        window.command(SAVE);
        wait(&mut window)?;
        let id = window.rows.get(window.entries.index()).ok_or("entry")?.id.clone();
        // Each file is a line of the details.
        let files = |w: &Window| {
            let lines = detail_text(w).lines().filter(|l| l.contains("note.bin")).count();
            assert_eq!(lines, w.attachments.borrow().len());
            lines
        };
        assert_eq!(files(&window), 0);
        // Add: the line shows name and size, and the file survives a relock.
        let payload = vec![0xA5u8; 3000];
        window.save_attachment_edit(
            id.clone(),
            EntryEdit::SetAttachment {
                name: "note.bin".into(),
                data: SecretBytes::new(payload.clone()),
                protected: false,
            },
            "Attachment added.",
            false,
        )?;
        wait(&mut window)?;
        assert_eq!(files(&window), 1);
        assert_eq!(
            window.attachments.borrow().first().map(|a| a.size),
            Some(Some(3000))
        );
        assert!(
            window
                .status
                .input()
                .is_some_and(|s| s.starts_with("Attachment added."))
        );
        window.lock();
        assert_eq!(files(&window), 0);
        window.pass.set("demopass");
        window.command(UNLOCK);
        wait(&mut window)?;
        let i = window.rows.iter().position(|r| r.id == id).ok_or("row")?;
        window.entries.message(LB_SETCURSEL, i, 0);
        window.command(ENTRY);
        assert_eq!(files(&window), 1);
        // Save as writes the exact bytes through a temporary file.
        let (row, info) = window.chosen_attachment()?;
        let vault = window.vault.clone().ok_or("session")?;
        let bytes = Zeroizing::new(vault.attachment(row.id, info.name)?);
        let copy = dir.0.join("copy.bin");
        let protected = attachments::Protected {
            files: window
                .path
                .iter()
                .chain(window.key_path.iter())
                .cloned()
                .collect(),
            folder: window.backups.clone(),
        };
        // The open database is refused and stays byte for byte as it was.
        let before = std::fs::read(&path)?;
        assert!(attachments::save_checked(&path, &bytes, &protected).is_err());
        assert_eq!(std::fs::read(&path)?, before);
        attachments::save_checked(&copy, &bytes, &protected)?;
        assert_eq!(std::fs::read(&copy)?, payload);
        // Remove saves and empties the list.
        window.save_attachment_edit(
            id,
            EntryEdit::RemoveAttachment {
                name: "note.bin".into(),
            },
            "Attachment removed.",
            false,
        )?;
        wait(&mut window)?;
        assert_eq!(files(&window), 0);
        assert!(window.vault.is_some() && window.writing.is_none());
        Ok(())
    }

    #[test]
    fn native_tags_custom_fields_and_history() -> Result<(), Box<dyn std::error::Error>> {
        let mut window = Window::create().ok_or("no Windows desktop")?;
        let dir = scratch()?;
        let path = dir.0.join("test.kdbx");
        std::fs::copy(
            PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../tests/fixtures/k40_aeskdf10_aes_pw.kdbx"),
            &path,
        )?;
        window.path = Some(path.clone());
        window.backups = Some(dir.0.join("backups"));
        window.pass.set("demopass");
        window.command(UNLOCK);
        wait(&mut window)?;
        let text = |c: Control| c.input().map(|t| t.to_string()).unwrap_or_default();
        // A new entry with tags and two custom fields, one protected.
        window.command(NEW);
        type_field(&window, 0, "Tagged")?;
        window.tags.set(" work; bank, WORK ;; ");
        window.custom.push(fields::Custom {
            name: "Pin".into(),
            value: Some(Zeroizing::new("1234".into())),
            protected: false,
            from: None,
        });
        window.custom.push(fields::Custom {
            name: "Token".into(),
            value: Some(Zeroizing::new("s3cret".into())),
            protected: true,
            from: None,
        });
        window.show_custom(0);
        assert_eq!(window.cf_list.message(LB_GETCOUNT, 0, 0), 2);
        window.command(SAVE);
        wait(&mut window)?;
        let id = window.rows.get(window.entries.index()).ok_or("entry")?.id.clone();
        let shown = detail_text(&window);
        assert!(shown.contains("Tags: work; bank"), "{shown}");
        // Editing again lists both fields; the protected value is not shown.
        window.command(EDIT);
        assert_eq!(text(window.tags), "work; bank");
        assert_eq!(window.cf_list.message(LB_GETCOUNT, 0, 0), 2);
        assert!(window.custom.iter().any(|c| c.protected && c.value.is_none()));
        // Rename the protected field (value read back), drop the plain one, change the tags.
        let revealed = window.reveal_stored("Token")?;
        assert_eq!(revealed.as_str(), "s3cret");
        if let Some(row) = window.custom.iter_mut().find(|c| c.name == "Token") {
            row.name = "Token2".into();
            row.value = Some(revealed);
        }
        window.custom.retain(|c| c.name != "Pin");
        window.show_custom(0);
        window.tags.set("bank");
        // History is kept per modification second.
        std::thread::sleep(Duration::from_millis(1500));
        window.command(SAVE);
        wait(&mut window)?;
        let vault = window.vault.clone().ok_or("session")?;
        let detail = vault.entry(id.clone())?;
        let custom: Vec<_> = detail
            .fields
            .iter()
            .filter(|f| !FIELDS.contains(&f.name.as_str()))
            .map(|f| (f.name.clone(), f.protected))
            .collect();
        assert_eq!(custom, [("Token2".to_string(), true)]);
        assert_eq!(detail.tags, ["bank"]);
        assert!(vault.reveal(id.clone(), "Token2".into())? == b"s3cret");
        assert!(!text(window.status).contains("s3cret"));
        // Restore the oldest history version: the tags and fields of the first save return.
        let versions = vault.entry_history(id.clone())?;
        assert!(!versions.is_empty());
        window.save_structure(
            Change::RestoreHistory {
                id: id.clone(),
                index: 0,
            },
            "Version restored.",
            false,
        )?;
        wait(&mut window)?;
        let vault = window.vault.clone().ok_or("session")?;
        let back = vault.entry(id)?;
        assert_eq!(back.tags, ["work", "bank"]);
        let names: Vec<_> = back.fields.iter().map(|f| f.name.as_str()).collect();
        assert!(names.contains(&"Pin") && names.contains(&"Token") && !names.contains(&"Token2"));
        assert!(text(window.status).starts_with("Version restored."));
        Ok(())
    }
    fn fixture(name: &str) -> PathBuf {
        PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("../../tests/fixtures")
            .join(name)
    }

    /// A window on a scratch copy of a fixture, not yet unlocked.
    fn window_on(dir: &Scratch, name: &str, copy: &str) -> Result<Window, Box<dyn std::error::Error>> {
        let path = dir.0.join(copy);
        std::fs::copy(fixture(name), &path)?;
        let mut window = Window::create().ok_or("no Windows desktop")?;
        window.backups = Some(dir.0.join(format!("backups-{copy}")));
        window.set_path(Some(path));
        window.pass.set("demopass");
        window.command(UNLOCK);
        Ok(window)
    }

    fn wait_all(windows: &mut [Window]) -> Result<(), &'static str> {
        let start = Instant::now();
        while windows.iter().any(|w| w.pending.is_some() || w.writing.is_some()) {
            if start.elapsed() > Duration::from_secs(30) {
                return Err("worker timeout");
            }
            std::thread::sleep(Duration::from_millis(10));
            for w in windows.iter() {
                send(w.root, Action::Tick);
            }
            step_in_place(windows)?;
        }
        Ok(())
    }

    /// `step` for windows that must stay in the slice (none may finish closing).
    fn step_in_place(windows: &mut [Window]) -> Result<(), &'static str> {
        while let Some(Event { window, action }) = QUEUE.with_borrow_mut(VecDeque::pop_front) {
            let w = windows
                .iter_mut()
                .find(|w| w.root == window)
                .ok_or("event for a missing window")?;
            let _scale = theme::scoped(window);
            match action {
                Action::Command(id) => w.command(id),
                Action::Context(list, place) => w.context(list, place),
                Action::Copy(text, from) => w.copy_typed(&text, from),
                Action::Wish(wish) => w.grant(wish),
                Action::Look => w.follow_look(),
                Action::Scale => w.follow_scale(),
                Action::Resize => w.layout(),
                Action::Shown(hidden) => w.shown(hidden),
                Action::Tick => w.tick(),
                Action::Close => {
                    w.closing = true;
                    w.lock();
                }
            }
        }
        Ok(())
    }

    #[test]
    #[allow(clippy::indexing_slicing)]
    fn two_windows_hold_two_databases_independently() -> Result<(), Box<dyn std::error::Error>> {
        let dir = scratch()?;
        let a = window_on(&dir, "k40_aeskdf10_aes_pw.kdbx", "a.kdbx")?;
        let b = window_on(&dir, "k3_aeskdf6000_salsa20_pw.kdbx", "b.kdbx")?;
        let mut windows = vec![a, b];
        wait_all(&mut windows)?;
        let (a_root, b_root) = (windows[0].root, windows[1].root);
        assert!(windows[0].vault.is_some() && windows[1].vault.is_some());
        let b_vault = windows[1].vault.clone().ok_or("b session")?;
        let a_vault = windows[0].vault.clone().ok_or("a session")?;
        assert!(!windows[0].rows.is_empty() && !windows[1].rows.is_empty());
        // Edit in A, then lock A through the queue: B is untouched.
        send(a_root, Action::Command(NEW));
        step_in_place(&mut windows)?;
        assert!(windows[0].editing.is_some() && windows[1].editing.is_none());
        type_field(&windows[0], 0, "typed in a")?;
        send(a_root, Action::Command(LOCK));
        step_in_place(&mut windows)?;
        wait_all(&mut windows)?;
        assert_locked(&windows[0]);
        assert!(a_vault.is_locked());
        assert!(windows[1].vault.is_some() && !b_vault.is_locked());
        assert!(!windows[1].rows.is_empty());
        // The idle timer is per window: only the stale one locks.
        windows[1].last = Instant::now() - session::IDLE;
        for w in windows.iter() {
            send(w.root, Action::Tick);
        }
        step_in_place(&mut windows)?;
        assert!(b_vault.is_locked());
        // Each window keeps its own database path and clipboard.
        assert_ne!(windows[0].path, windows[1].path);
        assert_ne!(a_root, b_root);
        Ok(())
    }

    #[test]
    #[allow(clippy::indexing_slicing)]
    fn session_lock_style_events_reach_every_window() -> Result<(), Box<dyn std::error::Error>> {
        let dir = scratch()?;
        let a = window_on(&dir, "k40_aeskdf10_aes_pw.kdbx", "a.kdbx")?;
        let b = window_on(&dir, "k3_aeskdf6000_salsa20_pw.kdbx", "b.kdbx")?;
        let mut windows = vec![a, b];
        wait_all(&mut windows)?;
        let vaults: Vec<_> = windows.iter().filter_map(|w| w.vault.clone()).collect();
        assert_eq!(vaults.len(), 2);
        // What the session-lock message does in each window's procedure.
        for w in windows.iter() {
            // SAFETY: the window belongs to this thread.
            unsafe {
                procedure(w.root, WM_WTSSESSION_CHANGE, WTS_SESSION_LOCK as usize, 0);
            }
        }
        step_in_place(&mut windows)?;
        assert!(vaults.iter().all(|v| v.is_locked()));
        windows.iter().for_each(assert_locked);
        Ok(())
    }

    #[test]
    fn the_same_database_is_never_opened_twice() -> Result<(), Box<dyn std::error::Error>> {
        let dir = scratch()?;
        let mut first = window_on(&dir, "k40_aeskdf10_aes_pw.kdbx", "a.kdbx")?;
        let mut second = Window::create().ok_or("no Windows desktop")?;
        let a = dir.0.join("a.kdbx");
        // Even while the first is minimized and locked, and under another name.
        wait(&mut first)?;
        first.lock();
        let link = dir.0.join("alias.kdbx");
        std::fs::hard_link(&a, &link)?;
        // SAFETY: the window belongs to this thread.
        unsafe {
            ShowWindow(first.root, SW_SHOWMINNOACTIVE);
            assert!(IsIconic(first.root) != 0);
        }
        QUEUE.with_borrow_mut(VecDeque::clear);
        assert!(!second.choose_path(link, false));
        assert!(second.path.is_none());
        assert!(
            unsafe { IsIconic(first.root) } == 0,
            "the first window is brought forward"
        );
        assert!(
            second
                .status
                .input()
                .is_some_and(|s| s.contains("already open in another window"))
        );
        // A different file is fine, and a window may choose its own file again.
        let other = dir.0.join("other.kdbx");
        std::fs::copy(fixture("k3_aeskdf6000_salsa20_pw.kdbx"), &other)?;
        assert!(second.choose_path(other.clone(), false));
        assert!(second.choose_path(other, false));
        assert!(first.choose_path(a, false));
        // Closing the holder frees the file.
        drop(first);
        assert!(second.choose_path(dir.0.join("a.kdbx"), false));
        Ok(())
    }

    #[test]
    #[allow(clippy::indexing_slicing)]
    fn new_window_and_close_follow_the_window_list() -> Result<(), Box<dyn std::error::Error>> {
        let dir = scratch()?;
        let a = window_on(&dir, "k40_aeskdf10_aes_pw.kdbx", "a.kdbx")?;
        let mut windows = vec![a];
        let a_root = windows[0].root;
        // New window opens a second, independent window.
        send(a_root, Action::Command(NEW_WINDOW));
        assert!(step(&mut windows));
        assert_eq!(windows.len(), 2);
        let second = windows[1].root;
        assert!(windows[1].vault.is_none() && windows[1].path.is_none());
        wait_all(&mut windows)?;
        // Close the window with an unfinished edit: it locks, stages the draft, then goes.
        send(a_root, Action::Command(NEW));
        assert!(step(&mut windows));
        type_field(&windows[0], 0, "unsaved")?;
        send(a_root, Action::Close);
        let start = Instant::now();
        while windows.len() == 2 {
            if start.elapsed() > Duration::from_secs(30) {
                return Err("close timeout".into());
            }
            send(a_root, Action::Tick);
            assert!(step(&mut windows));
            std::thread::sleep(Duration::from_millis(10));
        }
        assert_eq!(windows[0].root, second);
        // Closing the last window ends the loop.
        send(second, Action::Close);
        assert!(!step(&mut windows));
        assert!(windows.is_empty());
        assert!(QUEUE.with_borrow(VecDeque::is_empty));
        Ok(())
    }

    /// The dark has drawing of its own, which the other tests never reach on a PC in the light.
    #[test]
    #[allow(clippy::indexing_slicing)]
    fn every_page_is_drawn_in_the_dark() -> Result<(), Box<dyn std::error::Error>> {
        fn paint(w: &Window) {
            // SAFETY: draws the live window and its controls now, shown for that without the focus.
            unsafe {
                ShowWindow(w.root, SW_SHOWNA);
                let how = RDW_INVALIDATE | RDW_ALLCHILDREN | RDW_ERASE | RDW_UPDATENOW;
                assert_ne!(RedrawWindow(w.root, std::ptr::null(), null_mut(), how), 0);
            }
        }
        theme::pretend_dark();
        let dir = scratch()?;
        let mut windows = vec![window_on(&dir, "k40_aeskdf10_aes_pw.kdbx", "one.kdbx")?];
        paint(&windows[0]);
        wait_all(&mut windows)?;
        let w = &mut windows[0];
        paint(w);
        w.find.set("a");
        paint(w);
        w.find.set("");
        paint(w);
        w.command(EDIT);
        assert!(w.page() == Page::Edit);
        paint(w);
        w.lock();
        paint(w);
        assert!(theme::look().dark);
        Ok(())
    }

    /// Open, while a database is open here, leaves this one alone.
    #[test]
    #[allow(clippy::indexing_slicing)]
    fn another_database_opens_in_a_window_of_its_own() -> Result<(), Box<dyn std::error::Error>> {
        let dir = scratch()?;
        let mut windows = vec![window_on(&dir, "k40_aeskdf10_aes_pw.kdbx", "one.kdbx")?];
        wait_all(&mut windows)?;
        let other = dir.0.join("two.kdbx");
        std::fs::copy(fixture("k40_aeskdf10_aes_pw.kdbx"), &other)?;
        REQUESTS.with_borrow_mut(|r| r.push_back(Request::Open(other.clone())));
        assert!(step(&mut windows));
        assert_eq!(windows.len(), 2);
        assert!(windows[0].vault.is_some() && windows[1].vault.is_none());
        assert_eq!(windows[1].path.as_deref(), Some(other.as_path()));
        assert!(windows[1].page() == Page::Unlock);
        Ok(())
    }

    // ---- one-time codes, keyboard, layout, long lists, shutdown

    /// Tick until no job, save or copy runs.
    fn settle(window: &mut Window) -> Result<(), &'static str> {
        let start = Instant::now();
        while window.checking.is_some()
            || window.importing.is_some()
            || window.copying.is_some()
            || window.writing.is_some()
        {
            if start.elapsed() > Duration::from_secs(60) {
                return Err("worker timeout");
            }
            std::thread::sleep(Duration::from_millis(10));
            window.tick();
        }
        Ok(())
    }

    #[test]
    fn native_import_health_and_export_work_on_the_open_database() -> Result<(), Box<dyn std::error::Error>> {
        let _turn = health::tests::turn();
        const CSV: &str = "name,url,username,password,totp\n\
            Zeta mail,https://mail.example,demo,password1,JBSWY3DPEHPK3PXP\n\
            Zeta shop,https://shop.example,demo,password1,\n\
            Zeta bank,https://bank.example,demo,vK7#qLz9!mWx2$RtB4,\n";
        let status = |w: &Window| w.status.input().map(|t| t.to_string()).unwrap_or_default();
        let on = |w: &Window, id: usize| item(w, id).0;
        let dir = scratch()?;
        let mut window = window_on(&dir, "k40_aeskdf10_aes_pw.kdbx", "jobs.kdbx")?;
        for id in [HEALTH, IMPORT, EXPORT_CSV] {
            assert!(!on(&window, id), "off while it unlocks");
        }
        wait(&mut window)?;
        for id in [HEALTH, IMPORT, EXPORT_CSV] {
            assert!(on(&window, id), "on while browsing");
        }
        let before = window.rows.len();
        let csv = dir.0.join("export.csv");
        std::fs::write(&csv, CSV)?;
        // Cancel changes nothing.
        let driver = transfer::tests::press(IDCANCEL);
        window.start_import(csv.clone())?;
        settle(&mut window)?;
        assert_eq!(driver.join().ok().flatten(), Some(true));
        assert!(status(&window).starts_with("Nothing was imported.") && window.rows.len() == before);
        // Import saves everything at once and says to delete the file.
        let driver = transfer::tests::press(IDOK);
        window.start_import(csv.clone())?;
        settle(&mut window)?;
        assert_eq!(driver.join().ok().flatten(), Some(true));
        assert!(status(&window).starts_with(transfer::DONE), "{}", status(&window));
        assert_eq!(window.rows.len(), before + 3);
        assert_eq!(window.folders.iter().filter(|g| g.name == "Imported").count(), 1);
        // Again: every entry is already here, so Import is off.
        let driver = transfer::tests::press(IDCANCEL);
        window.start_import(csv.clone())?;
        settle(&mut window)?;
        assert_eq!(driver.join().ok().flatten(), Some(false));
        // Health: the list leads to an entry, whatever was searched for.
        let vault = window.vault.clone().ok_or("session")?;
        let lines = health::rows(&vault.health(unix_now(), health::SOON_DAYS)?);
        let at = lines.iter().position(|r| r.title == "Zeta shop").ok_or("line")?;
        window.find.set("nothing like this");
        window.refresh();
        assert!(window.rows.is_empty());
        let driver = health::tests::press(at, health::tests::GO);
        window.command(HEALTH);
        settle(&mut window)?;
        assert!(driver.join().unwrap_or(false));
        let row = window.rows.get(window.entries.index()).ok_or("selection")?;
        assert_eq!(row.title.as_deref(), Some("Zeta shop"));
        assert_eq!(window.selected_group().map(|g| g.name.as_str()), Some("Imported"));
        // Leave it out: saved like an edit, and the list comes back without it.
        let id = row.id.clone();
        let driver = std::thread::spawn(move || {
            let first = health::tests::press(at, health::tests::LEAVE_OUT).join();
            // The first dialog has to be gone before the next one is looked for.
            std::thread::sleep(Duration::from_millis(300));
            let second = health::tests::press(0, IDCANCEL as u16).join();
            first.unwrap_or(false) && second.unwrap_or(false)
        });
        window.command(HEALTH);
        settle(&mut window)?;
        assert!(driver.join().unwrap_or(false));
        window.lock();
        window.pass.set("demopass");
        window.command(UNLOCK);
        wait(&mut window)?;
        let vault = window.vault.clone().ok_or("session")?;
        let report = vault.health(unix_now(), health::SOON_DAYS)?;
        assert!(report.excluded.iter().any(|e| e.id == id));
        assert!(report.items.iter().all(|i| i.entry.id != id));
        // Export: a new file with every entry, and never over another file.
        let out = dir.0.join("out.csv");
        window.start_export(out.clone())?;
        settle(&mut window)?;
        assert!(status(&window).contains("not encrypted"), "{}", status(&window));
        let text = std::fs::read_to_string(&out)?;
        assert!(text.contains("Zeta bank") && text.contains("password1"));
        window.start_export(csv.clone())?;
        settle(&mut window)?;
        assert!(status(&window).contains("already exists"));
        assert_eq!(std::fs::read_to_string(&csv)?, CSV);
        // A lock drops a job that runs, and the commands are off.
        window.start_import(csv)?;
        window.start_health(0);
        window.lock();
        assert!(window.importing.is_none() && window.checking.is_none());
        window.command(HEALTH);
        window.command(IMPORT);
        window.command(EXPORT_CSV);
        assert!(window.checking.is_none() && window.importing.is_none() && window.copying.is_none());
        assert!(!on(&window, HEALTH) && !on(&window, IMPORT) && !on(&window, EXPORT_CSV));
        assert_locked(&window);
        Ok(())
    }

    /// Type `text` into the prompt `title` and press OK, then pick line `at` of the list that
    /// follows (`None`: no list follows).
    #[test]
    fn native_favorites_and_duplicates_follow_the_group_list() -> Result<(), Box<dyn std::error::Error>> {
        let status = |w: &Window| w.status.input().map(|t| t.to_string()).unwrap_or_default();
        // The label of the toggle, or `None` while both commands are grey.
        let menu = |w: &Window| {
            let on = item(w, FAVORITE).0;
            assert_eq!(on, item(w, DUPLICATE).0);
            on.then(|| item_text(w, FAVORITE))
        };
        let (add, remove) = ("Add to favorites", "Remove from favorites");
        let dir = scratch()?;
        let mut w = window_on(&dir, "k40_aeskdf10_aes_pw.kdbx", "favorites.kdbx")?;
        assert_eq!(menu(&w), None, "off while it unlocks");
        wait(&mut w)?;
        let root = w.folders.first().ok_or("root")?.id.clone();
        w.save_structure(
            Change::AddGroup {
                parent: root.clone(),
                name: "Sub".into(),
            },
            "Group added.",
            false,
        )?;
        wait(&mut w)?;
        let entry = w.rows.first().ok_or("entry")?.clone();
        // Every line of the list stands for the group it names.
        assert_eq!(
            w.groups.message(LB_GETCOUNT, 0, 0) as usize,
            w.folders.len() + FIRST_GROUP
        );
        for (i, group) in w.folders.clone().iter().enumerate() {
            w.groups.message(LB_SETCURSEL, i + FIRST_GROUP, 0);
            assert_eq!(w.selected_group().map(|g| &g.id), Some(&group.id));
        }
        // Favorites is empty, stands for no group and offers nothing to change.
        w.groups.message(LB_SETCURSEL, FAVORITES_LINE, 0);
        w.command(GROUP);
        assert!(w.rows.is_empty() && w.selected_group().is_none() && menu(&w).is_none());
        assert!(!item(&w, RENAME_GROUP).0 && !item(&w, DELETE_GROUP).0 && enabled(w.new_group));
        w.command(DUPLICATE);
        w.command(FAVORITE);
        assert!(w.writing.is_none());
        // Add: the list stays where it is, and Favorites then shows the entry.
        w.groups.message(LB_SETCURSEL, 0, 0);
        w.command(GROUP);
        assert_eq!(menu(&w).as_deref(), Some(add));
        w.command(FAVORITE);
        assert_eq!(menu(&w), None, "off while it saves");
        wait(&mut w)?;
        assert!(status(&w).starts_with("Added to favorites."), "{}", status(&w));
        assert_eq!(menu(&w).as_deref(), Some(remove));
        w.groups.message(LB_SETCURSEL, FAVORITES_LINE, 0);
        w.command(GROUP);
        assert_eq!(w.rows.iter().map(|r| &r.id).collect::<Vec<_>>(), [&entry.id]);
        // Duplicate with Favorites selected: it stays selected and the copy is chosen.
        w.command(DUPLICATE);
        wait(&mut w)?;
        assert!(status(&w).starts_with(DUPLICATED));
        assert!(w.groups.index() == FAVORITES_LINE && w.rows.len() == 2);
        let copy = w.rows.get(w.entries.index()).ok_or("copy")?.clone();
        assert!(copy.id != entry.id && copy.group_id == entry.group_id);
        // Remove: it leaves the list, and no other entry is chosen in its place.
        w.command(FAVORITE);
        wait(&mut w)?;
        assert!(w.groups.index() == FAVORITES_LINE && w.rows.len() == 1);
        assert!(w.rows.get(w.entries.index()).is_none() && menu(&w).is_none());
        // A new entry goes where it goes for All entries; while it is edited both are grey.
        w.command(NEW);
        assert!(matches!(&w.editing, Some(Target::New(group)) if *group == root));
        assert_eq!(menu(&w), None, "off while editing");
        w.drop_edit();
        // An entry in the recycle bin, a recovered copy and a read-only file: off.
        w.save_structure(Change::DeleteEntry { id: copy.id.clone() }, "Deleted.", false)?;
        wait(&mut w)?;
        let bin = w
            .folders
            .iter()
            .position(|g| g.is_recycle_bin)
            .ok_or("recycle bin")?;
        w.groups.message(LB_SETCURSEL, bin + FIRST_GROUP, 0);
        w.command(GROUP);
        assert!(w.rows.iter().any(|r| r.id == copy.id) && menu(&w).is_none());
        w.groups.message(LB_SETCURSEL, 0, 0);
        w.command(GROUP);
        assert!(menu(&w).is_some());
        w.recovering = true;
        w.detail();
        assert_eq!(menu(&w), None);
        w.recovering = false;
        let path = w.path.clone().ok_or("path")?;
        let original = std::fs::metadata(&path)?.permissions();
        let mut locked = original.clone();
        locked.set_readonly(true);
        std::fs::set_permissions(&path, locked)?;
        w.reload_groups();
        w.refresh();
        assert_eq!(menu(&w), None);
        w.command(DUPLICATE);
        std::fs::set_permissions(&path, original)?;
        assert!(w.writing.is_none() && status(&w).contains("read-only"));
        w.lock();
        assert_eq!(menu(&w), None);
        assert_locked(&w);
        Ok(())
    }

    #[test]
    fn native_a_new_entry_starts_with_the_default_user_name() -> Result<(), Box<dyn std::error::Error>> {
        let dir = scratch()?;
        let mut w = window_on(&dir, "k40_aeskdf10_aes_pw.kdbx", "user.kdbx")?;
        wait(&mut w)?;
        let vault = w.vault.clone().ok_or("session")?;
        let mut settings = vault.database_settings()?;
        settings.default_user_name = "demo.default".into();
        w.save_structure(
            Change::Settings(saving::SettingsChange {
                settings,
                kdf: None,
                cipher: None,
            }),
            "Database settings saved.",
            false,
        )?;
        wait(&mut w)?;
        let count = w.rows.len();
        let user = |w: &Window| {
            w.fields
                .get(1)
                .and_then(|(_, c)| c.input())
                .map(|t| t.to_string())
                .unwrap_or_default()
        };
        // An untouched form has nothing to save, by Save or by a lock.
        w.command(NEW);
        assert_eq!(user(&w), "demo.default");
        w.command(SAVE);
        assert!(w.writing.is_none() && w.editing.is_some());
        let path = w.path.clone().ok_or("path")?;
        let before = std::fs::read(&path)?;
        w.lock();
        assert!(w.writing.is_none() && std::fs::read(&path)? == before);
        let backups = w.backups.clone().ok_or("backups")?;
        assert!(
            !std::fs::read_dir(backups)?
                .flatten()
                .any(|f| f.file_name().to_string_lossy().starts_with("pending-"))
        );
        w.pass.set("demopass");
        w.command(UNLOCK);
        wait(&mut w)?;
        assert_eq!(w.rows.len(), count);
        // Saved with the first real change; a name the user clears stays empty.
        for (title, cleared, want) in [("Kept", false, "demo.default"), ("Cleared", true, "")] {
            w.command(NEW);
            type_field(&w, 0, title)?;
            if cleared {
                type_field(&w, 1, "")?;
            }
            w.command(SAVE);
            wait(&mut w)?;
            let row = w.rows.get(w.entries.index()).ok_or("entry")?;
            assert_eq!(row.title.as_deref(), Some(title));
            assert_eq!(row.user_name.as_deref().unwrap_or(""), want);
        }
        // Editing an existing entry never fills it in.
        w.command(EDIT);
        assert_eq!(user(&w), "");
        Ok(())
    }

    // The title can be visible during creation. The template gives *every*
    // control WS_VISIBLE until WM_INITDIALOG lays out the initial page, so
    // the phone button alone cannot tell a driver that decoding finished.
    fn ready_qr_box() -> Option<HWND> {
        let hwnd = dialog::wait_open(qrbox::TITLE)?;
        let start = Instant::now();
        // SAFETY: this test process's dialog. Only inspect the controls and
        // close the test dialog on timeout, so a failed check cannot hang it.
        unsafe {
            while start.elapsed() < Duration::from_secs(10) {
                if !GetDlgItem(hwnd, 1005).is_null()
                    && IsWindowVisible(GetDlgItem(hwnd, 1004)) != 0
                    && IsWindowVisible(GetDlgItem(hwnd, 1006)) == 0
                    && GetWindowTextLengthW(GetDlgItem(hwnd, 1002)) > 0
                {
                    return Some(hwnd);
                }
                std::thread::sleep(Duration::from_millis(20));
            }
            PostMessageW(hwnd, WM_CLOSE, 0, 0);
        }
        None
    }

    fn answer_setup(text: String, at: Option<usize>) -> std::thread::JoinHandle<bool> {
        std::thread::spawn(move || {
            let find = |title: &str| crate::dialog::wait_open(title).unwrap_or(null_mut());
            // SAFETY: messages to dialogs of this process; the text outlives the call.
            unsafe {
                let Some(prompt) = ready_qr_box() else {
                    return false;
                };
                let edit = GetDlgItem(prompt, 1001);
                SendMessageW(edit, WM_SETTEXT, 0, wide(&text).as_ptr() as isize);
                PostMessageW(prompt, WM_COMMAND, IDOK as usize, 0);
                if let Some(at) = at {
                    let list = find("Store the one-time code");
                    if list.is_null() {
                        return false;
                    }
                    SendMessageW(GetDlgItem(list, 1002), LB_SETCURSEL, at, 0);
                    PostMessageW(list, WM_COMMAND, IDOK as usize, 0);
                }
            }
            true
        })
    }

    #[test]
    fn native_pasted_qr_keeps_passkey_requests_out_of_setup() -> Result<(), Box<dyn std::error::Error>> {
        let _one = CODE_LIST.lock().unwrap_or_else(|e| e.into_inner());
        let _clipboard = clipboard::tests::turn();
        let dir = scratch()?;
        let mut window = window_on(&dir, "k40_aeskdf10_aes_pw.kdbx", "qr.kdbx")?;
        assert!(!item(&window, READ_QR).0);
        wait(&mut window)?;
        assert!(item(&window, READ_QR).0);
        let link = "otpauth://totp/Example:demo?secret=JBSWY3DPEHPK3PXP";
        let fido = format!("FIDO:/{}", "0123456789".repeat(16));
        for (text, phone, direct) in [
            (fido.clone(), true, true),
            (fido, true, false),
            (link.to_owned(), false, false),
        ] {
            let code = qrcode::QrCode::new(text).map_err(|_| "test QR")?;
            let size = (code.width() as u32 + 8) * 6;
            let image = image::GrayImage::from_fn(size, size, |x, y| {
                let dark = (24..size - 24).contains(&x)
                    && (24..size - 24).contains(&y)
                    && code[(x as usize / 6 - 4, y as usize / 6 - 4)] == qrcode::Color::Dark;
                image::Luma([if dark { 0 } else { 255 }])
            });
            let mut png = std::io::Cursor::new(Vec::new());
            image.write_to(&mut png, image::ImageFormat::Png)?;
            assert!(clipboard::tests::put_picture(window.root, png.get_ref()));
            let driver = std::thread::spawn(move || {
                let Some(hwnd) = ready_qr_box() else {
                    return false;
                };
                // SAFETY: drive this process's dialog by messages, with no keyboard input.
                unsafe {
                    let send = |id: i32| SendMessageW(hwnd, WM_COMMAND, id as usize, 0);
                    let finish = |id: i32| {
                        PostMessageW(hwnd, WM_COMMAND, id as usize, 0);
                        let start = Instant::now();
                        while start.elapsed() < Duration::from_secs(5) {
                            if IsWindow(hwnd) == 0 {
                                return true;
                            }
                            std::thread::sleep(Duration::from_millis(20));
                        }
                        PostMessageW(hwnd, WM_CLOSE, 0, 0);
                        false
                    };
                    PostMessageW(hwnd, WM_COMMAND, 1004, 0);
                    let start = Instant::now();
                    let edit = GetDlgItem(hwnd, 1001);
                    while start.elapsed() < Duration::from_secs(10) {
                        if phone && IsWindowVisible(edit) == 0 && IsWindowVisible(GetDlgItem(hwnd, 1006)) != 0
                        {
                            let guide = IsWindowVisible(GetDlgItem(hwnd, 1007)) != 0
                                && IsWindowVisible(GetDlgItem(hwnd, 1005)) == 0
                                && GetWindowTextLengthW(edit) == 0;
                            if direct {
                                return finish(1007) && guide;
                            }
                            send(1006);
                            let shown = IsWindowVisible(GetDlgItem(hwnd, 1005)) != 0
                                && IsWindowVisible(GetDlgItem(hwnd, 1007)) == 0;
                            return finish(IDCANCEL) && guide && shown;
                        }
                        if !phone && IsWindowEnabled(edit) != 0 && GetWindowTextLengthW(edit) > 0 {
                            return finish(IDOK);
                        }
                        std::thread::sleep(Duration::from_millis(20));
                    }
                    send(IDCANCEL);
                }
                false
            });
            let setup = qrbox::prompt(window.root)?;
            assert!(driver.join().unwrap_or(false));
            assert!(if direct {
                matches!(setup, Some(qrbox::Choice::BrowserIntegration))
            } else if phone {
                setup.is_none()
            } else {
                matches!(setup, Some(qrbox::Choice::Setup(s)) if s.uri.as_str() == link)
            });
        }
        Ok(())
    }

    #[test]
    fn native_a_code_is_set_up_and_counts_down_for_every_entry_shown()
    -> Result<(), Box<dyn std::error::Error>> {
        let _one = CODE_LIST.lock().unwrap_or_else(|e| e.into_inner());
        const LINK: &str = "otpauth://totp/Example:demo?secret=JBSWY3DPEHPK3PXP&issuer=Example";
        let dir = scratch()?;
        let mut window = window_on(&dir, "k40_aeskdf10_aes_pw.kdbx", "codes.kdbx")?;
        wait(&mut window)?;
        let shown = code_shown;
        assert_eq!(shown(&window), "");
        // Something else pasted by mistake changes nothing.
        let driver = answer_setup("not a link".into(), None);
        let before = kpz_store::identity(window.path.as_deref().ok_or("path")?)?;
        window.command(CODE_SETUP);
        assert!(driver.join().unwrap_or(false));
        assert!(window.writing.is_none() && status_has(&window, "not a setup link"));
        assert!(before == kpz_store::identity(window.path.as_deref().ok_or("path")?)?);
        // Into the selected entry.
        let first = window.rows.get(window.entries.index()).ok_or("row")?.id.clone();
        let count = window.rows.len();
        let driver = answer_setup(LINK.into(), Some(0));
        window.command(CODE_SETUP);
        assert!(driver.join().unwrap_or(false));
        wait(&mut window)?;
        assert!(status_has(&window, "One-time code stored."));
        assert_eq!(window.rows.len(), count);
        assert!(window.rows.iter().any(|r| r.id == first && r.has_otp));
        // Into a new entry named after the link. The entry has a code now, so a list comes first.
        let list = choose_code_action(0, None);
        let driver = answer_setup(LINK.into(), Some(1));
        window.command(CODE_SETUP);
        assert!(list.join().unwrap_or(false) && driver.join().unwrap_or(false));
        wait(&mut window)?;
        assert_eq!(window.rows.len(), count + 1);
        // The line runs for each entry with a code, not only for the first one shown.
        let with_code: Vec<usize> = (0..window.rows.len())
            .filter(|i| window.rows.get(*i).is_some_and(|r| r.has_otp))
            .collect();
        assert_eq!(with_code.len(), 2);
        for at in with_code {
            window.entries.message(LB_SETCURSEL, at, 0);
            window.command(ENTRY);
            let start = shown(&window);
            assert!(
                start.chars().filter(char::is_ascii_digit).count() > 6,
                "a code is shown"
            );
            assert!(detail_text(&window).contains("One-time code: "));
            tick_for(&mut window, 5, |w| shown(w) != start)?;
        }
        window.command(NEW);
        type_field(&window, 0, "No code")?;
        window.command(SAVE);
        wait(&mut window)?;
        let without = window.rows.iter().position(|r| !r.has_otp).ok_or("plain entry")?;
        window.entries.message(LB_SETCURSEL, without, 0);
        window.command(ENTRY);
        assert_eq!(shown(&window), "");
        window.lock();
        assert_eq!(shown(&window), "");
        Ok(())
    }

    /// Tests opening the code menu or the QR dialog take turns. The drivers
    /// find the window by title, including when another test leaves it idle.
    static CODE_LIST: std::sync::Mutex<()> = std::sync::Mutex::new(());

    /// Pick line `at` of the list for an entry with a code or a passkey, then answer the
    /// question `title` with yes (`None`: no question follows).
    fn choose_code_action(at: usize, title: Option<&'static str>) -> std::thread::JoinHandle<bool> {
        std::thread::spawn(move || {
            let find = |title: &str| crate::dialog::wait_open(title).unwrap_or(null_mut());
            let list = find(CODE_CHOICE);
            if list.is_null() {
                return false;
            }
            // SAFETY: messages to dialogs of this process.
            unsafe {
                SendMessageW(GetDlgItem(list, 1002), LB_SETCURSEL, at, 0);
                PostMessageW(list, WM_COMMAND, IDOK as usize, 0);
                if let Some(title) = title {
                    let question = find(title);
                    if question.is_null() {
                        return false;
                    }
                    PostMessageW(question, WM_COMMAND, IDYES as usize, 0);
                }
            }
            true
        })
    }

    #[test]
    fn native_a_code_and_a_passkey_are_removed() -> Result<(), Box<dyn std::error::Error>> {
        let _one = CODE_LIST.lock().unwrap_or_else(|e| e.into_inner());
        let dir = scratch()?;
        let mut window = window_on(&dir, "k40_aeskdf10_aes_pw.kdbx", "remove.kdbx")?;
        wait(&mut window)?;
        let id = window.rows.get(window.entries.index()).ok_or("row")?.id.clone();
        let vault = window.vault.clone().ok_or("vault")?;
        let now = 1_800_000_000;
        vault.apply(
            kpz_ffi::Command::CreatePasskey {
                group_id: None,
                entry_id: Some(id.clone()),
                rp_id: "example.org".into(),
                user_name: "demo".into(),
                user_handle: vec![1, 2, 3],
            },
            now,
        )?;
        vault.apply(
            kpz_ffi::Command::SetUpOneTimeCode {
                group_id: None,
                entry_id: Some(id.clone()),
                uri: SecretString::new("otpauth://totp/x?secret=JBSWY3DPEHPK3PXP".into()),
            },
            now,
        )?;
        window.refresh();
        let has = |w: &Window| {
            w.rows
                .iter()
                .find(|r| r.id == id)
                .map(|r| (r.has_otp, r.has_passkey))
        };
        assert_eq!(has(&window), Some((true, true)));
        for (at, title, after, said) in [
            (2, "Remove one-time code", (false, true), "One-time code removed."),
            (2, "Remove passkey", (false, false), "Passkey removed."),
        ] {
            let at_row = window.rows.iter().position(|r| r.id == id).ok_or("row")?;
            window.entries.message(LB_SETCURSEL, at_row, 0);
            window.command(ENTRY);
            let driver = choose_code_action(at, Some(title));
            window.command(CODE_SETUP);
            assert!(driver.join().unwrap_or(false));
            wait(&mut window)?;
            assert!(status_has(&window, said));
            assert_eq!(has(&window), Some(after));
        }
        Ok(())
    }

    #[test]
    fn altgr_types_and_never_runs_a_shortcut() -> Result<(), Box<dyn std::error::Error>> {
        let dir = scratch()?;
        let mut window = window_on(&dir, "k40_aeskdf10_aes_pw.kdbx", "altgr.kdbx")?;
        wait(&mut window)?;
        window.command(NEW);
        let press = |window: &mut Window, keys: &[u16], key: u16| {
            let mut state = [0u8; 256];
            for held in keys {
                if let Some(slot) = state.get_mut(usize::from(*held)) {
                    *slot = 0x80;
                }
            }
            // SAFETY: the key state of this thread only, a buffer of the size it needs.
            unsafe { SetKeyboardState(state.as_ptr()) };
            let handled = window.keyboard(&MSG {
                hwnd: window.pass.0,
                message: WM_KEYDOWN,
                wParam: usize::from(key),
                ..Default::default()
            });
            // SAFETY: as above.
            unsafe { SetKeyboardState([0u8; 256].as_ptr()) };
            handled
        };
        for key in [
            VK_L,
            VK_S,
            VK_G,
            VK_E,
            VK_N,
            VK_OEM_COMMA,
            VK_D,
            VK_O,
            VK_F,
            VK_B,
            VK_C,
            VK_T,
        ] {
            assert!(!press(&mut window, &[VK_CONTROL, VK_MENU], key), "{key}");
        }
        assert!(window.vault.is_some() && window.editing.is_some());
        window.drop_edit();
        assert!(press(&mut window, &[VK_CONTROL], VK_B));
        assert!(status_has(&window, "Username copied.") || status_has(&window, "Cannot copy"));
        assert!(press(&mut window, &[VK_CONTROL], VK_L));
        assert_locked(&window);
        Ok(())
    }

    /// Escape goes one step back and never locks: that is Ctrl+L.
    #[test]
    fn escape_cancels_the_edit_then_clears_the_search_and_never_locks() -> Result<(), Failed> {
        let dir = scratch()?;
        let mut w = window_on(&dir, "k40_aeskdf10_aes_pw.kdbx", "escape.kdbx")?;
        wait(&mut w)?;
        let escape = |w: &mut Window| {
            w.keyboard(&MSG {
                hwnd: w.find.0,
                message: WM_KEYDOWN,
                wParam: usize::from(VK_ESCAPE),
                ..Default::default()
            })
        };
        let all = w.rows.len();
        w.find.set("no-match-unique-query");
        w.command(FIND);
        assert!(w.rows.is_empty() && all > 0);
        w.command(NEW);
        type_field(&w, 0, "typed")?;
        // Typed text is a question first, and No keeps it.
        let answer = |button: i32| {
            std::thread::spawn(move || {
                let dialog = dialog::wait_open("Unsaved changes")? as usize;
                // SAFETY: a posted message to a dialog of this process.
                let sent = unsafe { PostMessageW(dialog as HWND, WM_COMMAND, button as usize, 0) };
                (sent != 0).then_some(())
            })
        };
        let no = answer(IDNO);
        assert!(escape(&mut w) && w.editing.is_some());
        assert_eq!(no.join().ok().flatten(), Some(()));
        assert!(w.fields[0].1.input().is_some_and(|t| t.as_str() == "typed"));
        let yes = answer(IDYES);
        assert!(escape(&mut w) && w.editing.is_none() && w.vault.is_some());
        assert_eq!(yes.join().ok().flatten(), Some(()));
        assert_eq!(status(&w), "Edit cancelled.");
        // An untouched form goes without one.
        w.command(NEW);
        assert!(escape(&mut w) && w.editing.is_none());
        assert!(w.rows.is_empty(), "the search is still there");
        assert!(escape(&mut w));
        w.command(FIND);
        assert!(w.find.input().is_some_and(|q| q.is_empty()) && w.rows.len() == all);
        // Nothing left to go back from.
        assert!(!escape(&mut w) && w.vault.is_some());
        w.lock();
        assert!(!escape(&mut w));
        Ok(())
    }

    /// Answer the update questions as they come, and say what they asked.
    fn answer_updates(buttons: Vec<i32>) -> std::thread::JoinHandle<Vec<String>> {
        std::thread::spawn(move || {
            let mut asked = Vec::new();
            for button in buttons {
                let Some(dialog) = dialog::wait_open("KeePassZero update") else {
                    break;
                };
                let mut text = [0u16; 512];
                // SAFETY: queries and a posted message to a dialog of this process.
                unsafe {
                    let label = GetWindow(dialog, GW_CHILD);
                    let n = SendMessageW(label, WM_GETTEXT, text.len(), text.as_mut_ptr() as isize);
                    asked.push(String::from_utf16_lossy(text.get(..n as usize).unwrap_or(&[])));
                    PostMessageW(dialog, WM_COMMAND, button as usize, 0);
                    while IsWindow(dialog) != 0 {
                        std::thread::sleep(Duration::from_millis(10));
                    }
                }
            }
            asked
        })
    }

    #[test]
    #[allow(clippy::indexing_slicing)]
    fn native_an_update_is_offered_downloaded_and_installed_after_every_window_closed() -> Result<(), Failed>
    {
        use update::{Said, tests as script};
        let dir = scratch()?;
        let open = window_on(&dir, "k40_aeskdf10_aes_pw.kdbx", "update.kdbx")?;
        let mut windows = vec![open, Window::create().ok_or("no Windows desktop")?];
        wait(&mut windows[0])?;
        let known = "99.0.0".to_owned();
        let menu = |w: &Window| {
            w.menus.name(UPDATE, &update::menu_text());
            let mut text = [0u16; 64];
            // SAFETY: a query of this window's menu; the buffer has the length passed.
            let n =
                unsafe { GetMenuStringW(w.menus.main, UPDATE as u32, text.as_mut_ptr(), 64, MF_BYCOMMAND) };
            String::from_utf16_lossy(text.get(..n as usize).unwrap_or(&[]))
        };

        // The portable version opens the download page, and only if told to.
        let driver = answer_updates(vec![IDNO, IDYES]);
        windows[0].command(UPDATE);
        assert!(OPENED.with_borrow(Vec::is_empty));
        windows[0].command(UPDATE);
        assert_eq!(OPENED.take(), [update::DOWNLOADS]);
        assert!(
            driver
                .join()
                .map_err(|_| "driver")?
                .iter()
                .all(|t| t.contains("portable"))
        );

        script::WAY.set(Some(update::Way::Own));
        // The question of the first start was closed without an answer: the menu works all the same.
        assert!(!settings::current().update_asked);
        update::with(|s| s.asked = true);
        let say = |command, said: Vec<Said>| script::SCRIPT.with_borrow_mut(|s| s.push((command, said)));
        // Nothing new, and a problem, are told to one who asked.
        say("check", vec![Said::Current]);
        say("check", vec![Said::Failed("No connection.", true)]);
        let driver = answer_updates(vec![IDOK, IDOK]);
        for _ in 0..2 {
            windows[0].command(UPDATE);
            assert_eq!(status(&windows[0]), "Looking for updates…");
            windows[0].follow_update();
        }
        let told = driver.join().map_err(|_| "driver")?;
        assert!(told[0].contains("is the newest version") && told[1] == "No connection.");

        // No to the installation: the update stays in the menu of every window.
        say("check", vec![Said::Newer(known.clone())]);
        say("download", vec![Said::Progress(50), Said::Ready(known.clone())]);
        let driver = answer_updates(vec![IDYES, IDNO]);
        windows[0].command(UPDATE);
        windows[1].follow_update();
        assert_eq!(settings::current().update_seen.as_deref(), Some("99.0.0"));
        windows[1].follow_update();
        assert_eq!(status(&windows[1]), "Downloading the update… 50%");
        windows[1].follow_update();
        let told = driver.join().map_err(|_| "driver")?;
        assert!(told[0].contains("99.0.0 is available") && told[1].contains("Install KeePassZero 99.0.0"));
        assert!(menu(&windows[0]).starts_with("Install the") && windows[0].vault.is_some());

        // Another KeePassZero would keep the program file busy.
        script::OTHERS.set(Some(update::Others::Yes));
        let driver = answer_updates(vec![IDYES, IDOK]);
        windows[0].command(UPDATE);
        assert!(driver.join().map_err(|_| "driver")?[1].contains("more than once"));
        assert!(step(&mut windows) && windows.len() == 2);
        script::OTHERS.set(Some(update::Others::Maybe));
        let driver = answer_updates(vec![IDYES, IDNO]);
        windows[0].command(UPDATE);
        assert!(driver.join().map_err(|_| "driver")?[1].contains("Another user"));
        assert!(step(&mut windows) && windows.len() == 2 && !update::with(|s| s.closing));

        // The check of the next day does not throw away what is downloaded.
        for (said, kept) in [
            (Said::Newer(known.clone()), true),
            (Said::Failed("No connection.", true), true),
            (Said::Newer("99.1.0".into()), false),
        ] {
            update::with(|s| {
                s.by_hand = false;
                s.ready = Some(known.clone());
                script::SCRIPT.with_borrow_mut(|s| s.push(("check", vec![said])));
                s.job = Some(update::Job::start("check"));
            });
            let _ = settings::update(|s| s.update_seen = Some("99.1.0".into()));
            windows[0].follow_update();
            let text = menu(&windows[0]);
            assert!(
                text.starts_with(if kept { "Install the" } else { "Get the" }),
                "{text}"
            );
        }
        update::with(|s| (s.found, s.ready) = (Some(known.clone()), Some(known.clone())));

        // A window that does not close calls it off, and comes to light if it was hidden.
        // SAFETY: hides a window of this thread.
        unsafe { ShowWindow(windows[0].root, SW_HIDE) };
        windows[1].closing = true;
        update::with(|s| s.closing = true);
        let driver = answer_updates(vec![IDOK]);
        assert!(step(&mut windows) && !update::with(|s| s.closing) && !SHUTTING_DOWN.get());
        assert!(driver.join().map_err(|_| "driver")?[0].contains("not installed"));
        step(&mut windows);
        // SAFETY: a query about a window of this thread.
        assert!(unsafe { IsWindowVisible(windows[0].root) } != 0);
        windows[1].closing = false;

        // Yes: every window locks and closes, then the setup may start.
        script::OTHERS.set(Some(update::Others::No));
        let driver = answer_updates(vec![IDYES]);
        windows[0].command(UPDATE);
        assert!(driver.join().is_ok());
        // A file that was opened while the question was there does not call it off.
        std::fs::copy(fixture("k40_aeskdf10_aes_pw.kdbx"), dir.0.join("late.kdbx"))?;
        REQUESTS.with_borrow_mut(|r| {
            r.extend([Request::Given(dir.0.join("late.kdbx")), Request::NewWindow]);
        });
        assert!(!step(&mut windows) && windows.is_empty());
        assert!(update::with(|s| s.closing));
        REQUESTS.take();
        assert!(settings::current().update_installing.is_none());
        update::finish();
        assert_eq!(settings::current().update_installing.as_deref(), Some("99.0.0"));
        assert!(update::outcome().is_some_and(|t| t.contains("not installed")));
        script::WAY.set(None);
        Ok(())
    }

    /// Press a key as the message loop gives it, with `held` down.
    fn press_key(w: &mut Window, at: HWND, message: u32, held: &[u16], key: u16) -> bool {
        let mut state = [0u8; 256];
        for held in held {
            if let Some(slot) = state.get_mut(usize::from(*held)) {
                *slot = 0x80;
            }
        }
        // SAFETY: the key state of this thread only, a buffer of the size it needs.
        unsafe { SetKeyboardState(state.as_ptr()) };
        let handled = w.keyboard(&MSG {
            hwnd: at,
            message,
            wParam: usize::from(key),
            ..Default::default()
        });
        // SAFETY: as above.
        unsafe { SetKeyboardState([0u8; 256].as_ptr()) };
        handled
    }

    #[test]
    fn native_the_keyboard_comes_back_and_a_save_does_not_stop_a_lock() -> Result<(), Failed> {
        let dir = scratch()?;
        let mut w = window_on(&dir, "k40_aeskdf10_aes_pw.kdbx", "focus.kdbx")?;
        wait(&mut w)?;
        // SAFETY: the window of this test is shown and gets the keyboard of this thread.
        unsafe {
            ShowWindow(w.root, SW_SHOW);
            SetActiveWindow(w.root);
        }
        let focus = || unsafe { GetFocus() };
        let (entries, find, root) = (w.entries.0, w.find.0, w.root);
        w.entries.focus();
        w.keep_focus();
        // A dialog closed, or the user came back from another program.
        // SAFETY: plain changes of focus on this thread, here and below.
        unsafe { SetFocus(w.root) };
        w.keep_focus();
        assert_eq!(focus(), w.entries.0);
        // A control that had the keyboard was switched off for a while.
        w.entries.enable(false);
        unsafe { SetFocus(null_mut()) };
        w.keep_focus();
        assert!(!focus().is_null() && focus() != w.entries.0);
        w.entries.enable(true);
        unsafe { SetFocus(w.root) };
        w.focused = w.entries.0;
        w.keep_focus();
        assert_eq!(focus(), w.entries.0);

        // Ctrl with a letter that is no command does not look for a line with it.
        for key in [VK_S, VK_P, VK_M] {
            assert!(press_key(&mut w, entries, WM_KEYDOWN, &[VK_CONTROL], key));
        }
        assert!(!press_key(&mut w, find, WM_KEYDOWN, &[VK_CONTROL], VK_P));

        // Tab goes through the notes in both directions.
        w.command(NEW);
        let notes = w.fields.get(4).ok_or("notes")?.1;
        notes.focus();
        assert!(press_key(&mut w, notes.0, WM_KEYDOWN, &[], VK_TAB));
        assert_eq!(focus(), w.tags.0);
        notes.focus();
        assert!(press_key(&mut w, notes.0, WM_KEYDOWN, &[VK_SHIFT], VK_TAB));
        assert!(focus() != notes.0 && focus() != w.tags.0);
        assert!(notes.input().is_some_and(|t| t.is_empty()));

        // While a save runs no control has the keyboard: Windows sends a system key.
        type_field(&w, 0, "Saved while locking")?;
        w.command(SAVE);
        assert!(w.writing.is_some());
        unsafe { SetFocus(null_mut()) };
        assert!(!press_key(
            &mut w,
            root,
            WM_SYSKEYDOWN,
            &[VK_CONTROL, VK_MENU],
            VK_L
        ));
        assert!(press_key(&mut w, root, WM_SYSKEYDOWN, &[VK_CONTROL], VK_L));
        wait(&mut w)?;
        assert!(w.vault.is_none());
        w.pass.set("demopass");
        w.command(UNLOCK);
        wait(&mut w)?;
        assert!(
            w.rows
                .iter()
                .any(|r| r.title.as_deref() == Some("Saved while locking"))
        );
        Ok(())
    }

    #[test]
    fn native_the_form_keeps_what_the_record_of_an_entry_leaves_out() -> Result<(), Failed> {
        let dir = scratch()?;
        let mut w = window_on(&dir, "k40_aeskdf10_aes_pw.kdbx", "whole.kdbx")?;
        wait(&mut w)?;
        let (site, other) = ("https://bob:t3st@nas.example/x", "https://amy:t3st@b.example/"); // made up; privacy-check: allow
        let id = add_entry(
            &mut w,
            &[
                ("Title", "Whole", false),
                ("URL", site, false),
                ("KP2A_URL", other, false),
                ("password", "zz", false),
            ],
        )?;
        let stored = |w: &Window, name: &str| -> Result<Vec<u8>, Failed> {
            Ok(w.vault
                .as_ref()
                .ok_or("session")?
                .reveal(id.clone(), name.to_owned())?)
        };
        w.go_to_entry(&id);
        w.command(EDIT);
        // The box holds the whole address; the list of fields does not show the secrets.
        assert_eq!(
            w.fields.get(2).ok_or("url")?.1.input().ok_or("text")?.as_str(),
            site
        );
        let lines = list_text(w.cf_list);
        assert!(lines.contains("KP2A_URL = https://amy@b.example/")); // made up; privacy-check: allow
        assert!(lines.contains("password  (hidden)") && !lines.contains("t3st") && !lines.contains("zz"));
        assert!(w.edits()?.is_empty(), "opening the form changes nothing");
        // A new name keeps the value, and an edited address its password.
        w.custom
            .iter_mut()
            .find(|c| c.name == "KP2A_URL")
            .ok_or("address")?
            .name = "KP2A_URL_1".into();
        type_field(&w, 2, &format!("{site}1"))?;
        w.command(SAVE);
        wait(&mut w)?;
        assert_eq!(stored(&w, "URL")?, format!("{site}1").as_bytes());
        assert_eq!(stored(&w, "KP2A_URL_1")?, other.as_bytes());
        assert_eq!(stored(&w, "password")?, b"zz");
        // The hidden value can be protected.
        w.go_to_entry(&id);
        w.command(EDIT);
        let at = w.custom.iter().position(|c| c.name == "password").ok_or("row")?;
        w.cf_list.message(LB_SETCURSEL, at, 0);
        w.command(CF_PROTECT);
        assert!(!list_text(w.cf_list).contains("zz"));
        w.command(SAVE);
        wait(&mut w)?;
        assert_eq!(stored(&w, "password")?, b"zz");
        let entry = w.vault.as_ref().ok_or("session")?.entry(id.clone())?;
        assert!(entry.fields.iter().any(|f| f.name == "password" && f.protected));
        Ok(())
    }

    #[test]
    fn native_a_new_database_that_cannot_be_written_leaves_no_trace() -> Result<(), Failed> {
        let dir = scratch()?;
        let mut w = Window::create().ok_or("no Windows desktop")?;
        w.backups = Some(dir.0.join("backups"));
        let path = dir.0.join("gone").join("a.kdbx");
        w.create_database(newdb::Request {
            path: path.clone(),
            name: "a".into(),
            key: newdb::KeyRequest {
                password: Some(SecretBytes::new(b"pw".to_vec())),
                key: newdb::KeyChoice::None,
            },
            hardware: None,
        });
        wait(&mut w)?;
        assert!(w.vault.is_none() && w.path.is_none() && w.page() == Page::Start);
        assert!(
            w.status
                .input()
                .is_some_and(|s| s.starts_with("Cannot write the new file"))
        );
        assert!(
            !settings::current()
                .recent
                .iter()
                .any(|r| Some(r.as_str()) == path.to_str())
        );
        Ok(())
    }

    #[test]
    fn native_a_stopped_new_database_does_not_change_the_next_unlock() -> Result<(), Failed> {
        let dir = scratch()?;
        let mut w = Window::create().ok_or("no Windows desktop")?;
        w.backups = Some(dir.0.join("backups"));
        w.create_database(newdb::Request {
            path: dir.0.join("new.kdbx"),
            name: "a".into(),
            key: newdb::KeyRequest {
                password: Some(SecretBytes::new(b"pw".to_vec())),
                key: newdb::KeyChoice::None,
            },
            hardware: None,
        });
        assert!(w.making);
        w.command(CANCEL);
        assert!(w.pending.is_none() && w.path.is_none() && w.page() == Page::Start);
        // A wrong password for another file stays on its page.
        let other = dir.0.join("other.kdbx");
        std::fs::copy(fixture("k40_aeskdf10_aes_pw.kdbx"), &other)?;
        w.choose_path(other.clone(), false);
        w.pass.set("wrong");
        w.command(UNLOCK);
        wait(&mut w)?;
        assert_eq!(w.path.as_deref(), Some(other.as_path()));
        assert!(w.vault.is_none() && w.page() != Page::Start);
        Ok(())
    }

    #[test]
    fn down_and_enter_go_from_the_search_to_the_entries() -> Result<(), Failed> {
        let dir = scratch()?;
        let mut w = window_on(&dir, "k40_aeskdf10_aes_pw.kdbx", "down.kdbx")?;
        wait(&mut w)?;
        let press = |w: &mut Window, key: u16| {
            w.keyboard(&MSG {
                hwnd: w.find.0,
                message: WM_KEYDOWN,
                wParam: usize::from(key),
                ..Default::default()
            })
        };
        for key in [VK_DOWN, VK_RETURN] {
            w.find.focus();
            assert!(press(&mut w, key));
            assert_eq!(unsafe { GetFocus() }, w.entries.0);
        }
        // Nothing to go to.
        w.find.set("no-match-unique-query");
        w.command(FIND);
        w.find.focus();
        assert!(!press(&mut w, VK_DOWN));
        assert_eq!(unsafe { GetFocus() }, w.find.0);
        Ok(())
    }

    #[test]
    fn another_database_goes_back_to_the_start_and_keeps_nothing_typed() -> Result<(), Failed> {
        let mut w = Window::create().ok_or("no Windows desktop")?;
        assert!(w.page() == Page::Start && !shown(w.pass) && shown(w.open));
        w.choose_path(fixture("k40_aeskdf10_aes_pw.kdbx"), false);
        assert!(w.page() == Page::Unlock && shown(w.pass) && !shown(w.open));
        w.pass.set("typed");
        w.command(EYE);
        assert_eq!(w.pass.message(EM_GETPASSWORDCHAR, 0, 0), 0, "shown as text");
        w.command(BACK);
        assert!(w.page() == Page::Start && w.path.is_none() && shown(w.open));
        assert!(w.pass.input().is_some_and(|t| t.is_empty()));
        assert!(w.pass.message(EM_GETPASSWORDCHAR, 0, 0) != 0, "dots again");
        Ok(())
    }

    #[test]
    fn a_password_shown_while_typing_is_hidden_again_after_a_while() -> Result<(), Failed> {
        let dir = scratch()?;
        let mut w = window_on(&dir, "k40_aeskdf10_aes_pw.kdbx", "eye.kdbx")?;
        wait(&mut w)?;
        let dots = |w: &Window| {
            w.fields
                .get(3)
                .map(|f| f.1.message(EM_GETPASSWORDCHAR, 0, 0) != 0)
        };
        w.command(NEW);
        assert_eq!(dots(&w), Some(true));
        w.command(EYE_FORM);
        assert_eq!(dots(&w), Some(false));
        w.eyes.set(Instant::now().checked_sub(REVEAL));
        w.tick();
        assert_eq!(dots(&w), Some(true));
        // Leaving the form hides it too.
        w.command(EYE_FORM);
        w.drop_edit();
        assert_eq!(dots(&w), Some(true));
        Ok(())
    }

    #[test]
    fn a_shown_password_is_copied_the_programs_way() -> Result<(), Failed> {
        let _turn = clipboard::tests::turn();
        let dir = scratch()?;
        let mut w = window_on(&dir, "k40_aeskdf10_aes_pw.kdbx", "copyshown.kdbx")?;
        wait(&mut w)?;
        w.command(NEW);
        type_field(&w, 3, "made-up typed")?;
        let input = w.fields.get(3).ok_or("field")?.1;
        let run = |w: Window| -> Result<Window, Failed> {
            let mut windows = vec![w];
            step(&mut windows);
            Ok(windows.pop().ok_or("window")?)
        };
        // As dots, nothing leaves the box.
        input.message(EM_SETSEL, 0, 7);
        input.message(WM_COPY, 0, 0);
        let mut w = run(w)?;
        assert!(!w.clipboard.holds());
        w.command(EYE_FORM);
        input.message(WM_COPY, 0, 0);
        let w = run(w)?;
        assert!(w.clipboard.holds() && status(&w).starts_with("Copied. Clears in"));
        assert_eq!(
            input.input().as_deref().map(String::as_str),
            Some("made-up typed")
        );
        input.message(EM_SETSEL, 0, 7);
        input.message(WM_CUT, 0, 0);
        let mut w = run(w)?;
        assert_eq!(input.input().as_deref().map(String::as_str), Some(" typed"));
        w.drop_edit();
        w.lock();
        // Another program can hold the clipboard for a moment; every tick tries again.
        let start = Instant::now();
        while w.clipboard.holds() && start.elapsed() < Duration::from_secs(5) {
            w.tick();
        }
        assert!(!w.clipboard.holds());
        Ok(())
    }

    #[test]
    fn tab_goes_through_the_editor_from_top_to_bottom() -> Result<(), Box<dyn std::error::Error>> {
        let dir = scratch()?;
        let mut window = window_on(&dir, "k40_aeskdf10_aes_pw.kdbx", "tab.kdbx")?;
        wait(&mut window)?;
        window.command(NEW);
        let inputs = window.fields.map(|(_, input)| input);
        let [title, user, site, password, notes] = inputs;
        let expected = [
            title,
            user,
            password,
            window.form_eye,
            window.generate,
            site,
            notes,
            window.tags,
            window.expires_on,
            window.cf_add,
            window.discard,
            window.save,
        ];
        let mut at = title.0;
        for (i, control) in expected.iter().enumerate() {
            assert!(at == control.0, "stop {i}");
            // SAFETY: a query on live controls of this thread.
            at = unsafe { GetNextDlgTabItem(window.root, at, 0) };
        }
        window.drop_edit();
        window.lock();
        Ok(())
    }

    use super::panes::MK_LBUTTON;

    /// A database with the group Outer in the root and Inner in that, and their numbers.
    fn nested(dir: &Scratch, copy: &str) -> Result<(Window, String, String), Failed> {
        let mut w = window_on(dir, "k40_aeskdf10_aes_pw.kdbx", copy)?;
        wait(&mut w)?;
        let mut parent = w.folders.first().ok_or("root")?.id.clone();
        for name in ["Outer", "Inner"] {
            let name = name.to_owned();
            w.save_structure(
                Change::AddGroup {
                    parent,
                    name: name.clone(),
                },
                "Added.",
                false,
            )?;
            wait(&mut w)?;
            parent = w
                .folders
                .iter()
                .find(|g| g.name == name)
                .ok_or("group")?
                .id
                .clone();
        }
        let outer = w
            .folders
            .iter()
            .find(|g| g.name == "Outer")
            .ok_or("outer")?
            .id
            .clone();
        Ok((w, outer, parent))
    }

    /// Where the middle of the lower part of a line is, for a mouse message; `x` in pixels.
    fn point(list: Control, line: usize, x: i32) -> isize {
        let mut r = RECT::default();
        list.message(LB_GETITEMRECT, line, (&raw mut r) as isize);
        ((r.bottom - px(10)) as isize) << 16 | (x as isize & 0xFFFF)
    }

    fn granted(w: &mut Window) -> Vec<Wish> {
        let wishes = w.panes.wishes.take();
        for wish in wishes.clone() {
            w.grant(wish);
        }
        wishes
    }

    #[test]
    fn groups_open_and_close_and_stay_so() -> Result<(), Failed> {
        let dir = scratch()?;
        let (mut w, outer, inner) = nested(&dir, "fold.kdbx")?;
        let line = |w: &Window, id: &str| Place::Group(id.to_owned()).line(&w.lines, &w.tag_lines);
        let all = w.lines.len();
        assert!(all == w.folders.len(), "a small tree starts open");
        // The arrow, without choosing the line.
        w.groups.message(LB_SETCURSEL, 0, 0);
        let at = line(&w, &outer).ok_or("line")?;
        let arrow = point(w.groups, at, px(8 + 18 + 14 - 7));
        w.groups.message(WM_LBUTTONDOWN, MK_LBUTTON, arrow);
        w.groups.message(WM_LBUTTONUP, 0, arrow);
        assert_eq!(granted(&mut w), [Wish::Turn(outer.clone())]);
        assert!(line(&w, &inner).is_none() && w.lines.len() == all - 1 && w.groups.index() == 0);
        assert!(list_text(w.groups).contains("Outer, closed"));
        // Showing what is in it opens it; closing it takes the choice to what is left.
        assert!(w.go_to(&Place::Group(inner.clone())) && w.place() == Place::Group(inner.clone()));
        w.fold(&outer, true);
        assert!(w.place() == Place::Group(outer.clone()));
        // Right opens, then goes in; Left goes out, then closes.
        for (left, place, lines) in [
            (false, &outer, all),
            (false, &inner, all),
            (false, &inner, all),
            (true, &outer, all),
            (true, &outer, all - 1),
        ] {
            w.fold_by_key(left);
            assert!(w.place() == Place::Group(place.clone()) && w.lines.len() == lines);
        }
        // A save and a lock leave it closed.
        w.save_structure(
            Change::RenameGroup {
                id: outer.clone(),
                name: "Other".into(),
            },
            "Renamed.",
            false,
        )?;
        wait(&mut w)?;
        assert!(line(&w, &inner).is_none() && w.folders.len() == all);
        w.lock();
        assert!(w.lines.is_empty());
        w.pass.set("demopass");
        w.command(UNLOCK);
        wait(&mut w)?;
        assert!(line(&w, &inner).is_none() && w.folders.len() == all);
        w.lock();
        Ok(())
    }

    #[test]
    fn an_entry_and_a_group_are_dragged_onto_a_group() -> Result<(), Failed> {
        let dir = scratch()?;
        let (mut w, outer, inner) = nested(&dir, "drag.kdbx")?;
        // SAFETY: a plain move of a window of this test.
        unsafe {
            SetWindowPos(
                w.root,
                null_mut(),
                0,
                0,
                px(1200),
                px(900),
                SWP_NOZORDER | SWP_NOACTIVATE,
            )
        };
        w.layout();
        w.groups.message(LB_SETCURSEL, 0, 0);
        w.refresh();
        // From a line of one list to a line of the groups, in two steps as a hand does.
        let drag = |w: &Window, from: Control, line: usize, onto: &str, drop: bool| -> Result<(), Failed> {
            let to = Place::Group(onto.to_owned())
                .line(&w.lines, &w.tag_lines)
                .ok_or("onto")?;
            let start = point(from, line, px(60));
            from.message(WM_LBUTTONDOWN, MK_LBUTTON, start);
            from.message(WM_MOUSEMOVE, MK_LBUTTON, start + 1);
            assert!(!w.panes.dragging(), "a hand that shakes drags nothing");
            let end = point(w.groups, to, px(60));
            let mut p = POINT {
                x: end as i16 as i32,
                y: (end >> 16) as i16 as i32,
            };
            // SAFETY: plain queries of two lists of this window.
            unsafe {
                ClientToScreen(w.groups.0, &mut p);
                ScreenToClient(from.0, &mut p);
            }
            let end = (p.y as isize) << 16 | (p.x as isize & 0xFFFF);
            from.message(WM_MOUSEMOVE, MK_LBUTTON, end);
            assert!(w.panes.dragging());
            if !drop {
                w.panes.end_drag();
            }
            from.message(WM_LBUTTONUP, 0, end);
            assert!(!w.panes.dragging());
            Ok(())
        };
        let entry = w.rows.first().ok_or("entry")?.clone();
        drag(&w, w.entries, 0, &inner, false)?;
        assert!(granted(&mut w).is_empty(), "given up");
        drag(&w, w.entries, 0, &entry.group_id, true)?;
        assert!(granted(&mut w).is_empty(), "it is there already");
        // The lines change under the mouse: nothing is taken until it is looked at again.
        let start = point(w.entries, 0, px(60));
        let hold = |w: &Window| -> Result<isize, Failed> {
            let at = Place::Group(inner.clone())
                .line(&w.lines, &w.tag_lines)
                .ok_or("line")?;
            let over = point(w.groups, at, px(60));
            let mut p = POINT {
                x: over as i16 as i32,
                y: (over >> 16) as i16 as i32,
            };
            // SAFETY: plain queries of two lists of this window.
            unsafe {
                ClientToScreen(w.groups.0, &mut p);
                ScreenToClient(w.entries.0, &mut p);
            }
            Ok((p.y as isize) << 16 | (p.x as isize & 0xFFFF))
        };
        for looked in [false, true] {
            w.entries.message(WM_LBUTTONDOWN, MK_LBUTTON, start);
            let over = hold(&w)?;
            w.entries.message(WM_MOUSEMOVE, MK_LBUTTON, over);
            assert!(w.panes.dragging() && w.reload_groups());
            if looked {
                w.entries.message(WM_TIMER, panes::DRAG_TIMER, 0);
            }
            w.entries.message(WM_LBUTTONUP, 0, over);
            assert_eq!(w.panes.wishes.take().len(), usize::from(looked));
        }
        // Below the last line there is nothing.
        let last = w.groups.message(LB_GETCOUNT, 0, 0) as usize - 1;
        let end = point(w.groups, last, px(60));
        assert_eq!(theme::line_at(w.groups.0, end), Some(last));
        assert_eq!(theme::line_at(w.groups.0, end + ((px(30) as isize) << 16)), None);
        drag(&w, w.entries, 0, &inner, true)?;
        assert_eq!(granted(&mut w).len(), 1);
        wait(&mut w)?;
        let now = |w: &Window| {
            w.rows
                .iter()
                .find(|r| r.id == entry.id)
                .map(|r| r.group_id.clone())
        };
        assert_eq!(now(&w), Some(inner.clone()));
        assert!(status(&w).contains("Entry moved."), "{}", status(&w));
        // A group: not into itself, but up to the root.
        let root = w.folders.first().ok_or("root")?.id.clone();
        let line = |w: &Window, id: &str| Place::Group(id.to_owned()).line(&w.lines, &w.tag_lines);
        let (at_outer, at_inner) = (line(&w, &outer).ok_or("line")?, line(&w, &inner).ok_or("line")?);
        drag(&w, w.groups, at_outer, &inner, true)?;
        assert!(granted(&mut w).is_empty());
        drag(&w, w.groups, at_inner, &root, true)?;
        granted(&mut w);
        wait(&mut w)?;
        let moved = w.folders.iter().find(|g| g.id == inner).ok_or("inner")?;
        assert_eq!(moved.parent_id.as_ref(), Some(&root));
        // The root stays, and nothing moves while an entry is edited.
        let at_root = line(&w, &root).ok_or("line")?;
        let start = point(w.groups, at_root, px(60));
        w.groups.message(WM_LBUTTONDOWN, MK_LBUTTON, start);
        w.groups
            .message(WM_MOUSEMOVE, MK_LBUTTON, start + px(40) as isize);
        assert!(!w.panes.dragging());
        w.groups.message(WM_LBUTTONUP, 0, start);
        w.command(NEW);
        w.grant(Wish::Drop {
            what: Carried::Group(inner),
            onto: outer.clone(),
        });
        assert!(w.writing.is_none());
        w.grant(Wish::Turn(root));
        assert!(w.lines.len() == w.folders.len(), "nor closes");
        w.drop_edit();
        w.lock();
        Ok(())
    }

    #[test]
    fn the_letter_of_an_icon_that_cannot_be_read_follows_the_title() -> Result<(), Failed> {
        let dir = scratch()?;
        let mut window = window_on(&dir, "k40_aeskdf10_aes_pw.kdbx", "letter.kdbx")?;
        wait(&mut window)?;
        window.command(NEW);
        window.entry_icon.custom = Some("missing".into());
        window.show_icon();
        assert!(widgets::tile_is_blank(window.icon_button.0));
        type_field(&window, 0, "Made up")?;
        window.command(TITLE_FIELD);
        assert!(!widgets::tile_is_blank(window.icon_button.0));
        window.drop_edit();
        window.lock();
        Ok(())
    }

    #[test]
    fn a_closed_form_leaves_nothing_on_the_icon_tile() -> Result<(), Box<dyn std::error::Error>> {
        let dir = scratch()?;
        let mut window = window_on(&dir, "k40_aeskdf10_aes_pw.kdbx", "tile.kdbx")?;
        wait(&mut window)?;
        window.command(NEW);
        window.entry_icon.standard = 5;
        window.show_icon();
        assert!(!widgets::tile_is_blank(window.icon_button.0));
        window.drop_edit();
        assert!(widgets::tile_is_blank(window.icon_button.0));
        assert_eq!(
            window.icon_button.input().map(|s| s.to_string()).as_deref(),
            Some("Icon")
        );
        window.lock();
        Ok(())
    }

    /// The visible controls and their places in the client area.
    fn places(window: &Window) -> Vec<(HWND, RECT)> {
        let mut found = Vec::new();
        // SAFETY: walks the children of a live window of this thread.
        unsafe {
            let mut child = GetWindow(window.root, GW_CHILD);
            while !child.is_null() {
                let mut rect = RECT::default();
                GetWindowRect(child, &mut rect);
                let mut corner = POINT {
                    x: rect.left,
                    y: rect.top,
                };
                ScreenToClient(window.root, &mut corner);
                let style = GetWindowLongW(child, GWL_STYLE) as u32;
                if style & WS_VISIBLE != 0 {
                    found.push((
                        child,
                        RECT {
                            left: corner.x,
                            top: corner.y,
                            right: corner.x + rect.right - rect.left,
                            bottom: corner.y + rect.bottom - rect.top,
                        },
                    ));
                }
                child = GetWindow(child, GW_HWNDNEXT);
            }
        }
        found
    }

    #[test]
    fn the_smallest_window_shows_every_control_without_overlap() -> Result<(), Box<dyn std::error::Error>> {
        let dir = scratch()?;
        let mut window = window_on(&dir, "k40_aeskdf10_aes_pw.kdbx", "small.kdbx")?;
        wait(&mut window)?;
        let check = |window: &Window, what: &str| {
            for height in [MIN_CLIENT.1, 640, 700, 900] {
                // SAFETY: resizes and measures a window of this thread.
                let client = unsafe {
                    let (width, tall) = min_window();
                    let extra = (height - MIN_CLIENT.1) * window.scale / 96;
                    SetWindowPos(
                        window.root,
                        null_mut(),
                        0,
                        0,
                        width,
                        tall + extra,
                        SWP_NOMOVE | SWP_NOZORDER,
                    );
                    let mut client = RECT::default();
                    GetClientRect(window.root, &mut client);
                    client
                };
                window.layout();
                let all = places(window);
                assert!(all.len() > 5, "{what}: controls are shown");
                for (control, place) in &all {
                    let mut class = [0u16; 32];
                    // SAFETY: a query with a buffer of the length passed.
                    let n = unsafe { GetClassNameW(*control, class.as_mut_ptr(), 32) };
                    let class = String::from_utf16_lossy(class.get(..n as usize).unwrap_or(&[]));
                    // The icon tile shows a picture and the expiry switch no words; their text is
                    // only their name.
                    if !class.eq_ignore_ascii_case("BUTTON")
                        || *control == window.icon_button.0
                        || *control == window.expires_on.0
                    {
                        continue;
                    }
                    assert!(
                        theme::button_width(*control) <= place.right - place.left,
                        "{what}: the text of a button is cut off: {:?}",
                        Control(*control).input().map(|s| s.to_string())
                    );
                }
                for (i, (_, a)) in all.iter().enumerate() {
                    assert!(
                        a.left >= 0 && a.top >= 0 && a.right <= client.right && a.bottom <= client.bottom,
                        "{what} at {height}: control {i} is cut off: {},{} {},{} in {},{}",
                        a.left,
                        a.top,
                        a.right,
                        a.bottom,
                        client.right,
                        client.bottom
                    );
                    for (j, (_, b)) in all.iter().enumerate().skip(i + 1) {
                        assert!(
                            a.right <= b.left || b.right <= a.left || a.bottom <= b.top || b.bottom <= a.top,
                            "{what} at {height}: controls {i} and {j} overlap: {},{} {},{} and {},{} {},{}",
                            a.left,
                            a.top,
                            a.right,
                            a.bottom,
                            b.left,
                            b.top,
                            b.right,
                            b.bottom
                        );
                    }
                }
            }
        };
        check(&window, "browsing");
        window.command(NEW);
        check(&window, "editing");
        window.drop_edit();
        window.lock();
        check(&window, "locked");
        window.hw_check.set_checked(true);
        check(&window, "locked with a hardware key");
        window.hw_check.set_checked(false);
        window.hello_offer = true;
        check(&window, "locked with Windows Hello");
        // An entry with a one-time code has a line for it.
        let mut coded = window_on(&dir, "gen_k41_chacha20_argon2id_pw_otp_refs.kdbx", "coded.kdbx")?;
        coded.command(CANCEL);
        coded.pass.set("fixturepass");
        coded.command(UNLOCK);
        wait(&mut coded)?;
        for has_code in [true, false] {
            let at = coded.rows.iter().position(|r| r.has_otp == has_code);
            coded.entries.message(LB_SETCURSEL, at.ok_or("fixture entry")?, 0);
            coded.command(ENTRY);
            assert_eq!(!code_shown(&coded).is_empty(), has_code);
            check(&coded, if has_code { "with a code" } else { "without a code" });
        }
        listpick::all(coded.entries);
        coded.command(ENTRY);
        assert!(coded.head.get() == Head::Many);
        check(&coded, "several entries");
        Ok(())
    }

    #[test]
    fn a_long_list_searches_without_a_freeze() -> Result<(), Box<dyn std::error::Error>> {
        const MANY: usize = 2_000;
        let dir = scratch()?;
        let mut window = window_on(&dir, "k40_aeskdf10_aes_pw.kdbx", "many.kdbx")?;
        wait(&mut window)?;
        let vault = window.vault.clone().ok_or("unlock")?;
        let root = vault.info()?.root_group_id;
        for i in 0..MANY {
            let id = vault
                .apply(
                    Command::AddEntry {
                        group_id: root.clone(),
                    },
                    1_800_000_000,
                )?
                .created_id
                .ok_or("entry")?;
            vault.apply(
                Command::EditEntry {
                    entry_id: id,
                    changes: vec![EntryEdit::SetField {
                        name: "Title".into(),
                        value: SecretString::new(format!("Synthetic {i} of many")),
                        protect: None,
                    }],
                },
                1_800_000_000,
            )?;
        }
        // SAFETY: shows a window of this thread, so that drawing counts too.
        unsafe { ShowWindow(window.root, SW_SHOWNOACTIVATE) };
        // The places on the left count every entry.
        let start = Instant::now();
        assert!(window.reload_groups());
        let took = start.elapsed();
        assert!(took < Duration::from_secs(2), "{took:?}");
        for query in ["Synthetic 1321", "synthetic", ""] {
            window.find.set(query);
            let start = Instant::now();
            window.command(FIND);
            // SAFETY: draws a window of this thread now.
            unsafe { UpdateWindow(window.entries.0) };
            let took = start.elapsed();
            assert!(took < Duration::from_secs(2), "{took:?}");
            assert_eq!(
                window.entries.message(LB_GETCOUNT, 0, 0) as usize,
                window.rows.len()
            );
        }
        assert!(window.rows.len() > MANY);
        // Not saved: these entries were never part of an edit in the window.
        window.vault.take();
        window.finish_lock();
        Ok(())
    }

    #[test]
    fn native_logging_off_writes_the_open_form_as_a_draft_first() -> Result<(), Box<dyn std::error::Error>> {
        let dir = scratch()?;
        let mut window = window_on(&dir, "k40_aeskdf10_aes_pw.kdbx", "logoff.kdbx")?;
        wait(&mut window)?;
        window.command(NEW);
        type_field(&window, 0, "Unfinished")?;
        let folder = window.backups.clone().ok_or("backups")?;
        let root = window.root as isize;
        let system = std::thread::spawn(move || {
            let pending = || {
                std::fs::read_dir(&folder)
                    .into_iter()
                    .flatten()
                    .flatten()
                    .filter(|f| f.file_name().to_string_lossy().starts_with("pending-"))
                    .count()
            };
            let before = pending();
            // SAFETY: what Windows sends to every window at log-off.
            unsafe {
                let agreed = SendMessageW(root as HWND, WM_QUERYENDSESSION, 0, 0);
                SendMessageW(root as HWND, WM_ENDSESSION, 1, 0);
                // The process may end here: what is on disk now is what counts.
                (agreed, before, pending())
            }
        });
        let mut windows = vec![window];
        let mut msg = MSG::default();
        while !system.is_finished() {
            assert!(step(&mut windows));
            // SAFETY: the loop of `run`, for the windows of this thread.
            unsafe {
                if GetMessageW(&mut msg, null_mut(), 0, 0) > 0 {
                    DispatchMessageW(&msg);
                }
            }
        }
        let (agreed, before, after) = system.join().map_err(|_| "system thread")?;
        assert_eq!(agreed, 1);
        assert_eq!(
            after,
            before + 1,
            "the draft was on disk before the session could end"
        );
        step(&mut windows);
        assert!(windows.first().is_some_and(|w| w.vault.is_none()));
        Ok(())
    }

    // ---- browser support (M8)

    use crate::browser::ServerConfig;
    use crate::browser_ui::{Answer, Ask, Hub, Link, TEST_ANSWER, fake};
    use kpz_ffi::{Command, Credentials, MatchOptions, SaveOptions};

    fn test_pipe(tag: &str) -> String {
        let mut nonce = [0u8; 4];
        let _ = getrandom::fill(&mut nonce);
        format!(
            r"\\.\pipe\kpz-test-win-{}-{:08x}-{tag}",
            std::process::id(),
            u32::from_be_bytes(nonce)
        )
    }

    #[allow(clippy::type_complexity)]
    /// An unlocked window on a scratch copy of the fast fixture, in its own hub with a server
    /// whose only allowed proxy is this test program.
    fn browser_window(
        dir: &Scratch,
        tag: &str,
    ) -> Result<(Window, Arc<Hub>, String, PathBuf), Box<dyn std::error::Error>> {
        let hub = Hub::new();
        let mut window = Window::create().ok_or("no Windows desktop")?;
        window.link = Link::new(hub.clone());
        let path = dir.0.join("browser.kdbx");
        std::fs::copy(fixture("k40_aeskdf10_aes_pw.kdbx"), &path)?;
        window.backups = Some(dir.0.join("backups"));
        window.set_path(Some(path.clone()));
        window.pass.set("demopass");
        window.command(UNLOCK);
        wait(&mut window)?;
        assert!(window.vault.is_some());
        let name = test_pipe(tag);
        let me = std::env::current_exe()?;
        let pipe = name.clone();
        hub.start_with(move |vault, events| {
            Ok(ServerConfig {
                pipe_name: pipe,
                proxy_path: me,
                vault,
                events,
                prompt_timeout: Duration::from_secs(20),
            })
        })?;
        Ok((window, hub, name, path))
    }

    fn tick_until(
        window: &mut Window,
        what: &str,
        seen: &mut Vec<String>,
        done: impl Fn(&Window) -> bool,
    ) -> Result<(), String> {
        let start = Instant::now();
        while !done(window) {
            if start.elapsed() > Duration::from_secs(40) {
                return Err(format!("timeout: {what}"));
            }
            window.tick();
            if let Some(text) = window.status.input()
                && seen.last().map(String::as_str) != Some(text.as_str())
            {
                seen.push(text.as_str().to_owned());
            }
            std::thread::sleep(Duration::from_millis(10));
        }
        Ok(())
    }

    fn reopen(path: &std::path::Path) -> Result<Arc<Vault>, Box<dyn std::error::Error>> {
        Ok(Vault::open(
            std::fs::read(path)?,
            Credentials {
                password: Some(SecretBytes::new(b"demopass".to_vec())),
                key_file: None,
            },
            None,
        )?)
    }

    #[test]
    #[allow(clippy::indexing_slicing)]
    fn native_browser_pairs_asks_consent_and_saves_a_new_login_that_survives_reopen()
    -> Result<(), Box<dyn std::error::Error>> {
        let dir = scratch()?;
        let (mut window, hub, name, path) = browser_window(&dir, "pair")?;
        let questions = Arc::new(Mutex::new(Vec::<String>::new()));
        let seen = questions.clone();
        TEST_ANSWER.with_borrow_mut(|hook| {
            *hook = Some(Box::new(move |ask| match ask {
                Ask::Pairing { .. } => {
                    seen.lock()
                        .unwrap_or_else(|e| e.into_inner())
                        .push("pairing".into());
                    Answer::Pair("test-link".into())
                }
                Ask::Consent { kind, site, .. } => {
                    seen.lock()
                        .unwrap_or_else(|e| e.into_inner())
                        .push(format!("{kind:?} {site}"));
                    Answer::Allow
                }
            }));
        });
        let before = kpz_store::identity(&path)?;
        let mut seen = Vec::new();
        let client = std::thread::spawn(move || -> Result<fake::Client, String> {
            let mut c = fake::Client::connect(&name).map_err(|e| e.to_string())?;
            c.key_exchange();
            let paired = c.associate().ok_or("closed")?;
            if paired["success"] != "true" || paired["id"] != "test-link" {
                return Err("pairing refused".into());
            }
            let (_, reply) = c
                .call(
                    "set-login",
                    serde_json::json!({"url": "https://new.example.org/login", "submitUrl": "",
                        "id": "test-link", "login": "bob", "password": "bob-pw",
                        "group": "", "groupUuid": "", "uuid": ""}),
                )
                .ok_or("closed")?;
            if reply.is_none_or(|r| r["success"] != "true") {
                return Err("set-login refused".into());
            }
            Ok(c)
        });
        tick_until(&mut window, "browser client", &mut seen, |_| client.is_finished())?;
        let mut client = client.join().map_err(|_| "client panicked")??;
        tick_until(&mut window, "save", &mut seen, |w| {
            w.writing.is_none() && !w.link.is_dirty(w.vault.as_deref())
        })?;
        assert!(kpz_store::identity(&path)? != before, "the file was replaced");
        let asked = questions.lock().unwrap_or_else(|e| e.into_inner()).clone();
        assert_eq!(asked.len(), 2, "one pairing and one consent: {asked:?}");
        assert!(asked[0] == "pairing" && asked[1] == "Save https://new.example.org");
        assert!(
            seen.iter().any(|t| t.contains("changes made from the browser")),
            "statuses seen: {seen:?}"
        );
        // The save replaced the window's vault: the same connection goes on with the new one.
        let answer = client.call("get-databasehash", serde_json::json!({}));
        assert!(answer.is_some_and(|(_, inner)| inner.is_some()));
        assert!(!window.link.is_dirty(window.vault.as_deref()));
        // Reopen from disk: the login and the pairing are there.
        let saved = reopen(&path)?;
        let found = saved.match_url("https://new.example.org/login".into(), MatchOptions::default())?;
        assert_eq!(found.len(), 1);
        assert!(saved.browser_associations()?.contains(&"test-link".to_owned()));
        TEST_ANSWER.with_borrow_mut(|hook| *hook = None);
        hub.stop();
        window.lock();
        Ok(())
    }

    #[derive(Clone, Copy, PartialEq, Eq)]
    enum RegistrationCase {
        Deny,
        New,
        DifferentName,
        Suggested,
        Lock,
        FailedWrite,
    }

    #[test]
    fn native_browser_registration_waits_for_a_verified_passkey_that_reopens()
    -> Result<(), Box<dyn std::error::Error>> {
        use RegistrationCase::*;
        registration_cases(&[Deny, New, DifferentName, Suggested, Lock])?;
        registration_cases(&[FailedWrite])
    }

    #[allow(clippy::indexing_slicing)]
    fn registration_cases(cases: &[RegistrationCase]) -> Result<(), Failed> {
        use RegistrationCase as Case;
        use base64::{Engine, engine::general_purpose::URL_SAFE_NO_PAD};
        let dir = scratch()?;
        let (mut window, hub, name, path) = browser_window(&dir, "register")?;
        TEST_ANSWER.with_borrow_mut(|hook| *hook = Some(Box::new(|_| Answer::Pair("test-link".into()))));
        let initial = std::thread::spawn(move || -> Result<fake::Client, String> {
            let mut client = fake::Client::connect(&name).map_err(|e| e.to_string())?;
            client.key_exchange();
            if client.associate().is_none_or(|r| r["success"] != "true") {
                return Err("pairing refused".into());
            }
            Ok(client)
        });
        let mut seen = Vec::new();
        tick_until(&mut window, "pairing save", &mut seen, |w| {
            initial.is_finished() && w.writing.is_none() && !w.link.is_dirty(w.vault.as_deref())
        })?;
        TEST_ANSWER.with_borrow_mut(|hook| *hook = None);
        let mut client = initial.join().map_err(|_| "pairing thread")??;
        for &case in cases {
            let approve = case != Case::Deny;
            let lock_during_save = case == Case::Lock;
            let login = if matches!(case, Case::DifferentName | Case::Suggested | Case::FailedWrite) {
                let name = if case == Case::DifferentName {
                    "Another name"
                } else {
                    "Demo"
                };
                let id = add_entry(
                    &mut window,
                    &[
                        ("Title", "Example login", false),
                        ("URL", "https://login.example.com/", false),
                        ("UserName", name, false),
                        ("Password", "fixture-password", true),
                        ("Notes", "Keep this note", false),
                    ],
                )?;
                Some((id, name))
            } else {
                None
            };
            let before = kpz_store::identity(&path)?;
            let count = window
                .vault
                .as_ref()
                .ok_or("vault")?
                .passkeys("example.com".into())?
                .len();
            // A second writer adds a group while the dialog is up. The verified
            // merge must retain both the new group and the approved login's key.
            let change = if case == Case::Suggested {
                let other = reopen(&path)?;
                other.apply(
                    Command::AddGroup {
                        parent_id: other.info()?.root_group_id,
                        name: "Added elsewhere".into(),
                    },
                    unix_now(),
                )?;
                Some((path.clone(), other.save(SaveOptions::default(), None)?))
            } else {
                None
            };
            if case == Case::FailedWrite {
                // A regular file cannot hold a recovery draft. The private snapshot
                // must never replace the visible login or produce a browser credential.
                window.backups = Some(path.clone());
            }
            let picker = login
                .as_ref()
                .map(|_| (usize::from(case != Case::DifferentName), 1));
            let driver = fake::create_driver(approve, picker, move || {
                change.is_none_or(|(path, bytes)| std::fs::write(path, bytes).is_ok())
            });
            let browser = std::thread::spawn(move || {
                let reply = client.register_passkey();
                (client, reply)
            });
            tick_until(&mut window, "create prompt", &mut seen, |w| {
                browser.is_finished() || w.passkey_save.is_some()
            })?;
            assert!(driver.join().unwrap_or(false));
            if approve {
                assert!(window.passkey_save.is_some() && !browser.is_finished());
                assert_eq!(
                    window
                        .vault
                        .as_ref()
                        .ok_or("vault")?
                        .passkeys("example.com".into())?
                        .len(),
                    count
                );
                if lock_during_save {
                    window.lock();
                }
                tick_until(&mut window, "verified registration", &mut seen, |w| {
                    browser.is_finished() && w.writing.is_none()
                })?;
            }
            let (returned, reply) = browser.join().map_err(|_| "registration thread")?;
            client = returned;
            if case == Case::FailedWrite {
                assert!(reply.is_none_or(|r| r["response"].get("id").is_none()));
                assert!(kpz_store::identity(&path)? == before);
                let saved = reopen(&path)?;
                let (id, _) = login.ok_or("login")?;
                assert!(!saved.entry(id.clone())?.has_passkey);
                assert!(saved.reveal(id, "Password".into())? == b"fixture-password");
                continue;
            }
            if lock_during_save {
                assert!(window.vault.is_none());
                assert!(reply.is_none_or(|r| r["response"].get("id").is_none()));
                continue;
            }
            let reply = reply.ok_or("registration reply")?;
            let response = &reply["response"];
            if !approve {
                assert!(response.get("errorCode").is_some());
                assert!(kpz_store::identity(&path)? == before);
                continue;
            }
            assert!(reply["success"] == "true" && response["id"] == response["rawId"]);
            assert!(response["response"]["attestationObject"].is_string());
            assert!(response["response"]["clientDataJSON"].is_string());
            assert!(window.writing.is_none() && !window.link.is_dirty(window.vault.as_deref()));
            let saved = reopen(&path)?;
            let keys = saved.passkeys("example.com".into())?;
            assert_eq!(keys.len(), count + 1);
            let key = keys
                .iter()
                .find(|k| response["id"] == URL_SAFE_NO_PAD.encode(&k.credential_id))
                .ok_or("registered credential missing on disk")?;
            assert!(key.user_name == "Demo" && key.user_handle == [1, 2, 3]);
            if let Some((id, name)) = login {
                assert!(key.entry_id == id);
                assert!(saved.reveal(id.clone(), "UserName".into())? == name.as_bytes());
                assert!(saved.reveal(id.clone(), "Password".into())? == b"fixture-password");
                assert!(saved.reveal(id.clone(), "Notes".into())? == b"Keep this note");
                assert!(saved.entry_history(id)?.iter().any(|e| !e.entry.has_passkey));
            }
            if case == Case::Suggested {
                assert!(saved.groups()?.iter().any(|g| g.name == "Added elsewhere"));
            }
            assert!(saved.browser_associations()?.contains(&"test-link".to_owned()));
        }
        hub.stop();
        window.lock();
        Ok(())
    }

    #[test]
    #[allow(clippy::indexing_slicing)]
    fn native_a_denied_question_changes_nothing_and_never_saves() -> Result<(), Box<dyn std::error::Error>> {
        let dir = scratch()?;
        let (mut window, hub, name, path) = browser_window(&dir, "deny")?;
        TEST_ANSWER.with_borrow_mut(|hook| *hook = Some(Box::new(|_| Answer::Deny)));
        let before = kpz_store::identity(&path)?;
        let mut seen = Vec::new();
        let client = std::thread::spawn(move || -> Result<bool, String> {
            let mut c = fake::Client::connect(&name).map_err(|e| e.to_string())?;
            c.key_exchange();
            // A refusal comes back as a plain error reply, without an encrypted answer.
            Ok(c.associate().is_some_and(|r| r["success"] == "true"))
        });
        tick_until(&mut window, "browser client", &mut seen, |_| client.is_finished())?;
        assert!(!client.join().map_err(|_| "client panicked")??, "denied pairing");
        for _ in 0..20 {
            window.tick();
            std::thread::sleep(Duration::from_millis(10));
        }
        assert!(window.writing.is_none() && kpz_store::identity(&path)? == before);
        assert!(!window.link.is_dirty(window.vault.as_deref()));
        TEST_ANSWER.with_borrow_mut(|hook| *hook = None);
        hub.stop();
        Ok(())
    }

    #[test]
    #[allow(clippy::indexing_slicing)]
    fn native_locking_saves_a_browser_edit_first_and_a_merge_keeps_it()
    -> Result<(), Box<dyn std::error::Error>> {
        let dir = scratch()?;
        let (mut window, hub, name, path) = browser_window(&dir, "lock")?;
        let vault = window.vault.clone().ok_or("vault")?;
        // A browser connection is open when the edit lands.
        let mut c = fake::Client::connect(&name)?;
        assert!(c.raw(b"x").is_some());
        // Another program changed the file meanwhile (a new group): the save has to merge.
        let other = reopen(&path)?;
        let root = other.info()?.root_group_id;
        other.apply(
            Command::AddGroup {
                parent_id: root,
                name: "Added elsewhere".into(),
            },
            1_700_000_100,
        )?;
        std::fs::write(&path, other.save(SaveOptions::default(), None)?)?;
        window.watch = None;
        // The browser edit: a pairing item and a login entry through the real FFI paths.
        vault.set_database_custom_data("KPXC_BROWSER_merge", Some("key"), 1_700_000_200)?;
        assert!(window.link.is_dirty(window.vault.as_deref()));
        // Closing starts: requests are refused at once, before the save begins.
        window.link.stop_requests();
        let refused = c.raw(b"{}").ok_or("closed early")?;
        assert!(String::from_utf8(refused)?.contains("error"));
        window.lock();
        assert!(window.vault.is_none(), "the window is locked at once");
        let locked = c.raw(b"{}").ok_or("the connection stays")?;
        assert!(String::from_utf8(locked)?.contains("error"));
        let start = Instant::now();
        while window.writing.is_some() {
            if start.elapsed() > Duration::from_secs(40) {
                return Err("save timeout".into());
            }
            window.tick();
            std::thread::sleep(Duration::from_millis(10));
        }
        let saved = reopen(&path)?;
        assert_eq!(
            saved.database_custom_data("KPXC_BROWSER_merge")?.as_deref(),
            Some("key")
        );
        assert!(
            saved.groups()?.iter().any(|g| g.name == "Added elsewhere"),
            "the other program's change is kept"
        );
        hub.stop();
        Ok(())
    }

    #[test]
    fn native_the_frontmost_unlocked_window_answers_and_the_vault_is_replaced_by_saves()
    -> Result<(), Box<dyn std::error::Error>> {
        let dir = scratch()?;
        let (mut a, hub, name, _) = browser_window(&dir, "front")?;
        let mut b = Window::create().ok_or("no Windows desktop")?;
        b.link = Link::new(hub.clone());
        let second = dir.0.join("second.kdbx");
        std::fs::copy(fixture("k3_aeskdf6000_salsa20_pw.kdbx"), &second)?;
        b.backups = Some(dir.0.join("backups-b"));
        b.set_path(Some(second));
        b.pass.set("demopass");
        b.command(UNLOCK);
        wait(&mut b)?;
        let (va, vb) = (a.vault.clone().ok_or("a")?, b.vault.clone().ok_or("b")?);
        // B was unlocked last, so it answers; A answers after it was used; a locked B never does.
        let hash_a = va.info()?.root_group_id;
        let hash_b = vb.info()?.root_group_id;
        assert_ne!(hash_a, hash_b);
        let bound = |hub: &Arc<Hub>| {
            hub.pick_binding_for_test()
                .map(|v| v.info().map(|i| i.root_group_id))
        };
        assert_eq!(bound(&hub).transpose()?, Some(hash_b.clone()));
        a.link.touch();
        assert_eq!(bound(&hub).transpose()?, Some(hash_a.clone()));
        a.lock();
        assert_eq!(bound(&hub).transpose()?, Some(hash_b));
        b.lock();
        assert!(bound(&hub).is_none(), "every window locked: nothing answers");
        let mut c = fake::Client::connect(&name)?;
        c.key_exchange();
        let refused = c
            .call("get-databasehash", serde_json::json!({}))
            .ok_or("closed")?;
        assert!(refused.1.is_none());
        assert_eq!(refused.0.get("errorCode").and_then(|v| v.as_u64()), Some(1));
        // A click on the extension brings the window used last forward, once.
        c.click().ok_or("closed")?;
        assert!(!b.link.take_unlock());
        assert!(a.link.take_unlock() && !a.link.take_unlock());
        TEST_ANSWER.with_borrow_mut(|hook| *hook = None);
        hub.stop();
        Ok(())
    }

    // ---- review fixes: the lock never waits for a dialog, never drops a browser edit

    /// Send a session-lock message to `root` once a window titled `title` exists.
    fn lock_session_when_open(title: &'static str, root: isize) -> std::thread::JoinHandle<bool> {
        std::thread::spawn(move || {
            if crate::dialog::wait_open(title).is_none() {
                return false;
            }
            // SAFETY: a sent message to a window of this process.
            unsafe { SendMessageW(root as HWND, WM_WTSSESSION_CHANGE, WTS_SESSION_LOCK as usize, 0) };
            true
        })
    }

    #[test]
    #[allow(clippy::indexing_slicing)]
    fn native_a_session_lock_closes_an_open_form_and_the_window_locks()
    -> Result<(), Box<dyn std::error::Error>> {
        use crate::form;
        let dir = scratch()?;
        let (window, hub, _name, _path) = browser_window(&dir, "lockform")?;
        assert!(window.vault.is_some());
        let driver = lock_session_when_open("Lock test form", window.root as isize);
        let started = Instant::now();
        let answers = form::run(
            window.root,
            "Lock test form",
            vec![form::Item::Edit {
                label: "Secret".into(),
                initial: "typed".into(),
                masked: true,
                browse: None,
            }],
            "OK",
            |_| Ok(()),
        );
        assert!(answers.is_none(), "the form closed as a cancel");
        assert!(
            started.elapsed() < Duration::from_secs(8),
            "within the poll time, not at a click"
        );
        assert!(driver.join().unwrap_or(false));
        // Now the main loop's pass runs the queued lock.
        let mut windows = vec![window];
        assert!(step(&mut windows));
        assert_locked(&windows[0]);
        assert!(
            !modal::lock_requested(),
            "the request is cleared once the queue ran"
        );
        hub.stop();
        Ok(())
    }

    #[test]
    fn native_a_session_lock_closes_message_boxes() {
        let Some(window) = Window::create() else { return };
        let driver = lock_session_when_open("Lock test box", window.root as isize);
        let answer = modal::message_box(
            window.root,
            w!("Discard?"),
            w!("Lock test box"),
            MB_YESNO | MB_DEFBUTTON2,
            IDNO,
        );
        assert_eq!(answer, IDNO, "closed as No, the safe answer");
        assert!(driver.join().unwrap_or(false));
        modal::clear();
        // A box with only an OK button closes too.
        let root = window.root as isize;
        let driver = drive("Lock test note", move |dialog| {
            // SAFETY: messages to windows of this process, and a query of one.
            unsafe {
                SendMessageW(root as HWND, WM_WTSSESSION_CHANGE, WTS_SESSION_LOCK as usize, 0);
                let start = Instant::now();
                while IsWindow(dialog) != 0 && start.elapsed() < Duration::from_secs(10) {
                    std::thread::sleep(Duration::from_millis(20));
                }
                let closed = IsWindow(dialog) == 0;
                PostMessageW(dialog, WM_CLOSE, 0, 0);
                assert!(closed, "the box stayed open");
            }
        });
        let answer = modal::message_box(window.root, w!("Note"), w!("Lock test note"), MB_OK, IDOK);
        assert!(driver.join().unwrap_or(false));
        assert_eq!(answer, IDOK);
        modal::clear();
        QUEUE.with_borrow_mut(VecDeque::clear);
    }

    #[test]
    fn native_a_browser_request_still_inside_when_the_window_locks_is_saved_not_dropped()
    -> Result<(), Box<dyn std::error::Error>> {
        let dir = scratch()?;
        let (mut window, hub, _name, path) = browser_window(&dir, "lockrace")?;
        let vault = window.vault.clone().ok_or("session")?;
        let gate = window.link.gate().ok_or("gate")?;
        assert!(!window.link.is_dirty(Some(&vault)));
        // A request is inside the vault and changes it only after the lock has started.
        let (entered, inside_now) = mpsc::channel();
        let editor = {
            let vault = vault.clone();
            std::thread::spawn(move || {
                let Some(inside) = gate.enter() else { return false };
                let _ = entered.send(());
                std::thread::sleep(Duration::from_millis(300));
                let done = vault
                    .set_database_custom_data("KPXC_BROWSER_race", Some("late"), 1_700_000_300)
                    .is_ok();
                drop(inside);
                done
            })
        };
        inside_now.recv_timeout(Duration::from_secs(5))?;
        window.lock();
        assert!(
            editor.join().unwrap_or(false),
            "the edit landed while the lock waited"
        );
        wait(&mut window)?;
        assert_locked(&window);
        let saved = reopen(&path)?;
        assert_eq!(
            saved.database_custom_data("KPXC_BROWSER_race")?.as_deref(),
            Some("late"),
            "the edit the browser was told succeeded is on disk"
        );
        hub.stop();
        Ok(())
    }

    // ------------------------------------------------------------ hardware keys

    use crate::hwkey::fake::Fake;
    use std::sync::atomic::Ordering as AtomicOrdering;

    type Failed = Box<dyn std::error::Error>;

    /// A window on a new keyed database (password `pw`, key in slot 2 of the fake bus).
    fn keyed_window(dir: &Scratch, bus: &Arc<Fake>) -> Result<(Window, PathBuf), Failed> {
        hwkey::set_test_bus(Some(bus.clone()));
        let path = dir.0.join("keyed.kdbx");
        let key = hwkey::Key::open(bus.as_ref(), "fake-0", 2)?;
        newdb::create(
            newdb::Request {
                path: path.clone(),
                name: "Keyed".into(),
                key: newdb::KeyRequest {
                    password: Some(SecretBytes::new(b"pw".to_vec())),
                    key: newdb::KeyChoice::None,
                },
                hardware: Some(key),
            },
            Arc::new(kpz_ffi::CancelToken::new()),
        )?;
        let mut window = Window::create().ok_or("no Windows desktop")?;
        window.backups = Some(dir.0.join("backups"));
        window.choose_path(path.clone(), false);
        Ok((window, path))
    }

    fn unlock_keyed(window: &mut Window, password: &str) -> Result<(), Failed> {
        window.hw_check.set_checked(true);
        window.command(HW_CHECK);
        window.pass.set(password);
        window.command(UNLOCK);
        wait(window)?;
        if window.vault.is_none() {
            return Err(format!("not unlocked: {:?}", window.status.input().map(|s| s.to_string())).into());
        }
        Ok(())
    }

    /// A control that the layout shows (the test windows themselves stay hidden).
    fn shown(control: Control) -> bool {
        // SAFETY: a plain read of a child window's style on the UI thread.
        unsafe { GetWindowLongW(control.0, GWL_STYLE) as u32 & WS_VISIBLE != 0 }
    }

    fn status_has(window: &Window, text: &str) -> bool {
        window.status.input().is_some_and(|s| s.contains(text))
    }

    fn entry_titles(window: &Window) -> Result<Vec<String>, Failed> {
        let vault = window.vault.as_ref().ok_or("no vault")?;
        Ok(vault
            .entries(String::new(), kpz_ffi::SearchOptions::default())?
            .into_iter()
            .filter_map(|e| e.title)
            .collect())
    }

    /// Tick until `done`, or fail after `secs`.
    fn tick_for(window: &mut Window, secs: u64, done: impl Fn(&Window) -> bool) -> Result<(), Failed> {
        let start = Instant::now();
        while !done(window) {
            if start.elapsed() > Duration::from_secs(secs) {
                return Err("timeout".into());
            }
            std::thread::sleep(Duration::from_millis(10));
            window.tick();
        }
        Ok(())
    }

    #[test]
    fn native_a_hardware_key_unlocks_is_remembered_and_the_bus_is_touched_only_on_request()
    -> Result<(), Failed> {
        let dir = scratch()?;
        let bus = Fake::one();
        let (mut window, path) = keyed_window(&dir, &bus)?;
        // Nothing is remembered yet: the box is off and the HID bus has not been looked at.
        assert!(!window.hw_check.checked());
        assert_eq!(bus.listed.load(AtomicOrdering::SeqCst), 0);
        window.hw_check.set_checked(true);
        window.command(HW_CHECK);
        assert_eq!(window.hw_found.len(), 1);
        assert!(bus.listed.load(AtomicOrdering::SeqCst) > 0);
        // A wrong password with the key present is the plain wrong-key message.
        window.pass.set("wrong");
        window.command(UNLOCK);
        wait(&mut window)?;
        assert!(window.vault.is_none() && status_has(&window, "Cannot unlock"));
        window.pass.set("pw");
        window.command(UNLOCK);
        wait(&mut window)?;
        let vault = window.vault.clone().ok_or("the key did not unlock it")?;
        assert!(vault.uses_hardware_key()? && window.key_device.as_ref().is_some_and(|k| k.slot == 2));
        assert_eq!(settings::current().hardware_key_slot(&path), Some(2));
        // Windows Hello is not offered for it (D23, D15): no material, so no Hello file.
        assert!(hello::material_of(&vault).is_none());
        window.lock();
        assert!(window.key_device.is_none() && window.vault.is_none());
        // Choosing the file again sets the box and the slot from the remembered choice.
        window.hw_check.set_checked(false);
        window.hw_slot.pick(1);
        window.choose_path(path.clone(), false);
        assert!(window.hw_check.checked() && window.hw_slot.choice() == Some(0));
        let _ = settings::update(|s| s.record_hardware_key(&path, None));
        hwkey::set_test_bus(None);
        Ok(())
    }

    #[test]
    fn native_no_key_is_said_plainly_and_a_wait_for_a_touch_can_be_cancelled() -> Result<(), Failed> {
        let dir = scratch()?;
        let bus = Fake::one();
        let (mut window, _) = keyed_window(&dir, &bus)?;
        window.hw_check.set_checked(true);
        window.command(HW_CHECK);
        bus.unplug_all();
        window.command(HW_REFRESH);
        assert!(window.hw_found.is_empty());
        assert_eq!(
            window.hw_note.input().map(|s| s.to_string()).as_deref(),
            Some(hwkey::NONE_FOUND)
        );
        // Unlock says so, starts nothing and keeps what was typed.
        window.pass.set("pw");
        window.command(UNLOCK);
        assert!(window.pending.is_none() && status_has(&window, hwkey::NONE_FOUND));
        assert!(window.pass.input().is_some_and(|p| p.as_str() == "pw"));
        // A key that waits for a touch: Cancel ends it at once and the window is clean.
        bus.plug_in_all();
        bus.plug().wait_for_touch();
        window.command(UNLOCK);
        assert!(window.pending.is_some() && status_has(&window, "Touch your key"));
        tick_for(&mut window, 10, |_| bus.calls() > 0)?;
        let started = Instant::now();
        window.command(CANCEL);
        assert!(window.pending.is_none() && window.vault.is_none() && window.pending_key.is_none());
        assert!(started.elapsed() < Duration::from_secs(5));
        hwkey::set_test_bus(None);
        Ok(())
    }

    #[test]
    fn native_a_save_asks_the_key_and_a_missing_key_keeps_the_edit_open() -> Result<(), Failed> {
        let dir = scratch()?;
        let bus = Fake::one();
        let (mut window, path) = keyed_window(&dir, &bus)?;
        unlock_keyed(&mut window, "pw")?;
        window.command(NEW);
        type_field(&window, 0, "First")?;
        let before = bus.calls();
        window.command(SAVE);
        assert!(status_has(&window, "Touch your key"));
        wait(&mut window)?;
        assert!(window.vault.is_some() && window.editing.is_none());
        assert!(bus.calls() > before, "a normal save asks the key");
        assert_eq!(entry_titles(&window)?, ["First"]);
        // The key is unplugged: the save fails, says why, and nothing is lost or written.
        let on_disk = std::fs::read(&path)?;
        window.command(NEW);
        type_field(&window, 0, "Second")?;
        bus.unplug_all();
        window.command(SAVE);
        wait(&mut window)?;
        assert!(window.vault.is_some() && window.editing.is_some());
        assert!(status_has(&window, "hardware key") && status_has(&window, "still open"));
        assert_eq!(std::fs::read(&path)?, on_disk);
        assert_eq!(entry_titles(&window)?, ["First"]);
        // Plugged in again, the same Save goes through.
        bus.plug_in_all();
        window.command(SAVE);
        wait(&mut window)?;
        assert!(window.editing.is_none() && status_has(&window, "Saved and verified"));
        let mut titles = entry_titles(&window)?;
        titles.sort();
        assert_eq!(titles, ["First", "Second"]);
        window.lock();
        // The file opens with the key and holds both.
        let vault = kpz_ffi::Vault::open_with_hardware_key(
            std::fs::read(&path)?,
            kpz_ffi::Credentials {
                password: Some(SecretBytes::new(b"pw".to_vec())),
                key_file: None,
            },
            hwkey::Key::open(Fake::one().as_ref(), "fake-0", 2)?.device,
            None,
        )?;
        assert_eq!(
            vault
                .entries(String::new(), kpz_ffi::SearchOptions::default())?
                .len(),
            2
        );
        let _ = settings::update(|s| s.record_hardware_key(&path, None));
        hwkey::set_test_bus(None);
        Ok(())
    }

    /// The copies a lock stages, newest first.
    fn pending_copies(dir: &Scratch) -> Vec<PathBuf> {
        std::fs::read_dir(dir.0.join("backups"))
            .into_iter()
            .flatten()
            .flatten()
            .filter(|f| f.file_name().to_string_lossy().starts_with("pending-"))
            .map(|f| f.path())
            .collect()
    }

    fn draft_titles(copy: &std::path::Path) -> Result<Vec<String>, Failed> {
        let vault = kpz_ffi::Vault::open_with_hardware_key(
            std::fs::read(copy)?,
            kpz_ffi::Credentials {
                password: Some(SecretBytes::new(b"pw".to_vec())),
                key_file: None,
            },
            hwkey::Key::open(Fake::one().as_ref(), "fake-0", 2)?.device,
            None,
        )?;
        Ok(vault
            .entries(String::new(), kpz_ffi::SearchOptions::default())?
            .into_iter()
            .filter_map(|e| e.title)
            .collect())
    }

    #[test]
    fn native_locking_with_unsaved_edits_and_the_key_gone_completes_and_keeps_the_edit() -> Result<(), Failed>
    {
        let dir = scratch()?;
        let bus = Fake::one();
        let (mut window, path) = keyed_window(&dir, &bus)?;
        unlock_keyed(&mut window, "pw")?;
        window.command(NEW);
        type_field(&window, 0, "Draft")?;
        bus.unplug_all();
        let calls = bus.calls();
        let started = Instant::now();
        window.lock();
        assert!(started.elapsed() < Duration::from_secs(10));
        assert_locked(&window);
        assert!(window.key_device.is_none());
        assert_eq!(bus.calls(), calls, "locking must not ask the key");
        // The edit is in an encrypted copy that opens with the same password and key.
        let copies = pending_copies(&dir);
        assert_eq!(copies.len(), 1);
        assert_eq!(draft_titles(copies.first().ok_or("copy")?)?, ["Draft"]);
        let _ = settings::update(|s| s.record_hardware_key(&path, None));
        hwkey::set_test_bus(None);
        Ok(())
    }

    #[test]
    fn native_locking_during_a_wait_for_a_touch_ends_the_wait_and_keeps_the_edit() -> Result<(), Failed> {
        let dir = scratch()?;
        let bus = Fake::one();
        let (mut window, path) = keyed_window(&dir, &bus)?;
        unlock_keyed(&mut window, "pw")?;
        window.command(NEW);
        type_field(&window, 0, "Waiting")?;
        bus.plug().wait_for_touch();
        let before = bus.calls();
        window.command(SAVE);
        assert!(window.writing.is_some() && shown(window.hw_cancel));
        tick_for(&mut window, 10, |_| bus.calls() > before)?;
        let started = Instant::now();
        window.lock();
        assert!(
            started.elapsed() < Duration::from_secs(10),
            "a lock never waits for a touch"
        );
        assert_locked(&window);
        let copies = pending_copies(&dir);
        assert_eq!(copies.len(), 1);
        assert_eq!(draft_titles(copies.first().ok_or("copy")?)?, ["Waiting"]);
        let _ = settings::update(|s| s.record_hardware_key(&path, None));
        hwkey::set_test_bus(None);
        Ok(())
    }

    #[test]
    fn native_cancel_ends_a_wait_for_a_touch_during_a_save_and_the_edit_stays() -> Result<(), Failed> {
        let dir = scratch()?;
        let bus = Fake::one();
        let (mut window, path) = keyed_window(&dir, &bus)?;
        unlock_keyed(&mut window, "pw")?;
        window.command(NEW);
        type_field(&window, 0, "Patient")?;
        bus.plug().wait_for_touch();
        let before = bus.calls();
        window.command(SAVE);
        tick_for(&mut window, 10, |_| bus.calls() > before)?;
        window.command(HW_CANCEL);
        wait(&mut window)?;
        assert!(window.vault.is_some() && window.editing.is_some());
        assert!(status_has(&window, "Cancelled") && status_has(&window, "still open"));
        assert!(entry_titles(&window)?.is_empty());
        window.command(LOCK);
        let _ = settings::update(|s| s.record_hardware_key(&path, None));
        hwkey::set_test_bus(None);
        Ok(())
    }

    #[test]
    fn native_a_key_is_added_kept_refused_for_nothing_and_removed_with_the_master_key() -> Result<(), Failed>
    {
        let dir = scratch()?;
        let bus = Fake::one();
        hwkey::set_test_bus(Some(bus.clone()));
        let path = dir.0.join("plain.kdbx");
        std::fs::copy(
            PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../tests/fixtures/k40_aeskdf10_aes_pw.kdbx"),
            &path,
        )?;
        let mut window = Window::create().ok_or("no Windows desktop")?;
        window.backups = Some(dir.0.join("backups"));
        window.choose_path(path.clone(), false);
        window.pass.set("demopass");
        window.command(UNLOCK);
        wait(&mut window)?;
        assert!(window.vault.is_some() && window.key_device.is_none());
        let request = |password: Option<&str>| newdb::KeyRequest {
            password: password.map(|p| SecretBytes::new(p.as_bytes().to_vec())),
            key: newdb::KeyChoice::None,
        };
        // Add the key with a new password.
        let key = hwkey::Key::open(bus.as_ref(), "fake-0", 2)?;
        window.change_key(request(Some("second")), newdb::HwPlan::Add(key), false)?;
        wait(&mut window)?;
        assert!(
            status_has(&window, "Master key changed."),
            "{:?}",
            window.status.input().map(|s| s.to_string())
        );
        assert!(window.vault.as_ref().ok_or("vault")?.uses_hardware_key()? && window.key_device.is_some());
        assert_eq!(settings::current().hardware_key_slot(&path), Some(2));
        window.lock();
        // Now it needs the key and the new password.
        window.pass.set("second");
        window.hw_check.set_checked(false);
        window.command(UNLOCK);
        wait(&mut window)?;
        assert!(window.vault.is_none());
        unlock_keyed(&mut window, "second")?;
        // Keep the key, change the password.
        window.change_key(request(Some("third")), newdb::HwPlan::Keep, false)?;
        wait(&mut window)?;
        assert!(window.key_device.is_some() && status_has(&window, "Master key changed."));
        // Removing the key with nothing else to protect the database is refused; nothing changes.
        window.change_key(request(None), newdb::HwPlan::Remove, false)?;
        wait(&mut window)?;
        assert!(status_has(&window, "Nothing was changed"));
        assert!(window.vault.is_some() && window.key_device.is_some());
        assert!(window.vault.as_ref().ok_or("vault")?.uses_hardware_key()?);
        // With a password it goes, and the database opens without the key again.
        window.change_key(request(Some("plain")), newdb::HwPlan::Remove, false)?;
        wait(&mut window)?;
        assert!(window.vault.is_some() && window.key_device.is_none());
        assert!(!window.vault.as_ref().ok_or("vault")?.uses_hardware_key()?);
        assert_eq!(settings::current().hardware_key_slot(&path), None);
        window.lock();
        window.hw_check.set_checked(false);
        window.pass.set("plain");
        window.command(UNLOCK);
        wait(&mut window)?;
        assert!(window.vault.is_some());
        hwkey::set_test_bus(None);
        Ok(())
    }

    #[test]
    fn native_a_lock_during_the_save_that_adds_a_key_leaves_the_unlock_screen_right() -> Result<(), Failed> {
        let dir = scratch()?;
        let bus = Fake::one();
        hwkey::set_test_bus(Some(bus.clone()));
        let path = dir.0.join("slot.kdbx");
        std::fs::copy(fixture("k40_aeskdf10_aes_pw.kdbx"), &path)?;
        let mut w = Window::create().ok_or("no Windows desktop")?;
        w.backups = Some(dir.0.join("backups"));
        w.choose_path(path.clone(), false);
        w.pass.set("demopass");
        w.command(UNLOCK);
        wait(&mut w)?;
        let key = hwkey::Key::open(bus.as_ref(), "fake-0", 1)?;
        let request = newdb::KeyRequest {
            password: Some(SecretBytes::new(b"made-up".to_vec())),
            key: newdb::KeyChoice::None,
        };
        w.change_key(request, newdb::HwPlan::Add(key), false)?;
        // The save is done, but its result comes after the lock.
        let done = w.writing.take().ok_or("no save")?.recv()?;
        let (tx, rx) = mpsc::channel();
        w.writing = Some(rx);
        w.lock();
        assert_locked(&w);
        assert!(w.writing.is_some());
        tx.send(done).map_err(|_| "closed")?;
        wait(&mut w)?;
        assert!(status_has(&w, "Master key changed."), "{}", status(&w));
        assert_eq!(settings::current().hardware_key_slot(&path), Some(1));
        assert!(w.hw_check.checked() && w.hw_slot.choice() == Some(hwkey::index_of(1)));
        assert!(w.hw_after.is_none());
        // The screen is ready for the new key.
        w.pass.set("made-up");
        w.command(UNLOCK);
        wait(&mut w)?;
        assert!(w.vault.is_some() && w.key_device.is_some());
        w.lock();
        hwkey::set_test_bus(None);
        Ok(())
    }
}
