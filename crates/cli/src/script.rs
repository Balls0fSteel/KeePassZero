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
//! favorite       <entry>         <yes or no>
//! expires        <entry>         <YYYY-MM-DD, with HH:MM or HH:MM:SS if wanted, UTC; empty clears>
//! set-otp        <entry>         <otpauth:// link or setup key>
//! remove-otp     <entry>
//! duplicate-entry <entry>
//! restore-history <entry>        <index>  [<time>]  (as `kpz history` prints them; a time
//! delete-history <entry>         <index>  [<time>]   that does not fit stops the script)
//! move-entry     <entry>         <group>
//! move-group     <group>         <group>
//! delete-entry   <entry>
//! delete-group   <group>
//! empty-recycle-bin
//! setting        <name>          <value>   (name, description, default-user-name,
//!                                           recycle-bin yes or no, history-items and
//!                                           history-mib, both a number or empty for no limit)
//! ```
//!
//! An entry is a 32-hex-digit UUID, `Group/Sub/Title` (with or without the root group's
//! name) or a unique title; a group is a UUID or a path, `/` being the root group. Blank
//! lines and lines starting with `#` are skipped.

use std::path::PathBuf;

use kpz_core::uuid::Uuid;
use kpz_core::{EntryChange, FieldValue, Timestamp, Vault};
use kpz_ffi::desktop::{dbsettings, fields, otpsetup};
use kpz_kdbx::secret::{SecretBytes, SecretString, Text};
use zeroize::Zeroizing;

/// What a script did.
#[derive(Default)]
pub(crate) struct Applied {
    /// To print once it is saved: the new UUIDs.
    pub(crate) lines: Vec<String>,
    created: Vec<Uuid>,
    /// The entries and groups its lines named, in order.
    targets: Vec<Target>,
    /// It deletes something, or names an old version by its place in the history.
    once: bool,
}

#[derive(PartialEq, Eq)]
enum Target {
    Old(Uuid),
    /// Made by the script itself; it has another UUID in every run.
    Created(usize),
}

impl Applied {
    /// Whether `again`, the same script on a newer version of the file, did the same.
    pub(crate) fn same(&self, again: &Applied) -> bool {
        !self.once && self.targets == again.targets
    }

    fn created(&mut self, what: &str, id: Uuid) {
        self.lines.push(format!("{what}\t{id}"));
        self.created.push(id);
    }

    fn target(&mut self, id: Uuid) -> Uuid {
        let made = self.created.iter().position(|c| *c == id);
        self.targets.push(made.map_or(Target::Old(id), Target::Created));
        id
    }
}

/// Apply every line of `script` to `vault`. Stops at the first failing line; the error
/// names the line number and the reason, never the line's content.
pub(crate) fn apply(vault: &mut Vault, script: &str, now: Timestamp) -> Result<Applied, String> {
    let mut out = Applied::default();
    for (i, raw) in script.lines().enumerate() {
        let line = raw.strip_suffix('\r').unwrap_or(raw);
        if line.trim().is_empty() || line.starts_with('#') {
            continue;
        }
        apply_line(vault, line, now, &mut out).map_err(|why| format!("line {}: {why}", i + 1))?;
    }
    Ok(out)
}

