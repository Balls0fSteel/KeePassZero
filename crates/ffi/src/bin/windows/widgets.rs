//! The controls of the dialogs and the entry form that Windows 11 draws and Win32 does not:
//! the switch, the slider, the choice of two or more, the drop-down list, cards, the shown
//! password and the strength bar. The controls stay the real ones (a switch is a check box, a
//! segment a radio button, a slider a track bar), so the keyboard and screen readers know
//! them; only their picture is ours.
use super::draw::{self, Buffer, Picture, fill, inset, rect, round};
use super::theme::{self, Face, Look, look, px};
use kpz_ffi::desktop::looks::{CharKind, runs};
use std::{cell::RefCell, collections::HashMap, ptr::null};
use windows_sys::Win32::{
    Foundation::*,
    Graphics::Gdi::*,
    UI::{
        Controls::*,
        Input::KeyboardAndMouse::{GetFocus, SetFocus},
        Shell::{DefSubclassProc, GetWindowSubclass, RemoveWindowSubclass, SetWindowSubclass},
        WindowsAndMessaging::*,
    },
};
use zeroize::{Zeroize, Zeroizing};

/// What a control is drawn as, kept as the number of a subclass of its own.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
#[repr(usize)]
pub enum Kind {
    Switch = 1,
    FirstSegment,
    Segment,
    LastSegment,
    Slider,
    /// The button that shows and changes the icon of an entry.
    IconTile,
}

const MARK: usize = 0x4B70;
const PAINT: usize = 0x4B71;
const DIALOG: usize = 0x4B72;
const CHEVRON: char = '\u{E70D}';

/// The cards of one window, and the lines inside them, in its client pixels.
#[derive(Default, Clone)]
pub struct Cards {
    pub cards: Vec<RECT>,
    /// Hairlines: between the rows of a card and above the buttons of a dialog.
    pub rules: Vec<RECT>,
}

thread_local! {
    static CARDS: RefCell<HashMap<isize, Cards>> = RefCell::new(HashMap::new());
    static TILES: RefCell<HashMap<isize, Tile>> = RefCell::new(HashMap::new());
}

unsafe extern "system" fn mark(
    window: HWND,
    msg: u32,
    wp: WPARAM,
    lp: LPARAM,
    id: usize,
    _: usize,
) -> LRESULT {
    // SAFETY: the arguments of this very call.
    unsafe {
        if msg == WM_NCDESTROY {
            RemoveWindowSubclass(window, Some(mark), id);
            TILES.with_borrow_mut(|t| t.remove(&(window as isize)));
        }
        DefSubclassProc(window, msg, wp, lp)
    }
}

fn set_kind(window: HWND, kind: Kind) {
    // SAFETY: a control of this thread; the subclass removes itself with it.
    unsafe { SetWindowSubclass(window, Some(mark), MARK, kind as usize) };
}

pub fn kind(window: HWND) -> Option<Kind> {
    let mut data = 0;
    // SAFETY: a query of a window of this thread.
    if unsafe { GetWindowSubclass(window, Some(mark), MARK, &mut data) } == 0 {
        return None;
    }
    [
        Kind::Switch,
        Kind::FirstSegment,
        Kind::Segment,
        Kind::LastSegment,
        Kind::Slider,
        Kind::IconTile,
    ]
    .into_iter()
    .find(|k| *k as usize == data)
}

/// Draw this check box as a switch.
pub fn switch(check_box: HWND) {
    set_kind(check_box, Kind::Switch);
}

/// Draw this push-like radio button as a part of a segmented choice.
pub fn segment(radio: HWND, place: Kind) {
    set_kind(radio, place);
}

/// Draw this track bar as a Windows 11 slider.
pub fn slider(bar: HWND) {
    set_kind(bar, Kind::Slider);
    // SAFETY: messages to a track bar of this thread.
    unsafe { SendMessageW(bar, TBM_SETTHUMBLENGTH, px(22) as usize, 0) };
}

/// What the tile of an entry shows.
pub enum Tile {
    Picture(Picture),
    Sign(char),
    /// The coloured letter of this title, as in the list.
    Letter(String),
}

/// Make this button the tile of an entry's icon.
pub fn icon_tile(button: HWND, face: Tile) {
    set_kind(button, Kind::IconTile);
    TILES.with_borrow_mut(|t| t.insert(button as isize, face));
    // SAFETY: a control of this thread.
    unsafe { InvalidateRect(button, null(), 0) };
}

