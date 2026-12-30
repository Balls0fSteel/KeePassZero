//! What the details list shows for an entry, and which website address may be opened. No Win32
//! here, so the rules can be tested without a desktop. A protected value never enters a row: the
//! window reads it when the user asks to see it.
use super::{attachments, fields};
use kpz_ffi::desktop::looks::{CharKind, char_kind};
use kpz_ffi::{EntryDetail, FieldInfo};

/// Shown in place of a value that is hidden. The length says nothing about the value.
pub const DOTS: &str = "••••••••";

/// What a row is, for its look and for what can be done with it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Text,
    /// A protected value: hidden until the user asks to see it.
    Secret,
    /// The one-time code. Its digits never enter a row: the window asks for them as they change.
    Code,
    Site,
    Notes,
    /// An attachment, by its number.
    File(usize),
    /// Something about the entry that is not a field.
    Fact,
    /// How many earlier versions there are.
    Versions,
    /// The tags, drawn as chips.
    Tags,
    /// When the entry was changed or made: the small print below.
    Stamp,
}

/// One row of the details list (a long value takes several lines).
#[derive(Clone, PartialEq, Eq)]
pub struct Row {
    pub label: String,
    /// The name of the entry's field, for reading and copying it. `None` for the other facts.
    pub field: Option<String>,
    /// `None` while the value is a protected one, and for the one-time code.
    pub value: Option<String>,
    pub kind: Kind,
    /// Something to act on: the entry has expired.
    pub warn: bool,
}

impl Row {
    /// Which card the row stands on: the sign-in first, the rest after it. `None`: on none.
    pub fn card(&self) -> Option<u8> {
        match self.kind {
            Kind::Stamp => None,
            Kind::Code => Some(0),
            _ if matches!(self.field.as_deref(), Some("UserName" | "Password" | "URL")) => Some(0),
            _ => Some(1),
        }
    }
}

/// The runs of one kind of character in a shown value, as UTF-16, so that no copy of it is made.
pub fn kinds(units: &[u16]) -> impl Iterator<Item = (CharKind, std::ops::Range<usize>)> + '_ {
    let mut chars = char::decode_utf16(units.iter().copied())
        .map(|c| c.map_or((CharKind::Symbol, 1), |c| (char_kind(c), c.len_utf16())))
        .peekable();
    let mut start = 0;
    std::iter::from_fn(move || {
        let (kind, length) = chars.next()?;
        let mut end = start + length;
        while let Some((_, length)) = chars.next_if(|(next, _)| *next == kind) {
            end += length;
        }
        let run = start..end;
        start = end;
        Some((kind, run))
    })
}

/// Tags, as their row writes them, in lines that fit `room`. `width` is that of one chip with
/// the gap after it; a tag wider than the room has a line of its own.
pub fn chip_lines(tags: &str, room: i32, width: impl Fn(&str) -> i32) -> Vec<String> {
    let mut lines: Vec<String> = Vec::new();
    let mut used = 0;
    for tag in tags.split("; ") {
        let wide = width(tag);
        match lines.last_mut() {
            Some(line) if used + wide <= room => {
                line.push_str("; ");
                line.push_str(tag);
                used += wide;
            }
            _ => {
                lines.push(tag.to_owned());
                used = wide;
            }
        }
    }
    lines
}

