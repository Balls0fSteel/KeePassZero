//! Browser support on Windows, app side (M8, D16, D24): a named-pipe server that
//! `vaultbadger-proxy` connects to. `browser_ui.rs` owns the one server of the process and
//! turns the [`BrowserEvent`]s into prompts and saves.
//!
//! - **Pipe:** `\\.\pipe\keepasszero-browser-<hash of the user's SID>` (see
//!   `kpz_browser::winpipe`). Created with a protected DACL that grants only the current
//!   user, `PIPE_REJECT_REMOTE_CLIENTS`, and `FILE_FLAG_FIRST_PIPE_INSTANCE` on the first
//!   instance, so a process that already owns the name makes [`PipeServer::start`] fail
//!   instead of receiving the browser's traffic.
//! - **Peer check:** for each client, `GetNamedPipeClientProcessId`, then the process's
//!   image path must equal the `vaultbadger-proxy.exe` next to this executable (both
//!   canonicalised). Anything else is disconnected before a `BrowserConnection` exists.
//!   Like the Mac's path check this is a speed bump against another program of the same
//!   user, not a boundary (the user's other processes can read the proxy's folder and the
//!   process id can be recycled); it is documented in `docs/SECURITY_DESIGN.md`.
//! - **Limits (as on the Mac):** 8 clients, one open question per connection (a second one
//!   denies both and drops the client), 4 open questions overall, 1 MiB frames checked
//!   before allocation, two minutes without an answer is a refusal.
//! - **Questions** leave as [`BrowserEvent`]s on a channel; the UI answers on the `reply`
//!   sender in the event. A dropped sender, a stopped server or an error is a refusal.
//!
//! Nothing here logs; no event or error carries a URL, user name, title or path.
#![allow(dead_code)] // some accessors are only used by tests

use std::io;
use std::path::{Path, PathBuf};
use std::ptr::null_mut;
use std::sync::atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering};
use std::sync::mpsc::{self, RecvTimeoutError, Sender};
use std::sync::{Arc, Mutex, OnceLock, PoisonError};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

use kpz_browser::framing;
use kpz_browser::winpipe::{self, Event, Pipe};
use kpz_ffi::desktop::browser_gate::{Client, Found, Gate};
use kpz_ffi::{
    BrowserConsent, BrowserConsentKind, BrowserHost, BrowserHostError, BrowserPasskeyChoice,
    BrowserPasskeyRequest, BrowserPasskeySave, BrowserVerification, Vault,
};
use windows_sys::Win32::Foundation::{
    CloseHandle, ERROR_ACCESS_DENIED, ERROR_PIPE_BUSY, FILETIME, GetLastError, HANDLE, INVALID_HANDLE_VALUE,
    LocalFree,
};
use windows_sys::Win32::Security::Authorization::ConvertStringSecurityDescriptorToSecurityDescriptorW;
use windows_sys::Win32::Security::SECURITY_ATTRIBUTES;
use windows_sys::Win32::Security::WinTrust::{
    WINTRUST_ACTION_GENERIC_VERIFY_V2, WINTRUST_DATA, WINTRUST_DATA_0, WINTRUST_FILE_INFO,
    WTD_CACHE_ONLY_URL_RETRIEVAL, WTD_CHOICE_FILE, WTD_REVOCATION_CHECK_NONE, WTD_REVOKE_NONE,
    WTD_STATEACTION_CLOSE, WTD_STATEACTION_VERIFY, WTD_UI_NONE, WinVerifyTrust,
};
use windows_sys::Win32::Storage::FileSystem::{
    FILE_FLAG_FIRST_PIPE_INSTANCE, FILE_FLAG_OVERLAPPED, PIPE_ACCESS_DUPLEX,
};
use windows_sys::Win32::Storage::FileSystem::{GetFileVersionInfoSizeW, GetFileVersionInfoW, VerQueryValueW};
use windows_sys::Win32::System::Diagnostics::ToolHelp::{
    CreateToolhelp32Snapshot, PROCESSENTRY32W, Process32FirstW, Process32NextW, TH32CS_SNAPPROCESS,
};
use windows_sys::Win32::System::Pipes::{
    CreateNamedPipeW, GetNamedPipeClientProcessId, PIPE_READMODE_BYTE, PIPE_REJECT_REMOTE_CLIENTS,
    PIPE_TYPE_BYTE, PIPE_WAIT, PeekNamedPipe,
};
use windows_sys::Win32::System::SystemInformation::GetSystemDirectoryW;
use windows_sys::Win32::System::Threading::{
    GetProcessTimes, OpenProcess, PROCESS_QUERY_LIMITED_INFORMATION, QueryFullProcessImageNameW,
};

pub const MAX_CLIENTS: usize = 8;
/// How long a browser may take to read a reply, and an announcement. The second is short because
/// the others wait for it; a pipe has room for it unless its browser stopped reading.
const REPLY_LIMIT: Duration = Duration::from_secs(10);
const TELL_LIMIT: Duration = Duration::from_secs(1);
pub const MAX_OPEN_PROMPTS: usize = 4;
pub const PROMPT_TIMEOUT: Duration = Duration::from_secs(120);
/// The name shown when the browser that started the proxy cannot be found.
pub const UNKNOWN_PROCESS: &str = "Unknown process";
/// The first line shown when the program that started the proxy is not verified (R5); its file
/// name follows on a second line.
pub const UNVERIFIED_PROGRAM: &str = "Unverified program";
/// A client that has not completed one request is dropped after this long without a complete
/// frame (R11). After the first there is no limit: the extension does not come back by itself,
/// so a browser left alone would need its Reload (D47).
pub const IDLE_BEFORE_FIRST: Duration = Duration::from_secs(60);
/// Instances that may exist at once: the clients, the one waiting, and some slack.
const MAX_INSTANCES: u32 = 16;
const PIPE_BUFFER: u32 = 64 * 1024;
const TICK: Duration = Duration::from_millis(200);
/// How often the idle watchdog looks at the clients.
const IDLE_CHECK: Duration = Duration::from_millis(500);

// ------------------------------------------------------------------ the UI-facing interface

/// What the server asks of the UI, and what it tells it. Questions block their connection's
/// thread (never the UI thread) until the UI answers on `reply`.
pub enum BrowserEvent {
    /// A new browser wants to pair. Answer the name to store the pairing under (an empty
    /// name is replaced by one made from the fingerprint) or `None` to refuse.
    Pairing {
        database: Arc<Vault>,
        gate: Arc<Gate>,
        asked_by: String,
        fingerprint: String,
        reply: Sender<Option<String>>,
    },
    /// Allow this request? `site` is `scheme://host[:port]`.
    Consent {
        database: Arc<Vault>,
        gate: Arc<Gate>,
        asked_by: String,
        kind: BrowserConsentKind,
        site: String,
        association: String,
        reply: Sender<BrowserConsent>,
    },
    /// One registration or assertion. The prompt expires even while queued.
    Passkey {
        database: Arc<Vault>,
        gate: Arc<Gate>,
        asked_by: String,
        request: BrowserPasskeyRequest,
        deadline: Instant,
        waiting: std::sync::Weak<()>,
        reply: Sender<Option<BrowserPasskeyChoice>>,
    },
    /// Registration must reach the verified file before the website gets a credential.
    SavePasskey(PasskeyWrite),
    /// The browser changed the database (a pairing or a saved login): save it.
    SaveNeeded { database: Arc<Vault>, gate: Arc<Gate> },
    /// The browser asked to lock the database: save unsaved changes, then lock.
    LockRequested { database: Arc<Vault>, gate: Arc<Gate> },
    /// The user clicked the extension while no database was open: show the unlock window.
    UnlockRequested,
}

/// Bound to the session that approved creation. Dropping this event without
/// answering refuses registration, including on lock or window teardown.
pub struct PasskeyWrite {
    pub database: Arc<Vault>,
    pub gate: Arc<Gate>,
    pub save: Arc<BrowserPasskeySave>,
    waiting: std::sync::Weak<()>,
    pub reply: Sender<Option<Arc<Vault>>>,
}

impl PasskeyWrite {
    pub fn live(&self) -> bool {
        self.waiting.strong_count() != 0 && self.save.remaining_ms() > 0
    }
}

/// The database a connection talks to and the gate of its window (see `browser_gate`).
#[derive(Clone)]
pub struct Binding {
    pub vault: Arc<Vault>,
    pub gate: Arc<Gate>,
}

/// Which database a connection talks to now.
pub enum Current {
    /// The unlocked one used last.
    Open(Binding),
    /// One is unlocked, but its window is saving, locking or closing: over in a moment.
    Busy,
    /// None is unlocked. Every request is answered with "Database not opened", and the next
    /// request looks again.
    Locked,
}

pub type VaultProvider = Arc<dyn Fn() -> Current + Send + Sync>;

pub struct ServerConfig {
    /// `\\.\pipe\...`; use [`ServerConfig::for_current_user`] outside tests.
    pub pipe_name: String,
    /// The only program allowed to connect: `vaultbadger-proxy.exe`.
    pub proxy_path: PathBuf,
    pub vault: VaultProvider,
    pub events: Sender<BrowserEvent>,
    pub prompt_timeout: Duration,
}

impl ServerConfig {
    /// The pipe of the current user and the proxy next to the running executable.
    pub fn for_current_user(vault: VaultProvider, events: Sender<BrowserEvent>) -> io::Result<Self> {
        Ok(ServerConfig {
            pipe_name: winpipe::pipe_name()?,
            proxy_path: default_proxy_path()?,
            vault,
            events,
            prompt_timeout: PROMPT_TIMEOUT,
        })
    }
}

