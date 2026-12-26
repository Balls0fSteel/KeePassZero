//! Draw using absolute cell coordinates. Only fixed styles and numeric positions
//! can emit ANSI. Untrusted text (including paths and pasted text) goes through put.
use super::input::{Field, Kind};
use super::{App, Input, LISTS, Page, Reveal, Target, list, now, sheet::Cell};
use kpz_ffi::desktop::{fields, history, otpsetup, passgen};
use std::fmt::Write;
use unicode_width::UnicodeWidthChar;
use zeroize::Zeroizing;

/// Styles that read on a dark and on a light background, in the 16 basic colours. Every
/// choice also has a sign of its own, see `plain`.
const HEAD: &str = "1;97;44";
const FOCUS: &str = "30;46";
/// The chosen row of a part that has not the focus.
const CHOSEN: &str = "97;100";
const ACCENT: &str = "1;36";
const KEY: &str = "1";
const DIM: &str = "2";
/// Not yellow, which nobody can read on white.
const WARN: &str = "1;35";
const BOX: &str = "4";
const NORMAL: &str = "0";
/// Before the chosen row of a list.
const POINTER: &str = "› ";

/// The same without colours, for NO_COLOR (no-color.org).
fn plain(style: &str) -> &str {
    match style {
        HEAD => "1;7",
        FOCUS => "7",
        CHOSEN => "1;4",
        ACCENT | WARN => "1",
        style => style,
    }
}

fn printable(c: char) -> char {
    match c {
        '\n' => '↵',
        '\u{061c}' | '\u{200e}'..='\u{200f}' | '\u{2028}'..='\u{202e}' | '\u{2066}'..='\u{2069}' => '�',
        c if c.is_control() => '�',
        _ => c,
    }
}

struct Screen {
    out: Zeroizing<String>,
    width: usize,
    height: usize,
    plain: bool,
}

