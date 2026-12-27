//! What a window shows besides its plain controls: the lines of its lists, the head of the
//! details, the ground of its pages. The window procedure draws from here while the window itself
//! may be busy, so this is apart from `Window`: it holds only what is on screen, and painting
//! gives up quietly when a part is just being changed.
use super::{
    control::{Control, Quiet},
    details::{self, Kind},
    draw::{self, Buffer, Mark, Picture, centred, fill, icon, inset, line, rect, round, rule},
    fields, glyphs, session,
    theme::{self, Face, look, px},
};
use kpz_ffi::{EntrySummary, GroupInfo};
use std::{
    cell::{Cell, RefCell},
    collections::HashMap,
    time::{Duration, Instant},
};
use windows_sys::Win32::{
    Foundation::*,
    Graphics::Gdi::*,
    UI::{
        Controls::{DRAWITEMSTRUCT, ODA_FOCUS, ODS_SELECTED, WM_MOUSELEAVE},
        Input::KeyboardAndMouse::GetFocus,
        Shell::{DefSubclassProc, RemoveWindowSubclass, SetWindowSubclass},
        WindowsAndMessaging::*,
    },
};
use zeroize::Zeroizing;

/// How long a shown password stays on screen.
pub const REVEAL: Duration = Duration::from_secs(30);
/// Most lines one value takes in the details list.
const VALUE_LINES: usize = 400;

/// The lists and pictures that are drawn here, by their number.
#[derive(Clone, Copy)]
pub struct Ids {
    pub places: usize,
    pub entries: usize,
    pub details: usize,
    pub recent: usize,
    /// The list in the form, drawn like those of dialogs.
    pub boxed: usize,
}

/// A protected value the user asked to see.
pub struct Shown {
    pub entry: String,
    pub field: String,
    pub value: Zeroizing<String>,
    pub since: Instant,
}

/// The one-time code of the entry, as it is now.
pub struct Code {
    /// In two groups; or why there is none.
    pub text: Zeroizing<String>,
    pub left: u32,
    pub period: u32,
}

/// One line of the list on screen.
#[derive(Clone, Copy)]
struct Line {
    row: usize,
    first: bool,
    last: bool,
}

/// What a click on a sign beside a value does: the command, and the sign.
type Act = (usize, char);

/// The details of the selected entry, one fact a row; a long value takes several lines. Each
/// line is one of the list, so the keyboard and a screen reader go through the text.
pub struct DetailList {
    pub list: Control,
    /// The rows, and the row each line belongs to.
    pub rows: RefCell<Vec<details::Row>>,
    lines: RefCell<Vec<Line>>,
    /// The one protected value on screen.
    pub shown: RefCell<Option<Shown>>,
    pub code: RefCell<Option<Code>>,
    /// A value was hidden here: the window has menu items to update.
    pub hidden: Cell<bool>,
    /// The commands for the signs beside the values.
    acts: Acts,
    /// The sign under the mouse, and the one the button went down on.
    over: Cell<Option<(usize, usize)>>,
    pressed: Cell<Option<(usize, usize)>>,
}

/// The commands behind the signs.
#[derive(Clone, Copy)]
pub struct Acts {
    pub copy: usize,
    pub show: usize,
    pub open: usize,
    pub code: usize,
    pub save: usize,
    pub history: usize,
}

/// The first line of a row: space, the label, the value; the lines after it; the space below.
const LABEL_TOP: i32 = 9;
const LABEL: i32 = 17;
const VALUE: i32 = 20;
const BIG_VALUE: i32 = 34;
const BELOW: i32 = 9;
/// The square of a sign beside a value.
const SIGN: i32 = 30;
const SIDE: i32 = 20;

impl DetailList {
    pub fn new(list: Control, acts: Acts) -> Self {
        Self {
            list,
            rows: RefCell::default(),
            lines: RefCell::default(),
            shown: RefCell::new(None),
            code: RefCell::new(None),
            hidden: Cell::new(false),
            acts,
            over: Cell::new(None),
            pressed: Cell::new(None),
        }
    }

    /// The row of the chosen line.
    pub fn chosen(&self) -> Option<usize> {
        Some(self.lines.borrow().get(self.list.index())?.row)
    }

    fn is_shown(&self, row: &details::Row) -> bool {
        row.kind == Kind::Secret
            && self
                .shown
                .try_borrow()
                .is_ok_and(|s| s.as_ref().is_some_and(|s| Some(&s.field) == row.field.as_ref()))
    }

    /// What can be done with a row by one click, from the right edge inwards.
    fn acts(&self, row: &details::Row) -> Vec<Act> {
        let a = self.acts;
        match row.kind {
            Kind::Text | Kind::Notes => vec![(a.copy, theme::COPY)],
            Kind::Secret => {
                let eye = if self.is_shown(row) {
                    theme::EYE_OFF
                } else {
                    theme::EYE
                };
                vec![(a.copy, theme::COPY), (a.show, eye)]
            }
            Kind::Code => vec![(a.code, theme::COPY)],
            Kind::Site
                if row
                    .value
                    .as_deref()
                    .is_some_and(|v| v.contains('{') || details::web_address(v).is_some()) =>
            {
                vec![(a.copy, theme::COPY), (a.open, theme::OPEN)]
            }
            Kind::Site => vec![(a.copy, theme::COPY)],
            Kind::File(_) => vec![(a.save, theme::SAVE)],
            Kind::Versions => vec![(a.history, theme::HISTORY)],
            Kind::Fact => Vec::new(),
        }
    }

