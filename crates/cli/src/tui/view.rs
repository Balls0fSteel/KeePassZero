//! Draw using absolute cell coordinates. Only fixed styles and numeric positions
//! can emit ANSI. Untrusted text (including paths and pasted text) goes through put.
use super::input::{Field, Kind};
use super::{App, Input, LISTS, Page, Reveal, Target, list, now, sheet::Cell};
use kpz_ffi::desktop::{fields, history, passgen};
use std::fmt::Write;
use unicode_width::UnicodeWidthChar;
use zeroize::Zeroizing;

const HEAD: &str = "1;97;44";
const FOCUS: &str = "1;30;46";
const ACCENT: &str = "1;96";
const DIM: &str = "90";
const WARN: &str = "1;93";
const NORMAL: &str = "0";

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
}

impl Screen {
    fn put(&mut self, x: usize, y: usize, width: usize, style: &'static str, text: &str) {
        if x >= self.width || y >= self.height {
            return;
        }
        let _ = write!(self.out, "\x1b[{};{}H\x1b[0;{style}m", y + 1, x + 1);
        let mut left = width.min(self.width - x);
        for c in text.chars().map(printable).take(left * 8) {
            let w = c.width().unwrap_or(1);
            if w > left {
                break;
            }
            self.out.push(c);
            left -= w;
        }
        if style == FOCUS || style == HEAD {
            self.out.extend(std::iter::repeat_n(' ', left));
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
        let space = self.width - start;
        if input.value.is_empty() && !hint.is_empty() {
            self.put(start, y, space, DIM, hint);
        }
        let mut col = start;
        if secret {
            if !input.value.is_empty() {
                self.put(start, y, space, NORMAL, "********");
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
                NORMAL,
                input.before().get(begin..).unwrap_or_default(),
            );
            col += used;
            self.put(col + usize::from(focus), y, space, NORMAL, input.after());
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

/// Every key, for the help page.
pub(super) const HELP: [&str; 27] = [
    "↑↓ or j/k   Move     PgUp/PgDn   Jump     Home/End",
    "Tab   Groups / entries     /   Search     Esc   Back",
    "Enter   Details     p   Password     t   Time code",
    "c   Copy or show a value     h   History     a   Attachments",
    "n   New entry     e   Edit     d   Delete     y   Duplicate",
    "f   Favorite on or off     o   Set up or remove a one-time code",
    "m   Move the entry, or the group in the group list",
    "g   Add group     r   Rename group     d   Delete group",
    "u   Undo     U   Redo     E   Empty the recycle bin",
    "w   Password health     i   Import     X   Export CSV",
    "S   Database settings     K   Change master key",
    "Ctrl+R   Recover     x   Restore a copy to a new file",
    "Ctrl+L   Lock     Ctrl+O   Open     Ctrl+Z   Suspend     Ctrl+C   Exit",
    "",
    "In a form",
    "Tab   Next     Ctrl+S   Save     Ctrl+U   Clear input",
    "Ctrl+G   Generate a password     Ctrl+J   Newline in notes",
    "Ctrl+N   Add a field     Ctrl+T   Protect it or not",
    "Ctrl+D   Remove a protected value or a field, or take that back",
    "",
    "Search looks in titles, names, URLs, notes, tags and fields.",
    "More terms narrow it. tag:work, title:, user:, url:, notes: and",
    "-word are understood.",
    "Secrets hide after 10 seconds. Idle lock after 5 minutes.",
    "Copying uses the terminal's clipboard (OSC 52). It is cleared after",
    "30 seconds, at lock and at exit. Some terminals ignore both, and a",
    "clipboard history can keep a copy. Not in tmux or screen.",
];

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
            return (code.period > 0).then(|| Zeroizing::new(code.code));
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
    let Some((what, _)) = &a.reveal else { return y };
    let width = s.width - x;
    let label = match what {
        Reveal::Password => "Password · hides in 10s".to_owned(),
        Reveal::Version(_) => "Old password · hides in 10s".to_owned(),
        Reveal::Value(name) => format!("{name} · hides in 10s"),
        Reveal::Code => {
            let period = a
                .reader
                .as_ref()
                .zip(a.row())
                .and_then(|(r, row)| r.vault.totp(row.id.clone(), now()).ok()?);
            match period {
                Some(code) if code.period > 0 => {
                    drop(Zeroizing::new(code.code));
                    format!("Time code · refresh in {}s", code.remaining)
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
        .map(|f| {
            let value = match &f.value {
                _ if f.sensitive => "********",
                Some(value) => value,
                None => "",
            };
            (f.name.clone(), value.to_owned())
        })
        .collect();
    let mut add = |name: &str, value: String| lines.push((name.to_owned(), value));
    add("Group", entry.group_path.join(" / "));
    add("Tags", entry.tags.join(", "));
    add(
        "Time code",
        if entry.has_otp { "t to reveal" } else { "None" }.into(),
    );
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
        s.line(y + 2, if i == list.at { FOCUS } else { NORMAL }, &item.text);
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
    let h = (s.height - 4 - notes).min(n);
    let mut y = 1;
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
    if field.clear {
        let what = if custom { "field" } else { "value" };
        s.line(
            y,
            WARN,
            &format!("{} · remove {what} · Ctrl+D to undo", field.name),
        );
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
    s.field(y, &field.name, &field.input, field.secret, focus, hint);
}

fn library(s: &mut Screen, a: &App) {
    let Some(r) = &a.reader else { return };
    let h = s.height - 6;
    let wide = s.width >= 100;
    let list = if wide { s.width / 4 } else { 0 };
    let detail = if wide { s.width * 3 / 5 } else { 0 };
    if a.page == Page::Search {
        s.field(1, "Search", &a.query, false, true, " Type to filter");
    } else {
        let label = match a.hits.len() {
            1 => "1 entry   ".to_owned(),
            n => format!("{n} entries   "),
        };
        s.line(1, ACCENT, &label);
        s.put(1 + label.len(), 1, s.width / 3, NORMAL, group(a, a.group));
        s.put(s.width / 2 + 2, 1, s.width / 2, DIM, &a.query.value);
    }
    if wide || a.page == Page::Groups {
        let w = if wide { list - 2 } else { s.width - 1 };
        s.put(1, 2, w, ACCENT, "GROUPS");
        let n = r.groups.len() + LISTS.len();
        for (y, i) in (first(a.group, n, h)..n).take(h).enumerate() {
            let indent = i
                .checked_sub(LISTS.len())
                .and_then(|i| r.groups.get(i))
                .map_or(0, |g| 1 + (g.depth as usize).min(w / 3));
            s.put(
                1 + indent,
                3 + y,
                w - indent,
                if i != a.group {
                    NORMAL
                } else if a.page == Page::Groups {
                    FOCUS
                } else {
                    HEAD
                },
                group(a, i),
            );
        }
    }
    if wide || !matches!(a.page, Page::Groups | Page::Detail) {
        let w = if wide { detail - list - 2 } else { s.width - 1 };
        s.put(list + 1, 2, w, ACCENT, "ENTRIES");
        if a.hits.is_empty() {
            s.put(list + 1, 3, w, DIM, "No entries");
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
                HEAD
            };
            let split = if w >= 36 { w * 3 / 5 } else { w };
            let title = row
                .title
                .as_deref()
                .filter(|v| !v.is_empty())
                .unwrap_or("(untitled)");
            let mark = if fields::is_favorite(&row.tags) {
                "★ "
            } else {
                ""
            };
            s.put(list + 1, 3 + y, split, style, &format!("{mark}{title}"));
            if split < w {
                s.put(
                    list + 1 + split,
                    3 + y,
                    w - split,
                    style,
                    row.user_name.as_deref().unwrap_or(""),
                );
            }
        }
    }
    if wide || a.page == Page::Detail {
        let x = detail + 1;
        s.put(
            x,
            2,
            s.width,
            if a.page == Page::Detail { FOCUS } else { ACCENT },
            "DETAILS",
        );
        let mut y = draw_reveal(s, a, x, 3);
        if a.reveal.is_some() && y >= s.height - 3 {
            return;
        }
        let label = ((s.width - x) / 3).min(16);
        for (name, value) in details(a)
            .iter()
            .skip(a.scroll)
            .take((s.height - 3).saturating_sub(y))
        {
            s.put(x, y, label - 1, ACCENT, name);
            y = s.wrap(x + label, y, NORMAL, value);
            if y >= s.height - 3 {
                break;
            }
        }
    }
}

pub(super) fn draw(a: &App, width: usize, height: usize) -> Zeroizing<String> {
    use Page::*;
    let mut s = Screen {
        out: Zeroizing::new(String::with_capacity(8192)),
        width: width.saturating_sub(1).min(500),
        height: height.min(200),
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
        _ if a.recovery => "Read only · x Restore",
        _ => "Vault",
    };
    s.put(0, 0, s.width, HEAD, &format!(" KeePassZero   /   {title}"));
    let footer = match a.page {
        Login => {
            let [path, key, password] = &a.login;
            s.line(1, ACCENT, "Open a local KDBX file");
            s.field(2, "Database", path, false, a.focus == 0, " Path to file");
            s.field(3, "Key file", key, false, a.focus == 1, " Optional");
            s.field(4, "Password", password, true, a.focus == 2, "");
            "Enter Unlock   Tab Next   Ctrl+N New database   Ctrl+R Recover   Esc Quit"
        }
        Entries | Groups | Detail | Search => {
            library(&mut s, a);
            match a.page {
                Search => "Enter Apply   Esc Clear   Ctrl+U Clear text",
                Detail => "Esc Back   p Password   t Code   c Copy   e Edit   ↑↓ Scroll   ? All keys",
                Groups => "Tab Entries   g Add group   r Rename   m Move   d Delete   ? All keys",
                _ => {
                    "? All keys   / Search   Tab Groups   Enter Details   e Edit   n New   Ctrl+L Lock   q Quit"
                }
            }
        }
        Help => {
            for (y, line) in HELP.iter().skip(a.scroll).take(h - 5).enumerate() {
                s.line(y + 1, NORMAL, line);
            }
            "↑↓ Scroll   Any other key returns"
        }
        Waiting => {
            s.line(2, ACCENT, "Please wait");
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
                    None => "Edit fields".into(),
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
                "Copies · newest first · database ID / Unix time / bytes",
            );
            if a.copies.is_empty() {
                s.line(2, DIM, "No recovery copies");
            }
            for (y, (i, c)) in a
                .copies
                .iter()
                .enumerate()
                .skip(first(a.copy, a.copies.len(), h - 5))
                .take(h - 5)
                .enumerate()
            {
                s.line(
                    y + 2,
                    if i == a.copy { FOCUS } else { NORMAL },
                    &format!(
                        "{}  {:.10}  {}  {}",
                        if c.pending {
                            "Draft "
                        } else if c.checkpoint {
                            "Checkpoint"
                        } else {
                            "Backup"
                        },
                        c.database,
                        c.modified,
                        c.size
                    ),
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
    s.line(
        h - 3,
        WARN,
        &a.message.chars().take(s.width - 1).collect::<String>(),
    );
    s.line(
        h - 2,
        WARN,
        &a.message.chars().skip(s.width - 1).collect::<String>(),
    );
    s.line(h - 1, ACCENT, footer);
    s.out.push_str("\x1b[0m");
    s.out
}
