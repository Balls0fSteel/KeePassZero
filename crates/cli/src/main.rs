//! `kpz`: command-line tools and an optional Linux terminal interface.
//!
//! ```text
//! kpz info <file>                          format, cipher, KDF; counts when a key is given
//! kpz ls   <file> [--all]                  groups and entries (no secrets)
//! kpz show <file> <entry> [--reveal]       one entry; secrets only with --reveal
//! kpz history <file> <entry> [--index n]   the entry's older versions
//! kpz save-attachment <file> <entry> <name> <new-file>   one attachment, NOT encrypted
//! kpz create <file> [--kdf ..] [--cipher ..] [--script]   new database
//! kpz edit   <file>                        apply a change script from stdin
//! kpz merge  <file> <other-file>           merge the other file into this one
//! kpz passwd <file>                        change the credentials
//! kpz settings <file> [--kdf ..] [--cipher ..]   show the settings, change the encryption
//! kpz verify <file>                        open, save in memory, check it reads back
//! kpz search <file> <query> [--protected]  matching entries
//! kpz totp   <file> <entry> [--at <unix>]  the entry's one-time code
//! kpz report <file>                        weak, reused and expired passwords
//! kpz import <file> <export>               add entries from another program's export
//! kpz export <file> <new.csv>              all entries as CSV, NOT encrypted
//! kpz generate [--length n | --words n] ...   a new password
//! kpz strength                             estimate a password read from stdin
//! ```
//!
//! Writing commands save through `kpz-store` (verified, atomic, optional `--backups`).
//!
//! Credentials: the password is read from a prompt without echo, or from the first line of
//! stdin with `--password-stdin`. It is never taken from an argument. `--key-file <path>`
//! adds a key file; `--no-password` opens with the key file alone. `info` reads only the
//! header unless `--key-file` or `--password-stdin` asks it to open the database.

#![forbid(unsafe_code)]
#![allow(clippy::print_stdout, clippy::print_stderr)]

/// As the standard macros, which panic when the reader went away (`kpz ls | head`), also
/// after a save that worked.
macro_rules! println {
    ($($arg:tt)*) => { $crate::say(format_args!($($arg)*)) };
}
macro_rules! eprintln {
    ($($arg:tt)*) => {{
        use std::io::Write as _;
        let _ = writeln!(std::io::stderr(), $($arg)*);
    }};
}

mod commands;
mod dates;
mod script;
mod services;
#[cfg(all(feature = "tui", target_os = "linux"))]
mod tui;
mod write;

#[cfg(not(all(feature = "tui", target_os = "linux")))]
use rpassword::prompt_password;
#[cfg(all(feature = "tui", target_os = "linux"))]
use tui::prompt_password;

use std::ffi::OsString;
use std::io::BufRead;
use std::path::PathBuf;
use std::process::ExitCode;
use std::sync::atomic::{AtomicBool, Ordering};

use kpz_hwkey::SoftwareKey;
use kpz_kdbx::CompositeKey;
use zeroize::Zeroizing;

const USAGE: &str = "usage:
  kpz info <file> [credentials]
  kpz ls   <file> [--all] [credentials]
  kpz show <file> <entry-uuid-or-path> [--reveal] [--resolve] [credentials]
               --resolve follows field references; with --reveal it shows the values
  kpz history <file> <entry> [--index n] [--reveal] [credentials]
               the versions with their index, or one version
  kpz save-attachment <file> <entry> <name> <new-file> [credentials]   NOT encrypted
  kpz create <file> [new credentials] [--kdf SPEC] [--cipher NAME] [--script]
  kpz edit   <file> [credentials] [save options]      change script on stdin
  kpz merge  <file> <other-file> [credentials] [save options]
  kpz passwd <file> [credentials] [new credentials] [save options]
  kpz settings <file> [--kdf SPEC] [--cipher NAME] [credentials] [save options]
               shows the settings; the options change the encryption
  kpz verify <file> [credentials]
  kpz search <file> <query> [--protected] [credentials]   (`--` before a query starting with -)
  kpz totp   <file> <entry> [--at <unix seconds>] [credentials]
  kpz report <file> [credentials]
  kpz import <file> <export-file> [--duplicates] [credentials] [save options]
               CSV, Bitwarden JSON or 1Password 1PUX
  kpz export <file> <new-file.csv> [credentials]          NOT encrypted
  kpz generate [--length n] [--no-lower] [--no-upper] [--no-digits] [--no-symbols]
               [--no-lookalikes] [--each-class] | --words n [--separator s]
  kpz strength                 reads one password line from stdin

