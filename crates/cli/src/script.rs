//! The change script `kpz edit` and `kpz create` read from stdin: one change per line,
//! fields separated by tabs. Values may hold `\t`, `\n`, `\r` and `\\` escapes. Content
//! comes from stdin, never from arguments, so it stays out of process lists.
//!
//! ```text
//! add-group      <parent-group>  <name>
//! rename-group   <group>         <name>
//! add-entry      <group>         <title>
//! set            <entry>         <field>  <value>   (protected if the field is, or
//!                                                    the database or its name says so)
//! set-protected  <entry>         <field>  <value>
//! remove-field   <entry>         <field>
//! attach         <entry>         <name>   <file path>
//! detach         <entry>         <name>
//! tags           <entry>         <tags, ';'-separated; empty removes>
//! move-entry     <entry>         <group>
//! move-group     <group>         <group>
//! delete-entry   <entry>
//! delete-group   <group>
//! empty-recycle-bin
//! ```
//!
//! An entry is a 32-hex-digit UUID, `Group/Sub/Title` (with or without the root group's
//! name) or a unique title; a group is a UUID or a path, `/` being the root group. Blank
//! lines and lines starting with `#` are skipped.

use std::path::PathBuf;

use kpz_core::uuid::Uuid;
use kpz_core::{EntryChange, FieldValue, Timestamp, Vault};
use kpz_kdbx::secret::{SecretBytes, SecretString, Text};
use zeroize::Zeroizing;

/// Apply every line of `script` to `vault`. Stops at the first failing line; the error
/// names the line number and the reason, never the line's content.
pub(crate) fn apply(vault: &mut Vault, script: &str, now: Timestamp) -> Result<Vec<String>, String> {
    let mut out = Vec::new();
    for (i, raw) in script.lines().enumerate() {
        let line = raw.strip_suffix('\r').unwrap_or(raw);
        if line.trim().is_empty() || line.starts_with('#') {
            continue;
        }
        apply_line(vault, line, now, &mut out).map_err(|why| format!("line {}: {why}", i + 1))?;
    }
    Ok(out)
}

fn apply_line(vault: &mut Vault, line: &str, now: Timestamp, out: &mut Vec<String>) -> Result<(), String> {
    let parts: Vec<&str> = line.split('\t').collect();
    let (cmd, args) = parts.split_first().ok_or("empty line")?;
    let arg = |i: usize| args.get(i).copied().ok_or("missing argument");
    let n = args.len();
    let want = |k: usize| {
        if n == k {
            Ok(())
        } else {
            Err("wrong number of arguments")
        }
    };
    let e = |r: Result<(), kpz_core::EditError>| r.map_err(|e| e.to_string());
    match *cmd {
        "add-group" => {
            want(2)?;
            let parent = group(vault, arg(0)?)?;
            let id = vault
                .add_group(&parent, &unescape(arg(1)?), now)
                .map_err(|e| e.to_string())?;
            out.push(format!("group\t{id}"));
        }
        "rename-group" => {
            want(2)?;
            let g = group(vault, arg(0)?)?;
            e(vault.rename_group(&g, &unescape(arg(1)?), now))?;
        }
        "add-entry" => {
            want(2)?;
            let g = group(vault, arg(0)?)?;
            let id = vault.add_entry(&g, now).map_err(|e| e.to_string())?;
            let title = FieldValue::Plain(Text::from(unescape(arg(1)?).as_str()));
            e(vault.edit_entry(&id, vec![set_field("Title", title)], now))?;
            out.push(format!("entry\t{id}"));
        }
        "set" | "set-protected" => {
            want(3)?;
            let id = entry(vault, arg(0)?)?;
            let name = unescape(arg(1)?);
            let mut value = unescape(arg(2)?);
            let value = std::mem::take(&mut *value);
            // `set` keeps a protected field protected and protects what the database or
            // the name says should be (a password never goes in unprotected by accident).
            let value = if *cmd == "set-protected" || vault.should_protect(&id, &name) {
                FieldValue::Protected(SecretString::new(value))
            } else {
                FieldValue::Plain(Text::new(value))
            };
            e(vault.edit_entry(&id, vec![set_field(&name, value)], now))?;
        }
        "remove-field" => {
            want(2)?;
            let id = entry(vault, arg(0)?)?;
            e(vault.edit_entry(
                &id,
                vec![EntryChange::RemoveField(unescape(arg(1)?).to_string())],
                now,
            ))?;
        }
        "attach" => {
            want(3)?;
            let id = entry(vault, arg(0)?)?;
            let path = PathBuf::from(unescape(arg(2)?).as_str());
            let data =
                crate::bounded(&path, crate::DB_LIMIT).map_err(|_| "cannot read the attachment file")?;
            let change = EntryChange::SetAttachment {
                name: unescape(arg(1)?).to_string(),
                data: SecretBytes::new(data),
                protected: false,
            };
            e(vault.edit_entry(&id, vec![change], now))?;
        }
        "detach" => {
            want(2)?;
            let id = entry(vault, arg(0)?)?;
            e(vault.edit_entry(
                &id,
                vec![EntryChange::RemoveAttachment(unescape(arg(1)?).to_string())],
                now,
            ))?;
        }
        "tags" => {
            want(2)?;
            let id = entry(vault, arg(0)?)?;
            let t = unescape(arg(1)?);
            let tags = (!t.is_empty()).then(|| t.to_string());
            e(vault.edit_entry(&id, vec![EntryChange::SetTags(tags)], now))?;
        }
        "move-entry" => {
            want(2)?;
            let id = entry(vault, arg(0)?)?;
            let to = group(vault, arg(1)?)?;
            e(vault.move_entry(&id, &to, now))?;
        }
        "move-group" => {
            want(2)?;
            let g = group(vault, arg(0)?)?;
            let to = group(vault, arg(1)?)?;
            e(vault.move_group(&g, &to, now))?;
        }
        "delete-entry" => {
            want(1)?;
            let id = entry(vault, arg(0)?)?;
            vault.delete_entry(&id, now).map_err(|e| e.to_string())?;
        }
        "delete-group" => {
            want(1)?;
            let g = group(vault, arg(0)?)?;
            vault.delete_group(&g, now).map_err(|e| e.to_string())?;
        }
        "empty-recycle-bin" => {
            want(0)?;
            e(vault.empty_recycle_bin(now))?;
        }
        _ => return Err("unknown change".into()),
    }
    Ok(())
}

