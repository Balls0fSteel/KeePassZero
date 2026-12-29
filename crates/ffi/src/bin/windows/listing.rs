//! The lines of the list on the left (all entries, the ready-made lists, the groups, the tags)
//! and the order of the entries. No Win32 here, so the rules can be tested without a desktop.
use super::fields;
use kpz_ffi::desktop::health::SOON_DAYS;
use kpz_ffi::{EntrySummary, GroupInfo, SearchOptions};

/// The lines before the groups.
pub const LISTS: [&str; 5] = [
    "All entries",
    "Favorites",
    "One-time codes",
    "Passkeys",
    "Expired or expiring",
];

/// What a line stands for.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Place {
    All,
    Favorites,
    Codes,
    Passkeys,
    /// Expired, or expires within the days that Password health looks ahead.
    Expiring,
    Group(String),
    Tag(String),
}

impl Place {
    pub fn at(line: usize, folders: &[GroupInfo], tags: &[String]) -> Place {
        let group = line.checked_sub(LISTS.len());
        match (line, group) {
            (1, _) => Place::Favorites,
            (2, _) => Place::Codes,
            (3, _) => Place::Passkeys,
            (4, _) => Place::Expiring,
            (_, Some(i)) => match (folders.get(i), tags.get(i.saturating_sub(folders.len()))) {
                (Some(group), _) => Place::Group(group.id.clone()),
                (None, Some(tag)) => Place::Tag(tag.clone()),
                (None, None) => Place::All,
            },
            _ => Place::All,
        }
    }

    /// The line this place is on now, if it is still there.
    pub fn line(&self, folders: &[GroupInfo], tags: &[String]) -> Option<usize> {
        match self {
            Place::All => Some(0),
            Place::Favorites => Some(1),
            Place::Codes => Some(2),
            Place::Passkeys => Some(3),
            Place::Expiring => Some(4),
            Place::Group(id) => folders.iter().position(|g| g.id == *id).map(|i| i + LISTS.len()),
            Place::Tag(tag) => tags
                .iter()
                .position(|t| t.to_lowercase() == tag.to_lowercase())
                .map(|i| i + LISTS.len() + folders.len()),
        }
    }

    /// Whether this is the recycle bin or a group in it.
    pub fn in_bin(&self, folders: &[GroupInfo]) -> bool {
        matches!(self, Place::Group(id)
            if folders.iter().any(|g| g.id == *id && (g.is_recycle_bin || g.in_recycle_bin)))
    }

    /// What to list. A search looks everywhere, or in the whole recycle bin while a place in it
    /// is chosen; without one a group shows its own entries.
    pub fn options(&self, now: i64, searching: bool, folders: &[GroupInfo]) -> SearchOptions {
        let mut options = SearchOptions::default();
        if searching {
            if self.in_bin(folders) {
                options.group_id = folders.iter().find(|g| g.is_recycle_bin).map(|g| g.id.clone());
                options.include_subgroups = true;
            }
            return options;
        }
        match self {
            // Favorites are picked from the result: the tag has several spellings.
            Place::All | Place::Favorites => {}
            Place::Codes => options.has_otp = true,
            Place::Passkeys => options.has_passkey = true,
            Place::Expiring => {
                options.expires_before_unix = Some(now.saturating_add(i64::from(SOON_DAYS) * 86_400));
            }
            Place::Group(id) => options.group_id = Some(id.clone()),
            Place::Tag(tag) => options.tag = Some(tag.clone()),
        }
        options
    }
}

/// How many entries each of the [`LISTS`] would show. `rows` are all entries outside the
/// recycle bin.
pub fn counts(rows: &[EntrySummary], now: i64) -> [usize; LISTS.len()] {
    let soon = now.saturating_add(i64::from(SOON_DAYS) * 86_400);
    let of = |test: fn(&EntrySummary) -> bool| rows.iter().filter(|r| test(r)).count();
    [
        rows.len(),
        of(|r| fields::is_favorite(&r.tags)),
        of(|r| r.has_otp),
        of(|r| r.has_passkey),
        rows.iter()
            .filter(|r| r.expires_at.is_some_and(|at| at <= soon))
            .count(),
    ]
}

/// The columns of the table, in the order of [`Sort::ALL`].
pub const COLUMNS: [&str; 4] = ["Title", "Username", "Website", "Changed"];
/// The narrowest list, in 96ths of an inch, that still has room for the columns.
pub const TABLE_MIN: i32 = 440;

/// The site of an address, as a column shows it: without the scheme, the path and any name or
/// password before the site. What is not such an address stays as it is.
pub fn site(url: &str) -> &str {
    let Some((_, rest)) = url.split_once("://") else {
        return url;
    };
    let host = rest.split(['/', '?', '#']).next().unwrap_or(rest);
    let host = host.rsplit_once('@').map_or(host, |(_, host)| host);
    let host = host.strip_prefix("www.").unwrap_or(host);
    if host.is_empty() { url } else { host }
}