/// The proxy in the folder of the running executable: `vaultbadger-proxy.exe` (the installed and
/// MSIX layout), or, for the portable download `vaultbadger-windows-<version>-<arch>.exe`, the
/// file `vaultbadger-proxy-<version>-<arch>.exe` released beside it. The first that exists;
/// when none does, the first name (so messages and tests have a path to name).
pub fn default_proxy_path() -> io::Result<PathBuf> {
    let exe = std::env::current_exe()?;
    Ok(proxy_beside(&exe, &|p| p.is_file()))
}

/// The candidates for the proxy beside `exe`, best first.
fn proxy_candidates(exe: &Path) -> Vec<PathBuf> {
    let dir = exe.parent().map(Path::to_path_buf).unwrap_or_default();
    let mut names = vec![super::edition::installed_helpers(exe).0.to_owned()];
    if let Some(rest) = exe
        .file_stem()
        .and_then(|s| s.to_str())
        .and_then(|s| s.strip_prefix("vaultbadger-windows-"))
        .filter(|rest| !rest.is_empty())
    {
        names.push(format!("vaultbadger-proxy-{rest}.exe"));
    }
    names.into_iter().map(|n| dir.join(n)).collect()
}

fn proxy_beside(exe: &Path, exists: &dyn Fn(&Path) -> bool) -> PathBuf {
    let candidates = proxy_candidates(exe);
    candidates
        .iter()
        .find(|p| exists(p))
        .or(candidates.first())
        .cloned()
        .unwrap_or_default()
}

// ------------------------------------------------------------------ the server

struct Shared {
    stopped: AtomicBool,
    next_id: AtomicU64,
    open_prompts: AtomicUsize,
    clients: Mutex<Vec<(u64, Pipe, Arc<Activity>)>>,
    /// How long a client may send nothing before its first request.
    idle_limit: Mutex<Duration>,
    threads: Mutex<Vec<JoinHandle<()>>>,
}

impl Shared {
    fn new() -> Arc<Self> {
        Arc::new(Shared {
            stopped: AtomicBool::new(false),
            next_id: AtomicU64::new(1),
            open_prompts: AtomicUsize::new(0),
            clients: Mutex::new(Vec::new()),
            idle_limit: Mutex::new(IDLE_BEFORE_FIRST),
            threads: Mutex::new(Vec::new()),
        })
    }
}

/// Whether a client waits for its next frame, and since when (R11).
struct Activity {
    idle_since: Mutex<Option<Instant>>,
    served: AtomicBool,
    /// Held for a whole frame: a reply and an announcement come from two threads.
    writing: Mutex<()>,
    /// Has not heard yet that a database opened or that all are locked.
    untold: AtomicBool,
}

impl Activity {
    fn new() -> Arc<Self> {
        Arc::new(Activity {
            idle_since: Mutex::new(Some(Instant::now())),
            served: AtomicBool::new(false),
            writing: Mutex::new(()),
            untold: AtomicBool::new(false),
        })
    }
    fn set_idle(&self, idle: bool) {
        *lock(&self.idle_since) = idle.then(Instant::now);
    }
    fn idle_since(&self) -> Option<Instant> {
        *lock(&self.idle_since)
    }
}

fn lock<T>(m: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    m.lock().unwrap_or_else(PoisonError::into_inner)
}

/// The listening pipe. [`stop`](PipeServer::stop) (also on drop) disconnects every client.
pub struct PipeServer {
    shared: Arc<Shared>,
    stop: Arc<Event>,
    accept: Option<JoinHandle<()>>,
}

impl PipeServer {
    /// Create the pipe and start listening. Fails with `AddrInUse` when something else owns
    /// the pipe name, `NotFound` when the proxy is not at `proxy_path`.
    pub fn start(config: ServerConfig) -> io::Result<PipeServer> {
        let expected = std::fs::canonicalize(&config.proxy_path)?;
        let sd = SecurityDescriptor::current_user_only()?;
        let wname = winpipe::wide(&config.pipe_name);
        let first = create_instance(&wname, &sd, true)?;
        let shared = Shared::new();
        let stop = Arc::new(Event::new()?);
        let vault = config.vault.clone();
        let accept = {
            let shared = shared.clone();
            let stop = stop.clone();
            thread::Builder::new()
                .name("kpz-browser-accept".into())
                .spawn(move || accept_loop(&config, &expected, &wname, &sd, first, &shared, &stop))?
        };
        // Own the listener before starting the watchdog. If spawning fails,
        // Drop stops the pipe before the UI turns Browser support back off.
        let server = PipeServer {
            shared,
            stop,
            accept: Some(accept),
        };
        let watchdog = {
            let vault = vault.clone();
            let shared = server.shared.clone();
            let stop = server.stop.clone();
            let mut open = matches!(vault(), Current::Open(_));
            thread::Builder::new()
                .name("kpz-browser-idle".into())
                .spawn(move || {
                    while !stop.wait(IDLE_CHECK) && !shared.stopped.load(Ordering::SeqCst) {
                        drop_idle_clients(&shared);
                        tell_changes(&shared, &vault, &mut open);
                    }
                })?
        };
        lock(&server.shared.threads).push(watchdog);
        Ok(server)
    }

    /// Replace the idle limit (tests).
    pub fn set_idle_limit(&self, limit: Duration) {
        *lock(&self.shared.idle_limit) = limit;
    }

    /// Stop listening, disconnect every client and wait for the threads. Open questions are
    /// refused.
    pub fn stop(&mut self) {
        self.shared.stopped.store(true, Ordering::SeqCst);
        self.stop.set();
        if let Some(h) = self.accept.take() {
            let _ = h.join();
        }
        for (_, pipe, _) in lock(&self.shared.clients).iter() {
            pipe.shutdown();
            pipe.disconnect();
        }
        let handles: Vec<_> = lock(&self.shared.threads).drain(..).collect();
        for h in handles {
            let _ = h.join();
        }
    }

    /// Whether the accept thread still listens.
    pub fn accepting(&self) -> bool {
        self.accept.as_ref().is_some_and(|h| !h.is_finished())
    }

    /// A proxy merely opening the pipe is not evidence of extension traffic.
    pub fn has_answered_client(&self) -> bool {
        lock(&self.shared.clients)
            .iter()
            .any(|(_, _, a)| a.served.load(Ordering::SeqCst))
    }

    /// How many clients are connected.
    pub fn client_count(&self) -> usize {
        lock(&self.shared.clients).len()
    }
}

impl Drop for PipeServer {
    fn drop(&mut self) {
        self.stop();
    }
}

fn accept_loop(
    config: &ServerConfig,
    expected: &Path,
    wname: &[u16],
    sd: &SecurityDescriptor,
    first: Pipe,
    shared: &Arc<Shared>,
    stop: &Event,
) {
    let mut waiting = first;
    let mut failures = 0u32;
    while !shared.stopped.load(Ordering::SeqCst) {
        match waiting.wait_connect(stop) {
            Ok(true) => failures = 0,
            // Only the stop event ends the loop.
            Ok(false) => break,
            // A client that connected and left at once: reset the instance and listen again
            // without a pause, so the next client does not find the pipe busy.
            Err(e) if e.kind() == io::ErrorKind::BrokenPipe => {
                waiting.disconnect();
                continue;
            }
            Err(_) => {
                // A failed wait is not the end of browser support. Reset the instance and
                // listen again; after repeated failures make a fresh instance and back off.
                if shared.stopped.load(Ordering::SeqCst) {
                    break;
                }
                waiting.disconnect();
                failures = failures.saturating_add(1);
                if failures >= 3 {
                    if let Ok(fresh) = create_instance(wname, sd, false) {
                        waiting = fresh;
                    }
                    if stop.wait(TICK) {
                        break;
                    }
                }
                continue;
            }
        }
        let client = waiting;
        // The next instance first, so a second browser never finds the pipe busy.
        waiting = loop {
            if shared.stopped.load(Ordering::SeqCst) {
                break None;
            }
            match create_instance(wname, sd, false) {
                Ok(p) => break Some(p),
                Err(_) => thread::sleep(TICK),
            }
        }
        .unwrap_or_else(|| client.clone());
        if shared.stopped.load(Ordering::SeqCst) {
            client.disconnect();
            break;
        }
        admit(config, expected, shared, client);
    }
}

/// Peer check, limits, then a thread for the client. Anything refused is disconnected here.
fn admit(config: &ServerConfig, expected: &Path, shared: &Arc<Shared>, client: Pipe) {
    // Only the path check runs on this thread. Naming the program behind the proxy reads the
    // process list and verifies a signature, which can take seconds on a busy machine: done
    // here it kept every other browser waiting, so it is left until a question needs it.
    let Some(pid) = peer_of(&client, expected) else {
        client.disconnect();
        return;
    };
    let id = shared.next_id.fetch_add(1, Ordering::SeqCst);
    let activity = Activity::new();
    {
        let mut clients = lock(&shared.clients);
        if clients.len() >= MAX_CLIENTS {
            // Full: make room by dropping one that never asked anything, else the client that
            // has waited longest for its next frame. When every client is busy with a question, the newcomer is refused.
            let oldest = clients
                .iter()
                .enumerate()
                .filter_map(|(i, (_, _, a))| Some(((a.served.load(Ordering::SeqCst), a.idle_since()?), i)))
                .min()
                .map(|(_, i)| i);
            let Some(index) = oldest else {
                drop(clients);
                client.disconnect();
                return;
            };
            let (_, evicted, _) = clients.remove(index);
            evicted.shutdown();
            evicted.disconnect();
        }
        clients.push((id, client.clone(), activity.clone()));
    }
    let events = config.events.clone();
    let vault = config.vault.clone();
    let timeout = config.prompt_timeout;
    let shared2 = shared.clone();
    let handle = thread::Builder::new()
        .name("kpz-browser-client".into())
        .spawn(move || {
            serve(&shared2, &client, &activity, pid, &vault, events, timeout);
            client.shutdown();
            client.disconnect();
            lock(&shared2.clients).retain(|(i, _, _)| *i != id);
        });
    let mut threads = lock(&shared.threads);
    threads.retain(|h| !h.is_finished());
    match handle {
        Ok(h) => threads.push(h),
        Err(_) => lock(&shared.clients).retain(|(i, _, _)| *i != id),
    }
}