fn set_field(name: &str, value: FieldValue) -> EntryChange {
    EntryChange::SetField {
        name: name.to_owned(),
        value,
    }
}

/// An entry by UUID, path or unique title (see `commands::find`).
fn entry(vault: &Vault, target: &str) -> Result<Uuid, String> {
    let t = unescape(target);
    crate::commands::find(vault, &t).map(|item| item.entry.id())
}

/// A group by UUID or path (`/` or empty is the root group).
fn group(vault: &Vault, target: &str) -> Result<Uuid, String> {
    let t = unescape(target);
    let t = t.trim_matches('/');
    if let Some(id) = Uuid::from_hex(t) {
        return Ok(id);
    }
    let groups = vault.groups();
    if t.is_empty() {
        return groups
            .first()
            .map(|g| g.group.id())
            .ok_or_else(|| "no root group".to_owned());
    }
    let matches: Vec<Uuid> = groups
        .iter()
        .filter(|g| {
            let full = g.path.join("/");
            let short = g.path.get(1..).map(|p| p.join("/")).unwrap_or_default();
            full == t || short == t
        })
        .map(|g| g.group.id())
        .collect();
    match matches.as_slice() {
        [one] => Ok(*one),
        [] => Err("no such group".into()),
        _ => Err("more than one group has this path".into()),
    }
}

/// Undo the `\t`, `\n`, `\r` and `\\` escapes. Unknown escapes stay as written.
fn unescape(s: &str) -> Zeroizing<String> {
    let mut out = Zeroizing::new(String::with_capacity(s.len()));
    let mut chars = s.chars();
    while let Some(c) = chars.next() {
        if c != '\\' {
            out.push(c);
            continue;
        }
        match chars.next() {
            Some('t') => out.push('\t'),
            Some('n') => out.push('\n'),
            Some('r') => out.push('\r'),
            Some('\\') => out.push('\\'),
            Some(other) => {
                out.push('\\');
                out.push(other);
            }
            None => out.push('\\'),
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::unescape;

    #[test]
    fn unescapes() {
        assert_eq!(unescape("a\\tb\\nc\\\\d\\x").as_str(), "a\tb\nc\\d\\x");
    }
}