impl Screen {
    fn put(&mut self, x: usize, y: usize, width: usize, style: &'static str, text: &str) {
        if x >= self.width || y >= self.height {
            return;
        }
        let shown = if self.plain { plain(style) } else { style };
        let _ = write!(self.out, "\x1b[{};{}H\x1b[0;{shown}m", y + 1, x + 1);
        let mut left = width.min(self.width - x);
        for c in text.chars().map(printable).take(left * 8) {
            let w = c.width().unwrap_or(1);
            if w > left {
                break;
            }
            self.out.push(c);
            left -= w;
        }
        if [FOCUS, HEAD, CHOSEN, BOX].contains(&style) {
            self.out.extend(std::iter::repeat_n(' ', left));
        }
    }
    /// One line of a list. A mark at its end says when it was longer.
    fn cut(&mut self, x: usize, y: usize, width: usize, style: &'static str, text: &str) {
        self.put(x, y, width, style, text);
        let mut cells = text.chars().map(|c| printable(c).width().unwrap_or(1));
        let long = cells
            .try_fold(0, |used, w| (used + w <= width).then_some(used + w))
            .is_none();
        if long && width > 1 {
            self.put(x + width - 1, y, 1, style, "…");
        }
    }
    /// Text at the right end of a space, over what is there.
    fn right(&mut self, x: usize, y: usize, width: usize, style: &'static str, text: &str) {
        let used: usize = text.chars().map(|c| printable(c).width().unwrap_or(1)).sum();
        if used < width {
            self.put(x + width - used, y, used, style, text);
        }
    }
    /// A row of a list: chosen or not, with something at the right end.
    #[allow(clippy::too_many_arguments)]
    fn row(&mut self, x: usize, y: usize, width: usize, style: &'static str, text: &str, end: &str) {
        let pointer = if style == NORMAL { "" } else { POINTER };
        self.put(x, y, width, style, pointer);
        let used: usize = end.chars().filter_map(|c| c.width()).sum();
        // Room for the text and a gap.
        let fits = !end.is_empty() && used + 14 < width;
        let space = width.saturating_sub(if fits { used + 4 } else { 2 });
        self.cut(x + 2, y, space, style, text);
        if fits {
            self.right(x, y, width - 1, if style == NORMAL { DIM } else { style }, end);
        }
    }
    fn rule(&mut self, y: usize) {
        self.put(0, y, self.width, DIM, &"─".repeat(self.width));
    }
    fn divide(&mut self, x: usize) {
        for y in 2..self.height - 3 {
            self.put(x, y, 1, DIM, "│");
        }
    }
    /// The keys at the bottom: "Key What" three spaces apart. What does not fit is left out
    /// whole, so the most needed ones come first.
    fn keys(&mut self, y: usize, text: &str) {
        let mut x = 1;
        for pair in text.split("   ") {
            let (key, what) = pair.split_once(' ').unwrap_or((pair, ""));
            let (k, w) = (key.chars().count(), what.chars().count());
            if x + k + 1 + w > self.width {
                break;
            }
            self.put(x, y, k, KEY, key);
            self.put(x + k + 1, y, w, DIM, what);
            x += k + w + 4;
        }
    }
    /// Wrap at cell boundaries and signal any truncation. Never allocate a
    /// second copy of a revealed value or silently show a partial password.
    fn wrap(&mut self, x: usize, mut y: usize, style: &'static str, mut text: &str) -> usize {
        let width = self.width - x;
        while y < self.height - 3 {
            let mut used = 0;
            let mut end = 0;
            for c in text.chars().take(width * 8) {
                used += printable(c).width().unwrap_or(1);
                if used > width {
                    break;
                }
                end += c.len_utf8();
            }
            let Some((line, rest)) = text.split_at_checked(end) else {
                break;
            };
            self.put(x, y, width, style, line);
            y += 1;
            if rest.is_empty() {
                return y;
            }
            text = rest;
        }
        if style == FOCUS {
            self.put(x, 3, width, WARN, "Value clipped · resize");
        } else {
            self.put(self.width - 1, y - 1, 1, WARN, "…");
        }
        y
    }
    /// Fixed texts, broken between words.
    fn prose(&mut self, x: usize, mut y: usize, style: &'static str, text: &str) -> usize {
        let width = self.width - x;
        let mut line = String::new();
        for word in text.split(' ') {
            let used: usize = line.chars().chain(word.chars()).filter_map(|c| c.width()).sum();
            if !line.is_empty() && used + 1 > width {
                y = self.wrap(x, y, style, &line);
                line.clear();
            }
            if y >= self.height - 3 {
                return y;
            }
            if !line.is_empty() {
                line.push(' ');
            }
            line.push_str(word);
        }
        self.wrap(x, y, style, &line)
    }
    fn line(&mut self, y: usize, style: &'static str, text: &str) {
        self.put(1, y, self.width, style, text);
    }
    fn label_width(&self) -> usize {
        if self.width < 50 { 11 } else { 16 }
    }
    fn field(&mut self, y: usize, name: &str, input: &Input, secret: bool, focus: bool, hint: &str) {
        let start = self.label_width();
        self.put(1, y, start - 2, if focus { FOCUS } else { ACCENT }, name);
        let space = self.width - start - 1;
        let ink = if focus { BOX } else { NORMAL };
        if focus {
            self.put(start, y, space, BOX, "");
        }
        if input.value.is_empty() && !hint.is_empty() {
            self.put(start, y, space, DIM, hint);
        }
        let mut col = start;
        if secret {
            if !input.value.is_empty() {
                self.put(start, y, 8, ink, "********");
                col += 8;
            }
        } else {
            let mut used = 0;
            let mut begin = input.cursor;
            for (i, c) in input.before().char_indices().rev().take(space * 8) {
                let w = printable(c).width().unwrap_or(1);
                if used + w >= space {
                    break;
                }
                used += w;
                begin = i;
            }
            self.put(
                start,
                y,
                used,
                ink,
                input.before().get(begin..).unwrap_or_default(),
            );
            col += used;
            let after = self.width.saturating_sub(col + 1 + usize::from(focus));
            self.put(col + usize::from(focus), y, after, ink, input.after());
        }
        if focus {
            self.put(col, y, 1, FOCUS, " ");
        }
    }
}

fn first(selected: usize, count: usize, height: usize) -> usize {
    selected
        .saturating_sub(height / 2)
        .min(count.saturating_sub(height))
}

fn group(app: &App, i: usize) -> &str {
    match LISTS.get(i) {
        Some(name) => name,
        None => app
            .reader
            .as_ref()
            .and_then(|r| r.groups.get(i - LISTS.len()))
            .map_or("", |g| &g.name),
    }
}

/// How many entries a list or a group holds.
fn count(app: &App, i: usize) -> usize {
    let Some(r) = &app.reader else { return 0 };
    let live = |test: &dyn Fn(&&kpz_ffi::EntrySummary) -> bool| r.entries.iter().filter(test).count();
    match i {
        0 => r.entries.len(),
        1 => live(&|e| e.has_otp),
        2 => live(&|e| fields::is_favorite(&e.tags)),
        3 => (r.all.iter().filter(|g| g.in_recycle_bin || g.is_recycle_bin))
            .map(|g| g.entry_count as usize)
            .sum(),
        i => r
            .groups
            .get(i - LISTS.len())
            .map_or(0, |g| g.entry_count as usize),
    }
}

