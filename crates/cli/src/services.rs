//! The M3 commands: search, one-time codes, generator and strength estimate.

use std::collections::HashMap;
use std::io::{BufRead, IsTerminal, Write};
use std::path::Path;
use std::process::ExitCode;

use kpz_core::generator::{CharsetProfile, PassphraseProfile, Profile, generate};
use kpz_core::search::SearchOptions;
use kpz_core::strength::estimate;
use kpz_core::{Expiry, Timestamp, Vault};
use zeroize::Zeroizing;

use crate::Args;
use crate::commands::{Esc, find, with_vault};

pub(crate) fn run(args: &Args, bytes: &[u8]) -> ExitCode {
    let target = args.target.as_deref().unwrap_or("");
    match args.command.as_str() {
        "search" => with_vault(args, bytes, |v| search(v, target, args.protected)),
        "totp" => with_vault(args, bytes, |v| totp(v, target, args.at)),
        "report" => with_vault(args, bytes, report),
        "export" => with_vault(args, bytes, |v| export(v, args.other.as_deref())),
        "save-attachment" => with_vault(args, bytes, |v| {
            save_attachment(
                v,
                target,
                args.name.as_deref().unwrap_or(""),
                args.other.as_deref(),
            )
        }),
        _ => ExitCode::from(1),
    }
}

/// How early `report` mentions an expiry.
const SOON_DAYS: u32 = 30;

/// One line per finding: `<uuid>\t<problems>\t<group path>\t<title>`, weakest first, then
/// `checked\t<count>`. Entries that share a password carry the same `reused:<number>`.
fn report(vault: &Vault) -> ExitCode {
    let Ok(report) = vault.health(crate::write::now(), SOON_DAYS) else {
        eprintln!("kpz: cannot check the passwords");
        return ExitCode::from(5);
    };
    let all = vault.entries(false);
    let line = |id: &kpz_core::Uuid, what: &str| {
        if let Some(i) = all.iter().find(|i| i.entry.id() == *id) {
            let title = i.entry.plain("Title").unwrap_or("");
            println!(
                "{id}\t{what}\t{}\t{}",
                Esc::line(&i.path.join("/")),
                Esc::line(title)
            );
        }
    };
    for item in &report.items {
        let mut what = Vec::new();
        if item.weak.is_some() {
            what.push("weak".to_owned());
        }
        if let Some(g) = item.reuse_group {
            what.push(format!("reused:{}", g + 1));
        }
        match item.expiry {
            Some(Expiry::Expired) => what.push("expired".to_owned()),
            Some(Expiry::Soon) => what.push("expires-soon".to_owned()),
            None => {}
        }
        line(&item.entry, &what.join(","));
    }
    for id in &report.excluded {
        line(id, "not-checked");
    }
    println!("checked\t{}", report.checked);
    ExitCode::SUCCESS
}

/// Write every entry as CSV to a new file only this user can read.
fn export(vault: &Vault, path: Option<&Path>) -> ExitCode {
    let Some(path) = path else {
        return ExitCode::from(1);
    };
    write_plain(path, &vault.export_csv(), "export")
}

/// Write one attachment to a new file only this user can read.
fn save_attachment(vault: &Vault, target: &str, name: &str, path: Option<&Path>) -> ExitCode {
    let Some(path) = path else {
        return ExitCode::from(1);
    };
    let item = match find(vault, target) {
        Ok(item) => item,
        Err(msg) => {
            eprintln!("kpz: {msg}");
            return ExitCode::from(5);
        }
    };
    let Some(data) = vault.attachment_data_of(item.entry, name) else {
        eprintln!("kpz: the entry has no such attachment, or it is damaged");
        return ExitCode::from(5);
    };
    write_plain(path, data.as_bytes(), "save-attachment")
}

fn write_plain(path: &Path, bytes: &[u8], command: &str) -> ExitCode {
    let mut options = std::fs::OpenOptions::new();
    options.write(true).create_new(true);
    #[cfg(unix)]
    std::os::unix::fs::OpenOptionsExt::mode(&mut options, 0o600);
    let Ok(mut file) = options.open(path) else {
        eprintln!("kpz: cannot create the file ({command} does not overwrite)");
        return ExitCode::from(5);
    };
    if file.write_all(bytes).and_then(|()| file.sync_all()).is_err() {
        drop(file);
        // Half a list of passwords is of no use to anyone but a thief.
        let _ = std::fs::remove_file(path);
        eprintln!("kpz: cannot write the file");
        return ExitCode::from(5);
    }
    eprintln!("kpz: the file is NOT encrypted; delete it when you are done");
    ExitCode::SUCCESS
}

