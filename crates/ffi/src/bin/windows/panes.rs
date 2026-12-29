//! What a window shows besides its plain controls: the lines of its lists, the head of the
//! details, the ground of its pages. The window procedure draws from here while the window itself
//! may be busy, so this is apart from `Window`: it holds only what is on screen, and painting
//! gives up quietly when a part is just being changed.
use super::{
    control::{Control, Quiet},
    details::{self, Kind},
    draw::{self, Buffer, Mark, Picture, centred, fill, icon, inset, line, rect, round, rule},
    fields, glyphs, listing, listpick, localtime, scroll, session,
    theme::{self, Face, look, px},
};
use kpz_ffi::desktop::groups::{self, Dragged, Tree};
use kpz_ffi::desktop::looks::CharKind;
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
        Controls::{DRAWITEMSTRUCT, ODA_FOCUS, ODS_FOCUS, ODS_SELECTED, WM_MOUSELEAVE},
        Input::KeyboardAndMouse::{GetCapture, GetFocus, ReleaseCapture, SetCapture},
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
const CHIPS: i32 = 28;
/// The square of a sign beside a value.
const SIGN: i32 = 30;
/// The sides of the cards in the list (the left one under the tile of the head), the room inside
/// them, and the space above each.
const CARD_LEFT: i32 = 19;
const CARD_RIGHT: i32 = 12;
const PAD: i32 = 14;
const GAP: i32 = 10;
/// A line of the small print under the cards.
const STAMP: i32 = 23;

