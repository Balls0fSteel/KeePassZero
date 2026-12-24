//! The commands that only read a database. Output is for people and scripts: tab-separated where it lists.

use std::process::ExitCode;

use kpz_core::snapshot::EntrySnapshot;
use kpz_core::uuid::Uuid;
use kpz_core::{Entry, EntryItem, Vault};
use kpz_kdbx::header::Compression;

use crate::{Args, credentials, exit_code, hw_device, read_key};

pub(crate) fn run(args: &Args, bytes: &[u8]) -> ExitCode {
    match args.command.as_str() {
        "info" => info(args, bytes),
        "ls" => with_vault(args, bytes, |v| ls(v, args.all)),
        "show" => with_vault(args, bytes, |v| {
            show(v, args.target.as_deref().unwrap_or(""), args.reveal, args.resolve)
        }),
        "history" => with_vault(args, bytes, |v| {
            history(v, args.target.as_deref().unwrap_or(""), args.index, args.reveal)
        }),
        _ => ExitCode::from(1),
    }
}

fn open(args: &Args, bytes: &[u8]) -> Result<Vault, ExitCode> {
    let key = credentials(args).map_err(|msg| {
        eprintln!("kpz: {msg}");
        ExitCode::from(5)
    })?;
    let hw = hw_device(args).map_err(|msg| {
        eprintln!("kpz: {msg}");
        ExitCode::from(5)
    })?;
    let key = read_key(&key, hw.as_ref(), bytes).map_err(|msg| {
        eprintln!("kpz: {msg}");
        ExitCode::from(5)
    })?;
    Vault::open(bytes, &key).map_err(|e| {
        eprintln!("kpz: {e}");
        exit_code(&e)
    })
}

pub(crate) fn with_vault(args: &Args, bytes: &[u8], f: impl FnOnce(&Vault) -> ExitCode) -> ExitCode {
    match open(args, bytes) {
        Ok(v) => f(&v),
        Err(code) => code,
    }
}

fn compression_name(c: Compression) -> &'static str {
    match c {
        Compression::None => "none",
        Compression::Gzip => "gzip",
    }
}

/// Header facts without credentials; counts too when credentials were given non-interactively.
fn info(args: &Args, bytes: &[u8]) -> ExitCode {
    let header = match kpz_kdbx::read_header(bytes) {
        Ok(h) => h,
        Err(e) => {
            eprintln!("kpz: {e}");
            return exit_code(&e);
        }
    };
    println!("format\tKDBX {}", header.version);
    println!("cipher\t{}", header.cipher.name());
    println!("kdf\t{}", header.kdf.describe());
    println!("compression\t{}", compression_name(header.compression));
    if !(args.password_stdin || args.key_file.is_some() || args.hwkey_fake) {
        return ExitCode::SUCCESS;
    }
    let vault = match open(args, bytes) {
        Ok(v) => v,
        Err(code) => return code,
    };
    let c = vault.counts();
    println!("groups\t{}", c.groups);
    println!("entries\t{}", c.entries);
    println!("entries in recycle bin\t{}", c.entries_in_recycle_bin);
    println!("history entries\t{}", c.history_entries);
    println!("attachments\t{}", c.attachments);
    if c.damaged_attachments > 0 {
        println!("damaged attachments\t{}", c.damaged_attachments);
    }
    println!("binaries\t{}", c.binaries);
    println!("custom icons\t{}", c.custom_icons);
    println!("deleted objects\t{}", c.deleted_objects);
    if c.duplicate_uuids > 0 {
        println!("duplicate uuids\t{}", c.duplicate_uuids);
    }
    ExitCode::SUCCESS
}

/// `group <uuid> <path>` and `entry <uuid> <path> <title>` lines, depth first.
fn ls(vault: &Vault, all: bool) -> ExitCode {
    let entries = vault.entries(all);
    for g in vault.groups() {
        if g.in_recycle_bin && !all {
            continue;
        }
        let path = g.path.join("/");
        println!("group\t{}\t{}", g.group.id(), Esc::line(&path));
        for e in entries.iter().filter(|e| std::ptr::eq(e.group, g.group)) {
            let title = e.entry.field("Title").and_then(|f| f.plain()).unwrap_or("");
            println!(
                "entry\t{}\t{}\t{}",
                e.entry.id(),
                Esc::line(&path),
                Esc::line(title)
            );
        }
    }
    ExitCode::SUCCESS
}

/// Find an entry by 32-hex-digit UUID, by `Group/Sub/Title` with or without the root
/// group's name, or by a title alone. More than one match is an error, a duplicated UUID
/// included (KeePass files can hold one; it is reported, never repaired).
pub(crate) fn find<'v>(vault: &'v Vault, target: &str) -> Result<EntryItem<'v>, String> {
    let id = Uuid::from_hex(target);
    let mut matches: Vec<EntryItem<'v>> = vault
        .entries(true)
        .into_iter()
        .filter(|e| {
            if id.is_some_and(|id| e.entry.id() == id) {
                return true;
            }
            let title = e.entry.field("Title").and_then(|f| f.plain()).unwrap_or("");
            let full = format!("{}/{}", e.path.join("/"), title);
            let without_root = e.path.get(1..).map(|p| p.join("/")).unwrap_or_default();
            let short = if without_root.is_empty() {
                title.to_owned()
            } else {
                format!("{without_root}/{title}")
            };
            full == target || short == target || title == target
        })
        .collect();
    match matches.len() {
        1 => matches.pop().ok_or_else(|| "no such entry".to_owned()),
        0 => Err("no such entry".into()),
        n => Err(format!("{n} entries match (a title or a duplicated UUID)")),
    }
}

