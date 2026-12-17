//! The M3 commands: search, one-time codes, generator and strength estimate.

use std::io::BufRead;
use std::process::ExitCode;

use kpz_core::generator::{CharsetProfile, PassphraseProfile, Profile, generate};
use kpz_core::search::SearchOptions;
use kpz_core::strength::estimate;
use kpz_core::{Timestamp, Vault};
use zeroize::Zeroizing;

use crate::Args;
use crate::commands::{Esc, find, with_vault};

pub(crate) fn run(args: &Args, bytes: &[u8]) -> ExitCode {
    let target = args.target.as_deref().unwrap_or("");
    match args.command.as_str() {
        "search" => with_vault(args, bytes, |v| search(v, target, args.protected)),
        "totp" => with_vault(args, bytes, |v| totp(v, target, args.at)),
        _ => ExitCode::from(1),
    }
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
    for id in vault.search(query, &options) {
        let Some(item) = vault.entries(false).into_iter().find(|i| i.entry.id() == id) else {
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
    match std::io::stdin().lock().read_line(&mut line) {
        Ok(0) | Err(_) => {
            eprintln!("kpz: no password on stdin");
            return ExitCode::from(5);
        }
        Ok(_) => {}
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