#[allow(clippy::too_many_arguments)]
fn serve(
    shared: &Arc<Shared>,
    pipe: &Pipe,
    activity: &Activity,
    pid: u32,
    vault: &VaultProvider,
    events: Sender<BrowserEvent>,
    timeout: Duration,
) {
    let state = Arc::new(ConnState::default());
    let asked_by = Arc::new(OnceLock::new());
    let unlock = events.clone();
    let client = Client::new(move || {
        let _ = unlock.send(BrowserEvent::UnlockRequested);
    });
    let Some(mut client) = client else { return };
    let find = || match vault() {
        Current::Open(Binding { vault, gate }) => Found::Open {
            host: Arc::new(PromptHost {
                shared: shared.clone(),
                state: state.clone(),
                pipe: Some(pipe.clone()),
                events: events.clone(),
                vault: vault.clone(),
                gate: gate.clone(),
                pid,
                asked_by: asked_by.clone(),
                timeout,
            }),
            vault,
            gate,
        },
        Current::Busy => Found::Busy,
        Current::Locked => Found::Locked,
    };
    let stopped = || shared.stopped.load(Ordering::SeqCst);
    let mut reader = pipe.clone();
    loop {
        activity.set_idle(true);
        let read = framing::read_message(&mut reader);
        activity.set_idle(false);
        let Ok(Some(request)) = read else { break };
        let Some(reply) = client.answer(request, &find, &stopped) else {
            return;
        };
        if state.dropped.load(Ordering::SeqCst) || stopped() {
            return;
        }
        let sent = {
            let _whole = lock(&activity.writing);
            framing::write_message(&mut pipe.writer(REPLY_LIMIT), &reply)
        };
        if sent.is_err() {
            return;
        }
        activity.served.store(true, Ordering::SeqCst);
    }
}

/// Tell the browsers when a database opened, or when none is open any more. `open`: whether one
/// was at the last look. A save is no lock, and a database counts as open once its gate is: the
/// extension asks again at once.
fn tell_changes(shared: &Shared, vault: &VaultProvider, open: &mut bool) {
    let now = match vault() {
        Current::Open(_) => true,
        Current::Locked => false,
        Current::Busy => return,
    };
    let changed = std::mem::replace(open, now) != now;
    let served: Vec<_> = (lock(&shared.clients).iter())
        .filter(|(_, _, activity)| activity.served.load(Ordering::SeqCst))
        .map(|(_, pipe, activity)| (pipe.clone(), activity.clone()))
        .collect();
    for (pipe, activity) in served {
        if changed {
            activity.untold.store(true, Ordering::SeqCst);
        }
        if !activity.untold.load(Ordering::SeqCst) {
            continue;
        }
        // Never wait for a reply that its browser does not read: the next look tries again.
        let Ok(_whole) = activity.writing.try_lock() else {
            continue;
        };
        activity.untold.store(false, Ordering::SeqCst);
        if framing::write_message(&mut pipe.writer(TELL_LIMIT), kpz_browser::state_message(now)).is_err() {
            // Perhaps half a frame: nothing may follow it.
            pipe.shutdown();
            pipe.disconnect();
        }
    }
}

/// Disconnect every client that connected and never asked anything (R11).
fn drop_idle_clients(shared: &Shared) {
    let limit = *lock(&shared.idle_limit);
    let now = Instant::now();
    for (_, pipe, activity) in lock(&shared.clients).iter() {
        let silent = || (activity.idle_since()).is_some_and(|t| now.duration_since(t) > limit);
        if !activity.served.load(Ordering::SeqCst) && silent() {
            pipe.shutdown();
            pipe.disconnect();
        }
    }
}

// ------------------------------------------------------------------ questions

#[derive(Default)]
struct ConnState {
    open: AtomicUsize,
    dropped: AtomicBool,
}

/// Counts one open question against the connection and the server; undone on drop.
struct Slot<'a> {
    state: &'a ConnState,
    shared: &'a Shared,
    counted_total: bool,
}

impl Drop for Slot<'_> {
    fn drop(&mut self) {
        self.state.open.fetch_sub(1, Ordering::SeqCst);
        if self.counted_total {
            self.shared.open_prompts.fetch_sub(1, Ordering::SeqCst);
        }
    }
}

/// The `BrowserHost` of one connection: turns the callbacks into [`BrowserEvent`]s.
struct PromptHost {
    shared: Arc<Shared>,
    state: Arc<ConnState>,
    /// Absent only in tests that drive the prompt host directly.
    pipe: Option<Pipe>,
    events: Sender<BrowserEvent>,
    vault: Arc<Vault>,
    gate: Arc<Gate>,
    /// The proxy's process id.
    pid: u32,
    /// Who started it, found when the first question is asked.
    asked_by: Arc<OnceLock<String>>,
    timeout: Duration,
}

impl PromptHost {
    fn disconnected(&self) -> bool {
        self.shared.stopped.load(Ordering::SeqCst)
            || self.state.dropped.load(Ordering::SeqCst)
            || self.pipe.as_ref().is_some_and(|pipe| {
                // SAFETY: the live Pipe owns an overlapped handle. Peek with
                // no buffer so the next request stays in the pipe.
                unsafe {
                    PeekNamedPipe(pipe.as_raw(), null_mut(), 0, null_mut(), null_mut(), null_mut()) == 0
                }
            })
    }

    fn asked_by(&self) -> String {
        self.asked_by
            .get_or_init(|| parent_name(self.pid).unwrap_or_else(|| UNKNOWN_PROCESS.to_owned()))
            .clone()
    }

    /// Ask the UI; `None` is a refusal (limit, timeout, stop, no UI).
    fn ask<T>(&self, deadline: Instant, make: impl FnOnce(Sender<T>) -> BrowserEvent) -> Option<T> {
        if !self.gate.is_open() {
            return None;
        }
        let before = self.state.open.fetch_add(1, Ordering::SeqCst);
        let mut slot = Slot {
            state: &self.state,
            shared: &self.shared,
            counted_total: false,
        };
        if before >= 1 {
            // A second question at once: refuse both and drop the client.
            self.state.dropped.store(true, Ordering::SeqCst);
            return None;
        }
        slot.counted_total = true;
        if self.shared.open_prompts.fetch_add(1, Ordering::SeqCst) >= MAX_OPEN_PROMPTS {
            return None;
        }
        let (tx, rx) = mpsc::channel();
        self.events.send(make(tx)).ok()?;
        loop {
            if self.disconnected() {
                return None;
            }
            if !self.gate.is_open() {
                // An answer that is already here still counts.
                return rx.try_recv().ok();
            }
            let left = deadline.checked_duration_since(Instant::now())?;
            match rx.recv_timeout(left.min(TICK)) {
                Ok(v) => return Some(v),
                Err(RecvTimeoutError::Timeout) => {}
                Err(RecvTimeoutError::Disconnected) => return None,
            }
        }
    }
}

impl BrowserHost for PromptHost {
    fn approve_pairing(&self, fingerprint: String) -> Result<Option<String>, BrowserHostError> {
        Ok(self
            .ask(Instant::now() + self.timeout, |reply| BrowserEvent::Pairing {
                database: self.vault.clone(),
                gate: self.gate.clone(),
                asked_by: self.asked_by(),
                fingerprint,
                reply,
            })
            .flatten())
    }

    fn consent(
        &self,
        kind: BrowserConsentKind,
        site: String,
        association: String,
    ) -> Result<BrowserConsent, BrowserHostError> {
        Ok(self
            .ask(Instant::now() + self.timeout, |reply| BrowserEvent::Consent {
                database: self.vault.clone(),
                gate: self.gate.clone(),
                asked_by: self.asked_by(),
                kind,
                site,
                association,
                reply,
            })
            .unwrap_or(BrowserConsent::Deny))
    }

    fn choose_passkey(
        &self,
        request: BrowserPasskeyRequest,
    ) -> Result<Option<BrowserPasskeyChoice>, BrowserHostError> {
        let count = request.accounts.len();
        if count == 0 || request.timeout_ms == 0 {
            return Ok(None);
        }
        let required = request.verification == BrowserVerification::Required;
        let deadline = Instant::now() + self.timeout.min(Duration::from_millis(request.timeout_ms.into()));
        // The last strong reference goes away when this call returns for any reason,
        // including a stopped server or a client dropped while a dialog is open.
        let waiting = Arc::new(());
        let choice = self
            .ask(deadline, |reply| BrowserEvent::Passkey {
                database: self.vault.clone(),
                gate: self.gate.clone(),
                asked_by: self.asked_by(),
                request,
                deadline,
                waiting: Arc::downgrade(&waiting),
                reply,
            })
            .flatten();
        Ok(choice.filter(|answer| {
            (answer.index as usize) < count
                && (!required || answer.verified)
                && Instant::now() < deadline
                && self.gate.is_open()
                && !self.disconnected()
        }))
    }

