//! Several chosen entries: what the right side shows for them, and what is done with all of them
//! at once. Each action is one save and one step to undo (`batch`). Everything that is about one
//! entry finds none chosen here (`Control::index`), so nothing of any of them can be copied.
use super::*;
use crate::listpick;
use batch::{Act, Batch, Where};

const ONE_TO_COPY: &str = "Several entries are chosen. Choose one to copy from it.";
const ONE_ONLY: &str = "Several entries are chosen. Choose one for this.";
const BINNED: &str = "Entries in the recycle bin can only be restored or deleted.";

/// The buttons in the place of the details.
pub(super) struct Buttons {
    pub move_to: Control,
    pub add_tag: Control,
    pub remove_tag: Control,
    pub favorite: Control,
    pub delete: Control,
}

impl Buttons {
    pub fn all(&self) -> [Control; 5] {
        [
            self.move_to,
            self.add_tag,
            self.remove_tag,
            self.favorite,
            self.delete,
        ]
    }
}

/// A choice of several entries, kept over a refresh by what the entries are, not by where.
pub(super) struct Kept {
    ids: std::collections::HashSet<String>,
    caret: Option<String>,
}

impl Window {
    fn chosen(&self) -> Vec<&EntrySummary> {
        let lines = listpick::lines(self.entries);
        lines.into_iter().filter_map(|i| self.rows.get(i)).collect()
    }

    pub(super) fn several(&self) -> bool {
        listpick::count(self.entries) > 1
    }

    /// The choice to come back to after a refresh; `None` when it is not of several.
    pub(super) fn keep_several(&self) -> Option<Kept> {
        self.several().then(|| Kept {
            ids: self.chosen().into_iter().map(|r| r.id.clone()).collect(),
            caret: listpick::caret(self.entries)
                .and_then(|i| self.rows.get(i))
                .map(|r| r.id.clone()),
        })
    }

    /// Choose them again, without those that are gone or not listed any more. With none left
    /// nothing is chosen: never another entry in their place.
    pub(super) fn choose_again(&self, kept: &Kept) {
        let at = |id: &String| self.rows.iter().position(|r| r.id == *id);
        let lines: Vec<usize> = (0..self.rows.len())
            .filter(|i| self.rows.get(*i).is_some_and(|r| kept.ids.contains(&r.id)))
            .collect();
        listpick::choose(self.entries, &lines, kept.caret.as_ref().and_then(at));
        self.detail();
    }

    /// `Head::Many` when several are chosen, for `detail`.
    pub(super) fn head_without_one(&self) -> Head {
        if self.several() { Head::Many } else { Head::None }
    }

    /// The title, the buttons and the menu items for the chosen entries, and whether they can be
    /// dragged. Runs after the ones for a single entry, which found none.
    pub(super) fn show_several(&self) {
        let rows = self.chosen();
        let place = batch::place_of(&rows);
        let free = self.ready() && !self.file_read_only;
        let movable = free && !rows.is_empty() && place != Where::Mixed;
        if rows.len() < 2 {
            return;
        }
        self.detail_label.set(&batch::count_text(rows.len()));
        self.group_path.set(match place {
            Where::Live => "What you choose here is done with all of them.",
            Where::Binned => "In the recycle bin",
            Where::Mixed => "In and outside the recycle bin",
        });
        let live = movable && place == Where::Live;
        let binned = place == Where::Binned;
        let lit = batch::all_favorites(&rows);
        let b = &self.many;
        b.move_to.set(if binned { "Restore…" } else { "Move to…" });
        theme::set_glyph(
            b.move_to.0,
            if binned { theme::UNDO } else { theme::FOLDER },
            false,
        );
        b.favorite.set(if lit {
            "Remove from favorites"
        } else {
            "Add to favorites"
        });
        theme::set_glyph(
            b.favorite.0,
            if lit { theme::STAR_FULL } else { theme::STAR },
            lit,
        );
        self.menus
            .name(MOVE_ENTRY, if binned { "&Restore…" } else { "&Move to…" });
        self.menus.name(
            FAVORITE,
            if lit {
                "Remove from &favorites"
            } else {
                "Add to &favorites"
            },
        );
        for (id, button, on) in [
            (MOVE_ENTRY, b.move_to, movable),
            (DELETE_ENTRY, b.delete, movable),
            (FAVORITE, b.favorite, live),
            (ADD_TAG, b.add_tag, live),
            (
                REMOVE_TAG,
                b.remove_tag,
                live && !batch::tags_of(&rows).is_empty(),
            ),
        ] {
            button.enable(on);
            self.menus.enable(id, on);
        }
    }

