//! The thin scroll bar of the lists of the main window. Windows' own has a grey gutter beside
//! the list, so these lists have none: their lines draw a thumb over their right edge, and the
//! wheel and the mouse on it are handled here. The keyboard scrolls a list by itself.
use super::{
    draw::{self, rect},
    theme::{self, look, px},
};
use std::cell::Cell;
use windows_sys::Win32::{
    Foundation::*,
    Graphics::Gdi::*,
    UI::{
        Controls::WM_MOUSELEAVE,
        Input::KeyboardAndMouse::{ReleaseCapture, SetCapture},
        WindowsAndMessaging::*,
    },
};

/// The strip at the right edge in which the mouse takes hold of the thumb, and the shortest thumb.
const STRIP: i32 = 12;
const SHORTEST: i32 = 32;
/// Lines for one notch of the wheel.
const NOTCH: i32 = 3;

/// The part of a list that is on screen, in pixels.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Span {
    pub view: i32,
    pub total: i32,
    pub offset: i32,
}

impl Span {
    /// The top and the length of the thumb; `None` while everything fits.
    pub fn thumb(self, shortest: i32) -> Option<(i32, i32)> {
        if self.total <= self.view || self.view <= 0 {
            return None;
        }
        let of = |a: i32, b: i32, c: i32| (i64::from(a) * i64::from(b) / i64::from(c.max(1))) as i32;
        let length = of(self.view, self.view, self.total).clamp(shortest.min(self.view), self.view);
        let room = self.view - length;
        let top = of(self.offset, room, self.total - self.view).clamp(0, room);
        Some((top, length))
    }

    /// How far to scroll so that the top of the thumb is at `top`.
    pub fn offset_at(self, top: i32, shortest: i32) -> i32 {
        let Some((_, length)) = self.thumb(shortest) else {
            return 0;
        };
        let room = (self.view - length).max(1);
        (i64::from(top.clamp(0, room)) * i64::from(self.total - self.view) / i64::from(room)) as i32
    }
}

thread_local! {
    /// The list whose thumb is held, and where on the thumb.
    static HELD: Cell<Option<(isize, i32)>> = const { Cell::new(None) };
    /// The list with the mouse on its thumb.
    static OVER: Cell<isize> = const { Cell::new(0) };
    /// The part of a notch that a fine wheel has turned.
    static TURNED: Cell<i32> = const { Cell::new(0) };
}

fn send(list: HWND, msg: u32, wp: usize, lp: isize) -> isize {
    // SAFETY: a list of this thread.
    unsafe { SendMessageW(list, msg, wp, lp) }
}

fn height_of(list: HWND, line: isize) -> i32 {
    send(list, LB_GETITEMHEIGHT, line as usize, 0).max(0) as i32
}

fn client(list: HWND) -> RECT {
    let mut r = RECT::default();
    // SAFETY: a plain query.
    unsafe { GetClientRect(list, &mut r) };
    r
}

/// The height of every line when they are all the same.
fn fixed(list: HWND) -> Option<i32> {
    // SAFETY: a plain query.
    let style = unsafe { GetWindowLongPtrW(list, GWL_STYLE) } as u32;
    (style & LBS_OWNERDRAWFIXED as u32 != 0).then(|| height_of(list, 0))
}

fn span(list: HWND) -> Span {
    let view = client(list).bottom;
    let count = send(list, LB_GETCOUNT, 0, 0).max(0);
    let top = send(list, LB_GETTOPINDEX, 0, 0).clamp(0, count);
    let (total, offset) = match fixed(list) {
        Some(height) => (height * count as i32, height * top as i32),
        None => (0..count).fold((0, 0), |(total, offset), line| {
            let height = height_of(list, line);
            (total + height, offset + if line < top { height } else { 0 })
        }),
    };
    Span { view, total, offset }
}

