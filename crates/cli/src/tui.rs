//! Interactive client. Only the event loop owns terminal state. Workers never
//! write output, and a late unlock or save cannot bring a locked session back.
mod clip;
mod input;
mod list;
mod mouse;
mod places;
mod prefs;
mod prompt;
pub(super) use prompt::prompt_password;
mod screen;
mod sheet;
mod theme;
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
use kpz_ffi::{
    CancelToken, CommandKind, EntrySummary, GroupInfo, ImportFile, ImportSummary, SecretBytes,
    desktop::{cost, dbsettings, fields, health, keys, passgen, transfer},
};
use kpz_linux::{
    reader::Reader,
    saving::{self, Change, CopyInfo, Failure, Saved, Target, Write},
    settings::{SORTS, Settings},
};
use list::List;
use places::{Place, Side};
use sheet::Sheet;
use signal_hook::{consts::signal::*, flag};
use std::borrow::Cow;
use std::cell::Cell;
use std::io::{self, IsTerminal};
use std::path::PathBuf;
use std::process::ExitCode;
use std::sync::{
    Arc,
    atomic::{AtomicBool, Ordering},
    mpsc::{self, Receiver, RecvTimeoutError},
};
use std::thread::JoinHandle;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};
use zeroize::Zeroizing;

const REVEAL: Duration = Duration::from_secs(10);
const HELP: &str = "Usage: kpz-static tui [file] [--key-file path] [--no-mouse]\nLeave out the file to choose it interactively, or to make a new database with Ctrl+N. Passwords are entered only in the terminal. In the app, ? lists every key.\nCopying a value uses the terminal's own clipboard sequence (OSC 52). Whether it works, and whether the clearing after 30 seconds (or the time in the settings), at lock and at exit works, depends on the terminal.\nThe mouse chooses and scrolls; hold Shift to select text with it, or start with --no-mouse.";

pub fn run(args: impl Iterator<Item = std::ffi::OsString>) -> ExitCode {
    let mut args = args.peekable();
    let mut path = None;
    let mut key = None;
    let mut options = true;
    let mut pointer = true;
    while let Some(arg) = args.next() {
        if options && (arg == "--help" || arg == "-h") {
            println!("{HELP}");
            return ExitCode::SUCCESS;
        }
        if options && arg == "--" {
            options = false;
            continue;
        }
        if options && arg == "--no-mouse" {
            pointer = false;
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
    app.pointer = pointer;
    app.settings = Settings::load(prefs::settings_file());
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
/// A value went to the terminal's clipboard and is not cleared yet.
static COPIED: AtomicBool = AtomicBool::new(false);
static MOUSE: AtomicBool = AtomicBool::new(false);
struct Terminal;
impl Terminal {
    fn enter(pointer: bool) -> io::Result<Self> {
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
        if pointer {
            use std::io::Write as _;
            MOUSE.store(true, Ordering::SeqCst);
            io::stdout().write_all(mouse::ON.as_bytes())?;
        }
        Ok(guard)
    }
}
pub fn restore_on_panic() {
    if COPIED.swap(false, Ordering::SeqCst) {
        use std::io::Write as _;
        let _ = io::stdout().write_all(clip::clearing().as_bytes());
    }
    if MOUSE.swap(false, Ordering::SeqCst) {
        use std::io::Write as _;
        let _ = io::stdout().write_all(mouse::OFF.as_bytes());
    }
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
    let mut terminal = Terminal::enter(app.pointer)?;
    let events = read_events();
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
            // Leaving the terminal cleared the clipboard already.
            app.outgoing = None;
            signal_hook::low_level::raise(SIGSTOP)?;
            terminal = Terminal::enter(app.pointer)?;
            dirty = true;
        }
        if app.idle().is_some_and(|idle| app.last.elapsed() >= idle) {
            app.lock();
            app.message = "Locked after inactivity".into();
            dirty = true;
        }
        if app.copied.is_some_and(|at| at.elapsed() >= app.clear_after()) {
            app.clear_clipboard();
            app.message = "Clipboard cleared".into();
            dirty = true;
        }
        if let Some((sequence, value)) = app.outgoing.take() {
            use std::io::Write as _;
            COPIED.store(true, Ordering::SeqCst);
            let mut out = io::stdout().lock();
            out.write_all(sequence.as_bytes())?;
            out.flush()?;
            COPIED.store(value, Ordering::SeqCst);
        }
        if app.job.as_ref().is_some_and(|job| job.is_finished()) {
            app.finish();
            dirty = true;
        }
        dirty |= app.poll_sync();
        if app.reveal.as_ref().is_some_and(|(_, at)| at.elapsed() >= REVEAL) {
            app.reveal = None;
            dirty = true;
        }
        if dirty || (app.reveal.is_some() && frame.elapsed() >= Duration::from_secs(1)) {
            let size = terminal::window_size()?;
            too_small = size.columns < 28 || size.rows < 9;
            if too_small {
                app.reveal = None;
            }
            app.columns = size.columns;
            let (frame_bytes, hits) = view::draw(app, usize::from(size.columns), usize::from(size.rows));
            app.hits_map = hits;
            let mut out = io::stdout().lock();
            use std::io::Write as _;
            out.write_all(frame_bytes.as_bytes())?;
            out.flush()?;
            dirty = false;
            frame = Instant::now();
        }
        let event = match events.recv_timeout(Duration::from_millis(100)) {
            Ok(event) => event?,
            Err(RecvTimeoutError::Timeout) => continue,
            Err(RecvTimeoutError::Disconnected) => return Err(io::ErrorKind::UnexpectedEof.into()),
        };
        match event {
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
                app.message = "".into();
                app.reveal = None;
                app.input(None, Some(&text));
                app.last = Instant::now();
            }
            Event::Mouse(mouse) if !too_small => {
                if !app.mouse(mouse) {
                    continue;
                }
                app.last = Instant::now();
            }
            Event::Resize(..) => {}
            _ => continue,
        }
        dirty = true;
    }
    Ok(())
}

