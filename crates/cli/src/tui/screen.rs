//! Drawing at absolute cell positions. Only fixed styles and numeric positions can emit ANSI.
//! Untrusted text (including paths and pasted text) goes through `put`.
use super::theme::{Ink, Theme};
use kpz_ffi::desktop::looks::{CharKind, runs};
use std::fmt::Write;
use unicode_width::UnicodeWidthChar;
use zeroize::Zeroizing;

/// What a click or the wheel finds at a place of the screen.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(super) enum Hit {
    /// A whole part, for the wheel.
    SidePane,
    EntryPane,
    DetailPane,
    /// A place of the sidebar, an entry, a line of a list or a recovery copy.
    Side(usize),
    Entry(usize),
    Item(usize),
    /// A field or line of the unlock page, a sheet or the entry form.
    Field(usize),
}

#[derive(Clone, Copy)]
pub(super) struct Region {
    pub x: usize,
    pub y: usize,
    pub width: usize,
    pub hit: Hit,
}

pub(super) struct Screen {
    pub out: Zeroizing<String>,
    pub width: usize,
    pub height: usize,
    pub theme: Theme,
    pub hits: Vec<Region>,
}

fn printable(c: char, newline: char) -> char {
    match c {
        '\n' => newline,
        '\u{061c}' | '\u{200e}'..='\u{200f}' | '\u{2028}'..='\u{202e}' | '\u{2066}'..='\u{2069}' => '�',
        c if c.is_control() => '�',
        _ => c,
    }
}

pub(super) fn cells(c: char) -> usize {
    printable(c, ' ').width().unwrap_or(1)
}

/// How many columns a text takes.
pub(super) fn width_of(text: &str) -> usize {
    text.chars().map(cells).sum()
}

/// `text` in lines of at most `width` columns, broken between words where it can be. Slices of
/// the text: nothing is copied.
pub(super) fn wrapped(text: &str, width: usize) -> Vec<&str> {
    let width = width.max(2);
    let mut lines = Vec::new();
    let mut rest = text;
    loop {
        let mut used = 0;
        let mut end = rest.len();
        let mut space = None;
        for (i, c) in rest.char_indices() {
            used += cells(c);
            if used > width {
                end = i;
                if c == ' ' {
                    space = Some(i);
                }
                break;
            }
            if c == ' ' {
                space = Some(i);
            }
        }
        let cut = if end < rest.len() {
            space.unwrap_or(end)
        } else {
            end
        };
        let (line, next) = rest.split_at_checked(cut).unwrap_or((rest, ""));
        lines.push(line.trim_end_matches(' '));
        rest = if end < rest.len() {
            next.trim_start_matches(' ')
        } else {
            next
        };
        if rest.is_empty() {
            return lines;
        }
    }
}

impl Screen {
    fn style(&mut self, x: usize, y: usize, ink: Ink) {
        let shown = self.theme.sgr(ink);
        let _ = write!(self.out, "\x1b[{};{}H\x1b[0;{shown}m", y + 1, x + 1);
    }

    /// As much of `text` as fits in `left` columns; the columns still free.
    fn push(&mut self, text: &str, mut left: usize) -> usize {
        let newline = self.theme.glyphs().newline;
        for c in text.chars().map(|c| printable(c, newline)).take(left * 8) {
            let w = c.width().unwrap_or(1);
            if w > left {
                return 0;
            }
            self.out.push(c);
            left -= w;
        }
        left
    }

    pub fn put(&mut self, x: usize, y: usize, width: usize, ink: Ink, text: &str) {
        if x >= self.width || y >= self.height {
            return;
        }
        self.style(x, y, ink);
        let left = self.push(text, width.min(self.width - x));
        // A row or a field is filled to its end.
        if matches!(ink, Ink::Selected | Ink::Field) {
            self.out.extend(std::iter::repeat_n(' ', left));
        }
    }

    /// One line of a list. A mark at its end says when it was longer.
    pub fn cut(&mut self, x: usize, y: usize, width: usize, ink: Ink, text: &str) {
        self.put(x, y, width, ink, text);
        let mut used = 0;
        let long = text.chars().any(|c| {
            used += cells(c);
            used > width
        });
        if long && width > 1 {
            let more = self.theme.glyphs().more;
            self.put(x + width - 1, y, 1, ink, more);
        }
    }

    /// Text that ends at column `end`, when there is room for it after `from`.
    pub fn right(&mut self, from: usize, y: usize, end: usize, ink: Ink, text: &str) {
        let used = width_of(text);
        if from + used <= end {
            self.put(end - used, y, used, ink, text);
        }
    }

    /// A shown password: digits and symbols in their own colours. The pieces follow each
    /// other without a move of the cursor and are slices of the caller's wiped buffer.
    pub fn colored(&mut self, x: usize, y: usize, width: usize, text: &str) {
        if x >= self.width || y >= self.height {
            return;
        }
        let mut left = width.min(self.width - x);
        let _ = write!(self.out, "\x1b[{};{}H", y + 1, x + 1);
        for (kind, range) in runs(text) {
            let ink = match kind {
                CharKind::Letter => Ink::Bold,
                CharKind::Digit => Ink::Digit,
                CharKind::Symbol => Ink::Symbol,
            };
            let shown = self.theme.sgr(ink);
            let _ = write!(self.out, "\x1b[0;{shown}m");
            left = self.push(text.get(range).unwrap_or_default(), left);
            if left == 0 {
                break;
            }
        }
    }