/// Every key, for the help page. An empty key starts a part.
const HELP: [(&str, &str); 45] = [
    ("", "Move around"),
    ("↑↓ j k", "Move"),
    ("Tab", "Groups or entries"),
    ("PgUp PgDn", "Jump"),
    ("Home End", "First or last"),
    ("Enter", "Details"),
    ("Esc", "Back"),
    ("/", "Search"),
    ("?", "This page"),
    ("", "Entry"),
    ("p", "Show the password"),
    ("t", "Show the time code"),
    ("c", "Copy or show a value"),
    ("e", "Edit"),
    ("n", "New entry"),
    ("d", "Delete"),
    ("y", "Duplicate"),
    ("m", "Move to a group"),
    ("f", "Favorite on or off"),
    ("o", "Set up a time code"),
    ("h", "Earlier versions"),
    ("a", "Attachments"),
    ("x", "Restore a recovered copy"),
    ("", "Groups, in the group list"),
    ("g", "Add a group"),
    ("r", "Rename the group"),
    ("m", "Move the group"),
    ("d", "Delete the group"),
    ("", "Database"),
    ("u U", "Undo, redo"),
    ("w", "Password health"),
    ("i", "Import"),
    ("X", "Export CSV"),
    ("S", "Database settings"),
    ("K", "Change master key"),
    ("E", "Empty the recycle bin"),
    ("Ctrl+O", "Open another file"),
    ("Ctrl+L", "Lock"),
    ("Ctrl+R", "Recover a backup"),
    ("Ctrl+Z", "Suspend"),
    ("Ctrl+C", "Exit"),
    ("", "In a form"),
    ("Tab", "Next field"),
    ("Ctrl+S", "Save"),
    ("Ctrl+U", "Clear the input"),
];
const FORM: [(&str, &str); 5] = [
    ("Ctrl+G", "Generate a password"),
    ("Ctrl+J", "New line in notes"),
    ("Ctrl+N", "Add a field"),
    ("Ctrl+T", "Protect it or not"),
    ("Ctrl+D", "Remove a field or secret"),
];
const NOTES: [&str; 3] = [
    "Search looks in titles, names, URLs, notes, tags and fields. More terms narrow it. tag:work, title:, user:, url:, notes: and -word are understood.",
    "Secrets hide after 10 seconds. The app locks after 5 minutes without a key.",
    "Copying uses the terminal's clipboard (OSC 52). It is cleared after 30 seconds, at lock and at exit. Some terminals ignore both, and a clipboard history can keep a copy. Not in tmux or screen.",
];