/// Keys and pastes, read by a thread of their own. When the terminal is closed, crossterm
/// never comes back from reading it. The loop must still see the signal, lock and end.
fn read_events() -> Receiver<io::Result<Event>> {
    let (send, events) = mpsc::sync_channel(16);
    std::thread::spawn(move || {
        loop {
            let event = event::read();
            let failed = event.is_err();
            if send.send(event).is_err() || failed {
                return;
            }
        }
    });
    events
}

fn ctrl(k: KeyEvent, ch: char) -> bool {
    k.code == KeyCode::Char(ch) && k.modifiers.contains(KeyModifiers::CONTROL)
}

fn now() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| i64::try_from(d.as_secs()).unwrap_or(i64::MAX))
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Page {
    Login,
    Entries,
    Groups,
    Detail,
    Search,
    Edit,
    Sheet,
    List,
    Confirm,
    Recovery,
    Export,
    Waiting,
    Help,
}

/// What is in the clear for ten seconds.
#[derive(Clone, PartialEq, Eq)]
enum Reveal {
    Password,
    Code,
    /// Any field of the entry.
    Value(String),
    /// The password of a history version.
    Version(u32),
}

/// A question and what a yes does. A no goes back to where it was asked.
struct Question {
    lines: Vec<String>,
    then: Then,
    back: Page,
}

enum Then {
    Save(Change),
    Discard,
    Attachment {
        id: String,
        name: String,
        path: PathBuf,
    },
    Csv(PathBuf),
    Key(keys::KeyRequest),
    Create(Box<sheet::New>),
    /// An unusual unlock cost the user was asked about.
    Allow(String),
}

enum Outcome {
    /// For a new database: the path and key file to unlock it with later.
    Open(saving::Result<Reader>, Option<[String; 2]>),
    Refresh(saving::Result<Reader>),
    /// With a new master key: the database, and the key file to unlock it with from now on.
    Save(Result<Saved, Failure>, Option<[String; 2]>),
    Draft(saving::Result<()>),
    Restore(bool),
    Health(Option<(Vec<health::Row>, String)>),
    Import(saving::Result<(Arc<ImportFile>, ImportSummary)>),
}

struct App {
    root: PathBuf,
    page: Page,
    /// The browsing page that a form, list or question returns to.
    back: Page,
    login: [Input; 3],
    focus: usize,
    reader: Option<Reader>,
    recovery: bool,
    query: Input,
    selected: usize,
    /// The chosen line of the sidebar.
    group: usize,
    side: Vec<Side>,
    /// The first line shown of the sidebar and of the entries.
    side_top: Cell<usize>,
    list_top: Cell<usize>,
    /// The preferences and recent files, shared with the GTK app.
    settings: Settings,
    /// The colours and signs of this terminal.
    theme: theme::Theme,
    /// Whether the mouse is taken.
    pointer: bool,
    /// What the last frame showed where, and its width.
    hits_map: Vec<screen::Region>,
    columns: u16,
    hits: Vec<EntrySummary>,
    reveal: Option<(Reveal, Instant)>,
    scroll: usize,
    form: Option<Form>,
    sheet: Option<Sheet>,
    list: Option<List>,
    question: Option<Question>,
    generator: passgen::Settings,
    copies: Vec<CopyInfo>,
    copy: usize,
    destination: Input,
    copied: Option<Instant>,
    /// For the terminal, written by the event loop: a clipboard sequence and whether it
    /// carries a value (or clears one).
    outgoing: Option<(Zeroizing<String>, bool)>,
    job: Option<JoinHandle<Outcome>>,
    cancel: Option<Arc<CancelToken>>,
    message: Cow<'static, str>,
    last: Instant,
    failed: bool,
}