/// The last line that can be first on screen.
fn last_top(list: HWND) -> isize {
    let view = client(list).bottom;
    let count = send(list, LB_GETCOUNT, 0, 0).max(0);
    let mut below = 0;
    for line in (0..count).rev() {
        below += height_of(list, line);
        if below > view {
            return (line + 1).min(count - 1);
        }
    }
    0
}

fn scroll_to(list: HWND, line: isize) {
    let line = line.clamp(0, last_top(list));
    if send(list, LB_GETTOPINDEX, 0, 0) != line {
        send(list, LB_SETTOPINDEX, line as usize, 0);
        redraw(list);
    }
}

/// The first line on screen when the list is scrolled by `offset` pixels.
fn line_from(list: HWND, offset: i32) -> isize {
    if let Some(height) = fixed(list) {
        return ((offset + height / 2) / height.max(1)) as isize;
    }
    let count = send(list, LB_GETCOUNT, 0, 0).max(0);
    let mut above = 0;
    (0..count)
        .find(|line| {
            let height = height_of(list, *line);
            above += height;
            above - height / 2 > offset
        })
        .unwrap_or(count)
}

fn redraw(list: HWND) {
    // SAFETY: a list of this thread.
    unsafe { InvalidateRect(list, std::ptr::null(), 0) };
}

/// The strip under the last line where the thumb runs, of a list `client` whose lines end at
/// `end`; `None` while they reach the bottom.
fn rest(client: RECT, end: i32, strip: i32) -> Option<RECT> {
    (end < client.bottom).then(|| RECT {
        left: client.right - strip,
        top: end.max(client.top),
        ..client
    })
}

/// Where the last line of `list` ends, in its client pixels.
fn end_of_lines(list: HWND) -> i32 {
    let count = send(list, LB_GETCOUNT, 0, 0);
    let mut last = RECT::default();
    if count <= 0 || send(list, LB_GETITEMRECT, count as usize - 1, (&raw mut last) as isize) < 0 {
        return 0;
    }
    last.bottom
}

/// Draw the thumb of `list` into a picture that has its coordinates.
pub fn paint(list: HWND, dc: HDC) {
    let Some((top, length)) = span(list).thumb(px(SHORTEST)) else {
        return;
    };
    let held = HELD.get().is_some_and(|(of, _)| of == list as isize);
    let hot = held || OVER.get() == list as isize;
    let look = look();
    let width = px(if hot { 6 } else { 3 }).max(2);
    let color = match (look.contrast, hot) {
        (true, _) => look.text,
        (_, true) => look.quiet,
        _ => look.field_line,
    };
    let at = rect(
        client(list).right - width - px(2),
        top + px(2),
        width,
        length - px(4),
    );
    draw::round(dc, &at, width / 2, Some(color), None);
}

