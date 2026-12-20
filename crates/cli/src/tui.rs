//! Interactive client. Only the event loop owns terminal state. Workers never
//! write output, and a late unlock or save cannot bring a locked session back.
mod input;
mod prompt;
pub(super) use prompt::prompt_password;
mod view;

use crossterm::{
    cursor::{Hide, Show},
    event::{
        self, DisableBracketedPaste, EnableBracketedPaste, Event, KeyCode, KeyEvent, KeyEventKind,
        KeyModifiers,
    },
    execute,
    terminal::{self, Clear, ClearType, EnterAlternateScreen, LeaveAlternateScreen},
};
use input::{Form, Input};
use kpz_ffi::{CancelToken, SecretBytes};
use kpz_linux::{
    reader::{Reader, matches},
    saving::{self, Change, CopyInfo, Failure, Saved, Target, Write},
};
use signal_hook::{consts::signal::*, flag};
use std::io::{self, IsTerminal};
use std::path::PathBuf;
use std::process::ExitCode;
use std::sync::{
    Arc,
    atomic::{AtomicBool, Ordering},
};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};
use zeroize::Zeroizing;

const IDLE: Duration = Duration::from_secs(300);
const REVEAL: Duration = Duration::from_secs(10);
const HELP: &str = "Usage: kpz-static tui [file] [--key-file path]\nLeave out the file to choose it interactively. Passwords are entered only in the terminal.";

pub fn run(args: impl Iterator<Item = std::ffi::OsString>) -> ExitCode {
    let mut args = args.peekable();
    let mut path = None;
    let mut key = None;
    let mut options = true;
    while let Some(arg) = args.next() {
        if options && (arg == "--help" || arg == "-h") {
            println!("{HELP}");
            return ExitCode::SUCCESS;
        }
        if options && arg == "--" {
            options = false;
            continue;
        }
        if options && arg == "--key-file" && key.is_none() {
            if let Some(value) = args.next() {
                key = Some(value);
                continue;
            }
        } else if path.is_none() && !(options && arg.as_encoded_bytes().starts_with(b"-")) {
            path = Some(arg);
            continue;
        }
        eprintln!("{HELP}");
        return ExitCode::from(1);
    }
    if !io::stdin().is_terminal() || !io::stdout().is_terminal() {
        eprintln!("kpz: tui requires terminal input and output");
        return ExitCode::from(1);
    }
    let Some(root) = saving::recovery_root() else {
        eprintln!("kpz: set an absolute HOME or XDG_STATE_HOME");
        return ExitCode::from(5);
    };
    let (Ok(path), Ok(key)) = (
        path.unwrap_or_default().into_string(),
        key.unwrap_or_default().into_string(),
    ) else {
        eprintln!("kpz: interactive paths must be UTF-8");
        return ExitCode::from(1);
    };
    let mut app = App::new(root, &path, &key);
    let result = interact(&mut app);
    app.lock();
    app.finish();
    if result.is_err() {
        eprintln!("kpz: terminal unavailable");
        return ExitCode::from(5);
    }
    if app.failed {
        eprintln!("kpz: could not confirm save or draft. Check Recover.");
        return ExitCode::from(5);
    }
    ExitCode::SUCCESS
}

static RAW: AtomicBool = AtomicBool::new(false);
struct Terminal;
impl Terminal {
    fn enter() -> io::Result<Self> {
        terminal::enable_raw_mode()?;
        RAW.store(true, Ordering::SeqCst);
        let guard = Self;
        execute!(
            io::stdout(),
            EnterAlternateScreen,
            Hide,
            EnableBracketedPaste,
            Clear(ClearType::All)
        )?;
        Ok(guard)
    }
}
pub fn restore_on_panic() {
    if RAW.swap(false, Ordering::SeqCst) {
        let _ = execute!(
            io::stdout(),
            Clear(ClearType::All),
            DisableBracketedPaste,
            Show,
            LeaveAlternateScreen
        );
    }
    let _ = terminal::disable_raw_mode();
}
impl Drop for Terminal {
    fn drop(&mut self) {
        restore_on_panic();
    }
}