/// The space above the card a row starts, and below the card it ends, in 96ths.
fn edges(rows: &[details::Row], at: usize) -> (bool, bool) {
    let card = rows.get(at).and_then(details::Row::card);
    let before = at.checked_sub(1).and_then(|i| rows.get(i));
    let after = rows.get(at + 1);
    (
        before.is_none_or(|r| r.card() != card),
        after.is_none_or(|r| r.card() != card),
    )
}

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
            Kind::Fact | Kind::Tags | Kind::Stamp => Vec::new(),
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
            GetClientRect(self.list.0, &mut area);
            let whole = area.right - px(CARD_LEFT + CARD_RIGHT + PAD + 6);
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
                let chips;
                let value = if row.kind == Kind::Tags {
                    let chip = |tag: &str| {
                        let tag: Vec<u16> = tag.encode_utf16().collect();
                        draw::measure(&tag, Face::Small, None, DT_NOPREFIX).cx + px(20 + 6)
                    };
                    chips = details::chip_lines(value, whole - px(PAD - 6), chip).join("\n");
                    chips.as_str()
                } else {
                    value
                };
                for text in value.lines() {
                    let units: Zeroizing<Vec<u16>> = Zeroizing::new(
                        text.encode_utf16()
                            .map(|c| if c < 0x20 { 0x20 } else { c })
                            .collect(),
                    );
                    let pieces = if row.kind == Kind::Tags {
                        vec![units.as_slice()]
                    } else {
                        details::wrap(&units, !mono, fit)
                    };
                    for piece in pieces {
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
                let value = match row.kind {
                    Kind::Code => BIG_VALUE,
                    Kind::Tags => CHIPS,
                    _ => VALUE,
                };
                let (starts, ends) = edges(&rows, i);
                for line in lines.get(start..).unwrap_or(&[]) {
                    let gap = if line.first && starts { GAP } else { 0 };
                    let below = if line.last && ends && i + 1 == rows.len() {
                        GAP
                    } else {
                        0
                    };
                    heights.push(px(if row.kind == Kind::Stamp {
                        gap + STAMP + below
                    } else {
                        let above = if line.first { LABEL_TOP + LABEL } else { 0 };
                        let foot = if line.last { BELOW } else { 0 };
                        gap + above + value + foot + below
                    }));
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

    /// The square of sign number `n` in the first line of a row, whose card starts at `top`.
    fn sign_at(r: &RECT, top: i32, n: usize) -> RECT {
        let side = px(SIGN);
        let middle = top + px((LABEL_TOP + LABEL + VALUE + BELOW) / 2);
        rect(
            r.right - px(CARD_RIGHT + 6) - side * (n as i32 + 1),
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
        let top = r.top + if edges(&rows, at.row).0 { px(GAP) } else { 0 };
        (0..signs)
            .find(|n| {
                let s = Self::sign_at(&r, top, *n);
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
        let (starts, ends) = edges(&rows, at.row);
        let carded = row.card().is_some();
        // The line without the space above its card and, at the very end, below it.
        let mut body = r;
        if at.first && starts {
            body.top += px(GAP);
        }
        if at.last && at.row + 1 == rows.len() {
            body.bottom -= px(GAP);
        }
        let mut card = RECT {
            left: r.left + px(CARD_LEFT),
            right: r.right - px(CARD_RIGHT),
            ..body
        };
        // Beyond the edge of this line where the card goes on, so the corners are only at its ends.
        if !(at.first && starts) {
            card.top -= px(20);
        }
        if !(at.last && ends) {
            card.bottom += px(20);
        }
        if carded {
            let edge = look.contrast.then_some((look.line, px(1).max(1)));
            round(dc, &card, px(8), Some(look.card), edge);
        }
        if chosen {
            let mut back = inset(&card, px(4), 0);
            back.top = body.top + if at.first { px(3) } else { -px(12) };
            back.bottom = body.bottom + if at.last { -px(3) } else { px(12) };
            round(dc, &back, px(6), Some(look.chosen), None);
            if theme::focus_shown(self.list.0) {
                let color = if look.contrast {
                    look.on_chosen
                } else {
                    look.accent
                };
                round(dc, &back, px(6), None, Some((color, px(2).max(1))));
            }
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
        let mut top = body.top;
        let left = r.left + px(CARD_LEFT + PAD);
        let right = r.right - px(CARD_RIGHT + 6);
        if at.first {
            value = text.get(row.label.encode_utf16().count() + 2..).unwrap_or(&[]);
        }
        if row.kind == Kind::Stamp {
            let words = rect(left, body.top, right - left, px(STAMP));
            let mut after = words;
            if at.first {
                line(dc, &row.label, &words, Face::Small, soft, 0);
                let label: Vec<u16> = row.label.encode_utf16().collect();
                after.left += draw::measure(&label, Face::Small, None, DT_NOPREFIX).cx + px(6);
            }
            draw::units(
                dc,
                value,
                &after,
                Face::Small,
                soft,
                DT_SINGLELINE | DT_VCENTER | DT_NOPREFIX | DT_END_ELLIPSIS,
            );
            scroll::paint(self.list.0, dc);
            return Some(());
        }
        if at.first {
            let label = rect(left, body.top + px(LABEL_TOP), right - left, px(LABEL));
            let color = if row.warn { look.danger } else { soft };
            line(dc, &row.label, &label, Face::Small, color, 0);
            top = label.bottom;
        }
        let big = row.kind == Kind::Code;
        let tall = match row.kind {
            Kind::Code => BIG_VALUE,
            Kind::Tags => CHIPS,
            _ => VALUE,
        };
        let words = rect(left, top, right - left, px(tall));
        let running = self
            .code
            .try_borrow()
            .ok()
            .filter(|c| big && c.as_ref().is_some_and(|c| c.period != 0));
        let shown = self.is_shown(row);
        let face = match (running.is_some(), shown) {
            (true, _) => Face::Digits,
            (_, true) => Face::Mono,
            _ => Face::Body,
        };
        let ink = match row.kind {
            Kind::Code if running.is_some() && !chosen => look.accent,
            _ => ink,
        };
        if row.kind == Kind::Tags {
            chips(dc, value, &words, chosen);
        } else if shown && !look.contrast {
            coloured(dc, value, &words, ink);
        } else {
            draw::units(
                dc,
                value,
                &words,
                face,
                ink,
                DT_SINGLELINE | DT_VCENTER | DT_NOPREFIX | DT_NOCLIP,
            );
        }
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
                let place = Self::sign_at(&r, body.top, n);
                let over = self.over.get() == Some((item.itemID as usize, n));
                if over {
                    let down = self.pressed.get() == self.over.get();
                    let area = if down { look.button_down } else { look.chosen_idle };
                    round(dc, &place, px(5), Some(area), None);
                }
                let color = match (over, hot || chosen) {
                    _ if look.contrast && chosen => look.on_chosen,
                    (true, _) => look.accent,
                    (_, true) => ink,
                    _ => soft,
                };
                icon(dc, sign, &place, Face::Icon, color);
            }
        }
        if at.last && !ends && !chosen {
            rule(
                dc,
                left,
                r.bottom - px(1).max(1),
                r.right - px(CARD_RIGHT + PAD) - left,
                false,
                look.line,
            );
        }
        scroll::paint(self.list.0, dc);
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

/// A shown value in the mono face, its digits and symbols each in a colour of their own.
fn coloured(dc: HDC, value: &[u16], r: &RECT, ink: u32) {
    let look = look();
    let mut at = *r;
    for (kind, run) in details::kinds(value) {
        let Some(run) = value.get(run) else { break };
        let color = match kind {
            CharKind::Letter => ink,
            CharKind::Digit => look.digit,
            CharKind::Symbol => look.symbol,
        };
        draw::units(
            dc,
            run,
            &at,
            Face::Mono,
            color,
            DT_SINGLELINE | DT_VCENTER | DT_NOPREFIX | DT_NOCLIP,
        );
        at.left += draw::measure(run, Face::Mono, None, DT_NOPREFIX).cx;
    }
}

/// The tags of one line, "a; b", each on a chip.
fn chips(dc: HDC, tags: &[u16], r: &RECT, chosen: bool) {
    let look = look();
    let mut left = r.left;
    for (i, tag) in String::from_utf16_lossy(tags).split("; ").enumerate() {
        let text: Vec<u16> = tag.encode_utf16().collect();
        let wide = draw::measure(&text, Face::Small, None, DT_NOPREFIX).cx + px(20);
        let at = rect(
            left,
            r.top + (r.bottom - r.top - px(22)) / 2,
            wide.min(r.right - left),
            px(22),
        );
        if i > 0 && at.right <= at.left {
            break;
        }
        let (area, ink) = match (look.contrast, chosen) {
            (true, false) => (look.content, look.text),
            (true, true) => (look.chosen, look.on_chosen),
            (false, false) => (look.chosen_idle, look.text),
            (false, true) => (look.content, look.text),
        };
        let edge = look.contrast.then_some((ink, px(1).max(1)));
        round(dc, &at, px(11), Some(area), edge);
        line(dc, tag, &inset(&at, px(6), 0), Face::Small, ink, DT_CENTER);
        left = at.right + px(6);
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
    // SAFETY: the arguments of this very call, from a subclass of this list.
    let result = unsafe {
        scroll::handle(window, msg, wp, lp, || {
            details_mouse(window, msg, wp, lp, id, from)
        })
    };
    if msg == WM_UPDATEUISTATE {
        Control(window).redraw();
    }
    result
}

unsafe fn details_mouse(window: HWND, msg: u32, wp: WPARAM, lp: LPARAM, id: usize, from: usize) -> LRESULT {
    // SAFETY: the list is destroyed before the last owner of its `Panes` goes (see `Panes::attach`).
    let panes = unsafe { &*(from as *const Panes) };
    let _scale = theme::scoped(window);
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
        // One of several leaves them all chosen: the menu is for all.
        if !listpick::is_chosen(list, at) {
            list.message(LB_SETCURSEL, at, 0);
            listpick::notify(list);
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
    let _scale = theme::scoped(window);
    // SAFETY: the arguments of this very call, from a subclass of this list.
    let result =
        unsafe { scroll::handle(window, msg, wp, lp, || plain_mouse(window, msg, wp, lp, id, from)) };
    if msg == WM_UPDATEUISTATE {
        Control(window).redraw();
    }
    result
}

/// The point of a mouse message of this list, on the screen.
fn on_screen(list: HWND, lp: LPARAM) -> POINT {
    let mut at = POINT {
        x: lp as i16 as i32,
        y: (lp >> 16) as i16 as i32,
    };
    // SAFETY: a plain query.
    unsafe { ClientToScreen(list, &mut at) };
    at
}

/// Where the sign of a place starts, from the left of its ground. A deep tree goes on in small
/// steps, so that the names keep their room.
fn sign_at(depth: i32) -> i32 {
    18 + depth.min(4) * 14 + (depth - 4).clamp(0, 6) * 5
}

/// The width of the arrow before the sign of a group with groups in it.
const ARROW: i32 = 14;

unsafe fn plain_mouse(window: HWND, msg: u32, wp: WPARAM, lp: LPARAM, id: usize, from: usize) -> LRESULT {
    // SAFETY: as in `details_list`.
    let panes = unsafe { &*(from as *const Panes) };
    if window == panes.entries.0
        // SAFETY: the arguments of this very call.
        && let Some(done) = unsafe { listpick::message(panes, msg, wp, lp) }
    {
        return done;
    }
    match msg {
        WM_LBUTTONDOWN | WM_LBUTTONDBLCLK => {
            if window == panes.places.0
                && theme::line_at(window, lp).is_some()
                && panes.place_at(lp).is_none()
            {
                return 0;
            }
            if window != panes.recent.0
                && let Some(line) = theme::line_at(window, lp)
            {
                if window == panes.places.0
                    && let Some(id) = panes.arrow_at(line, lp as i16 as i32)
                {
                    panes.wish(Wish::Turn(id));
                    return 0;
                }
                if window == panes.places.0
                    && msg == WM_LBUTTONDBLCLK
                    && let Some(id) = (panes.place_looks.borrow().get(line))
                        .filter(|p| p.closed.is_some())
                        .and_then(|p| p.group.clone())
                {
                    panes.wish(Wish::Turn(id));
                }
                if msg == WM_LBUTTONDOWN
                    && let Some(what) = panes.carried(window, line)
                {
                    // Choose the line now: the list would follow the mouse with its choice.
                    // SAFETY: the messages of a click, for this very list.
                    let done = unsafe {
                        let done = DefSubclassProc(window, msg, wp, lp);
                        DefSubclassProc(window, WM_LBUTTONUP, 0, lp);
                        done
                    };
                    panes.pick_up(window, lp, what, None);
                    return done;
                }
            }
        }
        // The other button ends a drag and nothing else: it comes up here too, and is no menu for
        // whatever is under the mouse.
        WM_RBUTTONDOWN if panes.drag.borrow().is_some() => {
            panes.end_drag();
            panes.muted.set(true);
            // SAFETY: a list of this thread.
            unsafe { SetCapture(window) };
            return 0;
        }
        WM_RBUTTONUP if panes.muted.take() => {
            // SAFETY: gives back what was taken above, if it is still held.
            unsafe {
                if GetCapture() == window {
                    ReleaseCapture();
                }
            }
            return 0;
        }
        WM_RBUTTONDOWN => choose_under_mouse(window, lp),
        WM_MOUSEMOVE if panes.drag.borrow().is_some() => {
            if wp & MK_LBUTTON == 0 {
                panes.end_drag();
            } else {
                panes.drag_to(on_screen(window, lp));
            }
            return 0;
        }
        WM_TIMER if wp == DRAG_TIMER => {
            panes.drag_tick();
            return 0;
        }
        WM_LBUTTONUP if panes.drag.borrow().is_some() => {
            match panes.take_drag() {
                Some(Drag {
                    moving: true,
                    what,
                    onto: Some(onto),
                    ..
                }) => panes.wish(Wish::Drop { what, onto }),
                Some(Drag {
                    moving: false,
                    alone: Some(id),
                    ..
                }) => panes.choose_alone(&id),
                _ => {}
            }
            return 0;
        }
        WM_CAPTURECHANGED | WM_CANCELMODE => {
            panes.muted.set(false);
            panes.end_drag();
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
    id: String,
    /// The group it is in.
    group: String,
    title: String,
    /// The user name, else the address.
    below: String,
    sign: Sign,
    /// For the columns of the table.
    user: String,
    url: String,
    changed: String,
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
    /// How many entries it lists; 0 is not written.
    pub count: usize,
    /// The heading above it.
    pub heading: Option<&'static str>,
    /// The group it stands for.
    pub group: Option<String>,
    /// Whether the groups in it are hidden; `None` when there are none.
    pub closed: Option<bool>,
}

/// What the mouse asks of the window in the list of groups.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Wish {
    /// Open a closed group, or close an open one.
    Turn(String),
    /// Open it, for what is dragged over it.
    Open(String),
    Drop {
        what: Carried,
        onto: String,
    },
}

/// What is dragged, by its number in the database. Nothing of it leaves the window.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Carried {
    /// The chosen ones, and the groups they are in.
    Entries {
        ids: Vec<String>,
        groups: Vec<String>,
    },
    Group(String),
}

/// The left button went down on a line, and may be dragging it.
struct Drag {
    what: Carried,
    /// It went down on one of several chosen entries: when it comes up without a drag, this one
    /// is chosen alone.
    alone: Option<String>,
    list: HWND,
    from: POINT,
    /// The mouse went far enough to mean it.
    moving: bool,
    /// Where the mouse is on the screen.
    at: POINT,
    /// The place under it, since when, and its group if that takes what is dragged.
    over: Option<usize>,
    since: Instant,
    onto: Option<String>,
}

/// The notification that tells the window that [`Panes::wishes`] has something.
pub const WISHES: u32 = 0x0F01;
pub const DRAG_TIMER: usize = 7;
/// The left button is down, in a mouse message.
pub const MK_LBUTTON: usize = 1;
/// A closed group opens when something is held over it for this long.
const OPEN_AFTER: Duration = Duration::from_millis(700);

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
/// A row of the table.
pub const ROW: i32 = 32;
/// From the bar above down to the line under the column heads (see the layout).
const STRIP_AND_HEADS: i32 = 44 + 28;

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
    /// The entries are a table, not a list: set by the layout.
    pub table: Cell<bool>,
    /// All groups, for what may be dropped where.
    folders: RefCell<Vec<GroupInfo>>,
    /// Entries and groups may be moved now.
    pub movable: Cell<bool>,
    drag: RefCell<Option<Drag>>,
    /// The right button ended a drag: it opens no menu when it comes up.
    muted: Cell<bool>,
    pub wishes: RefCell<Vec<Wish>>,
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
            table: Cell::new(false),
            folders: RefCell::default(),
            movable: Cell::new(false),
            drag: RefCell::default(),
            muted: Cell::new(false),
            wishes: RefCell::default(),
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

    /// The heights of the lines again, after the scale changed. The layout sets the rest.
    pub fn rescale(&self) {
        let height = |list: Control, line: usize, tall: i32| {
            list.message(LB_SETITEMHEIGHT, line, px(tall).min(255) as isize);
        };
        height(self.recent, 0, RECENT);
        let tall = if self.table.get() { ROW } else { ENTRY };
        height(self.entries, 0, tall);
        for (i, place) in self.place_looks.borrow().iter().enumerate() {
            let heading = if place.heading.is_some() { HEADING } else { 0 };
            height(self.places, i, PLACE + heading);
        }
    }

    /// The looks of the entries, in the order of their lines. `now` tells the expired ones.
    pub fn set_entries(&self, rows: &[EntrySummary], now: i64) {
        // Lines move under the mouse: entries that were held are let go.
        if (self.drag.borrow().as_ref()).is_some_and(|d| d.list == self.entries.0) {
            self.end_drag();
        }
        *self.entry_looks.borrow_mut() = rows
            .iter()
            .map(|r| {
                let of = |t: &Option<String>| t.as_deref().unwrap_or("").trim().to_owned();
                let (user, url) = (of(&r.user_name), of(&r.url));
                let url = listing::site(&url).to_owned();
                EntryLook {
                    id: r.id.clone(),
                    group: r.group_id.clone(),
                    title: of(&r.title),
                    below: if user.is_empty() {
                        url.clone()
                    } else {
                        user.clone()
                    },
                    sign: Sign::of(r.icon_id, &r.custom_icon_id),
                    user,
                    url,
                    // The day is enough in a column.
                    changed: r
                        .modified
                        .map(|at| localtime::text(at).split(' ').next().unwrap_or("").to_owned())
                        .unwrap_or_default(),
                    favorite: fields::is_favorite(&r.tags),
                    code: r.has_otp,
                    passkey: r.has_passkey,
                    expired: r.expires_at.is_some_and(|at| at <= now),
                }
            })
            .collect();
    }

    /// The lines on the left, and the heights they need: the lists with their `counts`, the
    /// groups that `tree` shows and the tags with how many entries have them.
    pub fn set_places(
        &self,
        folders: &[GroupInfo],
        tree: &Tree,
        tags: &[String],
        counts: &[usize],
        tagged: &[usize],
    ) {
        let lists = listing::LISTS
            .iter()
            .zip([
                theme::LIBRARY,
                theme::STAR,
                theme::CODE,
                theme::PASSKEY,
                theme::CLOCK,
            ])
            .enumerate()
            .map(|(i, (text, glyph))| PlaceLook {
                text: (*text).to_owned(),
                sign: Sign {
                    picture: None,
                    glyph: Some(glyph),
                },
                depth: 0,
                count: counts.get(i).copied().unwrap_or(0),
                heading: None,
                group: None,
                closed: None,
            });
        let shown = tree.shown(folders);
        let shown = (shown.into_iter()).filter_map(|at| folders.get(at).map(|g| (at, g)));
        let groups = shown.enumerate().map(|(i, (at, g))| PlaceLook {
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
            count: g.entry_count as usize,
            heading: (i == 0).then_some("Groups"),
            group: Some(g.id.clone()),
            closed: groups::has_below(folders, at).then(|| tree.is_closed(&g.id)),
        });
        let tags = tags.iter().enumerate().map(|(i, t)| PlaceLook {
            text: t.clone(),
            sign: Sign {
                picture: None,
                glyph: Some(theme::TAG),
            },
            depth: 0,
            count: tagged.get(i).copied().unwrap_or(0),
            heading: (i == 0).then_some("Tags"),
            group: None,
            closed: None,
        });
        let looks: Vec<_> = lists.chain(groups).chain(tags).collect();
        for (i, look) in looks.iter().enumerate() {
            let height = PLACE + if look.heading.is_some() { HEADING } else { 0 };
            self.places
                .message(LB_SETITEMHEIGHT, i, px(height).min(255) as isize);
        }
        *self.place_looks.borrow_mut() = looks;
        *self.folders.borrow_mut() = folders.to_vec();
        // Another group may be under the mouse now. Nothing takes a drop until the next tick
        // has looked, and has marked it.
        if let Some(drag) = self.drag.borrow_mut().as_mut() {
            (drag.over, drag.onto) = (None, None);
        }
    }

    /// What the line at this point of a list carries when it is dragged.
    pub fn carried(&self, list: HWND, line: usize) -> Option<Carried> {
        if !self.movable.get() {
            return None;
        }
        if list == self.entries.0 {
            let looks = self.entry_looks.try_borrow().ok()?;
            let lines = listpick::lines(self.entries);
            let (mut ids, mut groups) = (Vec::with_capacity(lines.len()), Vec::new());
            for entry in lines.into_iter().filter_map(|at| looks.get(at)) {
                ids.push(entry.id.clone());
                if !groups.contains(&entry.group) {
                    groups.push(entry.group.clone());
                }
            }
            return (!ids.is_empty()).then_some(Carried::Entries { ids, groups });
        }
        let id = self.place_looks.try_borrow().ok()?.get(line)?.group.clone()?;
        let folders = self.folders.try_borrow().ok()?;
        let group = folders.iter().find(|g| g.id == id)?;
        (group.parent_id.is_some() && !group.is_recycle_bin).then_some(Carried::Group(id))
    }

    /// The line on the left under the mouse. The heading above a line is part of the list's
    /// line, but not of what it stands for.
    pub fn place_at(&self, lp: LPARAM) -> Option<usize> {
        let at = theme::line_at(self.places.0, lp)?;
        let headed = (self.place_looks.try_borrow())
            .is_ok_and(|places| places.get(at).is_some_and(|p| p.heading.is_some()));
        if headed {
            let mut r = RECT::default();
            self.places.message(LB_GETITEMRECT, at, (&raw mut r) as isize);
            if ((lp >> 16) as i16 as i32) < r.bottom - px(PLACE) {
                return None;
            }
        }
        Some(at)
    }

    /// The group whose arrow is at this point of the list on the left.
    fn arrow_at(&self, line: usize, x: i32) -> Option<String> {
        let looks = self.place_looks.try_borrow().ok()?;
        let place = looks.get(line)?;
        place.closed?;
        // Any height of the line, and a little more than the arrow itself.
        let sign = px(8 + sign_at(place.depth));
        (sign - px(ARROW + 4)..sign)
            .contains(&x)
            .then(|| place.group.clone())
            .flatten()
    }

    fn wish(&self, wish: Wish) {
        self.wishes.borrow_mut().push(wish);
        // SAFETY: tells the window that holds the list; it answers later.
        unsafe {
            PostMessageW(
                GetParent(self.places.0),
                WM_COMMAND,
                self.ids.places | (WISHES as usize) << 16,
                self.places.0 as isize,
            )
        };
    }

    /// Follow the mouse with this from here on. Nothing is dragged until it has moved.
    pub fn pick_up(&self, list: HWND, lp: LPARAM, what: Carried, alone: Option<String>) {
        let from = on_screen(list, lp);
        // SAFETY: the mouse for a list of this thread. Before the drag is noted: the list may lose
        // the mouse first.
        unsafe { SetCapture(list) };
        *self.drag.borrow_mut() = Some(Drag {
            what,
            alone,
            list,
            from,
            moving: false,
            at: from,
            over: None,
            since: Instant::now(),
            onto: None,
        });
    }

    /// A press on one of several chosen entries: they stay chosen and may be dragged. `false`: it
    /// is a click like any other.
    pub fn press_chosen(&self, line: usize, lp: LPARAM) -> bool {
        let id = (self.entry_looks.try_borrow().ok()).and_then(|l| Some(l.get(line)?.id.clone()));
        let Some(id) = id else { return false };
        match self.carried(self.entries.0, line) {
            Some(what) => {
                // The list does not see this press, so it does not take the keyboard itself.
                self.entries.focus();
                self.pick_up(self.entries.0, lp, what, Some(id));
            }
            None => return false,
        }
        true
    }

    /// Choose this entry and no other, as a click does.
    fn choose_alone(&self, id: &str) {
        let line = (self.entry_looks.borrow().iter()).position(|e| e.id == *id);
        if let Some(line) = line {
            listpick::only(self.entries, line);
            listpick::notify(self.entries);
        }
    }

    /// Something is being dragged now.
    pub fn dragging(&self) -> bool {
        self.drag.borrow().as_ref().is_some_and(|d| d.moving)
    }

    /// The line of a group that would take what is dragged now.
    #[cfg(test)]
    pub fn drop_line(&self) -> Option<usize> {
        let drag = self.drag.borrow();
        drag.as_ref().filter(|d| d.moving && d.onto.is_some())?.over
    }

    /// Stop following the mouse. Returns what was dragged.
    fn take_drag(&self) -> Option<Drag> {
        let drag = self.drag.borrow_mut().take()?;
        // SAFETY: a timer and the capture of a list of this thread.
        unsafe {
            KillTimer(drag.list, DRAG_TIMER);
            // Another window may have the mouse by now.
            if GetCapture() == drag.list {
                ReleaseCapture();
            }
        }
        if drag.moving {
            self.places.redraw();
        }
        Some(drag)
    }

    /// Give up what is dragged, without dropping it.
    pub fn end_drag(&self) {
        self.take_drag();
    }

    /// The mouse is at this point of the screen while the button is down.
    fn drag_to(&self, at: POINT) {
        let mut slot = self.drag.borrow_mut();
        let Some(drag) = slot.as_mut() else { return };
        drag.at = at;
        if !drag.moving {
            if (at.x - drag.from.x).abs().max((at.y - drag.from.y).abs()) < px(5) {
                return;
            }
            drag.moving = true;
            // SAFETY: a timer of a list of this thread.
            unsafe { SetTimer(drag.list, DRAG_TIMER, 100, None) };
        }
        let mut p = at;
        // SAFETY: a plain query.
        unsafe { ScreenToClient(self.places.0, &mut p) };
        let over = self.place_at((p.y as isize) << 16 | (p.x as isize & 0xFFFF));
        let group = over.and_then(|line| self.place_looks.borrow().get(line)?.group.clone());
        let what = match &drag.what {
            Carried::Entries { groups, .. } => Dragged::EntriesIn(groups),
            Carried::Group(id) => Dragged::Group(id),
        };
        let onto = group.filter(|onto| groups::takes(&self.folders.borrow(), what, onto));
        if drag.over != over {
            drag.since = Instant::now();
        }
        let taken = onto.is_some();
        let changed = drag.over != over || drag.onto != onto;
        (drag.over, drag.onto) = (over, onto);
        drop(slot);
        // SAFETY: a cursor of Windows itself.
        unsafe {
            SetCursor(LoadCursorW(
                std::ptr::null_mut(),
                if taken { IDC_ARROW } else { IDC_NO },
            ))
        };
        if changed {
            self.places.redraw();
        }
    }

    /// While something is dragged: open the closed group it is held over, and move the list
    /// when it is held at an end of it.
    fn drag_tick(&self) {
        let Some((at, over, since)) = (self.drag.borrow().as_ref())
            .filter(|d| d.moving)
            .map(|d| (d.at, d.over, d.since))
        else {
            return;
        };
        // The lines may have changed under a mouse that rests.
        self.drag_to(at);
        let place = over.and_then(|line| {
            let looks = self.place_looks.borrow();
            looks.get(line).filter(|p| p.closed == Some(true))?.group.clone()
        });
        if let Some(id) = place
            && since.elapsed() >= OPEN_AFTER
        {
            self.wish(Wish::Open(id));
        }
        let (mut p, mut r) = (at, RECT::default());
        // SAFETY: plain queries of a list of this thread.
        unsafe {
            ScreenToClient(self.places.0, &mut p);
            GetClientRect(self.places.0, &mut r);
        }
        if (r.left..r.right).contains(&p.x) && (r.top..r.bottom).contains(&p.y) {
            let top = self.places.message(LB_GETTOPINDEX, 0, 0);
            let to = if p.y < px(24) {
                top - 1
            } else if p.y > r.bottom - px(24) {
                top + 1
            } else {
                top
            };
            if to != top && to >= 0 {
                self.places.message(LB_SETTOPINDEX, to as usize, 0);
                self.drag_to(at);
            }
        }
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
        self.end_drag();
        self.movable.set(false);
        self.wishes.borrow_mut().clear();
        self.folders.borrow_mut().clear();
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
        if item.itemAction == ODA_FOCUS && id < Part::App as usize && id != self.ids.entries {
            // The choice is drawn with the line; there is no dotted box to add. Among several
            // chosen entries the line of the keyboard has a ring.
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
        let chosen = item.itemState & ODS_SELECTED != 0;
        // Among the entries the line of the keyboard need not be the only one chosen, nor chosen
        // at all.
        let several = item.CtlID as usize == self.ids.entries;
        let keyboard = !several && chosen || several && item.itemState & ODS_FOCUS != 0;
        let ring = || {
            if keyboard && theme::focus_shown(item.hwndItem) {
                let color = match (look.contrast, chosen) {
                    (true, true) => look.on_chosen,
                    (true, false) => look.text,
                    _ => look.accent,
                };
                round(dc, r, px(6), None, Some((color, px(2).max(1))));
            }
        };
        if chosen {
            // Softer while the keyboard is somewhere else.
            // SAFETY: a plain query.
            let here = unsafe { GetFocus() } == item.hwndItem;
            let area = if here { look.chosen } else { look.chosen_idle };
            round(dc, r, px(6), Some(area), None);
            ring();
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
        ring();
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
        if self.table.get() {
            self.draw_row(dc, item, entry);
            scroll::paint(item.hwndItem, dc);
            return Some(());
        }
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
        scroll::paint(item.hwndItem, dc);
        Some(())
    }

    /// One entry as a row of the table.
    fn draw_row(&self, dc: HDC, item: &DRAWITEMSTRUCT, entry: &EntryLook) {
        let look = look();
        let r = item.rcItem;
        let back = inset(&r, px(6), px(1));
        // Every other row on a faint ground, to follow it across.
        if item.itemID % 2 == 1 && !look.contrast {
            round(dc, &back, px(5), Some(look.card), None);
        }
        let (ink, soft) = self.ground(dc, item, &back);
        let columns = listing::columns((r.right - r.left) * 96 / theme::dpi() - 12)
            .map(|(x, w)| (r.left + px(6 + x), px(w)));
        let cell = |column: usize, lead: i32| {
            let (x, w) = columns.get(column).copied().unwrap_or_default();
            rect(x + lead, r.top, w - lead - px(8), r.bottom - r.top)
        };
        let tile = rect(
            r.left + px(14),
            r.top + (r.bottom - r.top - px(20)) / 2,
            px(20),
            px(20),
        );
        self.tile(dc, &tile, &entry.title, &entry.sign);
        let mut title = cell(0, px(36));
        for (on, glyph, warn) in [
            (entry.passkey, theme::PASSKEY, false),
            (entry.code, theme::CODE, false),
            (entry.favorite, theme::STAR_FULL, false),
            (entry.expired, theme::WARNING, true),
        ] {
            if on {
                let at = rect(title.right - px(14), r.top, px(14), r.bottom - r.top);
                let color = if warn && !look.contrast { look.danger } else { soft };
                icon(dc, glyph, &at, Face::SmallIcon, color);
                title.right -= px(18);
            }
        }
        let name = if entry.title.is_empty() {
            "Untitled"
        } else {
            &entry.title
        };
        line(dc, name, &title, Face::Strong, ink, 0);
        line(dc, &entry.user, &cell(1, px(8)), Face::Body, ink, 0);
        line(dc, &entry.url, &cell(2, px(8)), Face::Body, soft, 0);
        line(dc, &entry.changed, &cell(3, px(8)), Face::Small, soft, 0);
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
                own.top - r.top - px(10),
            );
            line(dc, heading, &at, Face::SmallStrong, look.quiet, 0);
        }
        let back = inset(&own, px(8), px(1));
        let (ink, soft) = self.ground(dc, item, &back);
        let chosen = item.itemState & ODS_SELECTED != 0;
        let takes = |d: &Drag| d.moving && d.onto.is_some() && d.over == Some(item.itemID as usize);
        if self
            .drag
            .try_borrow()
            .is_ok_and(|d| d.as_ref().is_some_and(takes))
        {
            // What is dragged would land here.
            let mark = if chosen { ink } else { look.accent };
            round(dc, &back, px(6), None, Some((mark, px(2).max(1))));
        }
        if chosen && !look.contrast {
            // The mark of the chosen place, as in Windows' own side bars.
            let tall = px(16);
            let mark = rect(
                back.left,
                own.top + (own.bottom - own.top - tall) / 2,
                px(3),
                tall,
            );
            round(dc, &mark, px(2), Some(look.accent), None);
        }
        let sign = rect(
            back.left + px(sign_at(place.depth)),
            own.top,
            px(18),
            own.bottom - own.top,
        );
        if let Some(closed) = place.closed {
            let arrow = rect(sign.left - px(ARROW), own.top, px(ARROW), own.bottom - own.top);
            let glyph = if closed { theme::UNFOLD } else { theme::FOLD };
            icon(dc, glyph, &arrow, Face::Sign(px(9)), soft);
        }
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
        let left = sign.right + px(8);
        let mut end = back.right - px(8);
        if place.count > 0 {
            let text: Vec<u16> = place.count.to_string().encode_utf16().collect();
            let wide = draw::measure(&text, Face::Small, None, DT_NOPREFIX).cx;
            let at = rect(end - wide, own.top, wide, own.bottom - own.top);
            draw::units(
                dc,
                &text,
                &at,
                Face::Small,
                soft,
                DT_SINGLELINE | DT_VCENTER | DT_NOPREFIX,
            );
            // Close: at the smallest width the longest name of a list only just fits.
            end = at.left - px(3);
        }
        line(
            dc,
            &place.text,
            &rect(left, own.top - px(1), end - left, own.bottom - own.top),
            if chosen { Face::Strong } else { Face::Body },
            ink,
            0,
        );
        scroll::paint(item.hwndItem, dc);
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
            // A contrast theme has one colour for lines and levels: what is off is an outline.
            if on || !look.contrast {
                round(dc, &at, px(2), Some(if on { color } else { look.line }), None);
            } else {
                round(dc, &at, px(2), None, Some((look.line, px(1).max(1))));
            }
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
                if self.table.get() {
                    let y = e.bar + px(STRIP_AND_HEADS) - thin;
                    rule(dc, e.first + thin, y, e.second - e.first - thin, false, look.line);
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