    /// Write the rows into the list, broken to its width, and choose row `at`.
    pub fn draw(&self, at: usize, top: isize) {
        let _quiet = Quiet::new(self.list);
        self.list.reset();
        self.over.set(None);
        let rows = self.rows.borrow();
        let shown = self.shown.borrow();
        let code = self.code.borrow();
        let mut lines = Vec::new();
        let mut heights = Vec::new();
        // SAFETY: measures text in the fonts of this thread; the device context is given back
        // below, with the font it had.
        unsafe {
            let mut area = RECT::default();
            GetWindowRect(self.list.0, &mut area);
            let whole = area.right - area.left - GetSystemMetrics(SM_CXVSCROLL) - px(SIDE + 8);
            let dc = GetDC(self.list.0);
            let old = SelectObject(dc, theme::font(Face::Body) as HGDIOBJ);
            for (i, row) in rows.iter().enumerate() {
                let visible = shown
                    .as_ref()
                    .filter(|s| row.kind == Kind::Secret && Some(&s.field) == row.field.as_ref())
                    .map(|s| s.value.as_str());
                let value = match row.kind {
                    Kind::Code => code.as_ref().map_or("", |c| c.text.as_str()),
                    _ => row.value.as_deref().or(visible).unwrap_or(details::DOTS),
                };
                let mono = visible.is_some();
                let width = (whole - px(SIGN) * self.acts(row).len() as i32).max(px(60));
                SelectObject(
                    dc,
                    theme::font(if mono { Face::Mono } else { Face::Body }) as HGDIOBJ,
                );
                let fit = |text: &[u16]| {
                    let (mut count, mut size) = (0, SIZE::default());
                    let length = text.len().min(1024) as i32;
                    GetTextExtentExPointW(
                        dc,
                        text.as_ptr(),
                        length,
                        width,
                        &mut count,
                        std::ptr::null_mut(),
                        &mut size,
                    );
                    usize::try_from(count).unwrap_or(0)
                };
                let start = lines.len();
                // The name of the line for a screen reader; drawing takes the label off again.
                let label: Vec<u16> = format!("{}: ", row.label).encode_utf16().collect();
                let mut add = |text: &[u16]| {
                    let first = lines.len() == start;
                    let mut line = Zeroizing::new(Vec::with_capacity(label.len() + text.len() + 1));
                    if first {
                        line.extend_from_slice(&label);
                    }
                    line.extend_from_slice(text);
                    line.push(0);
                    self.list.message(LB_ADDSTRING, 0, line.as_ptr() as isize);
                    lines.push(Line {
                        row: i,
                        first,
                        last: false,
                    });
                };
                let mut added = 0;
                for text in value.lines() {
                    let units: Zeroizing<Vec<u16>> = Zeroizing::new(
                        text.encode_utf16()
                            .map(|c| if c < 0x20 { 0x20 } else { c })
                            .collect(),
                    );
                    for piece in details::wrap(&units, !mono, fit) {
                        if added < VALUE_LINES {
                            add(piece);
                            added += 1;
                        }
                    }
                }
                if added == 0 {
                    add(&[]);
                } else if added == VALUE_LINES {
                    let more: Vec<u16> = "… Copy takes all of it.".encode_utf16().collect();
                    add(&more);
                }
                if let Some(line) = lines.last_mut() {
                    line.last = true;
                }
                let value = if row.kind == Kind::Code { BIG_VALUE } else { VALUE };
                for line in lines.get(start..).unwrap_or(&[]) {
                    let above = if line.first { LABEL_TOP + LABEL } else { 0 };
                    let below = if line.last { BELOW } else { 0 };
                    heights.push(px(above + value + below));
                }
            }
            SelectObject(dc, old);
            ReleaseDC(self.list.0, dc);
        }
        if rows.is_empty() {
            self.list.add("No entry selected");
            self.list.message(LB_SETITEMHEIGHT, 0, px(200).min(255) as isize);
        } else {
            for (i, height) in heights.into_iter().enumerate() {
                self.list.message(LB_SETITEMHEIGHT, i, height.min(255) as isize);
            }
            self.list.message(LB_SETTOPINDEX, top.max(0) as usize, 0);
            let line = lines.iter().position(|line| line.row == at).unwrap_or(0);
            self.list.message(LB_SETCURSEL, line, 0);
        }
        *self.lines.borrow_mut() = lines;
    }

    /// Draw the lines again after a new choice: a row is lit as a whole.
    pub fn redraw(&self) {
        self.list.redraw();
    }

    /// Put in the code as it is now. The digits are part of the line, so new ones write the list
    /// again; the seconds are only drawn.
    pub fn set_code(&self, code: Option<Code>) {
        let (same, moved) = {
            let old = self.code.borrow();
            match (old.as_ref(), code.as_ref()) {
                (Some(a), Some(b)) => (a.text == b.text, a.left != b.left),
                (None, None) => return,
                _ => (false, true),
            }
        };
        *self.code.borrow_mut() = code;
        let at = self.rows.borrow().iter().position(|r| r.kind == Kind::Code);
        let Some(at) = at else { return };
        if !same {
            let chosen = self.chosen().unwrap_or(0);
            let top = self.list.message(LB_GETTOPINDEX, 0, 0);
            self.draw(chosen, top);
        } else if moved {
            let line = self.lines.borrow().iter().position(|l| l.row == at);
            if let Some(line) = line {
                self.redraw_line(line);
            }
        }
    }

    fn redraw_line(&self, line: usize) {
        let mut r = RECT::default();
        if self.list.message(LB_GETITEMRECT, line, (&raw mut r) as isize) >= 0 {
            // SAFETY: a live list of this thread.
            unsafe { InvalidateRect(self.list.0, &r, 0) };
        }
    }

    /// Hide a value that was shown. Also runs from the window procedure, inside the message loop
    /// of a dialog, so it borrows nothing of the window.
    pub fn conceal(&self) {
        if self
            .shown
            .try_borrow_mut()
            .ok()
            .and_then(|mut s| s.take())
            .is_none()
        {
            return;
        }
        let row = self.chosen();
        let top = self.list.message(LB_GETTOPINDEX, 0, 0);
        self.draw(row.unwrap_or(0), top);
        self.hidden.set(true);
    }

    /// Hide a shown value whose time is up.
    pub fn expire(&self) {
        let over = self.shown.try_borrow().is_ok_and(|s| {
            s.as_ref()
                .is_some_and(|s| session::expired(s.since, Instant::now(), REVEAL))
        });
        if over {
            self.conceal();
        }
    }

