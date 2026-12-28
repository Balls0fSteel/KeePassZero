//! The listening Unix socket that `keepasszero-proxy` connects to (D16), and a thread for each
//! browser. Nothing here touches GTK: the vault to answer from and every question go to the
//! main thread as [`Event`]s, and an event that is dropped there is a refusal.
//!
//! - **Folder and socket** belong to the user alone (0700 and 0600). The lock file beside the
//!   socket decides which process listens, so a socket found while holding it is stale.
//! - **Peer check:** same user (`SO_PEERCRED`), and the program must be the installed proxy.
//!   The second check is a speed bump against other programs of the same user, not a boundary.
//! - **Limits (as on the Mac and Windows):** 8 browsers, one open question per connection,
//!   4 overall, 1 MiB frames, two minutes without an answer is a refusal.
//!
//! Nothing here logs; no event carries a user name, title or path.
use super::rules::{Gate, NOT_OPENED};
use gtk4::{gio, prelude::*};
use kpz_browser::framing;
use kpz_ffi::{BrowserConnection, BrowserConsent, BrowserConsentKind, BrowserHost, BrowserHostError, Vault};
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
/// How long a browser may be silent, before its first request and after it.
const IDLE: (Duration, Duration) = (Duration::from_secs(60), Duration::from_secs(600));
const TICK: Duration = Duration::from_millis(200);
/// How long a request waits for a window that is saving or locking.
const CLOSED_WAIT: Duration = Duration::from_secs(3);
const CLOSED_POLL: Duration = Duration::from_millis(10);
/// How soon a waiting question notices a lock.
const POLL: Duration = Duration::from_millis(50);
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
}

/// A question to the user. `None`, or dropping `reply`, refuses. A pairing takes its name from
/// the answer; [`UNTIL_LOCKED`] is the lasting answer to a request.
pub struct Question {
    pub gate: Arc<Gate>,
    pub asked_by: String,
    pub ask: Ask,
    pub reply: Sender<Option<String>>,
    /// Gone once the browser's thread stopped waiting.
    pub waiting: Weak<()>,
}

/// The answer to a request that holds until the database locks (D44).
pub const UNTIL_LOCKED: &str = "until locked";

pub enum Event {
    Bind(Sender<Binding>),
    Question(Question),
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
}

#[derive(Default)]
struct Shared {
    stopped: AtomicBool,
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

impl Server {
    /// Listen at `path`. Only the program at `proxy` may connect.
    pub fn start(path: &Path, proxy: PathBuf, post: Post) -> Result<Self, Refused> {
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
            shared: Arc::default(),
            path: path.into(),
            _owner: owner,
        };
        fs::set_permissions(path, fs::Permissions::from_mode(0o600)).map_err(fail)?;
        listener.set_nonblocking(true).map_err(fail)?;
        let shared = server.shared.clone();
        std::thread::Builder::new()
            .name("kpz-browser".into())
            .spawn(move || {
                while !shared.stopped.load(Ordering::SeqCst) {
                    match listener.accept() {
                        Ok((stream, _)) => admit(&shared, stream, &proxy, &post),
                        Err(_) => std::thread::sleep(TICK),
                    }
                    shared.sweep();
                }
            })
            .map_err(fail)?;
        Ok(server)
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
    /// Disconnect silent browsers.
    fn sweep(&self) {
        for client in lock(&self.clients).iter() {
            let limit = if client.served.load(Ordering::SeqCst) {
                IDLE.1
            } else {
                IDLE.0
            };
            if lock(&client.idle).is_some_and(|t| t.elapsed() > limit) {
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
    });
    {
        let mut clients = lock(&shared.clients);
        if clients.len() >= MAX_CLIENTS || shared.stopped.load(Ordering::SeqCst) {
            return;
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
    stream.set_write_timeout(Some(Duration::from_secs(10))).ok()?;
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
            Ok(value) => return Some(value),
            Err(RecvTimeoutError::Timeout) => {}
            Err(RecvTimeoutError::Disconnected) => return None,
        }
    }
    None
}

fn serve(shared: &Arc<Shared>, client: &Arc<Client>, mut stream: UnixStream, pid: i32, post: Post) {
    let stopped = || shared.stopped.load(Ordering::SeqCst);
    // The database that is open now, and the host that asks its window.
    let bind = || {
        let (tx, rx) = mpsc::channel();
        post(Event::Bind(tx));
        let Binding { vault, gate } = wait(&rx, Duration::from_secs(10), stopped)?;
        let host = Arc::new(Host {
            shared: shared.clone(),
            client: client.clone(),
            gate: gate.clone(),
            pid,
            post: post.clone(),
        });
        Some((vault, gate, host))
    };
    let Some((vault, mut gate, host)) = bind() else {
        return;
    };
    let Ok(connection) = BrowserConnection::new(Some(vault), host) else {
        return;
    };
    loop {
        lock(&client.idle).replace(Instant::now());
        let request = framing::read_message(&mut stream);
        lock(&client.idle).take();
        let Ok(Some(request)) = request else { return };
        let since = Instant::now();
        let reply = loop {
            // Locked, or replaced by a save: go on with the database that is open now. The
            // connection stays, because the extension needs several clicks to notice a lost one.
            if gate.is_retired() {
                let Some((vault, new, host)) = bind() else { return };
                connection.attach(Some(vault), host);
                gate = new;
            }
            if let Some(_inside) = gate.enter() {
                break connection.handle(request);
            }
            if stopped() {
                return;
            }
            // The window is saving or locking, which is over in a moment.
            if since.elapsed() >= CLOSED_WAIT {
                break NOT_OPENED.to_vec();
            }
            std::thread::sleep(CLOSED_POLL);
        };
        if stopped()
            || client.dropped.load(Ordering::SeqCst)
            || framing::write_message(&mut stream, &reply).is_err()
        {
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
    pid: i32,
    post: Post,
}

impl Host {
    fn ask(&self, ask: Ask) -> Option<String> {
        if self.client.asking.swap(true, Ordering::SeqCst) {
            self.client.dropped.store(true, Ordering::SeqCst);
            return None;
        }
        let before = self.shared.questions.fetch_add(1, Ordering::SeqCst);
        let answer = (before < MAX_QUESTIONS).then(|| {
            let (reply, answer) = mpsc::channel();
            let waiting = Arc::new(());
            (self.post)(Event::Question(Question {
                gate: self.gate.clone(),
                asked_by: asked_by(self.pid),
                ask,
                reply,
                waiting: Arc::downgrade(&waiting),
            }));
            wait(&answer, LIMIT, || {
                !self.gate.is_open()
                    || self.shared.stopped.load(Ordering::SeqCst)
                    || self.client.dropped.load(Ordering::SeqCst)
            })
        });
        self.shared.questions.fetch_sub(1, Ordering::SeqCst);
        self.client.asking.store(false, Ordering::SeqCst);
        answer??
    }
}

impl BrowserHost for Host {
    fn approve_pairing(&self, fingerprint: String) -> Result<Option<String>, BrowserHostError> {
        Ok(self.ask(Ask::Pairing { fingerprint }))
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
        Ok(match answer.as_deref() {
            None => BrowserConsent::Deny,
            Some(UNTIL_LOCKED) => BrowserConsent::UntilLocked,
            Some(_) => BrowserConsent::Once,
        })
    }

    /// The window sees the new revision by itself and saves.
    fn save_needed(&self) {}

    fn lock_requested(&self) {
        (self.post)(Event::Lock(self.gate.clone()));
    }

    /// Nothing listens while no database is open, and this one was open a moment ago.
    fn unlock_requested(&self) {}
}