/// Whether the tile shows a letter, not a picture or a sign.
pub fn tile_is_letter(button: HWND) -> bool {
    TILES.with_borrow(|t| matches!(t.get(&(button as isize)), Some(Tile::Letter(_))))
}

/// Whether the tile holds nothing of an entry.
#[cfg(test)]
pub fn tile_is_blank(button: HWND) -> bool {
    TILES.with_borrow(|t| matches!(t.get(&(button as isize)), Some(Tile::Letter(title)) if title.is_empty()))
}

/// The cards of `window`; an empty value takes them away.
pub fn set_cards(window: HWND, cards: Cards) {
    CARDS.with_borrow_mut(|c| {
        if cards.cards.is_empty() && cards.rules.is_empty() {
            c.remove(&(window as isize));
        } else {
            c.insert(window as isize, cards);
        }
    });
}

/// Move the cards of a window that scrolled.
pub fn scroll_cards(window: HWND, by: i32) {
    CARDS.with_borrow_mut(|c| {
        if let Some(c) = c.get_mut(&(window as isize)) {
            for r in c.cards.iter_mut().chain(&mut c.rules) {
                r.top += by;
                r.bottom += by;
            }
        }
    });
}

/// The colour of a card: a step off the ground it lies on.
pub fn card_color(look: &Look) -> u32 {
    if look.contrast { look.content } else { look.chrome }
}

pub fn paint_cards(dc: HDC, window: HWND) {
    let look = look();
    let thin = px(1).max(1);
    CARDS.with_borrow(|c| {
        let Some(c) = c.get(&(window as isize)) else {
            return;
        };
        for r in &c.cards {
            round(dc, r, px(8), Some(card_color(&look)), Some((look.line, thin)));
        }
        for r in &c.rules {
            fill(dc, r, look.line);
        }
    });
}

fn on_card(window: HWND, child: HWND) -> bool {
    let r = theme::place_of(child);
    let (x, y) = ((r.left + r.right) / 2, (r.top + r.bottom) / 2);
    CARDS.with_borrow(|c| {
        c.get(&(window as isize)).is_some_and(|c| {
            c.cards
                .iter()
                .any(|r| x >= r.left && x < r.right && y >= r.top && y < r.bottom)
        })
    })
}

/// The ground behind a control of `window`.
fn ground(window: HWND, child: HWND) -> u32 {
    let look = look();
    if on_card(window, child) {
        card_color(&look)
    } else {
        // White in a dialog, the darker ground on a page of the window.
        theme::parent_ground(window)
    }
}

/// Give a dialog these pictures, after [`theme::dress`].
pub fn dress(dialog: HWND) {
    // SAFETY: a dialog of this thread; the subclass removes itself when it goes. It is set
    // after the one of `theme`, so it sees the messages first.
    unsafe { SetWindowSubclass(dialog, Some(dialog_parts), DIALOG, 0) };
}

unsafe extern "system" fn dialog_parts(
    dialog: HWND,
    msg: u32,
    wp: WPARAM,
    lp: LPARAM,
    id: usize,
    _: usize,
) -> LRESULT {
    // SAFETY: the arguments of this very call; painting uses the given context.
    unsafe {
        if let Some(done) = message(dialog, msg, wp, lp) {
            return done;
        }
        match msg {
            WM_ERASEBKGND => {
                let mut r = RECT::default();
                GetClientRect(dialog, &mut r);
                let buffer = Buffer::new(wp as HDC, &r);
                fill(buffer.dc, &r, look().content);
                paint_cards(buffer.dc, dialog);
                theme::draw_frames(buffer.dc, dialog);
                return 1;
            }
            WM_NCDESTROY => {
                set_cards(dialog, Cards::default());
                RemoveWindowSubclass(dialog, Some(dialog_parts), id);
            }
            _ => {}
        }
        DefSubclassProc(dialog, msg, wp, lp)
    }
}