/// Every message of a list comes through here; `default` is what the list would do with it.
///
/// # Safety
/// Called from a subclass procedure of `list` with the arguments it got.
pub unsafe fn handle(
    list: HWND,
    msg: u32,
    wp: WPARAM,
    lp: LPARAM,
    default: impl FnOnce() -> LRESULT,
) -> LRESULT {
    let me = list as isize;
    let (x, y) = (lp as i16 as i32, (lp >> 16) as i16 as i32);
    let held = HELD.get().filter(|(of, _)| *of == me).map(|(_, grab)| grab);
    let in_strip = || x >= client(list).right - px(STRIP) && span(list).thumb(px(SHORTEST)).is_some();
    let over = |on: bool| {
        if (OVER.get() == me) != on {
            OVER.set(if on { me } else { 0 });
            redraw(list);
        }
    };
    match msg {
        WM_MOUSEWHEEL => {
            let turned = TURNED.get() + i32::from((wp >> 16) as i16);
            let lines = turned * NOTCH / WHEEL_DELTA as i32;
            TURNED.set(turned - lines * WHEEL_DELTA as i32 / NOTCH);
            if lines != 0 {
                scroll_to(list, send(list, LB_GETTOPINDEX, 0, 0) - lines as isize);
            }
            return 0;
        }
        WM_LBUTTONDOWN | WM_LBUTTONDBLCLK if in_strip() => {
            let now = span(list);
            let (top, length) = now.thumb(px(SHORTEST)).unwrap_or((0, 0));
            if y >= top && y < top + length {
                HELD.set(Some((me, y - top)));
                // SAFETY: released when the button comes up.
                unsafe { SetCapture(list) };
                redraw(list);
            } else {
                let page = if y < top { -now.view } else { now.view };
                scroll_to(list, line_from(list, (now.offset + page).max(0)));
            }
            return 0;
        }
        WM_MOUSEMOVE => {
            if let Some(grab) = held {
                let offset = span(list).offset_at(y - grab, px(SHORTEST));
                scroll_to(list, line_from(list, offset));
                return 0;
            }
            over(in_strip());
        }
        WM_LBUTTONUP if held.is_some() => {
            HELD.set(None);
            // SAFETY: the capture taken above.
            unsafe { ReleaseCapture() };
            redraw(list);
            return 0;
        }
        WM_CAPTURECHANGED if held.is_some() => HELD.set(None),
        WM_MOUSELEAVE => over(false),
        _ => {}
    }
    // Lines that only move would take the thumb with them. Only these can scroll: asking after
    // every message would ask again for the asking.
    let moves = matches!(
        msg,
        WM_KEYDOWN
            | WM_CHAR
            | WM_VSCROLL
            | WM_SIZE
            | WM_TIMER
            | WM_LBUTTONDOWN
            | WM_MOUSEMOVE
            | LB_SETCURSEL
            | LB_SETTOPINDEX
    );
    let before = moves.then(|| send(list, LB_GETTOPINDEX, 0, 0));
    let result = default();
    if before.is_some_and(|before| send(list, LB_GETTOPINDEX, 0, 0) != before) {
        redraw(list);
    } else if msg == WM_PAINT && wp == 0 {
        // The part below the last line is nobody else's: no line draws over the thumb of
        // before there, so it is wiped first.
        // SAFETY: a context of this list, given back at once.
        unsafe {
            let dc = GetDC(list);
            if let Some(rest) = rest(client(list), end_of_lines(list), px(STRIP)) {
                draw::fill(dc, &rest, theme::ground_of(list));
            }
            paint(list, dc);
            ReleaseDC(list, dc);
        }
    }
    result
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_room_under_the_last_line_is_wiped_where_the_thumb_runs() {
        let client = rect(0, 0, 228, 618);
        let below = rest(client, 605, 12);
        assert_eq!(
            below.map(|r| (r.left, r.top, r.right, r.bottom)),
            Some((216, 605, 228, 618))
        );
        // Lines that reach the bottom, or past it, leave nothing.
        assert!(rest(client, 618, 12).is_none() && rest(client, 700, 12).is_none());
        // An empty list is wiped whole.
        assert_eq!(rest(client, -20, 12).map(|r| r.top), Some(0));
    }

    #[test]
    fn the_thumb_follows_the_list() {
        let span = |offset| Span {
            view: 500,
            total: 2000,
            offset,
        };
        assert_eq!(span(0).thumb(32), Some((0, 125)));
        assert_eq!(span(1500).thumb(32), Some((375, 125)));
        assert_eq!(span(9999).thumb(32), Some((375, 125)));
        assert_eq!(span(0).offset_at(375, 32), 1500);
        assert_eq!(span(0).offset_at(-5, 32), 0);
        let long = Span {
            view: 500,
            total: 1_000_000,
            offset: 0,
        };
        assert_eq!(long.thumb(32), Some((0, 32)));
        let short = Span {
            view: 500,
            total: 500,
            offset: 0,
        };
        assert_eq!(short.thumb(32), None);
        assert_eq!(short.offset_at(100, 32), 0);
    }
}
