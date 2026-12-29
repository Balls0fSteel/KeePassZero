//! Bitwarden's (and Vaultwarden's) unencrypted JSON export.

use std::collections::HashMap;

use kpz_kdbx::secret::SecretString;
use serde_json::Value;

use super::json::{Json, list, text, words};
use super::{FAVORITE, ImportError, LeftOut, Record, split_folders};
use crate::time::Timestamp;

/// Members of cards, identities and SSH keys whose values are secrets.
const SECRET: &[&str] = &[
    "number",
    "code",
    "ssn",
    "passportNumber",
    "licenseNumber",
    "privateKey",
];

pub(super) fn read(source: &str, left_out: &mut LeftOut) -> Result<Vec<Record>, ImportError> {
    let doc = Json::parse(source.as_bytes())?;
    if doc.get("encrypted").and_then(Value::as_bool) == Some(true) {
        return Err(ImportError::Encrypted);
    }
    // Every item says its kind with a number. Other programs (Enpass) write `items` without.
    let ours = |items: &Vec<Value>| items.iter().all(|i| i.get("type").is_some_and(Value::is_u64));
    if !doc.get("items").and_then(Value::as_array).is_some_and(ours) {
        return Err(ImportError::NotRecognized);
    }
    let names = |key: &str| -> HashMap<&str, &str> {
        list(&doc, key)
            .iter()
            .map(|f| (text(f, "id"), text(f, "name")))
            .collect()
    };
    let folders = names("folders");
    let collections = names("collections");
    let secret = |s: &str| SecretString::new(s.to_owned());
    let mut out = Vec::new();
    for item in list(&doc, "items") {
        let place = folders.get(text(item, "folderId")).or_else(|| {
            list(item, "collectionIds")
                .iter()
                .find_map(|id| collections.get(id.as_str()?))
        });
        let mut r = Record {
            folders: place.map(|p| split_folders(p, &['/'])).unwrap_or_default(),
            title: text(item, "name").to_owned(),
            notes: secret(text(item, "notes")),
            created: Timestamp::parse_iso8601(text(item, "creationDate")),
            modified: Timestamp::parse_iso8601(text(item, "revisionDate")),
            ..Record::default()
        };
        if item.get("favorite").and_then(Value::as_bool) == Some(true) {
            r.tag(FAVORITE);
        }
        if let Some(login) = item.get("login").filter(|l| l.is_object()) {
            r.user = secret(text(login, "username"));
            r.password = secret(text(login, "password"));
            r.code = Some(text(login, "totp")).filter(|c| !c.is_empty()).map(secret);
            for u in list(login, "uris") {
                r.add_url(text(u, "uri"));
            }
            left_out.passkeys += list(login, "fido2Credentials").len();
        }
        for part in ["card", "identity", "sshKey"] {
            let Some(members) = item.get(part).and_then(Value::as_object) else {
                continue;
            };
            for (key, value) in members {
                r.add_custom(
                    &words(key),
                    secret(value.as_str().unwrap_or("")),
                    SECRET.contains(&key.as_str()),
                );
            }
        }
        for f in list(item, "fields") {
            // 0 text, 1 hidden, 2 yes or no, 3 linked to another field (no value of its own).
            let hidden = f.get("type").and_then(Value::as_u64) == Some(1);
            r.add_custom(text(f, "name"), secret(text(f, "value")), hidden);
        }
        left_out.old_passwords += list(item, "passwordHistory").len();
        out.push(r);
    }
    Ok(out)
}