    /// Forget everything the list showed.
    pub fn wipe(&self) {
        *self.shown.borrow_mut() = None;
        *self.code.borrow_mut() = None;
        self.list.reset();
        self.rows.borrow_mut().clear();
        self.lines.borrow_mut().clear();
    }

    /// The square of sign number `n` in a line that is at `r`.
    fn sign_at(r: &RECT, n: usize) -> RECT {
        let side = px(SIGN);
        let middle = r.top + px((LABEL_TOP + LABEL + VALUE + BELOW) / 2);
        rect(
            r.right - px(10) - side * (n as i32 + 1),
            middle - side / 2,
            side,
            side,
        )
    }

    /// The line and the number of the sign at a place in the list.
    fn hit(&self, lp: LPARAM) -> Option<(usize, usize)> {
        let line = theme::line_at(self.list.0, lp)?;
        let (x, y) = (lp as i16 as i32, (lp >> 16) as i16 as i32);
        let lines = self.lines.try_borrow().ok()?;
        let rows = self.rows.try_borrow().ok()?;
        let at = lines.get(line).filter(|l| l.first)?;
        let mut r = RECT::default();
        self.list.message(LB_GETITEMRECT, line, (&raw mut r) as isize);
        let signs = self.acts(rows.get(at.row)?).len();
        (0..signs)
            .find(|n| {
                let s = Self::sign_at(&r, *n);
                x >= s.left && x < s.right && y >= s.top && y < s.bottom
            })
            .map(|n| (line, n))
    }

    fn command(&self, (line, sign): (usize, usize)) -> Option<usize> {
        let lines = self.lines.try_borrow().ok()?;
        let rows = self.rows.try_borrow().ok()?;
        let row = rows.get(lines.get(line)?.row)?;
        self.acts(row).get(sign).map(|(id, _)| *id)
    }

    /// What the sign under the mouse does, in words.
    fn hint(&self) -> &'static str {
        let a = self.acts;
        match self.over.get().and_then(|at| self.command(at)) {
            Some(id) if id == a.copy || id == a.code => "Copy",
            Some(id) if id == a.show => "Show or hide",
            Some(id) if id == a.open => "Open website",
            Some(id) if id == a.save => "Save as…",
            Some(id) if id == a.history => "Earlier versions",
            _ => "",
        }
    }

    fn paint(&self, item: &DRAWITEMSTRUCT) -> Option<()> {
        let look = look();
        let buffer = Buffer::new(item.hDC, &item.rcItem);
        let dc = buffer.dc;
        let r = item.rcItem;
        fill(dc, &r, look.content);
        let rows = self.rows.try_borrow().ok()?;
        if rows.is_empty() {
            if item.itemID == 0 {
                nothing(
                    dc,
                    &r,
                    theme::KEY,
                    "No entry selected",
                    "Choose one in the list to see it here.",
                );
            }
            return None;
        }
        let lines = self.lines.try_borrow().ok()?;
        let at = *lines.get(item.itemID as usize)?;
        let row = rows.get(at.row)?;
        // SAFETY: a plain query.
        let focus = unsafe { GetFocus() } == self.list.0;
        let chosen = focus && self.chosen() == Some(at.row);
        let hot = theme::hovered(self.list.0)
            .and_then(|i| lines.get(i))
            .is_some_and(|l| l.row == at.row);
        if chosen {
            let mut back = inset(&r, px(8), 0);
            // Beyond the edge of this line where the row goes on, so the corners are only at its ends.
            back.top += if at.first { px(2) } else { -px(12) };
            back.bottom += if at.last { -px(2) } else { px(12) };
            round(dc, &back, px(6), Some(look.chosen), None);
        }
        let (ink, soft) = if chosen {
            (
                look.on_chosen,
                if look.contrast { look.on_chosen } else { look.quiet },
            )
        } else {
            (look.text, look.quiet)
        };
        let text = self.text(item.itemID as usize);
        let mut value: &[u16] = &text;
        let mut top = r.top;
        if at.first {
            let label = rect(
                r.left + px(SIDE),
                r.top + px(LABEL_TOP),
                r.right - r.left - px(SIDE),
                px(LABEL),
            );
            let color = if row.warn { look.danger } else { soft };
            line(dc, &row.label, &label, Face::Small, color, 0);
            value = text.get(row.label.encode_utf16().count() + 2..).unwrap_or(&[]);
            top = label.bottom;
        }
        let big = row.kind == Kind::Code;
        let words = rect(
            r.left + px(SIDE),
            top,
            r.right - r.left - px(SIDE + 8),
            px(if big { BIG_VALUE } else { VALUE }),
        );
        let running = self
            .code
            .try_borrow()
            .ok()
            .filter(|c| big && c.as_ref().is_some_and(|c| c.period != 0));
        let face = match (running.is_some(), self.is_shown(row)) {
            (true, _) => Face::Digits,
            (_, true) => Face::Mono,
            _ => Face::Body,
        };
        let ink = match row.kind {
            Kind::Code if running.is_some() && !chosen => look.accent,
            _ => ink,
        };
        draw::units(
            dc,
            value,
            &words,
            face,
            ink,
            DT_SINGLELINE | DT_VCENTER | DT_NOPREFIX | DT_NOCLIP,
        );
        if let Some(code) = running.as_ref().and_then(|c| c.as_ref()) {
            let after = draw::measure(value, face, None, DT_NOPREFIX).cx + px(16);
            let ring = centred(
                &rect(words.left + after, words.top, px(20), words.bottom - words.top),
                px(18),
            );
            let hurry = code.left <= 5;
            let color = if hurry { look.danger } else { look.accent };
            draw::ring(
                dc,
                &ring,
                code.left as f32 / code.period as f32,
                color,
                if chosen { look.content } else { look.line },
            );
            let seconds = rect(ring.right + px(8), words.top, px(60), words.bottom - words.top);
            line(dc, &format!("{} s", code.left), &seconds, Face::Small, soft, 0);
        }
        if at.first {
            for (n, (_, sign)) in self.acts(row).into_iter().enumerate() {
                let place = Self::sign_at(&r, n);
                let over = self.over.get() == Some((item.itemID as usize, n));
                if over {
                    let down = self.pressed.get() == self.over.get();
                    let area = if down { look.button_down } else { look.hover };
                    round(dc, &place, px(5), Some(area), None);
                }
                let color = match (over, hot || chosen) {
                    (true, _) if look.contrast && chosen => look.on_chosen,
                    (true, _) => look.accent,
                    (_, true) => ink,
                    _ => soft,
                };
                icon(dc, sign, &place, Face::Icon, color);
            }
        }
        if at.last && !chosen && at.row + 1 < rows.len() {
            rule(
                dc,
                r.left + px(SIDE),
                r.bottom - px(1).max(1),
                r.right - r.left - 2 * px(SIDE),
                false,
                look.line,
            );
        }
        Some(())
    }

    /// The text of a line. It can be a shown value, so the copy is wiped.
    fn text(&self, line: usize) -> Zeroizing<Vec<u16>> {
        let length = self.list.message(LB_GETTEXTLEN, line, 0).max(0) as usize;
        let mut text = Zeroizing::new(vec![0u16; length + 1]);
        self.list.message(LB_GETTEXT, line, text.as_mut_ptr() as isize);
        text.truncate(length);
        text
    }
}

