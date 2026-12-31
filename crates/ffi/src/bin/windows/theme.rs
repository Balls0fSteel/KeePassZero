//! The look of the app: colours for light, dark and high contrast, fonts and sizes, and how
//! Windows' own controls are drawn in it. The controls stay what they are (a button is a button
//! for the keyboard, a screen reader and a test); only their picture is ours. `dress` gives the
//! look to a dialog, which then keeps it by itself. Nothing here knows about databases.
use super::control::wide;
use super::draw::{self, Buffer, fill, inset, rect, round};
use std::{
    cell::{Cell, RefCell},
    ptr::{null, null_mut},
};
use windows_sys::Win32::{
    Foundation::*,
    Graphics::{Dwm::DwmSetWindowAttribute, Gdi::*},
    System::{
        LibraryLoader::{GetProcAddress, LOAD_LIBRARY_SEARCH_SYSTEM32, LoadLibraryExW},
        Registry::{HKEY_CURRENT_USER, HKEY_LOCAL_MACHINE, RRF_RT_DWORD, RRF_RT_REG_SZ, RegGetValueW},
    },
    UI::{
        Accessibility::{HCF_HIGHCONTRASTON, HIGHCONTRASTW},
        Controls::*,
        HiDpi::{GetDpiForSystem, GetDpiForWindow},
        Input::KeyboardAndMouse::*,
        Shell::{DefSubclassProc, RemoveWindowSubclass, SetWindowSubclass},
        WindowsAndMessaging::*,
    },
};
use windows_sys::core::{PCSTR, w};

// Signs of "Segoe Fluent Icons" that "Segoe MDL2 Assets" (Windows 10) has at the same place.
pub const KEY: char = '\u{E8D7}';
pub const ADD: char = '\u{E710}';
pub const BACK: char = '\u{E72B}';
pub const CHECK: char = '\u{E73E}';
pub const CLOCK: char = '\u{E823}';
pub const DOWN: char = '\u{E70D}';
pub const CODE: char = '\u{E916}';
pub const COPY: char = '\u{E8C8}';
pub const DELETE: char = '\u{E74D}';
pub const EDIT: char = '\u{E70F}';
pub const EYE: char = '\u{E7B3}';
/// Drawn from [`EYE`] (see `draw::icon`).
pub const EYE_OFF: char = '\u{ED1A}';
/// The arrow of an open group.
pub const FOLD: char = '\u{E70D}';
/// The arrow of a closed group.
pub const UNFOLD: char = '\u{E76C}';
pub const FOLDER: char = '\u{E8B7}';
pub const HISTORY: char = '\u{E81C}';
pub const LIBRARY: char = '\u{E8F1}';
pub const LOCK: char = '\u{E72E}';
pub const MORE: char = '\u{E712}';
pub const OPEN: char = '\u{E8A7}';
pub const PASSKEY: char = '\u{E928}';
pub const REDO: char = '\u{E7A6}';
pub const REFRESH: char = '\u{E72C}';
pub const SAVE: char = '\u{E896}';
pub const SEARCH: char = '\u{E721}';
pub const SORT: char = '\u{E8CB}';
pub const STAR: char = '\u{E734}';
pub const STAR_FULL: char = '\u{E735}';
pub const TAG: char = '\u{E8EC}';
pub const UNDO: char = '\u{E7A7}';
pub const UP: char = '\u{E70E}';
pub const WARNING: char = '\u{E7BA}';
/// The same as the text of a label.
pub const WARNING_TEXT: &str = "\u{E7BA}";

/// The colours of one mode, as `0xRRGGBB`.
#[derive(Clone, Copy, PartialEq, Eq)]
pub struct Look {
    pub dark: bool,
    /// The user chose a contrast theme: every colour is one of the system's.
    pub contrast: bool,
    /// Behind the bars, the list on the left and the pages without a database.
    pub chrome: u32,
    /// Behind the entries, the details and dialogs.
    pub content: u32,
    pub text: u32,
    pub quiet: u32,
    pub disabled: u32,
    pub line: u32,
    pub field: u32,
    pub field_line: u32,
    pub accent: u32,
    pub accent_hover: u32,
    pub on_accent: u32,
    /// A chosen line, and the text on it.
    pub chosen: u32,
    pub on_chosen: u32,
    /// A chosen line in a list that does not have the keyboard.
    pub chosen_idle: u32,
    /// The ground of a card in the details.
    pub card: u32,
    /// Digits and symbols of a shown password; letters are in the text colour.
    pub digit: u32,
    pub symbol: u32,
    pub hover: u32,
    pub button: u32,
    pub button_hover: u32,
    pub button_down: u32,
    pub danger: u32,
    pub good: u32,
    pub fair: u32,
}

const LIGHT: Look = Look {
    dark: false,
    contrast: false,
    chrome: 0xF3F6F6,
    content: 0xFFFFFF,
    text: 0x1A2021,
    quiet: 0x5A6567,
    disabled: 0x9AA3A5,
    line: 0xE1E7E7,
    field: 0xFFFFFF,
    field_line: 0xC3CCCD,
    accent: 0x056673,
    accent_hover: 0x0A7684,
    on_accent: 0xFFFFFF,
    chosen: 0xD8ECEE,
    on_chosen: 0x10292C,
    chosen_idle: 0xE3ECED,
    card: 0xF4F7F7,
    digit: 0x0B5CAD,
    symbol: 0xA3420B,
    hover: 0xEDF2F2,
    button: 0xFFFFFF,
    button_hover: 0xF4F8F8,
    button_down: 0xE6ECEC,
    danger: 0xB3261E,
    good: 0x1B7F4B,
    fair: 0xA66300,
};

const DARK: Look = Look {
    dark: true,
    contrast: false,
    chrome: 0x1B1F20,
    content: 0x232829,
    text: 0xF0F3F3,
    quiet: 0xA6B0B2,
    disabled: 0x6C7678,
    line: 0x343B3C,
    field: 0x1A1E1F,
    field_line: 0x4C5658,
    accent: 0x5CD6C8,
    accent_hover: 0x79E0D4,
    on_accent: 0x05302C,
    chosen: 0x1F4649,
    on_chosen: 0xF0F3F3,
    chosen_idle: 0x2E3A3B,
    card: 0x2B3031,
    digit: 0x8CC8FF,
    symbol: 0xFFB783,
    hover: 0x2D3334,
    button: 0x2E3536,
    button_hover: 0x374041,
    button_down: 0x282E2F,
    danger: 0xFF8F85,
    good: 0x6FD69C,
    fair: 0xF0B65A,
};

fn system_look() -> Look {
    let of = |index| {
        // SAFETY: a plain query.
        let c = unsafe { GetSysColor(index) };
        draw::colorref(c)
    };
    let (window, text) = (of(COLOR_WINDOW), of(COLOR_WINDOWTEXT));
    let (chosen, on_chosen) = (of(COLOR_HIGHLIGHT), of(COLOR_HIGHLIGHTTEXT));
    let bright = |c: u32| (c >> 16 & 0xFF) + (c >> 8 & 0xFF) + (c & 0xFF);
    Look {
        dark: bright(window) < bright(text),
        contrast: true,
        chrome: window,
        content: window,
        text,
        quiet: text,
        disabled: of(COLOR_GRAYTEXT),
        line: text,
        field: window,
        field_line: text,
        accent: chosen,
        accent_hover: chosen,
        on_accent: on_chosen,
        chosen,
        on_chosen,
        chosen_idle: chosen,
        card: window,
        digit: text,
        symbol: text,
        hover: window,
        button: of(COLOR_BTNFACE),
        button_hover: of(COLOR_BTNFACE),
        button_down: of(COLOR_BTNFACE),
        danger: text,
        good: text,
        fair: text,
    }
}

fn number(root: isize, key: windows_sys::core::PCWSTR, name: windows_sys::core::PCWSTR) -> Option<u32> {
    let (mut value, mut size) = (0u32, 4u32);
    // SAFETY: a read of one number into a buffer of its size.
    let ok = unsafe {
        RegGetValueW(
            root as _,
            key,
            name,
            RRF_RT_DWORD,
            null_mut(),
            (&raw mut value).cast(),
            &mut size,
        )
    };
    (ok == 0).then_some(value)
}

fn current() -> Look {
    let mut contrast = HIGHCONTRASTW {
        cbSize: size_of::<HIGHCONTRASTW>() as u32,
        ..Default::default()
    };
    // SAFETY: fills a structure whose size is set.
    let asked = unsafe {
        SystemParametersInfoW(
            SPI_GETHIGHCONTRAST,
            contrast.cbSize,
            (&raw mut contrast).cast(),
            0,
        )
    };
    if asked != 0 && contrast.dwFlags & HCF_HIGHCONTRASTON != 0 {
        return system_look();
    }
    let light = number(
        HKEY_CURRENT_USER as isize,
        w!("Software\\Microsoft\\Windows\\CurrentVersion\\Themes\\Personalize"),
        w!("AppsUseLightTheme"),
    );
    if light == Some(0) { DARK } else { LIGHT }
}

