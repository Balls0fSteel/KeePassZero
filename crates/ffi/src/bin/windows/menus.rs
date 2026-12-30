//! The menus of a window. There is no menu bar: the button at the top right (or F10, or Alt)
//! opens the main menu; entries, groups and the sort order have menus of their own, by a button
//! and by a right click. The items are drawn here, in the app's font and spacing; each keeps its
//! text for a screen reader and reads its own letter.
use super::*;
use crate::draw::{self, Buffer, fill, inset, rect, round};
use windows_sys::Win32::{
    Graphics::Dwm::DwmSetWindowAttribute,
    System::Threading::GetCurrentThreadId,
    UI::Controls::{MEASUREITEMSTRUCT, ODS_GRAYED, ODS_NOACCEL, ODS_SELECTED},
};

pub struct Menus {
    pub main: HMENU,
    pub entry: HMENU,
    /// For several chosen entries.
    pub many: HMENU,
    pub group: HMENU,
    pub sort: HMENU,
    /// What the items point at while their menu lives.
    items: RefCell<Vec<(HMENU, Box<Item>)>>,
}

/// How a screen reader finds the name of an item that the program draws (`MSAAMENUINFO`).
#[repr(C)]
struct Named {
    signature: u32,
    length: u32,
    name: *const u16,
}
const MSAA_MENU_SIG: u32 = 0xAA0D_F00D;

/// One item of a menu. `dwItemData` points at it; [`Named`] comes first.
#[repr(C)]
struct Item {
    named: Named,
    name: Vec<u16>,
    id: usize,
    /// The words, and after a tab the shortcut. Empty for a line between groups.
    text: String,
    /// The menu has ticks, so every item of it keeps room for one.
    ticks: bool,
}

impl Item {
    fn new(id: usize, text: &str, ticks: bool) -> Box<Self> {
        let name = wide(&text.replace('&', ""));
        let mut item = Box::new(Self {
            named: Named {
                signature: MSAA_MENU_SIG,
                length: name.len() as u32 - 1,
                name: std::ptr::null(),
            },
            name,
            id,
            text: text.to_owned(),
            ticks,
        });
        item.named.name = item.name.as_ptr();
        item
    }

    /// Insert the item with its look, data and text, in this state.
    fn put(&self, menu: HMENU, at: u32, state: u32) {
        let mut text = wide(&self.text);
        let line = self.text.is_empty();
        let info = MENUITEMINFOW {
            cbSize: size_of::<MENUITEMINFOW>() as u32,
            fMask: MIIM_FTYPE | MIIM_DATA | MIIM_STRING | MIIM_ID | MIIM_STATE,
            fType: MFT_OWNERDRAW | if line { MFT_SEPARATOR } else { 0 },
            fState: state & (MFS_GRAYED | MFS_CHECKED),
            wID: self.id as u32,
            dwItemData: std::ptr::from_ref(self) as usize,
            dwTypeData: text.as_mut_ptr(),
            ..Default::default()
        };
        // SAFETY: a menu of this thread; the text is copied, the data outlives the menu.
        unsafe { InsertMenuItemW(menu, at, 1, &info) };
    }

    /// Put `new` where this item is. Windows measures an item once: only one that is taken out
    /// and inserted again gets the size of its new text or scale.
    fn replace(&self, menu: HMENU, new: &Self) {
        // SAFETY: a query of a menu of this thread.
        let count = unsafe { GetMenuItemCount(menu) }.max(0) as u32;
        let place = (0..count).find_map(|at| {
            let (state, other) = item_at(menu, at)?;
            std::ptr::eq(other, self).then_some((at, state))
        });
        if let Some((at, state)) = place {
            // SAFETY: an item of a menu of this thread; it has no submenu.
            unsafe { RemoveMenu(menu, at, MF_BYPOSITION) };
            new.put(menu, at, state);
        }
    }
}