impl App {
    fn new(root: PathBuf, path: &str, key: &str) -> Self {
        Self {
            root,
            page: Page::Login,
            back: Page::Entries,
            login: [Input::from(path), Input::from(key), Input::default()],
            focus: if path.is_empty() { 0 } else { 2 },
            reader: None,
            recovery: false,
            query: Input::default(),
            selected: 0,
            group: 0,
            side: Vec::new(),
            side_top: Cell::new(0),
            list_top: Cell::new(0),
            settings: Settings::load(None),
            theme: theme::Theme::detect(),
            pointer: false,
            hits_map: Vec::new(),
            columns: 80,
            hits: Vec::new(),
            reveal: None,
            scroll: 0,
            form: None,
            sheet: None,
            list: None,
            question: None,
            generator: passgen::Settings::default(),
            copies: Vec::new(),
            copy: 0,
            destination: Input::default(),
            copied: None,
            outgoing: None,
            job: None,
            cancel: None,
            message: "".into(),
            last: Instant::now(),
            failed: false,
        }
    }

    /// Open a page and remember the browsing page it was opened from.
    fn go(&mut self, page: Page) {
        if matches!(self.page, Page::Entries | Page::Groups | Page::Detail) {
            self.back = self.page;
        }
        self.page = page;
    }

    fn work(&mut self, message: &'static str, job: impl FnOnce() -> Outcome + Send + 'static) {
        self.page = Page::Waiting;
        self.message = message.into();
        self.job = Some(std::thread::spawn(job));
    }

