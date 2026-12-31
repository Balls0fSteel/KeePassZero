//! The listening Unix socket that `vaultbadger-proxy` connects to (D16), and a thread for each
//! browser. Nothing here touches GTK: the vault to answer from and every question go to the
//! main thread as [`Event`]s, and an event that is dropped there is a refusal.
//!
//! - **Folder and socket** belong to the user alone (0700 and 0600). The lock file beside the
//!   socket decides which process listens, so a socket found while holding it is stale.
//! - **Peer check:** same user (`SO_PEERCRED`), and the program must be the installed proxy.
//!   The second check is a speed bump against other programs of the same user, not a boundary.
//! - **Locked:** the connection stays and hears that the database is not opened. Nothing but
//!   that state leaves the app; every browser is told when it changes (D47).
//! - **Several processes:** one that waits for the socket with an open database holds
//!   [`waiting`], and an owner with nothing open gives the socket up for it.
//! - **Limits (as on the Mac and Windows):** 8 browsers, one open question per connection,
//!   4 overall, 1 MiB frames, two minutes without an answer is a refusal. One browser more
//!   drops the one that has been silent longest, never one with a request.
//!
//! Nothing here logs. Passkey account labels stay in the app.
use super::rules::{self, Found, Gate};
use gtk4::{gio, glib::IOCondition, prelude::*};
use kpz_browser::framing;
use kpz_ffi::{
    BrowserConsent, BrowserConsentKind, BrowserHost, BrowserHostError, BrowserPasskeyChoice,
    BrowserPasskeyRequest, BrowserPasskeySave, Vault,
};
use std::fs::{self, File};
use std::net::Shutdown;
use std::os::unix::fs::{DirBuilderExt, FileTypeExt, MetadataExt, OpenOptionsExt, PermissionsExt};
use std::os::unix::net::{UnixListener, UnixStream};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::mpsc::{self, Receiver, RecvTimeoutError, Sender};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError, Weak};
use std::time::{Duration, Instant};

const MAX_CLIENTS: usize = 8;
const MAX_QUESTIONS: usize = 4;
const LIMIT: Duration = Duration::from_secs(120);
/// How long a browser may be silent before its first request. After it there is no limit: the
/// extension does not come back by itself, so a browser left alone would need its Reload.
const IDLE: Duration = Duration::from_secs(60);
const TICK: Duration = Duration::from_millis(200);
/// How soon a waiting question notices a lock.
const POLL: Duration = Duration::from_millis(50);
/// How long one write may take: a reply, and what every browser is told.
const REPLY_LIMIT: Duration = Duration::from_secs(10);
const TELL_LIMIT: Duration = Duration::from_secs(1);
pub const UNKNOWN: &str = "Unknown process";
pub const UNVERIFIED: &str = "Unverified program";

/// The vault a connection talks to until it is locked or replaced, and the gate in front of it.
pub struct Binding {
    pub vault: Arc<Vault>,
    pub gate: Arc<Gate>,
}

pub enum Ask {
    Pairing {
        fingerprint: String,
    },
    Consent {
        kind: BrowserConsentKind,
        site: String,
        association: String,
    },
    Passkey(BrowserPasskeyRequest),
}

pub enum Answer {
    Pair(String),
    Consent(BrowserConsent),
    Passkey(BrowserPasskeyChoice),
}

/// Dropping `reply` refuses. Only an answer of the requested kind can approve.
pub struct Question {
    pub gate: Arc<Gate>,
    pub asked_by: String,
    pub ask: Ask,
    pub reply: Sender<Answer>,
    /// Gone once the browser's thread stopped waiting.
    pub waiting: Weak<()>,
}

/// One approved registration, bound to the exact vault that showed the prompt.
/// Dropping the sender refuses it. The receiver needs the verified replacement vault.
pub struct Registration {
    pub gate: Arc<Gate>,
    pub source: Weak<Vault>,
    pub save: Arc<BrowserPasskeySave>,
    pub reply: Sender<Arc<Vault>>,
    waiting: Weak<()>,
}

impl Registration {
    pub fn pending(&self) -> bool {
        self.waiting.strong_count() > 0 && self.save.remaining_ms() > 0
    }
}

