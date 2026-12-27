//! Lists to pick from: an entry's values, history and attachments, where to move something,
//! and the password health report.
use super::{App, Outcome, Page, Reveal, SORTS, Then, cost, navigate, now, sheet};
use crossterm::event::KeyCode;
use kpz_ffi::{
    EntryEdit,
    desktop::{attachments, dbsettings, groups, health, history},
};
use kpz_linux::saving::Change;

#[derive(Clone)]
pub(super) enum Kind {
    Values(String),
    MoveEntry(String),
    MoveGroup(String),
    History(String),
    Attachments(String),
    Health,
    Sort,
}

#[derive(Clone)]
pub(super) struct Item {
    /// A field, attachment, group or entry; what the list is about.
    pub id: String,
    pub text: String,
    /// A history version.
    pub index: u32,
    /// Its time.
    pub time: Option<i64>,
    /// Health: left out of the checks. Attachments: damaged. Sort: the order in use.
    pub off: bool,
    /// Health: the problem these lines are about.
    pub section: &'static str,
}

impl Item {
    fn new(id: impl Into<String>, text: impl Into<String>) -> Self {
        Self {
            id: id.into(),
            text: text.into(),
            index: 0,
            time: None,
            off: false,
            section: "",
        }
    }
}

pub(super) struct List {
    pub kind: Kind,
    pub items: Vec<Item>,
    pub at: usize,
    pub note: String,
}

/// The name of the line for the running one-time code. A field name cannot hold a tab.
pub(super) const CODE: &str = "\tcode";

impl List {
    pub fn title(&self) -> &'static str {
        match self.kind {
            Kind::Values(_) => "Values",
            Kind::MoveEntry(_) => "Move entry to",
            Kind::MoveGroup(_) => "Move group to",
            Kind::History(_) => "History",
            Kind::Attachments(_) => "Attachments",
            Kind::Health => "Password health",
            Kind::Sort => "Sort by",
        }
    }
    pub fn footer(&self) -> &'static str {
        match self.kind {
            // With the seconds of the settings, which the page fills in.
            Kind::Values(_) => "Enter Copy   p Show   Esc Back",
            Kind::MoveEntry(_) | Kind::MoveGroup(_) => "Enter Move   Esc Cancel",
            Kind::History(_) => "p Old password   r Restore   d Delete   Esc Back",
            Kind::Attachments(_) => "Enter Save a copy   a Add   d Remove   Esc Back",
            Kind::Health => "Enter Open entry   x Check or leave out   Esc Back",
            Kind::Sort => "Enter Sort, again to reverse   Esc Back",
        }
    }
}

impl App {
    pub(super) fn open_list(&mut self, kind: Kind) {
        if self.fill(kind).is_none() {
            self.list = None;
            self.message = "Cannot read this entry".into();
        }
    }

