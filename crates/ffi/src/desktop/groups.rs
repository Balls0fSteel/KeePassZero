//! Decisions behind the group, delete and move commands. No Win32 here, so
//! the rules can be tested without a desktop. Deleting still goes through the
//! core's recycle bin rule; these functions only predict it so the window can
//! ask before anything is removed for good.
use crate::GroupInfo;
use std::collections::HashSet;

pub const NAME_LIMIT: usize = 256;

/// What a delete will do.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Removal {
    /// Moved into the recycle bin and recoverable there.
    Recycle,
    /// Removed for good. Ask first.
    Permanent,
}

/// Trim and check a group name typed by the user.
pub fn clean_name(raw: &str) -> Result<String, &'static str> {
    let name = raw.trim();
    if name.is_empty() {
        Err("Enter a group name.")
    } else if name.chars().count() > NAME_LIMIT {
        Err("That group name is too long.")
    } else if name.chars().any(char::is_control) {
        Err("A group name cannot contain control characters.")
    } else {
        Ok(name.to_owned())
    }
}

fn find<'a>(folders: &'a [GroupInfo], id: &str) -> Option<&'a GroupInfo> {
    folders.iter().find(|g| g.id == id)
}

/// Whether `group` is `ancestor` or lies below it. Bounded against a malformed tree.
fn within(folders: &[GroupInfo], group: &GroupInfo, ancestor: &str) -> bool {
    let mut current = Some(group);
    for _ in 0..=folders.len() {
        let Some(g) = current else { return false };
        if g.id == ancestor {
            return true;
        }
        current = g.parent_id.as_deref().and_then(|p| find(folders, p));
    }
    false
}

/// A new group may be added anywhere except inside the recycle bin.
pub fn can_add_group_in(group: Option<&GroupInfo>) -> bool {
    group.is_none_or(|g| !g.is_recycle_bin && !g.in_recycle_bin)
}

/// Any group but the recycle bin can be renamed, the root included.
pub fn can_rename(group: Option<&GroupInfo>) -> bool {
    group.is_some_and(|g| !g.is_recycle_bin)
}

/// Predict what deleting group `id` does. Errors for the root and for ids not listed.
/// Whenever the core could remove for good, this says so (the core's rule: a group
/// that is, holds, or already lies in the bin, or any group with the bin disabled).
pub fn group_removal(folders: &[GroupInfo], id: &str, bin_enabled: bool) -> Result<Removal, &'static str> {
    let group = find(folders, id).ok_or("Select a group first.")?;
    if group.parent_id.is_none() {
        return Err("The root group cannot be deleted.");
    }
    let holds_bin = folders.iter().any(|g| g.is_recycle_bin && within(folders, g, id));
    Ok(
        if !bin_enabled || group.is_recycle_bin || group.in_recycle_bin || holds_bin {
            Removal::Permanent
        } else {
            Removal::Recycle
        },
    )
}

pub fn entry_removal(in_recycle_bin: bool, bin_enabled: bool) -> Removal {
    if in_recycle_bin || !bin_enabled {
        Removal::Permanent
    } else {
        Removal::Recycle
    }
}

/// A group's name, indented by its depth. Very deep groups share the last step, so that the
/// name stays in view.
pub fn indented(group: &GroupInfo) -> String {
    format!("{}{}", "  ".repeat(group.depth.min(8) as usize), group.name)
}

/// Groups an entry in `current` can move to: everything but its own group and
/// the recycle bin (deleting is the way in). Leaving the bin restores the entry.
/// Returns each group's id and an indented label.
pub fn move_targets(folders: &[GroupInfo], current: &str) -> Vec<(String, String)> {
    folders
        .iter()
        .filter(|g| g.id != current && !g.is_recycle_bin && !g.in_recycle_bin)
        .map(|g| (g.id.clone(), indented(g)))
        .collect()
}

/// A tree up to this many groups starts all open; of a larger one only the first level shows.
const OPEN_AT_FIRST: usize = 20;

/// Which groups of the list on the left are closed. Holds identifiers only, and lasts as long
/// as the window has the database, locked or not.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Tree {
    closed: HashSet<String>,
    seen: bool,
}

impl Tree {
    /// At the first look at a database: open all of a small tree, else only the first level.
    pub fn start(&mut self, folders: &[GroupInfo]) {
        if self.seen {
            return;
        }
        self.seen = true;
        if folders.len() > OPEN_AT_FIRST {
            self.closed = (folders.iter().enumerate())
                .filter(|(i, g)| g.parent_id.is_some() && has_below(folders, *i))
                .map(|(_, g)| g.id.clone())
                .collect();
        }
    }

    pub fn is_closed(&self, id: &str) -> bool {
        self.closed.contains(id)
    }

    /// Open or close a group. Whether that changed anything.
    pub fn set(&mut self, id: &str, closed: bool) -> bool {
        if closed {
            self.closed.insert(id.to_owned())
        } else {
            self.closed.remove(id)
        }
    }