    fn save_passkey(&self, save: Arc<BrowserPasskeySave>) -> Result<Option<Arc<Vault>>, BrowserHostError> {
        let cancelled = || self.disconnected() || save.remaining_ms() == 0;
        if !self.gate.is_open() || cancelled() {
            return Ok(None);
        }
        let waiting = Arc::new(());
        let (reply, receive) = mpsc::channel();
        let event = BrowserEvent::SavePasskey(PasskeyWrite {
            database: self.vault.clone(),
            gate: self.gate.clone(),
            save: save.clone(),
            waiting: Arc::downgrade(&waiting),
            reply,
        });
        if self.events.send(event).is_err() {
            return Ok(None);
        }
        // The client has left the gate. The write must pause it and success
        // retires it, so neither of those transitions cancels this wait.
        while !cancelled() {
            let left = Duration::from_millis(save.remaining_ms().into());
            match receive.recv_timeout(left.min(TICK)) {
                Ok(saved) => return Ok(saved.filter(|v| !cancelled() && !v.is_locked())),
                Err(RecvTimeoutError::Disconnected) => break,
                Err(RecvTimeoutError::Timeout) => {}
            }
        }
        Ok(None)
    }

    fn save_needed(&self) {
        let _ = self.events.send(BrowserEvent::SaveNeeded {
            database: self.vault.clone(),
            gate: self.gate.clone(),
        });
    }

    fn lock_requested(&self) {
        let _ = self.events.send(BrowserEvent::LockRequested {
            database: self.vault.clone(),
            gate: self.gate.clone(),
        });
    }

    /// The database was locked a moment ago and its window knows.
    fn unlock_requested(&self) {}
}

// ------------------------------------------------------------------ the pipe and its DACL

/// A security descriptor that grants the current user alone (protected: nothing inherited,
/// no Everyone, no Authenticated Users, no SYSTEM or administrators).
struct SecurityDescriptor(*mut core::ffi::c_void);

// SAFETY: immutable after creation.
unsafe impl Send for SecurityDescriptor {}
unsafe impl Sync for SecurityDescriptor {}

impl SecurityDescriptor {
    fn current_user_only() -> io::Result<Self> {
        let sddl = format!("D:P(A;;GA;;;{})", winpipe::current_user_sid()?);
        let wide = winpipe::wide(&sddl);
        let mut sd = null_mut();
        // SAFETY: valid string and out pointer; the result is freed in `drop`.
        let ok = unsafe {
            ConvertStringSecurityDescriptorToSecurityDescriptorW(wide.as_ptr(), 1, &mut sd, null_mut())
        };
        if ok == 0 {
            // SAFETY: plain call.
            return Err(io::Error::from_raw_os_error(unsafe { GetLastError() } as i32));
        }
        Ok(SecurityDescriptor(sd))
    }
}

impl Drop for SecurityDescriptor {
    fn drop(&mut self) {
        // SAFETY: allocated by the conversion call with LocalAlloc.
        unsafe { LocalFree(self.0) };
    }
}

fn create_instance(wname: &[u16], sd: &SecurityDescriptor, first: bool) -> io::Result<Pipe> {
    let attributes = SECURITY_ATTRIBUTES {
        nLength: std::mem::size_of::<SECURITY_ATTRIBUTES>() as u32,
        lpSecurityDescriptor: sd.0,
        bInheritHandle: 0,
    };
    let mut open_mode = PIPE_ACCESS_DUPLEX | FILE_FLAG_OVERLAPPED;
    if first {
        open_mode |= FILE_FLAG_FIRST_PIPE_INSTANCE;
    }
    // SAFETY: valid name and attributes; the handle becomes the Pipe's.
    let h = unsafe {
        CreateNamedPipeW(
            wname.as_ptr(),
            open_mode,
            PIPE_TYPE_BYTE | PIPE_READMODE_BYTE | PIPE_WAIT | PIPE_REJECT_REMOTE_CLIENTS,
            MAX_INSTANCES,
            PIPE_BUFFER,
            PIPE_BUFFER,
            0,
            &attributes,
        )
    };
    if h == INVALID_HANDLE_VALUE {
        // SAFETY: plain call.
        let code = unsafe { GetLastError() };
        return Err(match code {
            // The name is taken by another process (or another user: the DACL stops us
            // from joining it).
            ERROR_ACCESS_DENIED | ERROR_PIPE_BUSY => io::Error::from(io::ErrorKind::AddrInUse),
            c => io::Error::from_raw_os_error(c as i32),
        });
    }
    // SAFETY: an overlapped pipe handle we own.
    Ok(unsafe { Pipe::from_raw(h) })
}

// ------------------------------------------------------------------ peers

/// The process id of the client of `pipe`, when it is the expected proxy.
fn peer_of(pipe: &Pipe, expected: &Path) -> Option<u32> {
    let mut pid = 0u32;
    // SAFETY: valid server handle, valid out pointer.
    if unsafe { GetNamedPipeClientProcessId(pipe.as_raw(), &mut pid) } == 0 || pid == 0 {
        return None;
    }
    let image = process_image(pid)?;
    same_path(&image, expected).then_some(pid)
}

/// Canonical comparison of two paths (Windows paths ignore case).
pub fn same_path(a: &Path, b: &Path) -> bool {
    let (Ok(a), Ok(b)) = (std::fs::canonicalize(a), std::fs::canonicalize(b)) else {
        return false;
    };
    a.to_string_lossy().to_lowercase() == b.to_string_lossy().to_lowercase()
}

fn process_image(pid: u32) -> Option<PathBuf> {
    // SAFETY: plain calls; the handle is closed below.
    let h = unsafe { OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, pid) };
    if h.is_null() {
        return None;
    }
    let mut buf = vec![0u16; 32768];
    let mut len = buf.len() as u32;
    // SAFETY: `buf` holds `len` characters.
    let ok = unsafe { QueryFullProcessImageNameW(h, 0, buf.as_mut_ptr(), &mut len) };
    // SAFETY: opened above.
    unsafe { CloseHandle(h) };
    if ok == 0 {
        return None;
    }
    buf.truncate(len as usize);
    Some(PathBuf::from(String::from_utf16_lossy(&buf)))
}

/// What the prompts say about the program that started the proxy (R5). The proxy's own
/// command line and the parent's file name are chosen by whoever launched it, so a name is
/// shown only when the parent's executable carries a valid Authenticode signature (checked
/// with `WinVerifyTrust`, without any network access); the name then comes from the version
/// resource of that signed file. Otherwise: [`UNVERIFIED_PROGRAM`] and the file name on a
/// second line, or [`UNKNOWN_PROCESS`] when there is no parent at all.
fn parent_name(pid: u32) -> Option<String> {
    let (parent, file_name) = parent_of(pid)?;
    let Some(image) = process_image(parent).filter(|_| started_before(parent, pid)) else {
        return Some(unverified(&file_name));
    };
    // Chrome and Edge start the proxy through the system's command interpreter, so the program
    // above that one is asked for. A name still needs that program's own signature.
    let (image, file_name) = match command_interpreter().filter(|c| same_path(c, &image)) {
        Some(_) => parent_of(parent)
            .filter(|(above, _)| started_before(*above, parent))
            .and_then(|(above, name)| Some((process_image(above)?, name)))
            .unwrap_or((image, file_name)),
        None => (image, file_name),
    };
    if authenticode_valid(&image)
        && let Some(name) = version_name(&image)
    {
        return Some(name);
    }
    let name = image
        .file_name()
        .map_or(file_name, |n| n.to_string_lossy().into_owned());
    Some(unverified(&name))
}

/// `cmd.exe` in the system folder, as the system names it (not the environment).
fn command_interpreter() -> Option<PathBuf> {
    let mut buf = [0u16; 260];
    // SAFETY: `buf` holds the length passed.
    let len = unsafe { GetSystemDirectoryW(buf.as_mut_ptr(), buf.len() as u32) } as usize;
    let folder = buf.get(..len).filter(|f| !f.is_empty())?;
    Some(PathBuf::from(String::from_utf16_lossy(folder)).join("cmd.exe"))
}

/// The unverified form: a marker line and the claimed file name.
pub fn unverified(file_name: &str) -> String {
    let name = display_name(file_name);
    if name.is_empty() {
        UNVERIFIED_PROGRAM.to_owned()
    } else {
        format!("{UNVERIFIED_PROGRAM}\n{name}")
    }
}

/// The parent's process id and its executable's file name (from a process snapshot).
fn parent_of(pid: u32) -> Option<(u32, String)> {
    let entries = processes()?;
    let parent = entries.iter().find(|e| e.0 == pid)?.1;
    let name = entries.iter().find(|e| e.0 == parent)?.2.clone();
    Some((parent, name))
}

