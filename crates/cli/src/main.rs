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

use std::ffi::OsString;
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

/// Parsed arguments. No `Debug`: it would print paths and entry names.
#[derive(Default)]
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

enum Parsed {
    Run(Args),
    Help,
    /// A fixed message: arguments are never echoed (one may be a password typed by mistake).
    Usage(&'static str),
}

fn parse_args(raw: impl IntoIterator<Item = OsString>) -> Parsed {
    match parse_inner(raw) {
        Ok(Some(args)) => Parsed::Run(args),
        Ok(None) => Parsed::Help,
        Err(msg) => Parsed::Usage(msg),
    }
}

fn parse_inner(raw: impl IntoIterator<Item = OsString>) -> Result<Option<Args>, &'static str> {
    const NO_PASSWORD_ARGS: &str =
        "passwords are never taken from arguments; use the prompt or --password-stdin";
    let mut args = Args::default();
    let mut positional: Vec<OsString> = Vec::new();
    let mut it = raw.into_iter();
    while let Some(a) = it.next() {
        // Paths may be any bytes; options are ASCII.
        let Some(text) = a.to_str() else {
            positional.push(a);
            continue;
        };
        match text {
            "--all" => args.all = true,
            "--reveal" => args.reveal = true,
            "--password-stdin" => args.password_stdin = true,
            "--no-password" => args.no_password = true,
            "--key-file" => args.key_file = Some(PathBuf::from(it.next().ok_or("--key-file needs a path")?)),
            "-h" | "--help" => return Ok(None),
            t if t == "-p"
                || t.starts_with("--password")
                || (t.starts_with("-p") && !t.starts_with("--")) =>
            {
                return Err(NO_PASSWORD_ARGS);
            }
            t if t.starts_with('-') => return Err("unknown option"),
            _ => positional.push(a),
        }
    }
    let mut pos = positional.into_iter();
    args.command = pos
        .next()
        .ok_or("missing command")?
        .into_string()
        .map_err(|_| "unknown command")?;
    args.file = PathBuf::from(pos.next().ok_or("missing file")?);
    args.target = match pos.next() {
        Some(t) => Some(t.into_string().map_err(|_| "the entry must be valid UTF-8")?),
        None => None,
    };
    if pos.next().is_some() {
        return Err("too many arguments");
    }
    match args.command.as_str() {
        "info" | "ls" if args.target.is_some() => return Err("too many arguments"),
        "info" | "ls" => {}
        "show" if args.target.is_none() => return Err("show needs an entry"),
        "show" => {}
        _ => return Err("unknown command"),
    }
    if args.no_password && args.password_stdin {
        return Err("--no-password and --password-stdin exclude each other");
    }
    if args.no_password && args.key_file.is_none() {
        return Err("--no-password needs --key-file");
    }
    Ok(Some(args))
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
    let args = match parse_args(std::env::args_os().skip(1)) {
        Parsed::Run(a) => a,
        Parsed::Help => {
            println!("{USAGE}");
            return ExitCode::SUCCESS;
        }
        Parsed::Usage(msg) => {
            eprintln!("kpz: {msg}");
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
#[allow(clippy::unwrap_used, clippy::panic)]
mod tests {
    use super::*;

    fn p(s: &str) -> Parsed {
        parse_args(s.split_whitespace().map(OsString::from))
    }

    fn run(s: &str) -> Args {
        match p(s) {
            Parsed::Run(a) => a,
            _ => panic!("expected a run"),
        }
    }

    fn usage(s: &str) -> &'static str {
        match p(s) {
            Parsed::Usage(m) => m,
            _ => panic!("expected a usage error"),
        }
    }

    #[test]
    fn parses_commands() {
        let a = run("ls db.kdbx --all");
        assert_eq!(a.command, "ls");
        assert!(a.all);
        let a = run("show db.kdbx Work/Mail --reveal --key-file k.keyx");
        assert_eq!(a.target.as_deref(), Some("Work/Mail"));
        assert!(a.reveal);
        assert!(a.key_file.is_some());
        assert!(matches!(p("--help"), Parsed::Help));
    }

    #[test]
    fn rejects_password_arguments_and_bad_combinations() {
        for s in [
            "info db.kdbx --password x",
            "info db.kdbx -p x",
            "info db.kdbx --password=hunter2",
            "info db.kdbx -phunter2",
        ] {
            assert!(usage(s).contains("never taken from arguments"));
        }
        assert!(p("info db.kdbx --no-password").is_usage());
        assert!(p("show db.kdbx").is_usage());
        assert!(p("ls db.kdbx extra").is_usage());
        assert!(p("frob db.kdbx").is_usage());
        assert!(p("info db.kdbx --no-password --password-stdin --key-file k").is_usage());
    }

    #[test]
    fn usage_errors_never_echo_arguments() {
        for s in [
            "frob-secret db.kdbx",
            "info db.kdbx --frob-secret",
            "ls db.kdbx a-secret",
        ] {
            assert!(!usage(s).contains("secret"));
        }
    }

    #[cfg(unix)]
    #[test]
    fn non_unicode_paths_are_accepted() {
        use std::os::unix::ffi::OsStringExt;
        let raw = vec![OsString::from("ls"), OsString::from_vec(vec![b'd', 0xFF, b'b'])];
        assert!(matches!(parse_args(raw), Parsed::Run(_)));
    }

    impl Parsed {
        fn is_usage(&self) -> bool {
            matches!(self, Parsed::Usage(_))
        }
    }
}