    /// Ctrl and a key in the entry list. Shift with them is left to the list.
    pub(super) fn choose_with_keys(&mut self, key: u16) -> bool {
        let list = self.entries;
        let last = self.rows.len().saturating_sub(1);
        let at = listpick::caret(list).unwrap_or(0);
        match key {
            VK_A => {
                listpick::all(list);
                self.command(ENTRY);
            }
            VK_SPACE => {
                listpick::toggle(list);
                self.command(ENTRY);
            }
            // The keyboard goes on, and what is chosen stays.
            VK_UP => listpick::set_caret(list, at.saturating_sub(1)),
            VK_DOWN => listpick::set_caret(list, (at + 1).min(last)),
            VK_HOME => listpick::set_caret(list, 0),
            VK_END => listpick::set_caret(list, last),
            _ => return false,
        }
        true
    }

    /// A command while several entries are chosen. `false`: it is not about entries.
    pub(super) fn run_for_several(&mut self, id: usize) -> bool {
        if !self.several() {
            return false;
        }
        let done = match id {
            USER | PASSWORD | CODE | COPY_SITE | COPY_VALUE => Err(ONE_TO_COPY),
            SHOW | OPEN_SITE | EDIT | HISTORY | DUPLICATE | CODE_SETUP | READ_QR | ADD_ATTACH
            | SAVE_ATTACH | REMOVE_ATTACH => Err(ONE_ONLY),
            MOVE_ENTRY | DELETE_ENTRY | FAVORITE | ADD_TAG | REMOVE_TAG if !self.recovering => {
                self.ask_for_several(id)
            }
            MOVE_ENTRY | DELETE_ENTRY | FAVORITE | ADD_TAG | REMOVE_TAG => Ok(()),
            _ => return false,
        };
        if let Err(message) = done {
            self.status.set(message);
        }
        true
    }

    /// Ask what the command needs to know, then do it with all.
    fn ask_for_several(&mut self, id: usize) -> saving::Result<()> {
        let rows = self.chosen();
        let place = batch::place_of(&rows);
        if place == Where::Mixed {
            return Err(batch::MIXED);
        }
        if place == Where::Binned && !matches!(id, MOVE_ENTRY | DELETE_ENTRY) {
            return Err(BINNED);
        }
        let n = rows.len();
        let act = match id {
            MOVE_ENTRY => {
                let targets = batch::targets(&self.folders, &rows);
                if targets.is_empty() {
                    return Err("There is no other group to move them to.");
                }
                let labels = targets.iter().map(|(_, label)| label.clone()).collect();
                let (title, label) = if place == Where::Binned {
                    ("Restore entries", format!("Restore the {n} chosen entries to"))
                } else {
                    ("Move entries", format!("Move the {n} chosen entries to"))
                };
                let Some(at) = dialog::choose(self.root, title, &label, labels) else {
                    return Ok(());
                };
                Act::Move(targets.into_iter().nth(at).ok_or(saving::FAILED)?.0)
            }
            ADD_TAG => {
                let label = format!("Tags to add to the {n} chosen entries (work; travel)");
                let Some(typed) = dialog::text(self.root, "Add tag", &label, "") else {
                    return Ok(());
                };
                Act::AddTags(batch::typed_tags(&typed)?)
            }
            REMOVE_TAG => {
                let tags = batch::tags_of(&rows);
                if tags.is_empty() {
                    return Err("These entries have no tags.");
                }
                let label = format!("Remove from the {n} chosen entries");
                let Some(at) = dialog::choose(self.root, "Remove tag", &label, tags.clone()) else {
                    return Ok(());
                };
                Act::RemoveTag(tags.into_iter().nth(at).ok_or(saving::FAILED)?)
            }
            FAVORITE => Act::Favorite(!batch::all_favorites(&rows)),
            // Whether for good is found out below.
            _ => Act::Delete { for_good: false },
        };
        self.do_with_chosen(act)
    }

