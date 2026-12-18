//! Single-window Win32 shell. Window callbacks enqueue actions only, so a
//! nested message pump never borrows the session or aliases a Rust reference.
use super::{
    clipboard::Clipboard,
    session::{self, Pending},
};
use kpz_ffi::{EntrySummary, GroupInfo, SecretBytes, Vault};
use std::{
    cell::RefCell,
    collections::VecDeque,
    ffi::OsString,
    os::windows::ffi::OsStringExt,
    path::PathBuf,
    ptr::null_mut,
    sync::Arc,
    time::{Instant, SystemTime, UNIX_EPOCH},
};
use windows_sys::{
    Win32::{
        Foundation::*,
        Graphics::Gdi::*,
        System::{LibraryLoader::GetModuleHandleW, RemoteDesktop::*},
        UI::{
            Controls::{Dialogs::*, EM_EMPTYUNDOBUFFER, EM_SETLIMITTEXT},
            HiDpi::*,
            Input::KeyboardAndMouse::*,
            WindowsAndMessaging::*,
        },
    },
    core::w,
};
use zeroize::Zeroizing;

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

enum Event {
    Command(usize),
    Resize,
    Tick,
    Close,
}
thread_local! { static QUEUE: RefCell<VecDeque<Event>> = const { RefCell::new(VecDeque::new()) }; }
fn send(action: Event) {
    QUEUE.with_borrow_mut(|q| q.push_back(action));
}

unsafe extern "system" fn procedure(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    match msg {
        WM_COMMAND => {
            let id = wp & 0xffff;
            let notice = (wp >> 16) as u32;
            if matches!((id, notice), (FIND, EN_CHANGE) | (GROUP | ENTRY, LBN_SELCHANGE))
                || (notice == BN_CLICKED
                    && matches!(id, OPEN | KEY | UNLOCK | LOCK | USER | PASSWORD | CODE | CANCEL))
            {
                send(Event::Command(id));
            }
        }
        WM_SIZE if wp == SIZE_MINIMIZED as usize => send(Event::Command(LOCK)),
        WM_SIZE => send(Event::Resize),
        WM_WTSSESSION_CHANGE
            if matches!(
                wp as u32,
                WTS_SESSION_LOCK | WTS_CONSOLE_DISCONNECT | WTS_REMOTE_DISCONNECT
            ) =>
        {
            send(Event::Command(LOCK))
        }
        WM_POWERBROADCAST if wp == PBT_APMSUSPEND as usize => {
            send(Event::Command(LOCK));
            return 1;
        }
        WM_TIMER => send(Event::Tick),
        WM_CLOSE => send(Event::Close),
        WM_GETMINMAXINFO => {
            // SAFETY: Windows provides a writable MINMAXINFO for this message.
            unsafe {
                let scale = GetDpiForSystem() as i32;
                (*(lp as *mut MINMAXINFO)).ptMinTrackSize = POINT {
                    x: 780 * scale / 96,
                    y: 500 * scale / 96,
                };
            }
        }
        _ => return unsafe { DefWindowProcW(hwnd, msg, wp, lp) },
    }
    0
}

fn wide(text: &str) -> Vec<u16> {
    text.encode_utf16().chain([0]).collect()
}