/// The letter that chooses an item: the one after `&`, in small letters.
fn mnemonic(text: &str) -> Option<char> {
    let mut chars = text.chars();
    while let Some(c) = chars.next() {
        if c == '&' {
            match chars.next() {
                Some('&') => {}
                next => return next.and_then(|c| c.to_lowercase().next()),
            }
        }
    }
    None
}

/// What a letter does in a menu where `matches` are the positions that have it and `lit` is the
/// highlighted one: choose the only one, or go round them.
fn choice(matches: &[usize], lit: Option<usize>) -> Option<(u32, usize)> {
    let first = *matches.first()?;
    if matches.len() == 1 {
        return Some((MNC_EXECUTE, first));
    }
    let next = matches
        .iter()
        .copied()
        .find(|at| lit.is_some_and(|lit| *at > lit));
    Some((MNC_SELECT, next.unwrap_or(first)))
}

/// The item of a position, its state and the data behind it.
fn item_at<'a>(menu: HMENU, at: u32) -> Option<(u32, &'a Item)> {
    let mut info = MENUITEMINFOW {
        cbSize: size_of::<MENUITEMINFOW>() as u32,
        fMask: MIIM_STATE | MIIM_DATA,
        ..Default::default()
    };
    // SAFETY: a query of a menu of this thread into a structure whose size is set.
    if unsafe { GetMenuItemInfoW(menu, at, 1, &mut info) } == 0 || info.dwItemData == 0 {
        return None;
    }
    // SAFETY: the data of our menus is an `Item` that lives as long as they do.
    Some((info.fState, unsafe { &*(info.dwItemData as *const Item) }))
}

/// `WM_MENUCHAR`: a letter typed while a menu of ours is open.
pub fn letter(menu: HMENU, typed: u16) -> LRESULT {
    let typed = char::from_u32(u32::from(typed)).and_then(|c| c.to_lowercase().next());
    let (mut matches, mut lit) = (Vec::new(), None);
    // SAFETY: a query of a menu of this thread.
    let count = unsafe { GetMenuItemCount(menu) }.max(0) as u32;
    for at in 0..count {
        let Some((state, item)) = item_at(menu, at) else {
            continue;
        };
        if state & MFS_HILITE != 0 {
            lit = Some(at as usize);
        }
        if state & MFS_GRAYED == 0 && typed.is_some() && mnemonic(&item.text) == typed {
            matches.push(at as usize);
        }
    }
    choice(&matches, lit).map_or(0, |(what, at)| (at as u32 | what << 16) as LRESULT)
}

/// The height of an item and of a line between groups, and the room at the sides.
const TALL: i32 = 32;
const LINE: i32 = 9;
const SIDE: i32 = 14;
const TICK: i32 = 34;
/// Between the words and the shortcut.
const APART: i32 = 36;

/// `WM_MEASUREITEM` for a menu.
///
/// # Safety
/// `item` is the one of that message, for a menu made here.
pub unsafe fn measure(item: &mut MEASUREITEMSTRUCT) {
    if item.itemData == 0 {
        return;
    }
    // SAFETY: per the contract above.
    let own = unsafe { &*(item.itemData as *const Item) };
    if own.text.is_empty() {
        item.itemWidth = 0;
        item.itemHeight = px(LINE) as u32;
        return;
    }
    let width = |text: &str| {
        let text: Vec<u16> = text.encode_utf16().collect();
        if text.is_empty() {
            0
        } else {
            draw::measure(&text, Face::Body, None, 0).cx
        }
    };
    let (words, keys) = own.text.split_once('\t').unwrap_or((&own.text, ""));
    let apart = if keys.is_empty() { 0 } else { px(APART) };
    let lead = if own.ticks { TICK } else { SIDE };
    let whole = px(lead + SIDE) + width(words) + apart + width(keys);
    // Windows adds the room of its own tick, in the scale of the session and not of the window.
    // SAFETY: a plain query.
    let added = unsafe { GetSystemMetricsForDpi(SM_CXMENUCHECK, GetDpiForSystem()) };
    item.itemWidth = (whole - added).max(px(120)) as u32;
    item.itemHeight = px(TALL) as u32;
}