fn show(vault: &Vault, target: &str, reveal: bool, resolve: bool) -> ExitCode {
    let item = match find(vault, target) {
        Ok(item) => item,
        Err(msg) => {
            eprintln!("kpz: {msg}");
            return ExitCode::from(5);
        }
    };
    let snap = vault.snapshot_of(&item);
    print_entry(vault, item.entry, &snap, reveal, resolve);
    ExitCode::SUCCESS
}

/// `version\t<index>\t<modified>\t<title>\t<user name>` in stored order (oldest first in files
/// KeePass apps write), or one version as `show` prints an entry.
fn history(vault: &Vault, target: &str, index: Option<u32>, reveal: bool) -> ExitCode {
    let item = match find(vault, target) {
        Ok(item) => item,
        Err(msg) => {
            eprintln!("kpz: {msg}");
            return ExitCode::from(5);
        }
    };
    let snapshot = |entry| {
        vault.snapshot_of(&EntryItem {
            entry,
            path: item.path.clone(),
            ..item
        })
    };
    if let Some(index) = index {
        let Some(old) = item.entry.history().get(index as usize) else {
            eprintln!("kpz: no such version");
            return ExitCode::from(5);
        };
        print_entry(vault, old, &snapshot(old), reveal, false);
        return ExitCode::SUCCESS;
    }
    for (i, old) in item.entry.history().iter().enumerate() {
        let s = snapshot(old);
        println!(
            "version\t{i}\t{}\t{}\t{}",
            s.modified.map(|t| t.to_rfc3339()).unwrap_or_default(),
            Esc::line(s.title.as_deref().unwrap_or("")),
            Esc::line(s.user_name.as_deref().unwrap_or(""))
        );
    }
    ExitCode::SUCCESS
}

fn print_entry(vault: &Vault, entry: &Entry, s: &EntrySnapshot, reveal: bool, resolve: bool) {
    println!("uuid\t{}", s.uuid);
    println!("group\t{}", Esc::line(&s.group_path.join("/")));
    for f in &s.fields {
        let name = Esc::line(&f.name);
        // Protected in the file, or secret by its name (an unprotected password, a TOTP seed).
        let hidden = f.protected || f.sensitive;
        match (&f.value, hidden) {
            // What a reference leads to may be another entry's password.
            (Some(v), false) if resolve && kpz_core::refs::has_references(v) => {
                if reveal {
                    println!(
                        "field\t{name}\t{}",
                        Esc::text(vault.resolve_text(entry, v).as_str())
                    );
                } else {
                    println!("field\t{name}\t(reference; --reveal shows the value)");
                }
            }
            (Some(v), false) => println!("field\t{name}\t{}", Esc::text(v)),
            (_, true) if !f.has_value => println!("field\t{name}\t"),
            (_, true) if reveal => {
                // Printed straight from the zeroizing value: no plain copy is made.
                let mut secret = vault.reveal_in(entry, &f.name).unwrap_or_default();
                if resolve {
                    secret = vault.resolve_text(entry, secret.as_str());
                }
                println!("field\t{name}\t{}", Esc::text(secret.as_str()));
            }
            (_, true) => println!("field\t{name}\t(hidden; --reveal shows it)"),
            (None, false) => println!("field\t{name}\t"),
        }
    }
    for a in &s.attachments {
        let name = Esc::line(&a.name);
        match (a.size, a.damaged) {
            (_, true) => println!("attachment\t{name}\tdamaged reference"),
            (Some(n), false) => println!("attachment\t{name}\t{n} bytes"),
            (None, false) => println!("attachment\t{name}"),
        }
    }
    if !s.tags.is_empty() {
        println!("tags\t{}", Esc::line(&s.tags.join(", ")));
    }
    let time = |label: &str, t: &Option<kpz_core::time::Timestamp>| {
        if let Some(t) = t {
            println!("{label}\t{}", t.to_rfc3339());
        }
    };
    time("created", &s.created);
    time("modified", &s.modified);
    time("accessed", &s.accessed);
    time("expires", &s.expires_at);
    println!("history\t{}", s.history_count);
}

/// Database text written to the terminal. Tabs, line breaks and other control characters
/// would break the tab-separated records or drive the terminal, so they are escaped
/// (`\t`, `\r`, `\u{1b}`, ...), and a backslash is doubled. In a value (`text`), a line
/// break continues on the next line indented by two tabs, so notes stay readable.
pub(crate) struct Esc<'a> {
    s: &'a str,
    multiline: bool,
}

impl<'a> Esc<'a> {
    pub(crate) fn line(s: &'a str) -> Self {
        Esc { s, multiline: false }
    }
    fn text(s: &'a str) -> Self {
        Esc { s, multiline: true }
    }
}

impl std::fmt::Display for Esc<'_> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        use std::fmt::Write;
        for c in self.s.chars() {
            match c {
                '\n' if self.multiline => f.write_str("\n\t\t")?,
                '\\' => f.write_str("\\\\")?,
                '\t' => f.write_str("\\t")?,
                '\n' => f.write_str("\\n")?,
                '\r' => f.write_str("\\r")?,
                c if c.is_control() => write!(f, "\\u{{{:x}}}", u32::from(c))?,
                c => f.write_char(c)?,
            }
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::Esc;

    #[test]
    fn escapes_control_characters() {
        assert_eq!(
            Esc::line("a\tb\nc\\d\u{1b}[31m").to_string(),
            "a\\tb\\nc\\\\d\\u{1b}[31m"
        );
        assert_eq!(Esc::text("one\ntwo\r").to_string(), "one\n\t\ttwo\\r");
        assert_eq!(Esc::line("plain ünïcode").to_string(), "plain ünïcode");
    }
}
