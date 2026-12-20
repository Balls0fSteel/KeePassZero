//! Draw using absolute cell coordinates. Only fixed styles and numeric positions
//! can emit ANSI. Untrusted text (including paths and pasted text) goes through put.
use super::{App, Input, Page, Target};
use std::fmt::Write;
use std::time::{SystemTime, UNIX_EPOCH};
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
    fn line(&mut self, y: usize, style: &'static str, text: &str) {
        self.put(1, y, self.width, style, text);
    }
    fn field(&mut self, y: usize, name: &str, input: &Input, secret: bool, focus: bool, hint: &str) {
        let start = if self.width < 50 { 11 } else { 16 };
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
    match i {
        0 => "All entries",
        1 => "One-time codes",
        _ => app
            .reader
            .as_ref()
            .and_then(|r| r.groups.get(i - 2))
            .map_or("", |g| &g.name),
    }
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
        let label = format!("{} entries   ", a.hits.len());
        s.line(1, ACCENT, &label);
        s.put(1 + label.len(), 1, s.width / 3, NORMAL, group(a, a.group));
        s.put(s.width / 2 + 2, 1, s.width / 2, DIM, &a.query.value);
    }
    if wide || a.page == Page::Groups {
        let w = if wide { list - 2 } else { s.width - 1 };
        s.put(1, 2, w, ACCENT, "GROUPS");
        let n = r.groups.len() + 2;
        for (y, i) in (first(a.group, n, h)..n).take(h).enumerate() {
            let indent = if i < 2 {
                0
            } else {
                r.groups
                    .get(i - 2)
                    .map_or(0, |g| 1 + (g.depth as usize).min(w / 3))
            };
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
        for (y, (i, &index)) in a
            .hits
            .iter()
            .enumerate()
            .skip(first(a.selected, a.hits.len(), h))
            .take(h)
            .enumerate()
        {
            let Some(row) = r.entries.get(index) else { continue };
            let style = if i != a.selected {
                NORMAL
            } else if a.page == Page::Entries {
                FOCUS
            } else {
                HEAD
            };
            let split = if w >= 36 { w * 3 / 5 } else { w };
            s.put(
                list + 1,
                3 + y,
                split,
                style,
                row.title
                    .as_deref()
                    .filter(|v| !v.is_empty())
                    .unwrap_or("(untitled)"),
            );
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
        let Some(row) = a.row() else { return };
        let Ok(entry) = r.vault.entry(row.id.clone()) else {
            return;
        };
        let mut y = 3;
        let width = s.width - x;
        if let Some((kind, _)) = a.reveal {
            s.put(
                x,
                y,
                width,
                WARN,
                if kind == 'p' {
                    "Password · hides in 10s"
                } else {
                    "Time code · hides in 10s"
                },
            );
            y += 1;
            // Prevent String growth freeing a buffer containing a reveal.
            s.out.reserve(s.height * (width * 32 + 192) + 1024);
            s.put(x, y, width, WARN, "Unavailable");
            if kind == 'p' {
                if let Ok(bytes) = r.vault.resolve(row.id.clone(), "Password".to_owned()) {
                    let secret = Zeroizing::new(bytes);
                    if let Ok(text) = std::str::from_utf8(&secret) {
                        s.wrap(x, y, FOCUS, text);
                        return;
                    }
                }
            } else if let Ok(time) = SystemTime::now().duration_since(UNIX_EPOCH)
                && let Ok(Some(value)) = r.vault.totp(row.id.clone(), time.as_secs() as i64)
            {
                let code = Zeroizing::new(value.code);
                if value.period > 0 {
                    s.put(x, y, width, FOCUS, &code);
                    s.put(
                        x,
                        y - 1,
                        width,
                        WARN,
                        &format!("Time code · refresh in {}s", value.remaining),
                    );
                }
            }
            y += 1;
        }
        let label = (width / 3).min(16);
        let tags = entry.tags.join(", ");
        let group = entry.group_path.join(" / ");
        let extra = [
            ("Group", group.as_str()),
            ("Tags", tags.as_str()),
            ("Time code", if row.has_otp { "t to reveal" } else { "None" }),
        ];
        for (name, value) in entry
            .fields
            .iter()
            .map(|f| {
                (
                    f.name.as_str(),
                    if f.sensitive {
                        "********"
                    } else {
                        f.value.as_deref().unwrap_or("")
                    },
                )
            })
            .chain(extra)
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

pub(super) fn detail_count(a: &App) -> usize {
    a.reader
        .as_ref()
        .and_then(|r| r.vault.entry(a.row()?.id.clone()).ok())
        .map_or(0, |e| e.fields.len() + 3)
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
        Confirm | Discard => "Confirm",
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
            "Enter Unlock   Tab Next   Ctrl+R Recover   Ctrl+U Clear   Esc Quit"
        }
        Entries | Groups | Detail | Search => {
            library(&mut s, a);
            match a.page {
                Search => "Enter Apply   Esc Clear   Ctrl+U Clear text",
                Detail => "Esc Back   p Password   t Code   e Edit   ↑↓ Scroll   ? Help",
                Groups => "Tab Entries   g Add group   r Rename   n New entry   ? Help",
                _ => "? Help   / Search   Tab Groups   Enter Details   e Edit   n New   Ctrl+L Lock   q Quit",
            }
        }
        Help => {
            let lines = [
                "↑↓ or j/k   Move     PgUp/PgDn   Jump     Home/End",
                "Tab   Groups / entries     /   Search     Esc   Back",
                "Enter   Details     p   Password     t   Time code",
                "n   New entry     e   Edit     d   Delete",
                "g   Add group     r   Rename selected group",
                "Ctrl+S   Save     Ctrl+U   Clear input     Ctrl+J   Newline in notes",
                "Ctrl+D   Toggle removing a protected value",
                "Ctrl+R   Recover     x   Restore to new file",
                "Ctrl+L   Lock     Ctrl+O   Open     Ctrl+Z   Suspend     Ctrl+C   Exit",
                "Secrets hide after 10 seconds. Idle lock after 5 minutes.",
            ];
            for (y, line) in lines.iter().take(h - 3).enumerate() {
                s.line(y + 1, NORMAL, line);
            }
            "Any key to return"
        }
        Waiting => {
            s.line(2, ACCENT, "Please wait");
            "Esc Lock"
        }
        Edit => {
            if let Some(f) = &a.form {
                s.line(
                    1,
                    ACCENT,
                    if f.upgrade {
                        "KDBX upgrade required"
                    } else if f.weak {
                        "Weak key derivation settings"
                    } else {
                        "Edit fields"
                    },
                );
                for (y, (i, field)) in f
                    .fields
                    .iter()
                    .enumerate()
                    .skip(first(f.focus, f.fields.len(), h - 5))
                    .take(h - 5)
                    .enumerate()
                {
                    if field.clear {
                        s.line(
                            y + 2,
                            WARN,
                            &format!("{} · remove value · Ctrl+D to undo", field.name),
                        );
                    } else {
                        s.field(
                            y + 2,
                            field.name,
                            &field.input,
                            field.secret,
                            i == f.focus,
                            if field.secret && matches!(f.target, Target::Entry(_)) {
                                " Blank keeps value · Ctrl+D removes"
                            } else {
                                ""
                            },
                        );
                    }
                }
                "Ctrl+S Save   Tab Next   Ctrl+U Clear input   Esc Cancel"
            } else {
                ""
            }
        }
        Confirm | Discard => {
            s.line(
                2,
                WARN,
                if a.page == Discard {
                    "Discard unsaved edits?"
                } else if a.deleting {
                    "Delete selected entry?"
                } else {
                    "Save and upgrade?"
                },
            );
            if a.deleting {
                s.line(
                    3,
                    NORMAL,
                    a.row().and_then(|r| r.title.as_deref()).unwrap_or("(untitled)"),
                );
            }
            if a.page == Confirm
                && let Some(f) = &a.form
                && f.upgrade
            {
                s.line(4, WARN, "Upgrade original to KDBX 4.1");
                if f.unchecked_header {
                    s.line(5, WARN, "Missing header hash");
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