/// The mouse over the details: the signs beside the values are part of the lines.
unsafe extern "system" fn details_list(
    window: HWND,
    msg: u32,
    wp: WPARAM,
    lp: LPARAM,
    id: usize,
    from: usize,
) -> LRESULT {
    // SAFETY: the list is destroyed before the last owner of its `Panes` goes (see `Panes::attach`).
    let panes = unsafe { &*(from as *const Panes) };
    let view = &panes.view;
    let light = |at: Option<(usize, usize)>| {
        let before = view.over.replace(at);
        if before != at {
            for (line, _) in [before, at].into_iter().flatten() {
                view.redraw_line(line);
            }
            theme::tip(panes.tips, window, view.hint());
        }
    };
    match msg {
        WM_MOUSEMOVE => {
            theme::set_hovered(window, theme::line_at(window, lp));
            light(view.hit(lp));
            theme::track(window);
        }
        WM_MOUSELEAVE => {
            theme::set_hovered(window, None);
            light(None);
        }
        WM_LBUTTONDOWN | WM_LBUTTONDBLCLK => {
            let hit = view.hit(lp);
            view.pressed.set(hit);
            if hit.is_some() && msg == WM_LBUTTONDBLCLK {
                // A second quick click on a sign is one more click, not "copy this line".
                // SAFETY: the same message as for a first click.
                return unsafe { DefSubclassProc(window, WM_LBUTTONDOWN, wp, lp) };
            }
        }
        WM_LBUTTONUP => {
            // SAFETY: the arguments of this very call; the list ends its own mouse capture first.
            let done = unsafe { DefSubclassProc(window, msg, wp, lp) };
            let hit = view.hit(lp);
            if view.pressed.take() == hit
                && let Some(command) = hit.and_then(|at| view.command(at))
            {
                // SAFETY: the parent queues it like the click on a button.
                unsafe { PostMessageW(GetParent(window), WM_COMMAND, command, window as isize) };
            }
            return done;
        }
        WM_RBUTTONDOWN => choose_under_mouse(window, lp),
        WM_NCDESTROY => {
            // SAFETY: this very subclass.
            unsafe { RemoveWindowSubclass(window, Some(details_list), id) };
        }
        _ => {}
    }
    // SAFETY: the arguments of this very call.
    unsafe { DefSubclassProc(window, msg, wp, lp) }
}

/// A right click chooses the line, as in Explorer; the menu follows with `WM_CONTEXTMENU`.
fn choose_under_mouse(list: HWND, lp: LPARAM) {
    if let Some(at) = theme::line_at(list, lp) {
        let list = Control(list);
        list.focus();
        if list.index() != at {
            list.message(LB_SETCURSEL, at, 0);
            // SAFETY: tells the parent, as the list does for a left click.
            unsafe {
                let id = GetDlgCtrlID(list.0) as usize;
                SendMessageW(
                    GetParent(list.0),
                    WM_COMMAND,
                    id | (LBN_SELCHANGE as usize) << 16,
                    list.0 as isize,
                );
            }
        }
    }
}

/// The other lists: the line under the mouse is lit, and the empty one says why it is empty.
unsafe extern "system" fn plain_list(
    window: HWND,
    msg: u32,
    wp: WPARAM,
    lp: LPARAM,
    id: usize,
    from: usize,
) -> LRESULT {
    // SAFETY: as in `details_list`.
    let panes = unsafe { &*(from as *const Panes) };
    match msg {
        WM_RBUTTONDOWN => choose_under_mouse(window, lp),
        WM_LBUTTONDOWN | WM_LBUTTONDBLCLK => {
            // The heading above a line is part of the list's line, but not of what it stands for.
            if window == panes.places.0
                && let Some(at) = theme::line_at(window, lp)
                && let Ok(places) = panes.place_looks.try_borrow()
                && places.get(at).is_some_and(|p| p.heading.is_some())
            {
                let mut r = RECT::default();
                panes.places.message(LB_GETITEMRECT, at, (&raw mut r) as isize);
                if ((lp >> 16) as i16 as i32) < r.bottom - px(PLACE) {
                    return 0;
                }
            }
        }
        WM_LBUTTONUP if window == panes.recent.0 => {
            // One click opens a database, like a button.
            // SAFETY: the arguments of this very call; the parent gets what a double click sends.
            let done = unsafe { DefSubclassProc(window, msg, wp, lp) };
            if theme::line_at(window, lp).is_some_and(|at| at == panes.recent.index()) {
                unsafe {
                    PostMessageW(
                        GetParent(window),
                        WM_COMMAND,
                        id | (LBN_DBLCLK as usize) << 16,
                        window as isize,
                    )
                };
            }
            return done;
        }
        WM_PAINT if window == panes.entries.0 && panes.entries.message(LB_GETCOUNT, 0, 0) == 0 => {
            // SAFETY: a paint of this control between BeginPaint and EndPaint.
            unsafe {
                let mut paint = PAINTSTRUCT::default();
                let dc = BeginPaint(window, &mut paint);
                let mut r = RECT::default();
                GetClientRect(window, &mut r);
                {
                    let buffer = Buffer::new(dc, &r);
                    fill(buffer.dc, &r, look().content);
                    r.bottom = r.bottom.min(px(260));
                    let (sign, text, hint) = panes.empty.get();
                    nothing(buffer.dc, &r, sign, text, hint);
                }
                EndPaint(window, &paint);
            }
            return 0;
        }
        WM_NCDESTROY => {
            // SAFETY: this very subclass.
            unsafe { RemoveWindowSubclass(window, Some(plain_list), id) };
        }
        _ => {}
    }
    // SAFETY: the arguments of this very call. Following the mouse is the same as in dialogs.
    unsafe {
        match msg {
            WM_MOUSEMOVE => {
                theme::set_hovered(window, theme::line_at(window, lp));
                theme::track(window);
            }
            WM_MOUSELEAVE => theme::set_hovered(window, None),
            _ => {}
        }
        DefSubclassProc(window, msg, wp, lp)
    }
}