    /// Open every group above this one, so that it shows. Whether that changed anything.
    pub fn reveal(&mut self, folders: &[GroupInfo], id: &str) -> bool {
        let above = |g: &GroupInfo| g.parent_id.clone();
        let mut changed = false;
        let mut current = find(folders, id).and_then(above);
        for _ in 0..folders.len() {
            let Some(parent) = current else { break };
            changed |= self.closed.remove(&parent);
            current = find(folders, &parent).and_then(above);
        }
        changed
    }

    /// The indices of the groups that show: those without a closed group above them. `folders`
    /// lists every group right before the groups in it.
    pub fn shown(&self, folders: &[GroupInfo]) -> Vec<usize> {
        let mut hidden_below = None;
        let mut shown = Vec::with_capacity(folders.len());
        for (i, g) in folders.iter().enumerate() {
            if hidden_below.is_some_and(|depth| g.depth > depth) {
                continue;
            }
            hidden_below = self.closed.contains(&g.id).then_some(g.depth);
            shown.push(i);
        }
        shown
    }
}

/// Whether the group at `index` has groups in it.
pub fn has_below(folders: &[GroupInfo], index: usize) -> bool {
    matches!((folders.get(index), folders.get(index + 1)), (Some(g), Some(next)) if next.depth > g.depth)
}