/// Where each column starts and how wide it is, in a list `width` wide. The date has the room it
/// needs; the others share the rest.
pub fn columns(width: i32) -> [(i32, i32); 4] {
    let date = 96;
    let rest = (width - date).max(0);
    let title = rest * 42 / 100;
    let user = rest * 30 / 100;
    let site = rest - title - user;
    [(0, title), (title, user), (title + user, site), (rest, date)]
}

/// The tags to list: all but the favorite one, which has its own line.
pub fn listed_tags(tags: Vec<String>) -> Vec<String> {
    tags.into_iter()
        .filter(|t| !fields::is_favorite(std::slice::from_ref(t)))
        .collect()
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Sort {
    #[default]
    Title,
    User,
    Website,
    /// The last change, newest first.
    Changed,
}

impl Sort {
    pub const ALL: [Sort; 4] = [Sort::Title, Sort::User, Sort::Website, Sort::Changed];

    /// The word in the settings file.
    pub fn key(self) -> &'static str {
        match self {
            Sort::Title => "title",
            Sort::User => "username",
            Sort::Website => "website",
            Sort::Changed => "changed",
        }
    }

    pub fn from_key(key: &str) -> Option<Sort> {
        Self::ALL.into_iter().find(|s| s.key() == key)
    }
}

/// Order the entries. `order` turns a text into bytes that compare the way the user's language
/// sorts it. Entries with the same value go by title; ones without a value come last.
pub fn sort(rows: &mut [EntrySummary], by: Sort, reversed: bool, order: impl Fn(&str) -> Vec<u8>) {
    let of = |text: &Option<String>| {
        let text = text.as_deref().unwrap_or("").trim();
        (!text.is_empty()).then(|| order(text))
    };
    rows.sort_by_cached_key(|r| of(&r.title).unwrap_or_else(|| order("Untitled")));
    match by {
        Sort::Title => {
            if reversed {
                rows.reverse();
            }
        }
        Sort::Changed => rows.sort_by_cached_key(|r| {
            let at = r.modified.unwrap_or(0);
            if reversed { at } else { at.saturating_neg() }
        }),
        Sort::User | Sort::Website => {
            let value = |r: &EntrySummary| {
                if by == Sort::User {
                    of(&r.user_name)
                } else {
                    // By the address as the table shows it.
                    of(&r.url.as_deref().map(|u| site(u).to_owned()))
                }
            };
            if reversed {
                rows.sort_by_cached_key(|r| std::cmp::Reverse(value(r)));
            } else {
                rows.sort_by_cached_key(|r| {
                    let value = value(r);
                    (value.is_none(), value)
                });
            }
        }
    }
}

/// One line of the entry list.
pub fn entry_text(row: &EntrySummary) -> String {
    let title = row
        .title
        .as_deref()
        .filter(|s| !s.is_empty())
        .unwrap_or("Untitled");
    match row.user_name.as_deref().filter(|u| !u.trim().is_empty()) {
        Some(user) => format!("{title}   •   {user}"),
        None => title.to_owned(),
    }
}

#[cfg(test)]
#[allow(clippy::indexing_slicing)]
mod tests {
    use super::*;

    fn entry(title: &str, user: &str, modified: i64) -> EntrySummary {
        EntrySummary {
            id: title.into(),
            group_id: "g".into(),
            title: Some(title.into()),
            user_name: Some(user.into()).filter(|u: &String| !u.is_empty()),
            url: None,
            tags: Vec::new(),
            icon_id: None,
            custom_icon_id: None,
            modified: Some(modified),
            expires_at: None,
            has_password: false,
            attachment_count: 0,
            in_recycle_bin: false,
            has_otp: false,
            has_passkey: false,
        }
    }

    fn group(id: &str) -> GroupInfo {
        GroupInfo {
            id: id.into(),
            parent_id: None,
            name: id.into(),
            notes: None,
            path: Vec::new(),
            depth: 0,
            icon_id: None,
            custom_icon_id: None,
            tags: Vec::new(),
            entry_count: 0,
            group_count: 0,
            total_entry_count: 0,
            is_recycle_bin: false,
            in_recycle_bin: false,
            expires_at: None,
        }
    }

    #[test]
    fn a_column_shows_the_site_of_an_address() {
        for (url, shown) in [
            ("https://www.example.com/login?next=1", "example.com"),
            ("http://name:word@example.com:8080#top", "example.com:8080"),
            ("example.com/login", "example.com/login"),
            ("https://", "https://"),
            ("", ""),
        ] {
            assert_eq!(site(url), shown);
        }
    }