pub enum Event {
    /// Which database answers? `None`: none is unlocked. Dropped: its window is busy.
    Bind(Sender<Option<Binding>>),
    /// The user clicked the extension while none was unlocked.
    Unlock,
    Question(Question),
    Register(Registration),
    /// The browser asked to lock this database.
    Lock(Arc<Gate>),
}

pub type Post = Arc<dyn Fn(Event) + Send + Sync>;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Refused {
    /// Another process of the user listens.
    InUse,
    Failed,
}

struct Client {
    stream: UnixStream,
    idle: Mutex<Option<Instant>>,
    served: AtomicBool,
    /// Asked two questions at once.
    dropped: AtomicBool,
    asking: AtomicBool,
    /// Held for a whole frame: a reply and an announcement come from two threads.
    writing: Mutex<()>,
    /// Has not heard yet that a database opened or that all are locked.
    untold: AtomicBool,
}

impl Client {
    /// Watch for a proxy that exits while the worker is waiting on the UI. Do not
    /// consume the next frame. Creating a GSocket changes the shared descriptor
    /// to nonblocking, so restore it before letting the notifier write again.
    fn watch_disconnect(&self) -> Option<impl Fn() -> bool + '_> {
        let _writing = lock(&self.writing);
        let watch = gio::Socket::from_fd(self.stream.try_clone().ok()?.into());
        self.stream.set_nonblocking(false).ok()?;
        let watch = watch.ok()?;
        let gone = IOCondition::ERR | IOCondition::HUP | IOCondition::NVAL;
        Some(move || {
            self.dropped.load(Ordering::SeqCst) || SocketExt::condition_check(&watch, gone).intersects(gone)
        })
    }
}

#[derive(Default)]
struct Shared {
    stopped: AtomicBool,
    /// Whether a database is open; what the browsers are told.
    open: AtomicBool,
    questions: AtomicUsize,
    clients: Mutex<Vec<Arc<Client>>>,
}

fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(PoisonError::into_inner)
}

/// Dropping it disconnects every browser and removes the socket.
pub struct Server {
    shared: Arc<Shared>,
    path: PathBuf,
    _owner: File,
}

/// The mark of a process that has an open database and waits for the socket at `path`. It
/// lasts as long as the file is held.
pub fn wait_for_turn(path: &Path) -> Option<File> {
    let file = turn(path)?;
    file.try_lock_shared().is_ok().then_some(file)
}

/// Whether another process holds that mark.
pub fn waiting(path: &Path) -> bool {
    turn(path).is_some_and(|f| matches!(f.try_lock(), Err(fs::TryLockError::WouldBlock)))
}

fn turn(path: &Path) -> Option<File> {
    let mut how = File::options();
    how.write(true).create(true).truncate(false).mode(0o600);
    how.open(path.with_extension("turn")).ok()
}

impl Server {
    /// Listen at `path`. Only the program at `proxy` may connect. `open`: a database is.
    pub fn start(path: &Path, proxy: PathBuf, open: bool, post: Post) -> Result<Self, Refused> {
        let fail = |_| Refused::Failed;
        let folder = path.parent().ok_or(Refused::Failed)?;
        fs::DirBuilder::new()
            .recursive(true)
            .mode(0o700)
            .create(folder)
            .map_err(fail)?;
        let meta = fs::symlink_metadata(folder).map_err(fail)?;
        let me = fs::metadata("/proc/self").map_err(fail)?.uid();
        if !meta.is_dir() || meta.uid() != me || meta.mode() & 0o077 != 0 {
            return Err(Refused::Failed);
        }
        let owner = File::options()
            .write(true)
            .create(true)
            .truncate(false)
            .mode(0o600)
            .open(path.with_extension("lock"))
            .map_err(fail)?;
        match owner.try_lock() {
            Ok(()) => {}
            Err(fs::TryLockError::WouldBlock) => return Err(Refused::InUse),
            Err(_) => return Err(Refused::Failed),
        }
        match fs::symlink_metadata(path) {
            Ok(old) if old.file_type().is_socket() => fs::remove_file(path).map_err(fail)?,
            Ok(_) => return Err(Refused::Failed),
            Err(_) => {}
        }
        let listener = UnixListener::bind(path).map_err(fail)?;
        let server = Self {
            shared: Arc::new(Shared {
                open: AtomicBool::new(open),
                ..Shared::default()
            }),
            path: path.into(),
            _owner: owner,
        };
        fs::set_permissions(path, fs::Permissions::from_mode(0o600)).map_err(fail)?;
        listener.set_nonblocking(true).map_err(fail)?;
        let shared = server.shared.clone();
        std::thread::Builder::new()
            .name("kpz-browser".into())
            .spawn(move || {
                let mut told = open;
                while !shared.stopped.load(Ordering::SeqCst) {
                    match listener.accept() {
                        Ok((stream, _)) => admit(&shared, stream, &proxy, &post),
                        Err(_) => std::thread::sleep(TICK),
                    }
                    shared.sweep();
                    shared.tell(&mut told);
                }
            })
            .map_err(fail)?;
        Ok(server)
    }