thread_local! {
    static LOOK: Cell<Option<Look>> = const { Cell::new(None) };
    static FONTS: RefCell<Vec<(Face, i32, isize)>> = const { RefCell::new(Vec::new()) };
    /// The dots per inch of the window that is being worked on; 0 before any.
    static SCALE: Cell<i32> = const { Cell::new(0) };
}

pub fn look() -> Look {
    LOOK.get().unwrap_or_else(|| {
        let now = current();
        LOOK.set(Some(now));
        app_mode(now.dark);
        now
    })
}

/// Dark on this thread, whatever Windows says.
#[cfg(test)]
pub fn pretend_dark() {
    LOOK.set(Some(DARK));
}

/// Read the mode of Windows again.
pub fn reload() {
    let now = current();
    if LOOK.replace(Some(now)) != Some(now) {
        app_mode(now.dark);
    }
}

/// Another number of dots per inch that a debug build can be told, to see a larger scale.
fn told_dpi() -> Option<i32> {
    #[cfg(any(test, debug_assertions))]
    if let Some(dpi) = std::env::var("KPZ_TEST_DPI")
        .ok()
        .and_then(|v| v.parse().ok())
        .filter(|v| (96..=384).contains(v))
    {
        return Some(dpi);
    }
    None
}

/// Dots per inch of the window that is being worked on. Each display has its own.
pub fn dpi() -> i32 {
    if let Some(dpi) = told_dpi() {
        return dpi;
    }
    match SCALE.get() {
        // SAFETY: a plain query.
        0 => unsafe { GetDpiForSystem() as i32 },
        dpi => dpi,
    }
}

/// Puts back the scale that was in use before [`scoped`].
pub struct Scope(i32);
impl Drop for Scope {
    fn drop(&mut self) {
        SCALE.set(self.0);
    }
}

/// The window property that keeps the scale Windows announced for a window.
const DPI_PROP: windows_sys::core::PCWSTR = w!("VaultBadgerDpi");

/// Windows moved `window` to a display with this scale.
pub fn set_window_dpi(window: HWND, dpi: i32) {
    // SAFETY: a number kept as a property of our window; removed by `forget_window`.
    unsafe { SetPropW(window, DPI_PROP, dpi.max(96) as usize as HANDLE) };
}

pub fn forget_window(window: HWND) {
    // SAFETY: as above.
    unsafe { RemovePropW(window, DPI_PROP) };
}

/// Work in the scale of the display `window` is on, until the result is dropped. A window of
/// another display can be drawn in the middle of work on this one.
#[must_use]
pub fn scoped(window: HWND) -> Scope {
    let before = SCALE.get();
    // SAFETY: plain queries; 0 for no window, which keeps the scale in use.
    let dpi = unsafe {
        let root = GetAncestor(window, GA_ROOT);
        match GetPropW(root, DPI_PROP) as usize {
            0 => GetDpiForWindow(window) as i32,
            told => told as i32,
        }
    };
    if dpi > 0 {
        SCALE.set(dpi);
    }
    Scope(before)
}

/// The same for what follows on this thread, when there is nothing to go back to.
pub fn use_scale(dpi: i32) {
    SCALE.set(dpi);
}

/// A size in 96ths of an inch, in pixels.
pub fn px(v: i32) -> i32 {
    v * dpi() / 96
}

/// The fonts, by use.
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Face {
    Body,
    Strong,
    Small,
    SmallStrong,
    /// The title of an entry, a page or a form.
    Title,
    /// The name of the app on the first page.
    Display,
    /// A shown password: letters that look alike elsewhere differ here.
    Mono,
    /// As `Mono`, for a new password on its own.
    MonoLarge,
    Digits,
    Icon,
    SmallIcon,
    LargeIcon,
    /// A sign or a letter of this height in pixels.
    Sign(i32),
    Letter(i32),
}

/// Whether Windows has this font.
fn installed(name: &str) -> bool {
    let mut wanted = LOGFONTW {
        lfCharSet: DEFAULT_CHARSET,
        ..Default::default()
    };
    for (slot, unit) in wanted.lfFaceName.iter_mut().zip(name.encode_utf16().take(31)) {
        *slot = unit;
    }
    unsafe extern "system" fn found(_: *const LOGFONTW, _: *const TEXTMETRICW, _: u32, out: LPARAM) -> i32 {
        // SAFETY: the flag of the caller, live during the call.
        unsafe { *(out as *mut bool) = true };
        0
    }
    let mut any = false;
    // SAFETY: a context of the screen, given back at once.
    unsafe {
        let dc = GetDC(null_mut());
        EnumFontFamiliesExW(dc, &wanted, Some(found), (&raw mut any) as LPARAM, 0);
        ReleaseDC(null_mut(), dc);
    }
    any
}