/// The colour behind the items.
fn ground() -> u32 {
    let look = theme::look();
    match (look.contrast, look.dark) {
        (false, true) => look.card,
        _ => look.field,
    }
}

/// Give a window its corners and edge if it is an open menu.
unsafe extern "system" fn round_menu(window: HWND, _: LPARAM) -> i32 {
    let mut name = [0u16; 8];
    // SAFETY: queries into buffers whose length is given; attributes of four bytes; the brush
    // and the context are given back.
    unsafe {
        let n = GetClassNameW(window, name.as_mut_ptr(), name.len() as i32).max(0) as usize;
        if name.iter().take(n).copied().eq("#32768".encode_utf16()) {
            let (round, edge) = (2u32, draw::colorref(theme::look().field_line));
            DwmSetWindowAttribute(window, 33, (&raw const round).cast(), 4);
            DwmSetWindowAttribute(window, 34, (&raw const edge).cast(), 4);
            // Windows paints its own grey line round a menu with drawn items, in any mode.
            let mut whole = RECT::default();
            GetWindowRect(window, &mut whole);
            let whole = rect(0, 0, whole.right - whole.left, whole.bottom - whole.top);
            let dc = GetWindowDC(window);
            let brush = CreateSolidBrush(edge);
            FrameRect(dc, &whole, brush);
            DeleteObject(brush as HGDIOBJ);
            ReleaseDC(window, dc);
        }
    }
    1
}

