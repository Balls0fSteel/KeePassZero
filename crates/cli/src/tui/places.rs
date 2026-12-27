//! The sidebar: the lists, the groups as a tree and the tags, in the order of the Mac app; and
//! the orders the entries can be in.
use super::{App, now};
use kpz_ffi::{
    EntrySummary, SearchOptions,
    desktop::{fields, health},
};
use kpz_linux::reader::Reader;

/// What the entry list shows.
#[derive(Clone, PartialEq, Eq)]
pub(super) enum Place {
    All,
    Favorites,
    Codes,
    Passkeys,
    Expiring,
    Bin,
    Group(String),
    Tag(String),
}

pub(super) struct Side {
    pub place: Place,
    pub name: String,
    pub count: usize,
    /// For a group, per level below the root: whether that branch goes on below this line.
    pub branches: Vec<bool>,
}

/// From this time on an entry no longer expires "soon".
fn soon() -> i64 {
    now() + i64::from(health::SOON_DAYS) * 86400
}

pub(super) fn sidebar(r: &Reader) -> Vec<Side> {
    let live = |test: &dyn Fn(&EntrySummary) -> bool| r.entries.iter().filter(|e| test(e)).count();
    let side = |place, name: &str, count| Side {
        place,
        name: name.to_owned(),
        count,
        branches: Vec::new(),
    };
    let soon = soon();
    let bin = r.all.iter().filter(|g| g.in_recycle_bin || g.is_recycle_bin);
    let mut all = vec![
        side(Place::All, "All entries", r.entries.len()),
        side(
            Place::Favorites,
            "Favorites",
            live(&|e| fields::is_favorite(&e.tags)),
        ),
        side(Place::Codes, "One-time codes", live(&|e| e.has_otp)),
        side(Place::Passkeys, "Passkeys", live(&|e| e.has_passkey)),
        side(
            Place::Expiring,
            "Expiring",
            live(&|e| e.expires_at.is_some_and(|at| at <= soon)),
        ),
        side(
            Place::Bin,
            "Recycle bin",
            bin.map(|g| g.entry_count as usize).sum(),
        ),
    ];
    let depths: Vec<u32> = r.groups.iter().map(|g| g.depth).collect();
    for (i, g) in r.groups.iter().enumerate() {
        // A branch goes on when a later group of the same level comes before the parent ends.
        let branches = (1..=g.depth.min(12))
            .map(|level| {
                let later = depths.iter().skip(i + 1);
                later.take_while(|d| **d >= level).any(|d| *d == level)
            })
            .collect();
        all.push(Side {
            branches,
            ..side(Place::Group(g.id.clone()), &g.name, g.entry_count as usize)
        });
    }
    let tags = r.vault.tags(false).unwrap_or_default();
    for t in tags {
        if !fields::is_favorite(std::slice::from_ref(&t.name)) {
            all.push(side(Place::Tag(t.name.clone()), &t.name, t.entry_count as usize));
        }
    }
    all
}

/// The order chosen in the preferences, as in the other desktop apps.
pub(super) fn order(rows: &mut [EntrySummary], sort: &str, reversed: bool) {
    rows.sort_by_cached_key(|e| e.title.as_deref().unwrap_or_default().to_lowercase());
    let text = |s: &Option<String>| {
        let s = s.as_deref().unwrap_or_default().to_lowercase();
        // Entries without a value come last.
        (s.is_empty(), s)
    };
    match sort {
        "username" => rows.sort_by_cached_key(|e| text(&e.user_name)),
        "website" => rows.sort_by_cached_key(|e| {
            let (none, url) = text(&e.url);
            let host = url.split_once("://").map_or(url.as_str(), |u| u.1);
            (none, host.trim_start_matches("www.").to_owned())
        }),
        "changed" => rows.sort_by_key(|e| std::cmp::Reverse(e.modified)),
        _ => {}
    }
    if reversed {
        // Entries without a value stay at the end.
        let empty = |e: &EntrySummary| match sort {
            "username" => e.user_name.as_deref().unwrap_or_default().is_empty(),
            "website" => e.url.as_deref().unwrap_or_default().is_empty(),
            _ => false,
        };
        let with = rows.iter().position(empty).unwrap_or(rows.len());
        if let Some(part) = rows.get_mut(..with) {
            part.reverse();
        }
    }
}

impl App {
    pub(super) fn place(&self) -> &Place {
        self.side.get(self.group).map_or(&Place::All, |s| &s.place)
    }

    /// The query is the one every app has: titles, user names, URLs, notes, tags and custom
    /// fields, protected ones only when the preferences say so.
    pub(super) fn filter(&mut self) {
        self.hits.clear();
        self.selected = 0;
        self.scroll = 0;
        let Some(r) = &self.reader else { return };
        let mut options = SearchOptions {
            include_protected: self.settings.search_hidden,
            ..SearchOptions::default()
        };
        match self.place() {
            Place::All | Place::Favorites => {}
            Place::Codes => options.has_otp = true,
            Place::Passkeys => options.has_passkey = true,
            Place::Expiring => options.expires_before_unix = Some(soon()),
            Place::Bin => {
                options.include_subgroups = true;
                options.group_id = r.vault.info().ok().and_then(|i| i.recycle_bin_id);
                if options.group_id.is_none() {
                    return;
                }
            }
            Place::Group(id) => options.group_id = Some(id.clone()),
            Place::Tag(tag) => options.tag = Some(tag.clone()),
        }
        let query = self.query.value.trim().to_owned();
        let mut hits = r.vault.entries(query, options).unwrap_or_default();
        // Favorites are picked from the result: the tag has several spellings.
        if *self.place() == Place::Favorites {
            hits.retain(|e| fields::is_favorite(&e.tags));
        }
        order(&mut hits, self.settings.sort, self.settings.reversed);
        self.hits = hits;
    }
}
