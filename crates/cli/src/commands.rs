//! The three M1 commands. Output is for people and scripts: tab-separated where it lists.

use std::process::ExitCode;

use kpz_core::Vault;
use kpz_core::snapshot::EntrySnapshot;
use kpz_core::uuid::Uuid;
use kpz_kdbx::header::Compression;

use crate::{Args, credentials, exit_code};

pub(crate) fn run(args: &Args, bytes: &[u8]) -> ExitCode {
    match args.command.as_str() {
        "info" => info(args, bytes),
        "ls" => with_vault(args, bytes, |v| ls(v, args.all)),
        "show" => with_vault(args, bytes, |v| {
            show(v, args.target.as_deref().unwrap_or(""), args.reveal)
        }),
        _ => ExitCode::from(1),
    }
}

fn open(args: &Args, bytes: &[u8]) -> Result<Vault, ExitCode> {
    let key = credentials(args).map_err(|msg| {
        eprintln!("kpz: {msg}");
        ExitCode::from(5)
    })?;
    Vault::open(bytes, &key).map_err(|e| {
        eprintln!("kpz: {e}");
        exit_code(&e)
    })
}

fn with_vault(args: &Args, bytes: &[u8], f: impl FnOnce(&Vault) -> ExitCode) -> ExitCode {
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
    if !(args.password_stdin || args.key_file.is_some()) {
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
        println!("group\t{}\t{}", g.group.id(), path);
        for e in entries.iter().filter(|e| std::ptr::eq(e.group, g.group)) {
            let title = e.entry.field("Title").and_then(|f| f.plain()).unwrap_or("");
            println!("entry\t{}\t{}\t{}", e.entry.id(), path, title);
        }
    }
    ExitCode::SUCCESS
}

/// Find an entry by 32-hex-digit UUID, by `Group/Sub/Title` with or without the root
/// group's name, or by a title alone. More than one match is an error.
fn find(vault: &Vault, target: &str) -> Result<Uuid, String> {
    if let Some(id) = Uuid::from_hex(target)
        && vault.entry(&id).is_some()
    {
        return Ok(id);
    }
    let matches: Vec<Uuid> = vault
        .entries(true)
        .into_iter()
        .filter(|e| {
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
        .map(|e| e.entry.id())
        .collect();
    match matches.as_slice() {
        [one] => Ok(*one),
        [] => Err("no such entry".into()),
        many => Err(format!(
            "{} entries match; use the UUID from `kpz ls`",
            many.len()
        )),
    }
}

fn show(vault: &Vault, target: &str, reveal: bool) -> ExitCode {
    let id = match find(vault, target) {
        Ok(id) => id,
        Err(msg) => {
            eprintln!("kpz: {msg}");
            return ExitCode::from(5);
        }
    };
    let Some(snap) = vault.entry_snapshot(&id) else {
        eprintln!("kpz: no such entry");
        return ExitCode::from(5);
    };
    print_entry(vault, &snap, reveal);
    ExitCode::SUCCESS
}

fn print_entry(vault: &Vault, s: &EntrySnapshot, reveal: bool) {
    println!("uuid\t{}", s.uuid);
    println!("group\t{}", s.group_path.join("/"));
    for f in &s.fields {
        let shown = match (&f.value, f.protected) {
            (Some(v), false) => v.clone(),
            (_, true) if !f.has_value => String::new(),
            (_, true) if reveal => vault
                .reveal(&s.uuid, &f.name)
                .map(|v| v.as_str().to_owned())
                .unwrap_or_default(),
            (_, true) => "(protected; --reveal shows it)".to_owned(),
            (None, false) => String::new(),
        };
        // Multi-line values (notes) stay readable but keep one field per line start.
        println!("field\t{}\t{}", f.name, shown.replace('\n', "\n\t\t"));
    }
    for a in &s.attachments {
        match (a.size, a.damaged) {
            (_, true) => println!("attachment\t{}\tdamaged reference", a.name),
            (Some(n), false) => println!("attachment\t{}\t{n} bytes", a.name),
            (None, false) => println!("attachment\t{}", a.name),
        }
    }
    if !s.tags.is_empty() {
        println!("tags\t{}", s.tags.join(", "));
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