/// `WM_DRAWITEM` for a menu.
///
/// # Safety
/// `item` is the one of that message, for a menu made here.
pub unsafe fn draw(item: &DRAWITEMSTRUCT) {
    if item.itemData == 0 {
        return;
    }
    // SAFETY: per the contract above.
    let own = unsafe { &*(item.itemData as *const Item) };
    let look = theme::look();
    // Round corners and a quiet edge for the menu's own window, as Windows 11 has them.
    if !look.contrast {
        // Windows can draw a menu through memory: the context then has no window to ask for.
        // SAFETY: lists the windows of this thread; attributes of four bytes on a menu of ours.
        unsafe {
            EnumThreadWindows(GetCurrentThreadId(), Some(round_menu), 0);
        }
    }
    let r = item.rcItem;
    let buffer = Buffer::new(item.hDC, &r);
    let dc = buffer.dc;
    fill(dc, &r, ground());
    if own.text.is_empty() {
        let thin = px(1).max(1);
        fill(
            dc,
            &rect(
                r.left + px(8),
                r.top + (r.bottom - r.top) / 2,
                r.right - r.left - px(16),
                thin,
            ),
            look.line,
        );
        return;
    }
    let off = item.itemState & ODS_GRAYED != 0;
    let lit = item.itemState & ODS_SELECTED != 0;
    let mut ink = if off { look.disabled } else { look.text };
    let mut soft = if off { look.disabled } else { look.quiet };
    if lit {
        let area = match (look.contrast, off) {
            (true, _) => look.chosen,
            // The keyboard goes over an item that is off too; it stays quiet.
            (false, _) if look.dark => look.button_hover,
            _ => look.hover,
        };
        round(dc, &inset(&r, px(4), px(1)), px(5), Some(area), None);
        if look.contrast {
            (ink, soft) = (look.on_chosen, look.on_chosen);
        }
    }
    // SAFETY: a query of the menu that came with the message.
    let state = unsafe { GetMenuState(item.hwndItem as HMENU, own.id as u32, MF_BYCOMMAND) };
    if state & MF_CHECKED != 0 {
        let at = rect(r.left + px(10), r.top, px(16), r.bottom - r.top);
        draw::icon(dc, theme::CHECK, &at, Face::SmallIcon, ink);
    }
    let (words, keys) = own.text.split_once('\t').unwrap_or((&own.text, ""));
    let lead = if own.ticks { TICK } else { SIDE };
    let at = rect(
        r.left + px(lead),
        r.top - px(1),
        r.right - r.left - px(lead + SIDE),
        r.bottom - r.top,
    );
    let prefix = if item.itemState & ODS_NOACCEL != 0 {
        DT_HIDEPREFIX
    } else {
        0
    };
    let words: Vec<u16> = words.encode_utf16().collect();
    let flags = DT_SINGLELINE | DT_VCENTER;
    draw::units(dc, &words, &at, Face::Body, ink, flags | prefix);
    let keys: Vec<u16> = keys.encode_utf16().collect();
    draw::units(dc, &keys, &at, Face::Body, soft, flags | DT_RIGHT | DT_NOPREFIX);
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

/// Run a menu that is not one of [`Menus`] (the one of the icon beside the clock) by the same
/// rule: a lock does not wait for it.
pub fn giving_way<R>(run: impl FnOnce() -> R) -> R {
    modal::touch();
    OPEN_NOW.set(true);
    let done = run();
    OPEN_NOW.set(false);
    modal::touch();
    done
}

impl Menus {
    pub fn new() -> Self {
        let mut all: Vec<(HMENU, Box<Item>)> = Vec::new();
        let mut build = |items: &[(usize, &str)]| {
            // SAFETY: a new menu of this thread.
            let menu = unsafe { CreatePopupMenu() };
            let ticks = items.iter().any(|(id, _)| *id == VIEW_TABLE);
            for (at, (id, text)) in items.iter().enumerate() {
                let item = Item::new(*id, text, ticks);
                item.put(menu, at as u32, 0);
                all.push((menu, item));
            }
            menu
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
            (READ_QR, "Read &QR code…"),
            (0, ""),
            (SETTINGS, "&Settings…\tCtrl+,"),
            (
                BROWSER,
                if edition::packaged() {
                    "&Browser integration…"
                } else {
                    "&Browser integration and passkeys…"
                },
            ),
            (RECENT_CLEAR, "&Clear recent list"),
        ];
        let updates = update::menu_text();
        if update::way() != update::Way::Store {
            main.push((UPDATE, &updates));
        }
        if edition::packaged() {
            main.push((STORE_GUIDE, "&About the Store version…"));
        }
        main.extend([(0, ""), (LOCK, "&Lock\tCtrl+L"), (CLOSE_WINDOW, "Close w&indow")]);
        let mut menus = Self {
            items: RefCell::default(),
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
                (CODE_SETUP, "One-&time code, passkey or QR image…"),
                (ADD_ATTACH, "&Add a file…"),
                (SAVE_ATTACH, "Save fi&le as…"),
                (REMOVE_ATTACH, "Remove fil&e…"),
                (0, ""),
                (DELETE_ENTRY, "&Delete\tDel"),
            ]),
            many: build(&[
                (MOVE_ENTRY, "&Move to…"),
                (ADD_TAG, "Add &tag…"),
                (REMOVE_TAG, "&Remove tag…"),
                (FAVORITE, "Add to &favorites"),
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
                (0, ""),
                (VIEW_LIST, "&List"),
                (VIEW_TABLE, "T&able"),
            ]),
        };
        menus.items = RefCell::new(all);
        menus
    }

    /// Measure the items again: the scale or the fonts changed.
    pub fn remeasure(&self) {
        for (menu, item) in self.items.borrow().iter() {
            item.replace(*menu, item);
        }
    }

    pub fn all(&self) -> [HMENU; 5] {
        [self.main, self.entry, self.many, self.group, self.sort]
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
        for (menu, item) in self.items.borrow_mut().iter_mut() {
            if item.id != id || item.text == text {
                continue;
            }
            // The old one stays until the menu points at the new one.
            let new = Item::new(id, text, item.ticks);
            item.replace(*menu, &new);
            *item = new;
        }
    }

    /// Open a menu with its corner at a place on the screen: the right one when `right`. The
    /// choice comes back as an ordinary command.
    pub fn open(&self, menu: HMENU, owner: HWND, at: POINT, right: bool) {
        modal::touch();
        OPEN_NOW.set(true);
        // SAFETY: a menu and a window of this thread. Its loop only queues actions; the brush
        // for the ground of the menu lives until it is closed.
        unsafe {
            let brush = CreateSolidBrush(draw::colorref(ground()));
            let info = MENUINFO {
                cbSize: size_of::<MENUINFO>() as u32,
                fMask: MIM_BACKGROUND,
                hbrBack: brush,
                ..Default::default()
            };
            SetMenuInfo(menu, &info);
            TrackPopupMenuEx(
                menu,
                TPM_RIGHTBUTTON | if right { TPM_RIGHTALIGN } else { TPM_LEFTALIGN },
                at.x,
                at.y,
                owner,
                std::ptr::null(),
            );
            DeleteObject(brush as HGDIOBJ);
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_letter_chooses_its_item_or_goes_round_the_ones_that_have_it() {
        assert_eq!(mnemonic("Copy user&name\tCtrl+B"), Some('n'));
        assert_eq!(mnemonic("&Delete"), Some('d'));
        assert_eq!(mnemonic("Fish && chips &x"), Some('x'));
        assert_eq!(mnemonic("Plain"), None);
        assert_eq!(choice(&[], None), None);
        assert_eq!(choice(&[3], Some(3)), Some((MNC_EXECUTE, 3)));
        assert_eq!(choice(&[1, 5], None), Some((MNC_SELECT, 1)));
        assert_eq!(choice(&[1, 5], Some(1)), Some((MNC_SELECT, 5)));
        assert_eq!(choice(&[1, 5], Some(5)), Some((MNC_SELECT, 1)));
    }

    /// The items are drawn here, and still have their words for Windows and a screen reader.
    #[test]
    fn native_drawn_items_keep_their_words() {
        let menus = Menus::new();
        let text = |id: usize| {
            let mut text = [0u16; 64];
            // SAFETY: a query of this menu; the buffer has the length passed.
            let n = unsafe { GetMenuStringW(menus.entry, id as u32, text.as_mut_ptr(), 64, MF_BYCOMMAND) };
            String::from_utf16_lossy(text.get(..n as usize).unwrap_or(&[]))
        };
        assert_eq!(text(PASSWORD), "Copy &password\tCtrl+C");
        menus.name(SHOW, "&Hide password");
        assert_eq!(text(SHOW), "&Hide password");
        menus.enable(SHOW, false);
        menus.name(SHOW, "&Show password");
        // SAFETY: as above.
        let state = unsafe { GetMenuState(menus.entry, SHOW as u32, MF_BYCOMMAND) };
        assert!(state & MF_GRAYED != 0, "a new name keeps the state");
        let place = |id: usize| {
            // SAFETY: queries of this menu.
            unsafe {
                (0..GetMenuItemCount(menus.sort)).position(|at| GetMenuItemID(menus.sort, at) == id as u32)
            }
        };
        let before = place(VIEW_LIST);
        menus.check(VIEW_LIST, true);
        menus.remeasure();
        assert!(before.is_some() && place(VIEW_LIST) == before);
        // SAFETY: as above.
        let state = unsafe { GetMenuState(menus.sort, VIEW_LIST as u32, MF_BYCOMMAND) };
        assert!(state & MF_CHECKED != 0, "a new size keeps the state");
        assert!(letter(menus.group, u16::from(b'R')) != 0);
        assert_eq!(letter(menus.group, u16::from(b'q')), 0);
    }
}
