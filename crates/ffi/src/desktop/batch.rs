//! One action on several chosen entries: move, delete, tag. It is one change of the vault, so
//! it is one save and one step to undo, and it is made whole or not at all. What the windows
//! say about it is here too.
use super::fields::{check_tags, favorite_edit, is_favorite, parse_tags, shown_tags};
use super::groups::{self, Removal};
use super::redo::Redo;
use crate::command::{CommandKind, timestamp, uuid};
use crate::records::DeletionKind;
use crate::{EntryEdit, EntrySummary, GroupInfo, SearchOptions, Vault, VaultError};
use std::collections::{HashMap, HashSet};

/// What to do with every entry.
#[derive(Clone, PartialEq, Eq)]
pub enum Act {
    /// Into this group. An entry that is there already stays as it is.
    Move(String),
    /// Into the recycle bin, or for good. Without `for_good` nothing goes for good: the user
    /// was not asked.
    Delete {
        for_good: bool,
    },
    AddTags(Vec<String>),
    /// Every spelling of it.
    RemoveTag(String),
    Favorite(bool),
}

#[derive(Clone, PartialEq, Eq)]
pub struct Batch {
    pub ids: Vec<String>,
    pub act: Act,
}

// Tags are content of the user.
impl std::fmt::Debug for Batch {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(match self.act {
            Act::Move(_) => "Move",
            Act::Delete { .. } => "Delete",
            Act::AddTags(_) => "AddTags(<redacted>)",
            Act::RemoveTag(_) => "RemoveTag(<redacted>)",
            Act::Favorite(_) => "Favorite",
        })?;
        write!(f, " of {}", self.ids.len())
    }
}

impl Act {
    /// The change for an entry with these tags; `None` when it is that way already.
    fn tag_edit(&self, tags: &[String]) -> Option<EntryEdit> {
        let same = |a: &str, b: &str| a.to_lowercase() == b.to_lowercase();
        let new: Vec<&String> = match self {
            Act::Favorite(on) => return favorite_edit(tags, *on),
            Act::AddTags(more) => {
                let more = more.iter().filter(|m| !tags.iter().any(|t| same(t, m)));
                tags.iter().chain(more).collect()
            }
            Act::RemoveTag(gone) => tags.iter().filter(|t| !same(t, gone)).collect(),
            Act::Move(_) | Act::Delete { .. } => return None,
        };
        (new.len() != tags.len()).then(|| {
            let new: Vec<&str> = new.into_iter().map(String::as_str).collect();
            EntryEdit::SetTags {
                tags: (!new.is_empty()).then(|| new.join(";")),
            }
        })
    }
}

/// The entries of a vault by their ids, those in the recycle bin too.
pub(crate) fn by_id(vault: &Vault) -> Result<HashMap<String, EntrySummary>, VaultError> {
    let all = SearchOptions {
        include_recycle_bin: true,
        ..SearchOptions::default()
    };
    let entries = vault.entries(String::new(), all)?;
    Ok(entries.into_iter().map(|e| (e.id.clone(), e)).collect())
}

/// Each id once, in order.
pub(crate) fn unique(ids: &[String]) -> impl Iterator<Item = &String> {
    let mut seen = HashSet::new();
    ids.iter().filter(move |id| seen.insert(id.as_str()))
}

impl Batch {
    /// Make the change: one undo step, or none and `false` when nothing had to change. After an
    /// error the vault is as it was.
    pub fn apply(&self, vault: &Vault, now: i64) -> Result<bool, VaultError> {
        let entries = by_id(vault)?;
        let mut chosen = Vec::new();
        for id in unique(&self.ids) {
            chosen.push(entries.get(id).ok_or(VaultError::NotFound)?);
        }
        let at = timestamp(now)?;
        match &self.act {
            Act::Move(to) => {
                let ids = chosen.iter().filter(|e| e.group_id != *to).map(|e| uuid(&e.id));
                let ids = ids.collect::<Result<Vec<_>, _>>()?;
                if ids.is_empty() {
                    return Ok(false);
                }
                let to = uuid(to)?;
                vault.edit_core(CommandKind::MoveEntry, |v| {
                    for id in &ids {
                        v.move_entry(id, &to, at)?;
                    }
                    Ok(())
                })?;
            }
            Act::Delete { for_good } => {
                let ids = chosen.iter().map(|e| uuid(&e.id));
                let ids = ids.collect::<Result<Vec<_>, _>>()?;
                if ids.is_empty() {
                    return Ok(false);
                }
                vault.edit_core(CommandKind::DeleteEntry, |v| {
                    for id in &ids {
                        let done = DeletionKind::from(v.delete_entry(id, at)?);
                        if done == DeletionKind::Removed && !for_good {
                            return Err(VaultError::InvalidArgument);
                        }
                    }
                    Ok(())
                })?;
            }
            _ => return self.tag(vault, &chosen, |_| now),
        }
        Ok(true)
    }