    /// Whether a database is open now. The browsers are told when it changes.
    pub fn set_open(&self, open: bool) {
        self.shared.open.store(open, Ordering::SeqCst);
    }
}

impl Drop for Server {
    fn drop(&mut self) {
        self.shared.stopped.store(true, Ordering::SeqCst);
        for client in lock(&self.shared.clients).iter() {
            let _ = client.stream.shutdown(Shutdown::Both);
        }
        let _ = fs::remove_file(&self.path);
    }
}

impl Shared {
    /// Tell the browsers when a database opened, or when none is open any more. `told`: what
    /// was so at the last look.
    fn tell(&self, told: &mut bool) {
        let now = self.open.load(Ordering::SeqCst);
        let changed = std::mem::replace(told, now) != now;
        let clients = lock(&self.clients).clone();
        for client in clients.iter().filter(|c| c.served.load(Ordering::SeqCst)) {
            if changed {
                client.untold.store(true, Ordering::SeqCst);
            }
            if !client.untold.load(Ordering::SeqCst) {
                continue;
            }
            // Never wait for a reply that its browser does not read: the next look tries again.
            let Ok(_whole) = client.writing.try_lock() else {
                continue;
            };
            client.untold.store(false, Ordering::SeqCst);
            let mut stream = &client.stream;
            let sent = stream.set_write_timeout(Some(TELL_LIMIT)).is_ok()
                && framing::write_message(&mut stream, kpz_browser::state_message(now)).is_ok()
                && stream.set_write_timeout(Some(REPLY_LIMIT)).is_ok();
            if !sent {
                // Perhaps half a frame: nothing may follow it.
                let _ = stream.shutdown(Shutdown::Both);
            }
        }
    }

    /// Disconnect what connected and never asked anything.
    fn sweep(&self) {
        for client in lock(&self.clients).iter() {
            if !client.served.load(Ordering::SeqCst) && lock(&client.idle).is_some_and(|t| t.elapsed() > IDLE)
            {
                let _ = client.stream.shutdown(Shutdown::Both);
            }
        }
    }
}

fn admit(shared: &Arc<Shared>, stream: UnixStream, proxy: &Path, post: &Post) {
    let Some(pid) = peer(&stream, proxy) else { return };
    let Ok(copy) = stream.try_clone() else { return };
    let client = Arc::new(Client {
        stream: copy,
        idle: Mutex::new(Some(Instant::now())),
        served: AtomicBool::default(),
        dropped: AtomicBool::default(),
        asking: AtomicBool::default(),
        writing: Mutex::default(),
        untold: AtomicBool::default(),
    });
    {
        let mut clients = lock(&shared.clients);
        if shared.stopped.load(Ordering::SeqCst) {
            return;
        }
        if clients.len() >= MAX_CLIENTS {
            // One that never asked anything first, else the one that has been silent longest.
            let silent = clients.iter().enumerate().filter_map(|(at, c)| {
                let since = (*lock(&c.idle))?;
                Some(((c.served.load(Ordering::SeqCst), since), at))
            });
            let Some((_, at)) = silent.min() else { return };
            let _ = clients.swap_remove(at).stream.shutdown(Shutdown::Both);
        }
        clients.push(client.clone());
    }
    let (state, own, post) = (shared.clone(), client.clone(), post.clone());
    let started = std::thread::Builder::new()
        .name("kpz-browser-client".into())
        .spawn(move || {
            serve(&state, &own, stream, pid, post);
            let _ = own.stream.shutdown(Shutdown::Both);
            lock(&state.clients).retain(|c| !Arc::ptr_eq(c, &own));
        });
    if started.is_err() {
        lock(&shared.clients).retain(|c| !Arc::ptr_eq(c, &client));
    }
}

