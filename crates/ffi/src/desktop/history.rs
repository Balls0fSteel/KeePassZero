//! Decisions behind the entry history dialog. No Win32 here, so the rules can
//! be tested without a desktop. Nothing here reads a password or any other
//! protected value: the lines carry the title, user name, times and field
//! names only.
use crate::{EntryDetail, FieldInfo, HistoryComparison, HistoryVersion};

/// The versions to list, newest first. Versions without a time sort last.
pub fn newest_first(mut versions: Vec<HistoryVersion>) -> Vec<HistoryVersion> {
    versions.sort_by(|a, b| {
        b.entry
            .modified
            .cmp(&a.entry.modified)
            .then(b.index.cmp(&a.index))
    });
    versions
}

/// `YYYY-MM-DD HH:MM:SS UTC` for Unix seconds.
pub fn time_text(unix: Option<i64>) -> String {
    let Some(t) = unix else {
        return "unknown time".into();
    };
    let days = t.div_euclid(86_400);
    let secs = t.rem_euclid(86_400);
    // Civil date from a day count (proleptic Gregorian, days since 1970-01-01).
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097);
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let day = doy - (153 * mp + 2) / 5 + 1;
    let month = if mp < 10 { mp + 3 } else { mp - 9 };
    let year = yoe + era * 400 + i64::from(month <= 2);
    format!(
        "{year:04}-{month:02}-{day:02} {:02}:{:02}:{:02} UTC",
        secs / 3600,
        secs % 3600 / 60,
        secs % 60
    )
}

fn one_line(text: Option<&str>) -> String {
    let text = text.unwrap_or("").replace(['\r', '\n'], " ");
    let shown: String = text.chars().take(60).collect();
    if shown.is_empty() { "—".into() } else { shown }
}

/// One list row: time (as the client writes it), title and user name.
pub fn row_text(entry: &EntryDetail, when: &str) -> String {
    format!(
        "{}  |  {}  |  {}",
        when,
        one_line(entry.title.as_deref()),
        one_line(entry.user_name.as_deref())
    )
}

fn field<'a>(list: &'a [FieldInfo], name: &str) -> Option<&'a FieldInfo> {
    list.iter().find(|f| f.name == name)
}

/// What differs between a version and the current entry, as lines of text:
/// field names with "changed", "added" (only in the current entry) or "removed"
/// (only in the version), then tags, icon, expiry and attachments. No value is shown.
pub fn compare_lines(c: &HistoryComparison) -> Vec<String> {
    let (old, new) = (&c.previous, &c.current);
    let mut lines = Vec::new();
    for f in &new.fields {
        match field(&old.fields, &f.name) {
            None => lines.push(format!("{}: added since this version", f.name)),
            Some(_) if c.changed_fields.contains(&f.name) => lines.push(format!("{}: changed", f.name)),
            Some(_) => {}
        }
    }
    for f in &old.fields {
        if field(&new.fields, &f.name).is_none() {
            lines.push(format!("{}: removed since this version", f.name));
        }
    }
    let lower = |l: &[String]| {
        let mut v: Vec<String> = l.iter().map(|t| t.to_lowercase()).collect();
        v.sort();
        v
    };
    if lower(&old.tags) != lower(&new.tags) {
        lines.push("Tags: changed".into());
    }
    let icon = |e: &EntryDetail| (e.icon_id.unwrap_or(0), e.custom_icon_id.clone());
    if icon(old) != icon(new) {
        lines.push("Icon: changed".into());
    }
    if old.expires_at != new.expires_at {
        lines.push("Expiry: changed".into());
    }
    for a in &new.attachments {
        match old.attachments.iter().find(|o| o.name == a.name) {
            None => lines.push(format!("Attachment {}: added since this version", a.name)),
            Some(o) if o.size != a.size => lines.push(format!("Attachment {}: changed", a.name)),
            Some(_) => {}
        }
    }
    for o in &old.attachments {
        if !new.attachments.iter().any(|a| a.name == o.name) {
            lines.push(format!("Attachment {}: removed since this version", o.name));
        }
    }
    lines
}

/// The text of the compare message box, with the time in UTC.
pub fn compare_text(c: &HistoryComparison) -> String {
    compare_text_at(c, &time_text(c.previous.modified))
}

/// The text of the compare message box, with the version's time as the client writes it.
pub fn compare_text_at(c: &HistoryComparison, when: &str) -> String {
    let lines = compare_lines(c);
    let head = format!("Version from {when} compared with the current entry.");
    if lines.is_empty() {
        format!("{head}\r\n\r\nNo field differs. Values are never shown here.")
    } else {
        format!(
            "{head}\r\n\r\n{}\r\n\r\nValues are never shown here.",
            lines.join("\r\n")
        )
    }
}

