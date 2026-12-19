//! Browser support on Windows, app side (M8, D16, D24): a named-pipe server that
//! `keepasszero-proxy` connects to. `browser_ui.rs` owns the one server of the process and
//! turns the [`BrowserEvent`]s into prompts and saves.
//!
//! - **Pipe:** `\\.\pipe\keepasszero-browser-<hash of the user's SID>` (see
//!   `kpz_browser::winpipe`). Created with a protected DACL that grants only the current
//!   user, `PIPE_REJECT_REMOTE_CLIENTS`, and `FILE_FLAG_FIRST_PIPE_INSTANCE` on the first
//!   instance, so a process that already owns the name makes [`PipeServer::start`] fail
//!   instead of receiving the browser's traffic.
//! - **Peer check:** for each client, `GetNamedPipeClientProcessId`, then the process's
//!   image path must equal the `keepasszero-proxy.exe` next to this executable (both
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
use std::sync::{Arc, Mutex, PoisonError};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

use super::browser_gate::{Gate, NOT_OPENED};
use kpz_browser::framing;
use kpz_browser::winpipe::{self, Event, Pipe};
use kpz_ffi::{BrowserConnection, BrowserConsentKind, BrowserHost, BrowserHostError, Vault};
use windows_sys::Win32::Foundation::{
    CloseHandle, ERROR_ACCESS_DENIED, ERROR_PIPE_BUSY, GetLastError, HANDLE, INVALID_HANDLE_VALUE, LocalFree,
};
use windows_sys::Win32::Security::Authorization::ConvertStringSecurityDescriptorToSecurityDescriptorW;
use windows_sys::Win32::Security::SECURITY_ATTRIBUTES;
use windows_sys::Win32::Storage::FileSystem::{
    FILE_FLAG_FIRST_PIPE_INSTANCE, FILE_FLAG_OVERLAPPED, PIPE_ACCESS_DUPLEX,
};
use windows_sys::Win32::System::Diagnostics::ToolHelp::{
    CreateToolhelp32Snapshot, PROCESSENTRY32W, Process32FirstW, Process32NextW, TH32CS_SNAPPROCESS,
};
use windows_sys::Win32::System::Pipes::{
    CreateNamedPipeW, GetNamedPipeClientProcessId, PIPE_READMODE_BYTE, PIPE_REJECT_REMOTE_CLIENTS,
    PIPE_TYPE_BYTE, PIPE_WAIT,
};
use windows_sys::Win32::System::Threading::{
    OpenProcess, PROCESS_QUERY_LIMITED_INFORMATION, QueryFullProcessImageNameW,
};

pub const MAX_CLIENTS: usize = 8;
pub const MAX_OPEN_PROMPTS: usize = 4;
pub const PROMPT_TIMEOUT: Duration = Duration::from_secs(120);
/// The name shown when the browser that started the proxy cannot be found.
pub const UNKNOWN_PROCESS: &str = "Unknown process";
/// Instances that may exist at once: the clients, the one waiting, and some slack.
const MAX_INSTANCES: u32 = 16;
const PIPE_BUFFER: u32 = 64 * 1024;
const TICK: Duration = Duration::from_millis(200);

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
    /// Allow this request? `site` is `scheme://host[:port]`. Answer `true` to allow.
    Consent {
        database: Arc<Vault>,
        gate: Arc<Gate>,
        asked_by: String,
        kind: BrowserConsentKind,
        site: String,
        association: String,
        reply: Sender<bool>,
    },
    /// The browser changed the database (a pairing or a saved login): save it.
    SaveNeeded { database: Arc<Vault>, gate: Arc<Gate> },
    /// The browser asked to lock the database: save unsaved changes, then lock.
    LockRequested { database: Arc<Vault>, gate: Arc<Gate> },
}

/// The database a connection talks to and the gate of its window (see `browser_gate`).
#[derive(Clone)]
pub struct Binding {
    pub vault: Arc<Vault>,
    pub gate: Arc<Gate>,
}

/// Which database a new connection talks to: the unlocked one used last, or `None` (the
/// connection is closed at once).
pub type VaultProvider = Arc<dyn Fn() -> Option<Binding> + Send + Sync>;