#[derive(Copy, Clone)]
struct Control(HWND);
impl Control {
    fn set(self, text: &str) {
        unsafe {
            SetWindowTextW(self.0, wide(text).as_ptr());
        }
    }
    fn focus(self) {
        unsafe {
            SetFocus(self.0);
        }
    }
    fn enable(self, b: bool) {
        unsafe {
            EnableWindow(self.0, b.into());
        }
    }
    fn show(self, b: bool) {
        unsafe {
            ShowWindow(self.0, if b { SW_SHOW } else { SW_HIDE });
        }
    }
    fn message(self, msg: u32, wp: usize, lp: isize) -> isize {
        unsafe { SendMessageW(self.0, msg, wp, lp) }
    }
    fn input(self) -> Option<Zeroizing<String>> {
        // SAFETY: a synchronous read on the owning thread, including a terminator.
        unsafe {
            let n = GetWindowTextLengthW(self.0);
            let mut buf = Zeroizing::new(vec![0u16; n as usize + 1]);
            if GetWindowTextW(self.0, buf.as_mut_ptr(), n + 1) != n {
                return None;
            }
            buf.pop();
            String::from_utf16(&buf).ok().map(Zeroizing::new)
        }
    }
    fn reset(self) {
        self.message(LB_RESETCONTENT, 0, 0);
    }
    fn add(self, s: &str) -> bool {
        self.message(LB_ADDSTRING, 0, wide(s).as_ptr() as isize) >= 0
    }
    fn first(self) {
        self.message(LB_SETCURSEL, 0, 0);
    }
    fn index(self) -> usize {
        self.message(LB_GETCURSEL, 0, 0) as usize
    }
}

struct Window {
    root: HWND,
    icon: HICON,
    font: HFONT,
    heading: HFONT,
    scale: i32,
    title: Control,
    status: Control,
    open: Control,
    file: Control,
    key: Control,
    pass_label: Control,
    pass: Control,
    unlock: Control,
    cancel: Control,
    lock: Control,
    find: Control,
    find_label: Control,
    group_label: Control,
    groups: Control,
    entry_label: Control,
    entries: Control,
    detail_label: Control,
    details: Control,
    user: Control,
    password: Control,
    code: Control,
    path: Option<PathBuf>,
    key_path: Option<PathBuf>,
    pending: Option<Pending>,
    vault: Option<Arc<Vault>>,
    folders: Vec<GroupInfo>,
    rows: Vec<EntrySummary>,
    clipboard: Clipboard,
    last: Instant,
}

fn pick(owner: HWND, key: bool) -> Option<PathBuf> {
    let mut buffer = vec![0u16; 32768];
    let mut dialog = OPENFILENAMEW {
        lStructSize: size_of::<OPENFILENAMEW>() as u32,
        hwndOwner: owner,
        lpstrFile: buffer.as_mut_ptr(),
        nMaxFile: buffer.len() as u32,
        lpstrFilter: if key {
            w!("Key files\0*.key;*.keyx\0All files\0*.*\0")
        } else {
            w!("KeePass databases\0*.kdbx\0")
        },
        Flags: OFN_EXPLORER | OFN_FILEMUSTEXIST | OFN_PATHMUSTEXIST | OFN_DONTADDTORECENT | OFN_NOCHANGEDIR,
        ..Default::default()
    };
    // SAFETY: the dialog is modal and all buffers outlive it.
    if unsafe { GetOpenFileNameW(&mut dialog) } == 0 {
        return None;
    }
    Some(OsString::from_wide(buffer.split(|c| *c == 0).next()?).into())
}