credentials:
  (default)          prompt for the password
  --password-stdin   read the password from the first line of stdin
  --key-file <path>  add a key file
  --no-password      no password part (key file only)

new credentials (create, passwd):
  (default)              prompt twice; with --password-stdin the next stdin line
  --new-key-file <path>  add an existing key file
  --create-key-file <path>  make a new key file there and add it; replaces nothing
  --new-no-password      no password part

save options:
  --backups <dir>    keep rolling backups of the replaced file there
  --keep <n>         how many backups (custom folder default 3)
  --upgrade          allow saving a KDBX 3.1 database as KDBX 4.1

create, settings:
  --kdf argon2id:<MiB>:<iterations>:<lanes> | aes:<rounds>
  --cipher chacha20 | aes | twofish
  --script           create: read a change script from stdin after the password

change script (edit, create --script): one change per line, separated by tabs;
values may hold \\t \\n \\r \\\\ escapes. An entry is a UUID, a path or a unique title.
  add-group <parent> <name>          rename-group <group> <name>
  move-group <group> <group>         delete-group <group>
  add-entry <group> <title>          duplicate-entry <entry>
  move-entry <entry> <group>         delete-entry <entry>
  set <entry> <field> <value>        set-protected <entry> <field> <value>
  remove-field <entry> <field>       tags <entry> <tags separated by ;>
  favorite <entry> yes|no            expires <entry> <YYYY-MM-DD[ HH:MM[:SS]] UTC, or empty>
  attach <entry> <name> <file>       detach <entry> <name>
  set-otp <entry> <link or key>      remove-otp <entry>
  restore-history <entry> <index> [<time>]
  delete-history <entry> <index> [<time>]
  setting <name> <value>             name, description, default-user-name,
                                     recycle-bin yes|no, history-items, history-mib
  empty-recycle-bin";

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
    /// `show`: follow field references.
    pub resolve: bool,
    /// `history`: one version.
    pub index: Option<u32>,
    /// `save-attachment`: its name.
    pub name: Option<String>,
    pub password_stdin: bool,
    pub no_password: bool,
    pub key_file: Option<PathBuf>,
    /// `merge`: the other database. `import`: the file to read. `export` and
    /// `save-attachment`: the file to make.
    pub other: Option<PathBuf>,
    pub new_key_file: Option<PathBuf>,
    pub create_key_file: Option<PathBuf>,
    pub new_no_password: bool,
    pub backups: Option<PathBuf>,
    pub keep: Option<usize>,
    pub upgrade: bool,
    /// Test-only: use the software fake as the hardware key (secret from the environment).
    pub hwkey_fake: bool,
    pub kdf: Option<String>,
    pub cipher: Option<String>,
    pub script: bool,
    /// `search`: also match protected values.
    pub protected: bool,
    /// `import`: also add entries the database already has.
    pub duplicates: bool,
    /// `totp`: the time instead of the clock.
    pub at: Option<i64>,
    /// `generate`.
    pub length: Option<u32>,
    pub words: Option<u32>,
    pub separator: Option<String>,
    pub no_lower: bool,
    pub no_upper: bool,
    pub no_digits: bool,
    pub no_symbols: bool,
    pub no_lookalikes: bool,
    pub each_class: bool,
}

