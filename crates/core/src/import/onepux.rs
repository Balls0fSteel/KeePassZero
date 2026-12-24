//! 1Password's `.1pux` export: the `export.data` JSON of the archive.

use kpz_kdbx::secret::SecretString;
use serde_json::Value;

use super::json::{Json, list, text, words};
use super::{ARCHIVED, FAVORITE, ImportError, LeftOut, Record};
use crate::time::Timestamp;

pub(super) fn read(source: &[u8], left_out: &mut LeftOut) -> Result<Vec<Record>, ImportError> {
    let doc = Json::parse(source)?;
    let accounts = list(&doc, "accounts");
    if accounts.is_empty() {
        return Err(ImportError::NotRecognized);
    }
    let vaults: Vec<&Value> = accounts.iter().flat_map(|a| list(a, "vaults")).collect();
    let mut out = Vec::new();
    for vault in &vaults {
        let name = vault.get("attrs").map_or("", |a| text(a, "name")).trim();
        for item in list(vault, "items") {
            let mut r = record(item, left_out);
            // One vault needs no folder of its own.
            if vaults.len() > 1 && !name.is_empty() {
                r.folders.push(name.to_owned());
            }
            out.push(r);
        }
    }
    Ok(out)
}

fn secret(s: &str) -> SecretString {
    SecretString::new(s.to_owned())
}

fn record(item: &Value, left_out: &mut LeftOut) -> Record {
    let null = Value::Null;
    let overview = item.get("overview").unwrap_or(&null);
    let details = item.get("details").unwrap_or(&null);
    let time = |key| {
        item.get(key)
            .and_then(Value::as_i64)
            .and_then(Timestamp::from_unix)
    };
    let mut r = Record {
        title: text(overview, "title").to_owned(),
        notes: secret(text(details, "notesPlain")),
        // Items of the category "Password" keep it here.
        password: secret(text(details, "password")),
        created: time("createdAt"),
        modified: time("updatedAt"),
        ..Record::default()
    };
    r.add_url(text(overview, "url"));
    for u in list(overview, "urls") {
        r.add_url(text(u, "url"));
    }
    for t in list(overview, "tags").iter().filter_map(Value::as_str) {
        r.tag(t);
    }
    if item.get("favIndex").and_then(Value::as_i64).unwrap_or(0) != 0 {
        r.tag(FAVORITE);
    }
    if text(item, "state") == "archived" {
        r.tag(ARCHIVED);
    }
    for f in list(details, "loginFields") {
        let value = text(f, "value");
        match (text(f, "designation"), text(f, "fieldType")) {
            ("username", _) if r.user.is_empty() => r.user = secret(value),
            ("password", _) if r.password.is_empty() => r.password = secret(value),
            // Check boxes and buttons of the web form.
            (_, "C" | "B" | "I") => {}
            (_, kind) => r.add_custom(text(f, "name"), secret(value), kind == "P"),
        }
    }
    for section in list(details, "sections") {
        for f in list(section, "fields") {
            let title = Some(text(f, "title"))
                .filter(|t| !t.trim().is_empty())
                .unwrap_or_else(|| text(f, "id"));
            let Some(value) = f.get("value").and_then(Value::as_object) else {
                continue;
            };
            // Servers, databases and the like have no login fields: their login is here.
            let is = |name: &str| {
                [text(f, "id"), title]
                    .iter()
                    .any(|n| n.eq_ignore_ascii_case(name))
            };
            let role = if is("username") {
                Role::User
            } else if is("password") {
                Role::Password
            } else if is("url") {
                Role::Url
            } else {
                Role::Other
            };
            for (kind, v) in value {
                field(&mut r, title, &role, kind, v, left_out);
            }
        }
    }
    left_out.files += usize::from(details.get("documentAttributes").is_some_and(Value::is_object));
    left_out.old_passwords += list(details, "passwordHistory").len();
    left_out.passkeys += usize::from(details.get("passkey").is_some_and(Value::is_object));
    r
}

/// What a section's field is for an entry.
enum Role {
    User,
    Password,
    Url,
    Other,
}

fn field(r: &mut Record, title: &str, role: &Role, kind: &str, v: &Value, left_out: &mut LeftOut) {
    let plain = match v {
        Value::Null => return,
        Value::String(s) => secret(s),
        Value::Number(n) => match (kind, n.as_i64()) {
            ("date", Some(at)) => secret(&day(at).unwrap_or_else(|| n.to_string())),
            ("monthYear", Some(ym)) if ym > 100 => secret(&format!("{:04}-{:02}", ym / 100, ym % 100)),
            _ => secret(&n.to_string()),
        },
        Value::Bool(b) => secret(if *b { "true" } else { "false" }),
        Value::Object(_) if kind == "file" => {
            left_out.files += 1;
            return;
        }
        Value::Object(o) if kind == "email" => {
            secret(o.get("email_address").and_then(Value::as_str).unwrap_or(""))
        }
        Value::Object(o) if kind == "sshKey" => {
            secret(o.get("privateKey").and_then(Value::as_str).unwrap_or(""))
        }
        // An address, or something newer than this reader: each text under its own name.
        Value::Object(o) => {
            for (key, part) in o {
                if let Some(s) = part.as_str() {
                    r.add_custom(
                        &format!("{title} {}", words(key).to_lowercase()),
                        secret(s),
                        false,
                    );
                }
            }
            return;
        }
        Value::Array(_) => secret(&v.to_string()),
    };
    if plain.is_empty() {
        return;
    }
    if kind == "totp" && r.code.is_none() {
        r.code = Some(plain);
        return;
    }
    match role {
        Role::User if r.user.is_empty() => {
            r.user = plain;
            return;
        }
        Role::Password if r.password.is_empty() => {
            r.password = plain;
            return;
        }
        Role::Url if r.url.is_empty() => {
            r.add_url(plain.as_str());
            return;
        }
        _ => {}
    }
    let hidden = matches!(role, Role::Password)
        || matches!(kind, "concealed" | "totp" | "creditCardNumber" | "sshKey");
    r.add_custom(title, plain, hidden);
}

/// Unix seconds as `YYYY-MM-DD`.
fn day(at: i64) -> Option<String> {
    let c = Timestamp::from_unix(at)?.to_civil();
    Some(format!("{:04}-{:02}-{:02}", c.year, c.month, c.day))
}