impl Window {
    fn create() -> Option<Self> {
        // SAFETY: window class, strings and handles are used on this UI thread.
        unsafe {
            let instance = GetModuleHandleW(null_mut());
            let class = w!("KeePassZeroWindow");
            let wc = WNDCLASSW {
                lpfnWndProc: Some(procedure),
                hInstance: instance,
                hCursor: LoadCursorW(null_mut(), IDC_ARROW),
                hbrBackground: GetSysColorBrush(COLOR_BTNFACE),
                lpszClassName: class,
                ..Default::default()
            };
            RegisterClassW(&wc);
            let scale = GetDpiForSystem() as i32;
            let root = CreateWindowExW(
                0,
                class,
                w!("KeePassZero  •  Read-only preview"),
                WS_OVERLAPPEDWINDOW | WS_CLIPCHILDREN,
                CW_USEDEFAULT,
                CW_USEDEFAULT,
                1000 * scale / 96,
                640 * scale / 96,
                null_mut(),
                null_mut(),
                instance,
                null_mut(),
            );
            if root.is_null() {
                return None;
            }
            let make_font = |height: i32, weight: i32| {
                CreateFontW(
                    -height * scale / 96,
                    0,
                    0,
                    0,
                    weight,
                    0,
                    0,
                    0,
                    1,
                    0,
                    0,
                    0,
                    0,
                    w!("Segoe UI"),
                )
            };
            let font = make_font(16i32, 400);
            let heading = make_font(26, 600);
            let mut failed = false;
            let mut child = |kind, id: usize, label: &str, style: u32| {
                let h = CreateWindowExW(
                    0,
                    kind,
                    wide(label).as_ptr(),
                    WS_CHILD | style,
                    0,
                    0,
                    0,
                    0,
                    root,
                    id as HMENU,
                    instance,
                    null_mut(),
                );
                failed |= h.is_null();
                let c = Control(h);
                c.message(WM_SETFONT, font as usize, 0);
                c
            };
            macro_rules! label {
                ($s:expr) => {
                    child(w!("STATIC"), 0, $s, 0x80)
                };
            }
            macro_rules! button {
                ($id:expr,$s:expr) => {
                    child(w!("BUTTON"), $id, $s, WS_TABSTOP)
                };
            }
            macro_rules! list {
                ($id:expr) => {
                    child(
                        w!("LISTBOX"),
                        $id,
                        "",
                        WS_TABSTOP | WS_BORDER | WS_VSCROLL | (LBS_NOTIFY | LBS_NOINTEGRALHEIGHT) as u32,
                    )
                };
            }
            let edit = WS_TABSTOP | WS_BORDER | ES_AUTOHSCROLL as u32;
            let png = include_bytes!(
                "../../../../../apple/App-macOS/Assets.xcassets/AppIcon.appiconset/Vault-128x128-1x.png"
            );
            let icon =
                CreateIconFromResourceEx(png.as_ptr(), png.len() as u32, 1, 0x30000, 0, 0, LR_DEFAULTCOLOR);
            if !icon.is_null() {
                SendMessageW(root, WM_SETICON, ICON_BIG as usize, icon as isize);
                SendMessageW(root, WM_SETICON, ICON_SMALL as usize, icon as isize);
            }
            let window = Self {
                icon,
                root,
                font,
                heading,
                scale,
                title: label!("KeePassZero"),
                status: label!("Choose a database to get started."),
                open: button!(OPEN, "Open database…"),
                file: label!("No database selected"),
                pass_label: label!("Master password"),
                pass: child(w!("EDIT"), PASS, "", edit | ES_PASSWORD as u32),
                key: button!(KEY, "Add key file…"),
                unlock: button!(UNLOCK, "Unlock"),
                cancel: button!(CANCEL, "Cancel"),
                find_label: label!("Search"),
                find: child(w!("EDIT"), FIND, "", edit),
                lock: button!(LOCK, "Lock   Ctrl+L"),
                group_label: label!("Groups"),
                groups: list!(GROUP),
                entry_label: label!("Entries"),
                entries: list!(ENTRY),
                detail_label: label!("Details"),
                details: label!(""),
                user: button!(USER, "Copy username"),
                password: button!(PASSWORD, "Copy password"),
                code: button!(CODE, "Copy one-time code"),
                path: None,
                key_path: None,
                pending: None,
                vault: None,
                folders: Vec::new(),
                rows: Vec::new(),
                clipboard: Clipboard::default(),
                last: Instant::now(),
            };
            if failed
                || SetTimer(root, 1, 150, None) == 0
                || WTSRegisterSessionNotification(root, NOTIFY_FOR_THIS_SESSION) == 0
            {
                return None;
            }
            window.title.message(WM_SETFONT, heading as usize, 0);
            window.pass.message(EM_SETLIMITTEXT, 65535, 0);
            window.find.message(EM_SETLIMITTEXT, 1024, 0);
            window.layout();
            Some(window)
        }
    }