fn interact(app: &mut App) -> io::Result<()> {
    let stop = Arc::new(AtomicBool::new(false));
    let suspend = Arc::new(AtomicBool::new(false));
    for sig in [SIGTERM, SIGHUP, SIGINT, SIGQUIT] {
        flag::register(sig, stop.clone())?;
    }
    flag::register(SIGTSTP, suspend.clone())?;
    let mut terminal = Terminal::enter()?;
    let mut dirty = true;
    let mut too_small = false;
    let mut frame = Instant::now();
    loop {
        if stop.load(Ordering::Relaxed) {
            break;
        }
        if suspend.swap(false, Ordering::Relaxed) {
            drop(terminal);
            app.lock();
            app.finish();
            signal_hook::low_level::raise(SIGSTOP)?;
            terminal = Terminal::enter()?;
            dirty = true;
        }
        if app.last.elapsed() >= IDLE {
            app.lock();
            app.message = "Locked after inactivity";
            dirty = true;
        }
        if app.job.as_ref().is_some_and(|job| job.is_finished()) {
            app.finish();
            dirty = true;
        }
        dirty |= app.poll_sync();
        if app.reveal.is_some_and(|(_, at)| at.elapsed() >= REVEAL) {
            app.reveal = None;
            dirty = true;
        }
        if dirty || (app.reveal.is_some() && frame.elapsed() >= Duration::from_secs(1)) {
            let size = terminal::window_size()?;
            too_small = size.columns < 28 || size.rows < 9;
            if too_small {
                app.reveal = None;
            }
            let frame_bytes = view::draw(app, usize::from(size.columns), usize::from(size.rows));
            let mut out = io::stdout().lock();
            use std::io::Write as _;
            out.write_all(frame_bytes.as_bytes())?;
            out.flush()?;
            dirty = false;
            frame = Instant::now();
        }
        if !event::poll(Duration::from_millis(100))? {
            continue;
        }
        match event::read()? {
            Event::Key(key) if key.kind != KeyEventKind::Release => {
                if ctrl(key, 'c') {
                    break;
                }
                if ctrl(key, 'z') {
                    suspend.store(true, Ordering::Relaxed);
                    continue;
                }
                // Never accept a hidden confirmation or change a hidden form.
                if too_small && !ctrl(key, 'l') {
                    continue;
                }
                if app.key(key) {
                    break;
                }
                app.last = Instant::now();
            }
            Event::Paste(paste) => {
                let text = Zeroizing::new(paste);
                if too_small {
                    continue;
                }
                app.message = "";
                app.reveal = None;
                app.input(None, Some(&text));
                app.last = Instant::now();
            }
            Event::Resize(..) => {}
            _ => continue,
        }
        dirty = true;
    }
    Ok(())
}