    fn fill(&mut self, kind: Kind) -> Option<()> {
        let vault = &self.reader.as_ref()?.vault;
        let mut note = String::new();
        let items: Vec<Item> = match &kind {
            Kind::Values(id) => {
                let entry = vault.entry(id.clone()).ok()?;
                let mut fields: Vec<_> = entry.fields.iter().filter(|f| f.has_value).collect();
                fields.sort_by_key(|f| f.name != "Password");
                let mut items: Vec<Item> = fields
                    .into_iter()
                    .map(|f| {
                        let text = match &f.value {
                            Some(value) if !f.sensitive => {
                                format!("{}: {value}", super::view::spoken(&f.name))
                            }
                            _ => format!("{}: ********", super::view::spoken(&f.name)),
                        };
                        Item::new(&f.name, text)
                    })
                    .collect();
                if entry.has_otp {
                    items.insert(items.len().min(1), Item::new(CODE, "One-time code"));
                }
                note = "Copying goes through the terminal. Many terminals allow it, some ignore it.".into();
                items
            }
            Kind::MoveEntry(id) => {
                let from = vault.entry(id.clone()).ok()?.group_id;
                targets(groups::move_targets(&vault.groups().ok()?, &from))
            }
            Kind::MoveGroup(id) => targets(dbsettings::move_group_targets(&vault.groups().ok()?, id)),
            Kind::History(id) => history::newest_first(vault.entry_history(id.clone()).ok()?)
                .into_iter()
                .map(|v| Item {
                    index: v.index,
                    time: v.entry.modified,
                    ..Item::new(
                        id,
                        history::row_text(&v.entry, &history::time_text(v.entry.modified)),
                    )
                })
                .collect(),
            Kind::Attachments(id) => vault
                .entry(id.clone())
                .ok()?
                .attachments
                .iter()
                .map(|a| Item {
                    off: a.damaged || a.size.is_none(),
                    ..Item::new(&a.name, attachments::describe(a))
                })
                .collect(),
            Kind::Health => {
                self.check_passwords();
                return Some(());
            }
            Kind::Sort => SORTS
                .iter()
                .map(|(id, title)| Item {
                    off: *id == self.settings.sort,
                    ..Item::new(
                        *id,
                        if *id == self.settings.sort && self.settings.reversed {
                            format!("{title}, reversed")
                        } else {
                            (*title).to_owned()
                        },
                    )
                })
                .collect(),
        };
        if items.is_empty() && matches!(kind, Kind::MoveEntry(_) | Kind::MoveGroup(_)) {
            self.message = "There is no other group to move it to".into();
            return Some(());
        }
        let at = match &self.list {
            Some(old) if std::mem::discriminant(&old.kind) == std::mem::discriminant(&kind) => old.at,
            // The order in use.
            _ => items
                .iter()
                .position(|i| matches!(kind, Kind::Sort) && i.off)
                .unwrap_or(0),
        };
        self.list = Some(List {
            at: at.min(items.len().saturating_sub(1)),
            kind,
            items,
            note,
        });
        self.go(Page::List);
        Some(())
    }

    /// The estimate takes a while in a large database.
    fn check_passwords(&mut self) {
        let Some(vault) = self.reader.as_ref().map(|r| r.vault.clone()) else {
            return;
        };
        self.go(Page::List);
        self.work("Checking passwords...", move || {
            Outcome::Health(
                vault
                    .health(now(), health::SOON_DAYS)
                    .map(|report| (health::rows(&report), health::note(&report)))
                    .ok(),
            )
        });
    }

    pub(super) fn show_health(&mut self, rows: Vec<health::Row>, note: &str) {
        let items: Vec<Item> = rows
            .into_iter()
            .map(|r| {
                let (section, detail) = problem(&r.problem);
                // Three columns; a cell of the report holds no tab.
                let text = format!("{}\t{}\t{detail}", r.title, r.user);
                Item {
                    off: r.excluded,
                    section,
                    ..Item::new(r.id, text)
                }
            })
            .collect();
        let at = self.list.as_ref().map_or(0, |l| l.at);
        self.list = Some(List {
            kind: Kind::Health,
            at: at.min(items.len().saturating_sub(1)),
            items,
            note: note.replace("\r\n", " "),
        });
        self.page = Page::List;
    }