enum Parsed {
    Run(Box<Args>),
    Help,
    /// A fixed message: arguments are never echoed (one may be a password typed by mistake).
    Usage(&'static str),
}

fn parse_args(raw: impl IntoIterator<Item = OsString>) -> Parsed {
    match parse_inner(raw) {
        Ok(Some(args)) => Parsed::Run(Box::new(args)),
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
    let number = |v: Option<OsString>, msg: &'static str| -> Result<u32, &'static str> {
        v.and_then(|s| s.into_string().ok())
            .and_then(|s| s.parse().ok())
            .ok_or(msg)
    };
    while let Some(a) = it.next() {
        if a == "--" {
            positional.extend(it.by_ref());
            break;
        }
        // Paths may be any bytes; options are ASCII.
        let Some(text) = a.to_str() else {
            positional.push(a);
            continue;
        };
        match text {
            "--all" => args.all = true,
            "--reveal" => args.reveal = true,
            "--resolve" => args.resolve = true,
            "--index" => args.index = Some(number(it.next(), "--index needs a number")?),
            "--password-stdin" => args.password_stdin = true,
            "--no-password" => args.no_password = true,
            "--key-file" => args.key_file = Some(PathBuf::from(it.next().ok_or("--key-file needs a path")?)),
            "--new-key-file" => {
                args.new_key_file = Some(PathBuf::from(it.next().ok_or("--new-key-file needs a path")?));
            }
            "--create-key-file" => {
                args.create_key_file =
                    Some(PathBuf::from(it.next().ok_or("--create-key-file needs a path")?));
            }
            "--new-no-password" => args.new_no_password = true,
            "--backups" => args.backups = Some(PathBuf::from(it.next().ok_or("--backups needs a folder")?)),
            "--keep" => {
                let n = it.next().ok_or("--keep needs a number")?;
                args.keep = Some(
                    n.to_str()
                        .and_then(|s| s.parse().ok())
                        .ok_or("--keep needs a number")?,
                );
            }
            "--upgrade" => args.upgrade = true,
            #[cfg(not(all(feature = "tui", target_os = "linux")))]
            "--hwkey-fake" => args.hwkey_fake = true,
            "--script" => args.script = true,
            "--kdf" => {
                args.kdf = Some(
                    it.next()
                        .and_then(|s| s.into_string().ok())
                        .ok_or("--kdf needs a value")?,
                )
            }
            "--cipher" => {
                args.cipher = Some(
                    it.next()
                        .and_then(|s| s.into_string().ok())
                        .ok_or("--cipher needs a value")?,
                );
            }
            "--duplicates" => args.duplicates = true,
            "--protected" => args.protected = true,
            "--at" => {
                args.at = Some(
                    it.next()
                        .and_then(|s| s.into_string().ok())
                        .and_then(|s| s.parse().ok())
                        .ok_or("--at needs unix seconds")?,
                );
            }
            "--length" => args.length = Some(number(it.next(), "--length needs a number")?),
            "--words" => args.words = Some(number(it.next(), "--words needs a number")?),
            "--separator" => {
                args.separator = Some(
                    it.next()
                        .and_then(|s| s.into_string().ok())
                        .ok_or("--separator needs a value")?,
                );
            }
            "--no-lower" => args.no_lower = true,
            "--no-upper" => args.no_upper = true,
            "--no-digits" => args.no_digits = true,
            "--no-symbols" => args.no_symbols = true,
            "--no-lookalikes" => args.no_lookalikes = true,
            "--each-class" => args.each_class = true,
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
    if matches!(args.command.as_str(), "generate" | "strength") {
        if pos.next().is_some() {
            return Err("too many arguments");
        }
        return Ok(Some(args));
    }
    args.file = PathBuf::from(pos.next().ok_or("missing file")?);
    if matches!(args.command.as_str(), "merge" | "import" | "export") {
        args.other = Some(PathBuf::from(
            pos.next().ok_or("merge, import and export need the other file")?,
        ));
    } else {
        args.target = match pos.next() {
            Some(t) => Some(t.into_string().map_err(|_| "the entry must be valid UTF-8")?),
            None => None,
        };
    }
    if args.command == "save-attachment" {
        let name = pos
            .next()
            .ok_or("save-attachment needs an entry, a name and a new file")?;
        args.name = Some(name.into_string().map_err(|_| "the name must be valid UTF-8")?);
        args.other = Some(PathBuf::from(
            pos.next()
                .ok_or("save-attachment needs an entry, a name and a new file")?,
        ));
    }
    if pos.next().is_some() {
        return Err("too many arguments");
    }
    match args.command.as_str() {
        "info" | "ls" if args.target.is_some() => return Err("too many arguments"),
        "info" | "ls" => {}
        "show" if args.target.is_none() => return Err("show needs an entry"),
        "history" if args.target.is_none() => return Err("history needs an entry"),
        "show" | "history" | "save-attachment" => {}
        "search" | "totp" if args.target.is_none() => return Err("search and totp need a query or an entry"),
        "search" | "totp" => {}
        "create" | "edit" | "passwd" | "settings" | "verify" | "report" if args.target.is_some() => {
            return Err("too many arguments");
        }
        "create" | "edit" | "passwd" | "settings" | "verify" | "merge" | "report" | "import" | "export" => {}
        _ => return Err("unknown command"),
    }
    // The Linux terminal build keeps backups without being asked.
    #[cfg(not(all(feature = "tui", target_os = "linux")))]
    if args.keep.is_some() && args.backups.is_none() {
        return Err("--keep needs --backups");
    }
    if args.no_password && args.password_stdin {
        return Err("--no-password and --password-stdin exclude each other");
    }
    if args.no_password && args.key_file.is_none() && !args.hwkey_fake && args.command != "create" {
        return Err("--no-password needs --key-file");
    }
    if args.new_key_file.is_some() && args.create_key_file.is_some() {
        return Err("--new-key-file and --create-key-file exclude each other");
    }
    if args.new_no_password
        && args.new_key_file.is_none()
        && args.create_key_file.is_none()
        && !args.hwkey_fake
    {
        return Err("--new-no-password needs --new-key-file or --create-key-file");
    }
    if args.command == "create" && (args.no_password || args.key_file.is_some()) {
        return Err("create takes new credentials (--new-key-file, --new-no-password)");
    }
    Ok(Some(args))
}

/// Gather credentials as the arguments ask. Key-file paths and contents never reach output.
pub(crate) fn credentials(args: &Args) -> Result<CompositeKey, String> {
    let mut key = CompositeKey::new();
    if !args.no_password {
        let password: Zeroizing<String> = if args.password_stdin {
            let mut line = Zeroizing::new(String::with_capacity(1024));
            let n = std::io::stdin()
                .lock()
                .read_line(&mut line)
                .map_err(|_| "cannot read the password from stdin")?;
            // End of input is not an empty password (that would open or create a file
            // with none by accident); an empty line is.
            if n == 0 {
                return Err("no password on stdin".into());
            }
            let trimmed = line.strip_suffix('\n').unwrap_or(&line);
            let trimmed = trimmed.strip_suffix('\r').unwrap_or(trimmed);
            Zeroizing::new(trimmed.to_owned())
        } else {
            Zeroizing::new(prompt_password("Password: ").map_err(|_| "cannot read the password")?)
        };
        key = key.with_password(password.as_bytes());
    }
    if let Some(path) = &args.key_file {
        let bytes = Zeroizing::new(bounded(path, KEY_LIMIT).map_err(|_| "cannot read the key file")?);
        key = key.with_key_file(&bytes).map_err(|e| e.to_string())?;
    }
    Ok(key)
}

/// The test-only fake hardware key, when `--hwkey-fake` asks for it. Its secret is read
/// (hex) from `KPZ_TEST_HWKEY_FAKE_SECRET`; without the variable the fake is "not plugged
/// in". There is no real transport in the CLI yet (D15: the Mac app brings it).
#[cfg(all(feature = "tui", target_os = "linux"))]
pub(crate) fn hw_device(_: &Args) -> Result<Option<SoftwareKey>, String> {
    Ok(None)
}

#[cfg(not(all(feature = "tui", target_os = "linux")))]
pub(crate) fn hw_device(args: &Args) -> Result<Option<SoftwareKey>, String> {
    if !args.hwkey_fake {
        return Ok(None);
    }
    let Some(hex) = std::env::var_os("KPZ_TEST_HWKEY_FAKE_SECRET") else {
        return Ok(Some(SoftwareKey::absent()));
    };
    let hex = Zeroizing::new(hex.to_string_lossy().into_owned());
    let h = hex.trim().as_bytes();
    if h.is_empty() || !h.len().is_multiple_of(2) || !h.iter().all(u8::is_ascii_hexdigit) {
        return Err("KPZ_TEST_HWKEY_FAKE_SECRET is not hex".into());
    }
    let mut secret = Zeroizing::new(Vec::with_capacity(h.len() / 2));
    for pair in h.as_chunks::<2>().0 {
        let byte = std::str::from_utf8(pair)
            .ok()
            .and_then(|p| u8::from_str_radix(p, 16).ok())
            .ok_or("KPZ_TEST_HWKEY_FAKE_SECRET is not hex")?;
        secret.push(byte);
    }
    Ok(Some(SoftwareKey::new(&secret)))
}

/// The key that opens `bytes`: `base`, plus the device's response to the file's KDF seed
/// when a hardware key is in use.
pub(crate) fn read_key(
    base: &CompositeKey,
    hw: Option<&SoftwareKey>,
    bytes: &[u8],
) -> Result<CompositeKey, String> {
    #[cfg(all(feature = "tui", target_os = "linux"))]
    if kpz_ffi::kdf_cost_slice(bytes).is_ok_and(|c| c.unusual) {
        return Err("key derivation exceeds the terminal limits".into());
    }
    match hw {
        None => Ok(base.clone()),
        Some(dev) => kpz_hwkey::unlock_key(base, bytes, dev).map_err(|e| e.to_string()),
    }
}

/// Set for a command that changes a file.
static SAVED: AtomicBool = AtomicBool::new(false);
/// Set when standard output could not take a line, for another reason than a closed pipe.
static OUTPUT_FAILED: AtomicBool = AtomicBool::new(false);

fn say(line: std::fmt::Arguments<'_>) {
    use std::io::Write;
    if let Err(e) = writeln!(std::io::stdout(), "{line}")
        && e.kind() != std::io::ErrorKind::BrokenPipe
        && !OUTPUT_FAILED.swap(true, Ordering::Relaxed)
    {
        eprintln!("kpz: cannot write the output");
    }
}

fn usage() -> String {
    #[cfg(all(feature = "tui", target_os = "linux"))]
    return format!(
        "{USAGE}\n\n  kpz tui [file] [--key-file path]    interactive Linux editor\n  Existing databases get 10 local backups by default. --backups selects a custom folder."
    );
    #[cfg(not(all(feature = "tui", target_os = "linux")))]
    format!(
        "{USAGE}\n\n  --hwkey-fake       TEST ONLY: a software stand-in for a hardware key. Its secret
                     (hex) comes from the environment variable KPZ_TEST_HWKEY_FAKE_SECRET,
                     never from an argument; unset means no device is plugged in."
    )
}

const DB_LIMIT: u64 = 512 << 20;
const KEY_LIMIT: u64 = 16 << 20;

fn bounded(path: &std::path::Path, limit: u64) -> Result<Vec<u8>, &'static str> {
    if !path.is_file() {
        return Err("file unavailable");
    }
    kpz_store::load_bounded(path, limit)
        .map(|file| file.bytes)
        .map_err(|_| "file unavailable or too large")
}

fn main() -> ExitCode {
    if !kpz_ffi::harden_process() {
        return ExitCode::from(5);
    }
    #[cfg(target_os = "linux")]
    if !kpz_ffi::deny_memory_access() {
        return ExitCode::from(5);
    }
    let code = run();
    // A command that saved says so with its exit code, whatever became of its output.
    let saved = SAVED.load(Ordering::Relaxed);
    if OUTPUT_FAILED.load(Ordering::Relaxed) && !saved && code == ExitCode::SUCCESS {
        return ExitCode::from(5);
    }
    code
}

fn run() -> ExitCode {
    #[cfg(all(feature = "tui", target_os = "linux"))]
    {
        std::panic::set_hook(Box::new(|_| tui::restore_on_panic()));
        if std::env::args_os().nth(1).is_some_and(|v| v == "tui") {
            return tui::run(std::env::args_os().skip(2));
        }
    }
    let args = match parse_args(std::env::args_os().skip(1)) {
        Parsed::Run(a) => a,
        Parsed::Help => {
            println!("{}", usage());
            return ExitCode::SUCCESS;
        }
        Parsed::Usage(msg) => {
            eprintln!("kpz: {msg}");
            eprintln!("{}", usage());
            return ExitCode::from(1);
        }
    };
    if matches!(args.command.as_str(), "generate" | "strength") {
        return services::run_without_file(&args);
    }
    if matches!(
        args.command.as_str(),
        "create" | "edit" | "merge" | "passwd" | "settings" | "verify" | "import"
    ) {
        SAVED.store(args.command != "verify", Ordering::Relaxed);
        return write::run(&args);
    }
    // Paths are not echoed: a database path is private (AGENTS.md, rule 4).
    let bytes = match bounded(&args.file, DB_LIMIT) {
        Ok(b) => b,
        Err(_) => {
            eprintln!("kpz: cannot read the database file");
            return ExitCode::from(5);
        }
    };
    match args.command.as_str() {
        "search" | "totp" | "report" | "export" | "save-attachment" => services::run(&args, &bytes),
        _ => commands::run(&args, &bytes),
    }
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
            Parsed::Run(a) => *a,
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
        #[cfg(not(all(feature = "tui", target_os = "linux")))]
        assert_eq!(usage("edit db.kdbx --keep 2"), "--keep needs --backups");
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
