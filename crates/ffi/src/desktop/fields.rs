//! Decisions behind the custom field and tag editor. No Win32 here, so the
//! rules can be tested without a desktop. Values stay in wiping containers,
//! and neither a name, a value nor a tag appears in a message.
use crate::{EntryEdit, FieldInfo, SecretString};
use zeroize::Zeroizing;

pub const NAME_LIMIT: usize = 256;
pub const TAG_LIMIT: usize = 256;
/// The five fields the editor shows itself; the core refuses to remove them.
const STANDARD: [&str; 5] = ["Title", "UserName", "Password", "URL", "Notes"];

/// Fields other features own: one-time-code seeds and settings and passkey data.
/// Editing them here could break a code or a passkey, so the list leaves them out.
pub fn is_managed(name: &str) -> bool {
    let lower = name.to_ascii_lowercase();
    lower.starts_with("kpex_passkey_")
        || lower.starts_with("timeotp-")
        || lower.starts_with("hmacotp-")
        || matches!(lower.as_str(), "otp" | "totp seed" | "totp settings")
}

/// One custom field as the editor holds it. `value` is `None` for a protected
/// value the editor never saw: it stays as it is. `from` names the stored field
/// this row started as (`None` for a row added in this editor).
pub struct Custom {
    pub name: String,
    pub value: Option<Zeroizing<String>>,
    pub protected: bool,
    pub from: Option<String>,
}

impl Custom {
    /// The editor rows for an entry's custom fields, in file order.
    pub fn list(fields: &[FieldInfo]) -> Vec<Custom> {
        fields
            .iter()
            .filter(|f| !STANDARD.contains(&f.name.as_str()) && !is_managed(&f.name))
            .map(|f| Custom {
                name: f.name.clone(),
                value: (!f.sensitive).then(|| Zeroizing::new(f.value.clone().unwrap_or_default())),
                protected: f.protected,
                from: Some(f.name.clone()),
            })
            .collect()
    }

    /// One list line. Protected values are never shown.
    pub fn describe(&self) -> String {
        let name = self.name.replace(['\r', '\n'], " ");
        if self.protected {
            let state = if self.value.is_some() { "new value" } else { "kept" };
            return format!("{name}  (protected, {state})");
        }
        // A name like "password": the value is a secret although the file does not say so.
        let Some(value) = self.value.as_ref() else {
            return format!("{name}  (hidden)");
        };
        let first = value.lines().next().unwrap_or("");
        let shown: String = first.chars().take(40).collect();
        let more = if shown.chars().count() < first.chars().count() || value.lines().nth(1).is_some() {
            "…"
        } else {
            ""
        };
        format!("{name} = {shown}{more}")
    }
}

/// Trim and check a custom field name. `others` are the names of the other rows.
pub fn clean_name(raw: &str, others: &[&str]) -> Result<String, &'static str> {
    let name = raw.trim();
    if name.is_empty() {
        Err("Enter a field name.")
    } else if name.chars().count() > NAME_LIMIT {
        Err("That field name is too long.")
    } else if name.chars().any(char::is_control) {
        Err("A field name cannot contain control characters.")
    } else if STANDARD.contains(&name) {
        Err("Title, UserName, Password, URL and Notes have their own boxes. Choose another name.")
    } else if is_managed(name) {
        Err("That name is used for one-time codes or passkeys. Choose another name.")
    } else if others.contains(&name) {
        Err("This entry already has a field with that name.")
    } else {
        Ok(name.to_owned())
    }
}

/// The changes that turn `original` (the stored custom fields) into `current`.
/// Removals come first, so a rename never meets its own old name. A row that
/// needs a protected value the editor never saw is an error: the caller reveals
/// it first (a rename or an unprotect).
pub fn custom_edits(original: &[FieldInfo], current: &[Custom]) -> Result<Vec<EntryEdit>, &'static str> {
    const NEEDS_VALUE: &str = "Cannot read a protected field to rename or unprotect it.";
    let stored = |name: &str| original.iter().find(|f| f.name == name);
    let mut edits = Vec::new();
    for field in original {
        if STANDARD.contains(&field.name.as_str()) || is_managed(&field.name) {
            continue;
        }
        let kept = current
            .iter()
            .any(|c| c.from.as_deref() == Some(field.name.as_str()) && c.name == field.name);
        if !kept {
            edits.push(EntryEdit::RemoveField {
                name: field.name.clone(),
            });
        }
    }
    for row in current {
        let old = row.from.as_deref().and_then(stored);
        let set = |value: &str| EntryEdit::SetField {
            name: row.name.clone(),
            value: SecretString::new(value.to_owned()),
            protect: Some(row.protected),
        };
        match old {
            None => edits.push(set(row.value.as_ref().map_or("", |v| v.as_str()))),
            Some(old) => {
                let renamed = old.name != row.name;
                let shown = row.value.as_ref().map(|v| v.as_str());
                let changed_value = shown.is_some_and(|v| old.sensitive || old.value.as_deref() != Some(v));
                if renamed || changed_value || old.protected != row.protected {
                    let value = shown.or(old.value.as_deref()).ok_or(NEEDS_VALUE)?;
                    edits.push(set(value));
                }
            }
        }
    }
    Ok(edits)
}

