//! `keepasszero-updater`: looks for a new version of the installed Windows app, fetches it and
//! starts its setup program (D46). It is the only program of the Windows app that opens a
//! connection. The app starts it when the user asks for a check, or once a day if they allowed
//! that; nothing else does.
//!
//! - `check`: writes `newer <version>` or `current`.
//! - `download`: writes `progress <bytes> <all>` now and then, and `ready <version>`.
//! - `install <process>`: starts the setup program, which waits for that process (the app) to end,
//!   and writes `started`. If it cannot, the app is started again so that the user is not left
//!   without it.
//!
//! Every command can write `failed <word>` instead and then ends with 1; the words are those of
//! `Problem`. No path, address or system message is written.
#![cfg_attr(windows, windows_subsystem = "windows")]

#[cfg(windows)]
fn main() {
    use kpz_update::windows::{Problem, check, download, install, start_app};
    use std::io::Write;

    /// The app may be gone, so nobody has to be there to read.
    fn say(line: &str) {
        let mut out = std::io::stdout().lock();
        let _ = writeln!(out, "{line}").and_then(|()| out.flush());
    }

    std::panic::set_hook(Box::new(|_| {}));
    let mut args = std::env::args().skip(1);
    let result: Result<String, Problem> = match (args.next().as_deref(), args.next()) {
        (Some("check"), None) => check().map(|v| v.map_or("current".into(), |v| format!("newer {v}"))),
        (Some("download"), None) => {
            let mut last = u64::MAX;
            download(&mut |got, all| {
                let percent = got * 100 / all.max(1);
                if percent != last {
                    last = percent;
                    say(&format!("progress {got} {all}"));
                }
            })
            .map(|v| format!("ready {v}"))
        }
        (Some("install"), Some(app)) => {
            let result = app
                .parse()
                .map_err(|_| Problem::Start)
                .and_then(install)
                .map(|()| "started".to_owned());
            if result.is_err() {
                start_app();
            }
            result
        }
        _ => std::process::exit(2),
    };
    match result {
        Ok(line) => say(&line),
        Err(problem) => {
            say(&format!("failed {}", problem.word()));
            std::process::exit(1);
        }
    }
}

#[cfg(not(windows))]
fn main() {
    std::process::exit(1);
}