/// A sign with a line or two of text, where a list or a pane has nothing to show.
fn nothing(dc: HDC, r: &RECT, sign: char, text: &str, hint: &str) {
    let look = look();
    let middle = r.top + (r.bottom - r.top) / 2;
    let width = r.right - r.left;
    let color = if look.contrast { look.text } else { look.disabled };
    icon(
        dc,
        sign,
        &rect(r.left, middle - px(60), width, px(48)),
        Face::LargeIcon,
        color,
    );
    let at = rect(r.left + px(12), middle, width - px(24), px(24));
    line(dc, text, &at, Face::Strong, look.quiet, DT_CENTER);
    let words: Vec<u16> = hint.encode_utf16().collect();
    let at = rect(at.left, at.bottom, width - px(24), px(40));
    draw::units(
        dc,
        &words,
        &at,
        Face::Small,
        look.quiet,
        DT_CENTER | DT_WORDBREAK | DT_NOPREFIX,
    );
}

/// The picture of an entry or a group: one of the file's own, or a standard sign.
#[derive(Clone, Default)]
pub struct Sign {
    pub picture: Option<String>,
    pub glyph: Option<char>,
}
impl Sign {
    fn of(icon: Option<u32>, custom: &Option<String>) -> Self {
        Self {
            picture: custom.clone(),
            glyph: icon.and_then(glyphs::standard),
        }
    }
}

/// How one entry looks in the list.
struct EntryLook {
    title: String,
    /// The user name, else the address.
    below: String,
    sign: Sign,
    favorite: bool,
    code: bool,
    passkey: bool,
    expired: bool,
}

/// How one line on the left looks.
pub struct PlaceLook {
    pub text: String,
    pub sign: Sign,
    pub depth: i32,
    /// The heading above it.
    pub heading: Option<&'static str>,
}

/// What fills the window.
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Page {
    /// No database chosen.
    Start,
    /// A database chosen, and locked.
    Unlock,
    Browse,
    Edit,
}

/// Where the panes meet, in pixels.
#[derive(Clone, Copy, Default)]
pub struct Edges {
    pub bar: i32,
    pub first: i32,
    pub second: i32,
    pub foot: i32,
}

pub const PLACE: i32 = 34;
const HEADING: i32 = 30;
pub const ENTRY: i32 = 56;
pub const RECENT: i32 = 56;

pub struct Panes {
    pub view: DetailList,
    pub places: Control,
    pub entries: Control,
    pub recent: Control,
    ids: Ids,
    pub tips: HWND,
    pub page: Cell<Page>,
    pub edges: Cell<Edges>,
    entry_looks: RefCell<Vec<EntryLook>>,
    place_looks: RefCell<Vec<PlaceLook>>,
    /// Name and folder of the databases opened lately.
    pub recents: RefCell<Vec<(String, String)>>,
    /// The tile beside the title of the details.
    head: RefCell<Option<(String, Sign)>>,
    /// The file's own pictures that are in use. `None`: one that cannot be read.
    pictures: RefCell<HashMap<String, Option<Picture>>>,
    app: Option<Picture>,
    /// What the empty list of entries says.
    pub empty: Cell<(char, &'static str, &'static str)>,
    /// How strong the typed password is, 0 to 4, or `None` while there is none.
    pub strength: Cell<Option<u8>>,
    /// The status that tells of a copy, which is shown with a tick.
    pub done: RefCell<Vec<u16>>,
}

/// The pictures that are controls of their own, for the layout and for screen readers.
#[derive(Clone, Copy, PartialEq, Eq)]
#[repr(usize)]
pub enum Part {
    App = 301,
    Tile = 302,
    Title = 303,
    Status = 304,
    Strength = 305,
    Place = 306,
    FileName = 307,
    Folder = 308,
    Path = 309,
    Count = 310,
    Heading = 311,
    Magnifier = 312,
}

impl Panes {
    pub fn new(
        root: HWND,
        view: DetailList,
        [places, entries, recent]: [Control; 3],
        ids: Ids,
        png: &[u8],
    ) -> Self {
        Self {
            view,
            places,
            entries,
            recent,
            ids,
            tips: theme::tips(root),
            page: Cell::new(Page::Start),
            edges: Cell::default(),
            entry_looks: RefCell::default(),
            place_looks: RefCell::default(),
            recents: RefCell::default(),
            head: RefCell::new(None),
            pictures: RefCell::default(),
            app: Picture::read(png),
            empty: Cell::new((theme::KEY, "", "")),
            strength: Cell::new(None),
            done: RefCell::default(),
        }
    }

