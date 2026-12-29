//! Staying available without a window: the hidden window that the icon beside the clock and a
//! second start of the program talk to, and what they do to the windows. The rules are in
//! `tray.rs` and `single.rs`.
//!
//! A hidden window is a window like any other, only not shown: its timer, its idle lock, its
//! watch of the file and its browser link go on. Only the last window is hidden, and only when
//! nothing in it is unsaved, so no form is ever open out of sight.
use super::*;
use crate::single::{self, Answer, Ask};
use crate::tray::{self, Doing, Leave, Wish as Click};

const SHOW_ID: usize = 1;
const LOCK_ID: usize = 2;
const QUIT_ID: usize = 3;
/// A second close within this time belongs to the click that hid the window.
const SAME_CLICK: std::time::Duration = std::time::Duration::from_secs(2);

thread_local! {
    /// The hidden window of the program, and the message of a new taskbar.
    static HOST: Cell<HWND> = const { Cell::new(null_mut()) };
    static NEW_TASKBAR: Cell<u32> = const { Cell::new(0) };
    /// Quit was chosen: windows close, whatever the settings say.
    static QUITTING: Cell<bool> = const { Cell::new(false) };
    /// A database is unlocked in some window.
    static OPEN_NOW: Cell<bool> = const { Cell::new(false) };
    static HIDDEN_AT: Cell<Option<Instant>> = const { Cell::new(None) };
    /// What a start without a window left for the first time one is shown.
    static LATER: RefCell<Option<Later>> = const { RefCell::new(None) };
}

struct Later {
    /// Why browser support did not start.
    browser: Option<&'static str>,
}

pub(super) fn visible(window: HWND) -> bool {
    // SAFETY: a plain query.
    unsafe { IsWindowVisible(window) != 0 }
}

fn roots() -> Vec<HWND> {
    VIEWS.with_borrow(|v| v.iter().map(|(w, _)| *w).collect())
}

/// The window of ours that is nearest to the front: the one used last.
fn front_most() -> Option<HWND> {
    let ours = roots();
    // SAFETY: plain queries of the order of the windows.
    unsafe {
        let mut at = GetTopWindow(null_mut());
        while !at.is_null() {
            if ours.contains(&at) {
                return Some(at);
            }
            at = GetWindow(at, GW_HWNDNEXT);
        }
    }
    ours.first().copied()
}

/// Bring a window forward, or the dialog that is open over it, showing it first if it is hidden
/// or minimized. One that was about to go stays.
pub(super) fn raise(window: HWND) {
    // SAFETY: plain calls on windows of this process.
    unsafe {
        let hidden = !visible(window);
        if hidden {
            ShowWindow(window, SW_SHOW);
        }
        send(window, Action::Shown(hidden));
        if IsIconic(window) != 0 {
            ShowWindow(window, SW_RESTORE);
        }
        let popup = GetLastActivePopup(window);
        SetForegroundWindow(if visible(popup) { popup } else { window });
    }
}

/// Open KeePassZero: every hidden window comes back, with the one used last in front.
fn show_all() {
    let front = front_most();
    for window in roots() {
        if !visible(window) && Some(window) != front {
            // SAFETY: a window of this thread.
            unsafe { ShowWindow(window, SW_SHOWNA) };
            send(window, Action::Shown(true));
        }
    }
    if let Some(window) = front {
        raise(window);
    }
    wake();
}

/// The loop does not return for a message that was sent: this one makes it look at the queue.
fn wake() {
    // SAFETY: an empty message to a window of this thread.
    unsafe { PostMessageW(HOST.get(), WM_NULL, 0, 0) };
}

/// A dialog is open somewhere, so nothing else runs before it is closed: show it.
fn show_dialog() {
    for window in roots() {
        // SAFETY: plain calls on windows of this process.
        unsafe {
            let popup = GetLastActivePopup(window);
            if IsWindowEnabled(window) == 0 && popup != window && visible(popup) {
                SetForegroundWindow(popup);
                return;
            }
        }
    }
}

/// Lock every database, also behind an open dialog, as Windows locking does.
fn lock_all() {
    modal::request_lock();
    for window in roots() {
        send(window, Action::Command(LOCK));
    }
    wake();
}