/// The process at the other end, when it runs as this user and is the installed proxy.
fn peer(stream: &UnixStream, proxy: &Path) -> Option<i32> {
    let socket = gio::Socket::from_fd(stream.try_clone().ok()?.into()).ok()?;
    let peer = socket.credentials().ok()?;
    // Wrapping the shared socket made it non-blocking.
    stream.set_nonblocking(false).ok()?;
    stream.set_write_timeout(Some(REPLY_LIMIT)).ok()?;
    gio::Credentials::new().is_same_user(&peer).ok()?;
    let pid = peer.unix_pid().ok()?;
    let program = fs::read_link(format!("/proc/{pid}/exe")).ok()?;
    (program == fs::canonicalize(proxy).ok()?).then_some(pid)
}

/// Who started the proxy: the file name of its parent's program. Only a program that belongs
/// to the system can vouch for its name.
fn asked_by(pid: i32) -> String {
    let find = || {
        let status = fs::read_to_string(format!("/proc/{pid}/status")).ok()?;
        let parent = status.lines().find_map(|l| l.strip_prefix("PPid:"))?.trim();
        let program = fs::read_link(format!("/proc/{parent}/exe")).ok()?;
        let name: String = program
            .file_name()?
            .to_string_lossy()
            .chars()
            .filter(|c| !c.is_control())
            .take(60)
            .collect();
        let system = fs::metadata(&program).is_ok_and(|m| m.uid() == 0);
        Some(if system {
            name
        } else {
            format!("{UNVERIFIED}\n{name}")
        })
    };
    find().unwrap_or_else(|| UNKNOWN.into())
}

/// Wait for an answer; `None` when `stop` says so, the sender is gone or the time is over.
fn wait<T>(answer: &Receiver<T>, limit: Duration, stop: impl Fn() -> bool) -> Option<T> {
    let start = Instant::now();
    while start.elapsed() < limit && !stop() {
        match answer.recv_timeout(POLL) {
            Ok(value) => return (start.elapsed() < limit && !stop()).then_some(value),
            Err(RecvTimeoutError::Timeout) => {}
            Err(RecvTimeoutError::Disconnected) => return None,
        }
    }
    None
}

fn serve(shared: &Arc<Shared>, client: &Arc<Client>, mut stream: UnixStream, pid: i32, post: Post) {
    let stopped = || shared.stopped.load(Ordering::SeqCst);
    // The database that is open now, and the host that asks its window. No answer: it is saving
    // or locking.
    let find = || {
        let (tx, rx) = mpsc::channel();
        post(Event::Bind(tx));
        let Binding { vault, gate } = match wait(&rx, Duration::from_secs(10), stopped) {
            Some(Some(binding)) => binding,
            Some(None) => return Found::Locked,
            None => return Found::Busy,
        };
        let host = Arc::new(Host {
            shared: shared.clone(),
            client: client.clone(),
            gate: gate.clone(),
            source: Arc::downgrade(&vault),
            pid,
            post: post.clone(),
        });
        Found::Open { vault, gate, host }
    };
    let clicked = post.clone();
    let Some(mut session) = rules::Client::new(move || clicked(Event::Unlock)) else {
        return;
    };
    loop {
        lock(&client.idle).replace(Instant::now());
        let request = framing::read_message(&mut stream);
        lock(&client.idle).take();
        let Ok(Some(request)) = request else { return };
        let Some(reply) = session.answer(request, &find, &stopped) else {
            return;
        };
        if stopped() || client.dropped.load(Ordering::SeqCst) {
            return;
        }
        let sent = {
            let _whole = lock(&client.writing);
            framing::write_message(&mut stream, &reply)
        };
        if sent.is_err() {
            return;
        }
        client.served.store(true, Ordering::SeqCst);
    }
}