fn apply_line(vault: &mut Vault, line: &str, now: Timestamp, out: &mut Applied) -> Result<(), String> {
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
    out.once |= matches!(
        *cmd,
        "delete-entry" | "delete-group" | "empty-recycle-bin" | "restore-history" | "delete-history"
    );
    match *cmd {
        "add-group" => {
            want(2)?;
            let parent = out.target(group(vault, arg(0)?)?);
            let id = vault
                .add_group(&parent, &unescape(arg(1)?), now)
                .map_err(|e| e.to_string())?;
            out.created("group", id);
        }
        "rename-group" => {
            want(2)?;
            let g = out.target(group(vault, arg(0)?)?);
            e(vault.rename_group(&g, &unescape(arg(1)?), now))?;
        }
        "add-entry" => {
            want(2)?;
            let g = out.target(group(vault, arg(0)?)?);
            let id = vault.add_entry(&g, now).map_err(|e| e.to_string())?;
            let title = FieldValue::Plain(Text::from(unescape(arg(1)?).as_str()));
            e(vault.edit_entry(&id, vec![set_field("Title", title)], now))?;
            out.created("entry", id);
        }
        "set" | "set-protected" => {
            want(3)?;
            let id = out.target(entry(vault, arg(0)?)?);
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
            let id = out.target(entry(vault, arg(0)?)?);
            e(vault.edit_entry(
                &id,
                vec![EntryChange::RemoveField(unescape(arg(1)?).to_string())],
                now,
            ))?;
        }
        "attach" => {
            want(3)?;
            let id = out.target(entry(vault, arg(0)?)?);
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
            let id = out.target(entry(vault, arg(0)?)?);
            e(vault.edit_entry(
                &id,
                vec![EntryChange::RemoveAttachment(unescape(arg(1)?).to_string())],
                now,
            ))?;
        }
        "tags" => {
            want(2)?;
            let id = out.target(entry(vault, arg(0)?)?);
            let t = unescape(arg(1)?);
            let tags = (!t.is_empty()).then(|| t.to_string());
            e(vault.edit_entry(&id, vec![EntryChange::SetTags(tags)], now))?;
        }
        "move-entry" => {
            want(2)?;
            let id = out.target(entry(vault, arg(0)?)?);
            let to = out.target(group(vault, arg(1)?)?);
            e(vault.move_entry(&id, &to, now))?;
        }
        "move-group" => {
            want(2)?;
            let g = out.target(group(vault, arg(0)?)?);
            let to = out.target(group(vault, arg(1)?)?);
            e(vault.move_group(&g, &to, now))?;
        }
        "delete-entry" => {
            want(1)?;
            let id = out.target(entry(vault, arg(0)?)?);
            vault.delete_entry(&id, now).map_err(|e| e.to_string())?;
        }
        "delete-group" => {
            want(1)?;
            let g = out.target(group(vault, arg(0)?)?);
            vault.delete_group(&g, now).map_err(|e| e.to_string())?;
        }
        "favorite" => {
            want(2)?;
            let id = out.target(entry(vault, arg(0)?)?);
            let on = yes(arg(1)?)?;
            let tags: Vec<String> = vault
                .entry(&id)
                .map(|e| e.tags().into_iter().map(str::to_owned).collect())
                .unwrap_or_default();
            if let Some(kpz_ffi::EntryEdit::SetTags { tags }) = fields::favorite_edit(&tags, on) {
                e(vault.edit_entry(&id, vec![EntryChange::SetTags(tags)], now))?;
            }
        }
        "expires" => {
            want(2)?;
            let id = out.target(entry(vault, arg(0)?)?);
            let at = crate::dates::parse(arg(1)?)?;
            e(vault.edit_entry(&id, vec![EntryChange::SetExpiry(at)], now))?;
        }
        "set-otp" => {
            want(2)?;
            let id = out.target(entry(vault, arg(0)?)?);
            let setup = otpsetup::read(&unescape(arg(1)?))?;
            let settings = kpz_core::otp::parse_setup_link(setup.uri.as_str()).map_err(|e| e.to_string())?;
            vault
                .set_up_otp(kpz_core::OtpTarget::Entry(id), &settings, now)
                .map_err(|e| e.to_string())?;
        }
        "remove-otp" => {
            want(1)?;
            let id = out.target(entry(vault, arg(0)?)?);
            let changes = vault
                .entry(&id)
                .map(kpz_core::otp::removal_changes)
                .unwrap_or_default();
            if changes.is_empty() {
                return Err("the entry has no one-time code".into());
            }
            e(vault.edit_entry(&id, changes, now))?;
        }
        "duplicate-entry" => {
            want(1)?;
            let id = out.target(entry(vault, arg(0)?)?);
            let copy = vault.duplicate_entry(&id, now).map_err(|e| e.to_string())?;
            out.created("entry", copy);
        }
        "restore-history" | "delete-history" => {
            if n != 3 {
                want(2)?;
            }
            let id = out.target(entry(vault, arg(0)?)?);
            let index: usize = arg(1)?.parse().map_err(|_| "the index must be a number")?;
            let versions = vault.history_snapshots(&id).unwrap_or_default();
            let version = versions.get(index).ok_or("no such version")?;
            if let Some(time) = args.get(2)
                && version.modified.map(|t| t.to_rfc3339()).as_deref() != Some(*time)
            {
                return Err("the version has another time; list the history again".into());
            }
            e(if *cmd == "restore-history" {
                vault.restore_history(&id, index, now)
            } else {
                vault.delete_history(&id, index)
            })?;
        }
        "setting" => {
            want(2)?;
            let s = setting(vault, arg(0)?, &unescape(arg(1)?))?;
            e(vault.set_database_settings(&s, now))?;
        }
        "empty-recycle-bin" => {
            want(0)?;
            e(vault.empty_recycle_bin(now))?;
        }
        _ => return Err("unknown change".into()),
    }
    Ok(())
}

/// The settings with one of them changed, checked as the desktop apps check their form.
fn setting(vault: &Vault, name: &str, value: &str) -> Result<kpz_core::DatabaseSettings, String> {
    let current = dbsettings::Current {
        settings: vault.database_settings().into(),
        kdf: (&vault.header().kdf).into(),
        cipher: vault.header().cipher.into(),
    };
    let kdf = dbsettings::kdf_text(&current.kdf);
    let items = u32::try_from(current.settings.history_max_items)
        .map(|n| n.to_string())
        .unwrap_or_default();
    let size = dbsettings::history_size_text(current.settings.history_max_size);
    let mut form = dbsettings::Fields {
        name: &current.settings.name,
        description: &current.settings.description,
        user_name: &current.settings.default_user_name,
        recycle_bin: current.settings.recycle_bin_enabled,
        history_items: &items,
        history_size_mib: &size,
        kdf: kdf.kind,
        memory_mib: &kdf.memory_mib,
        rounds: &kdf.rounds,
        lanes: &kdf.lanes,
        cipher: dbsettings::cipher_index(current.cipher),
    };
    match name {
        "name" => form.name = value,
        "description" => form.description = value,
        "default-user-name" => form.user_name = value,
        "recycle-bin" => form.recycle_bin = yes(value)?,
        "history-items" => form.history_items = value,
        "history-mib" => form.history_size_mib = value,
        _ => return Err("unknown setting".into()),
    }
    Ok(dbsettings::build(&current, &form)?.settings.into())
}

fn yes(text: &str) -> Result<bool, &'static str> {
    match text {
        "yes" => Ok(true),
        "no" => Ok(false),
        _ => Err("use yes or no"),
    }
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
