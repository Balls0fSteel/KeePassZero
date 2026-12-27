//! The pages. Everything is drawn through `Screen`, which says where each thing landed for
//! the mouse.
use super::input::{Field, Input, Kind};
use super::places::{Place, Side};
use super::screen::{Area, Hit, Region, Screen, width_of};
use super::theme::{Ink, Theme};
use super::{App, Page, Reveal, SORTS, Target, list, now, sheet::Cell};
use kpz_ffi::desktop::{fields, history, otpsetup, passgen};
use std::cell::Cell as Kept;
use zeroize::Zeroizing;

/// Every key, for the help page. An empty key starts a part.
const HELP: [(&str, &str); 49] = [
    ("", "Move around"),
    ("↑↓ j k", "Move"),
    ("Tab", "Groups or entries"),
    ("PgUp PgDn", "Jump"),
    ("Home End", "First or last"),
    ("Enter", "Details"),
    ("Esc", "Back"),
    ("/", "Search"),
    ("s", "Sort the entries"),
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
    (",", "Preferences"),
    ("Ctrl+O", "Open another file"),
    ("Ctrl+L", "Lock"),
    ("Ctrl+R", "Recover a backup"),
    ("Ctrl+Z", "Suspend"),
    ("Ctrl+C", "Exit"),
    ("", "On the unlock page"),
    ("↑↓", "Recent files"),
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

fn notes(app: &App) -> [String; 4] {
    let lock = match app.settings.idle {
        Some(1) => "The app locks after 1 minute without a key.".to_owned(),
        Some(n) => format!("The app locks after {n} minutes without a key."),
        None => "The app does not lock by itself.".to_owned(),
    };
    let clear = app.clear_after().as_secs();
    [
        "Search looks in titles, names, URLs, notes, tags and fields. More terms narrow it. tag:work, title:, user:, url:, notes: and -word are understood.".into(),
        format!("Secrets hide after 10 seconds. {lock}"),
        format!("Copying uses the terminal's clipboard (OSC 52). It is cleared after {clear} seconds, at lock and at exit. Some terminals ignore both, and a clipboard history can keep a copy. Not in tmux or screen."),
        "The mouse chooses and scrolls. Hold Shift to select text with the terminal, or start with --no-mouse.".into(),
    ]
}

enum Line {
    Empty,
    Head(&'static str),
    Keys(Vec<(&'static str, &'static str)>),
    Text(String),
}

/// Columns of one key of the help page.
const HELP_COLUMN: usize = 37;

/// The help page for this many columns inside its frame.
fn help(app: &App, width: usize) -> Vec<Line> {
    let across = (width / HELP_COLUMN).clamp(1, 3);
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
    for note in notes(app) {
        lines.push(Line::Empty);
        let wrapped = super::screen::wrapped(&note, width);
        lines.extend(wrapped.into_iter().map(|line| Line::Text(line.to_owned())));
    }
    lines
}

/// How many columns are drawn in a terminal of `width`: a full last one would wrap.
fn drawn(width: usize) -> usize {
    width.saturating_sub(1).min(500)
}

/// The lines of the help page in a terminal of `width` columns.
pub(super) fn help_length(app: &App, width: usize) -> usize {
    help(app, drawn(width).saturating_sub(4)).len()
}

/// Keep the chosen line in view and move the page no more than that needs.
fn follow(top: &Kept<usize>, chosen: usize, count: usize, height: usize) -> usize {
    let margin = usize::from(height > 4);
    let lowest = (chosen + margin + 1).saturating_sub(height);
    let highest = chosen.saturating_sub(margin);
    let from = top
        .get()
        .max(lowest)
        .min(highest)
        .min(count.saturating_sub(height));
    top.set(from);
    from
}

fn first(selected: usize, count: usize, height: usize) -> usize {
    selected
        .saturating_sub(height / 2)
        .min(count.saturating_sub(height))
}

#[derive(Clone, Copy, PartialEq)]
enum State {
    Plain,
    /// Chosen, in the part that has the keys.
    Focused,
    /// Chosen, elsewhere.
    Chosen,
}

impl State {
    fn of(chosen: bool, focused: bool) -> Self {
        match (chosen, focused) {
            (false, _) => Self::Plain,
            (true, true) => Self::Focused,
            (true, false) => Self::Chosen,
        }
    }
    fn ink(self, plain: Ink) -> Ink {
        match self {
            Self::Plain => plain,
            Self::Focused => Ink::Selected,
            Self::Chosen => Ink::Chosen,
        }
    }
}

/// The background and pointer of a row inside a frame, `width` columns from `x`.
fn marker(s: &mut Screen, x: usize, y: usize, width: usize, state: State) {
    if state == State::Focused {
        s.put(x, y, width, Ink::Selected, "");
    }
    if state != State::Plain {
        let pointer = s.theme.glyphs().pointer;
        s.put(x, y, 1, state.ink(Ink::Normal), pointer);
    }
}

/// A row with a text and something at its right end.
fn row(s: &mut Screen, x: usize, y: usize, width: usize, state: State, text: &str, end: &str) {
    marker(s, x, y, width, state);
    let used = width_of(end);
    // Room for the text and a gap.
    let fits = used > 0 && used + 10 < width;
    let space = width.saturating_sub(if fits { used + 4 } else { 2 });
    s.cut(x + 2, y, space, state.ink(Ink::Normal), text);
    if fits {
        s.right(x + 2, y, x + width - 1, state.ink(Ink::Dim), end);
    }
}

/// The keys at the bottom: "Key What" three spaces apart. What does not fit is left out
/// whole, so the most needed ones come first.
fn keys(s: &mut Screen, y: usize, text: &str) {
    let text = s.theme.fixed(text).into_owned();
    let mut x = 1;
    for pair in text.split("   ") {
        let (key, what) = pair.split_once(' ').unwrap_or((pair, ""));
        let (k, w) = (width_of(key), width_of(what));
        if x + k + 1 + w > s.width {
            break;
        }
        s.put(x, y, k, Ink::Heading, key);
        s.put(x + k + 1, y, w, Ink::Dim, what);
        x += k + w + 4;
    }
}

/// A frame in the middle, `width` wide at most, with `rows` lines inside if there are.
fn boxed(s: &mut Screen, bottom: usize, width: usize, rows: usize, title: &str, end: &str) -> Area {
    let space = bottom.saturating_sub(1);
    let h = (rows + 2).min(space);
    let w = width.min(s.width);
    let area = Area {
        x: (s.width - w) / 2,
        y: 1 + (space - h) / 3,
        w,
        h,
    };
    s.frame(area, title, end, true);
    area
}

/// The whole space between the header and the messages.
fn page(s: &mut Screen, bottom: usize, title: &str, end: &str) -> Area {
    let area = Area {
        x: 0,
        y: 1,
        w: s.width,
        h: bottom.saturating_sub(1),
    };
    s.frame(area, title, end, true);
    area
}

fn label_width(width: usize) -> usize {
    if width < 44 { 11 } else { 16 }
}

/// A field to type in: the name, then the value on a line that shows where it goes. `width`
/// counts from `x`, the marker's column.
#[allow(clippy::too_many_arguments)]
fn field(
    s: &mut Screen,
    x: usize,
    y: usize,
    width: usize,
    name: &str,
    input: &Input,
    secret: bool,
    focus: bool,
    hint: &str,
) {
    let label = label_width(width);
    if focus {
        let pointer = s.theme.glyphs().pointer;
        s.put(x, y, 1, Ink::Heading, pointer);
    }
    s.cut(
        x + 2,
        y,
        label - 1,
        if focus { Ink::Heading } else { Ink::Dim },
        name,
    );
    let start = x + 2 + label;
    let space = width.saturating_sub(label + 3);
    if space < 2 {
        return;
    }
    s.put(start, y, space, Ink::Field, "");
    let mut col = start;
    if secret {
        // Always the same, so that it says nothing about the length.
        if !input.value.is_empty() {
            s.put(start, y, space.min(8), Ink::Field, "********");
            col += 8.min(space - 1);
        }
    } else {
        let mut used = 0;
        let mut begin = input.cursor;
        for (i, c) in input.before().char_indices().rev().take(space * 8) {
            let w = super::screen::cells(c);
            if used + w >= space {
                break;
            }
            used += w;
            begin = i;
        }
        let before = input.before().get(begin..).unwrap_or_default();
        if used > 0 {
            s.put(start, y, used, Ink::Field, before);
        }
        col += used;
        let skip = usize::from(focus);
        let after = (start + space).saturating_sub(col + skip);
        if !input.after().is_empty() {
            s.put(col + skip, y, after, Ink::Field, input.after());
        }
    }
    if input.value.is_empty() && !hint.is_empty() {
        let hint = s.theme.fixed(hint.trim_start()).into_owned();
        let at = col + usize::from(focus);
        s.cut(at, y, (start + space).saturating_sub(at), Ink::Hint, &hint);
    }
    if focus {
        s.put(col, y, 1, Ink::Selected, " ");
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

/// The label and the value of `a.reveal`, above line `bottom`. The next free line.
fn draw_reveal(s: &mut Screen, a: &App, x: usize, y: usize, width: usize, bottom: usize) -> usize {
    let Some((what, at)) = &a.reveal else { return y };
    let left = super::REVEAL.saturating_sub(at.elapsed()).as_secs() + 1;
    let dot = s.theme.glyphs().dot;
    let mut countdown = None;
    let label = match what {
        Reveal::Password => format!("Password {dot} hides in {left}s"),
        Reveal::Version(_) => format!("Old password {dot} hides in {left}s"),
        Reveal::Value(name) => format!("{} {dot} hides in {left}s", spoken(name)),
        Reveal::Code => {
            let period = a
                .reader
                .as_ref()
                .zip(a.row())
                .and_then(|(r, row)| r.vault.totp(row.id.clone(), now()).ok()?);
            match period {
                Some(code) if code.period > 0 => {
                    drop(Zeroizing::new(code.code));
                    countdown = Some((code.remaining, code.period));
                    format!("Time code {dot} {}s", code.remaining)
                }
                _ => "Time code".to_owned(),
            }
        }
    };
    if y >= bottom {
        return y;
    }
    s.cut(x, y, width, Ink::Warn, &label);
    let Some(value) = revealed(a, what) else {
        s.put(x, y + 1, width, Ink::Warn, "Unavailable");
        return y + 2;
    };
    // The code itself is short: its bar stands under it.
    let Some(mut next) = s.secret(x, y + 1, width, bottom, &value) else {
        let clipped = s.theme.fixed("Value clipped · resize").into_owned();
        s.put(x, y, width, Ink::Warn, &" ".repeat(width));
        s.put(x, y, width, Ink::Warn, &clipped);
        return bottom;
    };
    if let Some((remaining, period)) = countdown
        && next < bottom
    {
        let cells = width.min(24);
        let full = (cells as u64 * u64::from(remaining)).div_ceil(u64::from(period));
        let ink = if remaining <= 5 { Ink::Warn } else { Ink::Accent };
        s.bar(x, next, cells, usize::try_from(full).unwrap_or(cells), ink);
        next += 1;
    }
    next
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

/// The title of an entry, or what stands for a missing one.
fn title_of(title: Option<&str>) -> &str {
    title.filter(|t| !t.is_empty()).unwrap_or("(untitled)")
}

/// How the window is divided: the widths of the sidebar, the entries and the details. 0: not
/// beside the others.
fn columns(width: usize) -> (usize, usize, usize) {
    match width {
        96.. => {
            let side = (width / 5).clamp(22, 30);
            let entries = ((width - side) / 2).min(60);
            (side, entries, width - side - entries)
        }
        70.. => (23, width - 23, 0),
        _ => (0, width, 0),
    }
}

/// A line of the sidebar.
enum SideLine<'a> {
    Gap,
    Head(&'static str),
    Place(usize, &'a Side),
}

fn side_pane(s: &mut Screen, a: &App, area: Area, active: bool) {
    s.frame(area, "Library", "", active);
    let Area { x, y, w, h } = area;
    for line in y..y + h {
        s.region(x, line, w, Hit::SidePane);
    }
    let mut lines = Vec::new();
    let (mut groups, mut tags) = (false, false);
    for (i, side) in a.side.iter().enumerate() {
        let head = match side.place {
            Place::Group(_) if !std::mem::replace(&mut groups, true) => Some("Groups"),
            Place::Tag(_) if !std::mem::replace(&mut tags, true) => Some("Tags"),
            _ => None,
        };
        if let Some(head) = head {
            lines.extend([SideLine::Gap, SideLine::Head(head)]);
        }
        lines.push(SideLine::Place(i, side));
    }
    let (inner, rows) = (w.saturating_sub(2), h.saturating_sub(2));
    let chosen = lines
        .iter()
        .position(|l| matches!(l, SideLine::Place(i, _) if *i == a.group))
        .unwrap_or(0);
    let from = follow(&a.side_top, chosen, lines.len(), rows);
    let tree = s.theme.glyphs().tree;
    for (line, y) in lines.iter().skip(from).take(rows).zip(y + 1..) {
        match line {
            SideLine::Gap => {}
            SideLine::Head(text) => s.put(x + 2, y, inner - 1, Ink::Dim, text),
            SideLine::Place(i, side) => {
                let state = State::of(*i == a.group, a.page == Page::Groups);
                marker(s, x + 1, y, inner, state);
                let mut guides = String::new();
                for (level, goes_on) in side.branches.iter().enumerate() {
                    let last = level + 1 == side.branches.len();
                    guides.push_str(match (last, goes_on) {
                        (false, true) => tree[0],
                        (false, false) => "  ",
                        (true, true) => tree[1],
                        (true, false) => tree[2],
                    });
                }
                let indent = width_of(&guides).min(inner / 2);
                s.put(x + 3, y, indent, state.ink(Ink::Dim), &guides);
                let count = match side.count {
                    0 => String::new(),
                    n => n.to_string(),
                };
                let end = x + w - 2;
                let taken = if count.is_empty() { 0 } else { count.len() + 1 };
                let at = x + 3 + indent;
                s.cut(
                    at,
                    y,
                    end.saturating_sub(at + taken),
                    state.ink(Ink::Normal),
                    &side.name,
                );
                s.right(at, y, end, state.ink(Ink::Dim), &count);
                s.region(x, y, w, Hit::Side(*i));
            }
        }
    }
}

fn entry_pane(s: &mut Screen, a: &App, area: Area, active: bool) {
    let Area { x, y, w, h } = area;
    let count = match a.hits.len() {
        1 => "1 entry".to_owned(),
        n => format!("{n} entries"),
    };
    let name = a.side.get(a.group).map_or("All entries", |s| &s.name);
    s.frame(area, name, &count, active);
    for line in y..y + h {
        s.region(x, line, w, Hit::EntryPane);
    }
    let inner = w.saturating_sub(2);
    let mut top = y + 1;
    let bottom = y + h - 1;
    if a.page == Page::Search {
        field(
            s,
            x + 1,
            top,
            inner,
            "Search",
            &a.query,
            false,
            true,
            " Type to filter",
        );
        top += 1;
    } else if !a.query.value.is_empty() {
        s.put(x + 3, top, 8, Ink::Dim, "Search:");
        s.cut(x + 11, top, w.saturating_sub(13), Ink::Accent, &a.query.value);
        top += 1;
    }
    if top > y + 1 && top + 1 < bottom {
        s.divider(area, top, active);
        top += 1;
    }
    let chosen_sort = SORTS.iter().find(|o| o.0 == a.settings.sort && o.0 != "title");
    if let Some((_, order)) = chosen_sort {
        let text = format!(" sorted by {order} ");
        s.right(x + 2, bottom, x + w - 2, Ink::Dim, &text);
    }
    if a.hits.is_empty() {
        let text = if !a.query.value.is_empty() {
            "Nothing found. Try fewer or other words."
        } else if a.recovery
            || !matches!(
                a.side.get(a.group).map(|s| &s.place),
                Some(Place::All | Place::Group(_))
            )
        {
            "Nothing here."
        } else {
            "No entries here. n makes a new one."
        };
        let y = (top + 1).min(bottom - 1);
        s.prose(x + 3, y, inner.saturating_sub(3), bottom, Ink::Dim, text);
        return;
    }
    let rows = bottom.saturating_sub(top);
    let from = follow(&a.list_top, a.selected, a.hits.len(), rows);
    let now = now();
    for ((i, entry), y) in a.hits.iter().enumerate().skip(from).take(rows).zip(top..) {
        let focused = matches!(a.page, Page::Entries | Page::Search);
        let state = State::of(i == a.selected, focused);
        marker(s, x + 1, y, inner, state);
        s.region(x, y, w, Hit::Entry(i));
        let star = s.theme.glyphs().star;
        let mut marks = Vec::new();
        if entry.expires_at.is_some_and(|at| at <= now) {
            marks.push("expired");
        }
        if entry.has_otp {
            marks.push("code");
        }
        if entry.has_passkey {
            marks.push("passkey");
        }
        if fields::is_favorite(&entry.tags) {
            marks.push(star);
        }
        let marks = marks.join(" ");
        let end = x + w - 2;
        let room = w.saturating_sub(5);
        // The marks only where the title keeps most of the line.
        let used = width_of(&marks);
        let taken = if used > 0 && used + 14 < room { used + 1 } else { 0 };
        if taken > 0 {
            s.right(x + 3, y, end, state.ink(Ink::Dim), &marks);
        }
        let room = room - taken;
        let split = if w >= 38 { (w - 4) * 11 / 20 } else { room };
        let title = title_of(entry.title.as_deref());
        s.cut(
            x + 3,
            y,
            split.min(room).saturating_sub(1),
            state.ink(Ink::Normal),
            title,
        );
        if split + 4 < room {
            let name = entry.user_name.as_deref().unwrap_or("");
            s.cut(x + 3 + split, y, room - split, state.ink(Ink::Dim), name);
        }
    }
}

fn detail_pane(s: &mut Screen, a: &App, area: Area, active: bool) {
    let Area { x, y, w, h } = area;
    s.frame(area, "Details", "", active);
    for line in y..y + h {
        s.region(x, line, w, Hit::DetailPane);
    }
    let (x, width) = (x + 2, w.saturating_sub(4));
    let bottom = y + h - 1;
    let mut y = y + 1;
    if a.reveal.is_some() {
        y = draw_reveal(s, a, x, y, width, bottom) + 1;
    }
    let lines = details(a);
    if lines.is_empty() {
        s.prose(x, y, width, bottom, Ink::Dim, "No entry selected");
        return;
    }
    let label = (width / 3).min(14);
    for (name, value) in lines.iter().skip(a.scroll) {
        if y >= bottom {
            break;
        }
        match name.as_str() {
            // The title heads the card.
            "Title" => {
                let title = title_of(Some(value));
                y = s.prose(x, y, width, bottom, Ink::Heading, title) + 1;
                continue;
            }
            // What is about the entry rather than in it stands apart.
            "Group" if a.scroll == 0 => y += 1,
            _ => {}
        }
        if y >= bottom {
            break;
        }
        let ink = match name.as_str() {
            "Expired" => Ink::Warn,
            _ => Ink::Normal,
        };
        s.cut(x, y, label - 1, Ink::Dim, name);
        // Only our own hints are rewritten for an ASCII terminal, never what the entry holds.
        let ours = matches!(name.as_str(), "Time code" | "Attachments" | "History");
        let value = if ours {
            s.theme.fixed(value)
        } else {
            value.as_str().into()
        };
        for line in value.split('\n') {
            if y < bottom {
                y = s.prose(x + label, y, width - label, bottom, ink, line);
            }
        }
    }
}

fn library(s: &mut Screen, a: &App, bottom: usize) {
    let (side, entries, detail) = columns(s.width);
    let h = bottom.saturating_sub(1);
    let area = |x, w| Area { x, y: 1, w, h };
    // The details take the whole window when they have no column of their own.
    let alone = detail == 0 && a.page == Page::Detail;
    if side == 0 {
        match a.page {
            Page::Groups => side_pane(s, a, area(0, s.width), true),
            Page::Detail => detail_pane(s, a, area(0, s.width), true),
            _ => entry_pane(s, a, area(0, s.width), true),
        }
        return;
    }
    if alone {
        detail_pane(s, a, area(0, s.width), true);
        return;
    }
    side_pane(s, a, area(0, side), a.page == Page::Groups);
    let listed = matches!(a.page, Page::Entries | Page::Search);
    entry_pane(s, a, area(side, entries), listed);
    if detail > 0 {
        detail_pane(s, a, area(side + entries, detail), a.page == Page::Detail);
    }
}

fn draw_help(s: &mut Screen, a: &App, bottom: usize) {
    let area = page(s, bottom, "Shortcuts", "");
    let width = s.width.saturating_sub(4);
    let rows = area.h.saturating_sub(2);
    let lines = help(a, width);
    let across = (width / HELP_COLUMN).clamp(1, 3);
    let from = a.scroll.min(lines.len().saturating_sub(rows));
    for (line, y) in lines.iter().skip(from).take(rows).zip(area.y + 1..) {
        match line {
            Line::Empty => {}
            Line::Head(text) => s.put(2, y, width, Ink::Heading, text),
            Line::Text(text) => {
                let text = s.theme.fixed(text).into_owned();
                s.put(2, y, width, Ink::Dim, &text);
            }
            Line::Keys(row) => {
                for (i, (key, what)) in row.iter().enumerate() {
                    let x = 2 + i * (width / across);
                    let key = s.theme.fixed(key).into_owned();
                    s.put(x, y, 10, Ink::Bold, &key);
                    s.cut(
                        x + 11,
                        y,
                        (width / across).saturating_sub(11).min(width.saturating_sub(11)),
                        Ink::Normal,
                        what,
                    );
                }
            }
        }
    }
}

/// A line of a list page.
enum ListLine<'a> {
    Head(&'static str, usize),
    Item(usize, &'a list::Item),
}

fn draw_list(s: &mut Screen, a: &App, bottom: usize) {
    let Some(list) = &a.list else { return };
    let count = match list.kind {
        list::Kind::Sort => String::new(),
        _ => list.items.len().to_string(),
    };
    let area = match list.kind {
        list::Kind::Sort => boxed(s, bottom, 40, list.items.len() + 2, list.title(), ""),
        _ => page(s, bottom, list.title(), &count),
    };
    let entry = matches!(
        list.kind,
        list::Kind::Values(_)
            | list::Kind::History(_)
            | list::Kind::Attachments(_)
            | list::Kind::MoveEntry(_)
    );
    let subject = match list.kind {
        list::Kind::MoveGroup(_) => a.selected_group().map(|g| g.name.as_str()),
        _ => a.row().filter(|_| entry).and_then(|r| r.title.as_deref()),
    };
    let width = s.width.saturating_sub(4);
    let inner = area.w.saturating_sub(2);
    let end = area.y + area.h - 1;
    let mut top = area.y + 1;
    if matches!(list.kind, list::Kind::Sort) && area.h >= list.items.len() + 4 {
        top += 1;
    }
    if let Some(subject) = subject.filter(|t| !t.is_empty()) {
        s.cut(2, top, width, Ink::Heading, subject);
        top += 1;
    }
    let mut lines = Vec::new();
    let mut section = "";
    for (i, item) in list.items.iter().enumerate() {
        if item.section != section {
            section = item.section;
            let n = list.items.iter().filter(|o| o.section == section).count();
            lines.push(ListLine::Head(section, n));
        }
        lines.push(ListLine::Item(i, item));
    }
    if lines.is_empty() {
        s.put(3, top, width, Ink::Dim, "Nothing here");
    }
    let space = end.saturating_sub(top);
    let below = match list.kind {
        list::Kind::MoveEntry(_) | list::Kind::MoveGroup(_) | list::Kind::Sort => 0,
        list::Kind::Health => 3.min(space / 3),
        _ => (space / 2).min(9),
    };
    let rows = space - below;
    let chosen = lines
        .iter()
        .position(|l| matches!(l, ListLine::Item(i, _) if *i == list.at))
        .unwrap_or(0);
    let from = first(chosen, lines.len(), rows);
    // A heading stays with its first line.
    for (line, y) in lines.iter().skip(from).take(rows).zip(top..) {
        match line {
            ListLine::Head(name, n) => {
                s.put(2, y, width, Ink::Heading, name);
                s.put(3 + width_of(name), y, 8, Ink::Dim, &format!("({n})"));
            }
            ListLine::Item(i, item) => {
                let state = State::of(*i == list.at, true);
                s.region(area.x, y, area.w, Hit::Item(*i));
                let text = &item.text;
                match list.kind {
                    list::Kind::Values(_) => {
                        let (name, value) = text.split_once(": ").unwrap_or((text, ""));
                        marker(s, 1, y, inner, state);
                        let label = (width / 3).clamp(12, 20);
                        s.cut(3, y, label - 1, state.ink(Ink::Normal), name);
                        s.cut(
                            3 + label,
                            y,
                            width.saturating_sub(label + 2),
                            state.ink(Ink::Dim),
                            value,
                        );
                    }
                    list::Kind::Health => {
                        marker(s, 1, y, inner, state);
                        let mut parts = item.text.split('\t');
                        let mut part = || parts.next().unwrap_or_default();
                        let (title, user, detail) = (part(), part(), part());
                        let right = width_of(detail);
                        let room = width.saturating_sub(right + 3);
                        let split = if width >= 50 && !user.is_empty() {
                            width * 2 / 5
                        } else {
                            room
                        };
                        s.cut(3, y, split.saturating_sub(1), state.ink(Ink::Normal), title);
                        if split < room {
                            s.cut(3 + split, y, room - split, state.ink(Ink::Dim), user);
                        }
                        s.right(3 + width.min(14), y, 1 + inner - 1, state.ink(Ink::Dim), detail);
                    }
                    list::Kind::Sort => {
                        let mark = if item.off { "current" } else { "" };
                        row(s, area.x + 1, y, inner, state, text, mark);
                    }
                    _ => row(s, 1, y, inner, state, text, ""),
                }
            }
        }
    }
    if below == 0 {
        return;
    }
    let mut y = top + lines.len().clamp(1, rows);
    if y < end {
        s.divider(area, y, true);
        y += 1;
    }
    if a.reveal.is_some() {
        draw_reveal(s, a, 2, y, width, end);
        return;
    }
    if !list.note.is_empty() {
        y = s.prose(2, y, width, end, Ink::Dim, &list.note);
    }
    // What the selected version holds that the entry does not: names only.
    if let (list::Kind::History(id), Some(item), Some(r)) = (&list.kind, list.items.get(list.at), &a.reader)
        && let Ok(c) = r.vault.compare_history(id.clone(), item.index)
    {
        let lines = history::compare_lines(&c);
        if lines.is_empty() {
            s.put(
                2,
                y.min(end - 1),
                width,
                Ink::Dim,
                "No field differs from the current entry",
            );
        }
        for (line, y) in lines.iter().zip(y..end) {
            s.cut(2, y, width, Ink::Normal, line);
        }
    }
}

/// The estimate for a password being typed, and its bar; it names no part of it.
fn strength(password: &str) -> Option<(String, usize, Ink)> {
    use kpz_ffi::StrengthRating::*;
    if password.is_empty() || password.len() > 1024 {
        return None;
    }
    let bytes = kpz_ffi::SecretBytes::new(password.as_bytes().to_vec());
    let estimate = kpz_ffi::estimate_strength(bytes);
    let (fifths, ink) = match estimate.rating {
        VeryWeak => (1, Ink::Bad),
        Weak => (2, Ink::Bad),
        Fair => (3, Ink::Fair),
        Strong => (4, Ink::Good),
        VeryStrong => (5, Ink::Good),
    };
    Some((passgen::strength_text(&estimate), fifths, ink))
}

/// How many lines the strength takes: the bar and its words beside it, or below it.
fn strength_rows(width: usize, words: &str) -> usize {
    if width >= width_of(words) + 11 { 1 } else { 2 }
}

fn strength_lines(
    s: &mut Screen,
    x: usize,
    y: usize,
    width: usize,
    bottom: usize,
    of: &(String, usize, Ink),
) -> usize {
    let (text, fifths, ink) = of;
    if y >= bottom {
        return y;
    }
    let text = s.theme.fixed(text).into_owned();
    let below = strength_rows(width, &text) == 2;
    // A shorter bar, where that keeps the words beside it.
    let cells = if below {
        width.min(20)
    } else {
        (width - width_of(&text) - 1).min(20)
    };
    s.bar(x, y, cells, cells * fifths / 5, *ink);
    if !below {
        s.put(x + cells + 1, y, width - cells - 1, Ink::Dim, &text);
        y + 1
    } else if y + 1 < bottom {
        s.cut(x, y + 1, width, Ink::Dim, &text);
        y + 2
    } else {
        y + 1
    }
}

/// The message of the page, under its fields.
fn said(s: &mut Screen, a: &App, x: usize, y: usize, width: usize, bottom: usize) -> usize {
    if a.message.is_empty() {
        return y;
    }
    let ink = if a.failed { Ink::Warn } else { Ink::Bold };
    let text = s.theme.fixed(&a.message).into_owned();
    s.prose(x, y, width, bottom, ink, &text)
}

fn draw_login(s: &mut Screen, a: &App, bottom: usize) {
    let [path, key, password] = &a.login;
    let recent: Vec<_> = a.recent().collect();
    let width = 72.min(s.width);
    let inner = width.saturating_sub(4);
    let roomy = bottom >= 14;
    let gap = usize::from(roomy);
    let note = "Nothing is sent anywhere. The password stays in this window.";
    let note_rows = super::screen::wrapped(note, inner).len();
    let message_rows = if a.message.is_empty() {
        0
    } else {
        super::screen::wrapped(&a.message, inner).len() + gap
    };
    let recent_rows = if recent.is_empty() {
        0
    } else {
        recent.len() + 1 + gap
    };
    let rows = gap * 2 + 3 + message_rows + if roomy { note_rows + gap } else { 0 } + recent_rows;
    let area = boxed(s, bottom, width, rows, "Open a KeePass database", "");
    let (x, end) = (area.x + 1, area.y + area.h - 1);
    let mut y = area.y + 1 + gap;
    let fields = [
        ("Database", path, false, " Path to file"),
        ("Key file", key, false, " Optional"),
        ("Password", password, true, ""),
    ];
    for (i, (name, input, secret, hint)) in fields.into_iter().enumerate() {
        if y >= end {
            return;
        }
        field(s, x, y, width - 2, name, input, secret, a.focus == i, hint);
        s.region(x, y, width - 2, Hit::Field(i));
        y += 1;
    }
    y += gap;
    let x = area.x + 2;
    if !a.message.is_empty() {
        y = said(s, a, x, y, inner, end) + gap;
    }
    if !recent.is_empty() && y + 1 < end {
        s.put(x, y, inner, Ink::Dim, "Recent");
        y += 1;
        let home = std::env::var_os("HOME");
        let rows = end.saturating_sub(y);
        let chosen = a.focus.saturating_sub(3);
        let from = first(chosen, recent.len(), rows);
        for (i, path) in recent.iter().enumerate().skip(from).take(rows) {
            let state = State::of(a.focus == 3 + i, true);
            let name = path.file_stem().unwrap_or_default().to_string_lossy();
            let parent = path.parent().unwrap_or(path);
            let folder = match home.as_ref().and_then(|h| parent.strip_prefix(h).ok()) {
                Some(rest) if rest.as_os_str().is_empty() => "~".into(),
                Some(rest) => format!("~/{}", rest.to_string_lossy()),
                None => parent.to_string_lossy().into_owned(),
            };
            let row = area.x + 1;
            marker(s, row, y, width - 2, state);
            let split = (inner / 3).clamp(10, 22);
            s.cut(row + 2, y, split - 1, state.ink(Ink::Normal), &name);
            s.cut(
                row + 2 + split,
                y,
                inner.saturating_sub(split + 1),
                state.ink(Ink::Dim),
                &folder,
            );
            s.region(row, y, width - 2, Hit::Field(3 + i));
            y += 1;
        }
        y += gap;
    }
    if roomy && y < end {
        s.prose(x, y, inner, end, Ink::Dim, note);
    }
}

fn draw_sheet(s: &mut Screen, a: &App, bottom: usize) {
    let Some(sheet) = &a.sheet else { return };
    let width = 84.min(s.width);
    let inner = width.saturating_sub(4);
    let n = sheet.rows.len();
    let typed = strength(sheet.text("Password")).or_else(|| strength(sheet.text("New password")));
    let mut said_below: Vec<String> = Vec::new();
    if matches!(sheet.kind, super::sheet::Kind::Generator)
        && let Ok(profile) = sheet.generator().and_then(|g| g.profile())
    {
        said_below.push(format!("About {:.0} bits", kpz_ffi::profile_entropy(profile)));
    }
    said_below.extend(sheet.notes.iter().cloned());
    let note_rows: usize = said_below
        .iter()
        .map(|t| super::screen::wrapped(t, inner).len())
        .sum();
    let message_rows = if a.message.is_empty() {
        0
    } else {
        super::screen::wrapped(&a.message, inner).len()
    };
    let extra = usize::from(typed.is_some()) + message_rows + note_rows;
    let area = boxed(s, bottom, width, n + extra + 3, sheet.title(), "");
    let (x, end) = (area.x + 1, area.y + area.h - 1);
    let space = area.h.saturating_sub(2);
    // The fields come first; a short window drops the air and then the notes.
    let gap = usize::from(space > n + extra + 1);
    let kept = if space >= 10 {
        extra.min(5)
    } else {
        message_rows.min(2)
    };
    let h = space.saturating_sub(kept + gap).clamp(1, n);
    let mut y = area.y + 1 + gap;
    for (i, (name, cell)) in sheet
        .rows
        .iter()
        .enumerate()
        .skip(first(sheet.focus, n, h))
        .take(h)
    {
        let focus = i == sheet.focus;
        s.region(x, y, width - 2, Hit::Field(i));
        match cell {
            Cell::Text { input, secret, hint } => {
                field(s, x, y, width - 2, name, input, *secret, focus, hint);
            }
            Cell::Choice { options, at } => {
                let value = options.get(*at).copied().unwrap_or_default();
                let label = label_width(width - 2);
                if focus {
                    let pointer = s.theme.glyphs().pointer;
                    s.put(x, y, 1, Ink::Heading, pointer);
                }
                let ink = if focus { Ink::Heading } else { Ink::Dim };
                s.cut(x + 2, y, label - 1, ink, name);
                let text = if focus {
                    format!("< {value} >")
                } else {
                    value.to_owned()
                };
                let start = x + 2 + label;
                s.cut(
                    start,
                    y,
                    (area.x + width - 1).saturating_sub(start),
                    Ink::Normal,
                    &text,
                );
            }
        }
        y += 1;
    }
    let x = area.x + 2;
    y = said(s, a, x, y, inner, end);
    y += gap;
    if let Some(of) = typed {
        y = strength_lines(s, x, y, inner, end, &of);
    }
    for note in &said_below {
        if y < end {
            y = s.prose(x, y, inner, end, Ink::Dim, note);
        }
    }
}

fn form_field(s: &mut Screen, x: usize, y: usize, width: usize, f: &Field, focus: bool, stored: bool) {
    let custom = matches!(f.kind, Kind::Custom { .. });
    let name = if custom { &f.name } else { spoken(&f.name) };
    if f.clear {
        let what = if custom { "field" } else { "value" };
        let dot = s.theme.glyphs().dot;
        let text = format!("{name} {dot} remove {what} {dot} Ctrl+D to undo");
        s.cut(x + 2, y, width.saturating_sub(3), Ink::Warn, &text);
        return;
    }
    let hint = match &f.kind {
        Kind::Tags => " Separated by ;",
        Kind::Expires => " YYYY-MM-DD or YYYY-MM-DD HH:MM, UTC",
        Kind::Custom { known: false, .. } => " Blank keeps value · Ctrl+D removes",
        Kind::Text if f.secret && stored => " Blank keeps value · Ctrl+D removes",
        Kind::Text if f.secret => " Ctrl+G generates one",
        _ => "",
    };
    field(s, x, y, width, name, &f.input, f.secret, focus, hint);
}

fn draw_form(s: &mut Screen, a: &App, bottom: usize, title: &str) {
    let Some(f) = &a.form else { return };
    let width = 90.min(s.width);
    let inner = width.saturating_sub(4);
    let n = f.fields.len();
    let typed = f
        .fields
        .get(f.focus)
        .filter(|field| field.secret && !field.clear)
        .and_then(|field| strength(&field.input.value));
    let head = if f.upgrade {
        "KDBX upgrade required"
    } else if f.weak {
        "Weak key derivation settings"
    } else {
        ""
    };
    let message_rows = if a.message.is_empty() {
        0
    } else {
        super::screen::wrapped(&a.message, inner).len()
    };
    let extra = message_rows + usize::from(!head.is_empty());
    // A line for the strength bar is always kept, so that the box does not jump.
    // The strength keeps its lines while a secret has the keys, so that typing moves nothing.
    let secret = f.fields.get(f.focus).is_some_and(|field| field.secret);
    // Beside the fields' values, or across the box where that is too narrow.
    let label = label_width(width - 2);
    let narrow = width.saturating_sub(label + 5) < 36;
    let bar_width = if narrow {
        inner
    } else {
        width.saturating_sub(label + 5)
    };
    let bar_rows = match &typed {
        Some(of) => strength_rows(bar_width, &of.0),
        None => usize::from(secret),
    };
    let area = boxed(s, bottom, width, n + 2 + bar_rows + extra.max(1), title, "");
    let (x, end) = (area.x + 1, area.y + area.h - 1);
    let space = area.h.saturating_sub(2);
    let gap = usize::from(space >= n + 2 + bar_rows + extra.max(1));
    let below = if space >= 8 {
        extra + bar_rows
    } else {
        message_rows
    };
    let h = space.saturating_sub(below + gap).clamp(1, n);
    let stored = matches!(f.target, Target::Entry(_));
    let mut y = area.y + 1 + gap;
    for (i, field) in f.fields.iter().enumerate().skip(first(f.focus, n, h)).take(h) {
        if y >= end {
            break;
        }
        form_field(s, x, y, width - 2, field, i == f.focus, stored);
        s.region(x, y, width - 2, Hit::Field(i));
        y += 1;
        if i == f.focus
            && let Some(of) = &typed
        {
            let at = if narrow { area.x + 2 } else { x + 2 + label };
            y = strength_lines(s, at, y, bar_width, end, of);
        }
    }
    let x = area.x + 2;
    y = said(s, a, x, y + gap, inner, end);
    if !head.is_empty() && y < end {
        s.prose(x, y, inner, end, Ink::Warn, head);
    }
}

fn draw_confirm(s: &mut Screen, a: &App, bottom: usize) {
    let width = 72.min(s.width);
    let inner = width.saturating_sub(4);
    let lines: Vec<_> = a.question.iter().flat_map(|q| &q.lines).collect();
    let text_rows: usize = lines.iter().map(|l| super::screen::wrapped(l, inner).len()).sum();
    let area = boxed(s, bottom, width, text_rows + 4, "Confirm", "");
    let (x, end) = (area.x + 2, area.y + area.h - 1);
    let space = area.h.saturating_sub(2);
    let gap = usize::from(space >= text_rows + 3);
    let mut y = area.y + 1 + gap;
    // The answers keep the last line.
    let answers = end - 1;
    for (i, line) in lines.iter().enumerate() {
        if y < answers {
            let ink = if i == 0 { Ink::Warn } else { Ink::Normal };
            y = s.prose(x, y, inner, answers, ink, line);
        }
    }
    let at = (y + gap).min(answers);
    s.put(x, at, 1, Ink::Heading, "y");
    s.put(x + 2, at, 3, Ink::Normal, "Yes");
    s.put(x + 9, at, 1, Ink::Heading, "n");
    s.put(x + 11, at, 2, Ink::Normal, "No");
}

fn draw_recovery(s: &mut Screen, a: &App, bottom: usize) {
    let area = page(s, bottom, "Recover", &a.copies.len().to_string());
    let width = s.width.saturating_sub(4);
    let end = area.y + area.h - 1;
    let top = s.prose(
        2,
        area.y + 1,
        width,
        end,
        Ink::Dim,
        "Copies of your databases, newest first. Times are UTC.",
    );
    if a.copies.is_empty() {
        s.prose(
            2,
            top + 1,
            width,
            end,
            Ink::Normal,
            "No copies yet. Every save keeps the file as it was before.",
        );
        return;
    }
    let rows = end.saturating_sub(top);
    let from = first(a.copy, a.copies.len(), rows);
    for ((i, c), y) in a.copies.iter().enumerate().skip(from).take(rows).zip(top..) {
        let kind = if c.pending {
            "Draft"
        } else if c.checkpoint {
            "Checkpoint"
        } else {
            "Backup"
        };
        let at = history::time_text(Some(c.modified));
        let size = c.size.div_ceil(1024);
        let text = format!("{at}   {kind:<10}   {size:>5} KiB   {:.10}", c.database);
        let state = State::of(i == a.copy, true);
        row(s, 1, y, s.width.saturating_sub(2), state, &text, "");
        s.region(0, y, s.width, Hit::Item(i));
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

pub(super) fn draw(a: &App, width: usize, height: usize) -> (Zeroizing<String>, Vec<Region>) {
    draw_with(a, width, height, a.theme)
}

pub(super) fn draw_with(
    a: &App,
    width: usize,
    height: usize,
    theme: Theme,
) -> (Zeroizing<String>, Vec<Region>) {
    use Page::*;
    let (width, height) = (drawn(width), height.min(200));
    // With a shown value the whole frame has its room at once: growing would leave copies
    // of it behind in freed memory.
    let room = if a.reveal.is_some() {
        height * (width * 48 + 256) + 4096
    } else {
        8192
    };
    let mut s = Screen {
        out: Zeroizing::new(String::with_capacity(room)),
        width,
        height,
        theme,
        hits: Vec::new(),
    };
    s.out.push_str("\x1b[0m\x1b[H\x1b[2J");
    if s.width < 27 || s.height < 9 {
        s.put(0, 0, s.width, Ink::Warn, "Resize to 28 x 9");
        return (s.out, s.hits);
    }
    let h = s.height;
    // These say their message under their own fields.
    let own = matches!(a.page, Login | Edit | Sheet | Export | Waiting);
    // One line over the keys, two when the message needs them.
    let message = s.theme.fixed(&a.message).into_owned();
    let space = s.width - 2;
    let lines = super::screen::wrapped(&message, space);
    let message_rows = if own { 0 } else { lines.len().clamp(1, 2) };
    let bottom = h - 1 - message_rows;

    s.put(1, 0, s.width - 1, Ink::Heading, "KeePassZero");
    if let Some(name) = database(a) {
        let dot = s.theme.glyphs().dot;
        s.put(13, 0, 1, Ink::Dim, dot);
        s.cut(15, 0, s.width.saturating_sub(16), Ink::Bold, &name);
    }
    if a.recovery && matches!(a.page, Entries | Groups | Detail | Search) {
        s.right(
            30.min(s.width / 2),
            0,
            s.width - 1,
            Ink::Warn,
            "Recovery copy, read only",
        );
    }
    let seconds = a.clear_after().as_secs();
    let values = format!("Enter Copy for {seconds}s   p Show   Esc Back");
    let footer = match a.page {
        Login => {
            draw_login(&mut s, a, bottom);
            if a.recent().next().is_some() {
                "Enter Unlock   Esc Quit   Tab Next   ↑↓ Recent   Ctrl+N New database   Ctrl+R Recover"
            } else {
                "Enter Unlock   Esc Quit   Tab Next   Ctrl+N New database   Ctrl+R Recover"
            }
        }
        Entries | Groups | Detail | Search => {
            library(&mut s, a, bottom);
            match a.page {
                Search => "Enter Apply   Esc Clear   Ctrl+U Clear text",
                Detail => "? All keys   Esc Back   p Show   t Code   c Copy…   e Edit   ↑↓ Scroll",
                Groups => "? All keys   Tab Entries   g Add group   r Rename   m Move   d Delete",
                _ if a.recovery => {
                    "? All keys   x Restore to a new file   / Search   Enter Details   c Copy…   q Quit"
                }
                _ => {
                    "? All keys   / Search   Enter Details   c Copy…   Tab Groups   Ctrl+L Lock   q Quit   e Edit   n New   s Sort   , Preferences"
                }
            }
        }
        Help => {
            draw_help(&mut s, a, bottom);
            "Esc Back   ↑↓ Scroll"
        }
        Waiting => {
            let area = boxed(&mut s, bottom, 48, 4, "Working", "");
            let width = area.w.saturating_sub(4);
            s.put(
                area.x + 2,
                area.y + 1,
                width,
                Ink::Heading,
                if s.theme.ascii {
                    "One moment..."
                } else {
                    "One moment…"
                },
            );
            said(&mut s, a, area.x + 2, area.y + 3, width, area.y + area.h - 1);
            "Esc Lock"
        }
        Edit => {
            let title = match a.form.as_ref().map(|f| &f.target) {
                Some(Target::New(_)) => "New entry",
                Some(Target::NewGroup(_)) => "New group",
                Some(Target::Group(_)) => "Rename group",
                _ => "Edit entry",
            };
            draw_form(&mut s, a, bottom, title);
            match &a.form {
                Some(f) if f.fields.len() > 1 => {
                    "Ctrl+S Save   Esc Cancel   Tab Next   Ctrl+G Generate   Ctrl+N Add field"
                }
                Some(_) => "Ctrl+S Save   Esc Cancel   Ctrl+U Clear input",
                None => "",
            }
        }
        Sheet => {
            draw_sheet(&mut s, a, bottom);
            if matches!(
                a.sheet.as_ref().map(|s| &s.kind),
                Some(super::sheet::Kind::Preferences)
            ) {
                "Enter Save   Tab Next   ←→ Change a choice   Esc Cancel"
            } else {
                "Enter Go on   Tab Next   ←→ Change a choice   Esc Cancel"
            }
        }
        List => {
            draw_list(&mut s, a, bottom);
            a.list.as_ref().map_or("", |l| match l.kind {
                list::Kind::Values(_) => &values,
                _ => l.footer(),
            })
        }
        Confirm => {
            draw_confirm(&mut s, a, bottom);
            "y Yes   n No"
        }
        Recovery => {
            draw_recovery(&mut s, a, bottom);
            "Enter Inspect   Esc Back"
        }
        Export => {
            let width = 84.min(s.width);
            let rows = 5 + super::screen::wrapped(&a.message, width - 4).len();
            let area = boxed(&mut s, bottom, width, rows, "Restore copy", "");
            let end = area.y + area.h - 1;
            s.cut(
                area.x + 2,
                area.y + 1,
                width - 4,
                Ink::Dim,
                "Restore without overwriting",
            );
            field(
                &mut s,
                area.x + 1,
                area.y + 3,
                width - 2,
                "New file",
                &a.destination,
                false,
                true,
                " Destination path",
            );
            said(&mut s, a, area.x + 2, area.y + 5, width - 4, end);
            "Enter Restore   Esc Cancel"
        }
    };
    if !own {
        let ink = if a.failed { Ink::Warn } else { Ink::Bold };
        for (line, y) in lines.iter().take(message_rows).zip(bottom..) {
            s.put(1, y, space, ink, line);
        }
    }
    keys(&mut s, h - 1, footer);
    s.out.push_str("\x1b[0m");
    (s.out, s.hits)
}
