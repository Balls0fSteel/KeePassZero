//! `kpz`: headless tool for tests and interop checks.
//!
//! ```text
//! kpz info <file>                          format, cipher, KDF; counts when a key is given
//! kpz ls   <file> [--all]                  groups and entries (no secrets)
//! kpz show <file> <entry> [--reveal]       one entry; secrets only with --reveal
//! ```
//!
//! Credentials: the password is read from a prompt without echo, or from the first line of
//! stdin with `--password-stdin`. It is never taken from an argument. `--key-file <path>`
//! adds a key file; `--no-password` opens with the key file alone. `info` reads only the
//! header unless `--key-file` or `--password-stdin` asks it to open the database.

#![forbid(unsafe_code)]
#![allow(clippy::print_stdout, clippy::print_stderr)]

mod commands;

use std::io::BufRead;
use std::path::PathBuf;
use std::process::ExitCode;

use kpz_kdbx::CompositeKey;
use zeroize::Zeroizing;

const USAGE: &str = "usage:
  kpz info <file> [credentials]
  kpz ls   <file> [--all] [credentials]
  kpz show <file> <entry-uuid-or-path> [--reveal] [credentials]

credentials:
  (default)          prompt for the password
  --password-stdin   read the password from the first line of stdin
  --key-file <path>  add a key file
  --no-password      no password part (key file only)";

/// Exit codes: 0 ok, 1 usage, 2 wrong key, 3 damaged, 4 unsupported, 5 other error.
pub(crate) fn exit_code(err: &kpz_kdbx::Error) -> ExitCode {
    use kpz_kdbx::Error;
    ExitCode::from(match err {
        Error::WrongKey => 2,
        Error::Damaged(_) | Error::NotKdbx => 3,
        Error::Unsupported(_) | Error::LimitExceeded(_) => 4,
        _ => 5,
    })
}

#[derive(Debug, Default)]
pub(crate) struct Args {
    pub command: String,
    pub file: PathBuf,
    pub target: Option<String>,
    pub all: bool,
    pub reveal: bool,
    pub password_stdin: bool,
    pub no_password: bool,
    pub key_file: Option<PathBuf>,
}

fn parse_args(raw: impl IntoIterator<Item = String>) -> Result<Args, String> {
    let mut args = Args::default();
    let mut positional = Vec::new();
    let mut it = raw.into_iter();
    while let Some(a) = it.next() {
        match a.as_str() {
            "--all" => args.all = true,
            "--reveal" => args.reveal = true,
            "--password-stdin" => args.password_stdin = true,
            "--no-password" => args.no_password = true,
            "--key-file" => {
                args.key_file = Some(PathBuf::from(it.next().ok_or("--key-file needs a path")?));
            }
            "--password" | "-p" => {
                return Err("passwords are never taken from arguments; use the prompt or \
                            --password-stdin"
                    .into());
            }
            "-h" | "--help" => return Err(String::new()),
            s if s.starts_with('-') => return Err(format!("unknown option {s}")),
            _ => positional.push(a),
        }
    }
    let mut pos = positional.into_iter();
    args.command = pos.next().ok_or("missing command")?;
    args.file = PathBuf::from(pos.next().ok_or("missing file")?);
    args.target = pos.next();
    if pos.next().is_some() {
        return Err("too many arguments".into());
    }
    match args.command.as_str() {
        "info" | "ls" => {
            if args.target.is_some() {
                return Err("too many arguments".into());
            }
        }
        "show" => {
            if args.target.is_none() {
                return Err("show needs an entry".into());
            }
        }
        other => return Err(format!("unknown command {other}")),
    }
    if args.no_password && args.password_stdin {
        return Err("--no-password and --password-stdin exclude each other".into());
    }
    if args.no_password && args.key_file.is_none() {
        return Err("--no-password needs --key-file".into());
    }
    Ok(args)
}

/// Gather credentials as the arguments ask. Key-file paths and contents never reach output.
pub(crate) fn credentials(args: &Args) -> Result<CompositeKey, String> {
    let mut key = CompositeKey::new();
    if !args.no_password {
        let password: Zeroizing<String> = if args.password_stdin {
            let mut line = Zeroizing::new(String::new());
            std::io::stdin()
                .lock()
                .read_line(&mut line)
                .map_err(|_| "cannot read the password from stdin")?;
            let trimmed = line.strip_suffix('\n').unwrap_or(&line);
            let trimmed = trimmed.strip_suffix('\r').unwrap_or(trimmed);
            Zeroizing::new(trimmed.to_owned())
        } else {
            Zeroizing::new(rpassword::prompt_password("Password: ").map_err(|_| "cannot read the password")?)
        };
        key = key.with_password(password.as_bytes());
    }
    if let Some(path) = &args.key_file {
        let bytes = Zeroizing::new(std::fs::read(path).map_err(|_| "cannot read the key file")?);
        key = key.with_key_file(&bytes).map_err(|e| e.to_string())?;
    }
    Ok(key)
}

fn main() -> ExitCode {
    let args = match parse_args(std::env::args().skip(1)) {
        Ok(a) => a,
        Err(msg) => {
            if !msg.is_empty() {
                eprintln!("kpz: {msg}");
            }
            eprintln!("{USAGE}");
            return ExitCode::from(1);
        }
    };
    // Paths are not echoed: a database path is private (AGENTS.md, rule 4).
    let bytes = match std::fs::read(&args.file) {
        Ok(b) => b,
        Err(_) => {
            eprintln!("kpz: cannot read the database file");
            return ExitCode::from(5);
        }
    };
    commands::run(&args, &bytes)
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;

    fn p(s: &str) -> Result<Args, String> {
        parse_args(s.split_whitespace().map(String::from))
    }

    #[test]
    fn parses_commands() {
        let a = p("ls db.kdbx --all").unwrap();
        assert_eq!(a.command, "ls");
        assert!(a.all);
        let a = p("show db.kdbx Work/Mail --reveal --key-file k.keyx").unwrap();
        assert_eq!(a.target.as_deref(), Some("Work/Mail"));
        assert!(a.reveal);
        assert!(a.key_file.is_some());
    }

    #[test]
    fn rejects_password_arguments_and_bad_combinations() {
        assert!(p("info db.kdbx --password x").is_err());
        assert!(p("info db.kdbx -p x").is_err());
        assert!(p("info db.kdbx --no-password").is_err());
        assert!(p("show db.kdbx").is_err());
        assert!(p("ls db.kdbx extra").is_err());
        assert!(p("frob db.kdbx").is_err());
        assert!(p("info db.kdbx --no-password --password-stdin --key-file k").is_err());
    }
}