    /// Let the lists be drawn and followed from here.
    ///
    /// # Safety
    /// `self` stays where it is until the window with these lists is destroyed.
    pub unsafe fn attach(&self) {
        theme::style_list(self.places.0, false);
        theme::style_list(self.recent.0, false);
        theme::style_list(self.entries.0, true);
        theme::style_list(self.view.list.0, true);
        let me = self as *const Panes as usize;
        // SAFETY: per the contract above; the subclasses go with their windows.
        unsafe {
            for list in [self.places, self.entries, self.recent] {
                SetWindowSubclass(list.0, Some(plain_list), GetDlgCtrlID(list.0) as usize, me);
            }
            SetWindowSubclass(self.view.list.0, Some(details_list), 1, me);
        }
        self.entries
            .message(LB_SETITEMHEIGHT, 0, px(ENTRY).min(255) as isize);
        self.recent
            .message(LB_SETITEMHEIGHT, 0, px(RECENT).min(255) as isize);
    }

    /// The looks of the entries, in the order of their lines. `now` tells the expired ones.
    pub fn set_entries(&self, rows: &[EntrySummary], now: i64) {
        *self.entry_looks.borrow_mut() = rows
            .iter()
            .map(|r| {
                let of = |t: &Option<String>| t.as_deref().unwrap_or("").trim().to_owned();
                let (user, url) = (of(&r.user_name), of(&r.url));
                EntryLook {
                    title: of(&r.title),
                    below: if user.is_empty() { url } else { user },
                    sign: Sign::of(r.icon_id, &r.custom_icon_id),
                    favorite: fields::is_favorite(&r.tags),
                    code: r.has_otp,
                    passkey: r.has_passkey,
                    expired: r.expires_at.is_some_and(|at| at <= now),
                }
            })
            .collect();
    }

    /// The lines on the left, and the heights they need.
    pub fn set_places(&self, folders: &[GroupInfo], tags: &[String]) {
        let lists = super::listing::LISTS
            .iter()
            .zip([
                theme::LIBRARY,
                theme::STAR,
                theme::CODE,
                theme::PASSKEY,
                theme::CLOCK,
            ])
            .map(|(text, glyph)| PlaceLook {
                text: (*text).to_owned(),
                sign: Sign {
                    picture: None,
                    glyph: Some(glyph),
                },
                depth: 0,
                heading: None,
            });
        let groups = folders.iter().enumerate().map(|(i, g)| PlaceLook {
            text: g.name.clone(),
            sign: match (g.is_recycle_bin, Sign::of(g.icon_id, &g.custom_icon_id)) {
                (true, _) => Sign {
                    picture: None,
                    glyph: Some(theme::DELETE),
                },
                (_, sign) if sign.picture.is_none() && sign.glyph.is_none() => Sign {
                    picture: None,
                    glyph: Some(theme::FOLDER),
                },
                (_, sign) => sign,
            },
            depth: g.depth as i32,
            heading: (i == 0).then_some("Groups"),
        });
        let tags = tags.iter().enumerate().map(|(i, t)| PlaceLook {
            text: t.clone(),
            sign: Sign {
                picture: None,
                glyph: Some(theme::TAG),
            },
            depth: 0,
            heading: (i == 0).then_some("Tags"),
        });
        let looks: Vec<_> = lists.chain(groups).chain(tags).collect();
        for (i, look) in looks.iter().enumerate() {
            let height = PLACE + if look.heading.is_some() { HEADING } else { 0 };
            self.places
                .message(LB_SETITEMHEIGHT, i, px(height).min(255) as isize);
        }
        *self.place_looks.borrow_mut() = looks;
    }

    pub fn set_head(&self, row: Option<&EntrySummary>) {
        *self.head.borrow_mut() = row.map(|r| {
            (
                r.title.clone().unwrap_or_default(),
                Sign::of(r.icon_id, &r.custom_icon_id),
            )
        });
    }

    /// Read the pictures that `ids` name and that are not here yet.
    pub fn read_pictures(&self, ids: impl Iterator<Item = String>, read: impl Fn(String) -> Option<Vec<u8>>) {
        for id in ids {
            if !self.pictures.borrow().contains_key(&id) {
                let picture = read(id.clone()).and_then(|bytes| Picture::read(&bytes));
                self.pictures.borrow_mut().insert(id, picture);
            }
        }
    }

    /// Forget what belongs to the database.
    pub fn wipe(&self) {
        self.view.wipe();
        self.entry_looks.borrow_mut().clear();
        self.place_looks.borrow_mut().clear();
        self.head.borrow_mut().take();
        self.pictures.borrow_mut().clear();
    }

    fn tile(&self, dc: HDC, r: &RECT, title: &str, sign: &Sign) {
        let look = look();
        let pictures = self.pictures.try_borrow().ok();
        let picture = sign
            .picture
            .as_ref()
            .and_then(|id| pictures.as_ref()?.get(id)?.as_ref());
        let mark = match (picture, sign.glyph) {
            (Some(p), _) => Mark::Picture(p),
            (_, Some(g)) => Mark::Glyph(g),
            _ => Mark::Letter,
        };
        draw::tile(dc, r, title, &mark, look.dark);
    }

    /// `WM_DRAWITEM`. Whether it was for something drawn here.
    pub fn draw_item(&self, item: &DRAWITEMSTRUCT) -> bool {
        let id = item.CtlID as usize;
        if item.itemAction == ODA_FOCUS && id < Part::App as usize {
            // The choice is drawn with the line; there is no dotted box to add.
            return true;
        }
        if id == self.ids.boxed {
            theme::draw_line(item);
        } else if id == self.ids.details {
            self.view.paint(item);
        } else if id == self.ids.entries {
            self.draw_entry(item);
        } else if id == self.ids.places {
            self.draw_place(item);
        } else if id == self.ids.recent {
            self.draw_recent(item);
        } else {
            return self.draw_part(item);
        }
        true
    }