/// Every process: its id, its parent's id and its executable's file name.
fn processes() -> Option<Vec<(u32, u32, String)>> {
    // SAFETY: plain call; the snapshot is closed below.
    let snap: HANDLE = unsafe { CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0) };
    if snap == INVALID_HANDLE_VALUE {
        return None;
    }
    let mut entries: Vec<(u32, u32, String)> = Vec::new();
    // SAFETY: zeroed plain data with its size field set, as the API requires.
    let mut entry: PROCESSENTRY32W = unsafe { std::mem::zeroed() };
    entry.dwSize = std::mem::size_of::<PROCESSENTRY32W>() as u32;
    // SAFETY: valid snapshot and entry.
    let mut more = unsafe { Process32FirstW(snap, &mut entry) } != 0;
    while more {
        let end = entry
            .szExeFile
            .iter()
            .position(|c| *c == 0)
            .unwrap_or(entry.szExeFile.len());
        let name = String::from_utf16_lossy(entry.szExeFile.get(..end).unwrap_or(&[]));
        entries.push((entry.th32ProcessID, entry.th32ParentProcessID, name));
        // SAFETY: as above.
        more = unsafe { Process32NextW(snap, &mut entry) } != 0;
    }
    // SAFETY: opened above.
    unsafe { CloseHandle(snap) };
    Some(entries)
}

/// The creation time of a process, in FILETIME ticks.
fn creation_time(pid: u32) -> Option<u64> {
    // SAFETY: plain calls; the handle is closed below.
    let h = unsafe { OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, pid) };
    if h.is_null() {
        return None;
    }
    // SAFETY: zeroed plain data.
    let mut created: FILETIME = unsafe { std::mem::zeroed() };
    let (mut a, mut b, mut c) = (created, created, created);
    // SAFETY: valid handle and four valid out pointers.
    let ok = unsafe { GetProcessTimes(h, &mut created, &mut a, &mut b, &mut c) };
    // SAFETY: opened above.
    unsafe { CloseHandle(h) };
    (ok != 0).then(|| (u64::from(created.dwHighDateTime) << 32) | u64::from(created.dwLowDateTime))
}

/// A parent process id that now names a younger process than the child was recycled.
fn started_before(parent: u32, child: u32) -> bool {
    matches!((creation_time(parent), creation_time(child)), (Some(p), Some(c)) if p <= c)
}

/// Whether `image` has an embedded Authenticode signature that chains to a trusted root.
/// No revocation lookup and no URL retrieval (D1: nothing opens a connection). Programs
/// signed only through a catalog are reported as not valid.
fn authenticode_valid(image: &Path) -> bool {
    let wide = winpipe::wide(&image.to_string_lossy());
    let mut file = WINTRUST_FILE_INFO {
        cbStruct: std::mem::size_of::<WINTRUST_FILE_INFO>() as u32,
        pcwszFilePath: wide.as_ptr(),
        hFile: null_mut(),
        pgKnownSubject: null_mut(),
    };
    let mut data = WINTRUST_DATA {
        cbStruct: std::mem::size_of::<WINTRUST_DATA>() as u32,
        dwUIChoice: WTD_UI_NONE,
        fdwRevocationChecks: WTD_REVOKE_NONE,
        dwUnionChoice: WTD_CHOICE_FILE,
        Anonymous: WINTRUST_DATA_0 { pFile: &mut file },
        dwStateAction: WTD_STATEACTION_VERIFY,
        dwProvFlags: WTD_CACHE_ONLY_URL_RETRIEVAL | WTD_REVOCATION_CHECK_NONE,
        ..Default::default()
    };
    let mut action = WINTRUST_ACTION_GENERIC_VERIFY_V2;
    // SAFETY: `data` points at `file`, which points at `wide`; all three outlive both
    // calls. The second call (CLOSE) releases the state the first one allocated.
    let status = unsafe { WinVerifyTrust(null_mut(), &mut action, std::ptr::from_mut(&mut data).cast()) };
    data.dwStateAction = WTD_STATEACTION_CLOSE;
    // SAFETY: as above.
    unsafe { WinVerifyTrust(null_mut(), &mut action, std::ptr::from_mut(&mut data).cast()) };
    status == 0
}

/// The product name (else the description) in the version resource of `image`, printable
/// characters only.
fn version_name(image: &Path) -> Option<String> {
    let wide = winpipe::wide(&image.to_string_lossy());
    let mut ignored = 0u32;
    // SAFETY: valid NUL-terminated path and out pointer.
    let size = unsafe { GetFileVersionInfoSizeW(wide.as_ptr(), &mut ignored) };
    if size == 0 || size > 4 * 1024 * 1024 {
        return None;
    }
    // u32 elements keep the block 4-byte aligned, as the version functions expect.
    let mut block = vec![0u32; (size as usize).div_ceil(4)];
    // SAFETY: `block` holds `size` bytes.
    if unsafe { GetFileVersionInfoW(wide.as_ptr(), 0, size, block.as_mut_ptr().cast()) } == 0 {
        return None;
    }
    let query = |sub: &str| -> Option<String> {
        let sub = winpipe::wide(sub);
        let mut ptr: *mut core::ffi::c_void = null_mut();
        let mut len = 0u32;
        // SAFETY: `block` is a version block; for a string value the result points into it
        // and `len` counts characters; it is copied before `block` is dropped.
        let ok = unsafe { VerQueryValueW(block.as_ptr().cast(), sub.as_ptr(), &mut ptr, &mut len) };
        if ok == 0 || ptr.is_null() || len == 0 || len as usize > size as usize / 2 {
            return None;
        }
        // SAFETY: the pointer and length come from VerQueryValueW inside `block`; version
        // strings are 2-byte aligned.
        let slice = unsafe { std::slice::from_raw_parts(ptr.cast::<u16>(), len as usize) };
        let end = slice.iter().position(|c| *c == 0).unwrap_or(slice.len());
        Some(String::from_utf16_lossy(slice.get(..end)?))
    };
    // `\VarFileInfo\Translation` holds (language, code page) pairs of 16 bits.
    let translation = {
        let sub = winpipe::wide("\\VarFileInfo\\Translation");
        let mut ptr: *mut core::ffi::c_void = null_mut();
        let mut len = 0u32;
        // SAFETY: as above.
        let ok = unsafe { VerQueryValueW(block.as_ptr().cast(), sub.as_ptr(), &mut ptr, &mut len) };
        if ok == 0 || ptr.is_null() || len < 4 {
            return None;
        }
        // SAFETY: at least four bytes inside `block`.
        let pair = unsafe { std::slice::from_raw_parts(ptr.cast::<u16>(), 2) };
        format!("{:04x}{:04x}", pair.first()?, pair.get(1)?)
    };
    for key in ["ProductName", "FileDescription"] {
        if let Some(name) = query(&format!("\\StringFileInfo\\{translation}\\{key}")) {
            let name = display_name(&name);
            if !name.trim().is_empty() {
                return Some(name.trim().to_owned());
            }
        }
    }
    None
}

/// `chrome.exe` -> `chrome`: printable characters only, at most 60.
pub fn display_name(exe: &str) -> String {
    let stem = exe
        .strip_suffix(".exe")
        .or_else(|| exe.strip_suffix(".EXE"))
        .unwrap_or(exe);
    stem.chars().filter(|c| !c.is_control()).take(60).collect()
}

// ------------------------------------------------------------------ tests