/// Close every window as its X would without the icon. The app is closing as far as the list of
/// databases to reopen goes.
pub(super) fn quit() {
    QUITTING.set(true);
    SHUTTING_DOWN.set(true);
    for window in roots() {
        send(window, Action::Close);
    }
    show_dialog();
    wake();
}

/// The menu of the icon. It is one of Windows, so it needs nothing of a window of the app.
pub(super) fn menu(host: HWND, x: i32, y: i32) {
    let locked = if OPEN_NOW.get() { 0 } else { MF_GRAYED };
    // SAFETY: a menu made and destroyed here, over a window of this thread.
    let chosen = unsafe {
        let menu = CreatePopupMenu();
        AppendMenuW(menu, MF_STRING, SHOW_ID, w!("&Open KeePassZero"));
        AppendMenuW(menu, MF_STRING | locked, LOCK_ID, w!("&Lock all databases"));
        AppendMenuW(menu, MF_SEPARATOR, 0, std::ptr::null());
        AppendMenuW(menu, MF_STRING, QUIT_ID, w!("&Quit KeePassZero"));
        SetMenuDefaultItem(menu, SHOW_ID as u32, 0);
        // In front, so that a click elsewhere closes the menu.
        SetForegroundWindow(host);
        let side = if GetSystemMetrics(SM_MENUDROPALIGNMENT) != 0 {
            TPM_RIGHTALIGN
        } else {
            TPM_LEFTALIGN
        };
        let how = side | TPM_BOTTOMALIGN | TPM_RIGHTBUTTON | TPM_RETURNCMD | TPM_NONOTIFY;
        let chosen = menus::giving_way(|| TrackPopupMenuEx(menu, how, x, y, host, std::ptr::null()));
        DestroyMenu(menu);
        PostMessageW(host, WM_NULL, 0, 0);
        chosen as usize
    };
    match chosen {
        SHOW_ID => show_all(),
        LOCK_ID => lock_all(),
        QUIT_ID => quit(),
        _ => {}
    }
}

/// A second start of the program asks for something. Only what a double click can do.
fn asked(ask: Ask) -> Answer {
    if update::with(|s| s.closing) {
        return Answer::Updating;
    }
    if QUITTING.get() {
        return Answer::Ending;
    }
    match ask {
        Ask::Stay => {}
        Ask::Show => show_all(),
        Ask::File(_) => {
            if let Some(path) = ask.path() {
                REQUESTS.with_borrow_mut(|r| r.push_back(Request::Given(path)));
            }
            show_dialog();
            wake();
        }
    }
    Answer::Taken
}

unsafe extern "system" fn host_procedure(host: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    match msg {
        // SAFETY: the parameter of this very message.
        WM_COPYDATA => match unsafe { single::received(lp) } {
            Some(ask) => asked(ask) as LRESULT,
            None => 0,
        },
        tray::MESSAGE => {
            match tray::wish(wp, lp) {
                Some(Click::Open) => show_all(),
                Some(Click::Menu(x, y)) => menu(host, x, y),
                None => {}
            }
            0
        }
        WM_TIMER if wp == tray::RETRY => {
            tray::put();
            0
        }
        // Windows ends, or a setup program asks through the Restart Manager.
        WM_ENDSESSION => {
            if wp != 0 {
                tray::remove();
                quit();
            }
            0
        }
        // A program that closes every window of this one (taskkill) means the others.
        WM_CLOSE => 0,
        _ if msg != 0 && msg == NEW_TASKBAR.get() => {
            tray::again();
            0
        }
        // SAFETY: the arguments of this very message.
        _ => unsafe { DefWindowProcW(host, msg, wp, lp) },
    }
}

/// The hidden window. Dropping it takes the icon away.
pub(super) struct Host(HWND);

