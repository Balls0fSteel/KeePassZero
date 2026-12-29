//! Import from another program's export and the unencrypted CSV export: what a desktop client
//! says, the bounded read and the write of a new file. An exported file holds passwords:
//! nothing here logs a name, a path or a value.
use super::attachments;
use crate::{ImportError, ImportFile, ImportFormat, ImportSummary, SecretBytes, Vault};
use std::{
    fs::{self, OpenOptions},
    io::{ErrorKind, Write},
    path::Path,
    sync::Arc,
};

/// The largest export read, the core's own bound.
pub const LIMIT: u64 = 64 << 20;
/// The group an import goes into.
pub const GROUP: &str = "Imported";
pub const DONE: &str =
    "Imported into the group \"Imported\". The exported file is not encrypted: delete it now.";
pub const TOO_LARGE: &str = "That file is too large to import. The limit is 64 MiB.";
pub const CHANGED: &str = "The database changed meanwhile. Choose Import again.";
pub const EXPORT_WARNING: &str = "The exported file is NOT encrypted. Anyone who gets it can read all your passwords.\r\n\r\nCustom fields, attachments, passkeys and the history are not in it. Delete the file when you are done.\r\n\r\nExport the passwords?";
pub const EXISTS: &str = "That file already exists. Choose a new name. An export never replaces a file.";
pub const UNWRITTEN: &str = "Cannot write the export. Check the folder and free space.";

pub fn error_text(e: ImportError) -> &'static str {
    match e {
        ImportError::NotRecognized => {
            "This file cannot be imported. Export as CSV (UTF-8), Bitwarden JSON or 1Password 1PUX."
        }
        ImportError::Encrypted => "This export is encrypted. Export again without a password.",
        ImportError::Damaged => "This export is damaged or incomplete. Export again.",
        ImportError::TooLarge => TOO_LARGE,
        ImportError::Empty => "This export holds no entries.",
    }
}

/// Read and recognize an export, and count what an import into `vault` would do. Slow for a
/// large file: a worker calls it.
pub fn read(path: &Path, vault: &Vault, now: i64) -> Result<(Arc<ImportFile>, ImportSummary), &'static str> {
    let mut bytes = attachments::read_bounded(path, LIMIT)
        .map_err(|e| if e == attachments::TOO_BIG { TOO_LARGE } else { e })?;
    let file = ImportFile::read(SecretBytes::new(std::mem::take(&mut *bytes))).map_err(error_text)?;
    let summary = vault.import_summary(&file, now).map_err(|_| CHANGED)?;
    Ok((file, summary))
}

fn count(n: u32, one: &str, many: &str) -> String {
    format!("{n} {}", if n == 1 { one } else { many })
}

/// How many entries an import would add.
pub fn new_entries(s: &ImportSummary) -> u32 {
    s.entries.saturating_sub(s.already_here)
}

/// The summary shown before anything changes. Counts only.
pub fn summary_text(s: &ImportSummary) -> String {
    let format = match s.format {
        ImportFormat::Csv => "CSV",
        ImportFormat::BitwardenJson => "Bitwarden JSON",
        ImportFormat::OnePassword1pux => "1Password 1PUX",
    };
    let mut lines = vec![format!(
        "{} in the file ({format}).",
        count(s.entries, "entry", "entries")
    )];
    if s.codes > 0 {
        lines.push(format!(
            "{} a one-time code.",
            count(s.codes, "entry has", "entries have")
        ));
    }
    let new = new_entries(s);
    if s.already_here > 0 && new > 0 {
        lines.push(format!(
            "{} already here and skipped.",
            count(s.already_here, "entry is", "entries are")
        ));
    }
    let left: Vec<String> = [
        (s.left_out_passkeys, "passkey", "passkeys"),
        (s.left_out_files, "file", "files"),
        (s.left_out_old_passwords, "old password", "old passwords"),
    ]
    .into_iter()
    .filter(|(n, ..)| *n > 0)
    .map(|(n, one, many)| count(n, one, many))
    .collect();
    if !left.is_empty() {
        lines.push(format!("Not imported: {}.", left.join(", ")));
    }
    lines.push(String::new());
    lines.push(if new == 0 {
        "Every entry is already here. There is nothing to import.".into()
    } else {
        format!(
            "Import puts {} in a new group, \"{GROUP}\", and saves the database.",
            count(new, "entry", "entries")
        )
    });
    lines.push("The exported file is not encrypted. Delete it afterwards.".into());
    lines.join("\r\n")
}

/// Write the export to a new file. It never replaces one, and a failed write leaves none
/// behind. Nobody else can open the file while it is written.
pub fn write_new(
    destination: &Path,
    bytes: &[u8],
    protected: &attachments::Protected,
) -> Result<(), &'static str> {
    attachments::check_destination(destination, protected)
        .map_err(|e| if e == attachments::PROTECTED { e } else { UNWRITTEN })?;
    let mut options = OpenOptions::new();
    options.write(true).create_new(true);
    #[cfg(windows)]
    std::os::windows::fs::OpenOptionsExt::share_mode(&mut options, 0);
    #[cfg(unix)]
    std::os::unix::fs::OpenOptionsExt::mode(&mut options, 0o600);
    let mut file = options.open(destination).map_err(|e| {
        if e.kind() == ErrorKind::AlreadyExists {
            EXISTS
        } else {
            UNWRITTEN
        }
    })?;
    let written = file.write_all(bytes).and_then(|()| file.sync_all());
    drop(file);
    written.map_err(|_| {
        let _ = fs::remove_file(destination);
        UNWRITTEN
    })
}
