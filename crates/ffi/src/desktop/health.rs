//! What each line of the password health list says. The report is the core's
//! (`Vault::health`); it carries no password, and neither does anything here.
use super::{history, passgen};
use crate::{EntrySummary, HealthItem, HealthReport, PasswordExpiry};
use std::collections::HashSet;

/// How many days ahead "Expires soon" looks.
pub const SOON_DAYS: u32 = 30;
/// Longest text put in one cell.
const CELL: usize = 200;

/// One line of the list. An entry with several problems has a line for each.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Row {
    pub id: String,
    pub title: String,
    pub user: String,
    pub problem: String,
    /// The user left this entry out of the password checks.
    pub excluded: bool,
}

fn cell(text: Option<&str>, empty: &str) -> String {
    let text: String = text
        .unwrap_or("")
        .chars()
        .map(|c| if c.is_control() { ' ' } else { c })
        .take(CELL)
        .collect();
    if text.trim().is_empty() {
        empty.into()
    } else {
        text
    }
}

/// The day of a time, without the hours.
fn day(unix: Option<i64>) -> Option<String> {
    unix.map(|t| {
        history::time_text(Some(t))
            .chars()
            .take_while(|c| *c != ' ')
            .collect()
    })
}

/// The lines in the order of the sections: reused passwords (entries that share one stay
/// together), weak, expired, expires soon, not checked.
pub fn rows(report: &HealthReport) -> Vec<Row> {
    let excluded: HashSet<&str> = report.excluded.iter().map(|e| e.id.as_str()).collect();
    let row = |e: &EntrySummary, problem: String| Row {
        id: e.id.clone(),
        title: cell(e.title.as_deref(), "Untitled"),
        user: cell(e.user_name.as_deref(), ""),
        problem,
        excluded: excluded.contains(e.id.as_str()),
    };
    let mut rows = Vec::new();
    // Sets in the order of their worst entry, numbered from 1.
    let mut sets: Vec<u32> = Vec::new();
    let mut reused: Vec<(usize, &HealthItem)> = Vec::new();
    for item in &report.items {
        let Some(group) = item.reuse_group else { continue };
        let set = sets.iter().position(|g| *g == group).unwrap_or_else(|| {
            sets.push(group);
            sets.len() - 1
        });
        reused.push((set, item));
    }
    reused.sort_by_key(|(set, _)| *set);
    for (set, item) in reused {
        let others = match item.reused_with {
            1 => "1 other entry".to_owned(),
            n => format!("{n} other entries"),
        };
        rows.push(row(
            &item.entry,
            format!("Reused password (set {}), same as {others}", set + 1),
        ));
    }
    for item in report.items.iter().filter(|i| i.weak.is_some()) {
        rows.push(row(
            &item.entry,
            match item.weaknesses.first() {
                Some(w) => format!("Weak password: {}", passgen::weakness_name(*w)),
                None => "Weak password".into(),
            },
        ));
    }
    for (expiry, text) in [
        (PasswordExpiry::Expired, "Expired"),
        (PasswordExpiry::Soon, "Expires soon"),
    ] {
        for item in report.items.iter().filter(|i| i.expiry == Some(expiry)) {
            rows.push(row(
                &item.entry,
                match day(item.entry.expires_at) {
                    Some(day) => format!("{text}: {day}"),
                    None => text.into(),
                },
            ));
        }
    }
    rows.extend(report.excluded.iter().map(|e| row(e, "Not checked".into())));
    rows
}

pub fn checked_text(checked: u32) -> String {
    match checked {
        1 => "1 password checked.".into(),
        n => format!("{n} passwords checked."),
    }
}

/// The text above the list.
pub fn note(report: &HealthReport) -> String {
    format!(
        "{}{}\r\nThe check runs on this device. Nothing is sent.",
        if report.items.is_empty() {
            "No problems found. "
        } else {
            ""
        },
        checked_text(report.checked)
    )
}