enum Line {
    Empty,
    Head(&'static str),
    Keys(Vec<(&'static str, &'static str)>),
    Text(String),
}

/// The help page for this many columns.
fn help(width: usize) -> Vec<Line> {
    let across = (width / 38).clamp(1, 3);
    let mut lines: Vec<Line> = Vec::new();
    for &(key, what) in HELP.iter().chain(&FORM) {
        match lines.last_mut() {
            _ if key.is_empty() => {
                if !lines.is_empty() {
                    lines.push(Line::Empty);
                }
                lines.push(Line::Head(what));
            }
            Some(Line::Keys(row)) if row.len() < across => row.push((key, what)),
            _ => lines.push(Line::Keys(vec![(key, what)])),
        }
    }
    for note in NOTES {
        lines.push(Line::Empty);
        let mut line = String::new();
        for word in note.split(' ') {
            if !line.is_empty() && line.chars().count() + word.chars().count() + 3 > width {
                lines.push(Line::Text(std::mem::take(&mut line)));
            }
            if !line.is_empty() {
                line.push(' ');
            }
            line.push_str(word);
        }
        lines.push(Line::Text(line));
    }
    lines
}

/// How many columns are drawn in a terminal of `width`: a full last one would wrap.
fn drawn(width: usize) -> usize {
    width.saturating_sub(1).min(500)
}

/// The lines of the help page in a terminal of `width` columns.
pub(super) fn help_length(width: usize) -> usize {
    help(drawn(width)).len()
}

fn draw_help(s: &mut Screen, scroll: usize) {
    let h = s.height - 4;
    let lines = help(s.width);
    let across = (s.width / 38).clamp(1, 3);
    let from = scroll.min(lines.len().saturating_sub(h));
    for (y, line) in lines.iter().skip(from).take(h).enumerate() {
        match line {
            Line::Empty => {}
            Line::Head(text) => s.line(y + 1, ACCENT, text),
            Line::Text(text) => s.line(y + 1, DIM, text),
            Line::Keys(row) => {
                for (i, (key, what)) in row.iter().enumerate() {
                    let x = 1 + i * (s.width / across);
                    s.put(x, y + 1, 10, KEY, key);
                    s.put(x + 11, y + 1, 26, NORMAL, what);
                }
            }
        }
    }
}

/// A value to show, read only while it is drawn.
fn revealed(a: &App, what: &Reveal) -> Option<Zeroizing<String>> {
    let vault = &a.reader.as_ref()?.vault;
    let id = a.row()?.id.clone();
    let bytes = match what {
        Reveal::Password => vault.resolve(id, "Password".to_owned()),
        Reveal::Value(name) => vault.resolve(id, name.clone()),
        Reveal::Version(index) => vault.reveal_history(id, *index, "Password".to_owned()),
        Reveal::Code => {
            let code = vault.totp(id, now()).ok()??;
            let code = (code.period, Zeroizing::new(code.code));
            return (code.0 > 0).then(|| Zeroizing::new(otpsetup::grouped(&code.1)));
        }
    }
    .ok()?;
    String::from_utf8(bytes)
        .map_err(|e| drop(Zeroizing::new(e.into_bytes())))
        .ok()
        .map(Zeroizing::new)
}

/// The label and the value of `a.reveal`. Returns the next free line.
fn draw_reveal(s: &mut Screen, a: &App, x: usize, y: usize) -> usize {
    let Some((what, at)) = &a.reveal else { return y };
    let left = super::REVEAL.saturating_sub(at.elapsed()).as_secs() + 1;
    let width = s.width - x;
    let label = match what {
        Reveal::Password => format!("Password · hides in {left}s"),
        Reveal::Version(_) => format!("Old password · hides in {left}s"),
        Reveal::Value(name) => format!("{} · hides in {left}s", spoken(name)),
        Reveal::Code => {
            let period = a
                .reader
                .as_ref()
                .zip(a.row())
                .and_then(|(r, row)| r.vault.totp(row.id.clone(), now()).ok()?);
            match period {
                Some(code) if code.period > 0 => {
                    drop(Zeroizing::new(code.code));
                    let full = (10 * code.remaining).div_ceil(code.period).min(10) as usize;
                    let bar = "█".repeat(full) + &"░".repeat(10 - full);
                    format!("Time code · {bar} {}s", code.remaining)
                }
                _ => "Time code".to_owned(),
            }
        }
    };
    s.put(x, y, width, WARN, &label);
    // Prevent String growth freeing a buffer containing a reveal.
    s.out.reserve(s.height * (width * 32 + 192) + 1024);
    match revealed(a, what) {
        Some(value) => s.wrap(x, y + 1, FOCUS, &value),
        None => {
            s.put(x, y + 1, width, WARN, "Unavailable");
            y + 2
        }
    }
}

/// What people call the standard fields.
pub(super) fn spoken(name: &str) -> &str {
    match name {
        "UserName" => "Username",
        "URL" => "Website",
        name => name,
    }
}

/// The lines of the details, in order.
pub(super) fn details(a: &App) -> Vec<(String, String)> {
    let Some(entry) = a
        .reader
        .as_ref()
        .and_then(|r| r.vault.entry(a.row()?.id.clone()).ok())
    else {
        return Vec::new();
    };
    let mut lines: Vec<(String, String)> = entry
        .fields
        .iter()
        // An empty one says nothing. The title stays, so that there is always one.
        .filter(|f| f.has_value && !fields::is_managed(&f.name) || f.name == "Title")
        .map(|f| {
            let value = match &f.value {
                _ if f.sensitive => "********",
                Some(value) => value,
                None => "",
            };
            (spoken(&f.name).to_owned(), value.to_owned())
        })
        .collect();
    let mut add = |name: &str, value: String| lines.push((name.to_owned(), value));
    add("Group", entry.group_path.join(" / "));
    if fields::is_favorite(&entry.tags) {
        add("Favorite", "Yes".to_owned());
    }
    let tags = fields::shown_tags(&entry.tags);
    if !tags.is_empty() {
        add("Tags", tags.join(", "));
    }
    if entry.has_otp && !matches!(a.reveal, Some((Reveal::Code, _))) {
        add("Time code", "t to show".into());
    }
    if entry.has_passkey {
        add("Passkey", "Yes".into());
    }
    if let Some(at) = entry.expires_at {
        let name = if at <= now() { "Expired" } else { "Expires" };
        add(name, history::time_text(Some(at)));
    }
    if !entry.attachments.is_empty() {
        add("Attachments", format!("{} · a to list", entry.attachments.len()));
    }
    if entry.history_count > 0 {
        add("History", format!("{} · h to list", entry.history_count));
    }
    lines
}

fn draw_list(s: &mut Screen, a: &App) {
    let Some(list) = &a.list else { return };
    let entry = matches!(
        list.kind,
        list::Kind::Values(_)
            | list::Kind::History(_)
            | list::Kind::Attachments(_)
            | list::Kind::MoveEntry(_)
    );
    let title = match list.kind {
        list::Kind::MoveGroup(_) => a.selected_group().map(|g| g.name.as_str()),
        _ => a.row().filter(|_| entry).and_then(|r| r.title.as_deref()),
    };
    s.line(1, ACCENT, title.filter(|t| !t.is_empty()).unwrap_or(list.title()));
    let h = s.height - 5;
    let below = match list.kind {
        list::Kind::MoveEntry(_) | list::Kind::MoveGroup(_) => 0,
        _ => (h / 2).min(9),
    };
    if list.items.is_empty() {
        s.line(2, DIM, "Nothing here");
    }
    let rows = h - below;
    for (y, (i, item)) in list
        .items
        .iter()
        .enumerate()
        .skip(first(list.at, list.items.len(), rows))
        .take(rows)
        .enumerate()
    {
        let style = if i == list.at { FOCUS } else { NORMAL };
        s.row(0, y + 2, s.width, style, &item.text, "");
    }
    if below == 0 {
        return;
    }
    let mut y = 2 + list.items.len().clamp(1, rows) + 1;
    if a.reveal.is_some() {
        draw_reveal(s, a, 1, y);
        return;
    }
    if y < s.height - 3 && !list.note.is_empty() {
        y = s.prose(1, y, DIM, &list.note);
    }
    // What the selected version holds that the entry does not: names only.
    if let (list::Kind::History(id), Some(item), Some(r)) = (&list.kind, list.items.get(list.at), &a.reader)
        && let Ok(c) = r.vault.compare_history(id.clone(), item.index)
    {
        let lines = history::compare_lines(&c);
        if lines.is_empty() {
            s.put(1, y, s.width, DIM, "No field differs from the current entry");
        }
        for (line, y) in lines.iter().zip(y..s.height - 3) {
            s.put(1, y, s.width, NORMAL, line);
        }
    }
}

fn draw_sheet(s: &mut Screen, a: &App) {
    let Some(sheet) = &a.sheet else { return };
    let n = sheet.rows.len();
    let notes = if s.height >= 16 { 4 } else { 0 };
    let mut y = if notes > 0 { 2 } else { 1 };
    let h = (s.height - 3 - y - notes).min(n);
    for (i, (name, cell)) in sheet
        .rows
        .iter()
        .enumerate()
        .skip(first(sheet.focus, n, h))
        .take(h)
    {
        let focus = i == sheet.focus;
        match cell {
            Cell::Text { input, secret, hint } => s.field(y, name, input, *secret, focus, hint),
            Cell::Choice { options, at } => {
                let value = options.get(*at).copied().unwrap_or_default();
                let start = s.label_width();
                s.put(1, y, start - 2, if focus { FOCUS } else { ACCENT }, name);
                let text = if focus {
                    format!("< {value} >")
                } else {
                    value.to_owned()
                };
                s.put(start, y, s.width, NORMAL, &text);
            }
        }
        y += 1;
    }
    if notes == 0 {
        return;
    }
    y += 1;
    let mut said = sheet.notes.clone();
    if matches!(sheet.kind, super::sheet::Kind::Generator)
        && let Ok(profile) = sheet.generator().and_then(|g| g.profile())
    {
        said.insert(0, format!("About {:.0} bits", kpz_ffi::profile_entropy(profile)));
    }
    if let Some(e) = strength(sheet.text("Password")).or_else(|| strength(sheet.text("New password"))) {
        said.insert(0, e);
    }
    for note in &said {
        if y < s.height - 3 {
            y = s.prose(1, y, DIM, note);
        }
    }
}

/// The estimate for a password being typed; it names no part of it.
fn strength(password: &str) -> Option<String> {
    if password.is_empty() || password.len() > 1024 {
        return None;
    }
    let bytes = kpz_ffi::SecretBytes::new(password.as_bytes().to_vec());
    Some(passgen::strength_text(&kpz_ffi::estimate_strength(bytes)))
}

fn form_field(s: &mut Screen, y: usize, field: &Field, focus: bool, stored: bool) {
    let custom = matches!(field.kind, Kind::Custom { .. });
    let name = if custom { &field.name } else { spoken(&field.name) };
    if field.clear {
        let what = if custom { "field" } else { "value" };
        s.line(y, WARN, &format!("{name} · remove {what} · Ctrl+D to undo"));
        return;
    }
    let hint = match &field.kind {
        Kind::Tags => " Separated by ;",
        Kind::Expires => " YYYY-MM-DD or YYYY-MM-DD HH:MM, UTC",
        Kind::Custom { known: false, .. } => " Blank keeps value · Ctrl+D removes",
        Kind::Text if field.secret && stored => " Blank keeps value · Ctrl+D removes",
        Kind::Text if field.secret => " Ctrl+G generates one",
        _ => "",
    };
    s.field(y, name, &field.input, field.secret, focus, hint);
}

/// How the window is divided: where the entries and where the details begin. 0: not beside
/// each other.
fn columns(width: usize) -> (usize, usize) {
    match width {
        100.. => (width / 4, width * 3 / 5),
        70.. => (24, 0),
        _ => (0, 0),
    }
}

fn library(s: &mut Screen, a: &App) {
    let Some(r) = &a.reader else { return };
    let h = s.height - 6;
    let (list, detail) = columns(s.width);
    // The details take the whole window when they have no column of their own.
    let alone = detail == 0 && a.page == Page::Detail;
    let two = list > 0 && !alone;
    if a.page == Page::Search {
        s.field(1, "Search", &a.query, false, true, " Type to filter");
    } else {
        let label = match a.hits.len() {
            1 => "1 entry".to_owned(),
            n => format!("{n} entries"),
        };
        s.line(1, ACCENT, group(a, a.group));
        s.right(0, 1, s.width - 1, DIM, &label);
        if !a.query.value.is_empty() {
            let x = if two { list + 1 } else { s.width / 3 };
            s.put(x, 1, 8, DIM, "Search:");
            s.put(x + 8, 1, s.width / 3, NORMAL, &a.query.value);
        }
    }
    if two || a.page == Page::Groups {
        let w = if two { list - 1 } else { s.width };
        s.put(1, 2, w - 1, DIM, "GROUPS");
        let n = r.groups.len() + LISTS.len();
        for (y, i) in (first(a.group, n, h)..n).take(h).enumerate() {
            let depth = i
                .checked_sub(LISTS.len())
                .and_then(|i| r.groups.get(i))
                .map_or(0, |g| (g.depth as usize).min(w / 4));
            let style = if i != a.group {
                NORMAL
            } else if a.page == Page::Groups {
                FOCUS
            } else {
                CHOSEN
            };
            let name = format!("{}{}", " ".repeat(depth), group(a, i));
            let count = match count(a, i) {
                0 => String::new(),
                n => n.to_string(),
            };
            s.row(0, 3 + y, w, style, &name, &count);
        }
    }
    if two || !matches!(a.page, Page::Groups | Page::Detail) {
        let w = if detail > 0 {
            detail - list - 1
        } else {
            s.width - list
        };
        s.put(list + 1, 2, w - 1, DIM, "ENTRIES");
        if a.hits.is_empty() {
            let text = if !a.query.value.is_empty() {
                "Nothing found. Try fewer or other words."
            } else if a.recovery || a.group == LISTS.len() - 1 {
                "Nothing here."
            } else {
                "No entries here. n makes a new one."
            };
            s.put(list + 2, 4, w - 2, NORMAL, text);
        }
        for (y, (i, row)) in a
            .hits
            .iter()
            .enumerate()
            .skip(first(a.selected, a.hits.len(), h))
            .take(h)
            .enumerate()
        {
            let style = if i != a.selected {
                NORMAL
            } else if a.page == Page::Entries {
                FOCUS
            } else {
                CHOSEN
            };
            let title = row
                .title
                .as_deref()
                .filter(|v| !v.is_empty())
                .unwrap_or("(untitled)");
            let mut marks = Vec::new();
            if row.has_otp {
                marks.push("code");
            }
            if row.has_passkey {
                marks.push("passkey");
            }
            if fields::is_favorite(&row.tags) {
                marks.push("★");
            }
            let (y, marks) = (3 + y, marks.join(" "));
            // The title over the first half, the name over the rest.
            s.row(list, y, w, style, "", &marks);
            let room = w - 3 - if w > 30 { marks.chars().count() + 1 } else { 0 };
            let split = if w >= 36 { w / 2 } else { room };
            s.cut(list + 2, y, split - 1, style, title);
            if split < room {
                let ink = if style == NORMAL { DIM } else { style };
                let name = row.user_name.as_deref().unwrap_or("");
                s.cut(list + 2 + split, y, room - split, ink, name);
            }
        }
    }
    if detail > 0 || alone {
        let x = detail + 1;
        let focus = a.page == Page::Detail;
        s.put(x, 2, s.width, if focus { ACCENT } else { DIM }, "DETAILS");
        let mut y = draw_reveal(s, a, x, 3);
        if a.reveal.is_some() {
            y += 1;
            if y >= s.height - 3 {
                return;
            }
        }
        let label = ((s.width - x) / 3).min(16);
        for (name, value) in details(a)
            .iter()
            .skip(a.scroll)
            .take((s.height - 3).saturating_sub(y))
        {
            s.put(x, y, label - 1, ACCENT, name);
            for line in value.split('\n') {
                if y < s.height - 3 {
                    y = s.prose(x + label, y, NORMAL, line);
                }
            }
            if y >= s.height - 3 {
                break;
            }
        }
    }
    if two {
        s.divide(list - 1);
    }
    if detail > 0 {
        s.divide(detail - 1);
    }
}

/// The name of the open database, or of its file.
fn database(a: &App) -> Option<String> {
    let r = a.reader.as_ref()?;
    let name = r.vault.info().ok().and_then(|i| i.name);
    name.filter(|n| !n.trim().is_empty()).or_else(|| {
        let file = r.source.requested.file_stem()?;
        Some(file.to_string_lossy().into_owned())
    })
}

pub(super) fn draw(a: &App, width: usize, height: usize) -> Zeroizing<String> {
    let plain = std::env::var_os("NO_COLOR").is_some_and(|v| !v.is_empty());
    draw_with(a, width, height, plain)
}

pub(super) fn draw_with(a: &App, width: usize, height: usize, plain: bool) -> Zeroizing<String> {
    use Page::*;
    let mut s = Screen {
        out: Zeroizing::new(String::with_capacity(8192)),
        width: drawn(width),
        height: height.min(200),
        plain,
    };
    s.out.push_str("\x1b[0m\x1b[H\x1b[2J");
    if s.width < 27 || s.height < 9 {
        s.put(0, 0, s.width, WARN, "Resize to 28 x 9");
        return s.out;
    }
    let h = s.height;
    let title = match a.page {
        Login => "Unlock",
        Recovery => "Recover",
        Export => "Restore copy",
        Waiting => "Working",
        Help => "Shortcuts",
        Edit => match a.form.as_ref().map(|f| &f.target) {
            Some(Target::New(_)) => "New entry",
            Some(Target::NewGroup(_)) => "New group",
            Some(Target::Group(_)) => "Rename group",
            _ => "Edit entry",
        },
        Confirm => "Confirm",
        Sheet => a.sheet.as_ref().map_or("", |f| f.title()),
        List => a.list.as_ref().map_or("", |l| l.title()),
        _ if a.recovery => "Recovery copy, read only",
        Search => "Search",
        _ => "",
    };
    let name = match database(a) {
        Some(name) => format!(" KeePassZero · {name}"),
        None => " KeePassZero".to_owned(),
    };
    s.put(0, 0, s.width, HEAD, &name);
    s.right(0, 0, s.width - 1, HEAD, &format!("  {title}"));
    let footer = match a.page {
        Login => {
            let [path, key, password] = &a.login;
            // Some air where there is room for it.
            let top = if h >= 14 { 2 } else { 1 };
            s.line(top, ACCENT, "Open a KeePass database");
            let top = if h >= 14 { top + 2 } else { top + 1 };
            s.field(top, "Database", path, false, a.focus == 0, " Path to file");
            s.field(top + 1, "Key file", key, false, a.focus == 1, " Optional");
            s.field(top + 2, "Password", password, true, a.focus == 2, "");
            if h >= 14 {
                s.prose(
                    1,
                    top + 4,
                    DIM,
                    "Nothing is sent anywhere. The password stays in this window.",
                );
            }
            "Enter Unlock   Tab Next   Ctrl+N New database   Ctrl+R Recover   Esc Quit"
        }
        Entries | Groups | Detail | Search => {
            library(&mut s, a);
            match a.page {
                Search => "Enter Apply   Esc Clear   Ctrl+U Clear text",
                Detail => "? All keys   Esc Back   p Show   t Code   c Copy…   e Edit   ↑↓ Scroll",
                Groups => "? All keys   Tab Entries   g Add group   r Rename   m Move   d Delete",
                _ if a.recovery => {
                    "? All keys   x Restore to a new file   / Search   Enter Details   c Copy…   q Quit"
                }
                _ => {
                    "? All keys   / Search   Enter Details   c Copy…   e Edit   n New   Tab Groups   q Quit   Ctrl+L Lock"
                }
            }
        }
        Help => {
            draw_help(&mut s, a.scroll);
            "Esc Back   ↑↓ Scroll"
        }
        Waiting => {
            s.line(2, ACCENT, "One moment…");
            "Esc Lock"
        }
        Edit => {
            if let Some(f) = &a.form {
                let focused = f.fields.get(f.focus);
                let typed = focused
                    .filter(|field| field.secret && !field.clear)
                    .and_then(|field| strength(&field.input.value));
                let head = match typed {
                    Some(text) => text,
                    None if f.upgrade => "KDBX upgrade required".into(),
                    None if f.weak => "Weak key derivation settings".into(),
                    None => String::new(),
                };
                s.line(1, ACCENT, &head);
                for (y, (i, field)) in f
                    .fields
                    .iter()
                    .enumerate()
                    .skip(first(f.focus, f.fields.len(), h - 5))
                    .take(h - 5)
                    .enumerate()
                {
                    let stored = matches!(f.target, Target::Entry(_));
                    form_field(&mut s, y + 2, field, i == f.focus, stored);
                }
                if f.fields.len() > 1 {
                    "Ctrl+S Save   Tab Next   Ctrl+G Generate   Ctrl+N Add field   Esc Cancel"
                } else {
                    "Ctrl+S Save   Ctrl+U Clear input   Esc Cancel"
                }
            } else {
                ""
            }
        }
        Sheet => {
            draw_sheet(&mut s, a);
            "Enter Go on   Tab Next   ←→ Change a choice   Esc Cancel"
        }
        List => {
            draw_list(&mut s, a);
            a.list.as_ref().map_or("", |l| l.footer())
        }
        Confirm => {
            let mut y = 2;
            for (i, line) in a.question.iter().flat_map(|q| &q.lines).enumerate() {
                if y < h - 3 {
                    y = s.prose(1, y, if i == 0 { WARN } else { NORMAL }, line);
                }
            }
            "y Yes   n No"
        }
        Recovery => {
            s.line(
                1,
                ACCENT,
                "Copies of your databases, newest first. Times are UTC.",
            );
            if a.copies.is_empty() {
                s.line(
                    3,
                    NORMAL,
                    "No copies yet. Every save keeps the file as it was before.",
                );
            }
            for (y, (i, c)) in a
                .copies
                .iter()
                .enumerate()
                .skip(first(a.copy, a.copies.len(), h - 5))
                .take(h - 5)
                .enumerate()
            {
                let kind = if c.pending {
                    "Draft"
                } else if c.checkpoint {
                    "Checkpoint"
                } else {
                    "Backup"
                };
                let at = history::time_text(Some(c.modified));
                let size = c.size.div_ceil(1024);
                s.row(
                    0,
                    y + 2,
                    s.width,
                    if i == a.copy { FOCUS } else { NORMAL },
                    &format!("{at}   {kind:<10}   {size:>5} KiB   {:.10}", c.database),
                    "",
                );
            }
            "Enter Inspect   Esc Back"
        }
        Export => {
            s.line(2, ACCENT, "Restore without overwriting");
            s.field(4, "New file", &a.destination, false, true, " Destination path");
            "Enter Restore   Esc Cancel"
        }
    };
    // One line over the keys, two when the message needs them.
    let space = s.width - 2;
    let long = a.message.chars().count() > space;
    if long {
        s.line(
            h - 3,
            if a.failed { WARN } else { KEY },
            &a.message.chars().take(space).collect::<String>(),
        );
    } else {
        s.rule(h - 3);
    }
    let rest: String = a.message.chars().skip(if long { space } else { 0 }).collect();
    s.line(h - 2, if a.failed { WARN } else { KEY }, &rest);
    s.keys(h - 1, footer);
    s.out.push_str("\x1b[0m");
    s.out
}