    /// The rounded ground of a chosen line, or of the one under the mouse. Returns the colours of
    /// the text and of the quieter text on it.
    fn ground(&self, dc: HDC, item: &DRAWITEMSTRUCT, r: &RECT) -> (u32, u32) {
        let look = look();
        if item.itemState & ODS_SELECTED != 0 {
            round(dc, r, px(6), Some(look.chosen), None);
            // SAFETY: a plain query.
            if unsafe { GetFocus() } == item.hwndItem && !look.contrast {
                // Where the keyboard is.
                round(dc, r, px(6), None, Some((look.accent, px(1).max(1))));
            }
            return (
                look.on_chosen,
                if look.contrast { look.on_chosen } else { look.quiet },
            );
        }
        if theme::hovered(item.hwndItem) == Some(item.itemID as usize) {
            let on_chrome = theme::ground_of(item.hwndItem) == look.chrome;
            let area = if on_chrome && !look.contrast {
                if look.dark { look.content } else { 0xE8EDED }
            } else {
                look.hover
            };
            round(dc, r, px(6), Some(area), None);
        }
        (look.text, look.quiet)
    }

    fn draw_entry(&self, item: &DRAWITEMSTRUCT) -> Option<()> {
        let look = look();
        let r = item.rcItem;
        let buffer = Buffer::new(item.hDC, &r);
        let dc = buffer.dc;
        fill(dc, &r, look.content);
        let looks = self.entry_looks.try_borrow().ok()?;
        let entry = looks.get(item.itemID as usize)?;
        let back = inset(&r, px(6), px(1));
        let (ink, soft) = self.ground(dc, item, &back);
        let tile = rect(
            back.left + px(10),
            r.top + (r.bottom - r.top - px(36)) / 2,
            px(36),
            px(36),
        );
        self.tile(dc, &tile, &entry.title, &entry.sign);
        let left = tile.right + px(12);
        let right = back.right - px(10);
        let title = if entry.title.is_empty() {
            "Untitled"
        } else {
            &entry.title
        };
        line(
            dc,
            title,
            &rect(left, r.top + px(9), right - left, px(20)),
            Face::Strong,
            ink,
            0,
        );
        // The marks share the second line, so they never take room from the title.
        let mut end = right;
        for (on, glyph, warn) in [
            (entry.passkey, theme::PASSKEY, false),
            (entry.code, theme::CODE, false),
            (entry.favorite, theme::STAR_FULL, false),
            (entry.expired, theme::WARNING, true),
        ] {
            if on {
                let at = rect(end - px(14), r.top + px(29), px(14), px(18));
                let color = if warn && !look.contrast { look.danger } else { soft };
                icon(dc, glyph, &at, Face::SmallIcon, color);
                end -= px(20);
            }
        }
        line(
            dc,
            &entry.below,
            &rect(left, r.top + px(29), end - left - px(4), px(18)),
            Face::Small,
            soft,
            0,
        );
        Some(())
    }

    fn draw_place(&self, item: &DRAWITEMSTRUCT) -> Option<()> {
        let look = look();
        let r = item.rcItem;
        let buffer = Buffer::new(item.hDC, &r);
        let dc = buffer.dc;
        fill(dc, &r, look.chrome);
        let looks = self.place_looks.try_borrow().ok()?;
        let place = looks.get(item.itemID as usize)?;
        let mut own = r;
        own.top = r.bottom - px(PLACE);
        if let Some(heading) = place.heading {
            let at = rect(
                r.left + px(18),
                r.top + px(8),
                r.right - r.left - px(24),
                own.top - r.top - px(8),
            );
            line(dc, heading, &at, Face::SmallStrong, look.quiet, 0);
        }
        let back = inset(&own, px(8), px(1));
        let (ink, soft) = self.ground(dc, item, &back);
        let chosen = item.itemState & ODS_SELECTED != 0;
        // A deep tree goes on in small steps, so that the names keep their room.
        let step = place.depth.min(4) * 14 + (place.depth - 4).clamp(0, 6) * 5;
        let sign = rect(back.left + px(10 + step), own.top, px(18), own.bottom - own.top);
        let pictures = self.pictures.try_borrow().ok();
        let picture = place
            .sign
            .picture
            .as_ref()
            .and_then(|id| pictures.as_ref()?.get(id)?.as_ref());
        match picture {
            Some(picture) => picture.draw(dc, &centred(&sign, px(18)), px(4)),
            None => {
                let color = if chosen && !look.contrast {
                    look.accent
                } else {
                    soft
                };
                icon(
                    dc,
                    place.sign.glyph.unwrap_or(theme::FOLDER),
                    &sign,
                    Face::Icon,
                    color,
                );
            }
        }
        let left = sign.right + px(10);
        line(
            dc,
            &place.text,
            &rect(
                left,
                own.top - px(1),
                back.right - px(8) - left,
                own.bottom - own.top,
            ),
            if chosen { Face::Strong } else { Face::Body },
            ink,
            0,
        );
        Some(())
    }

    fn draw_recent(&self, item: &DRAWITEMSTRUCT) -> Option<()> {
        let look = look();
        let r = item.rcItem;
        let buffer = Buffer::new(item.hDC, &r);
        let dc = buffer.dc;
        fill(dc, &r, look.chrome);
        let recents = self.recents.try_borrow().ok()?;
        let (name, folder) = recents.get(item.itemID as usize)?;
        let back = inset(&r, 0, px(2));
        // The line the keyboard is on only shows while the list has the keyboard.
        // SAFETY: a plain query.
        let focus = unsafe { GetFocus() } == item.hwndItem;
        let (ink, soft) = if focus {
            self.ground(dc, item, &back)
        } else {
            let mut plain = *item;
            plain.itemState &= !ODS_SELECTED;
            self.ground(dc, &plain, &back)
        };
        let tile = rect(back.left + px(8), back.top + px(8), px(36), px(36));
        round(dc, &tile, px(8), Some(look.chosen), None);
        icon(
            dc,
            theme::LIBRARY,
            &tile,
            Face::Icon,
            if look.contrast {
                look.on_chosen
            } else {
                look.accent
            },
        );
        let left = tile.right + px(12);
        let width = back.right - px(10) - left;
        line(
            dc,
            name,
            &rect(left, back.top + px(7), width, px(20)),
            Face::Strong,
            ink,
            0,
        );
        // The end of a long path says more than its middle.
        line(
            dc,
            folder,
            &rect(left, back.top + px(27), width, px(18)),
            Face::Small,
            soft,
            DT_PATH_ELLIPSIS,
        );
        Some(())
    }