#[cfg(all(test, windows))]
mod tests {
    #![allow(
        clippy::unwrap_used,
        clippy::expect_used,
        clippy::indexing_slicing,
        clippy::panic
    )]

    use super::*;
    use kpz_ffi::{Credentials, SecretBytes};
    use std::sync::atomic::AtomicU32;
    use windows_sys::Win32::Security::Authorization::{GetSecurityInfo, SE_KERNEL_OBJECT};
    use windows_sys::Win32::Security::{
        ACCESS_ALLOWED_ACE, ACL, ACL_SIZE_INFORMATION, AclSizeInformation, DACL_SECURITY_INFORMATION, GetAce,
        GetAclInformation,
    };

    static COUNTER: AtomicU32 = AtomicU32::new(0);

    fn pipe_name(tag: &str) -> String {
        format!(
            r"\\.\pipe\kpz-test-{}-{}-{tag}",
            std::process::id(),
            COUNTER.fetch_add(1, Ordering::SeqCst)
        )
    }

    fn fixture_vault() -> Arc<Vault> {
        let path = Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../tests/fixtures/k40_argon2d_aes_pw_recyclebin.kdbx");
        Vault::open(
            std::fs::read(path).unwrap(),
            Credentials {
                password: Some(SecretBytes::new(b"demopass".to_vec())),
                key_file: None,
            },
            None,
        )
        .unwrap()
    }

    /// A server whose allowed proxy is this test program.
    fn start(
        tag: &str,
        proxy: PathBuf,
    ) -> (PipeServer, String, Arc<AtomicUsize>, mpsc::Receiver<BrowserEvent>) {
        let vault = fixture_vault();
        let gate = Gate::new(1);
        let calls = Arc::new(AtomicUsize::new(0));
        let calls2 = calls.clone();
        let (tx, rx) = mpsc::channel();
        let name = pipe_name(tag);
        let server = PipeServer::start(ServerConfig {
            pipe_name: name.clone(),
            proxy_path: proxy,
            vault: Arc::new(move || {
                // By a connection: the server itself looks, too, to tell browsers of a lock.
                if thread::current().name() == Some("kpz-browser-client") {
                    calls2.fetch_add(1, Ordering::SeqCst);
                }
                Current::Open(Binding {
                    vault: vault.clone(),
                    gate: gate.clone(),
                })
            }),
            events: tx,
            prompt_timeout: Duration::from_millis(300),
        })
        .unwrap();
        (server, name, calls, rx)
    }

    fn me() -> PathBuf {
        std::env::current_exe().unwrap()
    }

    fn other_program() -> PathBuf {
        let root = std::env::var_os("SystemRoot").unwrap();
        Path::new(&root).join("System32").join("cmd.exe")
    }

    #[test]
    fn frames_pass_over_a_real_pipe_and_garbage_gets_an_error_reply() {
        let (mut server, name, calls, _rx) = start("frames", me());
        let mut client = Pipe::connect(&name).unwrap();
        framing::write_message(&mut client, b"not json").unwrap();
        let reply = framing::read_message(&mut client).unwrap().unwrap();
        let text = String::from_utf8(reply).unwrap();
        assert!(text.contains("error"), "{text}");
        assert_eq!(calls.load(Ordering::SeqCst), 1);
        // An announced length above the limit ends the connection, nothing is allocated.
        let too_big = u32::try_from(framing::MAX_MESSAGE + 1).unwrap().to_ne_bytes();
        client.write_some(&too_big).unwrap();
        assert!(framing::read_message(&mut client).map_or(true, |m| m.is_none()));
        server.stop();
    }

    #[test]
    fn clients_that_connect_and_drop_at_once_do_not_end_browser_support() {
        let (mut server, name, _calls, _rx) = start("drops", me());
        for _ in 0..40 {
            drop(Pipe::connect(&name).unwrap());
        }
        std::thread::sleep(Duration::from_millis(100));
        assert!(server.accepting(), "the accept loop is still listening");
        // A real client still gets served, and again after more quick leavers.
        for _ in 0..3 {
            let mut client = Pipe::connect(&name).unwrap();
            framing::write_message(&mut client, b"not json").unwrap();
            let reply = framing::read_message(&mut client).unwrap().unwrap();
            assert!(String::from_utf8(reply).unwrap().contains("error"));
            drop(client);
            for _ in 0..10 {
                drop(Pipe::connect(&name).unwrap());
            }
        }
        assert!(server.accepting());
        server.stop();
    }

    #[test]
    fn a_peer_that_is_not_the_proxy_is_refused_before_any_handler() {
        let (mut server, name, calls, _rx) = start("peer", other_program());
        let mut client = Pipe::connect(&name).unwrap();
        let _ = framing::write_message(&mut client, b"{}");
        assert!(framing::read_message(&mut client).map_or(true, |m| m.is_none()));
        assert_eq!(calls.load(Ordering::SeqCst), 0);
        assert_eq!(server.client_count(), 0);
        server.stop();
    }

    #[test]
    fn a_ninth_client_evicts_the_oldest_idle_one() {
        let (mut server, name, _calls, _rx) = start("limit", me());
        let mut clients = Vec::new();
        for _ in 0..MAX_CLIENTS {
            let mut c = Pipe::connect(&name).unwrap();
            framing::write_message(&mut c, b"x").unwrap();
            assert!(framing::read_message(&mut c).unwrap().is_some());
            clients.push(c);
            std::thread::sleep(Duration::from_millis(20));
        }
        assert_eq!(server.client_count(), MAX_CLIENTS);
        let mut ninth = Pipe::connect(&name).unwrap();
        framing::write_message(&mut ninth, b"x").unwrap();
        assert!(framing::read_message(&mut ninth).unwrap().is_some());
        assert_eq!(server.client_count(), MAX_CLIENTS);
        // The one that waited longest is gone; the others still work.
        assert!(framing::read_message(&mut clients[0]).map_or(true, |m| m.is_none()));
        framing::write_message(&mut clients[1], b"x").unwrap();
        assert!(framing::read_message(&mut clients[1]).unwrap().is_some());
        server.stop();
        assert_eq!(server.client_count(), 0);
        assert!(framing::read_message(&mut clients[2]).map_or(true, |m| m.is_none()));
    }

    #[test]
    fn a_client_that_sends_nothing_is_dropped_and_a_served_one_stays() {
        let (mut server, name, _calls, _rx) = start("idle", me());
        server.set_idle_limit(Duration::from_millis(600));
        let mut silent = Pipe::connect(&name).unwrap();
        let mut served = Pipe::connect(&name).unwrap();
        framing::write_message(&mut served, b"x").unwrap();
        assert!(framing::read_message(&mut served).unwrap().is_some());
        let start = Instant::now();
        // The silent client is cut off (end of file or an error), well before the long limit.
        assert!(framing::read_message(&mut silent).map_or(true, |m| m.is_none()));
        assert!(start.elapsed() < Duration::from_secs(10));
        // The one that completed a request is still connected, however long it is silent.
        std::thread::sleep(Duration::from_millis(1500));
        framing::write_message(&mut served, b"x").unwrap();
        assert!(framing::read_message(&mut served).unwrap().is_some());
        server.stop();
    }

    #[test]
    fn eight_silent_clients_cannot_lock_out_a_ninth() {
        let (mut server, name, _calls, _rx) = start("silent", me());
        let silent: Vec<_> = (0..MAX_CLIENTS).map(|_| Pipe::connect(&name).unwrap()).collect();
        let deadline = Instant::now() + Duration::from_secs(5);
        while server.client_count() < MAX_CLIENTS && Instant::now() < deadline {
            std::thread::sleep(Duration::from_millis(20));
        }
        let mut real = Pipe::connect(&name).unwrap();
        framing::write_message(&mut real, b"x").unwrap();
        assert!(framing::read_message(&mut real).unwrap().is_some());
        drop(silent);
        server.stop();
    }

    #[test]
    fn the_parent_is_named_only_when_its_signature_verifies() {
        // The test binary is unsigned, but the runner can be a signed build.
        assert!(!authenticode_valid(&me()));
        let pid = std::process::id();
        let name = parent_name(pid).unwrap_or_else(|| UNKNOWN_PROCESS.to_owned());
        if name != UNKNOWN_PROCESS && !name.starts_with(UNVERIFIED_PROGRAM) {
            let image = parent_of(pid).and_then(|(parent, _)| process_image(parent));
            assert!(
                image.is_some_and(
                    |path| authenticode_valid(&path) && version_name(&path).as_ref() == Some(&name)
                )
            );
        }
        assert_eq!(unverified("chrome.exe"), "Unverified program\nchrome");
        assert_eq!(unverified("a\nb\u{7}.exe"), "Unverified program\nab");
        assert_eq!(unverified(""), UNVERIFIED_PROGRAM);
    }

    #[test]
    fn the_pipe_name_is_taken_once() {
        let (mut server, name, _calls, _rx) = start("squat", me());
        let (tx, _rx2) = mpsc::channel();
        let second = PipeServer::start(ServerConfig {
            pipe_name: name,
            proxy_path: me(),
            vault: Arc::new(|| Current::Locked),
            events: tx,
            prompt_timeout: PROMPT_TIMEOUT,
        });
        assert_eq!(second.err().map(|e| e.kind()), Some(io::ErrorKind::AddrInUse));
        server.stop();
    }

    #[test]
    fn a_missing_proxy_stops_the_start() {
        let (tx, _rx) = mpsc::channel();
        let r = PipeServer::start(ServerConfig {
            pipe_name: pipe_name("noproxy"),
            proxy_path: PathBuf::from(r"C:\kpz-no-such-folder\vaultbadger-proxy.exe"),
            vault: Arc::new(|| Current::Locked),
            events: tx,
            prompt_timeout: PROMPT_TIMEOUT,
        });
        assert_eq!(r.err().map(|e| e.kind()), Some(io::ErrorKind::NotFound));
    }

    #[test]
    fn the_dacl_names_only_the_current_user() {
        let sd = SecurityDescriptor::current_user_only().unwrap();
        let name = pipe_name("dacl");
        let pipe = create_instance(&winpipe::wide(&name), &sd, true).unwrap();
        let mut dacl: *mut ACL = null_mut();
        let mut psd = null_mut();
        // SAFETY: valid handle and out pointers; the descriptor is freed below.
        let status = unsafe {
            GetSecurityInfo(
                pipe.as_raw(),
                SE_KERNEL_OBJECT,
                DACL_SECURITY_INFORMATION,
                null_mut(),
                null_mut(),
                &mut dacl,
                null_mut(),
                &mut psd,
            )
        };
        assert_eq!(status, 0);
        assert!(!dacl.is_null());
        let mut size: ACL_SIZE_INFORMATION = unsafe { std::mem::zeroed() };
        // SAFETY: valid ACL and buffer of the right size.
        let ok = unsafe {
            GetAclInformation(
                dacl,
                (&mut size as *mut ACL_SIZE_INFORMATION).cast(),
                std::mem::size_of::<ACL_SIZE_INFORMATION>() as u32,
                AclSizeInformation,
            )
        };
        assert_ne!(ok, 0);
        let mut sids = Vec::new();
        for i in 0..size.AceCount {
            let mut ace = null_mut();
            // SAFETY: index below the count.
            assert_ne!(unsafe { GetAce(dacl, i, &mut ace) }, 0);
            // SAFETY: an access-allowed ACE (checked by the type byte just after).
            let ace = unsafe { &*(ace as *const ACCESS_ALLOWED_ACE) };
            assert_eq!(ace.Header.AceType, 0, "only ACCESS_ALLOWED entries");
            // SAFETY: the SID starts at SidStart inside the ACE.
            let sid =
                unsafe { winpipe::sid_to_string((&ace.SidStart as *const u32).cast_mut().cast()).unwrap() };
            sids.push(sid);
        }
        // SAFETY: allocated by GetSecurityInfo.
        unsafe { LocalFree(psd) };
        assert_eq!(sids, vec![winpipe::current_user_sid().unwrap()]);
    }

    // ---- questions

    fn host(shared: &Arc<Shared>, tx: Sender<BrowserEvent>, timeout: Duration) -> Arc<PromptHost> {
        Arc::new(PromptHost {
            shared: shared.clone(),
            state: Arc::new(ConnState::default()),
            pipe: None,
            events: tx,
            vault: fixture_vault(),
            gate: Gate::new(1),
            pid: 0,
            asked_by: Arc::new(OnceLock::from(String::from("Test browser"))),
            timeout,
        })
    }

    fn consent(h: &PromptHost) -> bool {
        h.consent(BrowserConsentKind::Fill, "https://example.com".into(), "a".into())
            .unwrap()
            != BrowserConsent::Deny
    }

    #[test]
    fn a_question_is_answered_through_the_channel() {
        let shared = Shared::new();
        let (tx, rx) = mpsc::channel();
        let h = host(&shared, tx, Duration::from_secs(5));
        let t = thread::spawn({
            let h = h.clone();
            move || consent(&h)
        });
        match rx.recv().unwrap() {
            BrowserEvent::Consent {
                asked_by,
                site,
                reply,
                ..
            } => {
                assert_eq!(asked_by, "Test browser");
                assert_eq!(site, "https://example.com");
                reply.send(BrowserConsent::Once).unwrap();
            }
            _ => panic!("wrong event"),
        }
        assert!(t.join().unwrap());
        assert_eq!(shared.open_prompts.load(Ordering::SeqCst), 0);
    }

    #[test]
    fn a_disconnected_browser_cannot_leave_an_active_create_prompt() {
        let sd = SecurityDescriptor::current_user_only().unwrap();
        let name = pipe_name("registration");
        let pipe = create_instance(&winpipe::wide(&name), &sd, true).unwrap();
        let client = Pipe::connect(&name).unwrap();
        assert!(pipe.wait_connect(&Event::new().unwrap()).unwrap());
        let (tx, rx) = mpsc::channel();
        let mut h = host(&Shared::new(), tx, Duration::from_secs(10));
        Arc::get_mut(&mut h).unwrap().pipe = Some(pipe);
        let thread = thread::spawn(move || {
            h.choose_passkey(BrowserPasskeyRequest {
                create_for: Some("Demo".into()),
                suggested_index: Some(0),
                origin: "https://login.example.org".into(),
                rp_id: "example.org".into(),
                association: "test".into(),
                accounts: vec!["New entry in “Browser Passwords”".into()],
                verification: BrowserVerification::Preferred,
                timeout_ms: 10_000,
            })
            .unwrap()
        });
        let BrowserEvent::Passkey { waiting, reply, .. } = rx.recv_timeout(Duration::from_secs(3)).unwrap()
        else {
            panic!("wrong event");
        };
        assert!(waiting.upgrade().is_some());
        let started = Instant::now();
        drop(client);
        assert!(thread.join().unwrap().is_none());
        assert!(started.elapsed() < Duration::from_secs(5));
        assert!(waiting.upgrade().is_none() && reply.send(None).is_err());
    }

    #[test]
    fn a_passkey_choice_is_valid_only_for_this_live_request() {
        let shared = Shared::new();
        let (tx, rx) = mpsc::channel();
        let h = host(&shared, tx, Duration::from_secs(5));
        let request = BrowserPasskeyRequest {
            create_for: None,
            suggested_index: None,
            origin: "https://login.example.org".into(),
            rp_id: "example.org".into(),
            association: "test".into(),
            accounts: vec!["First".into(), "Second".into()],
            verification: BrowserVerification::Required,
            timeout_ms: 5000,
        };
        for (index, verified, accepted) in [(1, true, true), (2, true, false), (0, false, false)] {
            let t = thread::spawn({
                let h = h.clone();
                let request = request.clone();
                move || h.choose_passkey(request).unwrap()
            });
            let BrowserEvent::Passkey {
                asked_by,
                request,
                waiting,
                reply,
                ..
            } = rx.recv().unwrap()
            else {
                panic!("wrong event");
            };
            assert_eq!(asked_by, "Test browser");
            assert_eq!(request.accounts.len(), 2);
            assert!(waiting.upgrade().is_some());
            let choice = BrowserPasskeyChoice { index, verified };
            reply.send(Some(choice)).unwrap();
            assert_eq!(t.join().unwrap(), accepted.then_some(choice));
            assert!(waiting.upgrade().is_none());
        }
        let short = BrowserPasskeyRequest {
            timeout_ms: 20,
            ..request
        };
        assert_eq!(h.choose_passkey(short).unwrap(), None);
        let BrowserEvent::Passkey { waiting, reply, .. } = rx.recv().unwrap() else {
            panic!("wrong event");
        };
        assert!(waiting.upgrade().is_none());
        assert!(reply.send(None).is_err());
        assert_eq!(shared.open_prompts.load(Ordering::SeqCst), 0);
    }

    #[test]
    fn no_answer_in_time_or_a_dropped_reply_is_a_refusal() {
        let shared = Shared::new();
        let (tx, rx) = mpsc::channel();
        let h = host(&shared, tx.clone(), Duration::from_millis(250));
        assert!(!consent(&h));
        assert_eq!(h.approve_pairing("ab cd".into()).unwrap(), None);
        // The UI drops the reply sender.
        let t = thread::spawn({
            let h = h.clone();
            move || consent(&h)
        });
        let ev = rx.iter().nth(2).unwrap();
        drop(ev);
        assert!(!t.join().unwrap());
        // No UI at all.
        drop(rx);
        assert!(!consent(&h));
        assert_eq!(shared.open_prompts.load(Ordering::SeqCst), 0);
    }

    #[test]
    fn a_second_open_question_denies_both_and_drops_the_client() {
        let shared = Shared::new();
        let (tx, rx) = mpsc::channel();
        let h = host(&shared, tx, Duration::from_secs(10));
        let first = thread::spawn({
            let h = h.clone();
            move || consent(&h)
        });
        let _open = rx.recv().unwrap();
        assert!(!consent(&h));
        assert!(!first.join().unwrap());
        assert!(h.state.dropped.load(Ordering::SeqCst));
        assert_eq!(shared.open_prompts.load(Ordering::SeqCst), 0);
        assert_eq!(h.state.open.load(Ordering::SeqCst), 0);
    }

    #[test]
    fn the_fifth_open_question_overall_is_refused() {
        let shared = Shared::new();
        let (tx, rx) = mpsc::channel();
        let mut waiting = Vec::new();
        for _ in 0..MAX_OPEN_PROMPTS {
            let h = host(&shared, tx.clone(), Duration::from_secs(10));
            waiting.push(thread::spawn(move || consent(&h)));
        }
        let events: Vec<_> = (0..MAX_OPEN_PROMPTS).map(|_| rx.recv().unwrap()).collect();
        let fifth = host(&shared, tx, Duration::from_secs(10));
        assert!(!consent(&fifth));
        assert!(
            !fifth.state.dropped.load(Ordering::SeqCst),
            "only this question is refused"
        );
        for ev in events {
            if let BrowserEvent::Consent { reply, .. } = ev {
                reply.send(BrowserConsent::Once).unwrap();
            }
        }
        for t in waiting {
            assert!(t.join().unwrap());
        }
        assert_eq!(shared.open_prompts.load(Ordering::SeqCst), 0);
    }

    #[test]
    fn stopping_the_server_refuses_open_questions() {
        let shared = Shared::new();
        let (tx, rx) = mpsc::channel();
        let h = host(&shared, tx, Duration::from_secs(30));
        let t = thread::spawn({
            let h = h.clone();
            move || consent(&h)
        });
        let _ev = rx.recv().unwrap();
        shared.stopped.store(true, Ordering::SeqCst);
        assert!(!t.join().unwrap());
    }

    #[test]
    fn a_paused_gate_refuses_a_waiting_question_and_new_questions() {
        let shared = Shared::new();
        let (tx, rx) = mpsc::channel();
        let h = host(&shared, tx, Duration::from_secs(30));
        let t = thread::spawn({
            let h = h.clone();
            move || consent(&h)
        });
        let _ev = rx.recv().unwrap();
        h.gate.pause();
        assert!(!t.join().unwrap(), "the waiting question is a refusal");
        assert!(!consent(&h), "and no new one is even shown");
        assert!(rx.try_recv().is_err());
        assert_eq!(shared.open_prompts.load(Ordering::SeqCst), 0);
    }

    #[test]
    fn a_connection_outlives_a_save_and_a_lock() {
        let open = Arc::new(Mutex::new(Some(Binding {
            vault: fixture_vault(),
            gate: Gate::new(1),
        })));
        let replace = |vault: Option<Arc<Vault>>| {
            let new = vault.map(|vault| Binding {
                vault,
                gate: Gate::new(1),
            });
            let old = std::mem::replace(&mut *lock(&open), new);
            if let Some(old) = old {
                old.gate.retire();
            }
        };
        let (events, rx) = mpsc::channel();
        let name = pipe_name("outlives");
        let now = open.clone();
        let mut server = PipeServer::start(ServerConfig {
            pipe_name: name.clone(),
            proxy_path: me(),
            vault: Arc::new(move || match lock(&now).clone() {
                Some(b) if b.gate.is_open() => Current::Open(b),
                Some(_) => Current::Busy,
                None => Current::Locked,
            }),
            events,
            prompt_timeout: Duration::from_millis(300),
        })
        .unwrap();
        let mut client = super::super::browser_ui::fake::Client::connect(&name).unwrap();
        client.key_exchange();
        let hash = |client: &mut super::super::browser_ui::fake::Client| {
            let (outer, inner) = client.call("get-databasehash", serde_json::json!({})).unwrap();
            (outer["errorCode"].clone(), inner.is_some())
        };
        assert!(hash(&mut client).1);

        // A window that is saving: the request waits, and the new vault answers it.
        let gate = lock(&open).as_ref().unwrap().gate.clone();
        gate.pause();
        thread::scope(|s| {
            s.spawn(|| {
                thread::sleep(Duration::from_millis(200));
                replace(Some(fixture_vault()));
            });
            let start = Instant::now();
            assert!(hash(&mut client).1);
            assert!(start.elapsed() >= Duration::from_millis(150));
        });
        // One that does not finish: refused, without touching the vault.
        let gate = lock(&open).as_ref().unwrap().gate.clone();
        gate.pause();
        let (refused, _) = client.call("get-databasehash", serde_json::json!({})).unwrap();
        assert_eq!(refused["errorCode"], 1);
        assert_eq!(refused["action"], "get-databasehash");
        gate.resume();
        assert!(hash(&mut client).1);
        // A browser that comes during a save waits like the others, and is not told "locked".
        gate.pause();
        thread::scope(|s| {
            s.spawn(|| {
                thread::sleep(Duration::from_millis(200));
                replace(Some(fixture_vault()));
            });
            let mut late = super::super::browser_ui::fake::Client::connect(&name).unwrap();
            late.key_exchange();
            assert!(hash(&mut late).1);
        });
        // Locked, and open again, on one connection. The browser is told both times, and was not
        // told of the saves.
        assert!(client.told.is_empty());
        replace(None);
        let (code, answered) = hash(&mut client);
        assert!(!answered && !code.is_null());
        assert_eq!(client.hear(), br#"{"action":"database-locked"}"#);
        replace(Some(fixture_vault()));
        assert!(hash(&mut client).1);
        assert_eq!(client.hear(), br#"{"action":"database-unlocked"}"#);
        // Not one question to unlock but for the request that came while it was locked.
        let asked = rx
            .try_iter()
            .filter(|e| matches!(e, BrowserEvent::UnlockRequested));
        assert!(asked.count() <= 1);
        server.stop();
    }

    /// A server whose database is what the test says: `None` is busy.
    fn switched(tag: &str, open: bool) -> (PipeServer, String, Arc<Mutex<Option<bool>>>) {
        let state = Arc::new(Mutex::new(Some(open)));
        let (now, vault, gate) = (state.clone(), fixture_vault(), Gate::new(1));
        let name = pipe_name(tag);
        let server = PipeServer::start(ServerConfig {
            pipe_name: name.clone(),
            proxy_path: me(),
            vault: Arc::new(move || match *lock(&now) {
                Some(true) => Current::Open(Binding {
                    vault: vault.clone(),
                    gate: gate.clone(),
                }),
                Some(false) => Current::Locked,
                None => Current::Busy,
            }),
            events: mpsc::channel().0,
            prompt_timeout: Duration::from_millis(300),
        })
        .unwrap();
        (server, name, state)
    }

    #[test]
    fn a_browser_hears_of_an_unlock_once_the_gate_is_open_and_not_of_a_save() {
        let (mut server, name, state) = switched("told", false);
        let mut client = super::super::browser_ui::fake::Client::connect(&name).unwrap();
        client.raw(b"x").unwrap();
        // Long enough for the watchdog to look.
        let set = |now| {
            *lock(&state) = now;
            thread::sleep(IDLE_CHECK * 3);
        };
        set(None);
        client.raw(b"x").unwrap();
        assert!(client.told.is_empty(), "the check after the unlock still runs");
        set(Some(true));
        assert_eq!(client.hear(), br#"{"action":"database-unlocked"}"#);
        set(None);
        set(Some(true));
        client.raw(b"x").unwrap();
        assert!(client.told.is_empty(), "a save is no news");
        set(Some(false));
        assert_eq!(client.hear(), br#"{"action":"database-locked"}"#);
        server.stop();
    }

    #[test]
    fn a_browser_that_does_not_read_keeps_no_news_from_the_others() {
        let (mut server, name, state) = switched("deaf", true);
        let sent = Arc::new(AtomicUsize::new(0));
        let mut deaf = Pipe::connect(&name).unwrap();
        let count = sent.clone();
        let flood = thread::spawn(move || {
            while framing::write_message(&mut deaf, b"x").is_ok() {
                count.fetch_add(1, Ordering::SeqCst);
            }
        });
        let mut other = Pipe::connect(&name).unwrap();
        framing::write_message(&mut other, b"x").unwrap();
        assert!(framing::read_message(&mut other).unwrap().is_some());
        // Until nothing moves any more: the server waits for the one that does not read.
        let mut before = 0;
        loop {
            thread::sleep(Duration::from_millis(500));
            let now = sent.load(Ordering::SeqCst);
            if now > 0 && now == before {
                break;
            }
            before = now;
        }
        *lock(&state) = Some(false);
        let (tx, rx) = mpsc::channel();
        let hears = thread::spawn(move || tx.send(framing::read_message(&mut other).ok().flatten()));
        let news = rx.recv_timeout(Duration::from_secs(6));
        // The one that does not read is cut off.
        let deadline = Instant::now() + Duration::from_secs(20);
        while !flood.is_finished() && Instant::now() < deadline {
            thread::sleep(Duration::from_millis(50));
        }
        let cut = flood.is_finished();
        server.stop();
        let _ = (flood.join(), hears.join());
        assert_eq!(
            news.ok().flatten().as_deref(),
            Some(kpz_browser::state_message(false))
        );
        assert!(cut);
    }

    #[test]
    fn a_write_that_nobody_reads_ends_in_time() {
        let sd = SecurityDescriptor::current_user_only().unwrap();
        let name = pipe_name("full");
        let pipe = create_instance(&winpipe::wide(&name), &sd, true).unwrap();
        let _silent = Pipe::connect(&name).unwrap();
        assert!(pipe.wait_connect(&Event::new().unwrap()).unwrap());
        let start = Instant::now();
        let body = vec![b'x'; 8 * PIPE_BUFFER as usize];
        assert!(framing::write_message(&mut pipe.writer(Duration::from_millis(200)), &body).is_err());
        assert!(start.elapsed() < Duration::from_secs(10));
    }

    #[test]
    fn a_browser_that_uses_the_command_interpreter_is_asked_about_itself() {
        // As Chrome and Edge start the proxy: cmd.exe between the browser and the proxy.
        let mut shell = std::process::Command::new(command_interpreter().unwrap())
            .args(["/d", "/c", "cmd.exe /d /c pause"])
            .stdin(std::process::Stdio::piped())
            .stdout(std::process::Stdio::null())
            .spawn()
            .unwrap();
        let deadline = Instant::now() + Duration::from_secs(20);
        let inner = loop {
            let found = processes()
                .unwrap()
                .into_iter()
                .find(|(_, parent, name)| *parent == shell.id() && name.eq_ignore_ascii_case("cmd.exe"));
            if let Some((pid, ..)) = found {
                break Some(pid);
            }
            if Instant::now() > deadline {
                break None;
            }
            thread::sleep(Duration::from_millis(20));
        };
        let name = inner.and_then(parent_name);
        drop(shell.stdin.take());
        let _ = shell.wait();
        let own = me().file_name().unwrap().to_string_lossy().into_owned();
        assert_eq!(name, Some(unverified(&own)));
    }

    #[test]
    fn save_and_lock_requests_reach_the_ui() {
        let shared = Shared::new();
        let (tx, rx) = mpsc::channel();
        let h = host(&shared, tx, Duration::from_secs(1));
        h.save_needed();
        h.lock_requested();
        assert!(matches!(rx.recv().unwrap(), BrowserEvent::SaveNeeded { .. }));
        assert!(matches!(rx.recv().unwrap(), BrowserEvent::LockRequested { .. }));
    }

    #[test]
    fn the_proxy_is_found_beside_the_client_by_either_name() {
        let installed = Path::new(r"C:\Apps\VaultBadger\VaultBadger.exe");
        assert_eq!(
            proxy_beside(installed, &|_| false),
            Path::new(r"C:\Apps\VaultBadger\vaultbadger-proxy.exe")
        );
        let portable = Path::new(r"C:\Downloads\vaultbadger-windows-0.1.0-x64.exe");
        assert_eq!(proxy_candidates(portable).len(), 2);
        let derived = Path::new(r"C:\Downloads\vaultbadger-proxy-0.1.0-x64.exe");
        assert_eq!(proxy_beside(portable, &|p| p == derived), derived);
        assert_eq!(
            proxy_beside(portable, &|_| false),
            Path::new(r"C:\Downloads\vaultbadger-proxy.exe"),
            "none there: the plain name is the one to report"
        );
        // A client with some other name has only the plain name to look for.
        assert_eq!(proxy_candidates(Path::new(r"C:\x\other.exe")).len(), 1);
    }

    #[test]
    fn names_and_paths() {
        assert_eq!(display_name("chrome.exe"), "chrome");
        assert_eq!(display_name("fire\u{7}fox.exe"), "firefox");
        assert_eq!(display_name(&"x".repeat(100)).len(), 60);
        assert!(same_path(&me(), &me()));
        assert!(!same_path(&me(), &other_program()));
        assert!(!same_path(&me(), Path::new(r"C:\kpz-no-such-file.exe")));
    }
}