impl Host {
    /// `name`: a second start finds the window by it. A program beside one that does not answer
    /// has none.
    pub fn create(name: Option<&str>) -> Option<Self> {
        let title = wide(name.unwrap_or_default());
        // SAFETY: the class, the strings and the window are used on this thread. It is no
        // message-only window: those do not hear about a new taskbar or the end of the session.
        unsafe {
            let instance = GetModuleHandleW(null_mut());
            RegisterClassW(&WNDCLASSW {
                lpfnWndProc: Some(host_procedure),
                hInstance: instance,
                lpszClassName: single::CLASS,
                ..Default::default()
            });
            let host = CreateWindowExW(
                WS_EX_TOOLWINDOW,
                single::CLASS,
                title.as_ptr(),
                WS_POPUP,
                0,
                0,
                0,
                0,
                null_mut(),
                null_mut(),
                instance,
                null_mut(),
            );
            if host.is_null() {
                return None;
            }
            let message = RegisterWindowMessageW(w!("TaskbarCreated"));
            NEW_TASKBAR.set(message);
            // Explorer may tell a program that runs as administrator, too.
            ChangeWindowMessageFilterEx(host, message, MSGFLT_ALLOW, null_mut());
            HOST.set(host);
            Some(Self(host))
        }
    }

    #[cfg(test)]
    pub fn window(&self) -> HWND {
        self.0
    }
}

impl Drop for Host {
    fn drop(&mut self) {
        tray::remove();
        HOST.set(null_mut());
        // SAFETY: made by `create` on this thread.
        unsafe { DestroyWindow(self.0) };
    }
}

/// This start shows no window: what it would have asked or said waits for the first one.
pub(super) fn start_hidden(browser: Option<&'static str>) {
    LATER.set(Some(Later { browser }));
}

/// Whether `window` is the last one: every other one is closing already.
pub(super) fn is_last(windows: &[Window], window: HWND) -> bool {
    !windows.iter().any(|w| w.root != window && !w.closing && !w.done)
}

/// Whether `window` may show how an update goes and ask about it. A hidden one leaves that to a
/// window in sight. With none in sight, nobody waits for an answer.
pub(super) fn may_tell(window: HWND) -> bool {
    if visible(window) {
        return true;
    }
    if roots().into_iter().any(visible) {
        return false;
    }
    if !HOST.get().is_null() {
        update::with(|s| s.by_hand = false);
    }
    true
}

/// Look after what goes on without a window. Called on the timer, when nothing is queued.
pub(super) fn follow(windows: &mut [Window]) {
    let stays = settings::current().keep_running && !QUITTING.get();
    let open = windows.iter().any(|w| w.vault.is_some() && !w.locking);
    OPEN_NOW.set(open);
    if !HOST.get().is_null() {
        tray::show(HOST.get(), stays.then_some(open));
    }
    for at in 0..windows.len() {
        let Some(root) = windows.get(at).map(|w| w.root) else {
            continue;
        };
        let last = is_last(windows, root);
        let Some(w) = windows.get_mut(at) else { continue };
        if w.leaving && w.writing.is_none() {
            w.leaving = false;
            // A save that failed left the form or a draft: that stays in sight.
            if w.emergency.is_none() && w.editing.is_none() {
                if last && stays && tray::there() {
                    w.hide();
                } else {
                    send(root, Action::Close);
                }
            }
        }
        if visible(root) || w.closing {
            continue;
        }
        // Never out of sight and out of reach, nor with a draft that is only in memory.
        if w.emergency.is_some() || (!stays && !HOST.get().is_null()) {
            raise(root);
        }
    }
}

/// Every window is closing, for an update or because the user quits.
pub(super) fn ending() -> bool {
    QUITTING.get() || update::with(|s| s.closing)
}

/// A window did not close, because it has something that is not saved: the program goes on.
/// Quit can be chosen while a step runs, in a dialog: then the windows are yet to be asked.
pub(super) fn quit_refused(windows: &[Window]) {
    if !QUEUE.with_borrow(VecDeque::is_empty) {
        return;
    }
    if let Some(w) = windows.iter().find(|w| !w.closing)
        && QUITTING.take()
    {
        SHUTTING_DOWN.set(false);
        record_open_databases();
        raise(w.root);
    }
}