/// Split typed tags at commas and semicolons, trim, drop empty ones and repeats
/// (ignoring case; the first spelling wins).
pub fn parse_tags(raw: &str) -> Vec<String> {
    let mut tags: Vec<String> = Vec::new();
    for part in raw.split([',', ';']).map(str::trim).filter(|t| !t.is_empty()) {
        if !tags.iter().any(|t| t.to_lowercase() == part.to_lowercase()) {
            tags.push(part.to_owned());
        }
    }
    tags
}

pub fn tags_text(tags: &[String]) -> String {
    tags.join("; ")
}

pub fn check_tags(tags: &[String]) -> Result<(), &'static str> {
    if tags.iter().any(|t| t.chars().count() > TAG_LIMIT) {
        Err("A tag is too long.")
    } else if tags.iter().any(|t| t.chars().any(char::is_control)) {
        Err("A tag cannot contain control characters.")
    } else {
        Ok(())
    }
}

/// The tags to show: a star says that an entry is a favorite.
pub fn shown_tags(tags: &[String]) -> Vec<String> {
    tags.iter().filter(|t| !is_favorite_tag(t)).cloned().collect()
}

/// The change for the tags box, or `None` when the tag set did not change. The box holds
/// [`shown_tags`], so the tag of a favorite stays whatever is typed.
pub fn tag_edit(original: &[String], raw: &str) -> Result<Option<EntryEdit>, &'static str> {
    let mut tags = parse_tags(raw);
    if !is_favorite(&tags) {
        tags.extend(original.iter().filter(|t| is_favorite_tag(t)).cloned());
    }
    check_tags(&tags)?;
    let same = |a: &[String], b: &[String]| {
        let key = |l: &[String]| {
            let mut v: Vec<String> = l.iter().map(|t| t.to_lowercase()).collect();
            v.sort();
            v
        };
        key(a) == key(b)
    };
    if same(original, &tags) {
        return Ok(None);
    }
    Ok(Some(EntryEdit::SetTags {
        tags: (!tags.is_empty()).then(|| tags.join(";")),
    }))
}

/// The tag that marks a favorite (docs/KDBX.md, Conventions).
const FAVORITE: &str = "Favorite";

fn is_favorite_tag(tag: &str) -> bool {
    ["favorite", "favorites", "favourite", "favourites"].contains(&tag.to_lowercase().as_str())
}

pub fn is_favorite(tags: &[String]) -> bool {
    tags.iter().any(|t| is_favorite_tag(t))
}

