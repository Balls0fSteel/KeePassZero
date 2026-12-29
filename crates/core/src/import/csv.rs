//! CSV exports of browsers and password managers. The columns are recognized by their
//! names, so one reader serves Chrome, Edge, Firefox, Safari and Apple Passwords, Bitwarden,
//! 1Password, LastPass, Dashlane, NordPass, Proton Pass, RoboForm, KeePass and KeePassXC.

use kpz_kdbx::secret::SecretString;
use zeroize::Zeroizing;

use super::{ARCHIVED, FAVORITE, ImportError, Record, split_folders};
use crate::time::Timestamp;

/// The text of a file: UTF-8, or UTF-16 with a byte order mark. Another encoding is
/// refused: guessing it would quietly change passwords.
pub(super) fn decode(bytes: &[u8]) -> Result<Zeroizing<String>, ImportError> {
    let wide = |rest: &[u8], unit: fn([u8; 2]) -> u16| {
        let (pairs, odd) = rest.as_chunks::<2>();
        if !odd.is_empty() {
            return Err(ImportError::Damaged);
        }
        let units = Zeroizing::new(pairs.iter().map(|p| unit(*p)).collect::<Vec<u16>>());
        String::from_utf16(&units)
            .map(Zeroizing::new)
            .map_err(|_| ImportError::Damaged)
    };
    match bytes {
        [0xFF, 0xFE, rest @ ..] => wide(rest, u16::from_le_bytes),
        [0xFE, 0xFF, rest @ ..] => wide(rest, u16::from_be_bytes),
        [0xEF, 0xBB, 0xBF, rest @ ..] | rest => std::str::from_utf8(rest)
            .map(|s| Zeroizing::new(s.to_owned()))
            .map_err(|_| ImportError::NotRecognized),
    }
}

/// What a column holds.
#[derive(Clone, PartialEq, Eq)]
enum Column {
    Title,
    User,
    Email,
    Password,
    Url,
    /// Several addresses separated by commas.
    Urls,
    Notes,
    Code,
    Folder,
    /// Folders separated by `\` as well (LastPass).
    Grouping,
    Vault,
    Tags,
    Favorite,
    Archived,
    Created,
    Modified,
    /// Lines of `name: value` (Bitwarden).
    Fields,
    /// The kind of item; some programs write their folders as rows too (NordPass).
    Kind,
    /// Of no use outside the program that wrote it.
    Ignored,
    Custom,
}

fn column(header: &str) -> Column {
    let key: String = header
        .chars()
        .filter(|c| c.is_alphanumeric())
        .flat_map(char::to_lowercase)
        .collect();
    match key.as_str() {
        "title" | "name" | "account" | "accountname" | "entry" | "itemname" => Column::Title,
        "username" | "user" | "login" | "loginname" | "loginusername" | "userid" => Column::User,
        "email" | "emailaddress" => Column::Email,
        "password" | "loginpassword" | "pwd" | "pass" => Column::Password,
        "url" | "website" | "websiteurl" | "websiteaddress" | "site" | "link" | "address" | "webaddress" => {
            Column::Url
        }
        "loginuri" | "urls" | "additionalurls" => Column::Urls,
        "notes" | "note" | "extra" | "comment" | "comments" => Column::Notes,
        "totp" | "otp" | "otpauth" | "logintotp" | "otpsecret" | "otpurl" | "totpsecret" | "2fa" => {
            Column::Code
        }
        "group" | "folder" | "category" | "grouppath" | "collections" => Column::Folder,
        "grouping" => Column::Grouping,
        "vault" => Column::Vault,
        "tags" | "tag" | "labels" => Column::Tags,
        "favorite" | "favourite" | "fav" => Column::Favorite,
        "archived" => Column::Archived,
        "created" | "createtime" | "timecreated" | "creationtime" | "createdat" => Column::Created,
        "modified"
        | "lastmodified"
        | "modifytime"
        | "timepasswordchanged"
        | "lastmodificationtime"
        | "updatedat" => Column::Modified,
        "fields" => Column::Fields,
        "type" => Column::Kind,
        "guid" | "formactionorigin" | "timelastused" | "reprompt" | "icon" | "matchurl" | "rffieldsv2" => {
            Column::Ignored
        }
        _ => Column::Custom,
    }
}

type Row = Vec<SecretString>;

