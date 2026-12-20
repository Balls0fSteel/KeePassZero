//! Password prompts for CLI mode. The terminal must be silent *before*
//! displaying the prompt, even for an instant paste or a scripted PTY.
//! Keep stdout available for results and stdin available for edit scripts.
use super::{Input, ctrl};
use crossterm::{
    event::{self, Event, KeyCode, KeyEventKind},
    terminal,
};
use signal_hook::{consts::signal::*, flag};
use std::io::{self, Write};
use std::sync::{
    Arc, OnceLock,
    atomic::{AtomicBool, Ordering},
};
use std::time::Duration;
use zeroize::Zeroizing;

struct Signals {
    normal: Arc<AtomicBool>,
    cancel: Arc<AtomicBool>,
}
impl Signals {
    fn install() -> io::Result<Self> {
        let normal = Arc::new(AtomicBool::new(true));
        let cancel = Arc::new(AtomicBool::new(false));
        for sig in [SIGINT, SIGTERM, SIGHUP, SIGQUIT, SIGTSTP] {
            flag::register_conditional_default(sig, normal.clone())?;
            flag::register(sig, cancel.clone())?;
        }
        Ok(Self { normal, cancel })
    }
}
struct Prompt(&'static Signals);
impl Drop for Prompt {
    fn drop(&mut self) {
        let _ = terminal::disable_raw_mode();
        self.0.normal.store(true, Ordering::SeqCst);
    }
}

pub(crate) fn prompt_password(label: &str) -> io::Result<String> {
    static SIGNALS: OnceLock<Option<Signals>> = OnceLock::new();
    let signals = SIGNALS
        .get_or_init(|| Signals::install().ok())
        .as_ref()
        .ok_or(io::ErrorKind::Unsupported)?;
    let mut tty = std::fs::OpenOptions::new().write(true).open("/dev/tty")?;
    signals.cancel.store(false, Ordering::SeqCst);
    signals.normal.store(false, Ordering::SeqCst);
    let _prompt = Prompt(signals);
    terminal::enable_raw_mode()?;
    tty.write_all(label.as_bytes())?;
    let mut input = Input::default();
    let result = loop {
        if signals.cancel.load(Ordering::SeqCst) {
            break Err(io::ErrorKind::Interrupted.into());
        }
        if !event::poll(Duration::from_millis(100))? {
            continue;
        }
        match event::read()? {
            Event::Key(k) if k.kind != KeyEventKind::Release => {
                if ctrl(k, 'c') || ctrl(k, 'z') || k.code == KeyCode::Esc {
                    break Err(io::ErrorKind::Interrupted.into());
                }
                if ctrl(k, 'd') && input.value.is_empty() {
                    break Err(io::ErrorKind::UnexpectedEof.into());
                }
                if k.code == KeyCode::Enter {
                    break Ok(std::mem::take(&mut *input.value));
                }
                if !input.key(k, false) {
                    break Err(io::ErrorKind::InvalidInput.into());
                }
            }
            Event::Paste(value) => {
                if !input.insert(&Zeroizing::new(value), false) {
                    break Err(io::ErrorKind::InvalidInput.into());
                }
            }
            _ => {}
        }
    };
    let _ = tty.write_all(b"\r\n");
    result
}