    fn layout(&self) {
        let s = |v: i32| v * self.scale / 96;
        let mut r = RECT::default();
        unsafe {
            GetClientRect(self.root, &mut r);
        }
        let (w, h) = (r.right * 96 / self.scale, r.bottom * 96 / self.scale);
        let place = |c: Control, x, y, width, height| unsafe {
            MoveWindow(c.0, s(x), s(y), s(width), s(height), 1);
        };
        let unlocked = self.vault.is_some();
        let busy = self.pending.is_some();
        for c in [
            self.open,
            self.key,
            self.file,
            self.unlock,
            self.pass_label,
            self.pass,
        ] {
            c.show(!unlocked);
        }
        for c in [self.open, self.key, self.pass, self.unlock] {
            c.enable(!busy && (c.0 == self.open.0 || self.path.is_some()));
        }
        self.cancel.show(busy);
        for c in [
            self.find_label,
            self.find,
            self.lock,
            self.group_label,
            self.groups,
            self.entry_label,
            self.entries,
            self.detail_label,
            self.details,
            self.user,
            self.password,
            self.code,
        ] {
            c.show(unlocked);
        }
        self.title.show(true);
        self.status.show(true);
        if unlocked {
            let a = w / 4;
            let b = w * 62 / 100;
            place(self.title, 22, 18, a - 20, 40);
            place(self.find_label, a, 27, 64, 26);
            place(self.find, a + 65, 20, w - a - 226, 33);
            place(self.lock, w - 144, 18, 122, 37);
            place(self.group_label, 22, 82, a - 32, 26);
            place(self.groups, 22, 110, a - 36, h - 170);
            place(self.entry_label, a, 82, b - a - 14, 26);
            place(self.entries, a, 110, b - a - 14, h - 170);
            place(self.detail_label, b, 82, w - b - 24, 26);
            place(self.details, b, 110, w - b - 24, h - 314);
            for (i, c) in [self.user, self.password, self.code].into_iter().enumerate() {
                place(c, b, h - 188 + i as i32 * 44, w - b - 22, 36);
            }
            place(self.status, 22, h - 40, w - 44, 32);
        } else {
            let x = (w - 440) / 2;
            let y = (h - 360) / 2;
            place(self.title, x, y, 440, 44);
            place(self.open, x, y + 60, 162, 36);
            place(self.file, x + 178, y + 67, 262, 28);
            place(self.pass_label, x, y + 120, 440, 26);
            place(self.pass, x, y + 150, 440, 36);
            place(self.key, x, y + 204, 210, 38);
            place(self.unlock, x + 230, y + 204, 210, 38);
            place(self.status, x, y + 262, 440, 52);
            place(self.cancel, x + 230, y + 316, 210, 36);
        }
    }
    fn wipe_pass(&self) {
        self.pass.set("");
        self.pass.message(EM_EMPTYUNDOBUFFER, 0, 0);
    }

    fn lock(&mut self) {
        self.pending = None;
        if let Some(v) = self.vault.take() {
            v.lock();
        }
        self.clipboard.clear(self.root, true);
        self.wipe_pass();
        self.find.set("");
        self.find.message(EM_EMPTYUNDOBUFFER, 0, 0);
        self.groups.reset();
        self.entries.reset();
        self.rows.clear();
        self.folders.clear();
        self.details.set("");
        self.status.set("Locked. Enter your credentials to unlock.");
        self.layout();
        self.pass.focus();
    }

    fn start(&mut self) {
        let Some(path) = self.path.clone() else { return };
        let input = self.pass.input();
        self.wipe_pass();
        let Some(mut input) = input else {
            self.status.set("Cannot read password.");
            return;
        };
        let password = if input.is_empty() && self.key_path.is_some() {
            None
        } else {
            Some(SecretBytes::new(std::mem::take(&mut *input).into_bytes()))
        };
        match Pending::start(path, self.key_path.clone(), password) {
            Ok(worker) => {
                self.pending = Some(worker);
                self.status.set("Unlocking…");
                self.layout();
                self.cancel.focus();
            }
            Err(e) => self.status.set(e),
        }
    }