pub struct ServerConfig {
    /// `\\.\pipe\...`; use [`ServerConfig::for_current_user`] outside tests.
    pub pipe_name: String,
    /// The only program allowed to connect: `keepasszero-proxy.exe`.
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

/// The proxy in the folder of the running executable: `keepasszero-proxy.exe` (the installed and
/// MSIX layout), or, for the portable download `keepasszero-windows-<version>-<arch>.exe`, the
/// file `keepasszero-proxy-<version>-<arch>.exe` released beside it. The first that exists;
/// when none does, the first name (so messages and tests have a path to name).
pub fn default_proxy_path() -> io::Result<PathBuf> {
    let exe = std::env::current_exe()?;
    Ok(proxy_beside(&exe, &|p| p.is_file()))
}

/// The candidates for the proxy beside `exe`, best first.
fn proxy_candidates(exe: &Path) -> Vec<PathBuf> {
    let dir = exe.parent().map(Path::to_path_buf).unwrap_or_default();
    let mut names = vec!["keepasszero-proxy.exe".to_owned()];
    if let Some(rest) = exe
        .file_stem()
        .and_then(|s| s.to_str())
        .and_then(|s| s.strip_prefix("keepasszero-windows-"))
        .filter(|rest| !rest.is_empty())
    {
        names.push(format!("keepasszero-proxy-{rest}.exe"));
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
    clients: Mutex<Vec<(u64, Pipe)>>,
    /// The gate each served client is bound to.
    bound: Mutex<Vec<(u64, Arc<Gate>)>>,
    threads: Mutex<Vec<JoinHandle<()>>>,
}

impl Shared {
    fn new() -> Arc<Self> {
        Arc::new(Shared {
            stopped: AtomicBool::new(false),
            next_id: AtomicU64::new(1),
            open_prompts: AtomicUsize::new(0),
            clients: Mutex::new(Vec::new()),
            bound: Mutex::new(Vec::new()),
            threads: Mutex::new(Vec::new()),
        })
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
        let accept = {
            let shared = shared.clone();
            let stop = stop.clone();
            thread::Builder::new()
                .name("kpz-browser-accept".into())
                .spawn(move || accept_loop(&config, &expected, &wname, &sd, first, &shared, &stop))?
        };
        Ok(PipeServer {
            shared,
            stop,
            accept: Some(accept),
        })
    }

    /// Stop listening, disconnect every client and wait for the threads. Open questions are
    /// refused.
    pub fn stop(&mut self) {
        self.shared.stopped.store(true, Ordering::SeqCst);
        self.stop.set();
        if let Some(h) = self.accept.take() {
            let _ = h.join();
        }
        for (_, pipe) in lock(&self.shared.clients).iter() {
            pipe.shutdown();
            pipe.disconnect();
        }
        let handles: Vec<_> = lock(&self.shared.threads).drain(..).collect();
        for h in handles {
            let _ = h.join();
        }
    }

    /// Disconnect every client bound to `gate` (its vault was replaced, locked or closed), so
    /// the browser reconnects to whichever database answers next.
    pub fn disconnect_gate(&self, gate: &Arc<Gate>) {
        let ids: Vec<u64> = lock(&self.shared.bound)
            .iter()
            .filter(|(_, g)| Arc::ptr_eq(g, gate))
            .map(|(id, _)| *id)
            .collect();
        for (id, pipe) in lock(&self.shared.clients).iter() {
            if ids.contains(id) {
                pipe.shutdown();
                pipe.disconnect();
            }
        }
    }

    /// Whether the accept thread still listens.
    #[cfg(test)]
    pub fn accepting(&self) -> bool {
        self.accept.as_ref().is_some_and(|h| !h.is_finished())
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
            Err(_) => {
                // A client that connected and left at once (broken pipe, no data), or a failed
                // wait: not the end of browser support. Reset the instance and listen again;
                // after repeated failures make a fresh instance and back off.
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
    let Some(peer) = peer_of(&client, expected) else {
        client.disconnect();
        return;
    };
    let id = shared.next_id.fetch_add(1, Ordering::SeqCst);
    {
        let mut clients = lock(&shared.clients);
        if clients.len() >= MAX_CLIENTS {
            drop(clients);
            client.disconnect();
            return;
        }
        clients.push((id, client.clone()));
    }
    let events = config.events.clone();
    let vault = config.vault.clone();
    let timeout = config.prompt_timeout;
    let shared2 = shared.clone();
    let handle = thread::Builder::new()
        .name("kpz-browser-client".into())
        .spawn(move || {
            serve(&shared2, id, &client, &peer.asked_by, &vault, events, timeout);
            client.shutdown();
            client.disconnect();
            lock(&shared2.bound).retain(|(i, _)| *i != id);
            lock(&shared2.clients).retain(|(i, _)| *i != id);
        });
    let mut threads = lock(&shared.threads);
    threads.retain(|h| !h.is_finished());
    match handle {
        Ok(h) => threads.push(h),
        Err(_) => lock(&shared.clients).retain(|(i, _)| *i != id),
    }
}

fn serve(
    shared: &Arc<Shared>,
    id: u64,
    pipe: &Pipe,
    asked_by: &str,
    vault: &VaultProvider,
    events: Sender<BrowserEvent>,
    timeout: Duration,
) {
    let Some(Binding { vault, gate }) = vault() else {
        return;
    };
    lock(&shared.bound).push((id, gate.clone()));
    let state = Arc::new(ConnState::default());
    let host = Arc::new(PromptHost {
        shared: shared.clone(),
        state: state.clone(),
        events,
        vault: vault.clone(),
        gate: gate.clone(),
        asked_by: asked_by.to_owned(),
        timeout,
    });
    let Ok(connection) = BrowserConnection::new(vault, host) else {
        return;
    };
    let mut reader = pipe.clone();
    let mut writer = pipe.clone();
    while let Ok(Some(request)) = framing::read_message(&mut reader) {
        // A closed gate (the window is saving, locking or closing, or its database was
        // replaced) answers "Database not opened" and the request never reaches the vault.
        let reply = match gate.enter() {
            Some(_inside) => connection.handle(request),
            None => NOT_OPENED.to_vec(),
        };
        if state.dropped.load(Ordering::SeqCst) || shared.stopped.load(Ordering::SeqCst) {
            return;
        }
        if framing::write_message(&mut writer, &reply).is_err() {
            return;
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
    events: Sender<BrowserEvent>,
    vault: Arc<Vault>,
    gate: Arc<Gate>,
    asked_by: String,
    timeout: Duration,
}

impl PromptHost {
    /// Ask the UI; `None` is a refusal (limit, timeout, stop, no UI).
    fn ask<T>(&self, make: impl FnOnce(Sender<T>) -> BrowserEvent) -> Option<T> {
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
        let deadline = Instant::now() + self.timeout;
        loop {
            if self.shared.stopped.load(Ordering::SeqCst)
                || self.state.dropped.load(Ordering::SeqCst)
                || !self.gate.is_open()
            {
                return None;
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
            .ask(|reply| BrowserEvent::Pairing {
                database: self.vault.clone(),
                gate: self.gate.clone(),
                asked_by: self.asked_by.clone(),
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
    ) -> Result<bool, BrowserHostError> {
        Ok(self
            .ask(|reply| BrowserEvent::Consent {
                database: self.vault.clone(),
                gate: self.gate.clone(),
                asked_by: self.asked_by.clone(),
                kind,
                site,
                association,
                reply,
            })
            .unwrap_or(false))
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

struct Peer {
    asked_by: String,
}

/// `Some` when the client of `pipe` is the expected proxy.
fn peer_of(pipe: &Pipe, expected: &Path) -> Option<Peer> {
    let mut pid = 0u32;
    // SAFETY: valid server handle, valid out pointer.
    if unsafe { GetNamedPipeClientProcessId(pipe.as_raw(), &mut pid) } == 0 || pid == 0 {
        return None;
    }
    let image = process_image(pid)?;
    if !same_path(&image, expected) {
        return None;
    }
    Some(Peer {
        asked_by: parent_name(pid).unwrap_or_else(|| UNKNOWN_PROCESS.to_owned()),
    })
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

/// The name of the process that started `pid` (the browser): its executable's file name
/// without `.exe`, printable characters only, at most 60.
fn parent_name(pid: u32) -> Option<String> {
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
    let parent = entries.iter().find(|e| e.0 == pid)?.1;
    let name = entries.iter().find(|e| e.0 == parent)?.2.clone();
    Some(display_name(&name)).filter(|n| !n.is_empty())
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
                calls2.fetch_add(1, Ordering::SeqCst);
                Some(Binding {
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
    fn a_ninth_client_is_disconnected() {
        let (mut server, name, _calls, _rx) = start("limit", me());
        let mut clients = Vec::new();
        for _ in 0..MAX_CLIENTS {
            let mut c = Pipe::connect(&name).unwrap();
            framing::write_message(&mut c, b"x").unwrap();
            assert!(framing::read_message(&mut c).unwrap().is_some());
            clients.push(c);
        }
        assert_eq!(server.client_count(), MAX_CLIENTS);
        let mut ninth = Pipe::connect(&name).unwrap();
        let _ = framing::write_message(&mut ninth, b"x");
        assert!(framing::read_message(&mut ninth).map_or(true, |m| m.is_none()));
        // The others still work.
        framing::write_message(&mut clients[0], b"x").unwrap();
        assert!(framing::read_message(&mut clients[0]).unwrap().is_some());
        server.stop();
        assert_eq!(server.client_count(), 0);
        assert!(framing::read_message(&mut clients[1]).map_or(true, |m| m.is_none()));
    }

    #[test]
    fn the_pipe_name_is_taken_once() {
        let (mut server, name, _calls, _rx) = start("squat", me());
        let (tx, _rx2) = mpsc::channel();
        let second = PipeServer::start(ServerConfig {
            pipe_name: name,
            proxy_path: me(),
            vault: Arc::new(|| None),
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
            proxy_path: PathBuf::from(r"C:\kpz-no-such-folder\keepasszero-proxy.exe"),
            vault: Arc::new(|| None),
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
            events: tx,
            vault: fixture_vault(),
            gate: Gate::new(1),
            asked_by: "Test browser".into(),
            timeout,
        })
    }

    fn consent(h: &PromptHost) -> bool {
        h.consent(BrowserConsentKind::Fill, "https://example.com".into(), "a".into())
            .unwrap()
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
                reply.send(true).unwrap();
            }
            _ => panic!("wrong event"),
        }
        assert!(t.join().unwrap());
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
                reply.send(true).unwrap();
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
    fn a_closed_gate_answers_not_opened_without_touching_the_vault() {
        let (mut server, name, _calls, _rx) = start("gate", me());
        let mut client = Pipe::connect(&name).unwrap();
        framing::write_message(&mut client, b"not json").unwrap();
        let first = framing::read_message(&mut client).unwrap().unwrap();
        assert!(String::from_utf8(first).unwrap().contains("error"));
        let gate = lock(&server.shared.bound)
            .first()
            .map(|(_, g)| g.clone())
            .unwrap();
        gate.pause();
        framing::write_message(&mut client, b"{}").unwrap();
        let second = framing::read_message(&mut client).unwrap().unwrap();
        assert_eq!(second, NOT_OPENED);
        // Retiring and disconnecting ends the client.
        gate.retire();
        server.disconnect_gate(&gate);
        assert!(framing::read_message(&mut client).map_or(true, |m| m.is_none()));
        server.stop();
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
        let installed = Path::new(r"C:\Apps\KeePassZero\KeePassZero.exe");
        assert_eq!(
            proxy_beside(installed, &|_| false),
            Path::new(r"C:\Apps\KeePassZero\keepasszero-proxy.exe")
        );
        let portable = Path::new(r"C:\Downloads\keepasszero-windows-0.1.0-x64.exe");
        assert_eq!(proxy_candidates(portable).len(), 2);
        let derived = Path::new(r"C:\Downloads\keepasszero-proxy-0.1.0-x64.exe");
        assert_eq!(proxy_beside(portable, &|p| p == derived), derived);
        assert_eq!(
            proxy_beside(portable, &|_| false),
            Path::new(r"C:\Downloads\keepasszero-proxy.exe"),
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