/// The app's side of one connection. Its callbacks run on the connection's thread.
struct Host {
    shared: Arc<Shared>,
    client: Arc<Client>,
    gate: Arc<Gate>,
    source: Weak<Vault>,
    pid: i32,
    post: Post,
}

impl Host {
    fn ask(&self, ask: Ask) -> Option<Answer> {
        if self.client.asking.swap(true, Ordering::SeqCst) {
            self.client.dropped.store(true, Ordering::SeqCst);
            return None;
        }
        let before = self.shared.questions.fetch_add(1, Ordering::SeqCst);
        let answer = (before < MAX_QUESTIONS).then(|| {
            let disconnected = self.client.watch_disconnect()?;
            let limit = match &ask {
                Ask::Passkey(r) => LIMIT.min(Duration::from_millis(u64::from(r.timeout_ms))),
                _ => LIMIT,
            };
            let (reply, answer) = mpsc::channel();
            let waiting = Arc::new(());
            (self.post)(Event::Question(Question {
                gate: self.gate.clone(),
                asked_by: asked_by(self.pid),
                ask,
                reply,
                waiting: Arc::downgrade(&waiting),
            }));
            wait(&answer, limit, || {
                !self.gate.is_open() || self.shared.stopped.load(Ordering::SeqCst) || disconnected()
            })
        });
        self.shared.questions.fetch_sub(1, Ordering::SeqCst);
        self.client.asking.store(false, Ordering::SeqCst);
        answer?
    }
}

impl BrowserHost for Host {
    fn approve_pairing(&self, fingerprint: String) -> Result<Option<String>, BrowserHostError> {
        Ok(match self.ask(Ask::Pairing { fingerprint }) {
            Some(Answer::Pair(name)) => Some(name),
            _ => None,
        })
    }

    fn consent(
        &self,
        kind: BrowserConsentKind,
        site: String,
        association: String,
    ) -> Result<BrowserConsent, BrowserHostError> {
        let answer = self.ask(Ask::Consent {
            kind,
            site,
            association,
        });
        Ok(match answer {
            Some(Answer::Consent(consent)) => consent,
            _ => BrowserConsent::Deny,
        })
    }

    fn choose_passkey(
        &self,
        request: BrowserPasskeyRequest,
    ) -> Result<Option<BrowserPasskeyChoice>, BrowserHostError> {
        Ok(match self.ask(Ask::Passkey(request)) {
            Some(Answer::Passkey(choice)) => Some(choice),
            _ => None,
        })
    }

    fn save_passkey(&self, save: Arc<BrowserPasskeySave>) -> Result<Option<Arc<Vault>>, BrowserHostError> {
        let Some(disconnected) = self.client.watch_disconnect() else {
            return Ok(None);
        };
        let stopped =
            || self.shared.stopped.load(Ordering::SeqCst) || disconnected() || save.remaining_ms() == 0;
        if stopped() || !self.gate.is_open() {
            return Ok(None);
        }
        let (reply, answer) = mpsc::channel();
        let waiting = Arc::new(());
        (self.post)(Event::Register(Registration {
            gate: self.gate.clone(),
            source: self.source.clone(),
            save: save.clone(),
            reply,
            waiting: Arc::downgrade(&waiting),
        }));
        // The save itself pauses and retires this gate. A lock or switch drops the
        // sender instead of delivering a replacement vault.
        let limit = Duration::from_millis(u64::from(save.remaining_ms()));
        Ok(wait(&answer, limit, stopped).filter(|vault| !vault.is_locked()))
    }

    /// The window sees the new revision by itself and saves.
    fn save_needed(&self) {}

    fn lock_requested(&self) {
        // At once: a request behind this one must not be served before the window locks.
        self.gate.pause();
        (self.post)(Event::Lock(self.gate.clone()));
    }

    /// The database was locked a moment ago and its window knows.
    fn unlock_requested(&self) {}
}