    fn tick(&mut self) {
        self.clipboard.clear(self.root, self.vault.is_none());
        if (self.vault.is_some()
            || self.pending.is_some()
            || unsafe { GetWindowTextLengthW(self.pass.0) } > 0)
            && session::expired(self.last, Instant::now(), session::IDLE)
        {
            self.lock();
            return;
        }
        let Some(result) = self.pending.as_ref().and_then(Pending::poll) else {
            return;
        };
        self.pending = None;
        match result {
            Err(e) => {
                self.status.set(e);
                self.layout();
                self.pass.focus();
            }
            Ok(v) => {
                let Ok(groups) = v.groups() else {
                    self.lock();
                    return;
                };
                self.folders = groups;
                self.vault = Some(v);
                if !self.groups.add("All entries")
                    || self.folders.iter().any(|g| {
                        !self
                            .groups
                            .add(&format!("{}{}", "  ".repeat(g.depth as usize), g.name))
                    })
                {
                    self.lock();
                    self.status.set("Cannot display groups.");
                    return;
                }
                self.groups.first();
                self.layout();
                self.refresh();
                self.find.focus();
            }
        }
    }

    fn refresh(&mut self) {
        let Some(v) = &self.vault else { return };
        let group = self
            .groups
            .index()
            .checked_sub(1)
            .and_then(|i| self.folders.get(i))
            .map(|g| g.id.clone());
        let query = self.find.input();
        self.entries.reset();
        self.rows.clear();
        let Some(query) = query else {
            self.detail();
            self.status.set("Cannot read the search text.");
            return;
        };
        match session::search(v, query.to_string(), group) {
            Ok(rows) => {
                for row in rows {
                    let title = row
                        .title
                        .as_deref()
                        .filter(|s| !s.is_empty())
                        .unwrap_or("Untitled");
                    if !self.entries.add(title) {
                        self.entries.reset();
                        self.rows.clear();
                        self.status.set("Cannot display entries.");
                        self.detail();
                        return;
                    }
                    self.rows.push(row);
                }
                self.entries.first();
                self.status.set(&format!(
                    "{} entries     •     Read-only     •     Locks after 5 minutes of inactivity",
                    self.rows.len()
                ));
            }
            Err(e) => self.status.set(e),
        }
        self.detail();
    }

    fn detail(&self) {
        let row = self.rows.get(self.entries.index());
        self.user.enable(row.is_some_and(|r| r.user_name.is_some()));
        self.password.enable(row.is_some_and(|r| r.has_password));
        self.code.enable(row.is_some_and(|r| r.has_otp));
        if let Some(row) = row {
            self.details.set(&format!(
                "{}\r\n\r\nUsername\r\n{}\r\n\r\nWebsite\r\n{}",
                row.title.as_deref().unwrap_or("Untitled"),
                row.user_name.as_deref().unwrap_or("—"),
                row.url.as_deref().unwrap_or("—")
            ));
        } else {
            self.details.set("No entry selected");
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
            let field = if id == USER { "UserName" } else { "Password" };
            Zeroizing::new(vault.resolve(row.id.clone(), field.into()).ok()?)
        };
        self.clipboard.copy(self.root, std::str::from_utf8(&value).ok()?)
    }