    /// Change the tags of these entries, each at its own time.
    fn tag(
        &self,
        vault: &Vault,
        entries: &[&EntrySummary],
        at: impl Fn(&EntrySummary) -> i64,
    ) -> Result<bool, VaultError> {
        let mut edits = Vec::new();
        for e in entries {
            if let Some(edit) = self.act.tag_edit(&e.tags) {
                edits.push((uuid(&e.id)?, edit, timestamp(at(e))?));
            }
        }
        if edits.is_empty() {
            return Ok(false);
        }
        vault.edit_core(CommandKind::EditEntry, |v| {
            for (id, edit, at) in edits {
                let changes = edit.into_changes(v, &id)?;
                v.edit_entry(&id, changes, at)?;
            }
            Ok(())
        })?;
        Ok(true)
    }

    /// The same tag changes on a merged file, from the tags each entry has there. An entry that
    /// was deleted there needs no tag; with none left there is nothing to do this to.
    pub(crate) fn tag_again(&self, merged: &Vault, now: i64) -> Result<(), VaultError> {
        let entries = by_id(merged)?;
        let there: Vec<_> = unique(&self.ids).filter_map(|id| entries.get(id)).collect();
        if there.is_empty() {
            return Err(VaultError::NotFound);
        }
        // At the same second the change would look like a rival of the version it builds on.
        self.tag(merged, &there, |e| {
            now.saturating_add(i64::from(e.modified == Some(now)))
        })?;
        Ok(())
    }

    /// Whether anything would change for these entries.
    pub fn changes(&self, rows: &[&EntrySummary]) -> bool {
        rows.iter().any(|r| match &self.act {
            Act::Move(to) => r.group_id != *to,
            Act::Delete { .. } => true,
            act => act.tag_edit(&r.tags).is_some(),
        })
    }

    /// What to make again when the file changed meanwhile. `None`: the moved entries are merged
    /// like one that was moved alone; place and content of an entry merge apart.
    pub fn redo(&self) -> Option<Redo> {
        (!matches!(self.act, Act::Move(_))).then(|| Redo::Batch(self.clone()))
    }
}

/// Where the chosen entries are.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Where {
    Live,
    Binned,
    /// Some in the recycle bin and some not: deleting would recycle the ones and destroy the
    /// others, so nothing is done to both at once.
    Mixed,
}

pub const MIXED: &str =
    "Some of these entries are in the recycle bin and others are not. Choose only the ones or the others.";

pub fn place_of(rows: &[&EntrySummary]) -> Where {
    match rows.iter().filter(|r| r.in_recycle_bin).count() {
        0 => Where::Live,
        n if n == rows.len() => Where::Binned,
        _ => Where::Mixed,
    }
}

pub fn count_text(n: usize) -> String {
    format!("{n} {} chosen", if n == 1 { "entry" } else { "entries" })
}

/// Groups that all of them can move to: outside the recycle bin, and not where all are already.
pub fn targets(folders: &[GroupInfo], rows: &[&EntrySummary]) -> Vec<(String, String)> {
    let one = rows.first().map(|r| r.group_id.as_str());
    let one = one.filter(|g| rows.iter().all(|r| r.group_id == *g));
    groups::move_targets(folders, one.unwrap_or_default())
}

/// The tags that can be taken away, each once and sorted. A star stands for the favorite tag.
pub fn tags_of(rows: &[&EntrySummary]) -> Vec<String> {
    let mut tags: Vec<(String, String)> = rows
        .iter()
        .flat_map(|r| shown_tags(&r.tags))
        .map(|t| (t.to_lowercase(), t))
        .collect();
    tags.sort();
    tags.dedup_by(|a, b| a.0 == b.0);
    tags.into_iter().map(|(_, t)| t).collect()
}

/// Every one is a favorite, so the star takes the mark away.
pub fn all_favorites(rows: &[&EntrySummary]) -> bool {
    !rows.is_empty() && rows.iter().all(|r| is_favorite(&r.tags))
}

/// The tags typed to add.
pub fn typed_tags(raw: &str) -> Result<Vec<String>, &'static str> {
    let tags = parse_tags(raw);
    if tags.is_empty() {
        return Err("Enter a tag.");
    }
    check_tags(&tags)?;
    Ok(tags)
}

