//! The controls of a window: how they are made, and where they go on each of its four pages (no
//! database, locked, browsing, editing). Places are in 96ths of an inch, on a grid of 4 and 8.
use super::*;
use crate::theme::{Kind, Tone};

/// Two styles of a STATIC, as in winuser.h.
const SS_CENTER: u32 = 0x1;
const SS_OWNERDRAW: u32 = 0xD;

/// The heights of the bar above, the strip under it and the foot.
const BAR: i32 = 56;
const STRIP: i32 = 44;
const FOOT: i32 = 32;
/// The bar with Save and Cancel under a form.
const FORM_FOOT: i32 = 60;
/// A button that only has a sign.
const SIGN: i32 = 32;
/// The heads of the table's columns.
const HEADS: i32 = 28;

impl Window {
    pub(super) fn create() -> Option<Self> {
        // SAFETY: window class, strings and handles are used on this UI thread.
        unsafe {
            let instance = GetModuleHandleW(null_mut());
            let class = w!("KeePassZeroWindow");
            let wc = WNDCLASSW {
                lpfnWndProc: Some(procedure),
                hInstance: instance,
                hCursor: LoadCursorW(null_mut(), IDC_ARROW),
                hbrBackground: null_mut(),
                lpszClassName: class,
                ..Default::default()
            };
            // Every window shares the class: the second registration is refused, harmlessly.
            RegisterClassW(&wc);
            let root = CreateWindowExW(
                0,
                class,
                w!("KeePassZero"),
                WS_OVERLAPPEDWINDOW | WS_CLIPCHILDREN,
                CW_USEDEFAULT,
                CW_USEDEFAULT,
                px(1120),
                px(740),
                null_mut(),
                null_mut(),
                instance,
                null_mut(),
            );
            if root.is_null() {
                return None;
            }
            // The display the window came up on may have another scale than the system's.
            theme::use_scale(GetDpiForWindow(root) as i32);
            let scale = theme::dpi();
            SetWindowPos(
                root,
                null_mut(),
                0,
                0,
                px(1120),
                px(740),
                SWP_NOMOVE | SWP_NOZORDER | SWP_NOACTIVATE,
            );
            theme::dress_frame(root, theme::look().chrome);
            localtime::register_date_box();
            let body = theme::font(Face::Body);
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
                c.message(WM_SETFONT, body as usize, 0);
                c
            };
            // SS_NOPREFIX: an ampersand in a name is only an ampersand.
            macro_rules! label {
                ($s:expr, $face:expr, $tone:expr) => {{
                    let c = child(w!("STATIC"), 0, $s, 0x80);
                    theme::style_text(c.0, $face, $tone, false);
                    c
                }};
            }
            // A text or picture that `Panes` draws. Its text is still the name of the control.
            macro_rules! part {
                ($part:expr, $s:expr, $content:expr) => {{
                    let c = child(w!("STATIC"), $part as usize, $s, SS_OWNERDRAW);
                    theme::style_text(c.0, Face::Body, Tone::Plain, $content);
                    c
                }};
            }
            macro_rules! button {
                ($id:expr, $s:expr, $kind:expr, $glyph:expr, $content:expr) => {{
                    let c = child(w!("BUTTON"), $id, $s, WS_TABSTOP);
                    theme::style_button(c.0, $kind, $glyph, $content);
                    c
                }};
            }
            // The lists of the window have a thin scroll bar of their own (see `scroll`).
            macro_rules! list {
                ($id:expr, $draw:expr) => {
                    child(
                        w!("LISTBOX"),
                        $id,
                        "",
                        WS_TABSTOP | (LBS_NOTIFY | LBS_NOINTEGRALHEIGHT | LBS_HASSTRINGS | $draw) as u32,
                    )
                };
            }
            let edit = WS_TABSTOP | ES_AUTOHSCROLL as u32;
            let png = include_bytes!(
                "../../../../../apple/App-macOS/Assets.xcassets/AppIcon.appiconset/Vault-128x128-1x.png"
            );
            let icon =
                CreateIconFromResourceEx(png.as_ptr(), png.len() as u32, 1, 0x30000, 0, 0, LR_DEFAULTCOLOR);
            if !icon.is_null() {
                SendMessageW(root, WM_SETICON, ICON_BIG as usize, icon as isize);
                SendMessageW(root, WM_SETICON, ICON_SMALL as usize, icon as isize);
            }
            // Tab goes through a page in the order in which the controls are made here.
            use Kind::{Normal, Primary, Quiet as Flat, Sign};
            let back = button!(BACK, "Another database", Flat, Some(theme::BACK), false);
            let new_entry = button!(NEW, "New entry", Primary, Some(theme::ADD), false);
            let export = button!(EXPORT, "Save recovered copy…", Primary, None, false);
            let find_label = part!(Part::Magnifier, "Search", false);
            let find = child(w!("EDIT"), FIND, "", edit);
            let undo = button!(UNDO, "Undo", Sign, Some(theme::UNDO), false);
            let redo = button!(REDO, "Redo", Sign, Some(theme::REDO), false);
            let app = part!(Part::App, "", false);
            let brand = label!("KeePassZero", Face::Display, Tone::Plain);
            let tagline = label!(
                "A password manager for KeePass databases.\nEverything stays on this PC.",
                Face::Body,
                Tone::Quiet
            );
            for c in [brand, tagline] {
                SetWindowLongPtrW(
                    c.0,
                    GWL_STYLE,
                    GetWindowLongPtrW(c.0, GWL_STYLE) | SS_CENTER as isize,
                );
            }
            let open = button!(OPEN, "Open database…", Primary, None, false);
            let new_db = button!(NEW_DB, "New database…", Normal, None, false);
            let recent_label = label!("Recent", Face::SmallStrong, Tone::Quiet);
            let recent = list!(RECENT, LBS_OWNERDRAWFIXED);
            let recent_clear = button!(RECENT_CLEAR, "Clear list", Flat, None, false);
            let file = part!(Part::FileName, "", false);
            let folder = part!(Part::Folder, "", false);
            let pass_label = label!("Master password", Face::Small, Tone::Quiet);
            let pass = child(w!("EDIT"), PASS, "", edit | ES_PASSWORD as u32);
            let eye = button!(EYE, "Show or hide what you type", Sign, Some(theme::EYE), false);
            let unlock = button!(UNLOCK, "Unlock", Primary, None, false);
            let cancel = button!(CANCEL, "Cancel", Normal, None, false);
            let hello = button!(
                HELLO,
                "Unlock with Windows Hello",
                Normal,
                Some(theme::PASSKEY),
                false
            );
            let key = button!(KEY, KEY_FILE, Flat, Some(theme::KEY), false);
            let hw_check = child(
                w!("BUTTON"),
                HW_CHECK,
                "Use a hardware key (YubiKey)",
                WS_TABSTOP | BS_AUTOCHECKBOX as u32,
            );
            let drop_list = WS_TABSTOP | WS_VSCROLL | CBS_DROPDOWNLIST as u32;
            let hw_keys = child(w!("COMBOBOX"), HW_KEYS, "", drop_list);
            let hw_slot = child(w!("COMBOBOX"), HW_SLOT, "", drop_list);
            let hw_refresh = button!(
                HW_REFRESH,
                "Look for keys again",
                Sign,
                Some(theme::REFRESH),
                false
            );
            let hw_note = label!("", Face::Small, Tone::Quiet);
            let hello_forget = button!(HELLO_FORGET, "Forget Windows Hello", Flat, None, false);
            let recover = button!(RECOVER, "Recover…", Flat, Some(theme::HISTORY), false);
            // Browsing: the list on the left, the entries, the details.
            let groups = list!(GROUP, LBS_OWNERDRAWVARIABLE);
            let new_group = button!(NEW_GROUP, "New group", Flat, Some(theme::ADD), false);
            theme::align_left(new_group.0);
            let group_more = button!(GROUP_MORE, "More for this group", Sign, Some(theme::MORE), false);
            let entry_label = part!(Part::Place, "", true);
            let entry_count = part!(Part::Count, "", true);
            let sort = button!(SORT_MENU, "Sort order", Sign, Some(theme::SORT), true);
            let columns = std::array::from_fn(|i| {
                let name = listing::COLUMNS.get(i).copied().unwrap_or("");
                button!(COLUMN + i, name, Kind::Column, None, true)
            });
            let entries = list!(ENTRY, LBS_OWNERDRAWFIXED);
            let tile = part!(Part::Tile, "", true);
            let detail_label = part!(Part::Title, "", true);
            let group_path = part!(Part::Path, "", true);
            let edit_entry = button!(EDIT, "Edit", Normal, Some(theme::EDIT), true);
            let restore = button!(MOVE_ENTRY, "Restore…", Normal, Some(theme::UNDO), true);
            let star = button!(FAVORITE, "Add to favorites", Sign, Some(theme::STAR), true);
            let more = button!(MORE, "More for this entry", Sign, Some(theme::MORE), true);
            let details = list!(DETAILS, LBS_OWNERDRAWVARIABLE);
            // The form.
            let title = part!(Part::Heading, "", false);
            let fields = ["Title", "Username", "Website", "New password", "Notes"];
            let fields = std::array::from_fn(|i| {
                let label = label!(fields.get(i).copied().unwrap_or(""), Face::Body, Tone::Quiet);
                let style = match i {
                    3 => edit | ES_PASSWORD as u32,
                    4 => WS_TABSTOP | WS_VSCROLL | (ES_MULTILINE | ES_WANTRETURN | ES_AUTOVSCROLL) as u32,
                    _ => edit,
                };
                (label, child(w!("EDIT"), 201 + i, "", style))
            });
            let form_eye = button!(
                EYE_FORM,
                "Show or hide the password",
                Sign,
                Some(theme::EYE),
                false
            );
            let generate = button!(GENERATE, "Generate…", Normal, None, false);
            let strength = part!(Part::Strength, "", false);
            let tags_label = label!("Tags", Face::Body, Tone::Quiet);
            let tags = child(w!("EDIT"), TAGS_FIELD, "", edit);
            let expires_label = label!("Expires", Face::Body, Tone::Quiet);
            let expires = child(DATETIMEPICK_CLASSW, EXPIRES, "", WS_TABSTOP | DTS_SHOWNONE);
            let cf_label = label!("Custom fields", Face::Body, Tone::Quiet);
            let cf_list = list!(CF_LIST, LBS_OWNERDRAWFIXED);
            SetWindowLongPtrW(
                cf_list.0,
                GWL_STYLE,
                GetWindowLongPtrW(cf_list.0, GWL_STYLE) | WS_VSCROLL as isize,
            );
            theme::style_box(cf_list.0);
            let cf_add = button!(CF_ADD, "Add…", Flat, Some(theme::ADD), false);
            let cf_edit = button!(CF_EDIT, "Edit…", Flat, None, false);
            let cf_remove = button!(CF_REMOVE, "Remove", Flat, None, false);
            let cf_protect = button!(CF_PROTECT, "Protect on/off", Flat, None, false);
            let discard = button!(DISCARD, "Cancel", Normal, None, false);
            let save = button!(SAVE, "Save", Primary, None, false);
            let hw_cancel = button!(HW_CANCEL, "Cancel key wait", Normal, None, false);
            let lock = button!(LOCK, "Lock", Sign, Some(theme::LOCK), false);
            let menu_button = button!(MENU, "Menu", Sign, Some(theme::MORE), false);
            let status = part!(Part::Status, "", false);

            let view = DetailList::new(
                details,
                Acts {
                    copy: COPY_VALUE,
                    show: SHOW,
                    open: OPEN_SITE,
                    code: CODE,
                    save: SAVE_ATTACH,
                    history: HISTORY,
                },
            );
            let ids = Ids {
                places: GROUP,
                entries: ENTRY,
                details: DETAILS,
                recent: RECENT,
                boxed: CF_LIST,
            };
            let panes = Rc::new(Panes::new(root, view, [groups, entries, recent], ids, png));
            panes.attach();
            // Both can show what is typed.
            guard_copy(pass.0);
            if let Some((_, password)) = fields.get(3) {
                guard_copy(password.0);
            }
            let window = Self {
                icon,
                root,
                scale,
                look: Cell::new(theme::look()),
                panes: panes.clone(),
                menus: Menus::new(),
                back,
                app,
                brand,
                tagline,
                folder,
                eye,
                form_eye,
                undo,
                redo,
                menu_button,
                group_more,
                entry_count,
                sort,
                columns,
                tile,
                group_path,
                restore,
                star,
                more,
                title,
                status,
                open,
                new_db,
                file,
                pass_label,
                pass,
                key,
                unlock,
                hello,
                hello_forget,
                hw_check,
                hw_keys,
                hw_slot,
                hw_refresh,
                hw_note,
                hw_cancel,
                cancel,
                find_label,
                find,
                lock,
                groups,
                entry_label,
                entries,
                detail_label,
                details,
                new_entry,
                edit: edit_entry,
                recover,
                export,
                new_group,
                generate,
                strength,
                tags_label,
                tags,
                cf_label,
                cf_list,
                cf_add,
                cf_edit,
                cf_remove,
                cf_protect,
                recent_label,
                recent,
                recent_clear,
                recent_paths: Vec::new(),
                pending_copies: Cell::new(0),
                eyes: Cell::new(None),
                turned: Cell::new(None),
                done: false,
                custom: Vec::new(),
                stored_fields: Vec::new(),
                stored_tags: Vec::new(),
                detail_entry: RefCell::default(),
                shown_files: RefCell::default(),
                head: Cell::new(Head::None),
                expires_label,
                expires,
                stored_expiry: None,
                expiry_blocked: false,
                attachments: RefCell::new(Vec::new()),
                generator: passgen::Settings::default(),
                structural: None,
                drafting: false,
                rekey: None,
                fields,
                save,
                discard,
                blocked: [false; 5],
                editing: None,
                upgrade: false,
                identity: None,
                backups: saving::folder(),
                recovering: false,
                writing: None,
                copying: None,
                checking: None,
                recheck: None,
                importing: None,
                watch: None,
                parked: None,
                notice: None,
                emergency: None,
                closing: false,
                file_read_only: false,
                path: None,
                key_path: None,
                key_in_file: newdb::KeyFileInUse::Unknown,
                pending: None,
                attempt: None,
                hello_offer: false,
                hello_slot: None,
                hello_session: None,
                hw_found: Vec::new(),
                locking: false,
                weak_kdf: None,
                key_device: None,
                pending_key: None,
                hw_after: None,
                hello_job: None,
                vault: None,
                link: browser_ui::Link::new(browser_ui::global()),
                browser_flush: false,
                retry_sync: None,
                folders: Vec::new(),
                tag_lines: Vec::new(),
                rows: Vec::new(),
                clipboard: Clipboard::default(),
                last: Instant::now(),
            };
            let mut window = window;
            if failed
                || SetTimer(root, 1, 150, None) == 0
                || WTSRegisterSessionNotification(root, NOTIFY_FOR_THIS_SESSION) == 0
            {
                return None;
            }
            for name in hwkey::SLOT_NAMES {
                window.hw_slot.drop_add(name);
            }
            window.hw_slot.pick(0);
            window.pass.message(EM_SETLIMITTEXT, 65535, 0);
            window.find.message(EM_SETLIMITTEXT, 1024, 0);
            theme::hint(window.find.0, "Search the whole database (Ctrl+F)");
            window.tags.message(EM_SETLIMITTEXT, 4096, 0);
            theme::hint(window.tags.0, "work; travel");
            for (_, control) in window.fields {
                control.message(EM_SETLIMITTEXT, 1_048_576, 0);
            }
            DateBox(window.expires.0).set_up();
            theme::in_field(window.eye.0);
            theme::in_field(window.form_eye.0);
            theme::align_left(window.key.0);
            for (button, text) in [
                (window.eye, "Show or hide what you type"),
                (window.form_eye, "Show or hide the password"),
                (window.undo, "Undo (Ctrl+Z)"),
                (window.redo, "Redo (Ctrl+Y)"),
                (window.lock, "Lock (Ctrl+L)"),
                (window.menu_button, "Menu (F10)"),
                (window.hw_refresh, "Look for keys again"),
                (window.group_more, "More for this group"),
                (window.sort, "Sort order"),
                (window.more, "More for this entry"),
            ] {
                theme::tip(panes.tips, button.0, text);
            }
            theme::dress_children(root);
            window.order_editor();
            window.update_recovery_hint();
            window.fill_recent();
            fit_to_screen(root);
            window.layout();
            // Where the keyboard is shows once it is used (see `theme::follow_cues`).
            SendMessageW(root, WM_CHANGEUISTATE, UIS_INITIALIZE as usize, 0);
            HELD.with_borrow_mut(|open| open.add(super::key(root)));
            VIEWS.with_borrow_mut(|v| v.push((root, panes)));
            Some(window)
        }
    }

    /// Tab goes through the editor from top to bottom. Tab follows the order of the controls
    /// in the window, and a screen reader takes a box's name from the label just before it.
    pub(super) fn order_editor(&self) {
        let mut order = Vec::new();
        for i in FORM_ORDER {
            let Some((label, control)) = self.fields.get(i) else {
                continue;
            };
            order.extend([*label, *control]);
            if i == 3 {
                order.extend([self.form_eye, self.generate, self.strength]);
            }
        }
        order.extend([
            self.tags_label,
            self.tags,
            self.expires_label,
            self.expires,
            self.cf_label,
            self.cf_list,
            self.cf_add,
            self.cf_edit,
            self.cf_remove,
            self.cf_protect,
            self.discard,
            self.save,
            self.lock,
            self.menu_button,
        ]);
        for control in order {
            // SAFETY: controls of this window; only their order changes.
            unsafe {
                SetWindowPos(
                    control.0,
                    HWND_BOTTOM,
                    0,
                    0,
                    0,
                    0,
                    SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE,
                );
            }
        }
    }

    pub(super) fn page(&self) -> Page {
        if self.vault.is_some() && !self.locking {
            if self.editing.is_some() {
                Page::Edit
            } else {
                Page::Browse
            }
        } else if self.path.is_some() || self.pending.is_some() || self.emergency.is_some() {
            Page::Unlock
        } else {
            Page::Start
        }
    }

    pub(super) fn layout(&self) {
        let page = self.page();
        // Also of a minimized window: its menu commands and shortcuts follow it.
        self.states(page);
        let mut r = RECT::default();
        // SAFETY: plain queries of this window.
        unsafe {
            GetClientRect(self.root, &mut r);
            if IsIconic(self.root) != 0 {
                self.conceal();
                return;
            }
        }
        let (w, h) = (r.right * 96 / self.scale, r.bottom * 96 / self.scale);
        let writing = self.writing.is_some();
        if page != Page::Browse || writing {
            self.conceal();
        }
        // Where every control of this page goes; the others are hidden.
        let places = match page {
            Page::Start => self.start_page(w, h),
            Page::Unlock => self.unlock_page(w, h),
            Page::Browse => self.browse_page(w, h),
            Page::Edit => self.edit_page(w, h),
        };
        let turned = self.panes.page.replace(page) != page;
        if turned {
            self.turned.set(Some(Instant::now()));
        }
        // SAFETY: moves and shows the controls of this window.
        unsafe {
            let mut child = GetWindow(self.root, GW_CHILD);
            while !child.is_null() {
                if !places.iter().any(|p| p.0.0 == child) {
                    ShowWindow(child, SW_HIDE);
                }
                child = GetWindow(child, GW_HWNDNEXT);
            }
            for Placed(control, [x, y, width, height], how) in places {
                let (x, y, width, height) = (px(x), px(y), px(width).max(0), px(height).max(0));
                let frame = draw::rect(x, y, width, height);
                match how {
                    How::Plain => {
                        MoveWindow(control.0, x, y, width, height, 1);
                    }
                    How::Field(extra) => theme::place_edit(control.0, &frame, 0, px(extra)),
                    How::Search => theme::place_edit(control.0, &frame, px(22), 0),
                }
                ShowWindow(control.0, SW_SHOWNA);
                // Lines are shortened to the width, so what was drawn for another one is stale. And
                // Windows moves the pixels of a control along, with those of a neighbour in them.
                InvalidateRect(control.0, std::ptr::null(), 0);
            }
            InvalidateRect(self.root, std::ptr::null(), 0);
        }
        // Last: the lines of the details are broken to the size the list has now.
        if page == Page::Browse && !writing {
            self.detail();
        }
        self.window_title();
    }

    /// The title bar names the database; its file name is on the locked page too.
    fn window_title(&self) {
        let name = self
            .path
            .as_deref()
            .and_then(|p| p.file_stem())
            .map(|n| format!("{} - KeePassZero", n.to_string_lossy()))
            .unwrap_or_else(|| "KeePassZero".to_owned());
        let root = Control(self.root);
        if root.input().as_deref() != Some(&name) {
            root.set(&name);
        }
    }

    /// What can be used now, whatever the page shows.
    fn states(&self, page: Page) {
        let busy = self.pending.is_some() || self.writing.is_some();
        let writing = self.writing.is_some();
        let browsing = page == Page::Browse;
        let locked = matches!(page, Page::Start | Page::Unlock);
        let emergency = self.emergency.is_some();
        let change = browsing && !writing && !self.recovering;
        self.entry_menu();
        for id in [HEALTH, IMPORT, EXPORT_CSV, DATABASE] {
            self.menus.enable(id, change);
        }
        self.menus.enable(MERGE, change && self.watch.is_some());
        self.menus
            .enable(NEW_DB, page != Page::Edit && !busy && !emergency);
        self.menus.enable(OPEN, page != Page::Edit && !busy && !emergency);
        self.menus
            .enable(RECENT_CLEAR, locked && !busy && !self.recent_paths.is_empty());
        self.menus.enable(LOCK, self.vault.is_some());
        for c in [
            self.tags,
            self.cf_list,
            self.cf_add,
            self.cf_edit,
            self.cf_remove,
            self.cf_protect,
            self.generate,
            self.form_eye,
            self.save,
            self.discard,
            self.new_entry,
            self.edit,
            self.new_group,
            self.group_more,
            self.find,
            self.groups,
            self.entries,
            self.details,
            self.sort,
            self.more,
        ]
        .into_iter()
        .chain(self.columns)
        {
            c.enable(!writing);
        }
        self.expires.enable(!writing && !self.expiry_blocked);
        for ((_, control), blocked) in self.fields.into_iter().zip(self.blocked) {
            control.enable(!writing && !blocked);
        }
        for c in [self.open, self.new_db, self.recover, self.back] {
            c.enable(!busy);
        }
        for c in [self.key, self.pass, self.eye, self.unlock, self.hw_check] {
            c.enable(!busy && self.path.is_some());
        }
        for c in [self.hw_keys, self.hw_slot, self.hw_refresh] {
            c.enable(!busy);
        }
        self.recent_clear.enable(!self.recent_paths.is_empty());
    }

    /// Without a database: what the app is, and the ways in.
    fn start_page(&self, w: i32, h: i32) -> Vec<Placed> {
        const WIDE: i32 = 440;
        let x = (w - WIDE) / 2;
        let head = 72 + 12 + 44 + 4 + 40 + 24 + 40;
        let foot = 24 + 32 + 16 + 36 + 8;
        // The recent databases take what is left: at most five, and none rather than half a one.
        let room = (h - 24 - head - foot - 24 - 28) / panes::RECENT;
        let lines = (self.recent_paths.len().min(5) as i32).min(room).max(0);
        let list = if lines > 0 {
            24 + 28 + lines * panes::RECENT
        } else {
            0
        };
        let mut y = ((h - head - list - foot) * 2 / 5).max(24);
        let mut p = vec![
            at(self.menu_button, w - SIGN - 12, 12, SIGN, SIGN),
            at(self.app, x + (WIDE - 72) / 2, y, 72, 72),
            at(self.brand, x, y + 84, WIDE, 44),
            at(self.tagline, x, y + 132, WIDE, 40),
        ];
        y += 72 + 12 + 44 + 4 + 40 + 24;
        let half = (WIDE - 12) / 2;
        p.extend([
            at(self.open, x, y, half, 40),
            at(self.new_db, x + half + 12, y, half, 40),
        ]);
        y += 40 + 24;
        if lines > 0 {
            p.extend([
                at(self.recent_label, x, y + 5, 200, 20),
                at(self.recent_clear, x + WIDE - 74, y, 82, 26),
                at(self.recent, x, y + 28, WIDE, lines * panes::RECENT),
            ]);
            y += 28 + lines * panes::RECENT + 24;
        }
        p.push(at(self.recover, x + (WIDE - 200) / 2, y, 200, 32));
        p.push(at(self.status, x, (y + 48).min(h - 40), WIDE, 36));
        p
    }

    /// A database chosen, and locked. Nothing moves when a message or a hardware key comes.
    fn unlock_page(&self, w: i32, h: i32) -> Vec<Placed> {
        const WIDE: i32 = 360;
        let x = (w - WIDE) / 2;
        let busy = self.pending.is_some() || self.writing.is_some();
        let hw_on = self.hw_check.checked();
        let hello = self.hello_offer && !hw_on;
        let tall = 56 + 12 + 30 + 20 + 20 + 20 + 40 + 12 + 40 + if hello { 48 } else { 0 } + 52 + 32 + 28;
        let mut y = ((h - tall - 72) / 2).max(if hello { 36 } else { 48 });
        let mut p = vec![
            at(self.menu_button, w - SIGN - 12, 12, SIGN, SIGN),
            at(self.app, x + (WIDE - 56) / 2, y, 56, 56),
            at(self.file, x, y + 68, WIDE, 30),
            at(self.folder, x, y + 98, WIDE, 20),
        ];
        y += 68 + 30 + 20 + 20;
        if self.emergency.is_some() {
            p.extend([
                at(self.export, x, y, WIDE, 40),
                at(self.status, x, y + 52, WIDE, 80),
            ]);
            return p;
        }
        if !busy {
            p.push(at(self.back, 12, 12, 172, SIGN));
        }
        p.extend([
            at(self.pass_label, x, y, WIDE, 20),
            field(self.pass, x, y + 20, WIDE, 40, 34),
            at(self.eye, x + WIDE - 36, y + 24, SIGN, SIGN),
        ]);
        y += 60 + 12;
        // Cancel stands where Unlock was, so that it is under the mouse and the eye.
        if self.pending.is_some() {
            p.push(at(self.cancel, x, y, WIDE, 40));
        } else {
            p.push(at(self.unlock, x, y, WIDE, 40));
        }
        y += 40;
        if hello {
            if !busy {
                p.push(at(self.hello, x, y + 8, WIDE, 40));
            }
            y += 48;
        }
        p.push(at(self.status, x, y + 8, WIDE, 36));
        y += 52;
        p.push(at(self.key, x - 7, y, WIDE + 14, 32));
        p.push(at(self.hw_check, x, y + 36, WIDE, 24));
        y += 64;
        if hw_on {
            p.extend([
                at(self.hw_keys, x, y, 190, 200),
                at(self.hw_slot, x + 198, y, 122, 200),
                at(self.hw_refresh, x + 328, y - 2, SIGN, SIGN),
                at(self.hw_note, x, y + 34, WIDE, 18),
            ]);
        } else if !busy {
            // What is seldom needed stands at the foot of the page.
            let recover = self.pending_copies.get() > 0;
            let y = h - 44;
            match (hello, recover) {
                (true, true) => p.extend([
                    at(self.hello_forget, w / 2 - 188, y, 180, SIGN),
                    at(self.recover, w / 2 + 8, y, 180, SIGN),
                ]),
                (true, false) => p.push(at(self.hello_forget, (w - 180) / 2, y, 180, SIGN)),
                (false, true) => p.push(at(self.recover, (w - 200) / 2, y, 200, SIGN)),
                (false, false) => {}
            }
        }
        p
    }

    fn browse_page(&self, w: i32, h: i32) -> Vec<Placed> {
        let side = (w * 22 / 100).clamp(188, 240);
        // The table takes the room of the list and part of that of the details, where there is
        // enough; else the entries stay a list.
        let wide_table = w - side - (w * 30 / 100).clamp(300, 420);
        let table = settings::current().table && wide_table >= listing::TABLE_MIN;
        let middle = if table {
            wide_table
        } else {
            (w * 33 / 100).clamp(252, 380)
        };
        self.table_mode(table);
        let b = side + middle;
        let foot = h - FOOT;
        self.panes.edges.set(Edges {
            bar: px(BAR),
            first: px(side),
            second: px(b),
            foot: px(foot),
        });
        let end = |n: i32| w - 12 - SIGN - n * (SIGN + 4);
        let find = (end(3) - 16 - side - 16).min(480);
        let mut p = vec![
            if self.recovering {
                at(self.export, 12, 12, side - 24, SIGN)
            } else {
                at(self.new_entry, 12, 12, side - 24, SIGN)
            },
            at(self.find_label, side + 24, 16, 20, 24),
            Placed(self.find, [side + 16, 12, find, SIGN], How::Search),
            at(self.undo, end(3), 12, SIGN, SIGN),
            at(self.redo, end(2), 12, SIGN, SIGN),
            at(self.lock, end(1), 12, SIGN, SIGN),
            at(self.menu_button, end(0), 12, SIGN, SIGN),
        ];
        let bottom = if self.recovering { foot } else { foot - 44 };
        p.push(at(self.groups, 0, BAR + 8, side, bottom - BAR - 8));
        if !self.recovering {
            p.extend([
                at(self.new_group, 8, foot - 38, side - 16 - SIGN - 4, SIGN),
                at(self.group_more, side - 8 - SIGN, foot - 38, SIGN, SIGN),
            ]);
        }
        p.extend([
            at(self.entry_label, side + 16, BAR + 10, middle - 16 - 100, 24),
            at(self.entry_count, b - 100, BAR + 10, 56, 24),
            at(self.sort, b - 8 - SIGN, BAR + 6, SIGN, SIGN),
        ]);
        let mut list_top = BAR + STRIP;
        if table {
            for (i, (x, wide)) in listing::columns(middle - 1 - 12).into_iter().enumerate() {
                // Over the words of the cells: the titles start after their tiles.
                let lead = if i == 0 { 32 } else { 4 };
                if let Some(column) = self.columns.get(i) {
                    p.push(at(*column, side + 7 + x + lead, list_top - 4, wide - lead, HEADS));
                }
            }
            list_top += HEADS;
        }
        p.push(at(self.entries, side + 1, list_top, middle - 1, foot - list_top));
        let wide = w - b;
        let top = match self.head.get() {
            Head::None => BAR,
            head => {
                let more = w - 12 - SIGN;
                let mut left = more;
                if !self.recovering {
                    p.push(at(self.more, more, BAR + 6, SIGN, SIGN));
                    if head == Head::Entry {
                        p.push(at(self.star, more - SIGN - 4, BAR + 6, SIGN, SIGN));
                        left = more - SIGN - 4 - 8 - 84;
                        p.push(at(self.edit, left, BAR + 6, 84, SIGN));
                    } else {
                        left = more - 8 - 108;
                        p.push(at(self.restore, left, BAR + 6, 108, SIGN));
                    }
                }
                p.extend([
                    at(self.group_path, b + 20, BAR + 10, left - b - 28, 24),
                    at(self.tile, b + 20, BAR + STRIP + 10, 52, 52),
                    at(self.detail_label, b + 86, BAR + STRIP + 6, wide - 86 - 16, 60),
                ]);
                BAR + STRIP + 76
            }
        };
        p.push(at(self.details, b + 1, top, wide - 1, foot - top));
        let waiting = self.writing.is_some() && self.key_in_use();
        p.push(at(
            self.status,
            16,
            foot + 1,
            w - 32 - if waiting { 168 } else { 0 },
            FOOT - 1,
        ));
        if waiting {
            p.push(at(self.hw_cancel, w - 164, foot + 3, 152, FOOT - 6));
        }
        p
    }

    /// Rows or a list, and which column the table is sorted by.
    fn table_mode(&self, table: bool) {
        let height = px(if table { panes::ROW } else { panes::ENTRY });
        let changed = self.panes.table.replace(table) != table;
        if changed || self.entries.message(LB_GETITEMHEIGHT, 0, 0) != height as isize {
            self.entries
                .message(LB_SETITEMHEIGHT, 0, height.min(255) as isize);
        }
        let settings = settings::current();
        for ((column, sort), name) in self.columns.into_iter().zip(Sort::ALL).zip(listing::COLUMNS) {
            let sorted = table && settings.sort == sort;
            // The date starts with the newest; the others with the first letter.
            let up = settings.sort_reversed == (sort == Sort::Changed);
            let text = match (sorted, up) {
                (false, _) => name.to_owned(),
                (true, true) => format!("{name}, sorted ascending"),
                (true, false) => format!("{name}, sorted descending"),
            };
            if column.input().as_deref() != Some(&text) {
                column.set(&text);
            }
            let arrow = match (sorted, up) {
                (false, _) => '\0',
                (true, true) => theme::UP,
                (true, false) => theme::DOWN,
            };
            theme::set_glyph(column.0, arrow, false);
        }
    }

    fn edit_page(&self, w: i32, h: i32) -> Vec<Placed> {
        let foot = h - FORM_FOOT;
        self.panes.edges.set(Edges {
            bar: px(BAR),
            first: 0,
            second: 0,
            foot: px(foot),
        });
        let wide = (w - 64).min(720);
        let x = (w - wide) / 2;
        const LABEL: i32 = 124;
        let (left, width) = (x + LABEL, wide - LABEL);
        let writing = self.writing.is_some();
        let mut p = vec![
            at(self.title, x, 10, wide - 60, 36),
            at(self.lock, w - 12 - SIGN, 12, SIGN, SIGN),
        ];
        let mut y = BAR + 16;
        // What is below the notes, from the foot upwards.
        let more = (h - 600).max(0);
        let fields = !self.custom.is_empty();
        let list = if fields { 58 + (more / 3).min(90) } else { 0 };
        let custom = foot - 12 - 32 - if fields { list + 6 } else { 0 };
        let tags = custom - 46;
        let row = 44;
        for i in FORM_ORDER {
            let Some((label, control)) = self.fields.get(i) else {
                continue;
            };
            p.push(at(*label, x, y + 8, LABEL - 12, 22));
            match i {
                3 => {
                    p.push(field(*control, left, y, width - 124, 36, 34));
                    p.push(at(self.form_eye, left + width - 124 - 34, y + 2, SIGN, SIGN));
                    p.push(at(self.generate, left + width - 112, y, 112, 36));
                    p.push(at(self.strength, left, y + 38, width - 124, 26));
                    y += row + 26;
                }
                4 => p.push(field(*control, left, y, width, (tags - 8 - y).clamp(48, 280), 0)),
                _ => {
                    p.push(field(*control, left, y, width, 36, 0));
                    y += row;
                }
            }
        }
        // The rest follows the notes when there is more room than they need.
        let up = (tags - 8 - y - 280).max(0);
        let (tags, custom) = (tags - up, custom - up);
        let half = width - 60 - 190 - 16;
        p.extend([
            at(self.tags_label, x, tags + 8, LABEL - 12, 22),
            field(self.tags, left, tags, half, 36, 0),
            at(self.expires_label, left + half + 16, tags + 8, 56, 22),
            at(self.expires, left + width - 190, tags + 2, 190, SIGN),
            at(self.cf_label, x, custom + 6, LABEL - 12, 22),
        ]);
        let mut buttons = custom;
        if fields {
            p.push(at(self.cf_list, left + 4, custom + 4, width - 8, list - 8));
            buttons += list + 4;
        }
        p.push(at(self.cf_add, left - 4, buttons, 82, 30));
        if fields {
            p.extend([
                at(self.cf_edit, left + 82, buttons, 66, 30),
                at(self.cf_remove, left + 152, buttons, 78, 30),
                at(self.cf_protect, left + 234, buttons, 120, 30),
            ]);
        }
        let end = x + wide;
        let mut room = wide;
        if writing {
            if self.key_in_use() {
                room -= 168;
                p.push(at(self.hw_cancel, end - 152, foot + 12, 152, 36));
            }
        } else {
            room -= 240;
            p.extend([
                at(self.discard, end - 224, foot + 12, 104, 36),
                at(self.save, end - 112, foot + 12, 112, 36),
            ]);
        }
        p.push(at(self.status, x, foot + 10, room, 40));
        p
    }
}

/// How a control fills its place.
#[derive(Clone, Copy, PartialEq, Eq)]
enum How {
    Plain,
    /// A text box in a frame, with this much room at the right for a button.
    Field(i32),
    /// As `Field`, with room for the magnifier at the left.
    Search,
}

struct Placed(Control, [i32; 4], How);

fn at(control: Control, x: i32, y: i32, w: i32, h: i32) -> Placed {
    Placed(control, [x, y, w, h], How::Plain)
}

fn field(control: Control, x: i32, y: i32, w: i32, h: i32, extra: i32) -> Placed {
    Placed(control, [x, y, w, h], How::Field(extra))
}