    fn ask<'a>(&mut self, lines: impl IntoIterator<Item = &'a str>, then: Then) {
        let lines = lines
            .into_iter()
            .flat_map(str::lines)
            .filter(|l| !l.is_empty())
            .map(str::to_owned)
            .collect();
        let back = self.page;
        self.go(Page::Confirm);
        self.question = Some(Question { lines, then, back });
    }

    /// Save a change, after a question when there is something to ask: what is destructive,
    /// and the conversion of a KDBX 3.1 file.
    /// What a question says when the save also upgrades the file.
    fn upgrade_lines(&self) -> Vec<&'static str> {
        let info = self.reader.as_ref().and_then(|r| r.vault.info().ok());
        let mut lines = Vec::new();
        if let Some(info) = info.filter(|i| i.needs_upgrade) {
            lines.push("Upgrade original to KDBX 4.1");
            if info.missing_header_hash {
                lines.push("Missing header hash");
            }
        }
        lines
    }

    fn propose<'a>(&mut self, change: Change, lines: impl IntoIterator<Item = &'a str>) {
        if self.reader.is_none() {
            return;
        }
        let mut lines: Vec<&str> = lines.into_iter().collect();
        let upgrade = self.upgrade_lines();
        if lines.is_empty() && !upgrade.is_empty() {
            lines.push("Save and upgrade?");
        }
        lines.extend(upgrade);
        if lines.is_empty() {
            self.commit(change);
        } else {
            self.ask(lines, Then::Save(change));
        }
    }

    fn commit(&mut self, change: Change) {
        self.save(change, None);
    }

    /// `key`: the key file of a new master key, blank without one.
    fn save(&mut self, change: Change, key: Option<String>) {
        self.go(self.page);
        // Another window may have changed how many backups to keep.
        self.settings.refresh();
        let key = key.zip(self.reader.as_ref()).and_then(|(key, r)| {
            let path = r.source.requested.to_str()?;
            Some([path.to_owned(), key])
        });
        let Some(write) = self.request(change) else {
            self.lock();
            self.message = saving::ENCRYPT.into();
            return;
        };
        self.work("Encrypting and verifying...", move || {
            Outcome::Save(write.commit(), key)
        });
    }

    fn request(&self, change: Change) -> Option<Write> {
        let reader = self.reader.as_ref()?;
        if self.recovery {
            return None;
        }
        saving::set_backups(self.settings.backups);
        Some(Write {
            snapshot: reader.vault.edit_snapshot().ok()?,
            source: reader.source.clone(),
            root: self.root.clone(),
            change,
            upgrade: reader.vault.info().ok()?.needs_upgrade,
        })
    }

    fn unlock(&mut self) {
        if self.job.is_some() {
            self.message = "Wait for the previous operation".into();
            return;
        }
        let [path, key, password] = &mut self.login;
        if path.value.is_empty() {
            self.focus = 0;
            self.message = "Enter a local database path".into();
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
        let root = self.root.clone();
        self.work("Unlocking...", move || {
            Outcome::Open(
                Reader::open_live(&path, key.as_deref(), password, token, &root),
                None,
            )
        });
    }

    fn install(&mut self, r: Reader) {
        self.recovery = saving::recovery_path(&self.root, &r.source.path);
        self.side = places::sidebar(&r);
        self.reader = Some(r);
        self.group = 0;
        self.query.clear();
        // Another window may have changed the preferences.
        self.settings.refresh();
        self.filter();
        self.remember_opened();
        self.page = Page::Entries;
        self.last = Instant::now();
    }

    /// Take over a newer state of the open database and stay where the user is. `false`
    /// when the selected entry is gone from the list.
    fn adopt(&mut self, r: Reader) -> bool {
        let row = self.row().map(|e| e.id.clone());
        let (at, scroll) = (self.selected, self.scroll);
        let place = self.place().clone();
        self.side = places::sidebar(&r);
        self.group = self.side.iter().position(|s| s.place == place).unwrap_or(0);
        self.reader = Some(r);
        self.filter();
        let position = row.and_then(|id| self.hits.iter().position(|e| e.id == id));
        self.selected = position.unwrap_or(at.min(self.hits.len().saturating_sub(1)));
        if position.is_some() {
            self.scroll = scroll;
        }
        position.is_some()
    }

    /// Select an entry, in another list when this one does not hold it.
    fn show(&mut self, id: &str) {
        for step in 0..3 {
            if step == 1 {
                self.query.clear();
            } else if step == 2 {
                self.group = 0;
            }
            if step > 0 {
                self.filter();
            }
            if let Some(i) = self.hits.iter().position(|e| e.id == id) {
                self.selected = i;
                return;
            }
        }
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
                self.message = msg.into();
                return true;
            }
        };
        // The page stays. What saves or needs a worker waits: see `ready`.
        self.message = "Checking outside changes...".into();
        self.job = Some(std::thread::spawn(move || Outcome::Refresh(refresh.run(None))));
        true
    }

    fn refreshed(&mut self, r: Reader) {
        self.message = r.notice.unwrap_or("Checked outside changes").into();
        self.reveal = None;
        let (page, scroll) = (self.page, self.scroll);
        let same = self.adopt(r);
        if page == Page::Help {
            self.scroll = scroll;
        }
        if !same && self.back == Page::Detail {
            self.back = Page::Entries;
        }
        if !same && page == Page::Detail {
            self.page = Page::Entries;
        }
        // Only lists about the selected entry open during a check. They show what it holds now.
        let about_entry = self.list.as_ref().filter(|l| !matches!(l.kind, list::Kind::Sort));
        if let Some(kind) = about_entry.map(|l| l.kind.clone()) {
            if same {
                self.open_list(kind);
            } else {
                self.list = None;
            }
            if self.list.is_some() {
                self.page = page;
            } else {
                self.sheet = None;
                self.question = None;
                self.page = Page::Entries;
            }
        }
        // Background activity must not extend the idle deadline.
    }

    /// The database opens with this key file from now on. The form may name another one by now.
    fn key_changed(&mut self, new: Option<[String; 2]>) {
        if let (Some([database, key]), [path, field, _]) = (new, &mut self.login)
            && *path.value == database
        {
            *field = Input::from(&key);
        }
    }

    fn saved(&mut self, saved: Saved) {
        self.form = None;
        self.sheet = None;
        let same = self.adopt(saved.reader);
        self.page = self.back;
        if self.page == Page::Detail && !same {
            self.page = Page::Entries;
        }
        if let Some(id) = &saved.selected {
            self.show(id);
            if self.page == Page::Groups {
                self.page = Page::Entries;
            }
        }
        self.message = saved.message.into();
        // A list of an entry's parts shows what it holds now.
        if let Some(list) = self.list.take() {
            use list::Kind::*;
            let kind = list.kind.clone();
            if matches!(kind, History(_) | Attachments(_) | Health) {
                self.list = Some(list);
                self.open_list(kind);
            }
        }
        self.last = Instant::now();
    }

    fn finish(&mut self) {
        let Some(job) = self.job.take() else { return };
        let active = self.page == Page::Waiting;
        self.cancel = None;
        match job.join() {
            Ok(Outcome::Open(result, new)) => {
                if !active {
                    return;
                }
                match result {
                    Ok(r) => {
                        self.message = r.notice.unwrap_or("Unlocked").into();
                        if let (Some(new), [path, key, _]) = (new, &mut self.login) {
                            [*path, *key] = new.map(|text| Input::from(&text));
                            self.focus = 2;
                            self.sheet = None;
                            self.message = "Created and verified".into();
                        }
                        self.install(r);
                    }
                    Err(cost::ASK) if self.sheet.is_none() => {
                        self.page = Page::Login;
                        self.message = "".into();
                        let question = cost::question().unwrap_or_default();
                        let lines = [cost::ASK.to_owned(), question.clone()];
                        self.ask(lines.iter().map(String::as_str), Then::Allow(question));
                    }
                    Err(msg) => {
                        self.page = if self.sheet.is_some() {
                            Page::Sheet
                        } else {
                            Page::Login
                        };
                        self.message = msg.into();
                    }
                }
            }
            Ok(Outcome::Refresh(result)) => {
                // Locked meanwhile: nothing opens before this job is done.
                if self.reader.is_some() {
                    match result {
                        Ok(r) => self.refreshed(r),
                        Err(msg) => {
                            self.lock();
                            self.message = msg.into();
                        }
                    }
                }
            }
            Ok(Outcome::Save(Ok(saved), key)) => {
                self.failed = false;
                self.key_changed(key);
                if active {
                    self.saved(saved);
                } else {
                    self.message = saved.message.into();
                }
            }
            Ok(Outcome::Save(Err(Failure::Retry(msg)), _)) if active => {
                self.page = if self.form.is_some() {
                    Page::Edit
                } else if self.sheet.is_some() {
                    Page::Sheet
                } else if self.list.is_some() {
                    Page::List
                } else {
                    self.back
                };
                self.message = msg.into();
            }
            Ok(Outcome::Save(Err(Failure::Lock(msg)), _)) => {
                self.form = None;
                self.lock();
                self.message = msg.into();
                self.failed = true;
            }
            Ok(Outcome::Restore(ok)) => {
                self.message = if ok {
                    self.destination.clear();
                    "Recovered to a new file"
                } else {
                    "Cannot restore. Check source and choose a new path"
                }
                .into();
                if active {
                    self.page = if ok { Page::Entries } else { Page::Export };
                }
            }
            Ok(Outcome::Health(report)) => {
                if active {
                    match report {
                        Some((rows, note)) => {
                            self.show_health(rows, &note);
                            self.message = "".into();
                        }
                        None => {
                            self.list = None;
                            self.page = self.back;
                            self.message = "Cannot check the passwords".into();
                        }
                    }
                }
            }
            Ok(Outcome::Import(result)) => {
                if active {
                    self.page = Page::Sheet;
                    match result {
                        Ok((file, summary)) if transfer::new_entries(&summary) > 0 => {
                            let text = transfer::summary_text(&summary);
                            self.message = "".into();
                            self.propose(Change::Import(file), ["Import these entries?", text.as_str()]);
                        }
                        Ok(_) => {
                            self.message = "Every entry is already here. There is nothing to import.".into();
                        }
                        Err(msg) => self.message = msg.into(),
                    }
                }
            }
            Ok(Outcome::Draft(Ok(()))) => {
                self.message = saving::DRAFT.into();
            }
            _ => {
                self.form = None;
                self.lock();
                self.message = saving::LOST.into();
                self.failed = true;
            }
        }
    }

    fn lock(&mut self) {
        if let Some(token) = self.cancel.take() {
            token.cancel();
        }
        self.message = "Locked".into();
        if self.job.is_none()
            && let Some(form) = self.form.as_ref().filter(|f| f.dirty())
        {
            let write = form
                .change(true)
                .ok()
                .flatten()
                .and_then(|change| self.request(change));
            if let Some(write) = write {
                self.message = "Locking. Keeping an encrypted draft...".into();
                self.job = Some(std::thread::spawn(move || {
                    Outcome::Draft(write.draft().map(|_| ()))
                }));
            } else {
                self.message = saving::LOST.into();
                self.failed = true;
            }
        }
        self.clear_clipboard();
        self.form = None;
        self.sheet = None;
        self.list = None;
        self.question = None;
        self.reader = None;
        self.query.clear();
        self.destination.clear();
        self.copies.clear();
        self.reveal = None;
        self.hits.clear();
        self.side.clear();
        self.hits_map.clear();
        self.recovery = false;
        self.back = Page::Entries;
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

    fn row(&self) -> Option<&EntrySummary> {
        self.hits.get(self.selected)
    }

    /// `None` for the lists and tags.
    fn selected_group(&self) -> Option<&GroupInfo> {
        let Place::Group(id) = self.place() else {
            return None;
        };
        self.reader.as_ref()?.groups.iter().find(|g| &g.id == id)
    }

    fn can_write(&mut self) -> bool {
        if self.recovery {
            self.message = "Read only. Use x to save a new copy.".into();
        }
        !self.recovery && self.ready()
    }

    /// `false` while the file is checked in the background.
    fn ready(&mut self) -> bool {
        if self.job.is_some() {
            self.message = "Checking outside changes. Try again in a moment.".into();
        }
        self.job.is_none()
    }

    /// The selected entry, when it can be changed where it is.
    fn editable(&mut self) -> Option<String> {
        if !self.can_write() {
            return None;
        }
        let row = self.row()?;
        if row.in_recycle_bin {
            self.message = "In the recycle bin. Press m to move it out first.".into();
            return None;
        }
        Some(row.id.clone())
    }

    fn edit(&mut self, key: char) {
        if !self.can_write() {
            return;
        }
        let target = match key {
            'e' => match self.editable() {
                Some(id) => Target::Entry(id),
                None => return,
            },
            'r' => {
                let Some(g) = self.selected_group() else {
                    self.message = "Select a group first".into();
                    return;
                };
                Target::Group(g.id.clone())
            }
            _ => {
                let first = || self.reader.as_ref()?.groups.first();
                let Some(g) = self.selected_group().or_else(first) else {
                    return;
                };
                if key == 'g' {
                    Target::NewGroup(g.id.clone())
                } else {
                    Target::New(g.id.clone())
                }
            }
        };
        let Some(r) = &self.reader else { return };
        self.form = Form::new(r, target);
        if self.form.is_some() {
            self.go(Page::Edit);
        }
    }

    fn submit(&mut self) {
        let Some(form) = &self.form else { return };
        match form.change(false) {
            Ok(Some(change)) => self.propose(change, []),
            Ok(None) => self.message = "Nothing changed".into(),
            Err(msg) => self.message = msg.into(),
        }
    }

    /// Undo and redo are saves of their own, so they are asked about, too.
    fn step(&mut self, back: bool) {
        if !self.can_write() {
            return;
        }
        let Some(state) = self.reader.as_ref().and_then(|r| r.vault.undo_state().ok()) else {
            return;
        };
        let (change, question, kind) = if back {
            (Change::Undo, "Undo the last change?", state.undo_kind)
        } else {
            (
                Change::Redo,
                "Repeat the change that was undone?",
                state.redo_kind,
            )
        };
        match kind {
            Some(kind) => self.propose(
                change,
                [question, kind_name(kind), "The database is saved at once."],
            ),
            None if back => self.message = "There is nothing to undo.".into(),
            None => self.message = "There is nothing to redo.".into(),
        }
    }

    fn move_selected(&mut self) {
        if !self.can_write() {
            return;
        }
        if self.page != Page::Groups {
            if let Some(id) = self.row().map(|e| e.id.clone()) {
                self.open_list(list::Kind::MoveEntry(id));
            }
            return;
        }
        match dbsettings::can_move_group(self.selected_group()).map(|g| g.id.clone()) {
            Ok(id) => self.open_list(list::Kind::MoveGroup(id)),
            Err(msg) => self.message = msg.into(),
        }
    }

    fn change_key(&mut self, request: keys::KeyRequest) {
        let made = matches!(request.key, keys::KeyChoice::Create(_));
        match keys::credentials(request) {
            Ok((credentials, path)) => {
                if made && let Some(sheet) = &mut self.sheet {
                    // Should the save fail, the new file is there to be used.
                    sheet.use_existing_key();
                }
                let path = path.and_then(|p| p.to_str().map(str::to_owned));
                let change = Change::Key(credentials, kpz_linux::saving::Hardware::None);
                self.save(change, Some(path.unwrap_or_default()));
            }
            Err(msg) => {
                self.page = Page::Sheet;
                self.message = msg.into();
            }
        }
    }

    fn settings(&mut self) {
        let Some(r) = &self.reader else { return };
        let (Ok(settings), Ok(info)) = (r.vault.database_settings(), r.vault.info()) else {
            return;
        };
        self.open_sheet(sheet::Kind::Settings {
            current: Box::new(dbsettings::Current {
                settings,
                kdf: info.kdf,
                cipher: info.cipher,
            }),
            warned: None,
        });
    }

    /// Show a value for ten seconds, or hide it again.
    fn toggle(&mut self, what: Reveal, previous: Option<Reveal>) {
        if previous.as_ref() != Some(&what) {
            self.reveal = Some((what, Instant::now()));
        }
    }

    fn copy_value(&mut self, id: String, name: &str) {
        let Some(r) = &self.reader else { return };
        if !clip::here() {
            self.message = "Copying does not work in tmux, screen or the Linux console".into();
            return;
        }
        let value = if name == list::CODE {
            r.vault
                .totp(id, now())
                .ok()
                .flatten()
                .map(|c| Zeroizing::new(c.code.into_bytes()))
        } else {
            r.vault.resolve(id, name.to_owned()).ok().map(Zeroizing::new)
        };
        match value.and_then(|v| clip::sequence(&v)) {
            Some(sequence) => {
                self.outgoing = Some((sequence, true));
                self.copied = Some(Instant::now());
                let seconds = self.clear_after().as_secs();
                self.message =
                    format!("Copied, if your terminal allows it. Clears in {seconds} seconds.").into();
            }
            None => self.message = "This value cannot be copied".into(),
        }
    }

    fn clear_clipboard(&mut self) {
        if self.copied.take().is_some() {
            self.outgoing = Some((clip::clearing(), false));
        }
    }

    fn recover(&mut self) {
        self.lock();
        if self.job.is_some() {
            self.message = "Please wait, then press Ctrl+R again".into();
            return;
        }
        match saving::copies(&self.root) {
            Ok(list) => {
                self.copies = list;
                self.copy = 0;
                self.page = Page::Recovery;
                self.message = "".into();
            }
            Err(msg) => self.message = msg.into(),
        }
    }

    fn input(&mut self, key: Option<KeyEvent>, paste: Option<&str>) {
        let (input, lines) = match self.page {
            Page::Login => (self.login.get_mut(self.focus), false),
            Page::Search => (Some(&mut self.query), false),
            Page::Export => (Some(&mut self.destination), false),
            Page::Sheet => {
                let Some(sheet) = self.sheet.as_mut() else { return };
                match sheet.rows.get_mut(sheet.focus) {
                    Some((_, sheet::Cell::Text { input, .. })) => (Some(input), false),
                    _ => return,
                }
            }
            Page::Edit => {
                let Some(field) = self.form.as_mut().and_then(Form::focused) else {
                    return;
                };
                if field.clear {
                    self.message = "Press Ctrl+D to undo the clear first".into();
                    return;
                }
                let lines = field.multiline();
                (Some(&mut field.input), lines)
            }
            _ => return,
        };
        let Some(input) = input else { return };
        let ok = match (key, paste) {
            (Some(k), _) => input.key(k, lines),
            (_, Some(s)) => input.insert(s, lines),
            _ => false,
        };
        if !ok {
            self.message = "Input rejected: control character or size limit".into();
        }
        if self.page == Page::Search {
            self.filter();
        }
    }

    fn key(&mut self, k: KeyEvent) -> bool {
        use KeyCode::*;
        use Page::*;
        self.message = "".into();
        let previous = self.reveal.take().map(|(what, _)| what);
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
        if !matches!(self.page, Login | Edit | Search | Export | Sheet)
            && k.modifiers.intersects(KeyModifiers::CONTROL | KeyModifiers::ALT)
        {
            return false;
        }
        match self.page {
            Login => match k.code {
                Esc => return true,
                Tab => self.focus = if self.focus < 3 { (self.focus + 1) % 3 } else { 0 },
                BackTab => self.focus = if self.focus < 3 { (self.focus + 2) % 3 } else { 2 },
                // Below the fields are the recent files.
                Down => self.focus = (self.focus + 1).min(2 + self.recent().count()),
                Up => self.focus = self.focus.saturating_sub(1),
                Enter if self.focus >= 3 => self.choose_recent(),
                Enter if self.focus == 2 => self.unlock(),
                Enter => self.focus = 2,
                _ if ctrl(k, 'n') => {
                    if self.job.is_some() {
                        self.message = "Wait for the previous operation".into();
                    } else {
                        self.open_sheet(sheet::Kind::Create);
                    }
                }
                _ => self.input(Some(k), None),
            },
            Waiting => {
                if k.code == Esc {
                    self.lock();
                }
            }
            Help => match k.code {
                Up | Down | PageUp | PageDown | Home | End | Char('j' | 'k') => {
                    let width = terminal::size().map_or(80, |s| usize::from(s.0));
                    let n = view::help_length(self, width);
                    navigate(k.code, &mut self.scroll, n);
                }
                _ => self.page = self.back,
            },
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
                            self.message = "Read only. Supply original credentials".into();
                        } else {
                            self.message = "Path is not UTF-8".into();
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
                        self.work("Verifying recovery copy...", move || {
                            Outcome::Restore(
                                kpz_ffi::desktop::recover(&source.path, &source.identity, &path).is_ok(),
                            )
                        });
                    }
                }
                _ => self.input(Some(k), None),
            },
            Edit => self.form_key(k),
            Sheet => {
                let Some(sheet) = &mut self.sheet else {
                    return false;
                };
                let n = sheet.rows.len();
                match k.code {
                    Esc => self.close_sheet(),
                    Enter => self.submit_sheet(),
                    _ if ctrl(k, 's') => self.submit_sheet(),
                    Tab | Down => sheet.focus = (sheet.focus + 1) % n,
                    BackTab | Up => sheet.focus = (sheet.focus + n - 1) % n,
                    Right | Char(' ') if sheet.turn(true) => {}
                    Left if sheet.turn(false) => {}
                    _ => self.input(Some(k), None),
                }
            }
            List => self.list_key(k.code, previous),
            Confirm => match k.code {
                Char('y') => self.answer(),
                Char('n') | Esc => {
                    let back = self.question.take().map(|q| q.back);
                    self.page = back.unwrap_or(self.back);
                }
                _ => {}
            },
            Entries | Groups | Detail => return self.browse_key(k.code, previous),
        }
        if !matches!(self.page, Detail | Help) {
            self.scroll = 0;
        }
        false
    }

    fn form_key(&mut self, k: KeyEvent) {
        use KeyCode::*;
        let Some(f) = &mut self.form else { return };
        let n = f.fields.len();
        let entry = matches!(f.target, Target::Entry(_) | Target::New(_));
        match k.code {
            Esc => {
                if f.dirty() {
                    self.ask(["Discard unsaved edits?"], Then::Discard);
                } else {
                    self.form = None;
                    self.page = self.back;
                }
            }
            Tab | Enter | Down => f.focus = (f.focus + 1) % n,
            BackTab | Up => f.focus = (f.focus + n - 1) % n,
            _ if ctrl(k, 's') => self.submit(),
            _ if ctrl(k, 'd') => f.toggle_removal(),
            _ if ctrl(k, 'n') && entry => self.open_sheet(sheet::Kind::FieldName),
            _ if ctrl(k, 'g') && entry => {
                if f.focused().is_some_and(|field| field.secret) {
                    self.open_sheet(sheet::Kind::Generator);
                } else {
                    self.message = "Go to the password or a protected field first".into();
                }
            }
            _ if ctrl(k, 't') && entry => {
                if let Some(r) = &self.reader
                    && let Err(msg) = f.toggle_protection(r)
                {
                    self.message = msg.into();
                }
            }
            _ => self.input(Some(k), None),
        }
    }

    fn browse_key(&mut self, code: KeyCode, previous: Option<Reveal>) -> bool {
        use KeyCode::*;
        use Page::*;
        if self.reader.is_none() {
            return false;
        }
        let groups = self.side.len();
        let on_entry = self.page != Groups && self.row().is_some();
        match code {
            Char('q') => return true,
            Char('?') => {
                self.go(Help);
                self.scroll = 0;
            }
            Char('/') => self.page = Search,
            Char('x') if self.recovery => self.page = Export,
            Char(ch @ ('n' | 'g' | 'r')) => self.edit(ch),
            Char('e') if on_entry => self.edit('e'),
            Char('d') if on_entry || self.page == Groups => self.delete(),
            Char('m') if on_entry || self.page == Groups => self.move_selected(),
            Char('u') => self.step(true),
            Char('U') => self.step(false),
            Char('E') => self.empty_bin(),
            Char('p') if on_entry => {
                self.show_detail();
                self.toggle(Reveal::Password, previous);
            }
            Char('t') if on_entry => {
                self.show_detail();
                self.toggle(Reveal::Code, previous);
            }
            Char(ch @ ('c' | 'h' | 'a')) if on_entry => {
                let Some(id) = self.row().map(|e| e.id.clone()) else {
                    return false;
                };
                self.open_list(match ch {
                    'c' => list::Kind::Values(id),
                    'h' => list::Kind::History(id),
                    _ => list::Kind::Attachments(id),
                });
            }
            Char('f') if on_entry => {
                if let Some(id) = self.editable() {
                    let on = !self.row().is_some_and(|e| fields::is_favorite(&e.tags));
                    self.propose(Change::Favorite { id, on }, []);
                }
            }
            Char('y') if on_entry => {
                if let Some(id) = self.editable() {
                    self.propose(Change::Duplicate(id), []);
                }
            }
            Char('o') if on_entry => {
                if let Some(id) = self.editable() {
                    let replace = self.row().is_some_and(|e| e.has_otp);
                    self.open_sheet(sheet::Kind::Code { id, replace });
                }
            }
            Char('w') => {
                if self.ready() {
                    self.open_list(list::Kind::Health);
                }
            }
            Char('X') => self.open_sheet(sheet::Kind::Csv),
            Char('s') => self.open_list(list::Kind::Sort),
            Char(',') => self.open_sheet(sheet::Kind::Preferences),
            Char(ch @ ('i' | 'K' | 'S')) => {
                if self.can_write() {
                    match ch {
                        'i' => self.open_sheet(sheet::Kind::Import),
                        'K' => self.open_sheet(sheet::Kind::Key),
                        _ => self.settings(),
                    }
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
            Enter | Right if self.row().is_some() => self.show_detail(),
            Left => self.page = Groups,
            code if self.page == Groups => {
                navigate(code, &mut self.group, groups);
                self.filter();
            }
            code if self.page == Detail => {
                let n = view::details(self).len();
                navigate(code, &mut self.scroll, n);
            }
            code => navigate(code, &mut self.selected, self.hits.len()),
        }
        if self.page == Entries || self.page == Groups {
            self.scroll = 0;
        }
        false
    }

    fn show_detail(&mut self) {
        if self.page != Page::Detail {
            self.scroll = 0;
        }
        self.page = Page::Detail;
    }
}

fn kind_name(kind: CommandKind) -> &'static str {
    use CommandKind::*;
    match kind {
        AddGroup => "New group",
        RenameGroup | EditGroup => "Edit group",
        MoveGroup => "Move group",
        DeleteGroup => "Delete group",
        AddEntry => "New entry",
        EditEntry => "Edit entry",
        MoveEntry => "Move entry",
        DeleteEntry => "Delete entry",
        DuplicateEntry => "Duplicate entry",
        RestoreHistory => "Restore a history version",
        DeleteHistory => "Delete a history version",
        EmptyRecycleBin => "Empty the recycle bin",
        SetDatabaseSettings | SetKdf | SetCipher | SetCompression => "Database settings",
        AddCustomIcon | RemoveCustomIcon => "Custom icon",
        ChangeCredentials => "Master key",
        CreatePasskey => "Passkey",
        SetUpOneTimeCode => "One-time code",
        ImportEntries => "Import",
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
mod tests;