/// Split CSV text into rows. `slash`: a backslash inside quotes escapes the next character
/// (KeePass 1.x), otherwise a doubled quote stands for one quote (RFC 4180).
fn rows(text: &str, delimiter: char, slash: bool, limit: usize) -> Result<Vec<Row>, ImportError> {
    let mut out = Vec::new();
    let mut row: Row = Vec::new();
    // Growing a buffer frees the old one unwiped, so start with room for a usual value.
    let new_cell = || Zeroizing::new(String::with_capacity(256));
    let mut cell = new_cell();
    let mut quoted = false;
    let mut was_quoted = false;
    let mut chars = text.chars().peekable();
    let end = |cell: &mut Zeroizing<String>| SecretString::new(cell.as_str().to_owned());
    while let Some(c) = chars.next() {
        if quoted {
            match c {
                '\\' if slash => cell.push(chars.next().ok_or(ImportError::Damaged)?),
                '"' if !slash && chars.peek() == Some(&'"') => {
                    chars.next();
                    cell.push('"');
                }
                '"' => quoted = false,
                _ => cell.push(c),
            }
            continue;
        }
        match c {
            '"' if cell.is_empty() && !was_quoted => {
                quoted = true;
                was_quoted = true;
            }
            c if c == delimiter => {
                row.push(end(&mut cell));
                cell = new_cell();
                was_quoted = false;
            }
            '\r' | '\n' => {
                if c == '\r' && chars.peek() == Some(&'\n') {
                    chars.next();
                }
                row.push(end(&mut cell));
                cell = new_cell();
                was_quoted = false;
                out.push(std::mem::take(&mut row));
                if out.len() >= limit {
                    return Ok(out);
                }
            }
            c => cell.push(c),
        }
    }
    if quoted {
        return Err(ImportError::Damaged);
    }
    if !cell.is_empty() || !row.is_empty() || was_quoted {
        row.push(end(&mut cell));
        out.push(row);
    }
    out.retain(|r: &Row| r.iter().any(|c| !c.is_empty()));
    Ok(out)
}

/// The delimiter and the columns, when the first line is a header with a password column.
fn header(text: &str) -> Option<(char, Vec<Column>, Row)> {
    [',', ';', '\t'].into_iter().find_map(|d| {
        let first = rows(text, d, false, 1).ok()?.into_iter().next()?;
        let mut columns: Vec<Column> = Vec::with_capacity(first.len());
        for h in &first {
            let c = column(h.as_str());
            // A second column of a kind keeps its own name, or one would replace the other.
            let c = if c != Column::Ignored && columns.contains(&c) {
                Column::Custom
            } else {
                c
            };
            columns.push(c);
        }
        let has = |c: Column| columns.contains(&c);
        (has(Column::Password)
            && (has(Column::Title) || has(Column::User) || has(Column::Email) || has(Column::Url)))
        .then_some((d, columns, first))
    })
}

/// ISO 8601, or Unix time in seconds, milliseconds or microseconds.
fn time(text: &str) -> Option<Timestamp> {
    let text = text.trim();
    if !text.is_empty() && text.bytes().all(|b| b.is_ascii_digit()) {
        let mut n: i64 = text.parse().ok()?;
        while n > 100_000_000_000 {
            n /= 1000;
        }
        return Timestamp::from_unix(n).filter(|_| n > 0);
    }
    Timestamp::parse_iso8601(text)
}

fn yes(text: &str) -> bool {
    matches!(text.trim().to_ascii_lowercase().as_str(), "1" | "true" | "yes")
}

/// Several addresses in one cell: joined with commas, or as a JSON list. A comma may also be
/// part of one address, so split only where every part starts like an address.
fn split_urls(text: &str) -> Vec<String> {
    if text.trim_start().starts_with('[')
        && let Ok(list) = serde_json::from_str(text)
    {
        return list;
    }
    let parts: Vec<&str> = text.split(',').collect();
    if parts.iter().all(|p| p.contains("://")) {
        parts.into_iter().map(str::to_owned).collect()
    } else {
        vec![text.to_owned()]
    }
}

/// The name of an unknown column tells that its values are better hidden.
fn sounds_secret(name: &str) -> bool {
    let name = name.to_lowercase();
    let joined: String = name.chars().filter(|c| c.is_alphanumeric()).collect();
    [
        "password",
        "passwd",
        "passphrase",
        "passcode",
        "secret",
        "private",
        "token",
        "cardnumber",
        "cvc",
        "cvv",
        // Several fields in one cell, hidden ones among them.
        "customfields",
    ]
    .iter()
    .any(|w| joined.contains(w))
        || name
            .split(|c: char| !c.is_alphanumeric())
            .any(|w| matches!(w, "pin" | "puk" | "key" | "ssn" | "csc" | "code" | "pwd" | "pass"))
}

/// The text without empty lines and the `sep=;` line spreadsheets put before the header.
fn from_header(text: &str) -> &str {
    let text = text.trim_start_matches(['\r', '\n']);
    let line = text.lines().next().unwrap_or("");
    let is_hint = line
        .trim_matches('"')
        .get(..4)
        .is_some_and(|s| s.eq_ignore_ascii_case("sep="))
        && line.trim_matches('"').chars().count() == 5;
    if is_hint {
        text[line.len()..].trim_start_matches(['\r', '\n'])
    } else {
        text
    }
}