/// Do what a second start asked for. What is left needs a window of its own.
pub(super) fn settle(windows: &mut [Window], request: Request) -> Option<Request> {
    let Request::Given(path) = request else {
        return Some(request);
    };
    let path = match single::database(&path) {
        Ok(path) => path,
        Err(why) => {
            show_all();
            if let Some(w) = front_most().and_then(|front| windows.iter_mut().find(|w| w.root == front)) {
                w.status.set(why);
            }
            return None;
        }
    };
    if let Some(holder) = HELD.with_borrow(|open| open.holder(&path, 0)) {
        if let Some(w) = windows.iter_mut().find(|w| key(w.root) == holder) {
            w.stay();
        }
        raise(holder as HWND);
        return None;
    }
    if let Some(w) = windows.iter_mut().find(|w| w.is_blank()) {
        raise(w.root);
        let _scale = theme::scoped(w.root);
        let recovering = w.is_copy(&path);
        w.choose_path(path, recovering);
        return None;
    }
    Some(Request::Open(path))
}

impl Window {
    /// Nothing was chosen or begun in it.
    fn is_blank(&self) -> bool {
        self.path.is_none()
            && self.vault.is_none()
            && self.pending.is_none()
            && self.writing.is_none()
            && self.emergency.is_none()
            && !self.closing
            && !self.leaving
    }

    /// The last window is closed. `false`: close it, and with it the program.
    pub(super) fn put_away(&mut self) -> bool {
        if !settings::current().keep_running
            || !tray::there()
            || QUITTING.get()
            || update::with(|s| s.closing)
        {
            return false;
        }
        if !visible(self.root) {
            // Nobody can click on a hidden window: another program asks this one to end.
            return HIDDEN_AT.get().is_some_and(|at| at.elapsed() < SAME_CLICK);
        }
        let doing = Doing {
            emergency: self.emergency.is_some(),
            writing: self.writing.is_some(),
            // A form that cannot be read has something in it, too.
            typed: self.editing.is_some() && self.edits().map_or(true, |c| !c.is_empty()),
            unlocking: self.pending.is_some(),
        };
        match tray::leave(doing) {
            Leave::Close => return false,
            Leave::Wait => self.leaving = true,
            Leave::LockFirst => {
                self.leaving = true;
                self.lock();
            }
            Leave::Hide => self.hide(),
        }
        true
    }

    fn hide(&mut self) {
        if self.editing.is_some() {
            self.drop_edit();
        }
        // Work whose result would be a dialog.
        self.checking = None;
        self.recheck = None;
        self.importing = None;
        self.panes.end_drag();
        self.panes.view.conceal();
        self.wipe_pass();
        // The answer to a question of the menu is not told to nobody.
        update::with(|s| s.by_hand = false);
        HIDDEN_AT.set(Some(Instant::now()));
        // SAFETY: a window of this thread.
        unsafe { ShowWindow(self.root, SW_HIDE) };
        if !settings::current().keep_running_told {
            let _ = settings::update(|s| s.keep_running_told = true);
            tray::tell(
                "KeePassZero is still running",
                "Click its icon beside the clock to open it. A right click has Lock and Quit.",
            );
        }
    }

    /// It is wanted again: a close that waits for a save only locks. Quit and an update go on.
    fn stay(&mut self) {
        if !QUITTING.get() && !update::with(|s| s.closing) {
            self.leaving = false;
            self.closing = false;
            self.done = false;
        }
    }

    /// Where the keyboard starts on this page.
    pub(super) fn focus_page(&self) {
        if self.vault.is_some() {
            self.find.focus();
        } else if self.emergency.is_some() {
            self.export.focus();
        } else if self.hello_offer && !self.hw_check.checked() {
            self.hello.focus();
        } else if self.path.is_some() {
            self.pass.focus();
        } else {
            self.open.focus();
        }
    }

    /// The user asked for this window; `hidden`: it was out of sight before.
    pub(super) fn shown(&mut self, hidden: bool) {
        self.stay();
        if !hidden {
            return;
        }
        self.last = self.last.max(Instant::now());
        self.layout();
        self.focus_page();
        if let Some(later) = LATER.take() {
            if let Some(text) = later.browser {
                browser_ui::warn_not_started(self.root, text);
            }
            self.show_store_guide_if_due();
        }
    }
}