/// The rows: user name, password, one-time code, website, then the notes, the custom fields in
/// file order and the rest. The title and the group are in the head above the list. Empty fields are left out,
/// and so are the ones that hold a one-time code or a passkey. `date` writes a time.
pub fn rows(entry: &EntryDetail, now: i64, date: impl Fn(i64) -> String) -> Vec<Row> {
    let mut rows = Vec::new();
    let of_field = |label: &str, f: &FieldInfo, kind: Kind| {
        let hidden = f.sensitive || f.protected;
        Row {
            label: label.to_owned(),
            field: Some(f.name.clone()),
            value: if hidden { None } else { f.value.clone() },
            kind: if hidden { Kind::Secret } else { kind },
            warn: false,
        }
    };
    let find = |name: &str| entry.fields.iter().find(|f| f.name == name && f.has_value);
    rows.extend(find("UserName").map(|f| of_field("Username", f, Kind::Text)));
    rows.extend(find("Password").map(|f| of_field("Password", f, Kind::Text)));
    if entry.has_otp {
        rows.push(Row {
            label: "One-time code".to_owned(),
            field: None,
            value: None,
            kind: Kind::Code,
            warn: false,
        });
    }
    rows.extend(find("URL").map(|f| of_field("Website", f, Kind::Site)));
    rows.extend(find("Notes").map(|f| of_field("Notes", f, Kind::Notes)));
    rows.extend(
        entry
            .fields
            .iter()
            .filter(|f| {
                f.has_value
                    && !["Title", "UserName", "Password", "URL", "Notes"].contains(&f.name.as_str())
                    && !fields::is_managed(&f.name)
            })
            .map(|f| of_field(&f.name, f, Kind::Text)),
    );
    let mut fact = |label: &str, value: String, kind: Kind, warn: bool| {
        rows.push(Row {
            label: label.to_owned(),
            field: None,
            value: Some(value),
            kind,
            warn,
        });
    };
    for (i, file) in entry.attachments.iter().enumerate() {
        fact("File", attachments::describe(file), Kind::File(i), file.damaged);
    }
    if entry.has_passkey {
        fact(
            "Passkey",
            if crate::edition::packaged() {
                "Saved. Browser sign-in needs the portable or installed desktop version."
            } else {
                "Saved. See Menu > Browser integration to sign in on this PC."
            }
            .into(),
            Kind::Fact,
            false,
        );
    }
    if let Some(at) = entry.expires_at {
        let over = at <= now;
        fact(
            if over { "Expired" } else { "Expires" },
            date(at),
            Kind::Fact,
            over,
        );
    }
    // Favorites are a list and a star, not a tag to read again.
    let tags: Vec<String> = entry
        .tags
        .iter()
        .filter(|t| !fields::is_favorite(std::slice::from_ref(t)))
        .cloned()
        .collect();
    if !tags.is_empty() {
        fact("Tags", fields::tags_text(&tags), Kind::Tags, false);
    }
    if entry.history_count > 0 {
        fact(
            "Earlier versions",
            entry.history_count.to_string(),
            Kind::Versions,
            false,
        );
    }
    if let Some(at) = entry.modified {
        fact("Changed", date(at), Kind::Stamp, false);
    }
    if let Some(at) = entry.created {
        fact("Created", date(at), Kind::Stamp, false);
    }
    rows
}

/// The address to open: only a plain http or https one, without the characters that could end
/// the argument it becomes on the browser's command line. One without a scheme gets https.
pub fn web_address(text: &str) -> Option<String> {
    let text = text.trim();
    let text = if text.contains("://") {
        text.to_owned()
    } else {
        // `javascript:` and `mailto:` are schemes too: only a port may follow the host.
        let host = text.split(['/', '?', '#']).next()?;
        let after = host.rfind(']').map_or(host, |i| host.get(i + 1..).unwrap_or(""));
        if let Some((_, port)) = after.split_once(':')
            && port.parse::<u16>().is_err()
        {
            return None;
        }
        format!("https://{text}")
    };
    let (scheme, rest) = text.split_once("://")?;
    let web = scheme.eq_ignore_ascii_case("http") || scheme.eq_ignore_ascii_case("https");
    let host = rest
        .chars()
        .next()
        .is_some_and(|c| c.is_alphanumeric() || c == '[');
    let clean = !text
        .chars()
        .any(|c| c.is_whitespace() || c.is_control() || "\"<>\\^`{|}".contains(c));
    (web && host && clean && text.len() <= 2000).then_some(text)
}