    pub(super) fn list_key(&mut self, code: KeyCode, previous: Option<Reveal>) {
        use KeyCode::*;
        let Some(list) = &mut self.list else {
            self.page = self.back;
            return;
        };
        if code == Esc {
            self.list = None;
            self.page = self.back;
            return;
        }
        let kind = list.kind.clone();
        let item = list.items.get(list.at).cloned();
        let writes = match kind {
            Kind::Values(_) | Kind::Sort => false,
            Kind::Attachments(_) => matches!(code, Char('a' | 'd')),
            Kind::History(_) => matches!(code, Char('r' | 'd')),
            Kind::Health => code == Char('x'),
            Kind::MoveEntry(_) | Kind::MoveGroup(_) => code == Enter,
        };
        if writes && !self.can_write() {
            return;
        }
        match (kind, code, item) {
            (Kind::Attachments(id), Char('a'), _) => self.open_sheet(sheet::Kind::Attach(id)),
            (Kind::Attachments(id), Char('d'), Some(item)) => {
                let edit = EntryEdit::RemoveAttachment {
                    name: item.id.clone(),
                };
                self.propose(
                    Change::Edit(id, vec![edit]),
                    [item.text.as_str(), attachments::confirm_remove()],
                );
            }
            (Kind::Attachments(_), Enter, Some(item)) if item.off => {
                self.message = "This attachment is damaged".into();
            }
            (Kind::Attachments(id), Enter, Some(item)) => {
                self.open_sheet(sheet::Kind::SaveAttachment { id, name: item.id });
            }
            (Kind::Values(id), Enter, Some(item)) => self.copy_value(id, &item.id),
            (Kind::Values(_), Char('p'), Some(item)) => {
                self.toggle(
                    if item.id == CODE {
                        Reveal::Code
                    } else {
                        Reveal::Value(item.id)
                    },
                    previous,
                );
            }
            (Kind::History(_), Char('p'), Some(item)) => {
                self.toggle(Reveal::Version(item.index), previous);
            }
            (Kind::History(id), Char('r'), Some(item)) => {
                let index = item.index;
                self.propose(
                    Change::RestoreHistory { id, index },
                    [history::confirm_restore(&history::time_text(item.time)).as_str()],
                );
            }
            (Kind::History(id), Char('d'), Some(item)) => {
                let index = item.index;
                self.propose(
                    Change::DeleteHistory { id, index },
                    [history::confirm_delete(&history::time_text(item.time)).as_str()],
                );
            }
            (Kind::MoveEntry(id), Enter, Some(item)) => {
                self.propose(Change::MoveEntry { id, to: item.id }, []);
            }
            (Kind::MoveGroup(id), Enter, Some(item)) => {
                self.propose(Change::MoveGroup { id, to: item.id }, []);
            }
            (Kind::Sort, Enter, Some(item)) => self.sort_by(&item.id),
            (Kind::Health, Enter, Some(item)) => {
                self.list = None;
                self.show(&item.id);
                self.page = Page::Detail;
            }
            (Kind::Health, Char('x'), Some(item)) => {
                let edit = EntryEdit::SetPasswordChecked { checked: item.off };
                self.propose(Change::Edit(item.id, vec![edit]), []);
            }
            _ => {
                if let Some(list) = &mut self.list {
                    navigate(code, &mut list.at, list.items.len());
                }
            }
        }
    }

    fn sort_by(&mut self, id: &str) {
        let Some((id, title)) = SORTS.iter().find(|s| s.0 == id) else {
            return;
        };
        let row = self.row().map(|e| e.id.clone());
        // The order in use, chosen again, turns around.
        let reversed = *id == self.settings.sort && !self.settings.reversed;
        let saved = self.settings.change(|s| {
            s.sort = id;
            s.reversed = reversed;
        });
        self.list = None;
        self.page = self.back;
        self.filter();
        if let Some(row) = row {
            self.show(&row);
        }
        self.message = if saved {
            format!("Sorted by {title}{}", if reversed { ", reversed" } else { "" }).into()
        } else {
            "Could not save the preferences. They count until you quit.".into()
        };
    }

    pub(super) fn write_attachment(&mut self, id: String, name: String, path: &std::path::Path) {
        let Some(vault) = self.reader.as_ref().map(|r| r.vault.clone()) else {
            return;
        };
        let written = vault
            .attachment(id, name)
            .map(zeroize::Zeroizing::new)
            .map_err(|_| "This attachment is damaged")
            .and_then(|data| self.write_plain(path, &data, attachments::UNSAVED));
        self.page = Page::Sheet;
        match written {
            Ok(()) => {
                self.close_sheet();
                self.message = "Saved a copy. It is not encrypted.".into();
            }
            Err(e) => self.message = e.into(),
        }
    }
}

fn targets(list: Vec<(String, String)>) -> Vec<Item> {
    list.into_iter().map(|(id, text)| Item::new(id, text)).collect()
}

/// Questions shared with the entry and group pages.
impl App {
    pub(super) fn delete(&mut self) {
        if !self.can_write() {
            return;
        }
        let Some(r) = &self.reader else { return };
        let (Ok(info), Ok(all)) = (r.vault.info(), r.vault.groups()) else {
            return;
        };
        let bin = "It goes to the recycle bin.".to_owned();
        if self.page == Page::Groups {
            let Some(g) = self.selected_group() else {
                self.message = "Select a group first".into();
                return;
            };
            match groups::group_removal(&all, &g.id, info.recycle_bin_enabled) {
                Ok(removal) => {
                    let count = match g.total_entry_count {
                        1 => "1 entry is in it.".to_owned(),
                        n => format!("{n} entries are in it."),
                    };
                    let what = groups::confirm_text("group and everything in it", removal).unwrap_or(bin);
                    let (id, name) = (g.id.clone(), g.name.clone());
                    self.propose(
                        Change::DeleteGroup(id),
                        ["Delete selected group?", name.as_str(), count.as_str(), &what],
                    );
                }
                Err(e) => self.message = e.into(),
            }
        } else if let Some(row) = self.row() {
            let removal = groups::entry_removal(row.in_recycle_bin, info.recycle_bin_enabled);
            let what = groups::confirm_text("entry", removal).unwrap_or(bin);
            let title = row.title.clone().filter(|t| !t.is_empty());
            let title = title.as_deref().unwrap_or("(untitled)");
            let change = Change::Delete(row.id.clone());
            self.propose(change, ["Delete selected entry?", title, &what]);
        }
    }