    pub fn region(&mut self, x: usize, y: usize, width: usize, hit: Hit) {
        self.hits.push(Region { x, y, width, hit });
    }

    fn across(&mut self, x: usize, y: usize, width: usize, ink: Ink) {
        let line = self.theme.glyphs().across.repeat(width);
        self.put(x, y, width, ink, &line);
    }

    /// A frame with its title in the top line, and something at the right of it.
    pub fn frame(&mut self, area: Area, title: &str, end: &str, active: bool) {
        let Area { x, y, w, h } = area;
        if w < 4 || h < 2 {
            return;
        }
        let g = self.theme.glyphs();
        let [tl, tr, bl, br] = g.corners;
        let ink = if active { Ink::Accent } else { Ink::Dim };
        self.across(x + 1, y, w - 2, ink);
        self.across(x + 1, y + h - 1, w - 2, ink);
        for (cx, cy, corner) in [
            (x, y, tl),
            (x + w - 1, y, tr),
            (x, y + h - 1, bl),
            (x + w - 1, y + h - 1, br),
        ] {
            self.put(cx, cy, 1, ink, corner);
        }
        for row in y + 1..y + h - 1 {
            self.put(x, row, 1, ink, g.down);
            self.put(x + w - 1, row, 1, ink, g.down);
        }
        let mut taken = 0;
        if !title.is_empty() {
            let room = w - 4;
            taken = width_of(title).min(room);
            let head = if active { Ink::Heading } else { Ink::Bold };
            self.put(x + 1, y, 1, ink, " ");
            self.cut(x + 2, y, room, head, title);
            self.put(x + 2 + taken, y, 1, ink, " ");
            taken += 2;
        }
        let used = width_of(end);
        if used > 0 && taken + used + 5 <= w {
            let at = x + w - used - 4;
            self.put(at, y, 1, ink, " ");
            self.put(at + 1, y, used, Ink::Dim, end);
            self.put(at + 1 + used, y, 1, ink, " ");
        }
    }

    /// A line across a frame.
    pub fn divider(&mut self, area: Area, y: usize, active: bool) {
        let g = self.theme.glyphs();
        let ink = if active { Ink::Accent } else { Ink::Dim };
        self.across(area.x + 1, y, area.w.saturating_sub(2), ink);
        self.put(area.x, y, 1, ink, g.joints[0]);
        self.put(area.x + area.w.saturating_sub(1), y, 1, ink, g.joints[1]);
    }

    /// Fixed texts, or names, broken between words, down to line `bottom`. The next free line.
    pub fn prose(
        &mut self,
        x: usize,
        mut y: usize,
        width: usize,
        bottom: usize,
        ink: Ink,
        text: &str,
    ) -> usize {
        for line in wrapped(text, width) {
            if y >= bottom {
                let more = self.theme.glyphs().more;
                let last = bottom.saturating_sub(1);
                self.put(x + width.saturating_sub(1), last, 1, Ink::Warn, more);
                return y;
            }
            self.put(x, y, width, ink, line);
            y += 1;
        }
        y
    }

    /// A shown value in full, wrapped at cell boundaries. Never allocates a second copy of it,
    /// and says so when it does not fit: a partial password must not pass for the whole one.
    /// The next free line, or `None` when it was cut.
    pub fn secret(
        &mut self,
        x: usize,
        mut y: usize,
        width: usize,
        bottom: usize,
        mut text: &str,
    ) -> Option<usize> {
        while y < bottom {
            let mut used = 0;
            let mut end = 0;
            for c in text.chars().take(width * 8) {
                used += cells(c);
                if used > width {
                    break;
                }
                end += c.len_utf8();
            }
            let (line, rest) = text.split_at_checked(end)?;
            self.colored(x, y, width, line);
            y += 1;
            if rest.is_empty() {
                return Some(y);
            }
            if line.is_empty() {
                return None;
            }
            text = rest;
        }
        None
    }

    /// A bar of `width` cells with `full` of them filled.
    pub fn bar(&mut self, x: usize, y: usize, width: usize, full: usize, ink: Ink) {
        let g = self.theme.glyphs();
        let full = full.min(width);
        self.put(x, y, full, ink, &g.full.repeat(full));
        self.put(x + full, y, width - full, Ink::Dim, &g.empty.repeat(width - full));
    }
}

/// A rectangle of the screen.
#[derive(Clone, Copy)]
pub(super) struct Area {
    pub x: usize,
    pub y: usize,
    pub w: usize,
    pub h: usize,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn words_wrap_and_long_ones_break() {
        assert_eq!(wrapped("one two three", 7), ["one two", "three"]);
        assert_eq!(wrapped("abcdefgh ij", 4), ["abcd", "efgh", "ij"]);
        assert_eq!(wrapped("東京東京", 4), ["東京", "東京"]);
        assert_eq!(wrapped("", 4), [""]);
    }
}