    /// These entries, one too, were dropped on a group.
    pub(super) fn drop_entries(&mut self, ids: &[String], onto: String) -> saving::Result<()> {
        // The database may have changed since the mouse picked them up: only what is still
        // chosen here goes, and only all of it.
        let rows = self.chosen();
        if rows.len() != ids.len() || rows.iter().any(|r| !ids.contains(&r.id)) {
            return Err("These entries have changed. Try again.");
        }
        let mut from: Vec<String> = rows.iter().map(|r| r.group_id.clone()).collect();
        from.sort_unstable();
        from.dedup();
        if !groups::takes(&self.folders, groups::Dragged::EntriesIn(&from), &onto) {
            return Ok(());
        }
        let bin = (self.folders.iter()).any(|g| g.id == onto && g.is_recycle_bin);
        self.do_with_chosen(if bin {
            Act::Delete { for_good: false }
        } else {
            Act::Move(onto)
        })
    }

    /// One verified save for all chosen entries.
    fn do_with_chosen(&mut self, mut act: Act) -> saving::Result<()> {
        if self.path.as_deref().is_some_and(saving::read_only) {
            return Err(
                "This database file is read-only. Clear Read-only in the file's Properties to edit it.",
            );
        }
        let rows = self.chosen();
        let place = batch::place_of(&rows);
        if rows.is_empty() {
            return Err("Select an entry first.");
        }
        if place == Where::Mixed {
            return Err(batch::MIXED);
        }
        let info = self
            .vault
            .as_ref()
            .ok_or(saving::FAILED)?
            .info()
            .map_err(|_| saving::FAILED)?;
        let one = rows.len() == 1;
        if let Act::Delete { for_good } = &mut act {
            let removal = groups::entry_removal(place == Where::Binned, info.recycle_bin_enabled);
            *for_good = removal == groups::Removal::Permanent;
            if let Some(text) = batch::confirm_text(rows.len(), removal) {
                let answer = modal::message_box(
                    self.root,
                    wide(&text).as_ptr(),
                    w!("Delete entries permanently"),
                    MB_OKCANCEL | MB_DEFBUTTON2 | MB_ICONWARNING,
                    IDCANCEL,
                );
                if answer != IDOK {
                    return Ok(());
                }
            }
        }
        let done = match (&act, place, one) {
            (Act::Move(_), Where::Binned, true) => "Entry restored.",
            (Act::Move(_), Where::Binned, _) => "Entries restored.",
            (Act::Move(_), _, true) => "Entry moved.",
            (Act::Move(_), ..) => "Entries moved.",
            (Act::Delete { for_good: true }, _, true) => "Entry deleted.",
            (Act::Delete { for_good: true }, ..) => "Entries deleted.",
            (Act::Delete { .. }, _, true) => "Entry moved to the recycle bin.",
            (Act::Delete { .. }, ..) => "Entries moved to the recycle bin.",
            (Act::AddTags(tags), ..) if tags.len() > 1 => "Tags added.",
            (Act::AddTags(_), ..) => "Tag added.",
            (Act::RemoveTag(_), ..) => "Tag removed.",
            (Act::Favorite(true), ..) => "Added to favorites.",
            (Act::Favorite(false), ..) => "Removed from favorites.",
        };
        let batch = Batch {
            ids: rows.iter().map(|r| r.id.clone()).collect(),
            act,
        };
        if !batch.changes(&rows) {
            return Err(match &batch.act {
                Act::Move(_) if one => "The entry is in this group already.",
                Act::Move(_) => "They are in this group already.",
                _ => "All of them have it already.",
            });
        }
        self.upgrade_consent(&info)?;
        self.save_structure(Change::Batch(batch), done, info.needs_upgrade)
    }

    /// The controls that a save turned off had the keyboard: back to the entries with it.
    pub(super) fn keyboard_back(&self) {
        // SAFETY: plain queries of this thread.
        if unsafe { GetFocus().is_null() && GetActiveWindow() == self.root } {
            self.entries.focus();
        }
    }
}
