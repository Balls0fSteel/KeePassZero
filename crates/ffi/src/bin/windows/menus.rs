//! The menus of a window. There is no menu bar: the button at the top right (or F10, or Alt)
//! opens the main menu; entries, groups and the sort order have menus of their own, by a button
//! and by a right click.
use super::*;

pub struct Menus {
    pub main: HMENU,
    pub entry: HMENU,
    pub group: HMENU,
    pub sort: HMENU,
}

thread_local! {
    /// A menu is open: its own message loop runs, and the actions of the windows wait.
    static OPEN_NOW: Cell<bool> = const { Cell::new(false) };
}

/// A lock is waiting behind an open menu: close it. Called on the timer of a window.
pub fn give_way() {
    if OPEN_NOW.get() && modal::must_close() {
        modal::request_lock();
        // SAFETY: ends the menu of this thread.
        unsafe { EndMenu() };
    }
}

impl Menus {
    pub fn new() -> Self {
        let build = |items: &[(usize, &str)]| {
            // SAFETY: a new menu of this thread; the texts are copied.
            unsafe {
                let menu = CreatePopupMenu();
                for (id, text) in items {
                    let kind = if *id == 0 { MF_SEPARATOR } else { MF_STRING };
                    AppendMenuW(menu, kind, *id, wide(text).as_ptr());
                }
                menu
            }
        };
        let mut main = vec![
            (OPEN, "&Open database…\tCtrl+O"),
            (NEW_DB, "&New database…\tCtrl+Shift+D"),
            (NEW_WINDOW, "New &window\tCtrl+Shift+N"),
            (0, ""),
            (UNDO, "&Undo\tCtrl+Z"),
            (REDO, "&Redo\tCtrl+Y"),
            (0, ""),
            (DATABASE, "Master key and &database settings…"),
            (MERGE, "&Merge a copy…"),
            (IMPORT, "I&mport…"),
            (EXPORT_CSV, "&Export as CSV…"),
            (0, ""),
            (HEALTH, "Password &health…"),
            (GENERATOR, "Password &generator…\tCtrl+G"),
            (0, ""),
            (SETTINGS, "&Settings…\tCtrl+,"),
            (BROWSER, "&Browser integration…"),
            (RECENT_CLEAR, "&Clear recent list"),
        ];
        if edition::packaged() {
            main.push((STORE_GUIDE, "&About the Store version…"));
        }
        main.extend([(0, ""), (LOCK, "&Lock\tCtrl+L"), (CLOSE_WINDOW, "Close w&indow")]);
        Self {
            main: build(&main),
            entry: build(&[
                (USER, "Copy user&name\tCtrl+B"),
                (PASSWORD, "Copy &password\tCtrl+C"),
                (CODE, "Copy one-time &code\tCtrl+T"),
                (COPY_SITE, "Copy &website\tCtrl+U"),
                (COPY_VALUE, "Copy the chosen &value\tEnter"),
                (SHOW, "&Show password\tCtrl+Shift+R"),
                (OPEN_SITE, "&Open website\tCtrl+Shift+U"),
                (0, ""),
                (EDIT, "&Edit…\tCtrl+E"),
                (FAVORITE, "Add to &favorites"),
                (DUPLICATE, "D&uplicate"),
                (MOVE_ENTRY, "&Move to…"),
                (HISTORY, "Earlier ve&rsions…"),
                (0, ""),
                (CODE_SETUP, "One-&time code and passkey…"),
                (ADD_ATTACH, "&Add a file…"),
                (SAVE_ATTACH, "Save fi&le as…"),
                (REMOVE_ATTACH, "Remove fil&e…"),
                (0, ""),
                (DELETE_ENTRY, "&Delete\tDel"),
            ]),
            group: build(&[
                (NEW_GROUP, "&New group…"),
                (RENAME_GROUP, "&Rename…\tF2"),
                (DELETE_GROUP, "&Delete\tDel"),
            ]),
            sort: build(&[
                (SORT, "Sort by &title"),
                (SORT + 1, "Sort by &username"),
                (SORT + 2, "Sort by &website"),
                (SORT_LAST, "Sort by last &change"),
                (0, ""),
                (SORT_REVERSED, "&Reverse order"),
            ]),
        }
    }

    pub fn all(&self) -> [HMENU; 4] {
        [self.main, self.entry, self.group, self.sort]
    }

    /// Whether the command can be chosen, in every menu that has it.
    pub fn enable(&self, id: usize, on: bool) {
        for menu in self.all() {
            // SAFETY: menus of this window; one without the command is left as it is.
            unsafe { EnableMenuItem(menu, id as u32, if on { MF_ENABLED } else { MF_GRAYED }) };
        }
    }

    pub fn check(&self, id: usize, on: bool) {
        for menu in self.all() {
            // SAFETY: as above.
            unsafe { CheckMenuItem(menu, id as u32, if on { MF_CHECKED } else { MF_UNCHECKED }) };
        }
    }

    /// Another text for a command. It keeps its state.
    pub fn name(&self, id: usize, text: &str) {
        let mut text = wide(text);
        let info = MENUITEMINFOW {
            cbSize: size_of::<MENUITEMINFOW>() as u32,
            fMask: MIIM_STRING,
            dwTypeData: text.as_mut_ptr(),
            ..Default::default()
        };
        for menu in self.all() {
            // SAFETY: as above; the text is copied.
            unsafe { SetMenuItemInfoW(menu, id as u32, 0, &info) };
        }
    }

    /// Open a menu with its corner at a place on the screen: the right one when `right`. The
    /// choice comes back as an ordinary command.
    pub fn open(&self, menu: HMENU, owner: HWND, at: POINT, right: bool) {
        modal::touch();
        OPEN_NOW.set(true);
        // SAFETY: a menu and a window of this thread. Its loop only queues actions.
        unsafe {
            TrackPopupMenuEx(
                menu,
                TPM_RIGHTBUTTON | if right { TPM_RIGHTALIGN } else { TPM_LEFTALIGN },
                at.x,
                at.y,
                owner,
                std::ptr::null(),
            );
        }
        OPEN_NOW.set(false);
        modal::touch();
    }
}

impl Drop for Menus {
    fn drop(&mut self) {
        for menu in self.all() {
            // SAFETY: made in `new`, and no part of another menu or window.
            unsafe { DestroyMenu(menu) };
        }
    }
}