fn ctrl(k: KeyEvent, ch: char) -> bool {
    k.code == KeyCode::Char(ch) && k.modifiers.contains(KeyModifiers::CONTROL)
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Page {
    Login,
    Entries,
    Groups,
    Detail,
    Search,
    Edit,
    Confirm,
    Discard,
    Recovery,
    Export,
    Waiting,
    Help,
}

enum Outcome {
    Open(saving::Result<Reader>),
    Refresh(saving::Result<Reader>, Page),
    Save(Result<Saved, Failure>),
    Draft(saving::Result<()>),
    Restore(bool),
}

struct App {
    root: PathBuf,
    page: Page,
    login: [Input; 3],
    focus: usize,
    reader: Option<Reader>,
    recovery: bool,
    query: Input,
    selected: usize,
    group: usize,
    hits: Vec<usize>,
    reveal: Option<(char, Instant)>,
    scroll: usize,
    form: Option<Form>,
    deleting: bool,
    copies: Vec<CopyInfo>,
    copy: usize,
    destination: Input,
    job: Option<JoinHandle<Outcome>>,
    cancel: Option<Arc<CancelToken>>,
    message: &'static str,
    last: Instant,
    failed: bool,
}

impl App {
    fn new(root: PathBuf, path: &str, key: &str) -> Self {
        Self {
            root,
            page: Page::Login,
            login: [Input::from(path), Input::from(key), Input::default()],
            focus: if path.is_empty() { 0 } else { 2 },
            reader: None,
            recovery: false,
            query: Input::default(),
            selected: 0,
            group: 0,
            hits: Vec::new(),
            reveal: None,
            scroll: 0,
            form: None,
            deleting: false,
            copies: Vec::new(),
            copy: 0,
            destination: Input::default(),
            job: None,
            cancel: None,
            message: "",
            last: Instant::now(),
            failed: false,
        }
    }

    fn unlock(&mut self) {
        if self.job.is_some() {
            self.message = "Wait for the previous operation";
            return;
        }
        let [path, key, password] = &mut self.login;
        if path.value.is_empty() {
            self.focus = 0;
            self.message = "Enter a local database path";
            return;
        }
        let path = PathBuf::from(path.value.as_str());
        let key = (!key.value.is_empty()).then(|| PathBuf::from(key.value.as_str()));
        let password = SecretBytes::new(std::mem::take(&mut *password.value).into_bytes());
        self.focus = 2;
        if let Some(p) = self.login.last_mut() {
            p.clear();
        }
        let token = Arc::new(CancelToken::new());
        self.cancel = Some(token.clone());
        self.page = Page::Waiting;
        self.message = "Unlocking...";
        let root = self.root.clone();
        self.job = Some(std::thread::spawn(move || {
            Outcome::Open(Reader::open_live(&path, key.as_deref(), password, token, &root))
        }));
    }

    fn install(&mut self, r: Reader, select: Option<String>) {
        self.recovery = saving::recovery_path(&self.root, &r.source.path);
        self.reader = Some(r);
        self.group = 0;
        self.query.clear();
        self.form = None;
        self.filter();
        if let Some(id) = select
            && let Some(reader) = &self.reader
        {
            self.selected = self
                .hits
                .iter()
                .position(|&i| reader.entries.get(i).is_some_and(|r| r.id == id))
                .unwrap_or_default();
        }
        self.page = Page::Entries;
        self.last = Instant::now();
    }

    fn poll_sync(&mut self) -> bool {
        if self.job.is_some()
            || !matches!(
                self.page,
                Page::Entries | Page::Groups | Page::Detail | Page::Search
            )
        {
            return false;
        }
        let Some(reader) = self.reader.as_ref() else {
            return false;
        };
        let refresh = match reader.refresh(&self.root) {
            Ok(None) => return false,
            Ok(Some(job)) => job,
            Err(msg) => {
                self.lock();
                self.message = msg;
                return true;
            }
        };
        self.reveal = None;
        let page = self.page;
        self.page = Page::Waiting;
        self.message = "Checking outside changes...";
        self.job = Some(std::thread::spawn(move || {
            Outcome::Refresh(refresh.run(None), page)
        }));
        true
    }

    fn refreshed(&mut self, r: Reader, page: Page) {
        let selected = self.row().map(|e| e.id.clone());
        if let Some(i) = self.group.checked_sub(2) {
            self.group = self
                .reader
                .as_ref()
                .and_then(|old| old.groups.get(i))
                .and_then(|g| r.groups.iter().position(|new| new.id == g.id))
                .map_or(0, |i| i + 2);
        }
        self.message = r.notice.unwrap_or("Checked outside changes");
        self.reader = Some(r);
        self.filter();
        let position = selected.and_then(|id| {
            self.hits.iter().position(|&i| {
                self.reader
                    .as_ref()
                    .and_then(|r| r.entries.get(i))
                    .is_some_and(|e| e.id == id)
            })
        });
        self.selected = position.unwrap_or_default();
        self.page = if page == Page::Detail && position.is_none() {
            Page::Entries
        } else {
            page
        };
        // Background activity must not extend the idle deadline.
    }

    fn finish(&mut self) {
        let Some(job) = self.job.take() else { return };
        let active = self.page == Page::Waiting;
        self.cancel = None;
        match job.join() {
            Ok(Outcome::Open(result)) => {
                if !active {
                    return;
                }
                match result {
                    Ok(r) => {
                        self.message = r.notice.unwrap_or("Unlocked");
                        self.install(r, None);
                    }
                    Err(msg) => {
                        self.page = Page::Login;
                        self.message = msg;
                    }
                }
            }
            Ok(Outcome::Refresh(result, page)) => {
                if active {
                    match result {
                        Ok(r) => self.refreshed(r, page),
                        Err(msg) => {
                            self.lock();
                            self.message = msg;
                        }
                    }
                }
            }
            Ok(Outcome::Save(Ok(saved))) => {
                self.failed = false;
                if active {
                    self.install(saved.reader, saved.selected);
                }
                self.message = saved.message;
            }
            Ok(Outcome::Save(Err(Failure::Retry(msg)))) if active => {
                self.page = if self.deleting { Page::Confirm } else { Page::Edit };
                self.message = msg;
            }
            Ok(Outcome::Save(Err(Failure::Lock(msg)))) => {
                self.form = None;
                self.lock();
                self.message = msg;
                self.failed = true;
            }
            Ok(Outcome::Restore(ok)) => {
                if ok {
                    self.destination.clear();
                    self.message = "Recovered to a new file";
                } else {
                    self.message = "Cannot restore. Check source and choose a new path";
                }
                if active {
                    self.page = if ok { Page::Entries } else { Page::Export };
                }
            }
            Ok(Outcome::Draft(Ok(()))) => {
                self.message = saving::DRAFT;
            }
            _ => {
                self.form = None;
                self.lock();
                self.message = saving::LOST;
                self.failed = true;
            }
        }
    }

    fn request(&self, change: Change) -> Option<Write> {
        let reader = self.reader.as_ref()?;
        if self.recovery {
            return None;
        }
        Some(Write {
            snapshot: reader.vault.edit_snapshot().ok()?,
            source: reader.source.clone(),
            root: self.root.clone(),
            change,
            upgrade: self.form.as_ref()?.upgrade,
        })
    }

    fn lock(&mut self) {
        if let Some(token) = self.cancel.take() {
            token.cancel();
        }
        self.message = "Locked";
        if self.job.is_none()
            && let Some(change) = self.form.as_ref().and_then(Form::change)
        {
            if let Some(write) = self.request(change) {
                self.message = "Locking. Keeping an encrypted draft...";
                self.job = Some(std::thread::spawn(move || Outcome::Draft(write.draft())));
            } else {
                self.message = saving::LOST;
                self.failed = true;
            }
        }
        self.form = None;
        self.reader = None;
        self.query.clear();
        self.destination.clear();
        self.copies.clear();
        self.reveal = None;
        self.hits.clear();
        self.recovery = false;
        self.focus = if self.login.first().is_none_or(|p| p.value.is_empty()) {
            0
        } else {
            2
        };
        if let Some(p) = self.login.last_mut() {
            p.clear();
        }
        self.page = Page::Login;
        self.last = Instant::now();
    }

    fn filter(&mut self) {
        self.hits.clear();
        self.selected = 0;
        self.scroll = 0;
        let Some(r) = &self.reader else { return };
        let group = self
            .group
            .checked_sub(2)
            .and_then(|i| r.groups.get(i))
            .map(|g| g.id.as_str());
        let query = self.query.value.trim().to_lowercase();
        self.hits.extend(
            r.entries
                .iter()
                .enumerate()
                .filter(|(_, e)| matches(e, &query, group, self.group == 1))
                .map(|(i, _)| i),
        );
    }

    fn row(&self) -> Option<&kpz_ffi::EntrySummary> {
        self.reader.as_ref()?.entries.get(*self.hits.get(self.selected)?)
    }

    fn edit(&mut self, key: char) {
        if self.recovery {
            self.message = "Read only. Use x to save a new copy.";
            return;
        }
        let Some(r) = &self.reader else { return };
        let group = self.group.checked_sub(2).and_then(|i| r.groups.get(i));
        let target = match key {
            'e' | 'd' => {
                let Some(row) = self.row() else { return };
                Target::Entry(row.id.clone())
            }
            'r' => {
                let Some(g) = group else {
                    self.message = "Select a group first";
                    return;
                };
                Target::Group(g.id.clone())
            }
            _ => {
                let Some(g) = group.or_else(|| r.groups.first()) else {
                    return;
                };
                if key == 'g' {
                    Target::NewGroup(g.id.clone())
                } else {
                    Target::New(g.id.clone())
                }
            }
        };
        self.form = Form::new(r, target);
        if self.form.is_some() {
            self.deleting = key == 'd';
            self.page = if self.deleting { Page::Confirm } else { Page::Edit };
        }
    }

    fn submit(&mut self, confirmed: bool) {
        let Some(form) = &self.form else { return };
        if !confirmed && (form.upgrade || self.deleting) {
            self.page = Page::Confirm;
            return;
        }
        let change = if self.deleting {
            let Target::Entry(id) = &form.target else { return };
            Change::Delete(id.clone())
        } else {
            let Some(change) = form.change() else {
                self.message = "Nothing changed";
                return;
            };
            change
        };
        let Some(write) = self.request(change) else {
            self.lock();
            self.message = saving::ENCRYPT;
            return;
        };
        self.page = Page::Waiting;
        self.message = "Encrypting and verifying...";
        self.job = Some(std::thread::spawn(move || Outcome::Save(write.commit())));
    }

    fn recover(&mut self) {
        self.lock();
        if self.job.is_some() {
            self.message = "Please wait, then press Ctrl+R again";
            return;
        }
        match saving::copies(&self.root) {
            Ok(list) => {
                self.copies = list;
                self.copy = 0;
                self.page = Page::Recovery;
                self.message = "";
            }
            Err(msg) => self.message = msg,
        }
    }

    fn input(&mut self, key: Option<KeyEvent>, paste: Option<&str>) {
        let (input, notes) = match self.page {
            Page::Login => (self.login.get_mut(self.focus), false),
            Page::Search => (Some(&mut self.query), false),
            Page::Export => (Some(&mut self.destination), false),
            Page::Edit => {
                let Some(f) = self.form.as_mut() else { return };
                let Some(field) = f.fields.get_mut(f.focus) else {
                    return;
                };
                if field.clear {
                    self.message = "Press Ctrl+D to undo the clear first";
                    return;
                }
                (Some(&mut field.input), field.name == "Notes")
            }
            _ => return,
        };
        let Some(input) = input else { return };
        let ok = match (key, paste) {
            (Some(k), _) => input.key(k, notes),
            (_, Some(s)) => input.insert(s, notes),
            _ => false,
        };
        if !ok {
            self.message = "Input rejected: control character or size limit";
        }
        if self.page == Page::Search {
            self.filter();
        }
    }

    fn key(&mut self, k: KeyEvent) -> bool {
        use KeyCode::*;
        use Page::*;
        self.message = "";
        let previous = self.reveal.take();
        if ctrl(k, 'l') {
            self.lock();
            return false;
        }
        if ctrl(k, 'o') {
            self.lock();
            self.focus = 0;
            return false;
        }
        if ctrl(k, 'r') {
            self.recover();
            return false;
        }
        if !matches!(self.page, Login | Edit | Search | Export)
            && k.modifiers.intersects(KeyModifiers::CONTROL | KeyModifiers::ALT)
        {
            return false;
        }
        match self.page {
            Login => match k.code {
                Esc => return true,
                Tab => self.focus = (self.focus + 1) % 3,
                BackTab => self.focus = (self.focus + 2) % 3,
                Enter if self.focus == 2 => self.unlock(),
                Enter => self.focus = 2,
                _ => self.input(Some(k), None),
            },
            Waiting => {
                if k.code == Esc {
                    self.lock();
                }
            }
            Help => self.page = Entries,
            Search => match k.code {
                Esc => {
                    self.query.clear();
                    self.filter();
                    self.page = Entries;
                }
                Enter => self.page = Entries,
                _ => self.input(Some(k), None),
            },
            Recovery => match k.code {
                Esc => self.lock(),
                Char('q') => return true,
                Enter => {
                    if let Some(copy) = self.copies.get(self.copy) {
                        if let Some(path) = copy.path.to_str() {
                            self.login = [Input::from(path), Input::default(), Input::default()];
                            self.lock();
                            self.message = "Read only. Supply original credentials";
                        } else {
                            self.message = "Path is not UTF-8";
                        }
                    }
                }
                _ => navigate(k.code, &mut self.copy, self.copies.len()),
            },
            Export => match k.code {
                Esc => {
                    self.destination.clear();
                    self.page = Entries;
                }
                Enter => {
                    if let Some(r) = &self.reader {
                        let path = PathBuf::from(self.destination.value.as_str());
                        let source = r.source.clone();
                        self.page = Waiting;
                        self.message = "Verifying recovery copy...";
                        self.job = Some(std::thread::spawn(move || {
                            Outcome::Restore(
                                kpz_ffi::desktop::recover(&source.path, &source.identity, &path).is_ok(),
                            )
                        }));
                    }
                }
                _ => self.input(Some(k), None),
            },
            Edit => {
                let Some(f) = &mut self.form else { return false };
                let n = f.fields.len();
                match k.code {
                    Esc => {
                        if f.dirty() {
                            self.page = Discard;
                        } else {
                            self.form = None;
                            self.page = Entries;
                        }
                    }
                    Tab | Enter | Down => f.focus = (f.focus + 1) % n,
                    BackTab | Up => f.focus = (f.focus + n - 1) % n,
                    _ if ctrl(k, 's') => self.submit(false),
                    _ if ctrl(k, 'd') => {
                        if let Some(field) = f.fields.get_mut(f.focus)
                            && field.secret
                        {
                            field.clear = !field.clear;
                        }
                    }
                    _ => self.input(Some(k), None),
                }
            }
            Confirm | Discard => match k.code {
                Char('y') if self.page == Confirm => self.submit(true),
                Char('y') => {
                    self.form = None;
                    self.page = Entries;
                }
                Char('n') | Esc => {
                    if self.deleting {
                        self.form = None;
                        self.page = Entries;
                    } else {
                        self.page = Edit;
                    }
                }
                _ => {}
            },
            Entries | Groups | Detail => {
                let Some(r) = &self.reader else { return false };
                match k.code {
                    Char('q') => return true,
                    Char('?') => self.page = Help,
                    Char('/') => self.page = Search,
                    Char('x') if self.recovery => self.page = Export,
                    Char(ch @ ('n' | 'g' | 'r')) => self.edit(ch),
                    Char(ch @ ('e' | 'd')) if self.page != Groups => self.edit(ch),
                    Char(ch @ ('p' | 't')) if self.page != Groups && self.row().is_some() => {
                        self.page = Detail;
                        self.scroll = 0;
                        if previous.is_none_or(|(last, _)| last != ch) {
                            self.reveal = Some((ch, Instant::now()));
                        }
                    }
                    Tab | BackTab => self.page = if self.page == Groups { Entries } else { Groups },
                    Esc if self.page == Entries => {
                        self.query.clear();
                        self.group = 0;
                        self.filter();
                    }
                    Esc | Left if self.page == Detail => self.page = Entries,
                    Esc | Enter | Right if self.page == Groups => self.page = Entries,
                    Enter | Right if self.row().is_some() => self.page = Detail,
                    Left => self.page = Groups,
                    code if self.page == Groups => {
                        navigate(code, &mut self.group, r.groups.len() + 2);
                        self.filter();
                    }
                    code if self.page == Detail => {
                        let n = view::detail_count(self);
                        navigate(code, &mut self.scroll, n);
                    }
                    code => navigate(code, &mut self.selected, self.hits.len()),
                }
            }
        }
        if self.page != Detail {
            self.scroll = 0;
        }
        false
    }
}

fn navigate(code: KeyCode, index: &mut usize, len: usize) {
    use KeyCode::*;
    *index = match code {
        Home => 0,
        End => len,
        Up | Char('k') => index.saturating_sub(1),
        Down | Char('j') => index.saturating_add(1),
        PageUp => index.saturating_sub(8),
        PageDown => index.saturating_add(8),
        _ => *index,
    }
    .min(len.saturating_sub(1));
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::Path;

    fn sample() -> App {
        let file =
            Path::new(env!("CARGO_MANIFEST_DIR")).join("../../tests/fixtures/k40_aeskdf10_aes_pw.kdbx");
        App::new(file.join("unavailable"), file.to_str().unwrap_or_default(), "")
    }

    fn send(app: &mut App, key: char) {
        app.key(KeyEvent::new(KeyCode::Char(key), KeyModifiers::empty()));
    }

    #[test]
    fn cancelled_unlock_does_not_reopen() {
        let mut a = sample();
        a.input(None, Some("demopass"));
        a.unlock();
        while a.job.as_ref().is_some_and(|job| !job.is_finished()) {
            std::thread::yield_now();
        }
        a.lock();
        a.finish();
        assert!(a.page == Page::Login && a.reader.is_none());
    }

    #[test]
    fn encryption_failure_drops_the_editor_and_locks_the_vault() -> Result<(), &'static str> {
        let mut a = sample();
        a.input(None, Some("demopass"));
        a.unlock();
        a.finish();
        let vault = a.reader.as_ref().ok_or("missing reader")?.vault.clone();
        send(&mut a, 'e');
        send(&mut a, 'x');
        assert!(a.form.as_ref().is_some_and(Form::dirty));
        a.page = Page::Waiting;
        a.job = Some(std::thread::spawn(|| {
            Outcome::Save(Err(Failure::Lock(saving::ENCRYPT)))
        }));
        a.finish();
        assert!(a.page == Page::Login && a.reader.is_none() && a.form.is_none() && vault.is_locked());
        assert!(a.failed && a.message == saving::ENCRYPT);
        Ok(())
    }

    #[test]
    fn rendering_masks_input_and_replaces_terminal_controls() {
        let mut a = App::new(PathBuf::new(), "x\x1b]52;bad\x07\u{202e}", "key");
        a.input(None, Some("not-for-display"));
        for (w, h) in [(0, 0), (28, 9), (80, 24), (120, 60)] {
            let frame = view::draw(&a, w, h);
            assert!(
                !frame.contains("not-for-display")
                    && !frame.contains("\x1b]")
                    && !frame.contains(['\x07', '\u{202e}'])
            );
            if w >= 28 {
                assert!(frame.contains("********"));
            }
        }
    }

    #[test]
    fn input_moves_on_unicode_boundaries_and_rejects_bad_paste() {
        let mut input = Input::from("é界");
        let press = |key| KeyEvent::new(key, KeyModifiers::empty());
        input.key(press(KeyCode::Left), false);
        input.key(press(KeyCode::Backspace), false);
        assert!(input.before() == "e" && input.after() == "界");
        assert!(!input.insert("unsafe\x1b[2J", true));
        assert!(!input.insert("a\nb", false));
        assert!(!input.insert(&"a".repeat(1024 * 1024), false));
        assert!(input.insert("\n", true));
        assert!(input.value.as_str() == "e\n界");
    }
}