/// What is dragged onto a group of the list.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Dragged<'a> {
    /// Entries, by the groups they are in.
    EntriesIn(&'a [String]),
    Group(&'a str),
}

/// Whether what is dragged may be dropped on this group: where "Move to" would offer it, and
/// entries also on the recycle bin, which deletes them. Entries from inside and outside the bin
/// go nowhere together.
pub fn takes(folders: &[GroupInfo], dragged: Dragged, onto: &str) -> bool {
    let targets = match dragged {
        Dragged::EntriesIn(from) => {
            let binned =
                |id: &String| find(folders, id).is_some_and(|g| g.is_recycle_bin || g.in_recycle_bin);
            let deleted = from.iter().filter(|id| binned(id)).count();
            let Some(onto) = find(folders, onto).filter(|_| deleted == 0 || deleted == from.len()) else {
                return false;
            };
            if onto.is_recycle_bin {
                return deleted == 0 && !from.is_empty();
            }
            return !onto.in_recycle_bin && from.iter().any(|id| *id != onto.id);
        }
        // The bin stays where it is.
        Dragged::Group(id) if find(folders, id).is_none_or(|g| g.is_recycle_bin) => return false,
        Dragged::Group(id) => super::dbsettings::move_group_targets(folders, id),
    };
    targets.iter().any(|(id, _)| id == onto)
}

pub fn confirm_text(what: &str, removal: Removal) -> Option<String> {
    (removal == Removal::Permanent).then(|| {
        format!("Delete this {what} permanently? It will not go to the recycle bin and cannot be recovered.")
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn group(id: &str, parent: Option<&str>, depth: u32, bin: bool, in_bin: bool) -> GroupInfo {
        GroupInfo {
            id: id.into(),
            parent_id: parent.map(Into::into),
            name: id.into(),
            notes: None,
            path: vec![],
            depth,
            icon_id: None,
            custom_icon_id: None,
            tags: vec![],
            entry_count: 0,
            group_count: 0,
            total_entry_count: 0,
            is_recycle_bin: bin,
            in_recycle_bin: in_bin,
            expires_at: None,
        }
    }

    // root > work > deep, root > bin > old, root > holder > bin2
    fn tree() -> Vec<GroupInfo> {
        vec![
            group("root", None, 0, false, false),
            group("work", Some("root"), 1, false, false),
            group("deep", Some("work"), 2, false, false),
            group("bin", Some("root"), 1, true, false),
            group("old", Some("bin"), 2, false, true),
        ]
    }

    #[test]
    fn the_name_of_a_very_deep_group_stays_in_view() {
        let at = |depth| indented(&group("x", None, depth, false, false));
        assert_eq!(at(2), "    x");
        assert_eq!(at(126), at(8));
    }

    #[test]
    fn names_are_trimmed_and_checked() {
        assert_eq!(clean_name("  Café 測試  "), Ok("Café 測試".into()));
        assert!(clean_name("   ").is_err());
        assert!(clean_name("").is_err());
        assert!(clean_name("a\nb").is_err());
        assert!(clean_name(&"x".repeat(NAME_LIMIT)).is_ok());
        assert!(clean_name(&"x".repeat(NAME_LIMIT + 1)).is_err());
    }

    #[test]
    fn group_delete_prediction_matches_core_rule() {
        let t = tree();
        assert_eq!(group_removal(&t, "work", true), Ok(Removal::Recycle));
        assert_eq!(group_removal(&t, "deep", true), Ok(Removal::Recycle));
        assert_eq!(group_removal(&t, "work", false), Ok(Removal::Permanent));
        assert_eq!(group_removal(&t, "bin", true), Ok(Removal::Permanent));
        assert_eq!(group_removal(&t, "old", true), Ok(Removal::Permanent));
        assert!(group_removal(&t, "root", true).is_err());
        assert!(group_removal(&t, "missing", true).is_err());
        // A group holding the bin is removed for good.
        let mut held = tree();
        held.push(group("holder", Some("root"), 1, false, false));
        held.push(group("bin2", Some("holder"), 2, true, false));
        held.retain(|g| g.id != "bin" && g.id != "old");
        assert_eq!(group_removal(&held, "holder", true), Ok(Removal::Permanent));
        assert_eq!(group_removal(&held, "work", true), Ok(Removal::Recycle));
    }

    #[test]
    fn closed_groups_hide_what_is_below_and_a_choice_is_revealed() {
        let folders = tree();
        let mut open = Tree::default();
        open.start(&folders);
        assert_eq!(open.shown(&folders), [0, 1, 2, 3, 4], "a small tree starts open");
        assert!(open.set("work", true) && !open.set("work", true));
        assert_eq!(open.shown(&folders), [0, 1, 3, 4]);
        // A closed group inside a closed one stays hidden, and keeps its own state.
        open.set("bin", true);
        open.set("root", true);
        assert_eq!(open.shown(&folders), [0]);
        assert!(open.reveal(&folders, "deep") && !open.reveal(&folders, "deep"));
        assert_eq!(open.shown(&folders), [0, 1, 2, 3]);
        assert!(open.is_closed("bin"));
        // Asked again after a save, it keeps what the user did.
        open.start(&folders);
        assert_eq!(open.shown(&folders), [0, 1, 2, 3]);
        assert_eq!(
            (0..6).map(|i| has_below(&folders, i)).collect::<Vec<_>>(),
            [true, true, false, true, false, false]
        );

        let mut large = tree();
        large.extend((0..OPEN_AT_FIRST).map(|i| group(&format!("g{i}"), Some("root"), 1, false, false)));
        let mut first = Tree::default();
        first.start(&large);
        assert_eq!(first.shown(&large).len(), large.len() - 2, "only the first level");
    }

    #[test]
    fn a_drop_is_taken_where_move_to_would_offer_it() {
        let t = tree();
        let entries = |from: &[&str], onto: &str| {
            let from: Vec<String> = from.iter().map(|id| (*id).to_owned()).collect();
            takes(&t, Dragged::EntriesIn(&from), onto)
        };
        assert!(entries(&["work"], "deep"));
        assert!(entries(&["old"], "work"), "back from the bin");
        assert!(!entries(&["work"], "work"));
        assert!(entries(&["work", "deep"], "work"), "one of them moves");
        assert!(entries(&["work", "deep"], "bin"), "the bin deletes");
        assert!(!entries(&["old"], "bin") && !entries(&["bin"], "bin"));
        assert!(!entries(&["work"], "old"), "only the bin itself");
        for onto in ["bin", "work", "deep"] {
            assert!(!entries(&["work", "old"], onto), "a mix goes nowhere");
        }
        assert!(!entries(&[], "work") && !entries(&["work"], "missing"));
        assert!(takes(&t, Dragged::Group("deep"), "root"));
        assert!(!takes(&t, Dragged::Group("deep"), "work"), "it is there already");
        assert!(!takes(&t, Dragged::Group("work"), "deep"), "not into itself");
        for fixed in ["root", "bin", "missing"] {
            assert!(
                t.iter().all(|g| !takes(&t, Dragged::Group(fixed), &g.id)),
                "{fixed}"
            );
        }
    }

    #[test]
    fn entry_delete_and_confirmation() {
        assert_eq!(entry_removal(false, true), Removal::Recycle);
        assert_eq!(entry_removal(true, true), Removal::Permanent);
        assert_eq!(entry_removal(false, false), Removal::Permanent);
        assert!(confirm_text("entry", Removal::Recycle).is_none());
        assert!(confirm_text("group", Removal::Permanent).is_some_and(|t| t.contains("permanently")));
    }

    #[test]
    fn placement_rules() {
        let t = tree();
        assert!(can_add_group_in(None));
        assert!(can_add_group_in(t.get(1)));
        assert!(!can_add_group_in(t.get(3)));
        assert!(!can_add_group_in(t.get(4)));
        assert!(can_rename(t.first()));
        assert!(!can_rename(t.get(3)));
        let targets: Vec<_> = move_targets(&t, "work").into_iter().map(|(id, _)| id).collect();
        assert_eq!(targets, ["root", "deep"]);
        let labels: Vec<_> = move_targets(&t, "root").into_iter().map(|(_, l)| l).collect();
        assert_eq!(labels, ["  work", "    deep"]);
        // An entry in the bin can be restored into any normal group.
        assert_eq!(move_targets(&t, "old").len(), 3);
    }
}
