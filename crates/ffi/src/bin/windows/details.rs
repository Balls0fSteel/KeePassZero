//! What the details list shows for an entry, and which website address may be opened. No Win32
//! here, so the rules can be tested without a desktop. A protected value never enters a row: the
//! window reads it when the user asks to see it.
use super::{attachments, fields};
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

/// The rows: user name, password, one-time code, website, the custom fields in file order, then
/// the rest. The title and the group are in the head above the list. Empty fields are left out,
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
    rows.extend(find("Notes").map(|f| of_field("Notes", f, Kind::Notes)));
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
    // Favorites are a list and a star, not a tag to read again.
    let tags: Vec<String> = entry
        .tags
        .iter()
        .filter(|t| !fields::is_favorite(std::slice::from_ref(t)))
        .cloned()
        .collect();
    if !tags.is_empty() {
        fact("Tags", fields::tags_text(&tags), Kind::Fact, false);
    }
    if entry.has_passkey {
        fact(
            "Passkey",
            "Saved. Sign in with it on a Mac or a phone.".into(),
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
    if let Some(at) = entry.modified {
        fact("Changed", date(at), Kind::Fact, false);
    }
    if let Some(at) = entry.created {
        fact("Created", date(at), Kind::Fact, false);
    }
    if entry.history_count > 0 {
        fact(
            "Earlier versions",
            entry.history_count.to_string(),
            Kind::Versions,
            false,
        );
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
                (Kind::Fact, false),
                (Kind::Fact, false),
                (Kind::Versions, false),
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
                "Pin=?",
                "Plan=p",
                "Notes=n1\nn2",
                "Tags=a; b",
                "Expires=100",
                "Changed=2",
                "Created=1"
            ]
        );
        assert!(shown(100).contains(&"Expired=100".to_owned()));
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