/// What a window with these controls does for them. `None`: not for us.
///
/// # Safety
/// Called from the window procedure of `window` with the arguments it got.
pub unsafe fn message(window: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> Option<LRESULT> {
    match msg {
        WM_DRAWITEM => {
            // SAFETY: Windows passes a valid structure for the length of this message.
            let item = unsafe { &*(lp as *const DRAWITEMSTRUCT) };
            (item.CtlType == ODT_COMBOBOX).then(|| {
                draw_choice(item);
                1
            })
        }
        WM_NOTIFY => {
            // SAFETY: Windows passes a valid header; NM_CUSTOMDRAW comes with an NMCUSTOMDRAW.
            unsafe {
                let header = &*(lp as *const NMHDR);
                if header.code != NM_CUSTOMDRAW {
                    return None;
                }
                let kind = kind(header.hwndFrom)?;
                let item = &*(lp as *const NMCUSTOMDRAW);
                if item.dwDrawStage != CDDS_PREPAINT && item.dwDrawStage != CDDS_PREERASE {
                    return Some(CDRF_DODEFAULT as LRESULT);
                }
                let behind = ground(window, header.hwndFrom);
                match kind {
                    Kind::Switch => draw_switch(item, behind),
                    Kind::FirstSegment | Kind::Segment | Kind::LastSegment => {
                        draw_segment(item, kind, behind);
                    }
                    Kind::Slider => draw_slider(item, behind),
                    Kind::IconTile => draw_tile_button(item, behind),
                }
                Some(CDRF_SKIPDEFAULT as LRESULT)
            }
        }
        WM_CTLCOLORSTATIC | WM_CTLCOLORBTN if on_card(window, lp as HWND) => {
            // The text colour as everywhere; only the ground is that of the card.
            // SAFETY: the arguments of this message; the context came with it.
            unsafe {
                let brush = theme::message(window, msg, wp, lp)?;
                let back = draw::colorref(card_color(&look()));
                SetBkColor(wp as HDC, back);
                SetDCBrushColor(wp as HDC, back);
                Some(brush)
            }
        }
        _ => None,
    }
}

/// Whether the control has the focus and the keyboard's marks are shown.
fn focused(window: HWND) -> bool {
    // SAFETY: plain queries of a control of this thread.
    unsafe {
        GetFocus() == window && SendMessageW(window, WM_QUERYUISTATE, 0, 0) as u32 & UISF_HIDEFOCUS == 0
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

/// The size of a switch.
pub const SWITCH: (i32, i32) = (40, 20);

fn checked(button: HWND) -> bool {
    // SAFETY: a plain query of a button.
    unsafe { SendMessageW(button, BM_GETCHECK, 0, 0) == 1 }
}

fn draw_switch(item: &NMCUSTOMDRAW, behind: u32) {
    let (button, r) = (item.hdr.hwndFrom, item.rc);
    let look = look();
    let has = |flag: u32| item.uItemState & flag != 0;
    let (off, over) = (has(CDIS_DISABLED), has(CDIS_HOT));
    let buffer = Buffer::new(item.hdc, &r);
    let dc = buffer.dc;
    fill(dc, &r, behind);
    let (w, h) = (px(SWITCH.0), px(SWITCH.1));
    let text = text_of(button);
    // A switch with no room for words shows none; they are still its name.
    let room = r.right - r.left - w - px(16);
    let text = if room > 0 { text } else { Vec::new() };
    let size = draw::measure(&text, Face::Body, Some(room), DT_NOPREFIX);
    let top = r.top + ((r.bottom - r.top - size.cy) / 2).max(0);
    let words = rect(r.left, top, room, r.bottom - top);
    let color = if off { look.disabled } else { look.text };
    draw::units(dc, &text, &words, Face::Body, color, DT_WORDBREAK | DT_NOPREFIX);
    // Beside the first line.
    let line = theme::line_height(Face::Body);
    let middle = if size.cy > line * 3 / 2 {
        top + line / 2
    } else {
        top + size.cy / 2
    };
    let track = rect(r.right - w - px(3), (middle - h / 2).max(r.top + px(1)), w, h);
    let on = checked(button);
    let thin = px(1).max(1);
    let (area, edge, knob) = match (on, off) {
        (true, false) => {
            let fill = if over { look.accent_hover } else { look.accent };
            (fill, fill, look.on_accent)
        }
        (true, true) => (look.disabled, look.disabled, look.field),
        (false, false) => (if over { look.hover } else { look.field }, look.quiet, look.quiet),
        (false, true) => (behind, look.disabled, look.disabled),
    };
    round(dc, &track, h / 2, Some(area), Some((edge, thin)));
    let d = if over && !off { px(14) } else { px(12) };
    let inner = (h - d) / 2;
    let x = if on {
        track.right - inner - d
    } else {
        track.left + inner
    };
    draw::dot(dc, &rect(x, track.top + inner, d, d), knob);
    if focused(button) {
        let ring = inset(&track, -px(3), -px(3));
        let ring = RECT {
            right: ring.right.min(r.right),
            ..ring
        };
        round(
            dc,
            &ring,
            (ring.bottom - ring.top) / 2,
            None,
            Some((look.text, thin)),
        );
    }
}

fn draw_segment(item: &NMCUSTOMDRAW, place: Kind, behind: u32) {
    let (button, r) = (item.hdr.hwndFrom, item.rc);
    let look = look();
    let over = item.uItemState & CDIS_HOT != 0;
    let on = checked(button);
    let buffer = Buffer::new(item.hdc, &r);
    let dc = buffer.dc;
    fill(dc, &r, behind);
    let radius = px(6);
    let thin = px(1).max(1);
    // The sides that join their neighbour reach past the control, which cuts them off.
    let track = RECT {
        left: if place == Kind::FirstSegment {
            r.left
        } else {
            r.left - 2 * radius
        },
        right: if place == Kind::LastSegment {
            r.right
        } else {
            r.right + 2 * radius
        },
        ..r
    };
    let area = if look.contrast {
        look.button
    } else {
        card_color(&look)
    };
    round(dc, &track, radius, Some(area), Some((look.field_line, thin)));
    if on {
        let pill = inset(&r, px(3), px(3));
        round(dc, &pill, px(4), Some(look.accent), None);
    } else if over {
        round(dc, &inset(&r, px(3), px(3)), px(4), Some(look.hover), None);
    }
    let color = if on { look.on_accent } else { look.text };
    draw::units(
        dc,
        &text_of(button),
        &r,
        if on { Face::Strong } else { Face::Body },
        color,
        DT_SINGLELINE | DT_VCENTER | DT_CENTER | DT_NOPREFIX,
    );
    if focused(button) {
        let color = if on { look.on_accent } else { look.text };
        round(dc, &inset(&r, px(4), px(4)), px(4), None, Some((color, thin)));
    }
}

fn draw_slider(item: &NMCUSTOMDRAW, behind: u32) {
    let bar = item.hdr.hwndFrom;
    let look = look();
    let mut r = RECT::default();
    let mut thumb = RECT::default();
    // SAFETY: plain queries of a track bar of this thread.
    unsafe {
        GetClientRect(bar, &mut r);
        SendMessageW(bar, TBM_GETTHUMBRECT, 0, (&raw mut thumb) as isize);
    }
    let buffer = Buffer::new(item.hdc, &r);
    let dc = buffer.dc;
    fill(dc, &r, behind);
    let middle = (r.top + r.bottom) / 2;
    let x = (thumb.left + thumb.right) / 2;
    let side = px(20);
    let half = side / 2;
    let track = rect(r.left + half, middle - px(2), r.right - r.left - side, px(4));
    round(dc, &track, px(2), Some(look.field_line), None);
    let done = RECT {
        right: x.clamp(track.left, track.right),
        ..track
    };
    round(dc, &done, px(2), Some(look.accent), None);
    let knob = rect(
        x.clamp(r.left + half, r.right - half) - half,
        middle - half,
        side,
        side,
    );
    round(
        dc,
        &knob,
        half,
        Some(look.button),
        Some((look.field_line, px(1).max(1))),
    );
    draw::dot(dc, &draw::centred(&knob, px(10)), look.accent);
    if focused(bar) {
        round(dc, &knob, half, None, Some((look.text, px(2).max(1))));
    }
}

fn draw_tile_button(item: &NMCUSTOMDRAW, behind: u32) {
    let (button, r) = (item.hdr.hwndFrom, item.rc);
    let look = look();
    let has = |flag: u32| item.uItemState & flag != 0;
    let buffer = Buffer::new(item.hdc, &r);
    let dc = buffer.dc;
    fill(dc, &r, behind);
    let area = if has(CDIS_SELECTED) {
        look.button_down
    } else if has(CDIS_HOT) {
        look.button_hover
    } else {
        look.button
    };
    let mut radius = px(6);
    TILES.with_borrow(|t| match t.get(&(button as isize)) {
        Some(Tile::Letter(title)) => {
            draw::tile(dc, &r, title, &draw::Mark::Letter, look.dark);
            // The corners of the tile itself.
            radius = (r.bottom - r.top) * 22 / 100;
        }
        other => {
            round(dc, &r, radius, Some(area), Some((look.field_line, px(1).max(1))));
            match other {
                Some(Tile::Picture(picture)) => icon_in(dc, &r, ' ', Some(picture), look.accent),
                Some(Tile::Sign(glyph)) => icon_in(dc, &r, *glyph, None, look.accent),
                _ => {}
            }
        }
    });
    let over = has(CDIS_HOT);
    if focused(button) {
        round(dc, &r, radius, None, Some((look.text, px(2).max(1))));
    } else if over {
        round(dc, &r, radius, None, Some((look.accent, px(1).max(1))));
    }
}

/// An entry's icon in the middle of `r`: its picture, or else the sign.
pub fn icon_in(dc: HDC, r: &RECT, glyph: char, picture: Option<&Picture>, color: u32) {
    match picture {
        Some(picture) => picture.draw(dc, &draw::centred(r, px(22)), px(3)),
        None => draw::icon(dc, glyph, r, Face::Sign(px(20)), color),
    }
}

// ------------------------------------------------------------------ the drop-down list

/// Draw the closed face of a drop-down list, and its lines when it was made to be drawn
/// (`CBS_OWNERDRAWFIXED`, see [`draw_choice`]).
pub fn dropdown(combo: HWND) {
    // SAFETY: a combo box of this thread; the subclass removes itself with it.
    unsafe {
        SetWindowSubclass(combo, Some(closed_face), PAINT, 0);
        SendMessageW(combo, CB_SETITEMHEIGHT, usize::MAX, px(28) as isize);
        SendMessageW(combo, CB_SETITEMHEIGHT, 0, px(30) as isize);
    }
}

unsafe extern "system" fn closed_face(
    window: HWND,
    msg: u32,
    wp: WPARAM,
    lp: LPARAM,
    id: usize,
    _: usize,
) -> LRESULT {
    // SAFETY: the arguments of this very call; a paint between BeginPaint and EndPaint.
    unsafe {
        match msg {
            WM_ERASEBKGND => return 1,
            WM_NCPAINT => return 0,
            WM_PAINT => {
                let mut paint = PAINTSTRUCT::default();
                let dc = BeginPaint(window, &mut paint);
                draw_closed(window, if wp == 0 { dc } else { wp as HDC });
                EndPaint(window, &paint);
                return 0;
            }
            WM_NCDESTROY => {
                RemoveWindowSubclass(window, Some(closed_face), id);
            }
            _ => {}
        }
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
                | WM_MOUSEWHEEL
                | WM_MOUSEMOVE
                | WM_MOUSELEAVE
                | WM_ENABLE
                | CB_SETCURSEL
                | CB_SHOWDROPDOWN
        ) {
            InvalidateRect(window, null(), 0);
        }
        result
    }
}

fn draw_closed(combo: HWND, to: HDC) {
    let look = look();
    let mut r = RECT::default();
    // SAFETY: plain queries of a combo box of this thread.
    let (on, chosen) = unsafe {
        GetClientRect(combo, &mut r);
        (
            windows_sys::Win32::UI::Input::KeyboardAndMouse::IsWindowEnabled(combo) != 0,
            SendMessageW(combo, CB_GETCURSEL, 0, 0),
        )
    };
    // SAFETY: the parent of a control of this thread.
    let parent = unsafe { GetParent(combo) };
    let behind = if super_class(parent) {
        ground(parent, combo)
    } else {
        look.chrome
    };
    let buffer = Buffer::new(to, &r);
    let dc = buffer.dc;
    fill(dc, &r, behind);
    let thin = px(1).max(1);
    let line = if focused(combo) {
        (look.accent, px(2).max(1))
    } else {
        (look.field_line, thin)
    };
    round(dc, &r, px(5), Some(look.button), Some(line));
    let color = if on { look.text } else { look.disabled };
    let text = item_text(combo, chosen);
    let words = RECT {
        // The narrowest list, the slot of the hardware key, still shows its words.
        left: r.left + px(10),
        right: r.right - px(24),
        ..r
    };
    draw::units(
        dc,
        &text,
        &words,
        Face::Body,
        color,
        DT_SINGLELINE | DT_VCENTER | DT_NOPREFIX | DT_END_ELLIPSIS,
    );
    let sign = rect(r.right - px(22), r.top, px(16), r.bottom - r.top);
    draw::icon(dc, CHEVRON, &sign, Face::SmallIcon, look.quiet);
}

/// A dialog, whose ground is the content.
fn super_class(window: HWND) -> bool {
    let mut class = [0u16; 8];
    // SAFETY: a query with the size of the buffer.
    let n = unsafe { GetClassNameW(window, class.as_mut_ptr(), class.len() as i32) };
    class.get(..n.max(0) as usize) == Some(&[0x23, 0x33, 0x32, 0x37, 0x37, 0x30][..])
}

fn item_text(combo: HWND, at: isize) -> Vec<u16> {
    if at < 0 {
        return Vec::new();
    }
    // SAFETY: the length asked for first, plus the NUL.
    unsafe {
        let n = SendMessageW(combo, CB_GETLBTEXTLEN, at as usize, 0).max(0) as usize;
        let mut text = vec![0u16; n + 1];
        SendMessageW(combo, CB_GETLBTEXT, at as usize, text.as_mut_ptr() as isize);
        text.truncate(n);
        text
    }
}

/// One line of an open drop-down list, for its `WM_DRAWITEM`.
pub fn draw_choice(item: &DRAWITEMSTRUCT) {
    let look = look();
    let buffer = Buffer::new(item.hDC, &item.rcItem);
    let dc = buffer.dc;
    fill(dc, &item.rcItem, look.field);
    if item.itemID == u32::MAX {
        return;
    }
    let chosen = item.itemState & ODS_SELECTED != 0;
    if chosen {
        let back = inset(&item.rcItem, px(4), px(1));
        round(dc, &back, px(4), Some(look.chosen), None);
    }
    let words = inset(&item.rcItem, px(12), 0);
    draw::units(
        dc,
        &item_text(item.hwndItem, item.itemID as isize),
        &words,
        Face::Body,
        if chosen { look.on_chosen } else { look.text },
        DT_SINGLELINE | DT_VCENTER | DT_NOPREFIX | DT_END_ELLIPSIS,
    );
}

// ------------------------------------------------------------------ a shown password

/// The colours of letters, digits and symbols in a shown password, on a field.
pub fn password_colors(look: &Look) -> (u32, u32, u32) {
    if look.contrast {
        (look.text, look.text, look.text)
    } else if look.dark {
        (look.text, 0x8AC4FF, 0xFFB07A)
    } else {
        (look.text, 0x0B57B0, 0xA4380A)
    }
}

/// Draw this read-only box as a shown password: large, broken into lines, digits and symbols
/// in colours of their own. The text stays where it was, in the control.
pub fn password_box(edit: HWND) {
    // SAFETY: an edit control of this thread; the subclass removes itself with it.
    unsafe { SetWindowSubclass(edit, Some(shown_password), PAINT, 0) };
}

unsafe extern "system" fn shown_password(
    window: HWND,
    msg: u32,
    wp: WPARAM,
    lp: LPARAM,
    id: usize,
    _: usize,
) -> LRESULT {
    // SAFETY: the arguments of this very call; a paint between BeginPaint and EndPaint.
    unsafe {
        match msg {
            WM_ERASEBKGND => return 1,
            WM_PAINT => {
                let mut paint = PAINTSTRUCT::default();
                let dc = BeginPaint(window, &mut paint);
                draw_password(window, dc);
                EndPaint(window, &paint);
                return 0;
            }
            // Windows would draw a selection over our picture; the whole of it is what is copied.
            WM_LBUTTONDOWN | WM_LBUTTONDBLCLK => {
                SetFocus(window);
                return 0;
            }
            WM_MOUSEMOVE => return 0,
            WM_NCDESTROY => {
                RemoveWindowSubclass(window, Some(shown_password), id);
            }
            _ => {}
        }
        let result = DefSubclassProc(window, msg, wp, lp);
        if msg == WM_SETFOCUS {
            // Selected, so that Copy in its menu is offered.
            DefSubclassProc(window, EM_SETSEL, 0, -1);
            HideCaret(window);
        }
        if matches!(
            msg,
            WM_SETFOCUS | WM_KILLFOCUS | WM_SETTEXT | WM_KEYDOWN | WM_KEYUP | EM_SETSEL | WM_LBUTTONUP
        ) {
            InvalidateRect(window, null(), 0);
        }
        result
    }
}

fn draw_password(edit: HWND, to: HDC) {
    let look = look();
    let mut r = RECT::default();
    // SAFETY: plain queries of an edit control of this thread; the text goes into buffers
    // that are wiped.
    let text = unsafe {
        GetClientRect(edit, &mut r);
        let n = GetWindowTextLengthW(edit).max(0) as usize;
        let mut units = Zeroizing::new(vec![0u16; n + 1]);
        let got = GetWindowTextW(edit, units.as_mut_ptr(), units.len() as i32).max(0) as usize;
        let mut text = Zeroizing::new(String::with_capacity(got * 3));
        text.extend(char::decode_utf16(units.iter().take(got).copied()).map(|c| c.unwrap_or('\u{FFFD}')));
        text
    };
    let buffer = Buffer::new(to, &r);
    let dc = buffer.dc;
    let thin = px(1).max(1);
    fill(dc, &r, look.content);
    let line = if focused(edit) {
        (look.accent, px(2).max(1))
    } else {
        (look.field_line, thin)
    };
    round(dc, &r, px(8), Some(look.field), Some(line));
    let area = inset(&r, px(14), px(10));
    let face = Face::MonoLarge;
    let wide_char = draw::measure(&[0x30], face, None, DT_NOPREFIX);
    let columns = ((area.right - area.left) / wide_char.cx.max(1)).max(1) as usize;
    let row = wide_char.cy + px(2);
    let rows = ((area.bottom - area.top) / row.max(1)).max(1) as usize;
    let count = text.chars().count();
    let cut = count > columns * rows;
    let limit = if cut { columns * rows - 1 } else { count };
    // Few lines sit in the middle.
    let used = limit.div_ceil(columns).clamp(1, rows) as i32;
    let top = area.top + (area.bottom - area.top - used * row) / 2;
    let (letter, digit, symbol) = password_colors(&look);
    let (mut at, mut x) = (0usize, area.left);
    let mut piece = Zeroizing::new(Vec::<u16>::with_capacity(columns * 2));
    for (kind, range) in runs(&text) {
        let color = match kind {
            CharKind::Letter => letter,
            CharKind::Digit => digit,
            CharKind::Symbol => symbol,
        };
        let mut chars = text.get(range).unwrap_or("").chars();
        while at < limit {
            // As much of this run as the line still takes.
            piece.zeroize();
            let mut unit = [0u16; 2];
            for c in chars.by_ref().take((columns - at % columns).min(limit - at)) {
                piece.extend_from_slice(c.encode_utf16(&mut unit));
                at += 1;
            }
            if piece.is_empty() {
                break;
            }
            let wide = draw::measure(&piece, face, None, DT_NOPREFIX).cx;
            let y = top + ((at - 1) / columns) as i32 * row;
            let spot = rect(x, y, wide + px(8), row);
            draw::units(
                dc,
                &piece,
                &spot,
                face,
                color,
                DT_SINGLELINE | DT_NOPREFIX | DT_NOCLIP,
            );
            x = if at % columns == 0 { area.left } else { x + wide };
        }
    }
    if cut {
        let y = top + (used - 1) * row;
        let spot = rect(x, y, wide_char.cx * 2, row);
        draw::line(dc, "…", &spot, face, look.quiet, 0);
    }
}

// ------------------------------------------------------------------ the strength of a password

/// Draw this line of text as a strength bar with its words. The window's text stays the whole
/// sentence, which is what a screen reader says. `level` is 0 (very weak) to 4, `None` when
/// there is nothing to rate and the text is a problem.
pub fn strength(label: HWND, level: Option<u8>) {
    let data = level.map_or(0, |l| usize::from(l) + 1);
    // SAFETY: a static control of this thread; the subclass removes itself with it.
    unsafe {
        SetWindowSubclass(label, Some(strength_bar), PAINT, data);
        InvalidateRect(label, null(), 0);
    }
}

unsafe extern "system" fn strength_bar(
    window: HWND,
    msg: u32,
    wp: WPARAM,
    lp: LPARAM,
    id: usize,
    data: usize,
) -> LRESULT {
    // SAFETY: the arguments of this very call; a paint between BeginPaint and EndPaint.
    unsafe {
        match msg {
            WM_ERASEBKGND => return 1,
            WM_PAINT => {
                let mut paint = PAINTSTRUCT::default();
                let dc = BeginPaint(window, &mut paint);
                draw_strength(window, dc, data.checked_sub(1));
                EndPaint(window, &paint);
                return 0;
            }
            WM_NCDESTROY => {
                RemoveWindowSubclass(window, Some(strength_bar), id);
            }
            _ => {}
        }
        let result = DefSubclassProc(window, msg, wp, lp);
        // A static draws a new text at once, past WM_PAINT.
        if msg == WM_SETTEXT {
            InvalidateRect(window, null(), 0);
        }
        result
    }
}

fn draw_strength(label: HWND, to: HDC, level: Option<usize>) {
    let look = look();
    let mut r = RECT::default();
    // SAFETY: a plain query.
    unsafe { GetClientRect(label, &mut r) };
    let buffer = Buffer::new(to, &r);
    let dc = buffer.dc;
    // SAFETY: the parent of a control of this thread.
    let parent = unsafe { GetParent(label) };
    fill(dc, &r, ground(parent, label));
    let text = String::from_utf16_lossy(&text_of(label));
    let mut words = r;
    let mut color = look.danger;
    // The empty track says where the rating will be.
    let below = r.bottom - r.top >= px(30);
    let wide = (r.right - r.left) * if below { 5 } else { 2 } / 5;
    let middle = if below {
        r.top + px(6)
    } else {
        (r.top + r.bottom) / 2
    };
    let track = rect(r.left, middle - px(3), wide, px(6));
    if look.contrast {
        // One colour for lines and levels: what is off is an outline.
        round(dc, &track, px(3), None, Some((look.line, px(1).max(1))));
    } else {
        round(dc, &track, px(3), Some(look.line), None);
    }
    if let Some(level) = level {
        let filled = match level {
            0 | 1 => look.danger,
            2 => look.fair,
            _ => look.good,
        };
        let done = RECT {
            right: track.left + wide * (level.min(4) as i32 + 1) / 5,
            ..track
        };
        round(dc, &done, px(3), Some(filled), None);
        if below {
            words.top = track.bottom + px(3);
        } else {
            words.left = track.right + px(12);
        }
        color = look.quiet;
    }
    let shown = text.strip_prefix("Strength: ").unwrap_or(&text);
    let mut first = shown.chars();
    let shown: String = first
        .next()
        .map(|c| c.to_uppercase().chain(first).collect())
        .unwrap_or_default();
    draw::line(dc, &shown, &words, Face::Small, color, 0);
}

/// Give a track bar its range and place.
pub fn set_range(bar: HWND, low: u32, high: u32) {
    // SAFETY: messages to a track bar of this thread.
    unsafe {
        SendMessageW(bar, TBM_SETRANGEMIN, 0, low as isize);
        SendMessageW(bar, TBM_SETRANGEMAX, 1, high as isize);
        SendMessageW(bar, TBM_SETPAGESIZE, 0, 4);
    }
}

pub fn set_position(bar: HWND, at: u32) {
    // SAFETY: a message to a track bar of this thread.
    unsafe {
        SendMessageW(bar, TBM_SETPOS, 1, at as isize);
        InvalidateRect(bar, null(), 0);
    };
}

pub fn position(bar: HWND) -> u32 {
    // SAFETY: a message to a track bar of this thread.
    unsafe { SendMessageW(bar, WM_USER, 0, 0).max(0) as u32 } // TBM_GETPOS
}

/// Register the class of the track bar, once per process in effect.
pub fn init() {
    // SAFETY: a structure whose size is set.
    unsafe {
        InitCommonControlsEx(&INITCOMMONCONTROLSEX {
            dwSize: size_of::<INITCOMMONCONTROLSEX>() as u32,
            dwICC: ICC_BAR_CLASSES | ICC_LISTVIEW_CLASSES,
        })
    };
}

/// The class name of a track bar, for a dialog template.
pub const TRACKBAR: &str = "msctls_trackbar32";

#[cfg(test)]
mod tests {
    use super::*;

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

    #[test]
    fn password_colours_can_be_read_in_both_modes() {
        let contrast = |a: u32, b: u32| {
            let (a, b) = (light(a), light(b));
            (a.max(b) + 0.05) / (a.min(b) + 0.05)
        };
        for dark in [false, true] {
            if dark {
                theme::pretend_dark();
            }
            let look = look();
            let (letter, digit, symbol) = password_colors(&look);
            for color in [letter, digit, symbol] {
                assert!(
                    contrast(color, look.field) >= 4.5,
                    "{color:06x} on {:06x}",
                    look.field
                );
            }
        }
    }
}