    #[test]
    fn every_line_stands_for_one_place_and_back() {
        let folders = [group("g1"), group("g2")];
        let tags = listed_tags(vec!["bank".into(), "Favourite".into(), "work".into()]);
        assert_eq!(tags, ["bank", "work"]);
        for line in 0..LISTS.len() + 4 {
            assert_eq!(Place::at(line, &folders, &tags).line(&folders, &tags), Some(line));
        }
        assert_eq!(Place::at(6, &folders, &tags), Place::Group("g2".into()));
        assert_eq!(Place::at(8, &folders, &tags), Place::Tag("work".into()));
        assert_eq!(Place::at(9, &folders, &tags), Place::All);
        assert_eq!(Place::at(usize::MAX, &folders, &tags), Place::All);
        assert_eq!(Place::Tag("gone".into()).line(&folders, &tags), None);
        let of = |place: Place| place.options(1, false, &folders);
        assert!(of(Place::Codes).has_otp && of(Place::Passkeys).has_passkey);
        assert_eq!(of(Place::Expiring).expires_before_unix, Some(1 + 30 * 86_400));
    }

    #[test]
    fn the_lists_are_counted_as_they_are_filled() {
        let mut rows = [entry("a", "", 0), entry("b", "", 0), entry("c", "", 0)];
        rows[0].tags = vec!["Favorite".into()];
        rows[1].has_otp = true;
        rows[1].expires_at = Some(30 * 86_400);
        rows[2].has_passkey = true;
        rows[2].expires_at = Some(30 * 86_400 + 1);
        assert_eq!(counts(&rows, 0), [3, 1, 1, 1, 1]);
    }

    #[test]
    fn the_columns_fill_the_list() {
        for width in [TABLE_MIN, 700, 1200] {
            let columns = columns(width);
            assert_eq!(columns.iter().map(|c| c.1).sum::<i32>(), width);
            assert!(columns.windows(2).all(|c| c[0].0 + c[0].1 == c[1].0));
            assert!(columns.iter().all(|c| c.1 >= 80), "{width}");
        }
    }

    #[test]
    fn a_search_looks_everywhere_or_in_the_whole_recycle_bin() {
        let mut folders = [group("g"), group("bin"), group("old")];
        folders[1].is_recycle_bin = true;
        folders[2].in_recycle_bin = true;
        let of = |place: &Place, searching| {
            let o = place.options(1, searching, &folders);
            (o.group_id, o.include_subgroups)
        };
        let place = |id: &str| Place::Group(id.into());
        assert_eq!(of(&place("g"), false), (Some("g".into()), false));
        assert_eq!(of(&place("old"), false), (Some("old".into()), false));
        for id in ["bin", "old"] {
            assert_eq!(of(&place(id), true), (Some("bin".into()), true));
        }
        for place in [
            Place::All,
            Place::Favorites,
            Place::Codes,
            Place::Passkeys,
            Place::Expiring,
            place("g"),
            Place::Tag("t".into()),
        ] {
            let o = place.options(1, true, &folders);
            assert!(o.group_id.is_none() && o.tag.is_none() && o.expires_before_unix.is_none());
            assert!(!o.has_otp && !o.has_passkey && !o.include_recycle_bin);
        }
    }

    #[test]
    fn entries_sort_both_ways_and_empty_values_come_last() {
        let sorted = |by, reversed| {
            let mut rows = vec![
                entry("b", "zed", 3),
                entry("C", "", 1),
                entry("a", "amy", 2),
                entry("d", "Amy", 3),
            ];
            sort(&mut rows, by, reversed, |t| t.to_lowercase().into_bytes());
            rows.into_iter().map(|r| r.id).collect::<String>()
        };
        assert_eq!(sorted(Sort::Title, false), "abCd");
        assert_eq!(sorted(Sort::Title, true), "dCba");
        assert_eq!(sorted(Sort::User, false), "adbC");
        assert_eq!(sorted(Sort::User, true), "badC");
        assert_eq!(sorted(Sort::Website, false), "abCd");
        let mut rows = vec![entry("m", "", 0), entry("b", "", 0), entry("d", "", 0)];
        for (row, url) in rows.iter_mut().zip([
            "http://media.example:8096",
            "https://www.backup.example",
            "postgres://db.example",
        ]) {
            row.url = Some(url.into());
        }
        sort(&mut rows, Sort::Website, false, |t| t.to_lowercase().into_bytes());
        assert_eq!(rows.into_iter().map(|r| r.id).collect::<String>(), "bdm");
        assert_eq!(sorted(Sort::Changed, false), "bdaC");
        assert_eq!(sorted(Sort::Changed, true), "Cabd");
        for by in Sort::ALL {
            assert_eq!(Sort::from_key(by.key()), Some(by));
        }
        assert_eq!(Sort::from_key("size"), None);
        assert_eq!(entry_text(&entry("a", "amy", 0)), "a   •   amy");
        assert_eq!(entry_text(&entry("", " ", 0)), "Untitled");
    }
}