/// The first of these fonts that Windows has, else the last one.
fn first_of(names: &[&'static str]) -> &'static str {
    names
        .iter()
        .find(|n| installed(n))
        .or(names.last())
        .copied()
        .unwrap_or("Segoe UI")
}

pub fn font(face: Face) -> HFONT {
    let at = dpi();
    if let Some(font) = FONTS.with_borrow(|f| {
        f.iter()
            .find(|(of, scale, _)| *of == face && *scale == at)
            .map(|(.., font)| *font)
    }) {
        return font as HFONT;
    }
    const TEXT: [&str; 2] = ["Segoe UI Variable Text", "Segoe UI"];
    const LARGE: [&str; 2] = ["Segoe UI Variable Display", "Segoe UI"];
    const SIGNS: [&str; 2] = ["Segoe Fluent Icons", "Segoe MDL2 Assets"];
    let (names, height, weight): (&[&'static str], i32, u32) = match face {
        Face::Body => (&TEXT, px(14), FW_NORMAL),
        Face::Strong => (&TEXT, px(14), FW_SEMIBOLD),
        Face::Small => (&["Segoe UI Variable Small", "Segoe UI"], px(12), FW_NORMAL),
        Face::SmallStrong => (&["Segoe UI Variable Small", "Segoe UI"], px(12), FW_SEMIBOLD),
        Face::Title => (&LARGE, px(20), FW_SEMIBOLD),
        Face::Display => (&LARGE, px(30), FW_SEMIBOLD),
        Face::Mono => (&["Cascadia Mono", "Consolas"], px(14), FW_NORMAL),
        Face::MonoLarge => (&["Cascadia Mono", "Consolas"], px(18), FW_NORMAL),
        Face::Digits => (&LARGE, px(24), FW_SEMIBOLD),
        Face::Icon => (&SIGNS, px(16), FW_NORMAL),
        Face::SmallIcon => (&SIGNS, px(12), FW_NORMAL),
        Face::LargeIcon => (&SIGNS, px(40), FW_NORMAL),
        Face::Sign(height) => (&SIGNS, height, FW_NORMAL),
        Face::Letter(height) => (&LARGE, height, FW_SEMIBOLD),
    };
    let name = wide(first_of(names));
    // SAFETY: the name ends in a NUL. Each font is made once per thread and scale and kept: controls and
    // dialogs of the thread use it to the end.
    let font = unsafe {
        CreateFontW(
            -height,
            0,
            0,
            0,
            weight as i32,
            0,
            0,
            0,
            u32::from(DEFAULT_CHARSET),
            0,
            0,
            u32::from(CLEARTYPE_QUALITY),
            0,
            name.as_ptr(),
        )
    };
    FONTS.with_borrow_mut(|f| f.push((face, at, font as isize)));
    font
}

/// Give every control of `parent` the same font again, made for the scale now in use. Controls
/// with a font that is not ours keep it.
pub fn refont(parent: HWND) {
    for child in children(parent) {
        // SAFETY: a plain query of a control of this thread.
        let now = unsafe { SendMessageW(child, WM_GETFONT, 0, 0) };
        let face = FONTS.with_borrow(|f| f.iter().find(|(.., font)| *font == now).map(|(face, ..)| *face));
        if let Some(face) = face {
            // SAFETY: the font lives as long as the thread.
            unsafe { SendMessageW(child, WM_SETFONT, font(face) as usize, 1) };
        }
    }
}

/// The font of a dialog template: its name and its size in points.
pub fn dialog_font() -> (&'static str, u16) {
    // Windows scales the template for the display; only a scale of our own has to be added.
    // SAFETY: a plain query.
    let system = unsafe { GetDpiForSystem() as i32 };
    let own = told_dpi().map_or(10, |dpi| 10 * dpi / system.max(1));
    (first_of(&["Segoe UI Variable Text", "Segoe UI"]), own as u16)
}

/// The height of a line of text in `face`.
pub fn line_height(face: Face) -> i32 {
    draw::measure(&[0x58], face, None, DT_NOPREFIX).cy
}

// ------------------------------------------------------------------ dark parts of Windows itself

/// The build of Windows.
fn build() -> u32 {
    let mut text = [0u16; 16];
    let mut size = size_of_val(&text) as u32;
    // SAFETY: a read of one text into a buffer whose size is passed.
    unsafe {
        RegGetValueW(
            HKEY_LOCAL_MACHINE,
            w!("SOFTWARE\\Microsoft\\Windows NT\\CurrentVersion"),
            w!("CurrentBuildNumber"),
            RRF_RT_REG_SZ,
            null_mut(),
            text.as_mut_ptr().cast(),
            &mut size,
        )
    };
    let end = text.iter().position(|c| *c == 0).unwrap_or(0);
    String::from_utf16_lossy(text.get(..end).unwrap_or(&[]))
        .parse()
        .unwrap_or(0)
}

/// Let menus and scroll bars follow the mode. Windows has no named function for it: the numbers
/// are the ones Explorer uses, the same since version 1903; older versions keep light menus.
fn app_mode(dark: bool) {
    if build() < 18362 {
        return;
    }
    type SetMode = unsafe extern "system" fn(i32) -> i32;
    type Flush = unsafe extern "system" fn();
    // SAFETY: a library of the system; the signatures are those of the two functions.
    unsafe {
        let library = LoadLibraryExW(w!("uxtheme.dll"), null_mut(), LOAD_LIBRARY_SEARCH_SYSTEM32);
        if library.is_null() {
            return;
        }
        let set = GetProcAddress(library, 135 as PCSTR);
        let flush = GetProcAddress(library, 136 as PCSTR);
        if let (Some(set), Some(flush)) = (set, flush) {
            // 2 is "always dark", 3 "always light".
            std::mem::transmute::<unsafe extern "system" fn() -> isize, SetMode>(set)(if dark {
                2
            } else {
                3
            });
            std::mem::transmute::<unsafe extern "system" fn() -> isize, Flush>(flush)();
        }
    }
}

/// The title bar in the colour of the window.
pub fn dress_frame(window: HWND, surface: u32) {
    let look = look();
    let dark = i32::from(look.dark && !look.contrast);
    // The default colour, or ours; Windows 10 does not know the second attribute and says so.
    let caption = if look.contrast {
        0xFFFF_FFFF
    } else {
        draw::colorref(surface)
    };
    // SAFETY: attributes of four bytes on a window of this thread.
    unsafe {
        if DwmSetWindowAttribute(window, 20, (&raw const dark).cast(), 4) < 0 {
            // The number of the same attribute before Windows 10 2004.
            DwmSetWindowAttribute(window, 19, (&raw const dark).cast(), 4);
            // It draws the title bar again only when the window seems to change its state.
            let active = GetActiveWindow() == window;
            for state in [!active, active] {
                DefWindowProcW(window, WM_NCACTIVATE, usize::from(state), 0);
            }
        }
        DwmSetWindowAttribute(window, 35, (&raw const caption).cast(), 4);
    }
}

fn class_of(window: HWND) -> String {
    let mut class = [0u16; 32];
    // SAFETY: a query with the size of the buffer.
    let n = unsafe { GetClassNameW(window, class.as_mut_ptr(), class.len() as i32) };
    String::from_utf16_lossy(class.get(..n.max(0) as usize).unwrap_or(&[]))
}

fn is(window: HWND, class: &str) -> bool {
    class_of(window).eq_ignore_ascii_case(class)
}

fn style_of(window: HWND) -> u32 {
    // SAFETY: a plain query.
    unsafe { GetWindowLongPtrW(window, GWL_STYLE) as u32 }
}

fn data(window: HWND) -> usize {
    // SAFETY: a plain query; the classes dressed here leave this number to the program.
    unsafe { GetWindowLongPtrW(window, GWLP_USERDATA) as usize }
}

fn set_data(window: HWND, value: usize) {
    // SAFETY: as above.
    unsafe { SetWindowLongPtrW(window, GWLP_USERDATA, value as isize) };
}

/// Choose the scroll bars and arrows of one control for the mode.
pub fn dress_control(window: HWND) {
    let look = look();
    let dark = look.dark && !look.contrast;
    let class = class_of(window).to_ascii_lowercase();
    // SAFETY: names of themes for a control of this thread, and its own list.
    unsafe {
        let theme = |w: HWND, name| {
            SetWindowTheme(w, if dark { name } else { null() }, null());
        };
        match class.as_str() {
            "combobox" => {
                // The closed list as high as the other controls.
                SendMessageW(window, CB_SETITEMHEIGHT, usize::MAX, px(26) as isize);
                theme(window, w!("DarkMode_CFD"));
                let mut info = COMBOBOXINFO {
                    cbSize: size_of::<COMBOBOXINFO>() as u32,
                    ..Default::default()
                };
                if GetComboBoxInfo(window, &mut info) != 0 {
                    theme(info.hwndList, w!("DarkMode_Explorer"));
                }
            }
            // The scroll bar of a dialog higher than the screen.
            "listbox" | "edit" | "#32770" => theme(window, w!("DarkMode_Explorer")),
            "syslistview32" => {
                SetWindowTheme(
                    window,
                    if dark {
                        w!("DarkMode_Explorer")
                    } else {
                        w!("Explorer")
                    },
                    null(),
                );
                let set = |msg, color| SendMessageW(window, msg, 0, draw::colorref(color) as isize);
                set(LVM_SETBKCOLOR, look.field);
                set(LVM_SETTEXTBKCOLOR, look.field);
                set(LVM_SETTEXTCOLOR, look.text);
                let header = SendMessageW(window, LVM_GETHEADER, 0, 0) as HWND;
                theme(header, w!("DarkMode_ItemsView"));
                SetWindowSubclass(window, Some(list_view), 1, 0);
            }
            "tooltips_class32" => theme(window, w!("DarkMode_Explorer")),
            "sysdatetimepick32" => {
                SetWindowSubclass(window, Some(date_box), 1, 0);
            }
            _ => {}
        }
    }
}

/// The header of a list view asks its parent, the list view, for the colour of its text.
unsafe extern "system" fn list_view(
    window: HWND,
    msg: u32,
    wp: WPARAM,
    lp: LPARAM,
    id: usize,
    _: usize,
) -> LRESULT {
    // SAFETY: the arguments of this message; NM_CUSTOMDRAW comes with an NMCUSTOMDRAW.
    unsafe {
        if msg == WM_NOTIFY && look().dark && (*(lp as *const NMHDR)).code == NM_CUSTOMDRAW {
            let draw = &*(lp as *const NMCUSTOMDRAW);
            if draw.dwDrawStage == CDDS_PREPAINT {
                return CDRF_NOTIFYITEMDRAW as LRESULT;
            }
            if draw.dwDrawStage == CDDS_ITEMPREPAINT {
                SetTextColor(draw.hdc, draw::colorref(look().text));
                return CDRF_DODEFAULT as LRESULT;
            }
        }
        if msg == WM_NCDESTROY {
            RemoveWindowSubclass(window, Some(list_view), id);
        }
        DefSubclassProc(window, msg, wp, lp)
    }
}

/// Give a text box words to show while it is empty.
pub fn hint(edit: HWND, words: &str) {
    let text = wide(words);
    // SAFETY: a live text box of this thread, which copies the words.
    unsafe {
        SendMessageW(edit, EM_SETCUEBANNER, 1, text.as_ptr() as isize);
        SetWindowSubclass(edit, Some(hinted), 2, 0);
    }
}

/// Windows writes the hint in a grey that is too faint on a dark ground, so there it is written
/// again. Only an empty box is touched.
unsafe extern "system" fn hinted(
    window: HWND,
    msg: u32,
    wp: WPARAM,
    lp: LPARAM,
    id: usize,
    _: usize,
) -> LRESULT {
    // SAFETY: the arguments of this message; the device context is given back.
    unsafe {
        if msg == WM_NCDESTROY {
            RemoveWindowSubclass(window, Some(hinted), id);
        }
        let result = DefSubclassProc(window, msg, wp, lp);
        // First of all the message: the length of the text is asked for by one that comes here too.
        if !matches!(
            msg,
            WM_PAINT | WM_SETFOCUS | WM_KILLFOCUS | WM_CHAR | WM_KEYDOWN | WM_SETTEXT
        ) {
            return result;
        }
        let look = look();
        if !look.dark || look.contrast || GetWindowTextLengthW(window) != 0 {
            return result;
        }
        match msg {
            WM_PAINT => {
                let mut words = [0u16; 128];
                let mut r = RECT::default();
                SendMessageW(
                    window,
                    EM_GETCUEBANNER,
                    words.as_mut_ptr() as WPARAM,
                    words.len() as isize,
                );
                SendMessageW(window, EM_GETRECT, 0, (&raw mut r) as isize);
                let length = words.iter().position(|c| *c == 0).unwrap_or(0);
                HideCaret(window);
                let dc = GetDC(window);
                fill(dc, &r, look.field);
                draw::units(
                    dc,
                    words.get(..length).unwrap_or(&[]),
                    &r,
                    Face::Body,
                    look.quiet,
                    DT_SINGLELINE | DT_NOPREFIX | DT_END_ELLIPSIS,
                );
                ReleaseDC(window, dc);
                ShowCaret(window);
            }
            // The others draw at once, past WM_PAINT.
            _ => {
                InvalidateRect(window, null(), 0);
            }
        }
        result
    }
}

/// Windows has no dark date box. In the dark ours is drawn by Windows into a picture whose
/// brightness is then turned around between the colours of a field.
unsafe extern "system" fn date_box(
    window: HWND,
    msg: u32,
    wp: WPARAM,
    lp: LPARAM,
    id: usize,
    _: usize,
) -> LRESULT {
    let look = look();
    // SAFETY: a paint of this control between BeginPaint and EndPaint; the bitmap's bits are read
    // and written inside its size and freed at the end.
    unsafe {
        if msg == WM_NCDESTROY {
            RemoveWindowSubclass(window, Some(date_box), id);
        }
        // In a contrast theme Windows draws it as it is.
        if look.contrast {
            return DefSubclassProc(window, msg, wp, lp);
        }
        match msg {
            WM_ERASEBKGND => 1,
            WM_NCPAINT => 0,
            WM_PAINT => {
                let mut paint = PAINTSTRUCT::default();
                let dc = BeginPaint(window, &mut paint);
                let mut r = RECT::default();
                GetClientRect(window, &mut r);
                let (w, h) = (r.right.max(1), r.bottom.max(1));
                let info = BITMAPINFO {
                    bmiHeader: BITMAPINFOHEADER {
                        biSize: size_of::<BITMAPINFOHEADER>() as u32,
                        biWidth: w,
                        biHeight: -h,
                        biPlanes: 1,
                        biBitCount: 32,
                        ..Default::default()
                    },
                    ..Default::default()
                };
                let mut bits = null_mut();
                let memory = CreateCompatibleDC(dc);
                let bitmap = CreateDIBSection(dc, &info, DIB_RGB_COLORS, &mut bits, null_mut(), 0);
                if !bitmap.is_null() && !bits.is_null() {
                    let old = SelectObject(memory, bitmap as HGDIOBJ);
                    fill(memory, &r, 0xFFFFFF);
                    DefSubclassProc(window, WM_PAINT, memory as WPARAM, 0);
                    GdiFlush();
                    let pixels = std::slice::from_raw_parts_mut(bits.cast::<u32>(), (w * h) as usize);
                    // In the light it keeps its own colours.
                    for pixel in pixels.iter_mut().filter(|_| look.dark) {
                        let c = *pixel;
                        let bright = ((c >> 16 & 0xFF) * 3 + (c >> 8 & 0xFF) * 6 + (c & 0xFF)) / 10;
                        let mix = |shift: u32| {
                            let (from, to) = (look.text >> shift & 0xFF, look.field >> shift & 0xFF);
                            ((from * (255 - bright) + to * bright) / 255) << shift
                        };
                        *pixel = mix(16) | mix(8) | mix(0);
                    }
                    frame_date(window, memory, &r);
                    BitBlt(dc, 0, 0, w, h, memory, 0, 0, SRCCOPY);
                    SelectObject(memory, old);
                    DeleteObject(bitmap as HGDIOBJ);
                }
                DeleteDC(memory);
                EndPaint(window, &paint);
                0
            }
            _ => {
                let result = DefSubclassProc(window, msg, wp, lp);
                // These draw at once, past WM_PAINT.
                if matches!(
                    msg,
                    WM_SETFOCUS
                        | WM_KILLFOCUS
                        | WM_KEYDOWN
                        | WM_CHAR
                        | WM_LBUTTONDOWN
                        | WM_LBUTTONUP
                        | WM_MOUSEMOVE
                        | WM_MOUSELEAVE
                        | WM_ENABLE
                        | DTM_SETSYSTEMTIME
                ) {
                    InvalidateRect(window, null(), 0);
                }
                result
            }
        }
    }
}

/// Make the picture of the date box look like the other boxes of the form, on its card: a
/// rounded frame with the focus ring, and the sign of a drop-down list over Windows' button.
/// The text is ours too unless a part of it is being typed.
///
/// # Safety
/// `window` is a date and time picker of this thread and `dc` holds its picture, of size `r`.
unsafe fn frame_date(window: HWND, dc: HDC, r: &RECT) {
    let look = look();
    let behind = super::widgets::card_color(&look);
    let mut info = DATETIMEPICKERINFO {
        cbSize: size_of::<DATETIMEPICKERINFO>() as u32,
        ..Default::default()
    };
    // SAFETY: per the contract; the structure says its size.
    let (on, focus) = unsafe {
        SendMessageW(window, DTM_GETDATETIMEPICKERINFO, 0, (&raw mut info) as isize);
        (IsWindowEnabled(window) != 0, GetFocus() == window)
    };
    let button = info.rcButton;
    let width = if button.right > button.left {
        button.right - button.left
    } else {
        px(24)
    };
    let thin = px(1).max(1);
    let area = if on { look.field } else { behind };
    let words_color = if on { look.text } else { look.disabled };
    let sign = rect(r.right - width - thin, r.top, width, r.bottom - r.top);
    // Over Windows' own picture of the button.
    fill(dc, &sign, area);
    // Windows cuts digits beside the dashes. Its parts are needed only while one of them is
    // typed into; else the whole text is drawn here.
    if !on || !focus {
        fill(
            dc,
            &rect(r.left, r.top, sign.left - r.left, r.bottom - r.top),
            area,
        );
        let words = RECT {
            left: r.left + px(2),
            right: sign.left,
            ..*r
        };
        draw::units(
            dc,
            &text_of(window),
            &words,
            Face::Body,
            words_color,
            DT_SINGLELINE | DT_VCENTER | DT_NOPREFIX,
        );
    }
    let ink = if on { look.quiet } else { look.disabled };
    draw::icon(dc, '\u{E70D}', &sign, Face::SmallIcon, ink);
    // Square corners and whatever edge Windows drew give way to the card.
    let ring = if focus { px(2).max(2) } else { thin };
    for edge in [
        rect(r.left, r.top, r.right - r.left, ring),
        rect(r.left, r.bottom - ring, r.right - r.left, ring),
        rect(r.left, r.top, ring, r.bottom - r.top),
        rect(r.right - ring, r.top, ring, r.bottom - r.top),
    ] {
        fill(dc, &edge, area);
    }
    let corner = px(3);
    for (x, y) in [
        (r.left, r.top),
        (r.right - corner, r.top),
        (r.left, r.bottom - corner),
        (r.right - corner, r.bottom - corner),
    ] {
        fill(dc, &rect(x, y, corner, corner), behind);
    }
    // The ground again inside the corners, then the line round it.
    let line = if focus {
        (look.accent, px(2).max(1))
    } else {
        (look.field_line, thin)
    };
    round(dc, r, px(5), None, Some(line));
}

// ------------------------------------------------------------------ text that scrolls

/// Give a box of several lines its scroll bar only while the text does not fit.
pub fn scroll_when_needed(edit: HWND) {
    // SAFETY: an edit control of this thread; the subclass removes itself with it.
    unsafe { SetWindowSubclass(edit, Some(scrolling), 3, 0) };
    fit_bar(edit);
}

thread_local! { static FITTING: Cell<bool> = const { Cell::new(false) }; }

fn fit_bar(edit: HWND) {
    // Showing and hiding the bar sends the messages that lead here.
    if FITTING.replace(true) {
        return;
    }
    let mut room = RECT::default();
    // SAFETY: messages to an edit control of this thread; the rectangle outlives the call.
    unsafe {
        SendMessageW(edit, EM_GETRECT, 0, (&raw mut room) as isize);
        let lines = SendMessageW(edit, EM_GETLINECOUNT, 0, 0);
        let fit = (room.bottom - room.top) / line_height(Face::Body).max(1);
        let need = lines > fit.max(1) as isize;
        ShowScrollBar(edit, SB_VERT, i32::from(need));
        if !need {
            // Back to the first line.
            SendMessageW(edit, EM_LINESCROLL, 0, -lines);
        }
    }
    FITTING.set(false);
}

unsafe extern "system" fn scrolling(
    window: HWND,
    msg: u32,
    wp: WPARAM,
    lp: LPARAM,
    id: usize,
    _: usize,
) -> LRESULT {
    // SAFETY: the arguments of this very call.
    let result = unsafe {
        if msg == WM_NCDESTROY {
            RemoveWindowSubclass(window, Some(scrolling), id);
        }
        DefSubclassProc(window, msg, wp, lp)
    };
    if matches!(
        msg,
        WM_SIZE
            | WM_SETTEXT
            | WM_CHAR
            | WM_KEYDOWN
            | WM_PASTE
            | WM_CUT
            | WM_CLEAR
            | WM_UNDO
            | EM_UNDO
            | EM_REPLACESEL
            | WM_SHOWWINDOW
            | WM_PAINT
    ) {
        fit_bar(window);
    }
    result
}

// ------------------------------------------------------------------ buttons

/// How a button looks.
#[derive(Clone, Copy, PartialEq, Eq)]
#[repr(u8)]
pub enum Kind {
    Normal = 1,
    /// The one thing to do on a page.
    Primary = 2,
    /// Text, with or without a sign, and no box until the mouse is over it.
    Quiet = 3,
    /// Only a sign. The text of the button is its name for screen readers and its tooltip.
    Sign = 4,
    /// The head of a column: small quiet words at the left and, while the list is sorted by
    /// it, an arrow. Its text after a comma is only for screen readers.
    Column = 5,
}

const ON_CONTENT: usize = 1 << 8;
const LIT: usize = 1 << 9;
const LEFT: usize = 1 << 10;
const ON_CHROME: usize = 1 << 11;
const BOXED: usize = 1 << 12;
const ON_FIELD: usize = 1 << 13;
const SHORT: usize = 1 << 14;

/// Give a button its look. `content` says that it stands on the lighter ground.
pub fn style_button(button: HWND, kind: Kind, glyph: Option<char>, content: bool) {
    let glyph = glyph.map_or(0, |g| g as usize);
    set_data(
        button,
        kind as usize | if content { ON_CONTENT } else { 0 } | glyph << 16,
    );
}

/// The button shows its text up to the comma; the rest is only its name for screen readers.
pub fn short_face(button: HWND) {
    set_data(button, data(button) | SHORT);
}

/// The button stands inside a text box.
pub fn in_field(button: HWND) {
    set_data(button, data(button) | ON_FIELD);
}

/// Text at the left edge, as in a list.
pub fn align_left(button: HWND) {
    set_data(button, data(button) | LEFT);
}

/// Change the sign of a button, and whether it is lit in the accent colour.
pub fn set_glyph(button: HWND, glyph: char, lit: bool) {
    let old = data(button);
    let new = old & 0xFFFF & !LIT | if lit { LIT } else { 0 } | (glyph as usize) << 16;
    if new != old {
        set_data(button, new);
        // SAFETY: a control of this thread.
        unsafe { InvalidateRect(button, null(), 0) };
    }
}

fn kind_of(button: HWND) -> Kind {
    match data(button) & 0xFF {
        2 => Kind::Primary,
        3 => Kind::Quiet,
        4 => Kind::Sign,
        5 => Kind::Column,
        _ => Kind::Normal,
    }
}

fn text_of(window: HWND) -> Vec<u16> {
    // SAFETY: a synchronous read with the size of the buffer.
    unsafe {
        let mut text = vec![0u16; GetWindowTextLengthW(window).max(0) as usize + 1];
        let n = GetWindowTextW(window, text.as_mut_ptr(), text.len() as i32);
        text.truncate(n.max(0) as usize);
        text
    }
}

/// The words a button shows: all of its text, or only up to the comma.
fn face_text(button: HWND) -> Vec<u16> {
    let mut text = text_of(button);
    if data(button) & SHORT != 0
        && let Some(end) = text.iter().position(|c| *c == u16::from(b','))
    {
        text.truncate(end);
    }
    text
}

/// The width a button needs for what it shows.
#[cfg(test)]
pub fn button_width(button: HWND) -> i32 {
    let kind = kind_of(button);
    if kind == Kind::Column {
        let text = text_of(button);
        let words = text.split(|c| *c == u16::from(b',')).next().unwrap_or(&[]);
        return draw::measure(words, Face::SmallStrong, None, 0).cx + px(22);
    }
    if kind == Kind::Sign {
        return px(32);
    }
    let text = draw::measure(&face_text(button), Face::Body, None, 0).cx;
    let sign = if data(button) >> 16 != 0 { px(16 + 8) } else { 0 };
    text + sign + px(if kind == Kind::Quiet { 16 } else { 24 })
}

/// Draw the parts of a button for its `NM_CUSTOMDRAW`.
fn draw_button(item: &NMCUSTOMDRAW, ground: u32) {
    let (button, r) = (item.hdr.hwndFrom, item.rc);
    let look = look();
    let style = style_of(button);
    let has = |flag: u32| item.uItemState & flag != 0;
    let (off, down, over) = (has(CDIS_DISABLED), has(CDIS_SELECTED), has(CDIS_HOT));
    let ground = if data(button) & ON_FIELD != 0 && off {
        // As the box it stands in, which is off too.
        // SAFETY: the parent of a control of this thread.
        parent_ground(unsafe { GetParent(button) })
    } else if data(button) & ON_FIELD != 0 {
        look.field
    } else if data(button) & ON_CONTENT != 0 {
        look.content
    } else {
        ground
    };
    // SAFETY: plain queries of this control.
    let (cues, focus) = unsafe {
        let state = SendMessageW(button, WM_QUERYUISTATE, 0, 0) as u32;
        (state, GetFocus() == button && state & UISF_HIDEFOCUS == 0)
    };
    let prefix = if cues & UISF_HIDEACCEL != 0 {
        DT_HIDEPREFIX
    } else {
        0
    };
    let buffer = Buffer::new(item.hdc, &r);
    let dc = buffer.dc;
    fill(dc, &r, ground);
    let text = face_text(button);
    let of_type = (style & BS_TYPEMASK as u32) as i32;
    if matches!(
        of_type,
        BS_CHECKBOX | BS_AUTOCHECKBOX | BS_RADIOBUTTON | BS_AUTORADIOBUTTON
    ) {
        let radio = matches!(of_type, BS_RADIOBUTTON | BS_AUTORADIOBUTTON);
        // SAFETY: a plain query of this control.
        let on = unsafe { SendMessageW(button, BM_GETCHECK, 0, 0) } == 1;
        let side = px(18);
        let line = line_height(Face::Body);
        let mut words = rect(r.left + side + px(9), r.top, r.right - r.left - side - px(9), 0);
        let size = draw::measure(&text, Face::Body, Some(words.right - words.left), prefix);
        // Text of one line is in the middle; more lines start at the top, beside the box.
        words.top = r.top + ((r.bottom - r.top - size.cy) / 2).max(0);
        words.bottom = r.bottom;
        let mark = rect(r.left + px(1), words.top + (line - side) / 2, side, side);
        let radius = if radio { side / 2 } else { px(4) };
        if on {
            let area = match (off, over) {
                (true, _) => look.disabled,
                (_, true) => look.accent_hover,
                _ => look.accent,
            };
            round(dc, &mark, radius, Some(area), None);
            if radio {
                draw::dot(dc, &draw::centred(&mark, px(8)), look.on_accent);
            } else {
                draw::icon(dc, CHECK, &mark, Face::SmallIcon, look.on_accent);
            }
        } else {
            let area = if down {
                look.button_down
            } else if over {
                look.hover
            } else {
                look.field
            };
            let edge = if off { look.disabled } else { look.quiet };
            round(dc, &mark, radius, Some(area), Some((edge, px(1).max(1))));
        }
        let color = if off { look.disabled } else { look.text };
        draw::units(dc, &text, &words, Face::Body, color, DT_WORDBREAK | prefix);
        if focus {
            let ring = rect(
                words.left - px(4),
                words.top - px(2),
                (size.cx + px(8)).min(r.right - words.left + px(4)),
                size.cy + px(4),
            );
            round(dc, &ring, px(4), None, Some((look.text, px(1).max(1))));
        }
        return;
    }
    let kind = kind_of(button);
    let radius = px(5);
    let thin = px(1).max(1);
    let flat = matches!(kind, Kind::Quiet | Kind::Sign | Kind::Column);
    let (area, line, mut ink) = match (kind, off, down, over) {
        (Kind::Primary, true, ..) => (Some(look.button_down), None, look.disabled),
        (Kind::Primary, _, true, _) => (Some(look.accent), None, look.on_accent),
        (Kind::Primary, _, _, true) => (Some(look.accent_hover), None, look.on_accent),
        (Kind::Primary, ..) => (Some(look.accent), None, look.on_accent),
        (_, true, ..) if flat => (None, None, look.disabled),
        (_, true, ..) => (Some(look.button_down), Some(look.line), look.disabled),
        (_, _, true, _) if flat => (Some(look.button_down), None, look.text),
        (_, _, _, true) if flat => (Some(look.hover), None, look.text),
        _ if flat => (None, None, look.text),
        (_, _, true, _) => (Some(look.button_down), Some(look.field_line), look.quiet),
        (_, _, _, true) => (Some(look.button_hover), Some(look.field_line), look.text),
        _ => (Some(look.button), Some(look.field_line), look.text),
    };
    if kind == Kind::Sign && !off {
        ink = if data(button) & LIT != 0 {
            look.accent
        } else if over || down {
            look.text
        } else {
            look.quiet
        };
    }
    // On the ground of the bars the light hover colour would not show.
    let area = area.map(|a| {
        if flat && a == look.hover && ground == look.chrome && !look.contrast {
            if look.dark { look.button } else { 0xE4EAEA }
        } else {
            a
        }
    });
    if area.is_some() || line.is_some() {
        round(dc, &r, radius, area, line.map(|c| (c, thin)));
    }
    let glyph = char::from_u32((data(button) >> 16) as u32).filter(|g| *g != '\0');
    match (kind, glyph) {
        (Kind::Sign, Some(glyph)) => draw::icon(dc, glyph, &r, Face::Icon, ink),
        (Kind::Column, glyph) => {
            let end = text
                .iter()
                .position(|c| *c == u16::from(b','))
                .unwrap_or(text.len());
            let words = text.get(..end).unwrap_or(&[]);
            let color = if glyph.is_some() { look.text } else { look.quiet };
            let face = Face::SmallStrong;
            let wide = draw::measure(words, face, None, DT_NOPREFIX).cx;
            let at = rect(r.left + px(4), r.top, r.right - r.left - px(8), r.bottom - r.top);
            draw::units(
                dc,
                words,
                &at,
                face,
                color,
                DT_SINGLELINE | DT_VCENTER | DT_NOPREFIX | DT_END_ELLIPSIS,
            );
            if let Some(glyph) = glyph {
                let left = (at.left + wide + px(4)).min(r.right - px(14));
                let arrow = rect(left, r.top, px(14), r.bottom - r.top);
                draw::icon(dc, glyph, &arrow, Face::SmallIcon, color);
            }
        }
        (_, glyph) => {
            let wide = draw::measure(&text, Face::Body, None, prefix).cx;
            let sign = if glyph.is_some() { px(16 + 8) } else { 0 };
            let room = r.right - r.left - px(12);
            let start = if data(button) & LEFT != 0 {
                r.left + px(8)
            } else {
                r.left + (r.right - r.left - (wide + sign).min(room)) / 2
            };
            if let Some(glyph) = glyph {
                let at = rect(start, r.top, px(16), r.bottom - r.top);
                let color = if flat && !off { look.accent } else { ink };
                draw::icon(dc, glyph, &at, Face::Icon, color);
            }
            // The letters of this font sit low in their line.
            let words = RECT {
                left: start + sign,
                top: r.top - px(1),
                right: r.right - px(6),
                bottom: r.bottom - px(1),
            };
            draw::units(
                dc,
                &text,
                &words,
                Face::Body,
                ink,
                DT_SINGLELINE | DT_VCENTER | DT_END_ELLIPSIS | prefix,
            );
        }
    }
    if focus {
        let color = if kind == Kind::Primary {
            look.on_accent
        } else {
            look.text
        };
        let ring = if kind == Kind::Primary {
            inset(&r, px(2), px(2))
        } else {
            r
        };
        round(dc, &ring, radius, None, Some((color, px(2).max(1))));
    }
}

// ------------------------------------------------------------------ text boxes

/// Above the bits that hold the sign of a button.
const FRAMED: usize = 1 << 48;

/// Put a text box without a border of its own into `frame`: the window behind it draws the
/// frame, and text of one line is in its middle. `lead` is kept free at the left and `extra` at
/// the right, for a sign and a button.
pub fn place_edit(edit: HWND, frame: &RECT, lead: i32, extra: i32) {
    let many = style_of(edit) & ES_MULTILINE as u32 != 0;
    let (w, h) = (frame.right - frame.left, frame.bottom - frame.top);
    let line = line_height(Face::Body);
    let side = px(10);
    let (top, tall) = if many {
        (px(7), h - px(12))
    } else {
        ((h - line) / 2, line)
    };
    let end = if many { px(2) } else { side };
    set_data(
        edit,
        FRAMED
            | top as usize & 0xFF
            | (extra.max(0) as usize & 0xFFF) << 8
            | (end as usize & 0xFF) << 20
            | (lead.max(0) as usize & 0xFFF) << 32,
    );
    // SAFETY: a control of this thread.
    unsafe {
        MoveWindow(
            edit,
            frame.left + side + lead,
            frame.top + top,
            (w - side - lead - end - extra).max(0),
            tall.max(0),
            1,
        );
    }
}

/// Where the frame of a text box is, in the coordinates of its parent.
pub fn frame_of(edit: HWND) -> Option<RECT> {
    let data = data(edit);
    if data & FRAMED == 0 {
        return None;
    }
    let r = place_of(edit);
    let (top, extra, end) = (
        (data & 0xFF) as i32,
        (data >> 8 & 0xFFF) as i32,
        (data >> 20 & 0xFF) as i32,
    );
    let bottom = if style_of(edit) & ES_MULTILINE as u32 != 0 {
        px(12) - top
    } else {
        top
    };
    Some(RECT {
        left: r.left - px(10) - (data >> 32 & 0xFFF) as i32,
        top: r.top - top,
        right: r.right + end + extra,
        bottom: r.bottom + bottom,
    })
}

/// A child's place in the coordinates of its parent.
pub fn place_of(child: HWND) -> RECT {
    let mut r = RECT::default();
    // SAFETY: plain queries; a RECT is two POINTs.
    unsafe {
        GetWindowRect(child, &mut r);
        MapWindowPoints(null_mut(), GetParent(child), (&raw mut r).cast(), 2);
    }
    r
}

fn children(parent: HWND) -> Vec<HWND> {
    let mut found = Vec::new();
    // SAFETY: a walk over the children of a live window of this thread.
    unsafe {
        let mut child = GetWindow(parent, GW_CHILD);
        while !child.is_null() {
            found.push(child);
            child = GetWindow(child, GW_HWNDNEXT);
        }
    }
    found
}

fn is_shown(window: HWND) -> bool {
    style_of(window) & WS_VISIBLE != 0
}

/// Draw the frames of the text boxes on `parent`.
pub fn draw_frames(dc: HDC, parent: HWND) {
    let look = look();
    for child in children(parent).into_iter().filter(|c| is_shown(*c)) {
        if data(child) & (FRAMED | BOXED) == BOXED {
            let around = inset(&place_of(child), -px(4), -px(4));
            let line = Some((look.field_line, px(1).max(1)));
            round(dc, &around, px(5), Some(look.field), line);
            continue;
        }
        let Some(r) = frame_of(child) else { continue };
        // SAFETY: plain queries.
        let (focus, on) = unsafe { (GetFocus() == child, IsWindowEnabled(child) != 0) };
        let fixed = style_of(child) & ES_READONLY as u32 != 0;
        let area = if on && !fixed {
            look.field
        } else {
            parent_ground(parent)
        };
        let line = if focus {
            (look.accent, px(2).max(1))
        } else {
            (look.field_line, px(1).max(1))
        };
        round(dc, &r, px(5), Some(area), Some(line));
    }
}

/// A click into the frame beside the text is meant for the text box.
pub fn click_frame(parent: HWND, x: i32, y: i32) {
    let at = children(parent).into_iter().find(|c| {
        is_shown(*c) && frame_of(*c).is_some_and(|r| x >= r.left && x < r.right && y >= r.top && y < r.bottom)
    });
    if let Some(edit) = at {
        // SAFETY: a control of this thread.
        unsafe { SetFocus(edit) };
    }
}

/// The focus came or went: draw the frame again.
pub fn redraw_frame(edit: HWND) {
    if let Some(r) = frame_of(edit) {
        // SAFETY: the parent of a control of this thread.
        unsafe { InvalidateRect(GetParent(edit), &r, 1) };
    }
}

// ------------------------------------------------------------------ colours of the other controls

const TONE: usize = 0xF;

/// What a line of text is, for its colour.
#[derive(Clone, Copy, PartialEq, Eq)]
#[repr(u8)]
pub enum Tone {
    Plain = 0,
    Quiet = 1,
    Danger = 2,
}

/// The sign beside a warning: text in the icon font, which a screen reader does not read.
pub fn style_sign(label: HWND) {
    style_text(label, Face::Sign(px(28)), Tone::Danger, true);
}

/// Give a line of text its colour and font.
pub fn style_text(label: HWND, face: Face, tone: Tone, content: bool) {
    set_data(label, tone as usize | if content { ON_CONTENT } else { 0 });
    // SAFETY: a control of this thread; the font lives as long as the thread.
    unsafe { SendMessageW(label, WM_SETFONT, font(face) as usize, 0) };
}

/// Put a list on the lighter ground or on that of the bars.
pub fn style_list(list: HWND, content: bool) {
    set_data(list, if content { ON_CONTENT } else { ON_CHROME });
}

/// A list with a frame around it, like a text box, and lines drawn by [`draw_line`].
pub fn style_box(list: HWND) {
    set_data(list, BOXED);
    // SAFETY: a list of this thread; the subclass goes with it.
    unsafe {
        SendMessageW(
            list,
            LB_SETITEMHEIGHT,
            0,
            (line_height(Face::Body) + px(12)) as isize,
        );
        SetWindowSubclass(list, Some(hover_list), 1, 0);
    }
}

/// The ground a control was put on.
pub fn ground_of(child: HWND) -> u32 {
    if data(child) & ON_CONTENT != 0 {
        look().content
    } else {
        look().chrome
    }
}

pub fn parent_ground(parent: HWND) -> u32 {
    // Our windows have a class of their own; dialogs are on the lighter ground.
    if is(parent, "#32770") {
        look().content
    } else {
        look().chrome
    }
}

/// What every window of ours does the same way for its controls. `None`: not for us.
///
/// # Safety
/// Called from the window procedure of `window` with the arguments it got.
pub unsafe fn message(window: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> Option<LRESULT> {
    let look = look();
    let ground = || parent_ground(window);
    let paint = |dc: WPARAM, text: u32, back: u32| {
        // SAFETY: the context that came with the message; the brush is a stock one.
        unsafe {
            let dc = dc as HDC;
            SetTextColor(dc, draw::colorref(text));
            SetBkColor(dc, draw::colorref(back));
            SetDCBrushColor(dc, draw::colorref(back));
            Some(GetStockObject(DC_BRUSH) as LRESULT)
        }
    };
    match msg {
        WM_CTLCOLORDLG | WM_CTLCOLORBTN => paint(wp, look.text, ground()),
        WM_CTLCOLOREDIT => paint(wp, look.text, look.field),
        WM_CTLCOLORLISTBOX => {
            let data = data(lp as HWND);
            let back = if data & ON_CONTENT != 0 {
                look.content
            } else if data & ON_CHROME != 0 {
                look.chrome
            } else {
                look.field
            };
            paint(wp, look.text, back)
        }
        WM_CTLCOLORSTATIC => {
            let child = lp as HWND;
            if is(child, "Edit") {
                // Off, or only to read.
                // SAFETY: a plain query.
                let on = unsafe { IsWindowEnabled(child) != 0 };
                return paint(wp, if on { look.text } else { look.disabled }, ground());
            }
            let data = data(child);
            let back = if data & ON_CONTENT != 0 {
                look.content
            } else {
                ground()
            };
            let text = match data & TONE {
                1 => look.quiet,
                2 => look.danger,
                _ => look.text,
            };
            paint(wp, text, back)
        }
        WM_NOTIFY => {
            // SAFETY: Windows passes a valid header; NM_CUSTOMDRAW comes with an NMCUSTOMDRAW.
            unsafe {
                let header = &*(lp as *const NMHDR);
                if header.code != NM_CUSTOMDRAW || !is(header.hwndFrom, "Button") {
                    return None;
                }
                let item = &*(lp as *const NMCUSTOMDRAW);
                if item.dwDrawStage == CDDS_PREERASE || item.dwDrawStage == CDDS_PREPAINT {
                    // The first of the two stages: skipping it skips the other one too.
                    draw_button(item, ground());
                    return Some(CDRF_SKIPDEFAULT as LRESULT);
                }
            }
            None
        }
        WM_COMMAND
            if matches!((wp >> 16) as u32, EN_SETFOCUS | EN_KILLFOCUS)
                && lp != 0
                && is(lp as HWND, "Edit") =>
        {
            redraw_frame(lp as HWND);
            None
        }
        _ => None,
    }
}

/// Every control of `parent` in the colours of the mode.
pub fn dress_children(parent: HWND) {
    for child in children(parent) {
        dress_control(child);
    }
}

// ------------------------------------------------------------------ dialogs

/// Take the border of Windows off a control: the dialog draws a frame around it.
pub fn without_border(control: HWND) {
    // SAFETY: a control of this thread.
    unsafe {
        let style = GetWindowLongPtrW(control, GWL_STYLE) & !(WS_BORDER as isize);
        SetWindowLongPtrW(control, GWL_STYLE, style);
        // A dialog turns the plain border into a sunken one.
        let edge = GetWindowLongPtrW(control, GWL_EXSTYLE) & !(WS_EX_CLIENTEDGE as isize);
        SetWindowLongPtrW(control, GWL_EXSTYLE, edge);
        SetWindowPos(
            control,
            null_mut(),
            0,
            0,
            0,
            0,
            SWP_NOMOVE | SWP_NOSIZE | SWP_NOZORDER | SWP_NOACTIVATE | SWP_FRAMECHANGED,
        );
    }
}

/// Give a dialog the look, when its controls exist and before it is shown.
pub fn dress(dialog: HWND) {
    dress_frame(dialog, look().content);
    dress_control(dialog);
    for child in children(dialog) {
        dress_control(child);
        let class = class_of(child).to_ascii_lowercase();
        let style = style_of(child);
        match class.as_str() {
            "button" if data(child) == 0 => {
                let kind = if style & BS_TYPEMASK as u32 == BS_DEFPUSHBUTTON as u32 {
                    Kind::Primary
                } else {
                    Kind::Normal
                };
                style_button(child, kind, None, true);
            }
            "edit" if data(child) == 0 => {
                let r = place_of(child);
                without_border(child);
                place_edit(child, &r, 0, 0);
            }
            "listbox" if style & LBS_OWNERDRAWFIXED as u32 != 0 => style_box(child),
            "syslistview32" => {
                without_border(child);
                set_data(child, BOXED);
            }
            "static" if data(child) == 0 => set_data(child, ON_CONTENT),
            _ => {}
        }
    }
    // SAFETY: a window of this thread; the subclass removes itself when the window goes.
    unsafe { SetWindowSubclass(dialog, Some(dialog_ground), 1, 0) };
}

unsafe extern "system" fn dialog_ground(
    dialog: HWND,
    msg: u32,
    wp: WPARAM,
    lp: LPARAM,
    id: usize,
    _: usize,
) -> LRESULT {
    let _scale = scoped(dialog);
    // SAFETY: the arguments of this very call are passed on; painting uses the given context.
    unsafe {
        if let Some(done) = message(dialog, msg, wp, lp) {
            return done;
        }
        match msg {
            WM_ERASEBKGND => {
                let mut r = RECT::default();
                GetClientRect(dialog, &mut r);
                fill(wp as HDC, &r, look().content);
                draw_frames(wp as HDC, dialog);
                return 1;
            }
            WM_LBUTTONDOWN => click_frame(dialog, lp as i16 as i32, (lp >> 16) as i16 as i32),
            WM_DRAWITEM => {
                let item = &*(lp as *const DRAWITEMSTRUCT);
                if item.CtlType == ODT_LISTBOX {
                    draw_line(item);
                    return 1;
                }
            }
            WM_SETTINGCHANGE | WM_SYSCOLORCHANGE | WM_THEMECHANGED => {
                reload();
                dress_frame(dialog, look().content);
                // Its own theme would send that message again.
                if msg != WM_THEMECHANGED {
                    dress_control(dialog);
                }
                dress_children(dialog);
                InvalidateRect(dialog, null(), 1);
            }
            WM_NCDESTROY => {
                RemoveWindowSubclass(dialog, Some(dialog_ground), id);
            }
            _ => {}
        }
        DefSubclassProc(dialog, msg, wp, lp)
    }
}

/// One line of a list with a frame: its text.
pub fn draw_line(item: &DRAWITEMSTRUCT) {
    let look = look();
    let buffer = Buffer::new(item.hDC, &item.rcItem);
    let dc = buffer.dc;
    fill(dc, &item.rcItem, look.field);
    if item.itemID == u32::MAX {
        return;
    }
    let chosen = item.itemState & ODS_SELECTED != 0;
    let back = inset(&item.rcItem, px(1), px(1));
    if chosen {
        round(dc, &back, px(5), Some(look.chosen), None);
    } else if hovered(item.hwndItem) == Some(item.itemID as usize) {
        round(dc, &back, px(5), Some(look.hover), None);
    }
    // SAFETY: the length asked for first, plus the NUL.
    let text = unsafe {
        let n = SendMessageW(item.hwndItem, LB_GETTEXTLEN, item.itemID as usize, 0).max(0) as usize;
        let mut text = vec![0u16; n + 1];
        SendMessageW(
            item.hwndItem,
            LB_GETTEXT,
            item.itemID as usize,
            text.as_mut_ptr() as isize,
        );
        text.truncate(n);
        text
    };
    let color = if chosen { look.on_chosen } else { look.text };
    let words = inset(&item.rcItem, px(10), 0);
    draw::units(
        dc,
        &text,
        &words,
        Face::Body,
        color,
        DT_SINGLELINE | DT_VCENTER | DT_NOPREFIX | DT_END_ELLIPSIS,
    );
}

/// Whether to mark where the keyboard is in `window`: it has the focus, and the keyboard has
/// been used (Windows keeps that as the window's UI state).
pub fn focus_shown(window: HWND) -> bool {
    // SAFETY: plain queries.
    unsafe {
        GetFocus() == window && SendMessageW(window, WM_QUERYUISTATE, 0, 0) as u32 & UISF_HIDEFOCUS == 0
    }
}

/// Keys that move about show where the keyboard is; a click of the mouse hides it again.
pub fn follow_cues(root: HWND, msg: &MSG) {
    let action = match msg.message {
        WM_KEYDOWN
            if matches!(
                msg.wParam as u16,
                VK_TAB | VK_UP | VK_DOWN | VK_LEFT | VK_RIGHT | VK_HOME | VK_END | VK_PRIOR | VK_NEXT
            ) =>
        {
            UIS_CLEAR
        }
        WM_LBUTTONDOWN | WM_RBUTTONDOWN => UIS_SET,
        _ => return,
    };
    let change = action as usize | (UISF_HIDEFOCUS as usize) << 16;
    // SAFETY: a message to a window of this thread, which passes it to its controls.
    unsafe { SendMessageW(root, WM_CHANGEUISTATE, change, 0) };
}

/// The line under the mouse in a list with [`hover_list`].
pub fn hovered(list: HWND) -> Option<usize> {
    (data(list) >> 16).checked_sub(1)
}

/// Remember the line under the mouse and draw it and the last one again.
pub fn set_hovered(list: HWND, at: Option<usize>) {
    let before = hovered(list);
    if before == at {
        return;
    }
    set_data(list, data(list) & 0xFFFF | at.map_or(0, |i| i + 1) << 16);
    for line in [before, at].into_iter().flatten() {
        let mut r = RECT::default();
        // SAFETY: a list of this thread.
        unsafe {
            if SendMessageW(list, LB_GETITEMRECT, line, (&raw mut r) as isize) >= 0 {
                InvalidateRect(list, &r, 0);
            }
        }
    }
}

/// The line at a place in a list, or `None` below the last one.
pub fn line_at(list: HWND, lp: LPARAM) -> Option<usize> {
    // SAFETY: plain queries of a list of this thread.
    let hit = unsafe { SendMessageW(list, LB_ITEMFROMPOINT, 0, lp) };
    let count = unsafe { SendMessageW(list, LB_GETCOUNT, 0, 0) };
    let line = (hit >> 16 == 0 && hit < count).then_some(hit as usize & 0xFFFF)?;
    // Below the last line Windows names that one.
    let mut r = RECT::default();
    // SAFETY: as above; the rectangle outlives the call.
    unsafe { SendMessageW(list, LB_GETITEMRECT, line, (&raw mut r) as isize) };
    (((lp >> 16) as i16 as i32) < r.bottom).then_some(line)
}

/// Follow the mouse over a list.
pub unsafe extern "system" fn hover_list(
    list: HWND,
    msg: u32,
    wp: WPARAM,
    lp: LPARAM,
    id: usize,
    _: usize,
) -> LRESULT {
    match msg {
        WM_MOUSEMOVE => {
            set_hovered(list, line_at(list, lp));
            track(list);
        }
        WM_MOUSELEAVE => set_hovered(list, None),
        WM_NCDESTROY => {
            // SAFETY: this very subclass.
            unsafe { RemoveWindowSubclass(list, Some(hover_list), id) };
        }
        _ => {}
    }
    // SAFETY: the arguments of this very call.
    unsafe { DefSubclassProc(list, msg, wp, lp) }
}

/// Ask for `WM_MOUSELEAVE`.
pub fn track(window: HWND) {
    let mut event = TRACKMOUSEEVENT {
        cbSize: size_of::<TRACKMOUSEEVENT>() as u32,
        dwFlags: TME_LEAVE,
        hwndTrack: window,
        dwHoverTime: 0,
    };
    // SAFETY: a structure whose size is set, for a window of this thread.
    unsafe { TrackMouseEvent(&mut event) };
}

// ------------------------------------------------------------------ tooltips

/// A window that shows the names of the buttons that only have a sign.
pub fn tips(parent: HWND) -> HWND {
    // SAFETY: a child of a window of this thread, which destroys it.
    unsafe {
        let tips = CreateWindowExW(
            WS_EX_TOPMOST,
            TOOLTIPS_CLASSW,
            null(),
            WS_POPUP | TTS_ALWAYSTIP | TTS_NOPREFIX,
            0,
            0,
            0,
            0,
            parent,
            null_mut(),
            null_mut(),
            null_mut(),
        );
        tip_width(tips);
        dress_control(tips);
        tips
    }
}

/// How wide a tooltip may be, in the scale in use.
pub fn tip_width(tips: HWND) {
    // SAFETY: a tooltip control of this thread.
    unsafe { SendMessageW(tips, TTM_SETMAXTIPWIDTH, 0, px(320) as isize) };
}

/// Set the text that `tips` shows over `tool`; an empty one shows nothing.
pub fn tip(tips: HWND, tool: HWND, text: &str) {
    let mut text = wide(text);
    let mut info = TTTOOLINFOW {
        cbSize: size_of::<TTTOOLINFOW>() as u32,
        uFlags: TTF_IDISHWND | TTF_SUBCLASS,
        // SAFETY: a plain query.
        hwnd: unsafe { GetParent(tool) },
        uId: tool as usize,
        lpszText: text.as_mut_ptr(),
        ..Default::default()
    };
    // SAFETY: the structure and its text are live during the calls; the control copies them.
    unsafe {
        SendMessageW(tips, TTM_DELTOOLW, 0, (&raw const info) as isize);
        SendMessageW(tips, TTM_ADDTOOLW, 0, (&raw mut info) as isize);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// WCAG AA for text of any size: at least 4.5 to 1; for signs and marks 3 to 1.
    #[test]
    fn text_can_be_read_in_both_modes() {
        fn light(rgb: u32) -> f64 {
            let part = |shift: u32| {
                let v = f64::from((rgb >> shift) & 0xFF) / 255.0;
                if v <= 0.040_45 {
                    v / 12.92
                } else {
                    ((v + 0.055) / 1.055).powf(2.4)
                }
            };
            0.2126 * part(16) + 0.7152 * part(8) + 0.0722 * part(0)
        }
        let contrast = |a: u32, b: u32| {
            let (a, b) = (light(a), light(b));
            (a.max(b) + 0.05) / (a.min(b) + 0.05)
        };
        for l in [LIGHT, DARK] {
            for (text, back) in [
                (l.text, l.chrome),
                (l.text, l.content),
                (l.text, l.field),
                (l.text, l.button_down),
                (l.quiet, l.chrome),
                (l.quiet, l.content),
                (l.quiet, l.hover),
                (l.on_accent, l.accent),
                (l.on_accent, l.accent_hover),
                (l.on_chosen, l.chosen),
                (l.quiet, l.chosen),
                (l.accent, l.content),
                (l.accent, l.chrome),
                (l.danger, l.chrome),
                (l.danger, l.content),
                (l.text, l.chosen_idle),
                (l.quiet, l.chosen_idle),
                (l.text, l.card),
                (l.quiet, l.card),
                (l.accent, l.card),
                (l.danger, l.card),
                (l.digit, l.card),
                (l.symbol, l.card),
                (l.digit, l.chosen),
                (l.symbol, l.chosen),
                (l.digit, l.content),
                (l.symbol, l.content),
                (l.digit, l.hover),
                (l.symbol, l.hover),
            ] {
                assert!(
                    contrast(text, back) >= 4.5,
                    "{text:06x} on {back:06x}: {}",
                    contrast(text, back)
                );
            }
            assert!(contrast(l.good, l.chrome) >= 3.0 && contrast(l.fair, l.chrome) >= 3.0);
        }
    }
}