pub(crate) fn run_without_file(args: &Args) -> ExitCode {
    match args.command.as_str() {
        "generate" => generate_password(args),
        "strength" => strength(),
        _ => ExitCode::from(1),
    }
}

/// One line per match: `<uuid>\t<group path>\t<title>`, in document order.
fn search(vault: &Vault, query: &str, protected: bool) -> ExitCode {
    let options = SearchOptions {
        include_protected: protected,
        ..SearchOptions::default()
    };
    let mut items = HashMap::new();
    for item in vault.entries(false) {
        items.entry(item.entry.id()).or_insert(item);
    }
    for id in vault.search(query, &options) {
        let Some(item) = items.get(&id) else {
            continue;
        };
        let title = item.entry.plain("Title").unwrap_or("");
        println!("{id}\t{}\t{}", Esc::line(&item.path.join("/")), Esc::line(title));
    }
    ExitCode::SUCCESS
}

/// `code\t<code>` and `remaining\t<seconds>` (TOTP only).
fn totp(vault: &Vault, target: &str, at: Option<i64>) -> ExitCode {
    let item = match find(vault, target) {
        Ok(item) => item,
        Err(msg) => {
            eprintln!("kpz: {msg}");
            return ExitCode::from(5);
        }
    };
    let unix = at.unwrap_or_else(|| {
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |d| i64::try_from(d.as_secs()).unwrap_or(i64::MAX))
    });
    let Some(now) = Timestamp::from_unix(unix) else {
        eprintln!("kpz: the time is out of range");
        return ExitCode::from(1);
    };
    match vault.otp(&item.entry.id(), now) {
        Ok(Some(code)) => {
            println!("code\t{}", code.code.as_str());
            if code.period > 0 {
                println!("remaining\t{}", code.remaining);
            }
            ExitCode::SUCCESS
        }
        Ok(None) => {
            eprintln!("kpz: the entry has no one-time code");
            ExitCode::from(5)
        }
        Err(e) => {
            eprintln!("kpz: {e}");
            ExitCode::from(5)
        }
    }
}

fn generate_password(args: &Args) -> ExitCode {
    let profile = match args.words {
        Some(words) => Profile::Passphrase(PassphraseProfile {
            words,
            separator: args.separator.clone().unwrap_or_else(|| "-".to_owned()),
            capitalize: false,
            add_digit: false,
        }),
        None => Profile::Charset(CharsetProfile {
            length: args.length.unwrap_or(20),
            lower: !args.no_lower,
            upper: !args.no_upper,
            digits: !args.no_digits,
            symbols: !args.no_symbols,
            include: String::new(),
            exclude: String::new(),
            exclude_lookalikes: args.no_lookalikes,
            each_class: args.each_class,
        }),
    };
    match generate(&profile) {
        Ok(p) => {
            println!("{}", p.as_str());
            ExitCode::SUCCESS
        }
        Err(e) => {
            eprintln!("kpz: {e}");
            ExitCode::from(1)
        }
    }
}

/// Reads one line from stdin; prints `bits`, `rating` and `weaknesses`, never the password.
fn strength() -> ExitCode {
    let mut line = Zeroizing::new(String::with_capacity(1024));
    let read = if std::io::stdin().is_terminal() {
        crate::prompt_password("Password: ").map(|pw| *line = pw).is_ok()
    } else {
        std::io::stdin().lock().read_line(&mut line).is_ok_and(|n| n > 0)
    };
    if !read {
        eprintln!("kpz: no password on stdin");
        return ExitCode::from(5);
    }
    let pw = line.strip_suffix('\n').unwrap_or(&line);
    let pw = pw.strip_suffix('\r').unwrap_or(pw);
    let s = estimate(pw);
    println!("bits\t{:.1}", s.bits);
    println!("rating\t{:?}", s.rating);
    let w: Vec<String> = s.weaknesses.iter().map(|w| format!("{w:?}")).collect();
    println!("weaknesses\t{}", w.join(","));
    ExitCode::SUCCESS
}
