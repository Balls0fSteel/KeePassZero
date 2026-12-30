//! Platform-independent encrypted staging and exclusive recovery for desktop clients.
pub mod attachments;
pub mod batch;
pub mod browser_gate;
pub mod browser_manifest;
pub mod cost;
pub mod dbsettings;
pub mod fields;
pub mod groups;
pub mod health;
pub mod history;
pub mod keys;
pub mod looks;
pub mod otpsetup;
pub mod passgen;
#[cfg(feature = "desktop-qr")]
pub mod qr;
pub mod redo;
pub mod sync;
pub mod transfer;
use crate::Vault;
use kpz_store::FileIdentity;
use std::fs;
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

pub const DB_LIMIT: u64 = 512 << 20;
type Result<T> = std::result::Result<T, &'static str>;
pub const FAILED: &str = "Could not save. Check the backup folder and free space.";

pub const FIELDS: [&str; 5] = ["Title", "UserName", "URL", "Password", "Notes"];

pub fn pending_path(folder: &Path) -> Result<PathBuf> {
    let mut random = [0; 8];
    getrandom::fill(&mut random).map_err(|_| FAILED)?;
    let now = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_err(|_| FAILED)?
        .as_millis();
    Ok(folder.join(format!("pending-{now}-{:016x}.bak", u64::from_be_bytes(random))))
}

pub fn stage(folder: &Path, bytes: &[u8], vault: &Vault) -> Result<PathBuf> {
    fs::create_dir_all(folder).map_err(|_| FAILED)?;
    let pending = pending_path(folder)?;
    kpz_store::save_new(&pending, bytes, |data| {
        vault.verify_saved(data.to_vec(), None).is_ok()
    })
    .map_err(|_| FAILED)?;
    Ok(pending)
}

// History can be disabled or pruned, and a deletion can win. Retain the
// staged local KDBX if the merged entry no longer shows the submitted values.
pub fn same_fields(local: &Vault, merged: &Vault, id: &str) -> bool {
    use zeroize::Zeroizing;
    let Ok(merged_entry) = merged.entry(id.into()) else {
        return false;
    };
    let local_entry = local.entry(id.into()).ok();
    // An attachment added or removed locally must show the same way after the merge.
    let attachments = |v: Option<&crate::EntryDetail>| {
        v.map(|e| {
            let mut list: Vec<_> = e.attachments.iter().map(|a| (a.name.clone(), a.size)).collect();
            list.sort();
            list
        })
    };
    // Custom fields (names and protection), tags, expiry and icon must survive the merge too.
    let shape = |v: Option<&crate::EntryDetail>| {
        v.map(|e| {
            let mut fields: Vec<_> = e.fields.iter().map(|f| (f.name.clone(), f.protected)).collect();
            fields.sort();
            let mut tags: Vec<_> = e.tags.iter().map(|t| t.to_lowercase()).collect();
            tags.sort();
            let look = (e.expires_at, e.icon_id, e.custom_icon_id.clone());
            (fields, tags, look)
        })
    };
    if attachments(local_entry.as_ref()) != attachments(Some(&merged_entry))
        || shape(local_entry.as_ref()) != shape(Some(&merged_entry))
    {
        return false;
    }
    // Every field of either side, the standard five included, must hold the same value.
    let mut names: Vec<String> = FIELDS.iter().map(|f| (*f).to_owned()).collect();
    for e in local_entry.iter().chain(Some(&merged_entry)) {
        for f in &e.fields {
            if !names.contains(&f.name) {
                names.push(f.name.clone());
            }
        }
    }
    names.iter().all(|field| {
        let read = |v: &Vault| v.reveal(id.into(), field.clone()).map(Zeroizing::new);
        match (read(local), read(merged)) {
            (Ok(a), Ok(b)) => *a == *b,
            (Err(crate::VaultError::NotFound), Err(crate::VaultError::NotFound)) => true,
            _ => false,
        }
    })
}

/// The user has authenticated this exact ciphertext by unlocking it. Preserve
/// its format and key, and refuse any change between unlock and export.
pub fn recover(source: &Path, expected: &FileIdentity, destination: &Path) -> Result<()> {
    let file = kpz_store::load_bounded(source, DB_LIMIT).map_err(|_| FAILED)?;
    if file.identity != *expected {
        return Err("The backup changed. Open it again.");
    }
    export_encrypted(&file.bytes, destination)
}

pub fn export_encrypted(bytes: &[u8], destination: &Path) -> Result<()> {
    kpz_store::save_new(destination, bytes, |readback| readback == bytes)
        .map_err(|_| "Choose a new file in a writable folder. Existing files are never replaced.")?;
    Ok(())
}