pub fn confirm_restore(when: &str) -> String {
    format!(
        "Restore the version from {}? It becomes the current entry. The present version stays in the entry history. The change is saved at once.",
        when
    )
}

pub fn confirm_delete(when: &str) -> String {
    format!(
        "Delete the version from {} from the entry history? The change is saved at once. The previous file is kept in Recover.",
        when
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::AttachmentInfo;

    fn field(name: &str, protected: bool) -> FieldInfo {
        FieldInfo {
            name: name.into(),
            protected,
            sensitive: protected,
            has_value: true,
            value: None,
        }
    }
    fn detail(fields: Vec<FieldInfo>, tags: &[&str], modified: Option<i64>) -> EntryDetail {
        EntryDetail {
            id: "e".into(),
            group_id: "g".into(),
            group_path: Vec::new(),
            title: Some("Site".into()),
            user_name: Some("me".into()),
            url: None,
            notes: None,
            fields,
            attachments: Vec::<AttachmentInfo>::new(),
            tags: tags.iter().map(|t| (*t).into()).collect(),
            icon_id: None,
            custom_icon_id: None,
            foreground_color: None,
            background_color: None,
            override_url: None,
            created: None,
            modified,
            accessed: None,
            expires_at: None,
            usage_count: None,
            history_count: 0,
            in_recycle_bin: false,
            has_otp: false,
            has_passkey: false,
        }
    }

    #[test]
    fn times_are_utc_civil_dates() {
        assert_eq!(time_text(Some(0)), "1970-01-01 00:00:00 UTC");
        assert_eq!(time_text(Some(951_782_400)), "2000-02-29 00:00:00 UTC");
        assert_eq!(time_text(Some(1_767_225_599)), "2025-12-31 23:59:59 UTC");
        assert_eq!(time_text(Some(-1)), "1969-12-31 23:59:59 UTC");
        assert_eq!(time_text(None), "unknown time");
    }

    #[test]
    fn versions_list_newest_first_without_secrets() {
        let v = |index, modified| HistoryVersion {
            index,
            entry: detail(vec![field("Password", true)], &[], modified),
        };
        let sorted = newest_first(vec![v(0, Some(10)), v(1, Some(30)), v(2, None), v(3, Some(20))]);
        assert_eq!(sorted.iter().map(|s| s.index).collect::<Vec<_>>(), [1, 3, 0, 2]);
        assert!(sorted.first().is_some_and(|v| {
            let row = row_text(&v.entry, "then");
            row.contains("Site") && row.contains("me") && row.contains("then")
        }));
    }

    #[test]
    fn comparison_names_changed_added_and_removed_fields() {
        let c = HistoryComparison {
            previous: detail(
                vec![
                    field("Title", false),
                    field("Old", false),
                    field("Password", true),
                ],
                &["a"],
                Some(5),
            ),
            current: detail(
                vec![
                    field("Title", false),
                    field("New", false),
                    field("Password", true),
                ],
                &["a", "b"],
                Some(9),
            ),
            changed_fields: vec!["Password".into()],
        };
        assert_eq!(
            compare_lines(&c),
            [
                "New: added since this version",
                "Password: changed",
                "Old: removed since this version",
                "Tags: changed"
            ]
        );
        assert!(compare_text(&c).contains("never shown"));
        assert!(compare_text(&c).starts_with("Version from 1970-01-01 00:00:05 UTC compared"));
        let local = compare_text_at(&c, "1970-01-01 02:00");
        assert!(local.starts_with("Version from 1970-01-01 02:00 compared") && !local.contains("UTC"));
        let same = HistoryComparison {
            previous: detail(vec![field("Title", false)], &[], None),
            current: detail(vec![field("Title", false)], &[], None),
            changed_fields: Vec::new(),
        };
        assert!(compare_text(&same).contains("No field differs"));
        // The plain key is what an entry without an icon shows.
        let mut other = same.clone();
        other.current.icon_id = Some(0);
        assert!(compare_lines(&other).is_empty());
        other.current.icon_id = Some(12);
        other.current.expires_at = Some(9);
        assert_eq!(compare_lines(&other), ["Icon: changed", "Expiry: changed"]);
        other = same;
        other.previous.custom_icon_id = Some("picture".into());
        assert_eq!(compare_lines(&other), ["Icon: changed"]);
    }
}