/// The edit that makes an entry with `tags` a favorite, or takes every spelling of the tag
/// away. Other tags stay as they are and in order. `None` when there is nothing to do.
pub fn favorite_edit(tags: &[String], on: bool) -> Option<EntryEdit> {
    if is_favorite(tags) == on {
        return None;
    }
    let mut kept: Vec<&str> = tags
        .iter()
        .map(String::as_str)
        .filter(|t| !is_favorite_tag(t))
        .collect();
    if on {
        kept.push(FAVORITE);
    }
    Some(EntryEdit::SetTags {
        tags: (!kept.is_empty()).then(|| kept.join(";")),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_favorite_is_a_tag_in_any_spelling_and_other_tags_stay() {
        let list = |tags: &[&str]| tags.iter().map(|t| (*t).to_owned()).collect::<Vec<_>>();
        let set = |tags: &[&str], on| match favorite_edit(&list(tags), on) {
            Some(EntryEdit::SetTags { tags }) => Some(tags),
            _ => None,
        };
        for tag in ["Favorite", "favorites", "FAVOURITE", "Favourites"] {
            assert!(is_favorite(&list(&["work", tag])), "{tag}");
            assert_eq!(set(&["b", tag, "A", "favorite"], false), Some(Some("b;A".into())));
            assert_eq!(set(&[tag], false), Some(None));
            assert_eq!(set(&[tag], true), None, "already one");
        }
        assert!(!is_favorite(&list(&["my favorite", "favor"])));
        assert_eq!(set(&["b", "A"], true), Some(Some("b;A;Favorite".into())));
        assert_eq!(set(&[], true), Some(Some("Favorite".into())));
        assert_eq!(set(&["b"], false), None);
    }

    fn info(name: &str, protected: bool, value: Option<&str>) -> FieldInfo {
        FieldInfo {
            name: name.into(),
            protected,
            sensitive: protected,
            has_value: value.is_some(),
            value: value.filter(|_| !protected).map(String::from),
        }
    }
    fn row(name: &str, value: Option<&str>, protected: bool, from: Option<&str>) -> Custom {
        Custom {
            name: name.into(),
            value: value.map(|v| Zeroizing::new(v.to_owned())),
            protected,
            from: from.map(String::from),
        }
    }

    #[test]
    fn names_are_validated_like_the_core_and_unique() {
        assert_eq!(clean_name("  Pin ", &["Other"]).as_deref(), Ok("Pin"));
        for bad in [
            "",
            "   ",
            "Title",
            "UserName",
            "Password",
            "URL",
            "Notes",
            "a\tb",
            "otp",
            "KPEX_PASSKEY_X",
        ] {
            assert!(clean_name(bad, &[]).is_err(), "{bad:?}");
        }
        assert!(clean_name("Pin", &["Pin"]).is_err());
        assert!(clean_name(&"x".repeat(NAME_LIMIT + 1), &[]).is_err());
        assert!(clean_name(&"x".repeat(NAME_LIMIT), &[]).is_ok());
    }

    #[test]
    fn a_hidden_value_is_not_shown_as_empty() {
        let hidden = Custom {
            name: "password".into(),
            value: None,
            protected: false,
            from: Some("password".into()),
        };
        assert_eq!(hidden.describe(), "password  (hidden)");
    }

    #[test]
    fn the_list_leaves_out_standard_and_managed_fields() {
        let fields = vec![
            info("Title", false, Some("t")),
            info("Password", true, Some("p")),
            info("Pin", false, Some("1234")),
            info("Token", true, Some("s")),
            info("otp", true, Some("seed")),
            info("KPEX_PASSKEY_RELYING_PARTY", false, Some("x")),
        ];
        let list = Custom::list(&fields);
        assert_eq!(
            list.iter().map(|c| c.name.as_str()).collect::<Vec<_>>(),
            ["Pin", "Token"]
        );
        assert!(matches!(
            list.as_slice(),
            [pin, token] if pin.value.is_some() && token.value.is_none() && token.protected
                && token.describe() == "Token  (protected, kept)"
        ));
    }

    #[test]
    fn untouched_rows_make_no_edits() -> Result<(), &'static str> {
        let fields = vec![info("Pin", false, Some("1234")), info("Token", true, Some("s"))];
        let rows = Custom::list(&fields);
        assert!(custom_edits(&fields, &rows)?.is_empty());
        Ok(())
    }

    #[test]
    fn add_change_protect_rename_and_remove() -> Result<(), &'static str> {
        let fields = vec![
            info("Pin", false, Some("1234")),
            info("Token", true, Some("s")),
            info("Gone", false, Some("x")),
        ];
        let rows = vec![
            row("Pin", Some("1234"), true, Some("Pin")),   // protect only
            row("Token2", Some("s"), true, Some("Token")), // rename, value revealed
            row("Fresh", Some("new"), false, None),        // add
        ];
        let edits = custom_edits(&fields, &rows)?;
        let text: Vec<String> = edits
            .iter()
            .map(|e| match e {
                EntryEdit::RemoveField { name } => format!("remove {name}"),
                EntryEdit::SetField { name, protect, .. } => format!("set {name} {protect:?}"),
                _ => "other".into(),
            })
            .collect();
        assert_eq!(
            text,
            [
                "remove Token",
                "remove Gone",
                "set Pin Some(true)",
                "set Token2 Some(true)",
                "set Fresh Some(false)"
            ]
        );
        Ok(())
    }

    #[test]
    fn a_hidden_value_must_be_revealed_before_a_rename_or_unprotect() {
        let fields = vec![info("Token", true, Some("s"))];
        assert!(custom_edits(&fields, &[row("Token2", None, true, Some("Token"))]).is_err());
        assert!(custom_edits(&fields, &[row("Token", None, false, Some("Token"))]).is_err());
        // A replaced value is enough, and a kept protected value needs nothing.
        assert!(custom_edits(&fields, &[row("Token", Some("n"), true, Some("Token"))]).is_ok());
        assert!(
            custom_edits(&fields, &[row("Token", None, true, Some("Token"))]).is_ok_and(|e| e.is_empty())
        );
    }

    #[test]
    fn tags_are_split_trimmed_and_deduplicated() {
        assert_eq!(parse_tags(" a, b;A ;; c ,"), ["a", "b", "c"]);
        assert!(parse_tags(" ; , ").is_empty());
        assert_eq!(tags_text(&parse_tags("x,y")), "x; y");
        assert!(check_tags(&["a\nb".into()]).is_err());
        assert!(check_tags(&["x".repeat(TAG_LIMIT + 1)]).is_err());
    }

    #[test]
    fn tag_edit_only_when_the_set_changes() -> Result<(), &'static str> {
        let original = vec!["Work".to_owned(), "bank".to_owned()];
        assert!(tag_edit(&original, "bank; WORK")?.is_none());
        assert!(matches!(
            tag_edit(&original, "work, new")?,
            Some(EntryEdit::SetTags { tags: Some(t) }) if t == "work;new"
        ));
        assert!(matches!(
            tag_edit(&original, " ")?,
            Some(EntryEdit::SetTags { tags: None })
        ));
        assert!(tag_edit(&[], "")?.is_none());
        let starred = vec!["work".to_owned(), "Favorite".to_owned()];
        assert_eq!(shown_tags(&starred), ["work"]);
        assert!(tag_edit(&starred, "work")?.is_none());
        assert!(matches!(
            tag_edit(&starred, "home")?,
            Some(EntryEdit::SetTags { tags: Some(t) }) if t == "home;Favorite"
        ));
        Ok(())
    }
}