    fn draw_part(&self, item: &DRAWITEMSTRUCT) -> bool {
        let look = look();
        let r = item.rcItem;
        let part = item.CtlID as usize;
        let buffer = Buffer::new(item.hDC, &r);
        let dc = buffer.dc;
        fill(dc, &r, theme::ground_of(item.hwndItem));
        let text = Control(item.hwndItem).input().unwrap_or_default();
        let ink = look.text;
        let units: Vec<u16> = text.encode_utf16().collect();
        match part {
            p if p == Part::App as usize => {
                if let Some(app) = &self.app {
                    app.draw(dc, &r, 0);
                }
            }
            p if p == Part::Tile as usize => {
                if let Ok(head) = self.head.try_borrow()
                    && let Some((title, sign)) = head.as_ref()
                {
                    self.tile(dc, &r, title, sign);
                }
            }
            p if p == Part::Title as usize => {
                // Two lines at most; the whole title is the name of this control.
                let size = draw::measure(
                    &units,
                    Face::Title,
                    Some(r.right - r.left),
                    DT_NOPREFIX | DT_EDITCONTROL,
                );
                let mut at = r;
                at.top += ((r.bottom - r.top - size.cy) / 2).max(0);
                draw::units(
                    dc,
                    &units,
                    &at,
                    Face::Title,
                    ink,
                    DT_WORDBREAK | DT_EDITCONTROL | DT_NOPREFIX | DT_END_ELLIPSIS,
                );
            }
            p if p == Part::Place as usize => line(dc, &text, &r, Face::Strong, ink, 0),
            p if p == Part::Count as usize => line(dc, &text, &r, Face::Small, look.quiet, DT_RIGHT),
            p if p == Part::FileName as usize => line(dc, &text, &r, Face::Title, ink, DT_CENTER),
            p if p == Part::Folder as usize => line(
                dc,
                &text,
                &r,
                Face::Small,
                look.quiet,
                DT_CENTER | DT_PATH_ELLIPSIS,
            ),
            p if p == Part::Path as usize => line(dc, &text, &r, Face::Small, look.quiet, 0),
            p if p == Part::Heading as usize => line(dc, &text, &r, Face::Title, ink, 0),
            p if p == Part::Magnifier as usize => {
                fill(dc, &r, look.field);
                icon(dc, theme::SEARCH, &r, Face::Icon, look.quiet);
            }
            p if p == Part::Status as usize => self.draw_status(dc, &r, &units),
            p if p == Part::Strength as usize => self.draw_strength(dc, &r, &text),
            _ => return false,
        }
        true
    }

    /// The status: one line in the foot of the window, or centred text under the unlock button.
    fn draw_status(&self, dc: HDC, r: &RECT, text: &[u16]) {
        let look = look();
        let centre = matches!(self.page.get(), Page::Start | Page::Unlock);
        let done = self
            .done
            .try_borrow()
            .is_ok_and(|d| !d.is_empty() && d.as_slice() == text);
        let color = match (done, centre) {
            (true, _) => look.accent,
            (_, true) => look.text,
            _ => look.quiet,
        };
        let face = if done { Face::SmallStrong } else { Face::Small };
        let mut at = *r;
        if done && !centre {
            let sign = rect(r.left, r.top, px(16), r.bottom - r.top);
            icon(dc, theme::CHECK, &sign, Face::SmallIcon, color);
            at.left = sign.right + px(6);
        }
        let flags = DT_WORDBREAK
            | DT_NOPREFIX
            | DT_EDITCONTROL
            | DT_END_ELLIPSIS
            | if centre { DT_CENTER } else { 0 };
        let tall = draw::measure(text, face, Some(at.right - at.left), flags & !DT_END_ELLIPSIS).cy;
        if !centre {
            at.top += ((r.bottom - r.top - tall) / 2).max(0);
        }
        draw::units(dc, text, &at, face, color, flags);
    }

    fn draw_strength(&self, dc: HDC, r: &RECT, text: &str) {
        let look = look();
        let level = self.strength.get();
        let track = rect(r.left, r.top + px(4), r.right - r.left, px(4));
        let color = match level {
            Some(0 | 1) => look.danger,
            Some(2) => look.fair,
            _ => look.good,
        };
        let gap = px(4);
        let part = (track.right - track.left - 4 * gap) / 5;
        for i in 0..5 {
            let on = level.is_some_and(|l| i <= i32::from(l));
            let at = rect(track.left + i * (part + gap), track.top, part, px(4));
            round(dc, &at, px(2), Some(if on { color } else { look.line }), None);
        }
        let words = rect(r.left, track.bottom + px(2), r.right - r.left, px(18));
        line(dc, text, &words, Face::Small, look.quiet, 0);
    }

    /// The ground of the window behind its controls.
    pub fn paint(&self, root: HWND, to: HDC, r: &RECT) {
        let look = look();
        let buffer = Buffer::new(to, r);
        let dc = buffer.dc;
        fill(dc, r, look.chrome);
        let e = self.edges.get();
        let thin = px(1).max(1);
        match self.page.get() {
            Page::Browse => {
                let right = rect(e.first, e.bar, r.right - e.first, e.foot - e.bar);
                fill(dc, &right, look.content);
                rule(dc, r.left, e.bar - thin, r.right - r.left, false, look.line);
                rule(dc, r.left, e.foot, r.right - r.left, false, look.line);
                for x in [e.first, e.second] {
                    rule(dc, x, e.bar, e.foot - e.bar, true, look.line);
                }
            }
            Page::Edit => {
                let middle = rect(r.left, e.bar, r.right - r.left, e.foot - e.bar);
                fill(dc, &middle, look.content);
                crate::widgets::paint_cards(dc, root);
                rule(dc, r.left, e.bar - thin, r.right - r.left, false, look.line);
                rule(dc, r.left, e.foot, r.right - r.left, false, look.line);
            }
            Page::Start | Page::Unlock => {}
        }
        theme::draw_frames(dc, root);
    }
}