    pub(super) fn empty_bin(&mut self) {
        if !self.can_write() {
            return;
        }
        let Some(r) = &self.reader else { return };
        let (Ok(info), Ok(all)) = (r.vault.info(), r.vault.groups()) else {
            return;
        };
        match dbsettings::bin_items(&info, &all) {
            Ok(n) => self.propose(Change::EmptyRecycleBin, [dbsettings::empty_bin_text(n).as_str()]),
            Err(e) => self.message = e.into(),
        }
    }

    pub(super) fn write_plain(
        &self,
        path: &std::path::Path,
        bytes: &[u8],
        failed: &'static str,
    ) -> Result<(), &'static str> {
        use kpz_ffi::desktop::transfer;
        let mut files: Vec<_> = self.reader.iter().map(|r| r.source.path.clone()).collect();
        files.extend(self.login.get(1).map(|k| k.value.as_str().into()));
        let protected = attachments::Protected {
            files,
            folder: Some(self.root.clone()),
        };
        transfer::write_new(path, bytes, &protected)
            .map_err(|e| if e == transfer::UNWRITTEN { failed } else { e })
    }

    pub(super) fn answer(&mut self) {
        let Some(question) = self.question.take() else {
            return;
        };
        match question.then {
            Then::Save(change) => self.commit(change),
            Then::Discard => {
                self.form = None;
                self.page = self.back;
            }
            Then::Attachment { id, name, path } => self.write_attachment(id, name, &path),
            Then::Csv(path) => {
                use kpz_ffi::desktop::transfer;
                let csv = self.reader.as_ref().and_then(|r| r.vault.export_csv().ok());
                self.page = Page::Sheet;
                match csv.map(|csv| self.write_plain(&path, csv.as_bytes(), transfer::UNWRITTEN)) {
                    Some(Ok(())) => {
                        self.close_sheet();
                        self.message =
                            "Exported. The file is NOT encrypted: delete it when you are done.".into();
                    }
                    Some(Err(e)) => self.message = e.into(),
                    None => self.message = transfer::UNWRITTEN.into(),
                }
            }
            Then::Key(request) => self.change_key(request),
            Then::Create(new) => self.create(*new),
            Then::Allow(shown) => {
                cost::allow(&shown);
                self.page = Page::Login;
                self.message = "Allowed until the app ends. Type the password again.".into();
            }
        }
    }
}

/// The heading of a health line and what its row says besides the entry.
fn problem(text: &str) -> (&'static str, &str) {
    if let Some(set) = text.strip_prefix("Reused password (") {
        ("Reused passwords", set.split_once(')').map_or("", |s| s.0))
    } else if let Some(why) = text.strip_prefix("Weak password") {
        ("Weak passwords", why.trim_start_matches(": "))
    } else if let Some(day) = text.strip_prefix("Expired") {
        ("Expired", day.trim_start_matches(": "))
    } else if let Some(day) = text.strip_prefix("Expires soon") {
        ("Expires soon", day.trim_start_matches(": "))
    } else {
        ("Not checked", "")
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn health_lines_are_grouped_by_their_problem() {
        let p = super::problem;
        assert_eq!(
            p("Reused password (set 2), same as 1 other entry"),
            ("Reused passwords", "set 2")
        );
        assert_eq!(p("Weak password: too short"), ("Weak passwords", "too short"));
        assert_eq!(p("Weak password"), ("Weak passwords", ""));
        assert_eq!(p("Expired: 2020-01-01"), ("Expired", "2020-01-01"));
        assert_eq!(p("Expires soon: 2030-01-01"), ("Expires soon", "2030-01-01"));
        assert_eq!(p("Not checked"), ("Not checked", ""));
    }
}