/// The question before `n` entries go for good.
pub fn confirm_text(n: usize, removal: Removal) -> Option<String> {
    if n == 1 {
        return groups::confirm_text("entry", removal);
    }
    (removal == Removal::Permanent).then(|| {
        format!(
            "Delete these {n} entries permanently? They will not go to the recycle bin and cannot be recovered."
        )
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Command, NewVaultSettings};

    type Failed = Box<dyn std::error::Error>;
    type Test = Result<(), Failed>;
    type Made = (std::sync::Arc<Vault>, Vec<String>, String);
    const NOW: i64 = 1_800_000_000;

    /// A vault with `n` entries in its root, and a group beside them.
    fn vault(n: usize) -> Result<Made, Failed> {
        let settings = NewVaultSettings {
            name: "Test".into(),
            cipher: None,
            kdf: None,
            compression: None,
        };
        let credentials = crate::Credentials {
            password: Some(crate::SecretBytes::new(b"test".to_vec())),
            key_file: None,
        };
        let vault = Vault::create(settings, credentials, NOW)?;
        let root = vault.info()?.root_group_id;
        let made = |r: crate::ApplyResult| r.created_id.ok_or("nothing made");
        let mut ids = Vec::new();
        for _ in 0..n {
            let group_id = root.clone();
            ids.push(made(vault.apply(Command::AddEntry { group_id }, NOW)?)?);
        }
        let name = "Work".to_owned();
        let group = made(vault.apply(
            Command::AddGroup {
                parent_id: root,
                name,
            },
            NOW,
        )?)?;
        Ok((vault, ids, group))
    }

    fn rows(vault: &Vault, ids: &[String]) -> Result<Vec<EntrySummary>, VaultError> {
        let all = by_id(vault)?;
        Ok(ids.iter().filter_map(|id| all.get(id).cloned()).collect())
    }

    fn refs(rows: &[EntrySummary]) -> Vec<&EntrySummary> {
        rows.iter().collect()
    }

    #[test]
    fn an_action_is_one_undo_step_and_whole_or_nothing() -> Test {
        let (vault, ids, group) = vault(3)?;
        let run = |ids: &[String], act, at| {
            Batch {
                ids: ids.to_vec(),
                act,
            }
            .apply(&vault, at)
        };
        let before = vault.revision()?;
        // An id that is not there: the entries before it are not moved either.
        let mut wrong = ids.clone();
        wrong.push("0123456789abcdef0123456789abcdef".into());
        for act in [
            Act::Move(group.clone()),
            Act::Delete { for_good: true },
            Act::Favorite(true),
        ] {
            assert!(run(&wrong, act, NOW + 1).is_err());
        }
        // A group that is not there fails inside the change.
        assert!(run(&ids, Act::Move(wrong.pop().ok_or("id")?), NOW + 1).is_err());
        assert!(
            rows(&vault, &ids)?
                .iter()
                .all(|r| r.group_id != group && r.tags.is_empty())
        );
        assert_eq!(vault.revision()?, before);

        assert!(run(&ids, Act::Move(group.clone()), NOW + 1)?);
        assert_eq!(vault.revision()?, before + 1);
        assert!(!run(&ids, Act::Move(group.clone()), NOW + 2)?, "all are there");
        assert_eq!(vault.revision()?, before + 1);
        assert!(rows(&vault, &ids)?.iter().all(|r| r.group_id == group));
        vault.undo()?;
        assert!(rows(&vault, &ids)?.iter().all(|r| r.group_id != group));
        Ok(())
    }

    #[test]
    fn nothing_goes_for_good_unasked() -> Test {
        let (vault, ids, _) = vault(3)?;
        let run = |ids: &[String], for_good| {
            let act = Act::Delete { for_good };
            Batch {
                ids: ids.to_vec(),
                act,
            }
            .apply(&vault, NOW + 1)
        };
        assert!(run(ids.get(..1).ok_or("ids")?, false)?);
        assert_eq!(place_of(&refs(&rows(&vault, &ids)?)), Where::Mixed);
        // One of the three is in the recycle bin already: the other two stay out of it.
        assert!(run(&ids, false).is_err());
        assert_eq!(rows(&vault, &ids)?.iter().filter(|r| r.in_recycle_bin).count(), 1);
        assert!(run(ids.get(1..).ok_or("ids")?, false)?);
        assert_eq!(place_of(&refs(&rows(&vault, &ids)?)), Where::Binned);
        assert!(run(&ids, true)?);
        assert!(rows(&vault, &ids)?.is_empty());
        vault.undo()?;
        assert_eq!(rows(&vault, &ids)?.len(), 3);
        Ok(())
    }

    #[test]
    fn tags_are_added_and_removed_beside_the_others() -> Test {
        let (vault, ids, _) = vault(2)?;
        let first = ids.get(..1).ok_or("ids")?;
        let mut at = NOW;
        let mut run = |ids: &[String], act| {
            at += 1;
            Batch {
                ids: ids.to_vec(),
                act,
            }
            .apply(&vault, at)
        };
        let tags = || -> Result<Vec<String>, VaultError> {
            Ok(rows(&vault, &ids)?.iter().map(|r| r.tags.join(";")).collect())
        };
        let list = |t: &str| Act::AddTags(typed_tags(t).unwrap_or_default());
        assert!(run(first, list("Bank"))?);
        assert!(run(&ids, list("bank, travel"))?);
        assert_eq!(tags()?, ["Bank;travel", "bank;travel"]);
        assert!(!run(&ids, list("TRAVEL"))?, "both have it");
        assert_eq!(tags_of(&refs(&rows(&vault, &ids)?)), ["Bank", "travel"]);
        assert!(run(first, Act::Favorite(true))?);
        assert!(!all_favorites(&refs(&rows(&vault, &ids)?)));
        assert!(run(&ids, Act::Favorite(true))?);
        assert!(all_favorites(&refs(&rows(&vault, &ids)?)));
        assert_eq!(tags_of(&refs(&rows(&vault, &ids)?)), ["Bank", "travel"]);
        assert!(run(&ids, Act::RemoveTag("BANK".into()))?);
        assert!(run(&ids, Act::Favorite(false))?);
        assert_eq!(tags()?, ["travel", "travel"]);
        assert!(run(&ids, Act::RemoveTag("travel".into()))?);
        assert!(!run(&ids, Act::RemoveTag("travel".into()))?);
        assert_eq!(tags()?, ["", ""]);
        // An earlier version of each is in its history, like after an edit of one.
        assert!(vault.entry(ids.last().ok_or("ids")?.clone())?.history_count > 0);
        assert!(typed_tags(" ; ,").is_err() && typed_tags("a\u{1}b").is_err());
        let secret = Batch {
            ids: ids.clone(),
            act: list("private"),
        };
        assert_eq!(format!("{secret:?}"), "AddTags(<redacted>) of 2");
        Ok(())
    }

    #[test]
    fn the_question_names_the_number_and_a_group_all_are_in_is_no_target() -> Test {
        let (vault, ids, group) = vault(12)?;
        let text = confirm_text(12, Removal::Permanent).ok_or("a question")?;
        assert!(text.contains("these 12 entries"));
        assert!(confirm_text(12, Removal::Recycle).is_none());
        assert!(confirm_text(1, Removal::Permanent).is_some_and(|t| t.contains("this entry")));
        assert_eq!(
            (count_text(1), count_text(12)),
            ("1 entry chosen".into(), "12 entries chosen".into())
        );
        let folders = vault.groups()?;
        let ways = |ids: &[String]| Ok::<_, VaultError>(targets(&folders, &refs(&rows(&vault, ids)?)).len());
        assert_eq!(ways(&ids)?, 1);
        let one = ids.get(..1).ok_or("ids")?.to_vec();
        Batch {
            ids: one,
            act: Act::Move(group),
        }
        .apply(&vault, NOW + 1)?;
        assert_eq!(ways(&ids)?, 2, "they are in two groups now");
        Ok(())
    }

    /// The time of a thousand grows with the number of entries, not with the database read
    /// again for each.
    #[test]
    fn a_thousand_entries_change_at_once() -> Test {
        let (vault, ids, group) = vault(1_000)?;
        for act in [
            Act::AddTags(vec!["many".into()]),
            Act::Move(group),
            Act::Delete { for_good: false },
            Act::Delete { for_good: true },
        ] {
            let batch = Batch {
                ids: ids.clone(),
                act,
            };
            let start = std::time::Instant::now();
            assert!(batch.apply(&vault, NOW + 1)?);
            let took = start.elapsed();
            assert!(took < std::time::Duration::from_secs(5), "{batch:?}: {took:?}");
        }
        assert!(rows(&vault, &ids)?.is_empty());
        // The same on a file that changed meanwhile, where each is compared with what it was.
        vault.undo()?;
        let batch = Batch {
            ids: ids.clone(),
            act: Act::Delete { for_good: true },
        };
        let merged = vault.edit_snapshot()?;
        let start = std::time::Instant::now();
        let redo = batch.redo().ok_or("nothing to make again")?;
        assert_eq!(
            redo.apply(&vault, &merged, NOW + 2)?,
            super::super::redo::Made::Whole
        );
        let took = start.elapsed();
        assert!(took < std::time::Duration::from_secs(20), "{took:?}");
        assert!(rows(&merged, &ids)?.is_empty());
        Ok(())
    }
}