    fn command(&mut self, id: usize) {
        if id == LOCK || id == CANCEL {
            self.lock();
            return;
        }
        if self.pending.is_some() {
            return;
        }
        if self.vault.is_some() {
            match id {
                FIND | GROUP => self.refresh(),
                ENTRY => self.detail(),
                USER | PASSWORD | CODE => {
                    let copied = self.copy(id).is_some();
                    self.status.set(if copied {
                        "Copied. Clears in 30 seconds or on lock."
                    } else {
                        "Cannot copy this value."
                    });
                }
                _ => {}
            }
        } else {
            match id {
                OPEN => {
                    if let Some(path) = pick(self.root, false) {
                        self.wipe_pass();
                        self.file
                            .set(&path.file_name().unwrap_or_default().to_string_lossy());
                        self.path = Some(path);
                        self.key_path = None;
                        self.key.set("Add key file…");
                        self.status.set("Use a password, a key file, or both.");
                        self.layout();
                        self.pass.focus();
                    }
                }
                KEY if self.path.is_some() => {
                    if self.key_path.is_some() {
                        self.key_path = None;
                    } else {
                        self.key_path = pick(self.root, true);
                    }
                    self.key.set(if self.key_path.is_some() {
                        "Remove key file"
                    } else {
                        "Add key file…"
                    });
                    self.pass.focus();
                }
                UNLOCK => self.start(),
                _ => {}
            }
        }
    }

    fn keyboard(&mut self, msg: &MSG) -> bool {
        if msg.message != WM_KEYDOWN {
            return false;
        }
        let key = msg.wParam as u16;
        if unsafe { GetKeyState(VK_CONTROL as i32) } < 0 {
            match key {
                VK_L => self.lock(),
                VK_F if self.vault.is_some() => self.find.focus(),
                VK_O if self.vault.is_none() => self.command(OPEN),
                _ => return false,
            }
        } else if key == VK_RETURN && msg.hwnd == self.pass.0 {
            self.command(UNLOCK);
        } else if key == VK_ESCAPE {
            self.lock();
        } else {
            return false;
        }
        true
    }
}

impl Drop for Window {
    fn drop(&mut self) {
        if let Some(v) = self.vault.take() {
            v.lock();
        }
        self.pending = None;
        self.wipe_pass();
        self.clipboard.clear(self.root, true);
        // SAFETY: controls belong to root. Destroy before releasing their fonts.
        unsafe {
            KillTimer(self.root, 1);
            WTSUnRegisterSessionNotification(self.root);
            DestroyWindow(self.root);
            if !self.icon.is_null() {
                DestroyIcon(self.icon);
            }
            DeleteObject(self.font);
            DeleteObject(self.heading);
        }
    }
}

pub fn run() {
    unsafe {
        SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_SYSTEM_AWARE);
    }
    let Some(mut window) = Window::create() else {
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
    // SAFETY: dispatch on the thread that owns the window until close or quit.
    unsafe {
        ShowWindow(window.root, SW_SHOW);
        window.open.focus();
        let mut msg = MSG::default();
        loop {
            while let Some(action) = QUEUE.with_borrow_mut(VecDeque::pop_front) {
                match action {
                    Event::Command(id) => window.command(id),
                    Event::Resize => window.layout(),
                    Event::Tick => window.tick(),
                    Event::Close => return,
                }
            }
            if GetMessageW(&mut msg, null_mut(), 0, 0) <= 0 {
                return;
            }
            if matches!(
                msg.message,
                WM_KEYDOWN | WM_LBUTTONDOWN | WM_RBUTTONDOWN | WM_MOUSEWHEEL
            ) {
                window.last = Instant::now();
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
    use super::*;
    use std::time::Duration;

    #[test]
    fn native_controls_filter_cancel_and_lock() -> Result<(), &'static str> {
        let mut window = Window::create().ok_or("no Windows desktop")?;
        assert!(!window.icon.is_null());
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
        assert!(window.details.input().is_some_and(|s| !s.is_empty()));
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
        assert!(window.details.input().is_some_and(|s| s.is_empty()));
        assert!(window.entries.message(LB_GETCOUNT, 0, 0) == 0);
        assert!(window.groups.message(LB_GETCOUNT, 0, 0) == 0);
        Ok(())
    }
}