/// Break one line of text (UTF-16) into pieces that fit. `fit` says how many units of the start
/// of a piece fit. A break goes after a space where there is one, never inside a character.
pub fn wrap(text: &[u16], at_spaces: bool, fit: impl Fn(&[u16]) -> usize) -> Vec<&[u16]> {
    let mut pieces = Vec::new();
    let mut rest = text;
    loop {
        let mut end = fit(rest).clamp(1, rest.len().max(1));
        if end >= rest.len() {
            pieces.push(rest);
            return pieces;
        }
        if at_spaces
            && let Some(space) = rest
                .get(..=end)
                .and_then(|start| start.iter().rposition(|c| *c == 0x20))
            && space > 0
        {
            end = space + 1;
        }
        // The second half of a surrogate pair stays with the first.
        if rest.get(end).is_some_and(|c| (0xdc00..0xe000).contains(c)) {
            end = if end > 1 { end - 1 } else { end + 1 };
        }
        let (piece, next) = rest.split_at(end.min(rest.len()));
        pieces.push(piece);
        rest = next;
        if rest.is_empty() {
            return pieces;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn field(name: &str, protected: bool, value: Option<&str>) -> FieldInfo {
        FieldInfo {
            name: name.into(),
            protected,
            sensitive: protected,
            has_value: value.is_some_and(|v| !v.is_empty()),
            value: value.filter(|_| !protected).map(Into::into),
        }
    }

    fn entry(fields: Vec<FieldInfo>) -> EntryDetail {
        EntryDetail {
            id: "e".into(),
            group_id: "g".into(),
            group_path: vec!["Root".into(), "Sub".into()],
            title: None,
            user_name: None,
            url: None,
            notes: None,
            fields,
            attachments: Vec::new(),
            tags: vec!["a".into(), "b".into()],
            icon_id: None,
            custom_icon_id: None,
            foreground_color: None,
            background_color: None,
            override_url: None,
            created: Some(1),
            modified: Some(2),
            accessed: None,
            expires_at: Some(100),
            usage_count: None,
            history_count: 0,
            in_recycle_bin: false,
            has_otp: true,
            has_passkey: false,
        }
    }

    #[test]
    fn passkey_sign_in_points_to_browser_integration_only_when_available() {
        let mut e = entry(Vec::new());
        e.has_passkey = true;
        for packaged in [false, true] {
            let shown = crate::edition::with_edition(packaged, || rows(&e, 100, |t| t.to_string()));
            let hint = shown
                .iter()
                .find(|r| r.label == "Passkey")
                .and_then(|r| r.value.as_deref());
            assert!(hint.is_some_and(|s| s.contains("Browser integration") != packaged));
        }
    }

    #[test]
    fn files_versions_and_an_expiry_have_rows_and_favorite_has_none() {
        let mut e = entry(vec![field("URL", false, Some("example.com"))]);
        e.tags = vec!["Favorite".into()];
        e.has_otp = false;
        e.history_count = 3;
        e.attachments = vec![kpz_ffi::AttachmentInfo {
            name: "a.txt".into(),
            size: Some(5),
            damaged: false,
        }];
        let kinds: Vec<_> = rows(&e, 100, |t| t.to_string())
            .iter()
            .map(|r| (r.kind, r.warn))
            .collect();
        assert_eq!(
            kinds,
            [
                (Kind::Site, false),
                (Kind::File(0), false),
                (Kind::Fact, true),
                (Kind::Versions, false),
                (Kind::Stamp, false),
                (Kind::Stamp, false),
            ]
        );
    }

    #[test]
    fn rows_come_in_order_and_hold_no_protected_value() {
        let e = entry(vec![
            field("Notes", false, Some("n1\nn2")),
            field("Pin", true, Some("x")),
            field("otp", true, Some("x")),
            field("Password", true, Some("x")),
            field("Title", false, Some("t")),
            field("URL", false, Some("")),
            field("Plan", false, Some("p")),
        ]);
        let shown = |now| {
            rows(&e, now, |t| t.to_string())
                .into_iter()
                .map(|r| format!("{}={}", r.label, r.value.unwrap_or_else(|| "?".into())))
                .collect::<Vec<_>>()
        };
        assert_eq!(
            shown(99),
            [
                "Password=?",
                "One-time code=?",
                "Notes=n1\nn2",
                "Pin=?",
                "Plan=p",
                "Expires=100",
                "Tags=a; b",
                "Changed=2",
                "Created=1"
            ]
        );
        assert!(shown(100).contains(&"Expired=100".to_owned()));
    }

    #[test]
    fn the_sign_in_is_on_the_first_card_and_the_dates_on_none() {
        let e = entry(vec![
            field("UserName", false, Some("u")),
            field("Password", true, Some("x")),
            field("Plan", false, Some("p")),
            field("URL", false, Some("example.com")),
        ]);
        let cards: Vec<_> = rows(&e, 0, |t| t.to_string()).iter().map(Row::card).collect();
        let (first, more) = (Some(0), Some(1));
        assert_eq!(cards, [first, first, first, first, more, more, more, None, None]);
    }

    #[test]
    fn runs_of_a_shown_value_are_those_of_its_text() {
        let text = "ab12-\u{e9}x \u{663}!?\u{1f600}\u{1f600}z";
        let units: Vec<u16> = text.encode_utf16().collect();
        let found: Vec<_> = kinds(&units)
            .map(|(kind, run)| (kind, String::from_utf16_lossy(units.get(run).unwrap_or_default())))
            .collect();
        let wanted: Vec<_> = kpz_ffi::desktop::looks::runs(text)
            .map(|(kind, run)| (kind, text[run].to_owned()))
            .collect();
        assert_eq!(found, wanted);
    }

    #[test]
    fn chips_break_into_lines() {
        let wide = |t: &str| t.len() as i32 * 10;
        assert_eq!(chip_lines("ab; cd; ef", 40, wide), ["ab; cd", "ef"]);
        assert_eq!(chip_lines("abcdefgh; a", 40, wide), ["abcdefgh", "a"]);
        assert_eq!(chip_lines("a", 0, wide), ["a"]);
    }

    #[test]
    fn only_web_addresses_open() {
        for good in [
            "https://example.com",
            " HTTP://example.com/a?b=c&d#e ",
            "https://[::1]:8443/",
        ] {
            assert_eq!(web_address(good).as_deref(), Some(good.trim()));
        }
        for bare in [
            "example.com",
            " example.com/a?b=c:d ",
            "localhost:8443/a",
            "[::1]:8443/",
            "[::1]",
        ] {
            assert_eq!(web_address(bare), Some(format!("https://{}", bare.trim())));
        }
        for bad in [
            "",
            "file:///C:/a.exe",
            "ftp://example.com",
            "javascript:alert(1)",
            "mailto:a@example.com",
            "C:/a.exe",
            "//example.com",
            "example.com:port",
            "example.com\" -x",
            "https://",
            "https:///a",
            "cmd://https://a",
            "https://a b",
            "https://a\"-x",
            "https://a\nb",
            "https://{S:host}",
            "C:\\a.exe",
        ] {
            assert_eq!(web_address(bad), None, "{bad}");
        }
    }

    #[test]
    fn long_text_breaks_at_spaces_and_keeps_characters_whole() {
        let split = |text: &str, spaces: bool, width: usize| {
            let units: Vec<u16> = text.encode_utf16().collect();
            wrap(&units, spaces, |t| t.len().min(width))
                .into_iter()
                .map(String::from_utf16_lossy)
                .collect::<Vec<_>>()
        };
        assert_eq!(split("", true, 5), [""]);
        assert_eq!(split("one two three", true, 5), ["one ", "two ", "three"]);
        assert_eq!(split("one two", false, 5), ["one t", "wo"]);
        assert_eq!(split("abcdefgh", true, 3), ["abc", "def", "gh"]);
        assert_eq!(split("ab😀c", true, 3), ["ab", "😀c"]);
        assert_eq!(split("😀😀", true, 1), ["😀", "😀"]);
        assert_eq!(split("abc", true, 0), ["a", "b", "c"]);
    }
}