pub(super) fn read(text: &str) -> Result<Vec<Record>, ImportError> {
    let text = from_header(text);
    let (delimiter, columns, names) = header(text).ok_or(ImportError::NotRecognized)?;
    let is = |i: usize, s: &str| names.get(i).is_some_and(|n| n.as_str() == s);
    // KeePass's "CSV (1.x)" escapes with backslashes; its header is always this one.
    let slash = is(0, "Account") && is(1, "Login Name") && is(3, "Web Site") && is(4, "Comments");
    let mut records = Vec::new();
    let rows = rows(text, delimiter, slash, usize::MAX)?;
    // A file without a header that names each value beside it (Enpass) repeats the names. Read
    // as a header, its first login would be lost and a password become a field name.
    let repeats = |row: &Row| {
        let mut known = (0..names.len()).filter(|i| !matches!(columns.get(*i), None | Some(Column::Custom)));
        known.all(|i| row.get(i).map(|v| v.as_str()) == names.get(i).map(|n| n.as_str()))
    };
    if rows.iter().skip(1).any(repeats) {
        return Err(ImportError::NotRecognized);
    }
    for row in rows.into_iter().skip(1) {
        let mut r = Record::default();
        let mut vault = None;
        let mut is_folder = false;
        for (i, value) in row.into_iter().enumerate() {
            if value.is_empty() {
                continue;
            }
            let v = value.as_str();
            match columns.get(i).unwrap_or(&Column::Custom) {
                Column::Title => v.trim().clone_into(&mut r.title),
                Column::User => {
                    // An address read before the user name moves aside.
                    let email = std::mem::replace(&mut r.user, value);
                    if email.as_str() != r.user.as_str() {
                        r.add_custom("Email", email, false);
                    }
                }
                Column::Email if r.user.is_empty() => r.user = value,
                Column::Email => {
                    if v != r.user.as_str() {
                        r.add_custom("Email", value, false);
                    }
                }
                Column::Password => r.password = value,
                // LastPass marks secure notes with this address.
                Column::Url if v == "http://sn" => {}
                Column::Url | Column::Urls => split_urls(v).iter().for_each(|u| r.add_url(u)),
                Column::Kind => is_folder = v.trim().eq_ignore_ascii_case("folder"),
                Column::Notes => r.notes = value,
                Column::Code => r.code = Some(value),
                Column::Folder => r.folders = split_folders(v, &['/']),
                Column::Grouping => r.folders = split_folders(v, &['/', '\\']),
                Column::Vault => vault = Some(v.trim().to_owned()),
                Column::Tags => r.tag(v),
                Column::Favorite => {
                    if yes(v) {
                        r.tag(FAVORITE);
                    }
                }
                Column::Archived => {
                    if yes(v) {
                        r.tag(ARCHIVED);
                    }
                }
                Column::Created => r.created = time(v),
                Column::Modified => r.modified = time(v),
                Column::Fields => {
                    for line in v.lines() {
                        match line.split_once(": ") {
                            Some((n, x)) => r.add_custom(n, SecretString::new(x.to_owned()), true),
                            None => r.add_custom("Field", SecretString::new(line.to_owned()), true),
                        }
                    }
                }
                Column::Ignored => {}
                // An empty list in JSON.
                Column::Custom if v == "[]" => {}
                Column::Custom => {
                    let named = names.get(i).map(|n| n.as_str().trim()).filter(|n| !n.is_empty());
                    match named {
                        Some(n) => r.add_custom(n, value, sounds_secret(n)),
                        // Nobody knows what a cell beyond the header holds.
                        None => r.add_custom(&format!("Column {}", i + 1), value, true),
                    }
                }
            }
        }
        if let Some(v) = vault.filter(|v| !v.is_empty()) {
            r.folders.insert(0, v);
        }
        let has_content = !r.user.is_empty() || !r.password.is_empty() || !r.url.is_empty();
        if is_folder && !has_content && r.notes.is_empty() && r.custom.is_empty() {
            continue;
        }
        records.push(r);
    }
    // KeePassXC's paths all start with the name of its root group, which is not a folder.
    if names.iter().any(|n| n.as_str() == "Last Modified") && names.iter().any(|n| n.as_str() == "Created") {
        let root = records.first().and_then(|r| r.folders.first()).cloned();
        if root.is_some() && records.iter().all(|r| r.folders.first() == root.as_ref()) {
            for r in &mut records {
                r.folders.remove(0);
            }
        }
    }
    Ok(records)
}
